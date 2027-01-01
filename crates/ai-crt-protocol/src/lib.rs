use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const PROTOCOL_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 16;
pub const MAX_PAYLOAD_LEN: usize = 8 * 1024 * 1024;
pub const FILE_CHUNK_SIZE: usize = 64 * 1024;
pub const MAX_FILE_TRANSFER_LEN: u64 = 64 * 1024 * 1024;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Hello = 1,
    HelloAck = 2,
    Connect = 3,
    ConnectResult = 4,
    PtyInput = 5,
    PtyOutput = 6,
    PtyResize = 7,
    FlowCredit = 8,
    Ack = 9,
    Ping = 10,
    Pong = 11,
    Error = 12,
    SessionState = 13,
    FileCommand = 14,
    FileProgress = 15,
    Close = 16,
}

impl FrameKind {
    pub fn from_u8(value: u8) -> Result<Self, ProtocolError> {
        match value {
            1 => Ok(Self::Hello),
            2 => Ok(Self::HelloAck),
            3 => Ok(Self::Connect),
            4 => Ok(Self::ConnectResult),
            5 => Ok(Self::PtyInput),
            6 => Ok(Self::PtyOutput),
            7 => Ok(Self::PtyResize),
            8 => Ok(Self::FlowCredit),
            9 => Ok(Self::Ack),
            10 => Ok(Self::Ping),
            11 => Ok(Self::Pong),
            12 => Ok(Self::Error),
            13 => Ok(Self::SessionState),
            14 => Ok(Self::FileCommand),
            15 => Ok(Self::FileProgress),
            16 => Ok(Self::Close),
            other => Err(ProtocolError::UnknownKind(other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: FrameKind,
    pub flags: u16,
    pub stream_id: u32,
    pub seq: u32,
    pub payload: Bytes,
}

impl Frame {
    pub fn new(kind: FrameKind, seq: u32, payload: impl Into<Bytes>) -> Self {
        Self {
            kind,
            flags: 0,
            stream_id: 0,
            seq,
            payload: payload.into(),
        }
    }

    pub fn encode(&self) -> Result<Bytes, ProtocolError> {
        let payload_len = self.payload.len();
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge(payload_len));
        }
        let mut output = BytesMut::with_capacity(HEADER_LEN + payload_len);
        output.put_u8(PROTOCOL_VERSION);
        output.put_u8(self.kind as u8);
        output.put_u16(self.flags);
        output.put_u32(self.stream_id);
        output.put_u32(self.seq);
        output.put_u32(payload_len as u32);
        output.extend_from_slice(&self.payload);
        Ok(output.freeze())
    }

    pub fn decode(input: &[u8]) -> Result<Self, ProtocolError> {
        if input.len() < HEADER_LEN {
            return Err(ProtocolError::Truncated {
                expected: HEADER_LEN,
                actual: input.len(),
            });
        }
        if input[0] != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(input[0]));
        }
        let kind = FrameKind::from_u8(input[1])?;
        let flags = u16::from_be_bytes([input[2], input[3]]);
        let stream_id = u32::from_be_bytes([input[4], input[5], input[6], input[7]]);
        let seq = u32::from_be_bytes([input[8], input[9], input[10], input[11]]);
        let length = u32::from_be_bytes([input[12], input[13], input[14], input[15]]) as usize;
        if length > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge(length));
        }
        let expected = HEADER_LEN + length;
        if input.len() != expected {
            return Err(ProtocolError::LengthMismatch {
                expected,
                actual: input.len(),
            });
        }
        Ok(Self {
            kind,
            flags,
            stream_id,
            seq,
            payload: Bytes::copy_from_slice(&input[HEADER_LEN..]),
        })
    }

    pub fn control<T: Serialize>(
        kind: FrameKind,
        seq: u32,
        value: &T,
    ) -> Result<Self, ProtocolError> {
        let payload = serde_json::to_vec(value)?;
        Ok(Self::new(kind, seq, payload))
    }

    pub fn parse_control<T: for<'de> Deserialize<'de>>(&self) -> Result<T, ProtocolError> {
        Ok(serde_json::from_slice(&self.payload)?)
    }
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("frame truncated: expected at least {expected} bytes, got {actual}")]
    Truncated { expected: usize, actual: usize },
    #[error("unsupported protocol version {0}")]
    UnsupportedVersion(u8),
    #[error("unknown frame kind {0}")]
    UnknownKind(u8),
    #[error("payload too large: {0} bytes")]
    PayloadTooLarge(usize),
    #[error("frame length mismatch: expected {expected} bytes, got {actual}")]
    LengthMismatch { expected: usize, actual: usize },
    #[error("invalid JSON control payload: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKeyPolicy {
    #[default]
    Strict,
    TrustOnFirstUse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionProtocol {
    #[default]
    Ssh,
    Telnet,
    Demo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthMethod {
    #[default]
    Password,
    PublicKey,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectRequest {
    #[serde(default)]
    pub auth_token: Option<String>,
    #[serde(default)]
    pub protocol: ConnectionProtocol,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_username")]
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub auth_method: SshAuthMethod,
    #[serde(default)]
    pub private_key: Option<String>,
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u32,
    #[serde(default = "default_rows")]
    pub rows: u32,
    #[serde(default = "default_terminal")]
    pub terminal: String,
    #[serde(default)]
    pub host_key_policy: HostKeyPolicy,
    #[serde(default)]
    pub expected_fingerprint: Option<String>,
}

impl std::fmt::Debug for ConnectRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConnectRequest")
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "<redacted>"),
            )
            .field("protocol", &self.protocol)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("auth_method", &self.auth_method)
            .field(
                "private_key",
                &self.private_key.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("terminal", &self.terminal)
            .field("host_key_policy", &self.host_key_policy)
            .field("expected_fingerprint", &self.expected_fingerprint)
            .finish()
    }
}

fn default_host() -> String {
    "demo".to_owned()
}

fn default_port() -> u16 {
    22
}

fn default_username() -> String {
    "root".to_owned()
}

fn default_cols() -> u32 {
    120
}

fn default_rows() -> u32 {
    36
}

fn default_terminal() -> String {
    "xterm-256color".to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectResult {
    pub ok: bool,
    pub session_id: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_fingerprint: Option<String>,
    #[serde(default)]
    pub demo: bool,
    #[serde(default)]
    pub sftp_available: bool,
    #[serde(default)]
    pub protocol: ConnectionProtocol,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorMessage {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStateMessage {
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResizePayload {
    pub cols: u32,
    pub rows: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub kind: FileKind,
    pub size: u64,
    pub permissions: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_unix: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FileCommand {
    List {
        request_id: u32,
        path: String,
    },
    Download {
        request_id: u32,
        path: String,
    },
    UploadStart {
        request_id: u32,
        path: String,
        size: u64,
        #[serde(default)]
        overwrite: bool,
    },
    UploadFinish {
        request_id: u32,
    },
    Mkdir {
        request_id: u32,
        path: String,
    },
    Remove {
        request_id: u32,
        path: String,
    },
    Rename {
        request_id: u32,
        from: String,
        to: String,
    },
    Cancel {
        request_id: u32,
    },
}

impl FileCommand {
    pub fn request_id(&self) -> u32 {
        match self {
            Self::List { request_id, .. }
            | Self::Download { request_id, .. }
            | Self::UploadStart { request_id, .. }
            | Self::UploadFinish { request_id }
            | Self::Mkdir { request_id, .. }
            | Self::Remove { request_id, .. }
            | Self::Rename { request_id, .. }
            | Self::Cancel { request_id } => *request_id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResponse {
    pub request_id: u32,
    pub action: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<FileEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl FileResponse {
    pub fn ok(request_id: u32, action: impl Into<String>) -> Self {
        Self {
            request_id,
            action: action.into(),
            ok: true,
            path: None,
            size: None,
            entries: None,
            error: None,
        }
    }

    pub fn error(request_id: u32, action: impl Into<String>, error: impl Into<String>) -> Self {
        Self {
            request_id,
            action: action.into(),
            ok: false,
            path: None,
            size: None,
            entries: None,
            error: Some(error.into()),
        }
    }
}

pub fn encode_resize(cols: u32, rows: u32) -> Bytes {
    let mut output = BytesMut::with_capacity(8);
    output.put_u32(cols);
    output.put_u32(rows);
    output.freeze()
}

pub fn decode_resize(payload: &[u8]) -> Result<ResizePayload, ProtocolError> {
    if payload.len() != 8 {
        return Err(ProtocolError::LengthMismatch {
            expected: 8,
            actual: payload.len(),
        });
    }
    Ok(ResizePayload {
        cols: u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]),
        rows: u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip() {
        let mut frame = Frame::new(FrameKind::PtyOutput, 42, Bytes::from_static(b"hello"));
        frame.flags = 7;
        frame.stream_id = 9;
        let encoded = frame.encode().unwrap();
        assert_eq!(encoded.len(), HEADER_LEN + 5);
        assert_eq!(Frame::decode(&encoded).unwrap(), frame);
    }

    #[test]
    fn control_round_trip() {
        let request = ConnectRequest {
            auth_token: Some("gateway-secret-token".to_owned()),
            protocol: ConnectionProtocol::Ssh,
            host: "example.com".to_owned(),
            port: 2222,
            username: "alice".to_owned(),
            password: Some("super-secret-value".to_owned()),
            auth_method: SshAuthMethod::Password,
            private_key: Some("-----BEGIN PRIVATE KEY-----secret".to_owned()),
            passphrase: Some("key-passphrase-secret".to_owned()),
            cols: 100,
            rows: 30,
            terminal: "xterm-256color".to_owned(),
            host_key_policy: HostKeyPolicy::TrustOnFirstUse,
            expected_fingerprint: None,
        };
        let frame = Frame::control(FrameKind::Connect, 1, &request).unwrap();
        let decoded: ConnectRequest = frame.parse_control().unwrap();
        assert_eq!(decoded, request);
        let debug = format!("{request:?}");
        assert!(!debug.contains("gateway-secret-token"));
        assert!(!debug.contains("super-secret-value"));
        assert!(!debug.contains("PRIVATE KEY"));
        assert!(!debug.contains("key-passphrase-secret"));
    }

    #[test]
    fn rejects_truncated_frame() {
        assert!(matches!(
            Frame::decode(&[1, 2, 3]),
            Err(ProtocolError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_trailing_bytes() {
        let frame = Frame::new(FrameKind::Ping, 0, Bytes::new());
        let mut encoded = frame.encode().unwrap().to_vec();
        encoded.push(0);
        assert!(matches!(
            Frame::decode(&encoded),
            Err(ProtocolError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn resize_round_trip() {
        let payload = encode_resize(132, 43);
        assert_eq!(
            decode_resize(&payload).unwrap(),
            ResizePayload {
                cols: 132,
                rows: 43
            }
        );
    }

    #[test]
    fn file_command_tags_are_stable() {
        let command = FileCommand::List {
            request_id: 9,
            path: "/tmp".to_owned(),
        };
        let value = serde_json::to_value(&command).unwrap();
        assert_eq!(value["action"], "list");
        assert_eq!(value["request_id"], 9);
        let decoded: FileCommand = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, command);
    }
}
