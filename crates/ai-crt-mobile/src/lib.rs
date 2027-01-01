//! C ABI that lets the iOS client run the ai-crt gateway in-process.
//!
//! The static library is linked into the iOS app; Swift calls
//! `ai_crt_mobile_start(port, web_root, data_dir)` to start the gateway on
//! `127.0.0.1:<port>` serving the bundled web UI, and `ai_crt_mobile_stop()`
//! to stop it. Errors are reported through the return code and stderr (visible
//! in the Xcode console).

use std::ffi::{c_char, CStr};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::Mutex;

use ai_crt_server::{run, ServerConfig};

struct Running {
    runtime: tokio::runtime::Runtime,
}

static SERVER: Mutex<Option<Running>> = Mutex::new(None);
static VERSION: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();

/// Returns the library version as a NUL-terminated UTF-8 string.
#[no_mangle]
pub extern "C" fn ai_crt_mobile_version() -> *const c_char {
    VERSION.as_ptr().cast::<c_char>()
}

/// Starts the embedded gateway on 127.0.0.1:`port`.
///
/// Returns 0 on success, -1 on invalid arguments or startup failure and -2 on
/// an internal panic.
#[no_mangle]
pub extern "C" fn ai_crt_mobile_start(
    port: u16,
    web_root: *const c_char,
    data_dir: *const c_char,
) -> i32 {
    match std::panic::catch_unwind(|| start(port, web_root, data_dir)) {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => {
            eprintln!("ai-crt-mobile: {error}");
            -1
        }
        Err(_) => -2,
    }
}

/// Stops the embedded gateway if it is running.
#[no_mangle]
pub extern "C" fn ai_crt_mobile_stop() {
    if let Ok(mut guard) = SERVER.lock() {
        if let Some(running) = guard.take() {
            running.runtime.shutdown_background();
        }
    }
}

/// Returns 1 when the gateway runtime is running, 0 otherwise.
#[no_mangle]
pub extern "C" fn ai_crt_mobile_is_running() -> i32 {
    match SERVER.lock() {
        Ok(guard) if guard.is_some() => 1,
        _ => 0,
    }
}

fn path_from(ptr: *const c_char, name: &str) -> Result<PathBuf, String> {
    if ptr.is_null() {
        return Err(format!("{name} is null"));
    }
    let text = unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| format!("{name} is not valid UTF-8"))?;
    if text.is_empty() {
        return Err(format!("{name} is empty"));
    }
    Ok(PathBuf::from(text))
}

fn start(port: u16, web_root: *const c_char, data_dir: *const c_char) -> Result<(), String> {
    if !(1024..=65535).contains(&port) {
        return Err("port must be between 1024 and 65535".to_owned());
    }
    let web_root = path_from(web_root, "web_root")?;
    let data_dir = path_from(data_dir, "data_dir")?;
    if !web_root.join("index.html").is_file() {
        return Err(format!(
            "web_root does not contain index.html: {}",
            web_root.display()
        ));
    }
    std::fs::create_dir_all(&data_dir)
        .map_err(|error| format!("failed to create data dir {}: {error}", data_dir.display()))?;

    // Stop any previous instance before binding the port again.
    {
        let mut guard = SERVER
            .lock()
            .map_err(|_| "server lock poisoned".to_owned())?;
        if let Some(running) = guard.take() {
            running.runtime.shutdown_background();
        }
    }

    let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let probe = TcpListener::bind(bind)
        .map_err(|error| format!("port 127.0.0.1:{port} is not available: {error}"))?;
    drop(probe);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| format!("failed to start runtime: {error}"))?;
    let config = ServerConfig {
        bind,
        auth_token: None,
        allow_insecure_public: false,
        web_root,
        allowed_origins: vec![
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ],
        profile_store_path: data_dir.join("profiles.json"),
        known_hosts_path: data_dir.join("known_hosts.json"),
        update_feed: None,
        log_dir: None,
        web_enabled: true,
    };
    runtime.spawn(async move {
        if let Err(error) = run(config).await {
            eprintln!("ai-crt-mobile: gateway stopped: {error:#}");
        }
    });
    let mut guard = SERVER
        .lock()
        .map_err(|_| "server lock poisoned".to_owned())?;
    *guard = Some(Running { runtime });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn version_is_nul_terminated() {
        let version = unsafe { CStr::from_ptr(ai_crt_mobile_version()) }
            .to_str()
            .unwrap();
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn rejects_invalid_arguments() {
        let dir = std::env::temp_dir().join(format!("ai-crt-mobile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let web = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
        let data = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
        assert_eq!(ai_crt_mobile_start(80, web.as_ptr(), data.as_ptr()), -1);
        assert_eq!(
            ai_crt_mobile_start(19000, std::ptr::null(), data.as_ptr()),
            -1
        );
        assert_eq!(ai_crt_mobile_is_running(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
