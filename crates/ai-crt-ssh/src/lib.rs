use std::sync::{Arc, Mutex};
use std::time::Duration;

use ai_crt_protocol::HostKeyPolicy;
use bytes::Bytes;
use russh::client;
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Disconnect};
use russh_sftp::client::SftpSession;
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct SshTarget {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub terminal: String,
    pub cols: u32,
    pub rows: u32,
    pub host_key_policy: HostKeyPolicy,
    pub expected_fingerprint: Option<String>,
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

impl SshConnection {
    pub async fn connect(target: SshTarget) -> Result<Self, SshError> {
        let password = if target.password.is_empty() {
            return Err(SshError::PasswordMissing);
        } else {
            target.password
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

        let auth = session
            .authenticate_password(target.username, password)
            .await
            .map_err(SshError::Connect)?;
        if !auth.success() {
            return Err(SshError::AuthenticationFailed);
        }

        let handle = Arc::new(session);
        let channel = handle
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
        Ok(Self {
            reader: SshReader {
                channel,
                handle: Arc::clone(&handle),
            },
            writer: SshWriter { channel: writer },
            host_fingerprint,
            handle,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_normalization_allows_standard_prefix_and_padding() {
        assert_eq!(normalize_fingerprint("SHA256:abc="), "abc");
        assert!(fingerprints_equal("abc", "SHA256:abc="));
    }
}
