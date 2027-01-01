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
    /// Optional ProxyJump chain: `[user@]host[:port][,[user@]host[:port]...]`.
    pub jump: Option<String>,
}

/// An SSH session plus the jump-host sessions it runs on (kept alive so the
/// forwarded channels stay usable). Dereferences to the final [`SshSession`].
pub(crate) struct ConnectedSsh {
    session: SshSession,
    _hops: Vec<SshSession>,
}

impl std::ops::Deref for ConnectedSsh {
    type Target = SshSession;

    fn deref(&self) -> &Self::Target {
        &self.session
    }
}

/// Connect and authenticate, enforcing the pinned host-key policy and
/// recording a newly pinned key in the known-host store.
pub(crate) async fn connect(options: &RemoteOptions) -> Result<ConnectedSsh> {
    connect_internal(options, None).await
}

/// Connect and configure the session to accept remote port-forwarding
/// channels that are proxied to `forward_local` on this host.
pub(crate) async fn connect_with_forward(
    options: &RemoteOptions,
    forward_local: (String, u16),
) -> Result<ConnectedSsh> {
    connect_internal(options, Some(forward_local)).await
}

async fn connect_internal(
    options: &RemoteOptions,
    forward_local: Option<(String, u16)>,
) -> Result<ConnectedSsh> {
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
    let (session, hops) =
        connect_through_jumps(target, &mut known_hosts, options, forward_local).await?;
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
    Ok(ConnectedSsh {
        session,
        _hops: hops,
    })
}

/// Connect to `target` directly or through the comma-separated `--jump` chain
/// (each hop authenticates with the same credentials/identity as the target).
async fn connect_through_jumps(
    target: SshTarget,
    known_hosts: &mut KnownHostStore,
    options: &RemoteOptions,
    forward_local: Option<(String, u16)>,
) -> Result<(SshSession, Vec<SshSession>)> {
    let Some(spec) = options
        .jump
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        let session = match forward_local {
            Some(local) => SshSession::connect_with_forwarding(target, local).await?,
            None => SshSession::connect(target).await?,
        };
        return Ok((session, Vec::new()));
    };
    let hops = parse_jump_hops(spec, &options.user)?;
    let mut connected: Vec<SshSession> = Vec::new();
    for (host, port, username) in hops {
        let stored = known_hosts
            .get(&host, port)
            .map(|entry| entry.fingerprint.clone());
        let (policy, expected, remember) = match stored {
            Some(stored) => (HostKeyPolicy::Strict, Some(stored), false),
            None if options.accept_new => (HostKeyPolicy::TrustOnFirstUse, None, true),
            None => bail!(
                "no host key is pinned for jump host {host}:{port}; pass --accept-new to trust it on first use"
            ),
        };
        let hop_target = SshTarget {
            host: host.clone(),
            port,
            username,
            password: target.password.clone(),
            private_key: target.private_key.clone(),
            terminal: "xterm-256color".to_owned(),
            cols: 120,
            rows: 36,
            host_key_policy: policy,
            expected_fingerprint: expected,
        };
        let hop_session = match connected.last() {
            Some(previous) => SshSession::connect_via(hop_target, previous).await?,
            None => SshSession::connect(hop_target).await?,
        };
        if remember {
            known_hosts
                .record(&host, port, &hop_session.host_fingerprint)
                .map_err(|error| anyhow!(error))
                .with_context(|| format!("failed to pin jump host key for {host}:{port}"))?;
            eprintln!(
                "pinned jump host key for {host}:{port}: {}",
                hop_session.host_fingerprint
            );
        }
        connected.push(hop_session);
    }
    let final_session = match (connected.last(), forward_local) {
        (Some(previous), _) => SshSession::connect_via(target, previous).await?,
        (None, Some(local)) => SshSession::connect_with_forwarding(target, local).await?,
        (None, None) => SshSession::connect(target).await?,
    };
    Ok((final_session, connected))
}

/// Parse `[user@]host[:port][,[user@]host[:port]...]` into `(host, port, user)`.
fn parse_jump_hops(spec: &str, default_user: &str) -> Result<Vec<(String, u16, String)>> {
    let mut hops = Vec::new();
    for raw in spec.split(',') {
        let raw = raw.trim();
        if raw.is_empty() {
            bail!("--jump contains an empty hop");
        }
        let (user, host_port) = match raw.split_once('@') {
            Some((user, rest)) => {
                if user.is_empty() {
                    bail!("--jump hop {raw:?} has an empty user name");
                }
                (user.to_owned(), rest)
            }
            None => (default_user.to_owned(), raw),
        };
        let (host, port) = split_host_port(host_port)?;
        hops.push((host, port, user));
    }
    if hops.is_empty() {
        bail!("--jump must name at least one host");
    }
    Ok(hops)
}

fn split_host_port(input: &str) -> Result<(String, u16)> {
    let input = input.trim();
    if input.is_empty() {
        bail!("empty host in --jump");
    }
    if let Some(rest) = input.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .with_context(|| format!("unterminated IPv6 literal in {input:?}"))?;
        if host.is_empty() {
            bail!("empty host in --jump");
        }
        let port = match tail {
            "" => 22,
            _ => match tail.strip_prefix(':') {
                Some(port) => port
                    .parse::<u16>()
                    .with_context(|| format!("invalid port in {input:?}"))?,
                None => bail!("invalid host {input:?}"),
            },
        };
        if port == 0 {
            bail!("port must be between 1 and 65535");
        }
        return Ok((host.to_owned(), port));
    }
    match input.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => {
            if host.is_empty() {
                bail!("empty host in --jump");
            }
            let port: u16 = port
                .parse()
                .with_context(|| format!("invalid port in {input:?}"))?;
            if port == 0 {
                bail!("port must be between 1 and 65535");
            }
            Ok((host.to_owned(), port))
        }
        Some(_) => bail!("IPv6 addresses in --jump must be bracketed, got {input:?}"),
        None => Ok((input.to_owned(), 22)),
    }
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
    fn parses_jump_chains() {
        let hops =
            parse_jump_hops("ops@10.0.0.1:2222,[fd00:200::11]:2200,10.0.0.2", "root").unwrap();
        assert_eq!(
            hops,
            vec![
                ("10.0.0.1".to_owned(), 2222, "ops".to_owned()),
                ("fd00:200::11".to_owned(), 2200, "root".to_owned()),
                ("10.0.0.2".to_owned(), 22, "root".to_owned()),
            ]
        );
        assert!(parse_jump_hops("a,b@", "root").is_err());
        assert!(parse_jump_hops("fd00:200::11", "root").is_err());
        assert!(parse_jump_hops("host:0", "root").is_err());
        assert!(parse_jump_hops("host,", "root").is_err());
    }

    #[test]
    fn fingerprints_normalize_prefix_and_padding() {
        assert_eq!(normalize_fingerprint("SHA256:abc="), "abc");
        assert_eq!(normalize_fingerprint(" abc "), "abc");
    }
}
