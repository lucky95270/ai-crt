//! SSH port forwarding: local (`-L`-style) TCP tunnels and dynamic SOCKS5
//! proxies (`-D`-style) carried over `direct-tcpip` channels of one SSH
//! session.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use ai_crt_ssh::SshSession;
use anyhow::{bail, Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::remote::{self, RemoteOptions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ForwardRule {
    Local {
        bind: SocketAddr,
        target_host: String,
        target_port: u16,
    },
    Dynamic {
        bind: SocketAddr,
    },
    Remote {
        bind_address: String,
        bind_port: u16,
        local_host: String,
        local_port: u16,
    },
}

pub(crate) async fn run(
    options: RemoteOptions,
    locals: &[String],
    dynamics: &[String],
    remotes: &[String],
    exit_after: Option<u64>,
) -> Result<()> {
    let mut local_rules = Vec::new();
    for spec in locals {
        local_rules.push(parse_local_spec(spec)?);
    }
    for spec in dynamics {
        local_rules.push(parse_dynamic_spec(spec)?);
    }
    let mut remote_rules = Vec::new();
    for spec in remotes {
        remote_rules.push(parse_remote_spec(spec)?);
    }
    if local_rules.is_empty() && remote_rules.is_empty() {
        bail!(
            "nothing to forward: pass --local <[bind_host:]bind_port:target_host:target_port>, --dynamic <[bind_host:]port> and/or --remote <[bind_host:]bind_port:local_host:local_port>"
        );
    }

    let mut tasks = Vec::new();
    if !local_rules.is_empty() {
        let session = Arc::new(remote::connect(&options).await?);
        for rule in local_rules {
            match rule {
                ForwardRule::Local {
                    bind,
                    target_host,
                    target_port,
                } => {
                    let listener = TcpListener::bind(bind)
                        .await
                        .with_context(|| format!("failed to bind local forward {bind}"))?;
                    if !options.json {
                        println!(
                            "local forward {bind} -> {target_host}:{target_port} via {}:{}",
                            options.host, options.port
                        );
                    }
                    let session = Arc::clone(&session);
                    tasks.push(tokio::spawn(async move {
                        loop {
                            match listener.accept().await {
                                Ok((stream, peer)) => {
                                    let session = Arc::clone(&session);
                                    let target_host = target_host.clone();
                                    tokio::spawn(async move {
                                        if let Err(error) = serve_local(
                                            stream,
                                            peer,
                                            &session,
                                            &target_host,
                                            target_port,
                                        )
                                        .await
                                        {
                                            eprintln!("forward error for {peer}: {error:#}");
                                        }
                                    });
                                }
                                Err(error) => {
                                    eprintln!("forward accept failed on {bind}: {error}");
                                    break;
                                }
                            }
                        }
                    }));
                }
                ForwardRule::Dynamic { bind } => {
                    let listener = TcpListener::bind(bind)
                        .await
                        .with_context(|| format!("failed to bind dynamic SOCKS5 proxy {bind}"))?;
                    if !options.json {
                        println!(
                            "dynamic SOCKS5 proxy {bind} via {}:{}",
                            options.host, options.port
                        );
                    }
                    let session = Arc::clone(&session);
                    tasks.push(tokio::spawn(async move {
                        loop {
                            match listener.accept().await {
                                Ok((stream, peer)) => {
                                    let session = Arc::clone(&session);
                                    tokio::spawn(async move {
                                        if let Err(error) =
                                            serve_socks5(stream, peer, &session).await
                                        {
                                            eprintln!("socks5 error for {peer}: {error:#}");
                                        }
                                    });
                                }
                                Err(error) => {
                                    eprintln!("socks5 accept failed on {bind}: {error}");
                                    break;
                                }
                            }
                        }
                    }));
                }
                ForwardRule::Remote { .. } => unreachable!("remote rules are handled below"),
            }
        }
    }

    // Each remote forward uses its own session configured with the local
    // target that server-opened forwarded-tcpip channels are proxied to.
    let mut remote_sessions: Vec<remote::ConnectedSsh> = Vec::new();
    for rule in remote_rules {
        let ForwardRule::Remote {
            bind_address,
            bind_port,
            local_host,
            local_port,
        } = rule
        else {
            unreachable!();
        };
        let session =
            remote::connect_with_forward(&options, (local_host.clone(), local_port)).await?;
        let bound = session
            .request_remote_forward(&bind_address, bind_port)
            .await
            .map_err(|error| {
                anyhow::anyhow!("server refused remote forward {bind_address}:{bind_port}: {error}")
            })?;
        // Some servers (for example OpenSSH 8.8) reply with port 0 for a
        // fixed-port request; the requested port is the effective one then.
        let effective_port = if bound == 0 {
            u32::from(bind_port)
        } else {
            bound
        };
        if !options.json {
            println!(
                "remote forward {}:{} -> {}:{} via {}:{}",
                bind_address, effective_port, local_host, local_port, options.host, options.port
            );
        }
        remote_sessions.push(session);
    }

    if options.json {
        println!(
            "{}",
            serde_json::json!({
                "forwarding": true,
                "host": options.host,
                "port": options.port,
                "remote_forwards": remote_sessions.len(),
            })
        );
    }

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = async {
            match exit_after {
                Some(seconds) => tokio::time::sleep(Duration::from_secs(seconds)).await,
                None => std::future::pending::<()>().await,
            }
        } => {}
    }
    for task in tasks {
        task.abort();
    }
    // Dropping the sessions closes the SSH connections and releases the
    // server-side listening ports of remote forwards.
    drop(remote_sessions);
    Ok(())
}

async fn serve_local(
    mut stream: TcpStream,
    peer: SocketAddr,
    session: &SshSession,
    target_host: &str,
    target_port: u16,
) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let mut channel = session
        .open_direct_tcpip(
            target_host,
            target_port,
            &peer.ip().to_string(),
            peer.port(),
        )
        .await?;
    tokio::io::copy_bidirectional(&mut stream, &mut channel).await?;
    Ok(())
}

async fn serve_socks5(mut stream: TcpStream, peer: SocketAddr, session: &SshSession) -> Result<()> {
    let _ = stream.set_nodelay(true);
    // Greeting: VER, NMETHODS, METHODS...
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting).await?;
    if greeting[0] != 5 {
        bail!("unsupported SOCKS version {}", greeting[0]);
    }
    let mut methods = vec![0u8; usize::from(greeting[1])];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        stream.write_all(&[5, 0xff]).await?;
        bail!("SOCKS5 client offered no no-authentication method");
    }
    stream.write_all(&[5, 0]).await?;

    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await?;
    if head[0] != 5 {
        bail!("invalid SOCKS5 request version {}", head[0]);
    }
    let host = match head[3] {
        1 => {
            let mut addr = [0u8; 4];
            stream.read_exact(&mut addr).await?;
            IpAddr::V4(Ipv4Addr::from(addr)).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            let mut name = vec![0u8; usize::from(len[0])];
            stream.read_exact(&mut name).await?;
            String::from_utf8(name).context("SOCKS5 domain name is not UTF-8")?
        }
        4 => {
            let mut addr = [0u8; 16];
            stream.read_exact(&mut addr).await?;
            IpAddr::V6(Ipv6Addr::from(addr)).to_string()
        }
        other => bail!("unsupported SOCKS5 address type {other}"),
    };
    let mut port_bytes = [0u8; 2];
    stream.read_exact(&mut port_bytes).await?;
    let port = u16::from_be_bytes(port_bytes);
    if head[1] != 1 {
        stream.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!(
            "only SOCKS5 CONNECT (command 1) is supported, got {}",
            head[1]
        );
    }
    if port == 0 {
        stream.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!("SOCKS5 CONNECT to port 0 is not allowed");
    }
    match session
        .open_direct_tcpip(&host, port, &peer.ip().to_string(), peer.port())
        .await
    {
        Ok(mut channel) => {
            stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            tokio::io::copy_bidirectional(&mut stream, &mut channel).await?;
            Ok(())
        }
        Err(error) => {
            // 0x05 = connection refused
            stream.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            Err(error.into())
        }
    }
}

/// Splits a forwarding spec on `:` while keeping `[IPv6]` literals intact.
fn split_spec(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_brackets = false;
    for ch in input.trim().chars() {
        match ch {
            '[' => {
                in_brackets = true;
                current.push(ch);
            }
            ']' => {
                in_brackets = false;
                current.push(ch);
            }
            ':' if !in_brackets => parts.push(std::mem::take(&mut current)),
            other => current.push(other),
        }
    }
    parts.push(current);
    parts
}

fn parse_host(token: &str) -> Result<String> {
    let trimmed = token.trim();
    let host = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(trimmed);
    if host.is_empty() {
        bail!("host must not be empty");
    }
    Ok(host.to_owned())
}

fn parse_port(token: &str) -> Result<u16> {
    let port: u16 = token
        .trim()
        .parse()
        .with_context(|| format!("invalid port {token:?}"))?;
    if port == 0 {
        bail!("port must be between 1 and 65535");
    }
    Ok(port)
}

fn parse_bind(host_token: Option<&str>, port_token: &str) -> Result<SocketAddr> {
    let port = parse_port(port_token)?;
    let host = match host_token {
        Some(token) => parse_host(token)?,
        None => "127.0.0.1".to_owned(),
    };
    let ip: IpAddr = if host.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        host.parse()
            .with_context(|| format!("bind address must be an IP address, got {host:?}"))?
    };
    Ok(SocketAddr::new(ip, port))
}

pub(crate) fn parse_local_spec(spec: &str) -> Result<ForwardRule> {
    let parts = split_spec(spec);
    match parts.as_slice() {
        [bind_port, target_host, target_port] => Ok(ForwardRule::Local {
            bind: parse_bind(None, bind_port)?,
            target_host: parse_host(target_host)?,
            target_port: parse_port(target_port)?,
        }),
        [bind_host, bind_port, target_host, target_port] => Ok(ForwardRule::Local {
            bind: parse_bind(Some(bind_host), bind_port)?,
            target_host: parse_host(target_host)?,
            target_port: parse_port(target_port)?,
        }),
        _ => bail!("--local expects [bind_host:]bind_port:target_host:target_port, got {spec:?}"),
    }
}

pub(crate) fn parse_remote_spec(spec: &str) -> Result<ForwardRule> {
    let parts = split_spec(spec);
    match parts.as_slice() {
        [bind_port, local_host, local_port] => Ok(ForwardRule::Remote {
            bind_address: "127.0.0.1".to_owned(),
            bind_port: parse_port(bind_port)?,
            local_host: parse_host(local_host)?,
            local_port: parse_port(local_port)?,
        }),
        [bind_host, bind_port, local_host, local_port] => Ok(ForwardRule::Remote {
            bind_address: parse_host(bind_host)?,
            bind_port: parse_port(bind_port)?,
            local_host: parse_host(local_host)?,
            local_port: parse_port(local_port)?,
        }),
        _ => bail!("--remote expects [bind_host:]bind_port:local_host:local_port, got {spec:?}"),
    }
}

pub(crate) fn parse_dynamic_spec(spec: &str) -> Result<ForwardRule> {
    let parts = split_spec(spec);
    match parts.as_slice() {
        [bind_port] => Ok(ForwardRule::Dynamic {
            bind: parse_bind(None, bind_port)?,
        }),
        [bind_host, bind_port] => Ok(ForwardRule::Dynamic {
            bind: parse_bind(Some(bind_host), bind_port)?,
        }),
        _ => bail!("--dynamic expects [bind_host:]port, got {spec:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_specs() {
        assert_eq!(
            parse_local_spec("18080:10.0.0.5:80").unwrap(),
            ForwardRule::Local {
                bind: "127.0.0.1:18080".parse().unwrap(),
                target_host: "10.0.0.5".to_owned(),
                target_port: 80,
            }
        );
        assert_eq!(
            parse_local_spec("0.0.0.0:18081:[fd00:200::12]:22").unwrap(),
            ForwardRule::Local {
                bind: "0.0.0.0:18081".parse().unwrap(),
                target_host: "fd00:200::12".to_owned(),
                target_port: 22,
            }
        );
        assert_eq!(
            parse_local_spec("localhost:18082:127.0.0.1:9000").unwrap(),
            ForwardRule::Local {
                bind: "127.0.0.1:18082".parse().unwrap(),
                target_host: "127.0.0.1".to_owned(),
                target_port: 9000,
            }
        );
        assert!(parse_local_spec("18080").is_err());
        assert!(parse_local_spec("18080:host:0").is_err());
    }

    #[test]
    fn parses_dynamic_specs() {
        assert_eq!(
            parse_dynamic_spec("1080").unwrap(),
            ForwardRule::Dynamic {
                bind: "127.0.0.1:1080".parse().unwrap()
            }
        );
        assert_eq!(
            parse_dynamic_spec("127.0.0.1:1081").unwrap(),
            ForwardRule::Dynamic {
                bind: "127.0.0.1:1081".parse().unwrap()
            }
        );
        assert_eq!(
            parse_dynamic_spec("[::1]:1082").unwrap(),
            ForwardRule::Dynamic {
                bind: "[::1]:1082".parse().unwrap()
            }
        );
        assert!(parse_dynamic_spec("0").is_err());
    }

    #[test]
    fn parses_remote_specs() {
        assert_eq!(
            parse_remote_spec("19060:127.0.0.1:19061").unwrap(),
            ForwardRule::Remote {
                bind_address: "127.0.0.1".to_owned(),
                bind_port: 19060,
                local_host: "127.0.0.1".to_owned(),
                local_port: 19061,
            }
        );
        assert_eq!(
            parse_remote_spec("0.0.0.0:2200:localhost:22").unwrap(),
            ForwardRule::Remote {
                bind_address: "0.0.0.0".to_owned(),
                bind_port: 2200,
                local_host: "localhost".to_owned(),
                local_port: 22,
            }
        );
        assert!(parse_remote_spec("19060").is_err());
    }
}
