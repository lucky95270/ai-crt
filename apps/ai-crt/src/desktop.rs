use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};

pub(crate) struct DesktopOptions {
    pub bind: SocketAddr,
    /// When true a busy port is an error (the user asked for this exact port);
    /// otherwise the next free loopback port is used.
    pub strict_bind: bool,
    pub web_root: Option<PathBuf>,
    pub no_open: bool,
}

/// Entry point used when `ai-crt` is started without any arguments (for
/// example by double-clicking `ai-crt.exe` in Explorer or the desktop
/// launcher). Starts the desktop client unless the web service is disabled in
/// the saved configuration.
pub(crate) async fn run_default() -> Result<()> {
    let config = super::config::load()?;
    if !config.web.enabled {
        println!(
            "ai-crt v{}: the embedded web service is disabled in the saved configuration.",
            env!("CARGO_PKG_VERSION")
        );
        println!("enable it with: ai-crt config set web.enabled true");
        println!("or start once on a specific port with: ai-crt desktop --port 8787");
        return Ok(());
    }
    run(DesktopOptions {
        bind: config.web_bind(),
        strict_bind: false,
        web_root: None,
        no_open: false,
    })
    .await
}

/// Start the gateway on the loopback interface and open the browser UI.
///
/// This is the "desktop application" entry point: installed packages launch it
/// from a shortcut/launcher (or by double-clicking the binary) and the user
/// gets the full terminal UI without configuring a service. `ai-crt serve
/// --bind 0.0.0.0:8787` remains the headless server mode for exposing the
/// browser client to other machines.
pub(crate) async fn run(options: DesktopOptions) -> Result<()> {
    let web_root = resolve_web_root(options.web_root.as_deref())?;
    let data_dir = default_data_dir()?;
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("failed to create data directory {}", data_dir.display()))?;
    let bind = pick_available_bind(options.bind, options.strict_bind)?;
    if bind != options.bind {
        eprintln!(
            "port {} is busy; using {} instead",
            options.bind.port(),
            bind.port()
        );
    }
    let url = format!("http://{}", bind);
    let localhost = format!("http://localhost:{}", bind.port());

    println!(
        "ai-crt v{} desktop — serving {}",
        env!("CARGO_PKG_VERSION"),
        web_root.display()
    );
    println!("data directory: {}", data_dir.display());
    println!("open this address in a browser: {url}");

    if !options.no_open {
        let open_url = url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(700)).await;
            if let Err(error) = open_browser(&open_url) {
                eprintln!(
                    "could not open a browser automatically ({error}); open {open_url} manually"
                );
            }
        });
    }

    ai_crt_server::run(ai_crt_server::ServerConfig {
        bind,
        auth_token: None,
        allow_insecure_public: false,
        web_root,
        allowed_origins: vec![url, localhost],
        profile_store_path: data_dir.join("profiles.json"),
        known_hosts_path: data_dir.join("known_hosts.json"),
        update_feed: std::env::var("AI_CRT_UPDATE_FEED")
            .ok()
            .filter(|value| !value.trim().is_empty()),
        log_dir: std::env::var_os("AI_CRT_LOG_DIR").map(PathBuf::from),
        web_enabled: true,
    })
    .await
}

pub(crate) fn resolve_web_root(explicit: Option<&Path>) -> Result<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = explicit {
        candidates.push(path.to_path_buf());
    }
    if let Ok(value) = std::env::var("AI_CRT_WEB_ROOT") {
        if !value.trim().is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    if let Some(dir) = &exe_dir {
        candidates.push(dir.join("web"));
        candidates.push(dir.join("../share/ai-crt/web"));
        candidates.push(dir.join("../Resources/web"));
    }
    candidates.push(PathBuf::from("/usr/share/ai-crt/web"));
    candidates.push(PathBuf::from("/usr/local/share/ai-crt/web"));
    candidates.push(PathBuf::from("web"));
    candidates.push(PathBuf::from("web/dist"));

    for candidate in &candidates {
        if candidate.join("index.html").is_file() {
            return Ok(candidate.clone());
        }
    }
    let searched = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    bail!("web assets were not found (searched: {searched}); pass --web-root <dir>")
}

pub(crate) fn default_data_dir() -> Result<PathBuf> {
    if let Ok(value) = std::env::var("AI_CRT_DATA_DIR") {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if cfg!(target_os = "windows") {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return Ok(PathBuf::from(local).join("ai-crt"));
        }
        if let Some(home) = home {
            return Ok(home.join("AppData").join("Local").join("ai-crt"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = home {
            return Ok(home
                .join("Library")
                .join("Application Support")
                .join("ai-crt"));
        }
    } else {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return Ok(PathBuf::from(xdg).join("ai-crt"));
            }
        }
        if let Some(home) = home {
            return Ok(home.join(".local").join("share").join("ai-crt"));
        }
    }
    Ok(std::env::current_dir()?.join("ai-crt-data"))
}

/// Resolve the bind address for the embedded web service.
///
/// Port 0 lets the OS choose. When the preferred loopback port is busy the
/// next few ports are tried so double-clicking the desktop launcher keeps
/// working, unless the caller requested that exact port (`strict`).
pub(crate) fn pick_available_bind(bind: SocketAddr, strict: bool) -> Result<SocketAddr> {
    if bind.port() == 0 || TcpListener::bind(bind).is_ok() {
        return Ok(bind);
    }
    if strict {
        bail!(
            "port {} on {} is already in use; choose another port with --port <port> or `ai-crt config set web.port <port>`",
            bind.port(),
            bind.ip()
        );
    }
    if bind.ip().is_loopback() {
        for offset in 1..=10_u16 {
            let Some(port) = bind.port().checked_add(offset) else {
                break;
            };
            let candidate = SocketAddr::new(bind.ip(), port);
            if TcpListener::bind(candidate).is_ok() {
                return Ok(candidate);
            }
        }
    }
    Ok(bind)
}

fn open_browser(url: &str) -> Result<()> {
    let status = if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .status()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).status()
    } else {
        std::process::Command::new("xdg-open").arg(url).status()
    }
    .context("failed to launch the system browser opener")?;
    if !status.success() {
        bail!("browser opener exited with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_web_root_must_contain_index_html() {
        let dir =
            std::env::temp_dir().join(format!("ai-crt-desktop-webroot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(resolve_web_root(Some(&dir)).is_err());
        std::fs::write(dir.join("index.html"), "<html></html>").unwrap();
        assert_eq!(resolve_web_root(Some(&dir)).unwrap(), dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loopback_bind_avoids_a_busy_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap();
        let picked = pick_available_bind(busy, false).unwrap();
        assert_ne!(picked, busy);
        assert_eq!(picked.ip(), busy.ip());
    }

    #[test]
    fn strict_bind_reports_busy_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap();
        let error = pick_available_bind(busy, true).unwrap_err().to_string();
        assert!(error.contains("already in use"), "{error}");
    }
}
