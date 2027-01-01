use std::fs;
use std::path::PathBuf;

use ai_crt_protocol::HostKeyPolicy;
use ai_crt_ssh::{SshPrivateKey, SshSession, SshTarget};
use ai_crt_store::KnownHostStore;
use anyhow::{anyhow, bail, Context, Result};

/// Connection options shared by the non-interactive remote commands
/// (`ai-crt sftp` and `ai-crt scp`).
pub(crate) struct RemoteOptions {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub identity: Option<PathBuf>,
    pub passphrase: Option<String>,
    pub fingerprint: Option<String>,
    pub accept_new: bool,
    pub known_hosts: PathBuf,
    pub json: bool,
}

/// Connect and authenticate, enforcing the pinned host-key policy and
/// recording a newly pinned key in the known-host store.
pub(crate) async fn connect(options: &RemoteOptions) -> Result<SshSession> {
    let mut known_hosts = KnownHostStore::open(&options.known_hosts).with_context(|| {
        format!(
            "failed to open known-host store {}",
            options.known_hosts.display()
        )
    })?;
    let private_key = match &options.identity {
        Some(path) => {
            let pem = fs::read_to_string(path)
                .with_context(|| format!("failed to read private key {}", path.display()))?;
            if pem.trim().is_empty() {
                bail!("private key {} is empty", path.display());
            }
            Some(SshPrivateKey {
                pem,
                passphrase: options.passphrase.clone(),
            })
        }
        None => None,
    };
    let password = if private_key.is_some() {
        String::new()
    } else {
        match options.password.clone() {
            Some(password) if !password.is_empty() => password,
            _ => bail!(
                "an SSH password (--password or AI_CRT_SSH_PASSWORD) or --identity is required"
            ),
        }
    };

    let stored_fingerprint = known_hosts
        .get(&options.host, options.port)
        .map(|entry| entry.fingerprint.clone());
    let (policy, expected_fingerprint, remember) = match (
        options.fingerprint.as_deref(),
        stored_fingerprint,
    ) {
        (Some(requested), Some(stored)) => {
            if normalize_fingerprint(requested) != stored {
                bail!(
                    "the supplied fingerprint does not match the pinned host key for {}:{}",
                    options.host,
                    options.port
                );
            }
            (HostKeyPolicy::Strict, Some(stored), false)
        }
        (Some(requested), None) => {
            let requested = requested.trim();
            if requested.is_empty() {
                bail!("--fingerprint must not be empty");
            }
            (HostKeyPolicy::Strict, Some(requested.to_owned()), true)
        }
        (None, Some(stored)) => (HostKeyPolicy::Strict, Some(stored), false),
        (None, None) if options.accept_new => (HostKeyPolicy::TrustOnFirstUse, None, true),
        (None, None) => bail!(
            "no host key is pinned for {}:{}; pass --fingerprint <SHA256:...> or --accept-new to trust it on first use",
            options.host,
            options.port
        ),
    };

    let target = SshTarget {
        host: options.host.clone(),
        port: options.port,
        username: options.user.clone(),
        password,
        private_key,
        terminal: "xterm-256color".to_owned(),
        cols: 120,
        rows: 36,
        host_key_policy: policy,
        expected_fingerprint,
    };
    let session = SshSession::connect(target).await?;
    if remember {
        known_hosts
            .record(&options.host, options.port, &session.host_fingerprint)
            .map_err(|error| anyhow!(error))
            .with_context(|| {
                format!(
                    "failed to pin host key for {}:{} in {}",
                    options.host,
                    options.port,
                    options.known_hosts.display()
                )
            })?;
        eprintln!(
            "pinned host key for {}:{}: {}",
            options.host, options.port, session.host_fingerprint
        );
    }
    Ok(session)
}

fn normalize_fingerprint(input: &str) -> String {
    input
        .trim()
        .strip_prefix("SHA256:")
        .unwrap_or(input.trim())
        .trim_end_matches('=')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_normalize_prefix_and_padding() {
        assert_eq!(normalize_fingerprint("SHA256:abc="), "abc");
        assert_eq!(normalize_fingerprint(" abc "), "abc");
    }
}
