//! Per-user client configuration.
//!
//! Stored as JSON in the same data directory the desktop client uses for
//! profiles and known hosts (`AI_CRT_CONFIG` overrides the file path). The
//! configuration controls whether the embedded web service starts when the
//! desktop client is launched and which port it listens on:
//!
//! ```json
//! { "web": { "enabled": true, "port": 8787 } }
//! ```
//!
//! Managed with `ai-crt config show|path|set <key> <value>`; command-line
//! flags such as `--port` always take precedence for that run.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Default loopback port of the embedded web service.
pub const DEFAULT_WEB_PORT: u16 = 8787;
/// Environment variable overriding the configuration file location.
pub const CONFIG_ENV: &str = "AI_CRT_CONFIG";

fn default_true() -> bool {
    true
}

fn default_port() -> u16 {
    DEFAULT_WEB_PORT
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebConfig {
    /// Whether launching the desktop client starts the embedded web service.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Loopback port the embedded web service listens on.
    #[serde(default = "default_port")]
    pub port: u16,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: DEFAULT_WEB_PORT,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientConfig {
    #[serde(default)]
    pub web: WebConfig,
}

impl ClientConfig {
    /// Loopback bind address for the embedded web service.
    pub fn web_bind(&self) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.web.port)
    }
}

/// Location of the configuration file.
pub fn config_path() -> Result<PathBuf> {
    if let Ok(value) = std::env::var(CONFIG_ENV) {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    Ok(super::desktop::default_data_dir()?.join("config.json"))
}

/// Load the configuration, returning defaults when the file does not exist.
pub fn load() -> Result<ClientConfig> {
    load_from(&config_path()?)
}

/// Load the configuration from an explicit path.
pub fn load_from(path: &Path) -> Result<ClientConfig> {
    if !path.exists() {
        return Ok(ClientConfig::default());
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;
    let config: ClientConfig = serde_json::from_str(&text)
        .with_context(|| format!("config file {} is not valid JSON", path.display()))?;
    validate(&config).with_context(|| format!("invalid config file {}", path.display()))?;
    Ok(config)
}

/// Persist the configuration atomically.
pub fn save_to(path: &Path, config: &ClientConfig) -> Result<()> {
    validate(config)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
    }
    let json = serde_json::to_string_pretty(config)?;
    let temp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&temp, format!("{json}\n"))
        .with_context(|| format!("failed to write {}", temp.display()))?;
    std::fs::rename(&temp, path)
        .with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(())
}

fn validate(config: &ClientConfig) -> Result<()> {
    if config.web.port == 0 {
        bail!("web.port must be between 1 and 65535");
    }
    Ok(())
}

/// Apply `key value` to the configuration in memory.
pub fn apply(key: &str, value: &str, config: &mut ClientConfig) -> Result<()> {
    match key {
        "web.enabled" => {
            config.web.enabled = parse_bool(value)
                .with_context(|| format!("web.enabled expects true or false, got {value:?}"))?;
        }
        "web.port" => {
            let port: u16 = value
                .trim()
                .parse()
                .with_context(|| format!("web.port expects a port number, got {value:?}"))?;
            if port == 0 {
                bail!("web.port must be between 1 and 65535");
            }
            config.web.port = port;
        }
        other => {
            bail!("unknown config key {other:?}; supported keys: web.enabled, web.port");
        }
    }
    validate(config)
}

fn parse_bool(raw: &str) -> Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" | "enable" | "enabled" => Ok(true),
        "false" | "0" | "no" | "off" | "disable" | "disabled" => Ok(false),
        _ => bail!("not a boolean"),
    }
}

/// `ai-crt config show [--json]`
pub fn show(json: bool) -> Result<()> {
    let path = config_path()?;
    let config = load_from(&path)?;
    if json {
        let document = serde_json::json!({
            "path": path.display().to_string(),
            "web": { "enabled": config.web.enabled, "port": config.web.port },
        });
        println!("{}", serde_json::to_string_pretty(&document)?);
        return Ok(());
    }
    println!("config file:      {}", path.display());
    println!("web.enabled:      {}", config.web.enabled);
    println!("web.port:         {}", config.web.port);
    println!("web.bind:         {}", config.web_bind());
    Ok(())
}

/// `ai-crt config path`
pub fn print_path() -> Result<()> {
    println!("{}", config_path()?.display());
    Ok(())
}

/// `ai-crt config set <key> <value>`
pub fn set(key: &str, value: &str) -> Result<()> {
    let path = config_path()?;
    let mut config = load_from(&path)?;
    apply(key, value, &mut config)?;
    save_to(&path, &config)?;
    println!("{key} = {value} (saved to {})", path.display());
    if key == "web.port" {
        println!("restart ai-crt desktop / the ai-crt service to apply the new port");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("ai-crt-config-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn defaults_enable_web_on_8787() {
        let config = ClientConfig::default();
        assert!(config.web.enabled);
        assert_eq!(config.web.port, DEFAULT_WEB_PORT);
        assert_eq!(config.web_bind().to_string(), "127.0.0.1:8787");
    }

    #[test]
    fn missing_file_loads_defaults_and_save_roundtrips() {
        let path = temp_config("roundtrip");
        let _ = std::fs::remove_file(&path);
        assert_eq!(load_from(&path).unwrap(), ClientConfig::default());

        let mut config = ClientConfig::default();
        apply("web.enabled", "off", &mut config).unwrap();
        apply("web.port", "9123", &mut config).unwrap();
        save_to(&path, &config).unwrap();
        let loaded = load_from(&path).unwrap();
        assert!(!loaded.web.enabled);
        assert_eq!(loaded.web.port, 9123);
        assert_eq!(loaded.web_bind().to_string(), "127.0.0.1:9123");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_invalid_keys_and_values() {
        let mut config = ClientConfig::default();
        assert!(apply("web.port", "0", &mut config).is_err());
        assert!(apply("web.port", "70000", &mut config).is_err());
        assert!(apply("web.port", "abc", &mut config).is_err());
        assert!(apply("web.enabled", "maybe", &mut config).is_err());
        assert!(apply("web.host", "0.0.0.0", &mut config).is_err());
        // Failed updates leave the configuration untouched.
        assert_eq!(config, ClientConfig::default());
    }

    #[test]
    fn partial_json_uses_defaults() {
        let path = temp_config("partial");
        std::fs::write(&path, r#"{"web":{"port":9000}}"#).unwrap();
        let loaded = load_from(&path).unwrap();
        assert!(loaded.web.enabled);
        assert_eq!(loaded.web.port, 9000);
        let _ = std::fs::remove_file(&path);
    }
}
