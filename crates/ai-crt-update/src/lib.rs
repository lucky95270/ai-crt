//! Release update feed client.
//!
//! Reads the `latest.json` manifest published alongside every GitHub release
//! and compares its version with the running binary. The feed is fetched with
//! the platform `curl` command so the crate stays free of TLS dependencies.

use std::cmp::Ordering;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const FEED_SCHEMA: u32 = 1;
pub const PRODUCT: &str = "ai-crt";

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("update feed must be an http(s):// URL, a file:// URL, or a local file path")]
    InvalidFeed,
    #[error("failed to run curl: {0}")]
    Curl(String),
    #[error("update feed request failed: {0}")]
    Fetch(String),
    #[error("update feed is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported update feed schema {0}")]
    UnsupportedSchema(u32),
    #[error("update feed product {0:?} does not match {PRODUCT:?}")]
    WrongProduct(String),
    #[error("update feed file could not be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("the selected release asset has no download URL")]
    AssetMissingUrl,
    #[error("release asset name is unsafe: {0}")]
    UnsafeAssetName(String),
    #[error("downloaded checksum {actual} does not match the feed checksum {expected}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("no release asset matches platform {platform} and architecture {arch}")]
    NoMatchingAsset { platform: String, arch: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct UpdateFeed {
    pub schema: u32,
    pub product: String,
    pub version: String,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub release_url: Option<String>,
    #[serde(default)]
    pub assets: Vec<UpdateAsset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct UpdateAsset {
    pub name: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateStatus {
    pub configured: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub tag: Option<String>,
    pub release_url: Option<String>,
    pub published_at: Option<String>,
    pub assets: Vec<UpdateAsset>,
}

impl UpdateStatus {
    pub fn not_configured(current_version: &str) -> Self {
        Self {
            configured: false,
            current_version: current_version.to_owned(),
            latest_version: None,
            update_available: false,
            tag: None,
            release_url: None,
            published_at: None,
            assets: Vec::new(),
        }
    }

    /// Pick the best release asset for the running platform and architecture.
    /// Archive bundles (`tar.gz`, `zip`) win over distribution packages.
    pub fn matching_asset(&self, platform: &str, arch: &str) -> Option<&UpdateAsset> {
        self.assets
            .iter()
            .filter(|asset| {
                asset.platform.as_deref() == Some(platform) && asset.arch.as_deref() == Some(arch)
            })
            .min_by_key(|asset| match asset.kind.as_deref() {
                Some("tar.gz") | Some("zip") => 0,
                Some("deb") | Some("rpm") | Some("apk") | Some("aab") | Some("ipa") => 1,
                _ => 2,
            })
    }
}

#[derive(Clone, Debug)]
pub struct DownloadedAsset {
    pub asset: UpdateAsset,
    pub path: std::path::PathBuf,
    pub sha256: String,
    pub size: u64,
}

/// Download a release asset, verify its SHA-256 against the feed and move it
/// into `output_dir`.
pub fn download_asset(
    asset: &UpdateAsset,
    output_dir: &Path,
) -> Result<DownloadedAsset, UpdateError> {
    let url = asset.url.as_deref().ok_or(UpdateError::AssetMissingUrl)?;
    let name = safe_asset_name(&asset.name)?;
    std::fs::create_dir_all(output_dir)?;
    let destination = output_dir.join(&name);
    let temporary = output_dir.join(format!(".{name}.download-{}", std::process::id()));
    let result = (|| -> Result<DownloadedAsset, UpdateError> {
        if let Some(path) = local_source(url) {
            std::fs::copy(&path, &temporary)?;
        } else if url.starts_with("https://") || url.starts_with("http://") {
            let output = Command::new("curl")
                .args(["-fsSL", "--max-time", "600", "-o"])
                .arg(&temporary)
                .arg(url)
                .output()
                .map_err(|error| UpdateError::Curl(error.to_string()))?;
            if !output.status.success() {
                let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                return Err(UpdateError::Fetch(if detail.is_empty() {
                    format!("curl exited with {}", output.status)
                } else {
                    detail
                }));
            }
        } else {
            return Err(UpdateError::InvalidFeed);
        }
        let bytes = std::fs::read(&temporary)?;
        let actual = sha256_hex(&bytes);
        if let Some(expected) = asset.sha256.as_deref() {
            let expected = expected.trim().to_ascii_lowercase();
            if !expected.is_empty() && expected != actual {
                return Err(UpdateError::ChecksumMismatch { expected, actual });
            }
        }
        std::fs::rename(&temporary, &destination)?;
        Ok(DownloadedAsset {
            asset: asset.clone(),
            path: destination,
            sha256: actual,
            size: bytes.len() as u64,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn safe_asset_name(name: &str) -> Result<String, UpdateError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.chars().any(char::is_control)
    {
        return Err(UpdateError::UnsafeAssetName(name.to_owned()));
    }
    Ok(name.to_owned())
}

fn local_source(url: &str) -> Option<String> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some(path.to_owned());
    }
    if !url.contains("://") && Path::new(url).is_file() {
        return Some(url.to_owned());
    }
    None
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Fetch and validate an update feed.
///
/// Supported sources: `https://` / `http://` (via `curl`), `file://` URLs and
/// plain local paths (useful for tests and offline mirrors).
pub fn fetch_feed(feed: &str) -> Result<UpdateFeed, UpdateError> {
    let feed = feed.trim();
    if feed.is_empty() {
        return Err(UpdateError::InvalidFeed);
    }
    let body = if let Some(path) = feed.strip_prefix("file://") {
        std::fs::read_to_string(path)?
    } else if feed.starts_with("https://") || feed.starts_with("http://") {
        fetch_with_curl(feed)?
    } else if Path::new(feed).is_file() {
        std::fs::read_to_string(feed)?
    } else {
        return Err(UpdateError::InvalidFeed);
    };
    let parsed: UpdateFeed = serde_json::from_str(&body)?;
    if parsed.schema != FEED_SCHEMA {
        return Err(UpdateError::UnsupportedSchema(parsed.schema));
    }
    if parsed.product != PRODUCT {
        return Err(UpdateError::WrongProduct(parsed.product));
    }
    Ok(parsed)
}

fn fetch_with_curl(url: &str) -> Result<String, UpdateError> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "15",
            "-H",
            "Accept: application/json",
        ])
        .arg(url)
        .output()
        .map_err(|error| UpdateError::Curl(error.to_string()))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(UpdateError::Fetch(if detail.is_empty() {
            format!("curl exited with {}", output.status)
        } else {
            detail
        }));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| UpdateError::Fetch(format!("feed is not UTF-8: {error}")))
}

/// Check the configured feed against `current_version`.
pub fn check(feed: &str, current_version: &str) -> Result<UpdateStatus, UpdateError> {
    let parsed = fetch_feed(feed)?;
    Ok(status_from_feed(parsed, current_version))
}

pub fn status_from_feed(feed: UpdateFeed, current_version: &str) -> UpdateStatus {
    let update_available = is_newer(&feed.version, current_version);
    UpdateStatus {
        configured: true,
        current_version: current_version.to_owned(),
        latest_version: Some(feed.version),
        update_available,
        tag: feed.tag,
        release_url: feed.release_url,
        published_at: feed.published_at,
        assets: feed.assets,
    }
}

/// True when `candidate` is a newer release than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) == Ordering::Greater
}

/// Compare two `major.minor.patch[-prerelease][+build]` versions with an
/// optional leading `v`.
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let (left_core, left_pre) = split_version(left);
    let (right_core, right_pre) = split_version(right);
    let max_len = left_core.len().max(right_core.len());
    for index in 0..max_len {
        let left_part = left_core.get(index).copied().unwrap_or(0);
        let right_part = right_core.get(index).copied().unwrap_or(0);
        match left_part.cmp(&right_part) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    match (left_pre, right_pre) {
        (None, None) => Ordering::Equal,
        // A release is newer than any prerelease of the same core version.
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left_pre), Some(right_pre)) => left_pre.cmp(&right_pre),
    }
}

fn split_version(version: &str) -> (Vec<u64>, Option<String>) {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_owned())),
        None => (without_build, None),
    };
    let parts = core
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect();
    (parts, prerelease)
}

/// Platform and architecture label of the running binary (for picking a
/// matching asset from the feed).
pub fn target_platform() -> (&'static str, &'static str) {
    let platform = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "arm") {
        "arm"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "unknown"
    };
    (platform, arch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn compares_semantic_versions() {
        assert_eq!(compare_versions("0.2.0", "0.2.0"), Ordering::Equal);
        assert_eq!(compare_versions("v0.2.0", "0.1.9"), Ordering::Greater);
        assert_eq!(compare_versions("0.10.0", "0.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("1.0.0", "1.0.0-rc1"), Ordering::Greater);
        assert_eq!(
            compare_versions("1.0.0-rc1", "1.0.0-beta2"),
            Ordering::Greater
        );
        assert_eq!(compare_versions("0.1.0", "0.2.0"), Ordering::Less);
        assert!(is_newer("0.3.0", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0"));
    }

    #[test]
    fn reads_file_feeds_and_rejects_invalid_documents() {
        let path =
            std::env::temp_dir().join(format!("ai-crt-update-feed-{}.json", std::process::id()));
        let document = serde_json::json!({
            "schema": 1,
            "product": "ai-crt",
            "version": "0.3.0",
            "tag": "v0.3.0",
            "release_url": "https://github.com/lucky95270/ai-crt/releases/tag/v0.3.0",
            "assets": [
                {"name": "ai-crt_0.3.0_linux_x86_64.tar.gz", "platform": "linux", "arch": "x86_64", "kind": "tar.gz", "sha256": "abc"}
            ]
        });
        fs::write(&path, document.to_string()).expect("write feed");
        let feed_url = format!("file://{}", path.display());
        let status = check(&feed_url, "0.2.0").expect("check feed");
        assert!(status.configured);
        assert!(status.update_available);
        assert_eq!(status.latest_version.as_deref(), Some("0.3.0"));
        assert_eq!(status.assets.len(), 1);

        let plain_path = path.display().to_string();
        assert!(
            check(&plain_path, "0.3.0")
                .expect("check plain path")
                .configured
        );
        assert!(
            !check(&plain_path, "0.3.0")
                .expect("check plain path")
                .update_available
        );

        let wrong_product = path.with_extension("wrong.json");
        fs::write(
            &wrong_product,
            r#"{"schema":1,"product":"other","version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(matches!(
            fetch_feed(&format!("file://{}", wrong_product.display())),
            Err(UpdateError::WrongProduct(_))
        ));

        let bad_schema = path.with_extension("schema.json");
        fs::write(
            &bad_schema,
            r#"{"schema":9,"product":"ai-crt","version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(matches!(
            fetch_feed(&format!("file://{}", bad_schema.display())),
            Err(UpdateError::UnsupportedSchema(9))
        ));

        assert!(matches!(
            fetch_feed("ftp://example.com/feed"),
            Err(UpdateError::InvalidFeed)
        ));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&wrong_product);
        let _ = fs::remove_file(&bad_schema);
    }

    #[test]
    fn target_platform_is_non_empty() {
        let (platform, arch) = target_platform();
        assert!(!platform.is_empty());
        assert!(!arch.is_empty());
    }

    #[test]
    fn downloads_and_verifies_assets() {
        let dir =
            std::env::temp_dir().join(format!("ai-crt-update-download-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let payload = b"ai-crt release payload";
        let source = dir.join("asset.bin");
        fs::write(&source, payload).unwrap();
        let asset = UpdateAsset {
            name: "ai-crt_0.3.0_linux_x86_64.tar.gz".to_owned(),
            platform: Some("linux".to_owned()),
            arch: Some("x86_64".to_owned()),
            kind: Some("tar.gz".to_owned()),
            url: Some(format!("file://{}", source.display())),
            sha256: Some(sha256_hex(payload)),
            size: Some(payload.len() as u64),
        };
        let out = dir.join("out");
        let downloaded = download_asset(&asset, &out).expect("download");
        assert_eq!(fs::read(&downloaded.path).unwrap(), payload);
        assert_eq!(downloaded.sha256, sha256_hex(payload));

        let mut bad = asset.clone();
        bad.sha256 = Some("00".repeat(32));
        assert!(matches!(
            download_asset(&bad, &out),
            Err(UpdateError::ChecksumMismatch { .. })
        ));
        let mut unsafe_name = asset.clone();
        unsafe_name.name = "../escape.bin".to_owned();
        assert!(matches!(
            download_asset(&unsafe_name, &out),
            Err(UpdateError::UnsafeAssetName(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn selects_archive_over_distribution_packages() {
        let asset = |name: &str, platform: &str, arch: &str, kind: &str| UpdateAsset {
            name: name.to_owned(),
            platform: Some(platform.to_owned()),
            arch: Some(arch.to_owned()),
            kind: Some(kind.to_owned()),
            url: None,
            sha256: None,
            size: None,
        };
        let status = UpdateStatus {
            configured: true,
            current_version: "0.2.0".to_owned(),
            latest_version: Some("0.3.0".to_owned()),
            update_available: true,
            tag: None,
            release_url: None,
            published_at: None,
            assets: vec![
                asset("a.deb", "linux", "x86_64", "deb"),
                asset("a.tar.gz", "linux", "x86_64", "tar.gz"),
                asset("a.zip", "windows", "x86_64", "zip"),
            ],
        };
        assert_eq!(
            status
                .matching_asset("linux", "x86_64")
                .and_then(|asset| asset.kind.as_deref()),
            Some("tar.gz")
        );
        assert_eq!(
            status
                .matching_asset("windows", "x86_64")
                .and_then(|asset| asset.kind.as_deref()),
            Some("zip")
        );
        assert!(status.matching_asset("linux", "aarch64").is_none());
    }
}
