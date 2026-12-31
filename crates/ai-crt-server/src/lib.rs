mod demo;
mod files;
mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use tokio::net::TcpListener;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct AppState {
    pub(crate) auth_token: Option<Arc<str>>,
    pub(crate) allowed_origins: Arc<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub bind: SocketAddr,
    pub auth_token: Option<String>,
    pub allow_insecure_public: bool,
    pub web_root: PathBuf,
    pub allowed_origins: Vec<String>,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct InfoResponse {
    name: &'static str,
    version: &'static str,
    protocol_version: u8,
    capabilities: [&'static str; 5],
    platforms: [&'static str; 7],
}

pub async fn run(config: ServerConfig) -> Result<()> {
    if !config.bind.ip().is_loopback()
        && config.auth_token.is_none()
        && !config.allow_insecure_public
    {
        anyhow::bail!(
            "refusing to bind a non-loopback address without AI_CRT_AUTH_TOKEN; \
             set a strong token or pass --allow-insecure-public for isolated development"
        );
    }

    let state = AppState {
        auth_token: config.auth_token.map(Arc::<str>::from),
        allowed_origins: Arc::new(config.allowed_origins),
    };

    let mut router = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/info", get(info))
        .route("/api/v1/ws/terminal", get(ws::terminal_ws))
        .with_state(state)
        .layer(TraceLayer::new_for_http());

    if config.web_root.join("index.html").is_file() {
        router = router.fallback_service(ServeDir::new(&config.web_root));
    } else {
        router = router.route("/", get(root_info));
    }

    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("failed to bind {}", config.bind))?;
    tracing::info!(address = %config.bind, "ai-crt gateway listening");

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP server failed")
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "ai-crt",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn info() -> Json<InfoResponse> {
    Json(InfoResponse {
        name: "ai-crt",
        version: env!("CARGO_PKG_VERSION"),
        protocol_version: ai_crt_protocol::PROTOCOL_VERSION,
        capabilities: [
            "ssh2",
            "websocket-terminal",
            "demo-terminal",
            "host-key-verification",
            "web-ui",
        ],
        platforms: [
            "windows",
            "linux",
            "macos",
            "android",
            "ios",
            "harmonyos",
            "web",
        ],
    })
}

async fn root_info() -> (StatusCode, &'static str) {
    (
        StatusCode::OK,
        "ai-crt gateway is running; build web/ to enable the browser UI\n",
    )
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
