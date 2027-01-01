use std::path::Path;

use ai_crt_store::{KnownHost, KnownHostStore};
use anyhow::{Context, Result};

pub(crate) fn list(store_path: &Path, json: bool) -> Result<()> {
    let store = KnownHostStore::open(store_path)
        .with_context(|| format!("failed to open known-host store {}", store_path.display()))?;
    let hosts = store.list();
    if json {
        let document = serde_json::json!({ "hosts": hosts });
        println!("{}", serde_json::to_string_pretty(&document)?);
        return Ok(());
    }
    print!("{}", render_known_host_table(&hosts, store_path));
    Ok(())
}

pub(crate) fn forget(store_path: &Path, host: &str, port: u16, json: bool) -> Result<()> {
    let mut store = KnownHostStore::open(store_path)
        .with_context(|| format!("failed to open known-host store {}", store_path.display()))?;
    let removed = store.remove(host, port)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&removed)?);
    } else {
        println!(
            "forgot {}:{} (SHA256:{})",
            removed.host, removed.port, removed.fingerprint
        );
    }
    Ok(())
}

fn render_known_host_table(hosts: &[KnownHost], store_path: &Path) -> String {
    if hosts.is_empty() {
        return format!("no pinned host keys in {}\n", store_path.display());
    }
    let mut output = format!(
        "{:<40}  {:<20}  {}\n",
        "HOST:PORT", "RECORDED", "FINGERPRINT"
    );
    for entry in hosts {
        output.push_str(&format!(
            "{:<40}  {:<20}  SHA256:{}\n",
            format!("{}:{}", entry.host, entry.port),
            entry.recorded_unix,
            entry.fingerprint
        ));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_pinned_host_keys() {
        let hosts = vec![KnownHost {
            host: "example.com".to_owned(),
            port: 2222,
            fingerprint: "abc".to_owned(),
            recorded_unix: 1700000000,
        }];
        let table = render_known_host_table(&hosts, Path::new("known_hosts.json"));
        assert!(table.contains("example.com:2222"));
        assert!(table.contains("SHA256:abc"));
        assert!(table.contains("1700000000"));
    }

    #[test]
    fn empty_store_message_names_the_path() {
        let rendered = render_known_host_table(&[], Path::new("data/known_hosts.json"));
        assert!(rendered.contains("no pinned host keys"));
        assert!(rendered.contains("data/known_hosts.json"));
    }
}
