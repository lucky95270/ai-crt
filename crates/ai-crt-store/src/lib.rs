use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ai_crt_protocol::{ConnectionProtocol, HostKeyPolicy, SshAuthMethod};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

const STORE_SCHEMA: u32 = 1;
const KNOWN_HOST_SCHEMA: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionProfile {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub protocol: ConnectionProtocol,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub auth_method: SshAuthMethod,
    #[serde(default)]
    pub host_key_policy: HostKeyPolicy,
    #[serde(default)]
    pub expected_fingerprint: Option<String>,
    #[serde(default = "default_terminal")]
    pub terminal: String,
    #[serde(default = "default_cols")]
    pub cols: u32,
    #[serde(default = "default_rows")]
    pub rows: u32,
    pub created_unix: u64,
    pub updated_unix: u64,
}

impl SessionProfile {
    pub fn new(
        name: impl Into<String>,
        protocol: ConnectionProtocol,
        host: impl Into<String>,
        port: u16,
    ) -> Self {
        let now = unix_now();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            folder: None,
            tags: Vec::new(),
            protocol,
            host: host.into(),
            port,
            username: String::new(),
            auth_method: SshAuthMethod::Password,
            host_key_policy: HostKeyPolicy::Strict,
            expected_fingerprint: None,
            terminal: default_terminal(),
            cols: default_cols(),
            rows: default_rows(),
            created_unix: now,
            updated_unix: now,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileDocument {
    pub schema: u32,
    #[serde(default)]
    pub profiles: Vec<SessionProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownHost {
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
    pub recorded_unix: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownHostDocument {
    pub schema: u32,
    #[serde(default)]
    pub hosts: Vec<KnownHost>,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("profile store I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("profile store JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported profile schema {0}")]
    UnsupportedSchema(u32),
    #[error("profile validation failed: {0}")]
    Validation(&'static str),
    #[error("profile {0} was not found")]
    NotFound(Uuid),
}

#[derive(Debug, Error)]
pub enum KnownHostError {
    #[error("known-host store I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("known-host store JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported known-host schema {0}")]
    UnsupportedSchema(u32),
    #[error("known-host validation failed: {0}")]
    Validation(&'static str),
    #[error("host key for {host}:{port} does not match the recorded fingerprint")]
    Conflict { host: String, port: u16 },
    #[error("no host key is recorded for {host}:{port}")]
    NotFound { host: String, port: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileSignature {
    len: u64,
    modified: Option<SystemTime>,
}

fn file_signature(path: &Path) -> Option<FileSignature> {
    let metadata = fs::metadata(path).ok()?;
    Some(FileSignature {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

#[derive(Clone, Debug)]
pub struct ProfileStore {
    path: PathBuf,
    profiles: BTreeMap<Uuid, SessionProfile>,
    signature: Option<FileSignature>,
}

impl ProfileStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        let signature = file_signature(&path);
        if !path.exists() {
            return Ok(Self {
                path,
                profiles: BTreeMap::new(),
                signature,
            });
        }
        let input = fs::read_to_string(&path)?;
        let document: ProfileDocument = serde_json::from_str(&input)?;
        if document.schema != STORE_SCHEMA {
            return Err(StoreError::UnsupportedSchema(document.schema));
        }
        let mut profiles = BTreeMap::new();
        for profile in document.profiles {
            validate_profile(&profile)?;
            profiles.insert(profile.id, profile);
        }
        Ok(Self {
            path,
            profiles,
            signature,
        })
    }

    /// Reload the file when another process (for example the `ai-crt` CLI)
    /// changed it since this store last read or wrote it.
    pub fn refresh(&mut self) -> Result<(), StoreError> {
        let current = file_signature(&self.path);
        if current == self.signature {
            return Ok(());
        }
        let Some(_) = current else {
            self.profiles.clear();
            self.signature = None;
            return Ok(());
        };
        let input = fs::read_to_string(&self.path)?;
        let document: ProfileDocument = serde_json::from_str(&input)?;
        if document.schema != STORE_SCHEMA {
            return Err(StoreError::UnsupportedSchema(document.schema));
        }
        let mut profiles = BTreeMap::new();
        for profile in document.profiles {
            validate_profile(&profile)?;
            profiles.insert(profile.id, profile);
        }
        self.profiles = profiles;
        self.signature = current;
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn list(&self) -> Vec<SessionProfile> {
        self.profiles.values().cloned().collect()
    }

    pub fn get(&self, id: Uuid) -> Option<&SessionProfile> {
        self.profiles.get(&id)
    }

    pub fn upsert(&mut self, mut profile: SessionProfile) -> Result<SessionProfile, StoreError> {
        validate_profile(&profile)?;
        self.refresh()?;
        let now = unix_now();
        if let Some(existing) = self.profiles.get(&profile.id) {
            profile.created_unix = existing.created_unix;
        } else if profile.created_unix == 0 {
            profile.created_unix = now;
        }
        profile.updated_unix = now;
        let mut profiles = self.profiles.clone();
        profiles.insert(profile.id, profile.clone());
        self.commit(profiles)?;
        Ok(profile)
    }

    pub fn remove(&mut self, id: Uuid) -> Result<SessionProfile, StoreError> {
        self.refresh()?;
        let mut profiles = self.profiles.clone();
        let removed = profiles.remove(&id).ok_or(StoreError::NotFound(id))?;
        self.commit(profiles)?;
        Ok(removed)
    }

    pub fn export_json(&mut self) -> Result<String, StoreError> {
        self.refresh()?;
        Ok(serde_json::to_string_pretty(&ProfileDocument {
            schema: STORE_SCHEMA,
            profiles: self.list(),
        })?)
    }

    pub fn import_json(&mut self, input: &str, replace: bool) -> Result<usize, StoreError> {
        self.refresh()?;
        let document: ProfileDocument = serde_json::from_str(input)?;
        if document.schema != STORE_SCHEMA {
            return Err(StoreError::UnsupportedSchema(document.schema));
        }
        let mut seen = std::collections::BTreeSet::new();
        for profile in &document.profiles {
            validate_profile(profile)?;
            if !seen.insert(profile.id) {
                return Err(StoreError::Validation(
                    "profile identifiers must be unique within an import",
                ));
            }
        }
        let mut profiles = if replace {
            BTreeMap::new()
        } else {
            self.profiles.clone()
        };
        let count = document.profiles.len();
        for profile in document.profiles {
            profiles.insert(profile.id, profile);
        }
        self.commit(profiles)?;
        Ok(count)
    }

    fn commit(&mut self, profiles: BTreeMap<Uuid, SessionProfile>) -> Result<(), StoreError> {
        self.persist_snapshot(&profiles)?;
        self.profiles = profiles;
        self.signature = file_signature(&self.path);
        Ok(())
    }

    fn persist_snapshot(
        &self,
        profiles: &BTreeMap<Uuid, SessionProfile>,
    ) -> Result<(), StoreError> {
        let document = ProfileDocument {
            schema: STORE_SCHEMA,
            profiles: profiles.values().cloned().collect(),
        };
        let json = serde_json::to_string_pretty(&document)?;
        atomic_write(&self.path, json.as_bytes())?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct KnownHostStore {
    path: PathBuf,
    hosts: BTreeMap<(String, u16), KnownHost>,
    signature: Option<FileSignature>,
}

fn load_known_hosts(path: &Path) -> Result<BTreeMap<(String, u16), KnownHost>, KnownHostError> {
    let input = fs::read_to_string(path)?;
    let document: KnownHostDocument = serde_json::from_str(&input)?;
    if document.schema != KNOWN_HOST_SCHEMA {
        return Err(KnownHostError::UnsupportedSchema(document.schema));
    }
    let mut hosts = BTreeMap::new();
    for mut host in document.hosts {
        let key = validate_known_host(&host)?;
        host.host = key.0.clone();
        host.fingerprint = normalize_fingerprint(&host.fingerprint);
        if hosts.insert(key, host).is_some() {
            return Err(KnownHostError::Validation(
                "known-host entries must be unique",
            ));
        }
    }
    Ok(hosts)
}

impl KnownHostStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, KnownHostError> {
        let path = path.as_ref().to_path_buf();
        let signature = file_signature(&path);
        if !path.exists() {
            return Ok(Self {
                path,
                hosts: BTreeMap::new(),
                signature,
            });
        }
        let hosts = load_known_hosts(&path)?;
        Ok(Self {
            path,
            hosts,
            signature,
        })
    }

    /// Reload the file when another process (for example the `ai-crt` CLI)
    /// changed it since this store last read or wrote it.
    pub fn refresh(&mut self) -> Result<(), KnownHostError> {
        let current = file_signature(&self.path);
        if current == self.signature {
            return Ok(());
        }
        let Some(_) = current else {
            self.hosts.clear();
            self.signature = None;
            return Ok(());
        };
        self.hosts = load_known_hosts(&self.path)?;
        self.signature = current;
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn list(&self) -> Vec<KnownHost> {
        self.hosts.values().cloned().collect()
    }

    pub fn get(&self, host: &str, port: u16) -> Option<&KnownHost> {
        let key = known_host_key(host, port).ok()?;
        self.hosts.get(&key)
    }

    pub fn record(
        &mut self,
        host: &str,
        port: u16,
        fingerprint: &str,
    ) -> Result<KnownHost, KnownHostError> {
        self.refresh()?;
        let key = known_host_key(host, port)?;
        let normalized = normalize_fingerprint(fingerprint);
        if normalized.is_empty()
            || normalized.len() > 512
            || normalized.chars().any(char::is_control)
        {
            return Err(KnownHostError::Validation(
                "host fingerprint must contain 1-512 printable characters",
            ));
        }
        if let Some(existing) = self.hosts.get(&key) {
            if existing.fingerprint == normalized {
                return Ok(existing.clone());
            }
            return Err(KnownHostError::Conflict { host: key.0, port });
        }
        let entry = KnownHost {
            host: key.0.clone(),
            port,
            fingerprint: normalized,
            recorded_unix: unix_now(),
        };
        let mut hosts = self.hosts.clone();
        hosts.insert(key, entry.clone());
        self.commit(hosts)?;
        Ok(entry)
    }

    pub fn remove(&mut self, host: &str, port: u16) -> Result<KnownHost, KnownHostError> {
        self.refresh()?;
        let key = known_host_key(host, port)?;
        let mut hosts = self.hosts.clone();
        let removed = hosts.remove(&key).ok_or_else(|| KnownHostError::NotFound {
            host: key.0.clone(),
            port,
        })?;
        self.commit(hosts)?;
        Ok(removed)
    }

    fn commit(&mut self, hosts: BTreeMap<(String, u16), KnownHost>) -> Result<(), KnownHostError> {
        let document = KnownHostDocument {
            schema: KNOWN_HOST_SCHEMA,
            hosts: hosts.values().cloned().collect(),
        };
        let json = serde_json::to_string_pretty(&document)?;
        atomic_write(&self.path, json.as_bytes())?;
        self.hosts = hosts;
        self.signature = file_signature(&self.path);
        Ok(())
    }
}

fn validate_known_host(host: &KnownHost) -> Result<(String, u16), KnownHostError> {
    let key = known_host_key(&host.host, host.port)?;
    let normalized = normalize_fingerprint(&host.fingerprint);
    if normalized.is_empty() || normalized.len() > 512 || normalized.chars().any(char::is_control) {
        return Err(KnownHostError::Validation(
            "host fingerprint must contain 1-512 printable characters",
        ));
    }
    Ok(key)
}

fn known_host_key(host: &str, port: u16) -> Result<(String, u16), KnownHostError> {
    if host.is_empty()
        || host.chars().count() > 255
        || host
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(KnownHostError::Validation(
            "host must be 1-255 non-whitespace characters",
        ));
    }
    if port == 0 {
        return Err(KnownHostError::Validation(
            "host port must be between 1 and 65535",
        ));
    }
    Ok((host.to_ascii_lowercase(), port))
}

fn normalize_fingerprint(input: &str) -> String {
    input
        .trim()
        .strip_prefix("SHA256:")
        .unwrap_or(input.trim())
        .trim_end_matches('=')
        .to_owned()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("store.json");
    let temporary_path = path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        Uuid::new_v4().simple()
    ));
    let result = (|| -> Result<(), std::io::Error> {
        let mut temporary = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temporary_path, fs::Permissions::from_mode(0o600))?;
        }
        temporary.write_all(bytes)?;
        temporary.sync_all()?;
        drop(temporary);
        fs::rename(&temporary_path, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

fn validate_profile(profile: &SessionProfile) -> Result<(), StoreError> {
    if profile.id.is_nil() {
        return Err(StoreError::Validation("profile identifier must not be nil"));
    }
    if profile.name.trim().is_empty()
        || profile.name.chars().count() > 256
        || profile.name.chars().any(char::is_control)
    {
        return Err(StoreError::Validation(
            "profile name must contain 1-256 characters without control characters",
        ));
    }
    if profile.host.is_empty()
        || profile.host.chars().count() > 255
        || profile
            .host
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(StoreError::Validation(
            "profile host must be 1-255 non-whitespace characters",
        ));
    }
    if profile.port == 0 {
        return Err(StoreError::Validation(
            "profile port must be between 1 and 65535",
        ));
    }
    if profile.username.chars().count() > 255
        || profile.username.chars().any(char::is_control)
        || profile.folder.as_deref().is_some_and(|folder| {
            folder.chars().count() > 256 || folder.chars().any(char::is_control)
        })
        || profile.tags.len() > 64
        || profile.tags.iter().any(|tag| {
            tag.is_empty() || tag.chars().count() > 64 || tag.chars().any(char::is_control)
        })
    {
        return Err(StoreError::Validation(
            "profile username, folder, or tags exceed their limits",
        ));
    }
    if profile.terminal.is_empty()
        || profile.terminal.len() > 128
        || profile
            .terminal
            .bytes()
            .any(|byte| !(0x21..=0x7e).contains(&byte))
    {
        return Err(StoreError::Validation(
            "profile terminal must contain 1-128 printable ASCII characters",
        ));
    }
    if !(1..=1024).contains(&profile.cols) || !(1..=1024).contains(&profile.rows) {
        return Err(StoreError::Validation(
            "profile terminal dimensions must be between 1 and 1024",
        ));
    }
    if profile
        .expected_fingerprint
        .as_deref()
        .is_some_and(|fingerprint| {
            let trimmed = fingerprint.trim();
            let normalized = trimmed
                .strip_prefix("SHA256:")
                .unwrap_or(trimmed)
                .trim_end_matches('=');
            normalized.is_empty()
                || fingerprint.len() > 512
                || fingerprint.chars().any(char::is_control)
        })
    {
        return Err(StoreError::Validation(
            "profile host-key fingerprint is invalid or too long",
        ));
    }
    Ok(())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn default_terminal() -> String {
    "xterm-256color".to_owned()
}

fn default_cols() -> u32 {
    120
}

fn default_rows() -> u32 {
    36
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_and_reloads_profiles_without_secrets() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-profile-store-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = ProfileStore::open(&path).expect("open store");
        let mut profile = SessionProfile::new(
            "prod gateway",
            ConnectionProtocol::Ssh,
            "gateway.example.com",
            22,
        );
        profile.username = "ops".to_owned();
        profile.folder = Some("Production".to_owned());
        profile.tags = vec!["ssh".to_owned(), "prod".to_owned()];
        let saved = store.upsert(profile.clone()).expect("save profile");
        assert_eq!(saved.id, profile.id);

        let raw = fs::read_to_string(&path).expect("read store");
        let document: serde_json::Value = serde_json::from_str(&raw).expect("parse store");
        let stored = &document["profiles"][0];
        assert!(stored.get("password").is_none());
        assert!(stored.get("private_key").is_none());
        assert!(stored.get("passphrase").is_none());

        let reloaded = ProfileStore::open(&path).expect("reload store");
        assert_eq!(reloaded.list(), vec![saved]);
        fs::remove_file(path).expect("cleanup");
    }

    #[test]
    fn imports_and_exports_open_json_documents() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-profile-import-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = ProfileStore::open(&path).expect("open store");
        let profile = SessionProfile::new("telnet lab", ConnectionProtocol::Telnet, "10.0.0.5", 23);
        store.upsert(profile).expect("save profile");
        let exported = store.export_json().expect("export");
        let document: serde_json::Value = serde_json::from_str(&exported).expect("json");
        assert_eq!(document["schema"], STORE_SCHEMA);
        assert_eq!(document["profiles"].as_array().unwrap().len(), 1);

        let mut imported = ProfileStore::open(path.with_extension("imported.json")).expect("open");
        assert_eq!(imported.import_json(&exported, true).expect("import"), 1);
        assert_eq!(imported.list().len(), 1);
        fs::remove_file(&path).expect("cleanup");
        fs::remove_file(path.with_extension("imported.json")).expect("cleanup imported");
    }

    #[test]
    fn rejects_invalid_profiles_and_schema() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-profile-invalid-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = ProfileStore::open(&path).expect("open store");
        let mut profile = SessionProfile::new("bad", ConnectionProtocol::Ssh, "host", 22);
        profile.host = "bad host".to_owned();
        assert!(matches!(
            store.upsert(profile),
            Err(StoreError::Validation(_))
        ));
        let invalid = r#"{"schema":99,"profiles":[]}"#;
        assert!(matches!(
            store.import_json(invalid, false),
            Err(StoreError::UnsupportedSchema(99))
        ));
    }

    #[test]
    fn accepts_localized_names_and_rejects_control_or_empty_fingerprints() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-profile-localized-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = ProfileStore::open(&path).expect("open store");
        let mut profile = SessionProfile::new(
            "生产网关".repeat(30),
            ConnectionProtocol::Ssh,
            "gw.example.com",
            22,
        );
        profile.folder = Some("生产环境".to_owned());
        profile.tags = vec!["运维".to_owned()];
        let saved = store.upsert(profile).expect("localized profile");
        assert_eq!(saved.name.chars().count(), 120);

        let mut control = SessionProfile::new("bad\nname", ConnectionProtocol::Ssh, "host", 22);
        assert!(matches!(
            store.upsert(control.clone()),
            Err(StoreError::Validation(_))
        ));
        control.name = "ok".to_owned();
        control.expected_fingerprint = Some("SHA256:".to_owned());
        assert!(matches!(
            store.upsert(control.clone()),
            Err(StoreError::Validation(_))
        ));
        control.expected_fingerprint = Some("SHA256:abc=".to_owned());
        assert!(store.upsert(control).is_ok());
        fs::remove_file(path).expect("cleanup");
    }

    #[test]
    fn failed_commit_keeps_memory_state_and_removes_temporary_file() {
        let path =
            std::env::temp_dir().join(format!("ai-crt-profile-commit-{}", Uuid::new_v4().simple()));
        let mut store = ProfileStore::open(&path).expect("open store");
        fs::create_dir(&path).expect("create blocking directory");
        let profile = SessionProfile::new("prod", ConnectionProtocol::Ssh, "host", 22);
        assert!(matches!(store.upsert(profile), Err(StoreError::Io(_))));
        assert!(store.list().is_empty());
        let leftovers = fs::read_dir(path.parent().expect("temp parent"))
            .expect("read temp parent")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".ai-crt-profile-commit-")
                    && entry.file_name().to_string_lossy().ends_with(".tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        fs::remove_dir(path).expect("cleanup");
    }

    #[test]
    fn rejects_duplicate_identifiers_without_mutating_store() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-profile-duplicate-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = ProfileStore::open(&path).expect("open store");
        let profile = SessionProfile::new("one", ConnectionProtocol::Ssh, "host", 22);
        let document = serde_json::json!({
            "schema": STORE_SCHEMA,
            "profiles": [profile, profile],
        });
        assert!(matches!(
            store.import_json(&document.to_string(), true),
            Err(StoreError::Validation(_))
        ));
        assert!(store.list().is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn known_hosts_persist_normalize_and_reject_changed_keys() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-known-hosts-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = KnownHostStore::open(&path).expect("open known hosts");
        let saved = store
            .record("Example.COM", 2222, "SHA256:abc=")
            .expect("record host key");
        assert_eq!(saved.host, "example.com");
        assert_eq!(saved.fingerprint, "abc");
        assert_eq!(
            store
                .record("example.com", 2222, "abc")
                .expect("matching key"),
            saved
        );
        assert!(matches!(
            store.record("example.com", 2222, "different"),
            Err(KnownHostError::Conflict { .. })
        ));

        let reloaded = KnownHostStore::open(&path).expect("reload known hosts");
        assert_eq!(reloaded.list(), vec![saved.clone()]);
        let mut mutable = reloaded;
        assert_eq!(
            mutable.remove("EXAMPLE.COM", 2222).expect("remove host"),
            saved
        );
        assert!(mutable.list().is_empty());
        fs::remove_file(path).expect("cleanup");
    }

    #[test]
    fn failed_known_host_commit_preserves_state_and_cleans_temp_file() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-known-host-commit-{}",
            Uuid::new_v4().simple()
        ));
        let mut store = KnownHostStore::open(&path).expect("open known hosts");
        fs::create_dir(&path).expect("create blocking directory");
        assert!(matches!(
            store.record("host.example.com", 22, "fingerprint"),
            Err(KnownHostError::Io(_))
        ));
        assert!(store.list().is_empty());
        let leftovers = fs::read_dir(path.parent().expect("temp parent"))
            .expect("read temp parent")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".ai-crt-known-host-commit-")
                    && entry.file_name().to_string_lossy().ends_with(".tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        fs::remove_dir(path).expect("cleanup");
    }

    #[test]
    fn refreshes_when_another_writer_changes_the_files() {
        let profile_path = std::env::temp_dir().join(format!(
            "ai-crt-profile-refresh-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut gateway = ProfileStore::open(&profile_path).expect("open gateway store");
        let mut cli = ProfileStore::open(&profile_path).expect("open cli store");
        gateway
            .upsert(SessionProfile::new(
                "first",
                ConnectionProtocol::Ssh,
                "a.example.com",
                22,
            ))
            .expect("gateway write");
        cli.upsert(SessionProfile::new(
            "second profile with a longer name",
            ConnectionProtocol::Ssh,
            "b.example.com",
            22,
        ))
        .expect("cli write");
        gateway
            .upsert(SessionProfile::new(
                "third",
                ConnectionProtocol::Ssh,
                "c.example.com",
                22,
            ))
            .expect("gateway write after cli");
        let names: Vec<String> = gateway.list().into_iter().map(|p| p.name).collect();
        assert_eq!(
            names.len(),
            3,
            "gateway must keep the CLI profile: {names:?}"
        );
        assert!(names.iter().any(|name| name.starts_with("second profile")));
        fs::remove_file(&profile_path).expect("cleanup");

        let known_path = std::env::temp_dir().join(format!(
            "ai-crt-known-refresh-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut gateway = KnownHostStore::open(&known_path).expect("open gateway known hosts");
        let mut cli = KnownHostStore::open(&known_path).expect("open cli known hosts");
        gateway
            .record("first.example.com", 22, "fingerprint-one")
            .expect("gateway record");
        cli.record("second.example.com", 2222, "fingerprint-two")
            .expect("cli record");
        gateway
            .record("third.example.com", 22, "fingerprint-three")
            .expect("gateway record after cli");
        let hosts: Vec<String> = gateway.list().into_iter().map(|h| h.host).collect();
        assert_eq!(
            hosts.len(),
            3,
            "gateway must keep the CLI host key: {hosts:?}"
        );
        assert!(hosts.contains(&"second.example.com".to_owned()));
        fs::remove_file(&known_path).expect("cleanup");
    }

    #[test]
    fn known_hosts_reject_invalid_entries_and_schema() {
        let path = std::env::temp_dir().join(format!(
            "ai-crt-known-invalid-{}.json",
            Uuid::new_v4().simple()
        ));
        let mut store = KnownHostStore::open(&path).expect("open known hosts");
        assert!(matches!(
            store.record("bad host", 22, "fingerprint"),
            Err(KnownHostError::Validation(_))
        ));
        assert!(matches!(
            store.record("host", 0, "fingerprint"),
            Err(KnownHostError::Validation(_))
        ));
        fs::write(&path, r#"{"schema":99,"hosts":[]}"#).expect("write invalid schema");
        assert!(matches!(
            KnownHostStore::open(&path),
            Err(KnownHostError::UnsupportedSchema(99))
        ));
        fs::remove_file(path).expect("cleanup");
    }
}
