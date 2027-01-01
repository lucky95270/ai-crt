use ai_crt_store::{KnownHost, KnownHostError, KnownHostStore};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::profiles::{authorize, ApiError};
use crate::AppState;

#[derive(Serialize)]
pub(crate) struct KnownHostListResponse {
    hosts: Vec<KnownHost>,
}

#[derive(Deserialize)]
pub(crate) struct KnownHostQuery {
    host: String,
    port: u16,
}

/// Run a blocking known-host store operation off the async worker threads.
async fn run_known_hosts<T, F>(state: &AppState, operation: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&mut KnownHostStore) -> Result<T, KnownHostError> + Send + 'static,
{
    let store = std::sync::Arc::clone(&state.known_host_store);
    tokio::task::spawn_blocking(move || {
        let mut guard = store
            .lock()
            .map_err(|_| ApiError::internal("known-host store lock was poisoned"))?;
        operation(&mut guard).map_err(known_host_api_error)
    })
    .await
    .map_err(|error| ApiError::internal(format!("known-host store task failed: {error}")))?
}

pub(crate) async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<KnownHostListResponse>, ApiError> {
    authorize(&headers, &state)?;
    let hosts = run_known_hosts(&state, |store| {
        store.refresh()?;
        Ok(store.list())
    })
    .await?;
    Ok(Json(KnownHostListResponse { hosts }))
}

pub(crate) async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<KnownHostQuery>,
) -> Result<Json<KnownHost>, ApiError> {
    authorize(&headers, &state)?;
    let removed =
        run_known_hosts(&state, move |store| store.remove(&query.host, query.port)).await?;
    Ok(Json(removed))
}

fn known_host_api_error(error: KnownHostError) -> ApiError {
    let (status, code) = match &error {
        KnownHostError::Validation(_) => (StatusCode::BAD_REQUEST, "invalid_known_host"),
        KnownHostError::Json(_) => (StatusCode::BAD_REQUEST, "invalid_known_host_document"),
        KnownHostError::UnsupportedSchema(_) => {
            (StatusCode::UNPROCESSABLE_ENTITY, "unsupported_schema")
        }
        KnownHostError::NotFound { .. } => (StatusCode::NOT_FOUND, "known_host_not_found"),
        KnownHostError::Conflict { .. } => (StatusCode::CONFLICT, "host_key_mismatch"),
        KnownHostError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "store_error"),
    };
    ApiError {
        status,
        code,
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_crt_store::KnownHostStore;
    use uuid::Uuid;

    fn test_state() -> AppState {
        AppState {
            log_dir: None,
            auth_token: None,
            allowed_origins: std::sync::Arc::new(Vec::new()),
            profile_store: std::sync::Arc::new(std::sync::Mutex::new(
                ai_crt_store::ProfileStore::open(std::env::temp_dir().join(format!(
                    "ai-crt-known-hosts-api-profile-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("open profile store"),
            )),
            known_host_store: std::sync::Arc::new(std::sync::Mutex::new(
                KnownHostStore::open(std::env::temp_dir().join(format!(
                    "ai-crt-known-hosts-api-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("open known-host store"),
            )),
            metrics: std::sync::Arc::new(crate::metrics::Metrics::default()),
            update_feed: None,
            update_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    #[tokio::test]
    async fn list_and_remove_round_trip() {
        let state = test_state();
        {
            let mut store = state.known_host_store.lock().expect("lock");
            store
                .record("example.com", 2222, "SHA256:abc=")
                .expect("record");
        }
        let listed = list(State(state.clone()), HeaderMap::new())
            .await
            .expect("list");
        assert_eq!(listed.0.hosts.len(), 1);
        assert_eq!(listed.0.hosts[0].host, "example.com");
        assert_eq!(listed.0.hosts[0].fingerprint, "abc");

        let removed = remove(
            State(state.clone()),
            HeaderMap::new(),
            Query(KnownHostQuery {
                host: "EXAMPLE.COM".to_owned(),
                port: 2222,
            }),
        )
        .await
        .expect("remove");
        assert_eq!(removed.0.fingerprint, "abc");
        let listed = list(State(state.clone()), HeaderMap::new())
            .await
            .expect("list after remove");
        assert!(listed.0.hosts.is_empty());

        let missing = remove(
            State(state),
            HeaderMap::new(),
            Query(KnownHostQuery {
                host: "example.com".to_owned(),
                port: 2222,
            }),
        )
        .await
        .expect_err("missing host");
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.code, "known_host_not_found");
    }

    #[tokio::test]
    async fn invalid_query_is_rejected() {
        let state = test_state();
        let error = remove(
            State(state),
            HeaderMap::new(),
            Query(KnownHostQuery {
                host: "bad host".to_owned(),
                port: 22,
            }),
        )
        .await
        .expect_err("invalid host");
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert_eq!(error.code, "invalid_known_host");
    }
}
