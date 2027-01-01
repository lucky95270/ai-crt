use std::io::Read;
use std::path::Path;

use ai_crt_protocol::ConnectionProtocol;
use ai_crt_store::{ProfileStore, SessionProfile};
use anyhow::{Context, Result};
use uuid::Uuid;

pub(crate) fn list(store_path: &Path, json: bool) -> Result<()> {
    let store = ProfileStore::open(store_path)
        .with_context(|| format!("failed to open profile store {}", store_path.display()))?;
    let profiles = store.list();
    if json {
        let document = serde_json::json!({ "profiles": profiles });
        println!("{}", serde_json::to_string_pretty(&document)?);
        return Ok(());
    }
    print!("{}", render_profile_table(&profiles, store_path));
    Ok(())
}

pub(crate) fn export(store_path: &Path) -> Result<()> {
    let mut store = ProfileStore::open(store_path)
        .with_context(|| format!("failed to open profile store {}", store_path.display()))?;
    println!("{}", store.export_json()?);
    Ok(())
}

pub(crate) fn import(store_path: &Path, file: &Path, replace: bool, json: bool) -> Result<()> {
    let mut input = String::new();
    if file == Path::new("-") {
        std::io::stdin()
            .read_to_string(&mut input)
            .context("failed to read profile document from stdin")?;
    } else {
        input = std::fs::read_to_string(file)
            .with_context(|| format!("failed to read profile document {}", file.display()))?;
    }
    let mut store = ProfileStore::open(store_path)
        .with_context(|| format!("failed to open profile store {}", store_path.display()))?;
    let imported = store.import_json(&input, replace)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "imported": imported }))?
        );
    } else {
        println!(
            "imported {imported} session(s) into {}",
            store_path.display()
        );
    }
    Ok(())
}

pub(crate) fn remove(store_path: &Path, id: Uuid, json: bool) -> Result<()> {
    let mut store = ProfileStore::open(store_path)
        .with_context(|| format!("failed to open profile store {}", store_path.display()))?;
    let removed = store.remove(id)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&removed)?);
    } else {
        println!("removed {} ({})", removed.id, removed.name);
    }
    Ok(())
}

fn protocol_label(protocol: ConnectionProtocol) -> &'static str {
    match protocol {
        ConnectionProtocol::Ssh => "ssh",
        ConnectionProtocol::Telnet => "telnet",
        ConnectionProtocol::Demo => "demo",
    }
}

fn endpoint_label(profile: &SessionProfile) -> String {
    if profile.username.is_empty() {
        format!("{}:{}", profile.host, profile.port)
    } else {
        format!("{}@{}:{}", profile.username, profile.host, profile.port)
    }
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let mut output: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    output.push('…');
    output
}

fn render_profile_table(profiles: &[SessionProfile], store_path: &Path) -> String {
    if profiles.is_empty() {
        return format!("no saved sessions in {}\n", store_path.display());
    }
    let mut output = format!(
        "{:<36}  {:<24}  {:<8}  {:<30}  {}\n",
        "ID", "NAME", "PROTOCOL", "ENDPOINT", "UPDATED"
    );
    for profile in profiles {
        output.push_str(&format!(
            "{:<36}  {:<24}  {:<8}  {:<30}  {}\n",
            profile.id,
            truncate(&profile.name, 24),
            protocol_label(profile.protocol),
            truncate(&endpoint_label(profile), 30),
            profile.updated_unix
        ));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_profiles_and_endpoint_labels() {
        let mut profile = SessionProfile::new(
            "prod gateway",
            ConnectionProtocol::Ssh,
            "gw.example.com",
            2222,
        );
        profile.username = "ops".to_owned();
        assert_eq!(endpoint_label(&profile), "ops@gw.example.com:2222");
        let table = render_profile_table(&[profile.clone()], Path::new("profiles.json"));
        assert!(table.contains("prod gateway"));
        assert!(table.contains("ssh"));
        assert!(table.contains("ops@gw.example.com:2222"));

        profile.username.clear();
        assert_eq!(endpoint_label(&profile), "gw.example.com:2222");
        assert_eq!(truncate("abcdef", 4), "abc…");
    }

    #[test]
    fn empty_store_message_names_the_path() {
        let rendered = render_profile_table(&[], Path::new("data/profiles.json"));
        assert!(rendered.contains("no saved sessions"));
        assert!(rendered.contains("data/profiles.json"));
    }
}
