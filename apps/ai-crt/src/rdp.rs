//! RDP client integration.
//!
//! The RDP engine is the Apache-2.0 `ironrdp-agent` binary that ships next to
//! `ai-crt` in every release bundle. `ai-crt rdp <subcommand> ...` forwards its
//! arguments to that binary unchanged so RDP sessions are driven through the
//! same CLI as SSH, Telnet, SFTP and SCP, and `ai-crt rdp doctor` reports
//! whether the bundled engine is present and usable on this machine.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context};

/// Environment variable that overrides the RDP engine location.
pub const AGENT_ENV: &str = "AI_CRT_RDP_AGENT";

fn agent_file_name() -> &'static str {
    if cfg!(windows) {
        "ironrdp-agent.exe"
    } else {
        "ironrdp-agent"
    }
}

/// Resolve the RDP engine binary: explicit override, next to the running
/// executable, then `PATH`.
pub fn find_agent() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os(AGENT_ENV) {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            let sibling = dir.join(agent_file_name());
            if sibling.is_file() {
                return Some(sibling);
            }
            // macOS .app bundle: Contents/MacOS/ai-crt + Contents/Resources/bin/
            let resources = dir.join("../Resources/bin").join(agent_file_name());
            if resources.is_file() {
                return Some(resources);
            }
        }
    }
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(agent_file_name()))
        .find(|candidate| candidate.is_file())
}

fn probe_version(agent: &Path) -> Result<String, String> {
    let output = Command::new(agent)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("failed to execute {}: {error}", agent.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} --version exited with {}",
            agent.display(),
            output.status
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if text.is_empty() {
        Err(format!("{} --version printed nothing", agent.display()))
    } else {
        Ok(text)
    }
}

/// Forward arguments to the bundled RDP engine and return its exit code.
pub fn passthrough(args: &[String]) -> anyhow::Result<i32> {
    let agent = find_agent().with_context(|| {
        format!(
            "RDP engine not found: place {} next to ai-crt, add it to PATH, or set {AGENT_ENV}",
            agent_file_name()
        )
    })?;
    let status = Command::new(&agent)
        .args(args)
        .status()
        .with_context(|| format!("failed to start {}", agent.display()))?;
    Ok(status.code().unwrap_or(1))
}

/// Report whether the RDP engine is installed and which version it is.
pub fn doctor(json: bool) -> anyhow::Result<()> {
    let agent = find_agent();
    let version = match agent.as_deref() {
        Some(path) => probe_version(path).ok(),
        None => None,
    };
    let ready = agent.is_some() && version.is_some();
    if json {
        let report = serde_json::json!({
            "ready": ready,
            "agent": agent.as_ref().map(|path| path.display().to_string()),
            "version": version,
            "engine": "ironrdp-agent",
            "ai_crt_version": format!("v{}", env!("CARGO_PKG_VERSION")),
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("ai-crt:  v{}", env!("CARGO_PKG_VERSION"));
    match agent {
        Some(path) => println!("engine:  {} (ironrdp-agent)", path.display()),
        None => println!("engine:  not found ({})", agent_file_name()),
    }
    match version {
        Some(version) => println!("version: {version}"),
        None => println!("version: unavailable"),
    }
    println!("status:  {}", if ready { "ready" } else { "unavailable" });
    if !ready {
        bail!("RDP engine unavailable");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_name_matches_platform() {
        let name = agent_file_name();
        if cfg!(windows) {
            assert_eq!(name, "ironrdp-agent.exe");
        } else {
            assert_eq!(name, "ironrdp-agent");
        }
    }
}
