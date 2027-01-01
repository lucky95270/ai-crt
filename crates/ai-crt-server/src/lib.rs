mod demo;
mod files;
mod known_hosts;
mod metrics;
mod profiles;
mod update;
mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ai_crt_store::{KnownHostStore, ProfileStore};
use anyhow::{Context, Result};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use tokio::net::TcpListener;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

use crate::metrics::Metrics;

/// A 2 MiB profile export grows when JSON-encoded into the import envelope,
/// so the import route needs more room than Axum's 2 MiB default body limit.
const MAX_IMPORT_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub(crate) auth_token: Option<Arc<str>>,
    pub(crate) allowed_origins: Arc<Vec<String>>,
    pub(crate) profile_store: Arc<Mutex<ProfileStore>>,
    pub(crate) known_host_store: Arc<Mutex<KnownHostStore>>,
    pub(crate) metrics: Arc<Metrics>,
    pub(crate) update_feed: Option<Arc<str>>,
    pub(crate) update_cache: Arc<Mutex<Option<update::CachedUpdate>>>,
    pub(crate) log_dir: Option<Arc<PathBuf>>,
}

#[derive(Clone)]
pub struct ServerConfig {
    pub bind: SocketAddr,
    pub auth_token: Option<String>,
    pub allow_insecure_public: bool,
    pub web_root: PathBuf,
    pub allowed_origins: Vec<String>,
    pub profile_store_path: PathBuf,
    pub known_hosts_path: PathBuf,
    pub update_feed: Option<String>,
    /// Directory that receives raw SSH terminal output logs (one file per session).
    pub log_dir: Option<PathBuf>,
    /// Whether the browser web UI is served. When false, `/` returns 503 while
    /// the API/WebSocket remain available for native clients.
    pub web_enabled: bool,
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServerConfig")
            .field("bind", &self.bind)
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "<redacted>"),
            )
            .field("allow_insecure_public", &self.allow_insecure_public)
            .field("web_root", &self.web_root)
            .field("allowed_origins", &self.allowed_origins)
            .field("profile_store_path", &self.profile_store_path)
            .field("known_hosts_path", &self.known_hosts_path)
            .field("update_feed", &self.update_feed)
            .field("log_dir", &self.log_dir)
            .field("web_enabled", &self.web_enabled)
            .finish()
    }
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
    capabilities: [&'static str; 10],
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

    let profile_store = ProfileStore::open(&config.profile_store_path)
        .with_context(|| format!("failed to open {}", config.profile_store_path.display()))?;
    let known_host_store = KnownHostStore::open(&config.known_hosts_path)
        .with_context(|| format!("failed to open {}", config.known_hosts_path.display()))?;
    let state = AppState {
        auth_token: config.auth_token.map(Arc::<str>::from),
        allowed_origins: Arc::new(config.allowed_origins),
        profile_store: Arc::new(Mutex::new(profile_store)),
        known_host_store: Arc::new(Mutex::new(known_host_store)),
        metrics: Arc::new(Metrics::default()),
        update_feed: config.update_feed.map(Arc::<str>::from),
        update_cache: Arc::new(Mutex::new(None)),
        log_dir: config.log_dir.map(Arc::new),
    };

    let mut router = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/readyz", get(readiness))
        .route("/api/v1/info", get(info))
        .route("/metrics", get(metrics_endpoint))
        .route(
            "/api/v1/profiles",
            get(profiles::list).post(profiles::upsert),
        )
        .route(
            "/api/v1/profiles/{id}",
            axum::routing::delete(profiles::remove),
        )
        .route("/api/v1/profiles/export", get(profiles::export))
        .route(
            "/api/v1/profiles/import",
            axum::routing::post(profiles::import)
                .layer(DefaultBodyLimit::max(MAX_IMPORT_BODY_BYTES)),
        )
        .route(
            "/api/v1/known-hosts",
            get(known_hosts::list).delete(known_hosts::remove),
        )
        .route("/api/v1/update", get(update::get))
        .route("/api/v1/ws/terminal", get(ws::terminal_ws));

    if !config.web_enabled {
        router = router.fallback(web_disabled);
    } else if config.web_root.join("index.html").is_file() {
        router = router.fallback_service(ServeDir::new(&config.web_root));
    } else {
        router = router.route("/", get(root_info));
    }
    let router = router
        .with_state(state)
        .layer(middleware::from_fn(security_headers))
        .layer(TraceLayer::new_for_http());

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

#[derive(Serialize)]
struct ReadinessResponse {
    status: &'static str,
    service: &'static str,
}

async fn readiness() -> Json<ReadinessResponse> {
    Json(ReadinessResponse {
        status: "ready",
        service: "ai-crt",
    })
}

async fn metrics_endpoint(State(state): State<AppState>) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        state.metrics.render(),
    )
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
            "ssh-public-key",
            "telnet",
            "profile-store",
            "sftp",
            "metrics",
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

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    insert_security_headers(response.headers_mut());
    response
}

fn insert_security_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; \
             form-action 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob:; font-src 'self'; connect-src 'self' ws: wss:; \
             worker-src 'self'; manifest-src 'self'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
}

async fn web_disabled() -> (axum::http::StatusCode, &'static str) {
    (
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        "ai-crt web interface is disabled for this deployment (set AI_CRT_WEB_ENABLED=true or omit --web-enabled false to enable it)\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_config_debug_redacts_auth_token() {
        let config = ServerConfig {
            bind: "127.0.0.1:0".parse().expect("bind address"),
            auth_token: Some("gateway-secret-token".to_owned()),
            allow_insecure_public: false,
            web_root: PathBuf::from("web/dist"),
            allowed_origins: vec!["http://localhost:5173".to_owned()],
            profile_store_path: PathBuf::from("data/profiles.json"),
            known_hosts_path: PathBuf::from("data/known_hosts.json"),
            update_feed: None,
            log_dir: None,
            web_enabled: true,
        };
        let debug = format!("{config:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("gateway-secret-token"));
    }

    #[test]
    fn security_headers_are_applied() {
        let mut headers = HeaderMap::new();
        insert_security_headers(&mut headers);
        assert_eq!(
            headers
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|value| value.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            headers
                .get(header::X_FRAME_OPTIONS)
                .and_then(|value| value.to_str().ok()),
            Some("DENY")
        );
        assert!(headers
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("frame-ancestors 'none'")));
    }
}
