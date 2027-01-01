use std::time::{Duration, Instant};

use ai_crt_update::UpdateStatus;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;

use crate::profiles::{authorize, ApiError};
use crate::AppState;

/// Successful feed checks are cached for this long to avoid hitting the
/// release host on every page load.
pub(crate) const UPDATE_CACHE_TTL: Duration = Duration::from_secs(600);

pub(crate) struct CachedUpdate {
    pub(crate) fetched_at: Instant,
    pub(crate) status: UpdateStatus,
}

pub(crate) async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<UpdateStatus>, ApiError> {
    authorize(&headers, &state)?;
    let current = env!("CARGO_PKG_VERSION");
    let Some(feed) = state.update_feed.clone() else {
        return Ok(Json(UpdateStatus::not_configured(current)));
    };
    {
        let cache = state
            .update_cache
            .lock()
            .map_err(|_| ApiError::internal("update cache lock was poisoned"))?;
        if let Some(cached) = cache.as_ref() {
            if cached.fetched_at.elapsed() < UPDATE_CACHE_TTL {
                return Ok(Json(cached.status.clone()));
            }
        }
    }

    let feed_url = feed.to_string();
    let current_version = current.to_owned();
    let status =
        tokio::task::spawn_blocking(move || ai_crt_update::check(&feed_url, &current_version))
            .await
            .map_err(|error| ApiError::internal(format!("update check task failed: {error}")))?
            .map_err(|error| ApiError {
                status: StatusCode::BAD_GATEWAY,
                code: "update_check_failed",
                message: error.to_string(),
            })?;

    if let Ok(mut cache) = state.update_cache.lock() {
        *cache = Some(CachedUpdate {
            fetched_at: Instant::now(),
            status: status.clone(),
        });
    }
    Ok(Json(status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_crt_store::{KnownHostStore, ProfileStore};
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    fn test_state(feed: Option<String>) -> AppState {
        let dir = std::env::temp_dir();
        AppState {
            auth_token: None,
            allowed_origins: Arc::new(Vec::new()),
            profile_store: Arc::new(Mutex::new(
                ProfileStore::open(dir.join(format!(
                    "ai-crt-update-profile-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("profile store"),
            )),
            known_host_store: Arc::new(Mutex::new(
                KnownHostStore::open(dir.join(format!(
                    "ai-crt-update-known-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("known-host store"),
            )),
            metrics: Arc::new(crate::metrics::Metrics::default()),
            update_feed: feed.map(Arc::<str>::from),
            update_cache: Arc::new(Mutex::new(None)),
            log_dir: None,
        }
    }

    #[tokio::test]
    async fn reports_not_configured_without_a_feed() {
        let state = test_state(None);
        let status = get(State(state), HeaderMap::new()).await.expect("status").0;
        assert!(!status.configured);
        assert!(!status.update_available);
        assert_eq!(status.current_version, env!("CARGO_PKG_VERSION"));
    }

    #[tokio::test]
    async fn reads_file_feed_and_caches_the_result() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-update-server-feed-{}.json",
            Uuid::new_v4().simple()
        ));
        std::fs::write(
            &path,
            r#"{"schema":1,"product":"ai-crt","version":"99.0.0","tag":"v99.0.0","release_url":"https://example.invalid/release","assets":[]}"#,
        )
        .expect("write feed");
        let state = test_state(Some(format!("file://{}", path.display())));
        let status = get(State(state.clone()), HeaderMap::new())
            .await
            .expect("status")
            .0;
        assert!(status.configured);
        assert!(status.update_available);
        assert_eq!(status.latest_version.as_deref(), Some("99.0.0"));

        // A cached result is served even after the feed file is removed.
        std::fs::remove_file(&path).expect("remove feed");
        let cached = get(State(state), HeaderMap::new())
            .await
            .expect("cached status")
            .0;
        assert_eq!(cached.latest_version.as_deref(), Some("99.0.0"));
    }
}
