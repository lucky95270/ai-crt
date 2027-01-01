use ai_crt_store::{ProfileStore, SessionProfile, StoreError};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::AppState;

#[derive(Serialize)]
pub(crate) struct ProfileListResponse {
    profiles: Vec<SessionProfile>,
}

#[derive(Deserialize)]
pub(crate) struct ImportRequest {
    json: String,
    #[serde(default)]
    replace: bool,
}

#[derive(Serialize)]
pub(crate) struct ExportResponse {
    json: String,
}

#[derive(Serialize)]
pub(crate) struct ImportResponse {
    imported: usize,
}

#[derive(Serialize)]
struct ApiErrorBody {
    code: &'static str,
    message: String,
}

#[derive(Debug)]
pub(crate) struct ApiError {
    pub(crate) status: StatusCode,
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

impl ApiError {
    pub(crate) fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            message: "a valid gateway token is required".to_owned(),
        }
    }

    pub(crate) fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "store_error",
            message: message.into(),
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        let (status, code) = match error {
            StoreError::Validation(_) => (StatusCode::BAD_REQUEST, "invalid_profile"),
            StoreError::Json(_) => (StatusCode::BAD_REQUEST, "invalid_profile_document"),
            StoreError::UnsupportedSchema(_) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "unsupported_schema")
            }
            StoreError::NotFound(_) => (StatusCode::NOT_FOUND, "profile_not_found"),
            StoreError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "store_error"),
        };
        Self {
            status,
            code,
            message: error.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ApiErrorBody {
                code: self.code,
                message: self.message,
            }),
        )
            .into_response()
    }
}

/// Run a blocking store operation (file write + fsync) off the async worker
/// threads while holding the store mutex only inside the blocking task.
async fn run_store<T, F>(state: &AppState, operation: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&mut ProfileStore) -> Result<T, StoreError> + Send + 'static,
{
    let store = std::sync::Arc::clone(&state.profile_store);
    tokio::task::spawn_blocking(move || {
        let mut guard = store
            .lock()
            .map_err(|_| ApiError::internal("profile store lock was poisoned"))?;
        operation(&mut guard).map_err(ApiError::from)
    })
    .await
    .map_err(|error| ApiError::internal(format!("profile store task failed: {error}")))?
}

pub(crate) async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ProfileListResponse>, ApiError> {
    authorize(&headers, &state)?;
    let profiles = run_store(&state, |store| {
        store.refresh()?;
        Ok(store.list())
    })
    .await?;
    Ok(Json(ProfileListResponse { profiles }))
}

pub(crate) async fn upsert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(profile): Json<SessionProfile>,
) -> Result<Json<SessionProfile>, ApiError> {
    authorize(&headers, &state)?;
    let saved = run_store(&state, move |store| store.upsert(profile)).await?;
    Ok(Json(saved))
}

pub(crate) async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<SessionProfile>, ApiError> {
    authorize(&headers, &state)?;
    let removed = run_store(&state, move |store| store.remove(id)).await?;
    Ok(Json(removed))
}

pub(crate) async fn export(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ExportResponse>, ApiError> {
    authorize(&headers, &state)?;
    let json = run_store(&state, |store| store.export_json()).await?;
    Ok(Json(ExportResponse { json }))
}

pub(crate) async fn import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ImportRequest>,
) -> Result<Json<ImportResponse>, ApiError> {
    authorize(&headers, &state)?;
    let imported = run_store(&state, move |store| {
        store.import_json(&request.json, request.replace)
    })
    .await?;
    Ok(Json(ImportResponse { imported }))
}

pub(crate) fn authorize(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    let Some(expected) = state.auth_token.as_deref() else {
        return Ok(());
    };
    if expected.is_empty() {
        return Err(ApiError::unauthorized());
    }
    let supplied = headers
        .get("x-ai-crt-token")
        .and_then(|value| value.to_str().ok())
        .or_else(|| {
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "))
        });
    let Some(supplied) = supplied else {
        return Err(ApiError::unauthorized());
    };
    if expected.len() != supplied.len()
        || !bool::from(expected.as_bytes().ct_eq(supplied.as_bytes()))
    {
        return Err(ApiError::unauthorized());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_and_header_tokens_are_accepted() {
        let state = AppState {
            log_dir: None,
            auth_token: Some(std::sync::Arc::from("token-123")),
            allowed_origins: std::sync::Arc::new(Vec::new()),
            profile_store: std::sync::Arc::new(std::sync::Mutex::new(
                ProfileStore::open(std::env::temp_dir().join(format!(
                    "ai-crt-auth-profile-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("open store"),
            )),
            known_host_store: std::sync::Arc::new(std::sync::Mutex::new(
                ai_crt_store::KnownHostStore::open(std::env::temp_dir().join(format!(
                    "ai-crt-auth-known-hosts-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("open known-host store"),
            )),
            metrics: std::sync::Arc::new(crate::metrics::Metrics::default()),
            update_feed: None,
            update_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
        };
        let mut headers = HeaderMap::new();
        assert!(authorize(&headers, &state).is_err());
        headers.insert("x-ai-crt-token", "token-123".parse().unwrap());
        assert!(authorize(&headers, &state).is_ok());
        headers.remove("x-ai-crt-token");
        headers.insert("authorization", "Bearer token-123".parse().unwrap());
        assert!(authorize(&headers, &state).is_ok());
        headers.insert("authorization", "Bearer wrong".parse().unwrap());
        assert!(authorize(&headers, &state).is_err());
    }

    #[tokio::test]
    async fn store_operations_run_through_the_blocking_pool() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-profiles-api-{}.json",
            Uuid::new_v4().simple()
        ));
        let state = AppState {
            log_dir: None,
            auth_token: None,
            allowed_origins: std::sync::Arc::new(Vec::new()),
            profile_store: std::sync::Arc::new(std::sync::Mutex::new(
                ProfileStore::open(&path).expect("open store"),
            )),
            known_host_store: std::sync::Arc::new(std::sync::Mutex::new(
                ai_crt_store::KnownHostStore::open(path.with_extension("known.json"))
                    .expect("open known-host store"),
            )),
            metrics: std::sync::Arc::new(crate::metrics::Metrics::default()),
            update_feed: None,
            update_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
        };
        let profile = SessionProfile::new(
            "生产网关",
            ai_crt_protocol::ConnectionProtocol::Ssh,
            "gw.example.com",
            22,
        );
        let saved = upsert(State(state.clone()), HeaderMap::new(), Json(profile))
            .await
            .expect("upsert");
        assert_eq!(saved.0.name, "生产网关");
        let listed = list(State(state.clone()), HeaderMap::new())
            .await
            .expect("list");
        assert_eq!(listed.0.profiles.len(), 1);
        let removed = remove(State(state.clone()), HeaderMap::new(), Path(saved.0.id))
            .await
            .expect("remove");
        assert_eq!(removed.0.id, saved.0.id);
        let _ = std::fs::remove_file(path);
    }
}
