mod config;
mod desktop;
mod forward;
mod ftp;
mod known_hosts;
mod profiles;
mod rdp;
mod remote;
mod scp;
mod sftp;
mod shell;
mod sync;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(
    name = "ai-crt",
    version = concat!("v", env!("CARGO_PKG_VERSION")),
    about = "Clean-room remote terminal platform"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the HTTP/WebSocket gateway and optional embedded web root.
    Serve {
        /// Listen address; defaults to 127.0.0.1:<port>.
        #[arg(long, env = "AI_CRT_BIND")]
        bind: Option<SocketAddr>,
        /// Port for the default loopback bind (default 8787, or 0.0.0.0 inside
        /// the container image via AI_CRT_BIND).
        #[arg(long, env = "AI_CRT_PORT")]
        port: Option<u16>,
        #[arg(long, env = "AI_CRT_WEB_ROOT", default_value = "web/dist")]
        web_root: PathBuf,
        #[arg(
            long,
            env = "AI_CRT_PROFILE_STORE",
            default_value = "data/profiles.json"
        )]
        profile_store: PathBuf,
        #[arg(
            long,
            env = "AI_CRT_KNOWN_HOSTS",
            default_value = "data/known_hosts.json"
        )]
        known_hosts: PathBuf,
        #[arg(long, env = "AI_CRT_AUTH_TOKEN", hide_env_values = true)]
        auth_token: Option<String>,
        #[arg(long)]
        allow_insecure_public: bool,
        #[arg(long)]
        allowed_origin: Vec<String>,
        #[arg(long, env = "AI_CRT_UPDATE_FEED")]
        update_feed: Option<String>,
        /// Directory for raw SSH terminal session logs (disabled when unset).
        #[arg(long, env = "AI_CRT_LOG_DIR")]
        log_dir: Option<PathBuf>,
        /// Whether the browser web UI is enabled (env AI_CRT_WEB_ENABLED=true|false).
        #[arg(long, env = "AI_CRT_WEB_ENABLED", default_value_t = true, action = clap::ArgAction::Set)]
        web_enabled: bool,
    },
    /// Start the gateway on loopback and open the browser UI (desktop mode).
    ///
    /// Running `ai-crt` without any arguments (for example by double-clicking
    /// `ai-crt.exe`) uses the saved configuration (`ai-crt config show`).
    Desktop {
        /// Full listen address; overrides --port and the saved configuration.
        #[arg(long, env = "AI_CRT_BIND")]
        bind: Option<SocketAddr>,
        /// Loopback port for the embedded web service (overrides web.port).
        #[arg(long, env = "AI_CRT_PORT")]
        port: Option<u16>,
        /// Directory containing index.html; auto-detected from the install layout when omitted.
        #[arg(long)]
        web_root: Option<PathBuf>,
        /// Do not launch the system browser automatically.
        #[arg(long)]
        no_open: bool,
    },
    /// Show or change saved client settings (web service enabled/disabled, port).
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Print build and protocol information.
    Version,
    /// Validate a protocol frame from stdin hex and print its metadata.
    InspectFrame { hex: String },
    /// Manage saved session profiles stored on this machine.
    Profiles {
        #[arg(
            long,
            env = "AI_CRT_PROFILE_STORE",
            default_value = "data/profiles.json",
            global = true
        )]
        store: PathBuf,
        #[command(subcommand)]
        action: ProfilesAction,
    },
    /// Manage pinned SSH host keys stored on this machine.
    KnownHosts {
        #[arg(
            long,
            env = "AI_CRT_KNOWN_HOSTS",
            default_value = "data/known_hosts.json",
            global = true
        )]
        store: PathBuf,
        #[command(subcommand)]
        action: KnownHostsAction,
    },
    /// Run non-interactive SFTP file operations over SSH.
    Sftp {
        #[command(flatten)]
        options: RemoteArgs,
        #[command(subcommand)]
        action: SftpActionArgs,
    },
    /// Transfer single regular files with SCP over SSH.
    Scp {
        #[command(flatten)]
        options: RemoteArgs,
        #[command(subcommand)]
        action: ScpActionArgs,
    },
    /// Forward TCP traffic through an SSH session (local and dynamic SOCKS5 tunnels).
    Forward {
        #[command(flatten)]
        options: RemoteArgs,
        /// Local forward rule: [bind_host:]bind_port:target_host:target_port
        #[arg(long = "local", value_name = "SPEC")]
        locals: Vec<String>,
        /// Dynamic SOCKS5 proxy bind address: [bind_host:]port
        #[arg(long = "dynamic", value_name = "SPEC")]
        dynamics: Vec<String>,
        /// Remote forward rule (server listens, traffic reaches this machine):
        /// [bind_host:]bind_port:local_host:local_port
        #[arg(long = "remote", value_name = "SPEC")]
        remotes: Vec<String>,
        /// Stop forwarding after this many seconds (default: run until Ctrl+C).
        #[arg(long)]
        exit_after: Option<u64>,
    },
    /// Synchronize a directory tree over SFTP (upload: local -> remote, download: remote -> local).
    Sync {
        #[command(flatten)]
        options: RemoteArgs,
        /// Direction of synchronization.
        #[arg(long, value_parser = ["upload", "download"], default_value = "upload")]
        direction: String,
        #[arg(long)]
        local: PathBuf,
        #[arg(long)]
        remote: String,
        /// Remove destination files that do not exist at the source.
        #[arg(long)]
        delete: bool,
    },
    /// Run a local command or interactive shell in a pseudo terminal.
    Shell {
        /// Command to run (default: the user's login shell / cmd.exe).
        #[arg(long)]
        command: Option<String>,
        #[arg(long, default_value_t = 120)]
        cols: u16,
        #[arg(long, default_value_t = 36)]
        rows: u16,
    },
    /// Plain FTP file operations (passive mode, EPSV/PASV) for SecureFX-style transfers.
    Ftp {
        #[arg(long)]
        host: String,
        #[arg(long, default_value_t = 21)]
        port: u16,
        #[arg(long)]
        user: String,
        #[arg(long, env = "AI_CRT_FTP_PASSWORD", hide_env_values = true)]
        password: Option<String>,
        #[arg(long)]
        json: bool,
        #[command(subcommand)]
        action: FtpActionArgs,
    },
    /// Check the release update feed for a newer version.
    Update {
        #[command(subcommand)]
        action: UpdateAction,
    },
    /// Drive RDP sessions through the bundled ironrdp-agent engine.
    ///
    /// Every argument after `rdp` is forwarded to the engine, e.g.
    /// `ai-crt rdp connect --server host:3389 -u user -p pass --no-prompt`.
    Rdp {
        #[command(subcommand)]
        action: RdpAction,
    },
}

#[derive(Debug, Subcommand)]
enum RdpAction {
    /// Check that the bundled RDP engine is installed and runnable.
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Forward any other subcommand and its arguments to the RDP engine.
    #[command(external_subcommand)]
    External(Vec<String>),
}

#[derive(Debug, Subcommand)]
enum UpdateAction {
    /// Compare the running version with the latest release feed.
    Check {
        /// URL or local path of the latest.json release manifest.
        #[arg(long, env = "AI_CRT_UPDATE_FEED")]
        feed: String,
        #[arg(long)]
        json: bool,
    },
    /// Download and SHA-256 verify the matching asset when an update exists.
    Download {
        /// URL or local path of the latest.json release manifest.
        #[arg(long, env = "AI_CRT_UPDATE_FEED")]
        feed: String,
        /// Directory that receives the verified release asset.
        #[arg(long, default_value = ".")]
        output: PathBuf,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ProfilesAction {
    /// List saved sessions.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Print all saved sessions as an open JSON document.
    Export,
    /// Import sessions from a JSON document ("-" reads stdin).
    Import {
        file: PathBuf,
        #[arg(long)]
        replace: bool,
        #[arg(long)]
        json: bool,
    },
    /// Delete a saved session by id.
    Remove {
        id: Uuid,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
enum KnownHostsAction {
    /// List pinned host keys.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Forget a pinned host key.
    Forget {
        host: String,
        #[arg(long, default_value_t = 22)]
        port: u16,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Args)]
struct RemoteArgs {
    #[arg(long)]
    host: String,
    #[arg(long, default_value_t = 22)]
    port: u16,
    #[arg(long)]
    user: String,
    #[arg(long, env = "AI_CRT_SSH_PASSWORD", hide_env_values = true)]
    password: Option<String>,
    #[arg(long)]
    identity: Option<PathBuf>,
    #[arg(long, env = "AI_CRT_SSH_KEY_PASSPHRASE", hide_env_values = true)]
    passphrase: Option<String>,
    #[arg(long)]
    fingerprint: Option<String>,
    #[arg(long)]
    accept_new: bool,
    /// Jump host chain (ProxyJump): [user@]host[:port][,[user@]host[:port]...]
    #[arg(long)]
    jump: Option<String>,
    #[arg(
        long,
        env = "AI_CRT_KNOWN_HOSTS",
        default_value = "data/known_hosts.json"
    )]
    known_hosts: PathBuf,
    #[arg(long)]
    json: bool,
}

impl RemoteArgs {
    fn into_options(self) -> remote::RemoteOptions {
        remote::RemoteOptions {
            host: self.host,
            port: self.port,
            user: self.user,
            password: self.password,
            identity: self.identity,
            passphrase: self.passphrase,
            fingerprint: self.fingerprint,
            accept_new: self.accept_new,
            known_hosts: self.known_hosts,
            json: self.json,
            jump: self.jump,
        }
    }
}

#[derive(Debug, Subcommand)]
enum SftpActionArgs {
    /// List a remote directory.
    Ls { path: String },
    /// Show metadata for a remote path.
    Stat { path: String },
    /// Create a remote directory.
    Mkdir { path: String },
    /// Remove a remote file or empty directory.
    Rm { path: String },
    /// Rename or move a remote path.
    Mv { from: String, to: String },
    /// Download a remote file to a local path.
    Get { remote: String, local: PathBuf },
    /// Upload a local file to a remote path.
    Put { local: PathBuf, remote: String },
}

#[derive(Debug, Subcommand)]
enum FtpActionArgs {
    /// List a remote directory.
    Ls {
        #[arg(default_value = ".")]
        path: String,
    },
    /// Show the size of a remote file.
    Stat { path: String },
    /// Download a remote file to a local path.
    Get { remote: String, local: PathBuf },
    /// Upload a local file to a remote path.
    Put { local: PathBuf, remote: String },
    /// Create a remote directory.
    Mkdir { path: String },
    /// Remove a remote file or empty directory.
    Rm { path: String },
    /// Rename or move a remote path.
    Mv { from: String, to: String },
}

#[derive(Debug, Subcommand)]
enum ScpActionArgs {
    /// Download a remote file to a local path.
    Get { remote: String, local: PathBuf },
    /// Upload a local file to a remote path.
    Put { local: PathBuf, remote: String },
}

#[derive(Debug, Subcommand)]
enum ConfigAction {
    /// Print the effective configuration.
    Show {
        #[arg(long)]
        json: bool,
    },
    /// Print the configuration file path.
    Path,
    /// Change a setting: web.enabled <true|false>, web.port <1-65535>.
    Set { key: String, value: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("ai_crt=info")),
        )
        .compact()
        .init();

    // Double-clicking the binary (Windows Explorer, macOS Finder, a Linux file
    // manager) starts it without arguments: launch the desktop client.
    if std::env::args_os().len() == 1 {
        return desktop::run_default().await;
    }

    let cli = Cli::parse();
    match cli.command {
        Command::Serve {
            bind,
            port,
            web_root,
            profile_store,
            known_hosts,
            auth_token,
            allow_insecure_public,
            mut allowed_origin,
            update_feed,
            log_dir,
            web_enabled,
        } => {
            if allowed_origin.is_empty() {
                allowed_origin = vec![
                    "http://localhost:5173".to_owned(),
                    "http://127.0.0.1:5173".to_owned(),
                ];
            }
            let bind = bind.unwrap_or_else(|| {
                SocketAddr::from(([127, 0, 0, 1], port.unwrap_or(config::DEFAULT_WEB_PORT)))
            });
            ai_crt_server::run(ai_crt_server::ServerConfig {
                bind,
                auth_token,
                allow_insecure_public,
                web_root,
                allowed_origins: allowed_origin,
                profile_store_path: profile_store,
                known_hosts_path: known_hosts,
                update_feed,
                log_dir,
                web_enabled,
            })
            .await
        }
        Command::Desktop {
            bind,
            port,
            web_root,
            no_open,
        } => {
            let (bind, strict_bind) = resolve_desktop_bind(bind, port)?;
            desktop::run(desktop::DesktopOptions {
                bind,
                strict_bind,
                web_root,
                no_open,
            })
            .await
        }
        Command::Config { action } => match action {
            ConfigAction::Show { json } => config::show(json),
            ConfigAction::Set { key, value } => config::set(&key, &value),
            ConfigAction::Path => config::print_path(),
        },
        Command::Version => {
            println!(
                "ai-crt v{} protocol-v{}",
                env!("CARGO_PKG_VERSION"),
                ai_crt_protocol::PROTOCOL_VERSION
            );
            Ok(())
        }
        Command::InspectFrame { hex } => {
            let bytes = decode_hex(&hex)
                .map_err(anyhow::Error::msg)
                .context("frame argument must be hexadecimal")?;
            let frame = ai_crt_protocol::Frame::decode(&bytes)?;
            println!(
                "kind={:?} flags={} stream_id={} seq={} payload_len={}",
                frame.kind,
                frame.flags,
                frame.stream_id,
                frame.seq,
                frame.payload.len()
            );
            Ok(())
        }
        Command::Profiles { store, action } => match action {
            ProfilesAction::List { json } => profiles::list(&store, json),
            ProfilesAction::Export => profiles::export(&store),
            ProfilesAction::Import {
                file,
                replace,
                json,
            } => profiles::import(&store, &file, replace, json),
            ProfilesAction::Remove { id, json } => profiles::remove(&store, id, json),
        },
        Command::KnownHosts { store, action } => match action {
            KnownHostsAction::List { json } => known_hosts::list(&store, json),
            KnownHostsAction::Forget { host, port, json } => {
                known_hosts::forget(&store, &host, port, json)
            }
        },
        Command::Sftp { options, action } => {
            let options = options.into_options();
            let action = match action {
                SftpActionArgs::Ls { path } => sftp::SftpAction::Ls { path },
                SftpActionArgs::Stat { path } => sftp::SftpAction::Stat { path },
                SftpActionArgs::Mkdir { path } => sftp::SftpAction::Mkdir { path },
                SftpActionArgs::Rm { path } => sftp::SftpAction::Rm { path },
                SftpActionArgs::Mv { from, to } => sftp::SftpAction::Mv { from, to },
                SftpActionArgs::Get { remote, local } => sftp::SftpAction::Get { remote, local },
                SftpActionArgs::Put { local, remote } => sftp::SftpAction::Put { local, remote },
            };
            sftp::run(options, action).await
        }
        Command::Forward {
            options,
            locals,
            dynamics,
            remotes,
            exit_after,
        } => {
            let options = options.into_options();
            forward::run(options, &locals, &dynamics, &remotes, exit_after).await
        }
        Command::Scp { options, action } => {
            let options = options.into_options();
            let action = match action {
                ScpActionArgs::Get { remote, local } => scp::ScpAction::Get { remote, local },
                ScpActionArgs::Put { local, remote } => scp::ScpAction::Put { local, remote },
            };
            scp::run(options, action).await
        }
        Command::Sync {
            options,
            direction,
            local,
            remote,
            delete,
        } => {
            let options = options.into_options();
            let direction = if direction == "download" {
                sync::SyncDirection::Download
            } else {
                sync::SyncDirection::Upload
            };
            let json = options.json;
            sync::run(options, direction, &local, &remote, delete, json).await
        }
        Command::Shell {
            command,
            cols,
            rows,
        } => {
            let code = shell::run(command, cols, rows)?;
            if code != 0 {
                std::process::exit(code);
            }
            Ok(())
        }
        Command::Ftp {
            host,
            port,
            user,
            password,
            json,
            action,
        } => {
            ftp_command(
                &host,
                port,
                &user,
                password.as_deref().unwrap_or_default(),
                json,
                action,
            )
            .await
        }
        Command::Update { action } => match action {
            UpdateAction::Check { feed, json } => update_check(&feed, json),
            UpdateAction::Download { feed, output, json } => update_download(&feed, &output, json),
        },
        Command::Rdp { action } => match action {
            RdpAction::Doctor { json } => rdp::doctor(json),
            RdpAction::External(args) => std::process::exit(rdp::passthrough(&args)?),
        },
    }
}

/// Resolve the loopback bind address for `ai-crt desktop`.
///
/// Precedence: explicit `--bind`, explicit `--port`, then the saved
/// configuration (`web.enabled` / `web.port`). Explicit values are strict: a
/// busy port is reported instead of silently moving to another port.
fn resolve_desktop_bind(
    bind: Option<SocketAddr>,
    port: Option<u16>,
) -> anyhow::Result<(SocketAddr, bool)> {
    if let Some(bind) = bind {
        return Ok((bind, true));
    }
    if let Some(port) = port {
        if port == 0 {
            anyhow::bail!("--port must be between 1 and 65535");
        }
        return Ok((SocketAddr::from(([127, 0, 0, 1], port)), true));
    }
    let config = config::load()?;
    if !config.web.enabled {
        anyhow::bail!(
            "the embedded web service is disabled in {}; enable it with `ai-crt config set web.enabled true` or pass --port <port>",
            config::config_path()?.display()
        );
    }
    Ok((config.web_bind(), false))
}

async fn ftp_command(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    json: bool,
    action: FtpActionArgs,
) -> anyhow::Result<()> {
    if password.is_empty() {
        anyhow::bail!("an FTP password (--password or AI_CRT_FTP_PASSWORD) is required");
    }
    let mut client = ftp::FtpClient::connect(host, port).await?;
    client.login(user, password).await?;
    let result: anyhow::Result<()> = async {
        match action {
            FtpActionArgs::Ls { path } => {
                let entries = ftp::list(&mut client, &path).await?;
                if json {
                    let items: Vec<_> = entries
                        .iter()
                        .map(|entry| {
                            serde_json::json!({
                                "name": entry.name,
                                "size": entry.size,
                                "is_dir": entry.is_dir,
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else {
                    for entry in &entries {
                        let kind = if entry.is_dir { "d" } else { "-" };
                        match entry.size {
                            Some(size) => println!("{kind} {size:>10} {}", entry.name),
                            None => println!("{kind} {:>10} {}", "", entry.name),
                        }
                    }
                }
            }
            FtpActionArgs::Stat { path } => {
                let size = ftp::size(&mut client, &path).await?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "path": path,
                            "size": size,
                        }))?
                    );
                } else {
                    match size {
                        Some(size) => println!("{path}: {size} bytes"),
                        None => println!("{path}: size not reported by server"),
                    }
                }
            }
            FtpActionArgs::Get { remote, local } => {
                let bytes = ftp::get(&mut client, &remote, &local).await?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "action": "get",
                            "remote": remote,
                            "local": local.display().to_string(),
                            "bytes": bytes,
                        }))?
                    );
                } else {
                    println!("get {remote} -> {} ({bytes} bytes)", local.display());
                }
            }
            FtpActionArgs::Put { local, remote } => {
                let bytes = ftp::put(&mut client, &local, &remote).await?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "action": "put",
                            "local": local.display().to_string(),
                            "remote": remote,
                            "bytes": bytes,
                        }))?
                    );
                } else {
                    println!("put {} -> {remote} ({bytes} bytes)", local.display());
                }
            }
            FtpActionArgs::Mkdir { path } => {
                ftp::mkdir(&mut client, &path).await?;
                if json {
                    println!("{}", serde_json::json!({"action": "mkdir", "path": path}));
                } else {
                    println!("mkdir {path}");
                }
            }
            FtpActionArgs::Rm { path } => {
                match ftp::remove_file(&mut client, &path).await {
                    Ok(()) => {}
                    Err(_) => ftp::remove_dir(&mut client, &path).await?,
                }
                if json {
                    println!("{}", serde_json::json!({"action": "rm", "path": path}));
                } else {
                    println!("rm {path}");
                }
            }
            FtpActionArgs::Mv { from, to } => {
                ftp::rename(&mut client, &from, &to).await?;
                if json {
                    println!(
                        "{}",
                        serde_json::json!({"action": "mv", "from": from, "to": to})
                    );
                } else {
                    println!("mv {from} -> {to}");
                }
            }
        }
        Ok(())
    }
    .await;
    client.quit().await;
    result
}

fn update_check(feed: &str, json: bool) -> anyhow::Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    let status = ai_crt_update::check(feed, current)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }
    let (platform, arch) = ai_crt_update::target_platform();
    println!("current version: {current}");
    match status.latest_version.as_deref() {
        Some(latest) => println!("latest version:  {latest}"),
        None => println!("latest version:  unknown"),
    }
    if status.update_available {
        println!(
            "status:          update available ({current} -> {})",
            status.latest_version.as_deref().unwrap_or("?")
        );
        if let Some(url) = status.release_url.as_deref() {
            println!("release:         {url}");
        }
        if let Some(asset) = status.assets.iter().find(|asset| {
            asset.platform.as_deref() == Some(platform) && asset.arch.as_deref() == Some(arch)
        }) {
            println!("asset:           {}", asset.name);
            if let Some(url) = asset.url.as_deref() {
                println!("download:        {url}");
            }
            if let Some(sha256) = asset.sha256.as_deref() {
                println!("sha256:          {sha256}");
            }
        }
    } else {
        println!("status:          up to date");
    }
    Ok(())
}

fn update_download(feed: &str, output: &Path, json: bool) -> anyhow::Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    let status = ai_crt_update::check(feed, current)?;
    if !status.update_available {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "update_available": false,
                    "current_version": current,
                    "latest_version": status.latest_version,
                }))?
            );
        } else {
            println!("already up to date ({current})");
        }
        return Ok(());
    }
    let (platform, arch) = ai_crt_update::target_platform();
    let asset = status
        .matching_asset(platform, arch)
        .ok_or_else(|| anyhow::anyhow!("no release asset for {platform}/{arch}"))?;
    let downloaded = ai_crt_update::download_asset(asset, output)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "update_available": true,
                "current_version": current,
                "latest_version": status.latest_version,
                "asset": downloaded.asset.name,
                "path": downloaded.path.display().to_string(),
                "sha256": downloaded.sha256,
                "size": downloaded.size,
            }))?
        );
    } else {
        println!(
            "downloaded {} ({} bytes, sha256 {}) to {}",
            downloaded.asset.name,
            downloaded.size,
            downloaded.sha256,
            downloaded.path.display()
        );
    }
    Ok(())
}

fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() % 2 != 0 {
        return Err("hex input has an odd number of digits".to_owned());
    }
    let mut output = Vec::with_capacity(cleaned.len() / 2);
    let (pairs, remainder) = cleaned.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("hex input has an odd number of digits".to_owned());
    }
    for pair in pairs {
        let pair = std::str::from_utf8(pair).map_err(|_| "hex input is not ASCII")?;
        let byte = u8::from_str_radix(pair, 16).map_err(|_| format!("invalid hex byte {pair}"))?;
        output.push(byte);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_hex_with_whitespace() {
        assert_eq!(decode_hex("01 0a ff").unwrap(), vec![1, 10, 255]);
    }

    #[test]
    fn cli_parses_profiles_and_sftp_commands() {
        let cli = Cli::try_parse_from([
            "ai-crt",
            "profiles",
            "--store",
            "custom.json",
            "list",
            "--json",
        ])
        .expect("parse profiles list");
        assert!(matches!(
            cli.command,
            Command::Profiles {
                action: ProfilesAction::List { json: true },
                ..
            }
        ));

        let cli = Cli::try_parse_from([
            "ai-crt",
            "known-hosts",
            "forget",
            "example.com",
            "--port",
            "2222",
        ])
        .expect("parse known-hosts forget");
        assert!(matches!(
            cli.command,
            Command::KnownHosts {
                action: KnownHostsAction::Forget { port: 2222, .. },
                ..
            }
        ));

        let cli = Cli::try_parse_from([
            "ai-crt",
            "sftp",
            "--host",
            "example.com",
            "--user",
            "ops",
            "get",
            "/etc/hosts",
            "hosts.txt",
        ])
        .expect("parse sftp get");
        assert!(matches!(
            cli.command,
            Command::Sftp {
                action: SftpActionArgs::Get { .. },
                ..
            }
        ));

        let cli = Cli::try_parse_from([
            "ai-crt",
            "update",
            "check",
            "--feed",
            "https://example.invalid/latest.json",
            "--json",
        ])
        .expect("parse update check");
        assert!(matches!(
            cli.command,
            Command::Update {
                action: UpdateAction::Check { json: true, .. }
            }
        ));

        let cli = Cli::try_parse_from([
            "ai-crt",
            "rdp",
            "connect",
            "--server",
            "rdp.example.test:3389",
            "--no-prompt",
        ])
        .expect("parse rdp passthrough");
        match cli.command {
            Command::Rdp {
                action: RdpAction::External(args),
            } => assert_eq!(
                args,
                vec![
                    "connect",
                    "--server",
                    "rdp.example.test:3389",
                    "--no-prompt"
                ]
            ),
            other => panic!("unexpected command: {other:?}"),
        }

        let cli =
            Cli::try_parse_from(["ai-crt", "rdp", "doctor", "--json"]).expect("parse rdp doctor");
        assert!(matches!(
            cli.command,
            Command::Rdp {
                action: RdpAction::Doctor { json: true }
            }
        ));

        let cli = Cli::try_parse_from(["ai-crt", "desktop", "--port", "9000"])
            .expect("parse desktop port");
        assert!(matches!(
            cli.command,
            Command::Desktop {
                bind: None,
                port: Some(9000),
                no_open: false,
                ..
            }
        ));

        let cli = Cli::try_parse_from(["ai-crt", "serve", "--port", "9001"]).expect("parse serve");
        assert!(matches!(
            cli.command,
            Command::Serve {
                bind: None,
                port: Some(9001),
                ..
            }
        ));

        let cli = Cli::try_parse_from(["ai-crt", "config", "set", "web.port", "9123"])
            .expect("parse config set");
        match cli.command {
            Command::Config {
                action: ConfigAction::Set { key, value },
            } => {
                assert_eq!(key, "web.port");
                assert_eq!(value, "9123");
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn cli_parses_forward_command() {
        let cli = Cli::try_parse_from([
            "ai-crt",
            "forward",
            "--host",
            "example.com",
            "--user",
            "ops",
            "--local",
            "18080:10.0.0.5:80",
            "--dynamic",
            "1080",
            "--accept-new",
        ])
        .expect("parse forward");
        match cli.command {
            Command::Forward {
                locals,
                dynamics,
                exit_after,
                ..
            } => {
                assert_eq!(locals, vec!["18080:10.0.0.5:80"]);
                assert_eq!(dynamics, vec!["1080"]);
                assert_eq!(exit_after, None);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn desktop_bind_precedence_and_strictness() {
        let explicit: SocketAddr = "127.0.0.1:7000".parse().unwrap();
        assert_eq!(
            resolve_desktop_bind(Some(explicit), Some(9000)).unwrap(),
            (explicit, true)
        );
        assert_eq!(
            resolve_desktop_bind(None, Some(9000)).unwrap(),
            ("127.0.0.1:9000".parse().unwrap(), true)
        );
        assert!(resolve_desktop_bind(None, Some(0)).is_err());
    }
}
