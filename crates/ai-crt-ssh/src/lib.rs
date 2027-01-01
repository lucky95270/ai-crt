use std::sync::{Arc, Mutex};
use std::time::Duration;

use ai_crt_protocol::HostKeyPolicy;
use bytes::Bytes;
use russh::client;
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Disconnect};
use russh_sftp::client::{RawSftpSession, SftpSession};
use thiserror::Error;

#[derive(Clone)]
pub struct SshTarget {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub private_key: Option<SshPrivateKey>,
    pub terminal: String,
    pub cols: u32,
    pub rows: u32,
    pub host_key_policy: HostKeyPolicy,
    pub expected_fingerprint: Option<String>,
}

impl std::fmt::Debug for SshTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SshTarget")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field(
                "private_key",
                &self.private_key.as_ref().map(|_| "<redacted>"),
            )
            .field("terminal", &self.terminal)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("host_key_policy", &self.host_key_policy)
            .field("expected_fingerprint", &self.expected_fingerprint)
            .finish()
    }
}

#[derive(Clone)]
pub struct SshPrivateKey {
    pub pem: String,
    pub passphrase: Option<String>,
}

impl std::fmt::Debug for SshPrivateKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SshPrivateKey")
            .field("pem", &"<redacted>")
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    Data(Vec<u8>),
    ExtendedData { code: u32, data: Vec<u8> },
    ExitStatus(u32),
    ExitSignal { name: String, message: String },
    Eof,
    Closed,
}

#[derive(Debug, Error)]
pub enum SshError {
    #[error("SSH connection failed: {0}")]
    Connect(#[source] russh::Error),
    #[error("SSH host key was not trusted; observed fingerprint: {observed}")]
    HostKeyNotTrusted { observed: String },
    #[error("SSH host key mismatch: expected {expected}, observed {observed}")]
    HostKeyMismatch { expected: String, observed: String },
    #[error("SSH host key was not observed")]
    HostKeyMissing,
    #[error("SSH password or username was rejected")]
    AuthenticationFailed,
    #[error("SSH channel operation failed: {0}")]
    Channel(#[source] russh::Error),
    #[error("SSH target requires a password")]
    PasswordMissing,
    #[error("SSH private key could not be decoded: {0}")]
    PrivateKeyInvalid(String),
    #[error("SFTP subsystem failed: {0}")]
    Sftp(String),
}

#[derive(Clone)]
struct ClientHandler {
    expected: Option<String>,
    trust_on_first_use: bool,
    observed: Arc<Mutex<Option<String>>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let actual = fingerprint(server_public_key);
        if let Ok(mut observed) = self.observed.lock() {
            *observed = Some(actual.clone());
        }
        let accepted = match &self.expected {
            Some(expected) => fingerprints_equal(expected, &actual),
            None => self.trust_on_first_use,
        };
        Ok(accepted)
    }
}

/// An authenticated SSH session that has not opened a shell or subsystem
/// channel yet. Used by non-interactive clients (for example SFTP CLI
/// commands) that do not need a PTY.
pub struct SshSession {
    handle: Arc<client::Handle<ClientHandler>>,
    pub host_fingerprint: String,
}

pub struct SshConnection {
    pub reader: SshReader,
    pub writer: SshWriter,
    pub host_fingerprint: String,
    handle: Arc<client::Handle<ClientHandler>>,
}

pub struct SshReader {
    channel: ChannelReadHalf,
    handle: Arc<client::Handle<ClientHandler>>,
}

pub struct SshWriter {
    channel: ChannelWriteHalf<client::Msg>,
}

/// Write side of a non-interactive `exec` channel (for example SCP).
pub struct SshExecWriter {
    channel: ChannelWriteHalf<client::Msg>,
}

impl SshSession {
    pub async fn connect(target: SshTarget) -> Result<Self, SshError> {
        let password = if target.private_key.is_none() {
            if target.password.is_empty() {
                return Err(SshError::PasswordMissing);
            }
            Some(target.password.clone())
        } else {
            None
        };

        if target.host_key_policy == HostKeyPolicy::Strict && target.expected_fingerprint.is_none()
        {
            return Err(SshError::HostKeyNotTrusted {
                observed: "not connected".to_owned(),
            });
        }

        let observed = Arc::new(Mutex::new(None));
        let handler = ClientHandler {
            expected: target
                .expected_fingerprint
                .as_deref()
                .map(normalize_fingerprint),
            trust_on_first_use: target.host_key_policy == HostKeyPolicy::TrustOnFirstUse,
            observed: Arc::clone(&observed),
        };

        let mut config = client::Config::default();
        config.inactivity_timeout = Some(Duration::from_secs(90));
        config.keepalive_interval = Some(Duration::from_secs(20));
        config.keepalive_max = 3;
        config.nodelay = true;

        let mut session = client::connect(
            Arc::new(config),
            (target.host.as_str(), target.port),
            handler,
        )
        .await
        .map_err(|error| {
            let actual = observed.lock().ok().and_then(|value| value.clone());
            match (actual, target.expected_fingerprint.as_deref()) {
                (Some(actual), Some(expected)) if !fingerprints_equal(expected, &actual) => {
                    SshError::HostKeyMismatch {
                        expected: normalize_fingerprint(expected),
                        observed: actual,
                    }
                }
                (Some(actual), None) => SshError::HostKeyNotTrusted { observed: actual },
                _ => SshError::Connect(error),
            }
        })?;

        let host_fingerprint = observed
            .lock()
            .ok()
            .and_then(|value| value.clone())
            .ok_or(SshError::HostKeyMissing)?;

        let auth = if let Some(private_key) = target.private_key {
            // An empty passphrase means "no passphrase": passing Some("") to the
            // decoder makes unencrypted keys fail to parse.
            let passphrase = private_key
                .passphrase
                .as_deref()
                .filter(|value| !value.is_empty());
            let decoded = russh::keys::decode_secret_key(&private_key.pem, passphrase)
                .map_err(|error| SshError::PrivateKeyInvalid(error.to_string()))?;
            // Only RSA keys depend on the server's rsa-sha2 signature
            // algorithms; asking for non-RSA keys adds an avoidable round trip.
            let rsa_hash = if matches!(decoded.algorithm(), Algorithm::Rsa { .. }) {
                session
                    .best_supported_rsa_hash()
                    .await
                    .map_err(SshError::Connect)?
                    .flatten()
            } else {
                None
            };
            session
                .authenticate_publickey(
                    target.username,
                    PrivateKeyWithHashAlg::new(Arc::new(decoded), rsa_hash),
                )
                .await
                .map_err(SshError::Connect)?
        } else {
            session
                .authenticate_password(target.username, password.expect("password checked above"))
                .await
                .map_err(SshError::Connect)?
        };
        if !auth.success() {
            return Err(SshError::AuthenticationFailed);
        }

        let handle = Arc::new(session);
        Ok(Self {
            handle,
            host_fingerprint,
        })
    }

    /// Open a PTY-backed interactive shell channel on this session.
    pub async fn open_shell(&self, target: &SshTarget) -> Result<(SshReader, SshWriter), SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(SshError::Channel)?;
        channel
            .request_pty(
                false,
                &target.terminal,
                target.cols.max(1),
                target.rows.max(1),
                0,
                0,
                &[],
            )
            .await
            .map_err(SshError::Channel)?;
        channel
            .request_shell(false)
            .await
            .map_err(SshError::Channel)?;

        let (channel, writer) = channel.split();
        Ok((
            SshReader {
                channel,
                handle: Arc::clone(&self.handle),
            },
            SshWriter { channel: writer },
        ))
    }

    /// Open an SFTP subsystem channel on this session.
    pub async fn open_sftp(&self) -> Result<SftpSession, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(SshError::Channel)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(SshError::Channel)?;
        SftpSession::new(channel.into_stream())
            .await
            .map_err(|error| SshError::Sftp(error.to_string()))
    }

    /// Open a session channel running a non-interactive command.
    pub async fn open_exec(&self, command: &str) -> Result<(SshReader, SshExecWriter), SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(SshError::Channel)?;
        channel
            .exec(false, command.as_bytes().to_vec())
            .await
            .map_err(SshError::Channel)?;
        let (read_half, write_half) = channel.split();
        Ok((
            SshReader {
                channel: read_half,
                handle: Arc::clone(&self.handle),
            },
            SshExecWriter {
                channel: write_half,
            },
        ))
    }

    /// Open an SFTP subsystem channel exposed through the low-level session.
    ///
    /// Callers that must bound how much they read (for example directory
    /// listings) use this instead of the buffering high-level helpers.
    pub async fn open_raw_sftp(&self) -> Result<RawSftpSession, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(SshError::Channel)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(SshError::Channel)?;
        let session = RawSftpSession::new(channel.into_stream());
        session
            .init()
            .await
            .map_err(|error| SshError::Sftp(error.to_string()))?;
        Ok(session)
    }
}

impl SshConnection {
    pub async fn connect(target: SshTarget) -> Result<Self, SshError> {
        let session = SshSession::connect(target.clone()).await?;
        let (reader, writer) = session.open_shell(&target).await?;
        Ok(Self {
            reader,
            writer,
            host_fingerprint: session.host_fingerprint,
            handle: session.handle,
        })
    }

    pub async fn open_sftp(&self) -> Result<SftpSession, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(SshError::Channel)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(SshError::Channel)?;
        SftpSession::new(channel.into_stream())
            .await
            .map_err(|error| SshError::Sftp(error.to_string()))
    }

    pub async fn open_raw_sftp(&self) -> Result<RawSftpSession, SshError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(SshError::Channel)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(SshError::Channel)?;
        let session = RawSftpSession::new(channel.into_stream());
        session
            .init()
            .await
            .map_err(|error| SshError::Sftp(error.to_string()))?;
        Ok(session)
    }
}

impl SshReader {
    pub async fn next_event(&mut self) -> Option<TerminalEvent> {
        let message = self.channel.wait().await?;
        Some(match message {
            ChannelMsg::Data { data } => TerminalEvent::Data(data.to_vec()),
            ChannelMsg::ExtendedData { data, ext } => TerminalEvent::ExtendedData {
                code: ext,
                data: data.to_vec(),
            },
            ChannelMsg::ExitStatus { exit_status } => TerminalEvent::ExitStatus(exit_status),
            ChannelMsg::ExitSignal {
                signal_name,
                error_message,
                ..
            } => TerminalEvent::ExitSignal {
                name: format!("{signal_name:?}"),
                message: error_message,
            },
            ChannelMsg::Eof => TerminalEvent::Eof,
            ChannelMsg::Close => TerminalEvent::Closed,
            _ => TerminalEvent::Data(Vec::new()),
        })
    }

    pub async fn disconnect(&mut self) -> Result<(), SshError> {
        self.handle
            .disconnect(Disconnect::ByApplication, "client closing", "en")
            .await
            .map_err(SshError::Connect)
    }
}

impl SshWriter {
    pub async fn send_data(&self, data: impl Into<Bytes>) -> Result<(), SshError> {
        self.channel
            .data_bytes(data.into())
            .await
            .map_err(SshError::Channel)
    }

    pub async fn resize(&self, cols: u32, rows: u32) -> Result<(), SshError> {
        self.channel
            .window_change(cols.max(1), rows.max(1), 0, 0)
            .await
            .map_err(SshError::Channel)
    }
}

impl SshExecWriter {
    pub async fn send_data(&self, data: impl Into<Bytes>) -> Result<(), SshError> {
        self.channel
            .data_bytes(data.into())
            .await
            .map_err(SshError::Channel)
    }

    pub async fn eof(&self) -> Result<(), SshError> {
        self.channel.eof().await.map_err(SshError::Channel)
    }

    pub async fn close(&self) -> Result<(), SshError> {
        self.channel.close().await.map_err(SshError::Channel)
    }
}

fn fingerprint(key: &PublicKeyOrCertificate) -> String {
    match key {
        PublicKeyOrCertificate::PublicKey { key, .. } => {
            key.fingerprint(HashAlg::Sha256).to_string()
        }
        PublicKeyOrCertificate::Certificate(certificate) => certificate
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string(),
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

fn fingerprints_equal(expected: &str, actual: &str) -> bool {
    normalize_fingerprint(expected) == normalize_fingerprint(actual)
}

impl SshSession {
    /// Open an RFC 4254 `direct-tcpip` channel to `host:port` through this
    /// session. Used for local/dynamic (SOCKS5) port forwarding and jump-host
    /// style connections; the returned stream implements `AsyncRead` and
    /// `AsyncWrite`.
    pub async fn open_direct_tcpip(
        &self,
        host: &str,
        port: u16,
        originator_address: &str,
        originator_port: u16,
    ) -> Result<russh::ChannelStream<russh::client::Msg>, SshError> {
        let channel = self
            .handle
            .channel_open_direct_tcpip(
                host,
                u32::from(port),
                originator_address,
                u32::from(originator_port),
            )
            .await
            .map_err(SshError::Channel)?;
        Ok(channel.into_stream())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_normalization_allows_standard_prefix_and_padding() {
        assert_eq!(normalize_fingerprint("SHA256:abc="), "abc");
        assert!(fingerprints_equal("abc", "SHA256:abc="));
    }

    #[test]
    fn ssh_target_debug_redacts_credentials() {
        let target = SshTarget {
            host: "server.example.com".to_owned(),
            port: 22,
            username: "alice".to_owned(),
            password: "super-secret-password".to_owned(),
            private_key: Some(SshPrivateKey {
                pem: "-----BEGIN PRIVATE KEY-----secret".to_owned(),
                passphrase: Some("key-passphrase-secret".to_owned()),
            }),
            terminal: "xterm-256color".to_owned(),
            cols: 120,
            rows: 36,
            host_key_policy: HostKeyPolicy::TrustOnFirstUse,
            expected_fingerprint: None,
        };
        let debug = format!("{target:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("super-secret-password"));
        assert!(!debug.contains("PRIVATE KEY"));
        assert!(!debug.contains("key-passphrase-secret"));
    }
}
