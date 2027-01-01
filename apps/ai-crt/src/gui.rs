#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Native desktop window for AI CRT.
//!
//! Double-clicking `AI CRT.exe` (Windows) or the macOS app binary starts the
//! embedded gateway and opens the web UI inside a native WebView window
//! (WebView2 on Windows, WKWebView on macOS) instead of an external browser.
//! The gateway settings (`ai-crt config set web.enabled|web.port`, `--port`)
//! are shared with `ai-crt desktop`.

#[path = "config.rs"]
mod config;
#[allow(dead_code)]
#[path = "desktop.rs"]
mod desktop;

use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

struct GuiOptions {
    bind: Option<SocketAddr>,
    port: Option<u16>,
    web_root: Option<PathBuf>,
}

fn parse_args() -> Result<GuiOptions> {
    let mut options = GuiOptions {
        bind: None,
        port: None,
        web_root: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                let value = args.next().context("--bind requires an address")?;
                options.bind = Some(value.parse().context("invalid --bind address")?);
            }
            "--port" => {
                let value = args.next().context("--port requires a port number")?;
                options.port = Some(value.parse().context("invalid --port value")?);
            }
            "--web-root" => {
                let value = args.next().context("--web-root requires a directory")?;
                options.web_root = Some(PathBuf::from(value));
            }
            "--version" | "-V" => {
                println!("ai-crt v{}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => bail!("unknown argument {other:?}; supported: --port, --bind, --web-root"),
        }
    }
    Ok(options)
}

fn main() {
    if let Err(error) = run() {
        let message = format!("{error:#}");
        eprintln!("AI CRT: {message}");
        if let Ok(dir) = desktop::default_data_dir() {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("desktop-gui.log"), format!("{message}\n"));
        }
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let options = parse_args()?;
    let data_dir = desktop::default_data_dir()?;
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("failed to create data directory {}", data_dir.display()))?;
    let cfg = config::load()?;

    let url = match start_gateway(&options, &cfg, &data_dir) {
        Ok(url) => url,
        Err(error) => disabled_page_url(&format!("{error:#}")),
    };

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(format!("AI CRT v{}", env!("CARGO_PKG_VERSION")))
        .with_inner_size(LogicalSize::new(1280.0_f64, 820.0_f64))
        .with_min_inner_size(LogicalSize::new(820.0_f64, 560.0_f64))
        .build(&event_loop)
        .context("failed to create the desktop window")?;
    let _webview = WebViewBuilder::new()
        .with_url(&url)
        .build(&window)
        .context(
            "failed to create the embedded web view (WebView2 runtime is required on Windows)",
        )?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *control_flow = ControlFlow::Exit;
        }
    });
}

fn start_gateway(
    options: &GuiOptions,
    cfg: &config::ClientConfig,
    data_dir: &std::path::Path,
) -> Result<String> {
    let explicit = options.bind.is_some() || options.port.is_some();
    if !explicit && !cfg.web.enabled {
        bail!(
            "the embedded web service is disabled in {} (enable it with `ai-crt config set web.enabled true`, or pass --port <port>)",
            config::config_path()?.display()
        );
    }
    let (bind, strict) = if let Some(bind) = options.bind {
        (bind, true)
    } else if let Some(port) = options.port {
        if port == 0 {
            bail!("--port must be between 1 and 65535");
        }
        (SocketAddr::from(([127, 0, 0, 1], port)), true)
    } else {
        (cfg.web_bind(), false)
    };
    let web_root = desktop::resolve_web_root(options.web_root.as_deref())?;
    let bind = desktop::pick_available_bind(bind, strict)?;
    let url = format!("http://{bind}");
    let localhost = format!("http://localhost:{}", bind.port());

    let server_config = ai_crt_server::ServerConfig {
        bind,
        auth_token: None,
        allow_insecure_public: false,
        web_root,
        allowed_origins: vec![url.clone(), localhost],
        profile_store_path: data_dir.join("profiles.json"),
        known_hosts_path: data_dir.join("known_hosts.json"),
        update_feed: std::env::var("AI_CRT_UPDATE_FEED")
            .ok()
            .filter(|value| !value.trim().is_empty()),
        log_dir: std::env::var_os("AI_CRT_LOG_DIR").map(PathBuf::from),
        web_enabled: true,
    };
    std::thread::Builder::new()
        .name("ai-crt-gateway".to_owned())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("failed to start the async runtime: {error}");
                    return;
                }
            };
            runtime.block_on(async move {
                if let Err(error) = ai_crt_server::run(server_config).await {
                    eprintln!("ai-crt gateway stopped: {error:#}");
                }
            });
        })
        .context("failed to spawn the gateway thread")?;

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&bind, Duration::from_millis(300)).is_ok() {
            return Ok(url);
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    bail!("the embedded gateway did not become ready on {bind}")
}

fn disabled_page_url(message: &str) -> String {
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>AI CRT</title></head>\
         <body style=\"margin:0;background:#080d10;color:#d9e5e2;font-family:system-ui,'Segoe UI',sans-serif;\
         display:flex;align-items:center;justify-content:center;height:100vh\">\
         <div style=\"max-width:720px;padding:32px;border:1px solid #1e2e35;border-radius:12px;background:#0d1519\">\
         <h1 style=\"margin:0 0 12px;font-size:22px\">AI CRT v{version}</h1>\
         <p style=\"margin:0 0 16px;line-height:1.6;color:#f0aa78\">{message}</p>\
         <p style=\"margin:0;line-height:1.7;color:#96aaa8\">Open a terminal and run:<br>\
         <code style=\"color:#d9e5e2\">ai-crt config set web.enabled true</code><br>\
         <code style=\"color:#d9e5e2\">ai-crt config set web.port 8787</code><br>\
         or start once with <code style=\"color:#d9e5e2\">ai-crt desktop --port 8787</code>, then reopen AI CRT.</p>\
         </div></body></html>",
        version = env!("CARGO_PKG_VERSION"),
        message = escape_html(message)
    );
    let mut encoded = String::from("data:text/html;charset=utf-8,");
    for byte in html.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    encoded
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
