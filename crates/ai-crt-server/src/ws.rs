use std::time::Duration;

use ai_crt_protocol::{
    decode_resize, ConnectRequest, ConnectResult, ErrorMessage, FileCommand, Frame, FrameKind,
    SessionStateMessage,
};
use ai_crt_ssh::{SshConnection, SshError, SshTarget, TerminalEvent};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use subtle::ConstantTimeEq;
use tokio::time::{self, Instant};
use uuid::Uuid;

use crate::demo::handle_demo;
use crate::files::{send_file_error, FileSession};
use crate::AppState;

pub(crate) async fn terminal_ws(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if !origin_allowed(&headers, &state.allowed_origins) {
        return (StatusCode::FORBIDDEN, "websocket origin is not allowed").into_response();
    }
    ws.max_message_size(ai_crt_protocol::MAX_PAYLOAD_LEN + ai_crt_protocol::HEADER_LEN)
        .max_frame_size(ai_crt_protocol::MAX_PAYLOAD_LEN + ai_crt_protocol::HEADER_LEN)
        .on_upgrade(move |socket| handle_socket(socket, state))
}

pub(crate) async fn send_frame(socket: &mut WebSocket, frame: &Frame) -> Result<(), ()> {
    let encoded = frame.encode().map_err(|_| ())?;
    socket.send(Message::Binary(encoded)).await.map_err(|_| ())
}

pub(crate) async fn send_error(
    socket: &mut WebSocket,
    seq: u32,
    code: &str,
    message: &str,
) -> Result<(), ()> {
    let error = ErrorMessage {
        code: code.to_owned(),
        message: message.to_owned(),
    };
    let frame = Frame::control(FrameKind::Error, seq, &error).map_err(|_| ())?;
    send_frame(socket, &frame).await
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    let first = match time::timeout(Duration::from_secs(10), socket.recv()).await {
        Ok(Some(Ok(Message::Binary(bytes)))) => bytes,
        Ok(Some(Ok(_))) => {
            let _ = send_error(
                &mut socket,
                0,
                "binary_required",
                "the first message must be a binary Connect frame",
            )
            .await;
            return;
        }
        _ => return,
    };

    let frame = match Frame::decode(&first) {
        Ok(frame) => frame,
        Err(error) => {
            let _ = send_error(&mut socket, 0, "bad_frame", &error.to_string()).await;
            return;
        }
    };
    if frame.kind != FrameKind::Connect {
        let _ = send_error(
            &mut socket,
            frame.seq,
            "connect_required",
            "the first frame must have kind Connect",
        )
        .await;
        return;
    }
    let request: ConnectRequest = match frame.parse_control() {
        Ok(request) => request,
        Err(error) => {
            let _ = send_error(
                &mut socket,
                frame.seq,
                "bad_connect_request",
                &error.to_string(),
            )
            .await;
            return;
        }
    };

    if !authorized(&request, state.auth_token.as_deref()) {
        let _ = send_error(
            &mut socket,
            frame.seq,
            "unauthorized",
            "the gateway rejected the session token",
        )
        .await;
        return;
    }

    if request.host.eq_ignore_ascii_case("demo") {
        handle_demo(socket, request).await;
    } else {
        handle_ssh(socket, request).await;
    }
}

async fn handle_ssh(mut socket: WebSocket, request: ConnectRequest) {
    if let Err(message) = validate_ssh_request(&request) {
        let _ = send_error(&mut socket, 0, "invalid_connect_request", message).await;
        return;
    }
    let password = match request.password.clone() {
        Some(password) if !password.is_empty() => password,
        _ => {
            let _ = send_error(
                &mut socket,
                0,
                "password_required",
                "password authentication requires a non-empty password",
            )
            .await;
            return;
        }
    };

    let target = SshTarget {
        host: request.host.clone(),
        port: request.port,
        username: request.username.clone(),
        password,
        terminal: request.terminal.clone(),
        cols: request.cols.clamp(1, 1024),
        rows: request.rows.clamp(1, 1024),
        host_key_policy: request.host_key_policy,
        expected_fingerprint: request.expected_fingerprint.clone(),
    };

    let connection =
        match time::timeout(Duration::from_secs(25), SshConnection::connect(target)).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(error)) => {
                let _ = send_ssh_error(&mut socket, &error).await;
                return;
            }
            Err(_) => {
                let _ = send_error(
                    &mut socket,
                    0,
                    "connect_timeout",
                    "SSH connection timed out after 25 seconds",
                )
                .await;
                return;
            }
        };

    let session_id = Uuid::new_v4().to_string();
    let sftp = match time::timeout(Duration::from_secs(10), connection.open_sftp()).await {
        Ok(Ok(sftp)) => Some(sftp),
        Ok(Err(error)) => {
            tracing::debug!(%error, "SFTP subsystem is unavailable for this SSH session");
            None
        }
        Err(_) => {
            tracing::debug!("SFTP subsystem negotiation timed out");
            None
        }
    };
    let sftp_available = sftp.is_some();
    let mut file_session = sftp.map(FileSession::new);
    let result = ConnectResult {
        ok: true,
        session_id,
        message: if sftp_available {
            "SSH session connected; SFTP ready".to_owned()
        } else {
            "SSH session connected; SFTP unavailable".to_owned()
        },
        host_fingerprint: Some(connection.host_fingerprint.clone()),
        demo: false,
        sftp_available,
    };
    if send_frame(
        &mut socket,
        &Frame::control(FrameKind::ConnectResult, 0, &result).expect("serializable result"),
    )
    .await
    .is_err()
    {
        return;
    }

    let SshConnection {
        mut reader, writer, ..
    } = connection;
    let (mut sink, mut stream) = socket.split();
    let mut heartbeat = time::interval_at(
        Instant::now() + Duration::from_secs(15),
        Duration::from_secs(15),
    );
    let mut output_seq = 0_u32;
    let mut connection_closed = false;

    loop {
        tokio::select! {
            incoming = stream.next() => {
                let Some(Ok(message)) = incoming else {
                    break;
                };
                match message {
                    Message::Binary(bytes) => {
                        let frame = match Frame::decode(&bytes) {
                            Ok(frame) => frame,
                            Err(error) => {
                                let _ = send_sink_error(&mut sink, 0, "bad_frame", &error.to_string()).await;
                                continue;
                            }
                        };
                        match frame.kind {
                            FrameKind::PtyInput => {
                                let seq = frame.seq;
                                if let Err(error) = writer.send_data(frame.payload).await {
                                    let _ = send_sink_error(&mut sink, seq, "ssh_write_failed", &error.to_string()).await;
                                    break;
                                }
                            }
                            FrameKind::PtyResize => {
                                match decode_resize(&frame.payload) {
                                    Ok(resize) => {
                                        if let Err(error) = writer.resize(resize.cols, resize.rows).await {
                                            let _ = send_sink_error(&mut sink, frame.seq, "ssh_resize_failed", &error.to_string()).await;
                                            break;
                                        }
                                    }
                                    Err(error) => {
                                        let _ = send_sink_error(&mut sink, frame.seq, "bad_resize", &error.to_string()).await;
                                    }
                                }
                            }
                            FrameKind::Ping => {
                                let pong = Frame::new(FrameKind::Pong, frame.seq, frame.payload);
                                if send_sink_frame(&mut sink, &pong).await.is_err() {
                                    break;
                                }
                            }
                            FrameKind::Close => {
                                let state = SessionStateMessage {
                                    state: "closed".to_owned(),
                                    exit_code: None,
                                };
                                let frame = Frame::control(FrameKind::SessionState, output_seq, &state)
                                    .expect("serializable state");
                                let _ = send_sink_frame(&mut sink, &frame).await;
                                break;
                            }
                            FrameKind::FileCommand => {
                                let command: FileCommand = match frame.parse_control() {
                                    Ok(command) => command,
                                    Err(error) => {
                                        let _ = send_sink_error(
                                            &mut sink,
                                            frame.seq,
                                            "bad_file_command",
                                            &error.to_string(),
                                        )
                                        .await;
                                        continue;
                                    }
                                };
                                if let Some(files) = &mut file_session {
                                    if let Err(error) = files
                                        .handle_command(command, &mut sink, &mut output_seq)
                                        .await
                                    {
                                        let _ = send_sink_error(
                                            &mut sink,
                                            frame.seq,
                                            "file_operation_failed",
                                            &error.to_string(),
                                        )
                                        .await;
                                    }
                                } else {
                                    send_file_unavailable(
                                        &mut sink,
                                        command.request_id(),
                                        &mut output_seq,
                                    )
                                    .await;
                                }
                            }
                            FrameKind::FileProgress => {
                                if let Some(files) = &mut file_session {
                                    if let Err(error) = files
                                        .handle_chunk(
                                            frame.stream_id,
                                            frame.payload,
                                            &mut sink,
                                            &mut output_seq,
                                        )
                                        .await
                                    {
                                        let _ = send_file_error(
                                            &mut sink,
                                            frame.stream_id,
                                            &error.to_string(),
                                            &mut output_seq,
                                        )
                                        .await;
                                    }
                                } else {
                                    send_file_unavailable(
                                        &mut sink,
                                        frame.stream_id,
                                        &mut output_seq,
                                    )
                                    .await;
                                }
                            }
                            FrameKind::Ack | FrameKind::FlowCredit => {}
                            _ => {
                                let _ = send_sink_error(
                                    &mut sink,
                                    frame.seq,
                                    "unexpected_frame",
                                    "message kind is not valid during an active SSH session",
                                ).await;
                            }
                        }
                    }
                    Message::Close(_) => break,
                    Message::Ping(payload) => {
                        if sink.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            event = reader.next_event() => {
                match event {
                    Some(TerminalEvent::Data(data)) | Some(TerminalEvent::ExtendedData { data, .. }) if !data.is_empty() => {
                        let frame = Frame::new(FrameKind::PtyOutput, output_seq, Bytes::from(data));
                        if send_sink_frame(&mut sink, &frame).await.is_err() {
                            break;
                        }
                        output_seq = output_seq.wrapping_add(1);
                    }
                    Some(TerminalEvent::ExitStatus(exit_code)) => {
                        let state = SessionStateMessage {
                            state: "exited".to_owned(),
                            exit_code: Some(exit_code),
                        };
                        let frame = Frame::control(FrameKind::SessionState, output_seq, &state)
                            .expect("serializable state");
                        let _ = send_sink_frame(&mut sink, &frame).await;
                        connection_closed = false;
                        break;
                    }
                    Some(TerminalEvent::ExitSignal { name, message }) => {
                        let _ = send_sink_error(
                            &mut sink,
                            output_seq,
                            "remote_signal",
                            &format!("remote process ended by {name}: {message}"),
                        ).await;
                        connection_closed = false;
                        break;
                    }
                    Some(TerminalEvent::Eof) | Some(TerminalEvent::Closed) | None => {
                        let state = SessionStateMessage {
                            state: "closed".to_owned(),
                            exit_code: None,
                        };
                        let frame = Frame::control(FrameKind::SessionState, output_seq, &state)
                            .expect("serializable state");
                        let _ = send_sink_frame(&mut sink, &frame).await;
                        connection_closed = true;
                        break;
                    }
                    Some(TerminalEvent::Data(_)) | Some(TerminalEvent::ExtendedData { .. }) => {}
                }
            }
            _ = heartbeat.tick() => {
                let ping = Frame::new(FrameKind::Ping, output_seq, Bytes::new());
                if send_sink_frame(&mut sink, &ping).await.is_err() {
                    break;
                }
            }
        }
    }

    if let Some(files) = &mut file_session {
        if time::timeout(Duration::from_secs(5), files.cleanup())
            .await
            .is_err()
        {
            tracing::warn!("timed out while cleaning up pending SFTP uploads");
        }
    }
    if !connection_closed {
        let _ = reader.disconnect().await;
    }
    let _ = sink.send(Message::Close(None)).await;
}

fn authorized(request: &ConnectRequest, expected_token: Option<&str>) -> bool {
    let Some(expected) = expected_token else {
        return true;
    };
    if expected.is_empty() {
        return false;
    }
    let Some(actual) = request.auth_token.as_deref() else {
        return false;
    };
    constant_time_equal(expected.as_bytes(), actual.as_bytes())
}

fn constant_time_equal(expected: &[u8], actual: &[u8]) -> bool {
    if expected.len() != actual.len() {
        return false;
    }
    bool::from(expected.ct_eq(actual))
}

fn origin_allowed(headers: &HeaderMap, allowed: &[String]) -> bool {
    let Some(origin) = headers.get("origin").and_then(|value| value.to_str().ok()) else {
        return true;
    };
    if allowed.iter().any(|candidate| candidate == origin) {
        return true;
    }
    let Some(origin_authority) = origin
        .split_once("://")
        .map(|(_, remainder)| remainder.split('/').next().unwrap_or(remainder))
    else {
        return false;
    };
    headers
        .get("host")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| host.eq_ignore_ascii_case(origin_authority))
}

async fn send_ssh_error(socket: &mut WebSocket, error: &SshError) -> Result<(), ()> {
    let code = match error {
        SshError::HostKeyMismatch { .. } => "host_key_mismatch",
        SshError::HostKeyNotTrusted { .. } => "host_key_not_trusted",
        SshError::HostKeyMissing => "host_key_missing",
        SshError::AuthenticationFailed => "authentication_failed",
        SshError::PasswordMissing => "password_required",
        SshError::Connect(_) => "ssh_connect_failed",
        SshError::Channel(_) => "ssh_channel_failed",
        SshError::Sftp(_) => "sftp_failed",
    };
    send_error(socket, 0, code, &error.to_string()).await
}

pub(crate) async fn send_sink_frame<S>(sink: &mut S, frame: &Frame) -> Result<(), ()>
where
    S: futures_util::Sink<Message, Error = axum::Error> + Unpin,
{
    let encoded = frame.encode().map_err(|_| ())?;
    sink.send(Message::Binary(encoded)).await.map_err(|_| ())
}

pub(crate) async fn send_sink_error<S>(
    sink: &mut S,
    seq: u32,
    code: &str,
    message: &str,
) -> Result<(), ()>
where
    S: futures_util::Sink<Message, Error = axum::Error> + Unpin,
{
    let error = ErrorMessage {
        code: code.to_owned(),
        message: message.to_owned(),
    };
    let frame = Frame::control(FrameKind::Error, seq, &error).map_err(|_| ())?;
    send_sink_frame(sink, &frame).await
}

async fn send_file_unavailable<S>(sink: &mut S, request_id: u32, output_seq: &mut u32)
where
    S: futures_util::Sink<Message, Error = axum::Error> + Unpin,
{
    let response = ai_crt_protocol::FileResponse::error(
        request_id,
        "sftp_unavailable",
        "the remote SSH server did not accept the SFTP subsystem",
    );
    let frame = Frame::control(FrameKind::FileCommand, *output_seq, &response)
        .expect("serializable file response");
    let _ = send_sink_frame(sink, &frame).await;
    *output_seq = output_seq.wrapping_add(1);
}

fn validate_ssh_request(request: &ConnectRequest) -> Result<(), &'static str> {
    if request.host.is_empty()
        || request.host.len() > 255
        || request
            .host
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("SSH host must be 1-255 non-whitespace characters");
    }
    if request.port == 0 {
        return Err("SSH port must be between 1 and 65535");
    }
    if request.username.is_empty()
        || request.username.len() > 255
        || request.username.chars().any(char::is_control)
    {
        return Err("SSH username must be 1-255 characters without control characters");
    }
    if request
        .password
        .as_deref()
        .is_some_and(|password| password.len() > 8192)
    {
        return Err("SSH password is too long");
    }
    if request.terminal.is_empty()
        || request.terminal.len() > 128
        || request
            .terminal
            .bytes()
            .any(|byte| !(0x21..=0x7e).contains(&byte))
    {
        return Err("terminal name must be 1-128 printable ASCII characters");
    }
    if let Some(fingerprint) = request.expected_fingerprint.as_deref() {
        let fingerprint = fingerprint.trim();
        if fingerprint.is_empty()
            || fingerprint.len() > 512
            || fingerprint.chars().any(|character| character.is_control())
        {
            return Err("host-key fingerprint is invalid or too long");
        }
    } else if request.host_key_policy == ai_crt_protocol::HostKeyPolicy::Strict {
        return Err("strict host-key policy requires a SHA-256 fingerprint");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_compare_requires_equal_length_and_bytes() {
        assert!(constant_time_equal(b"token", b"token"));
        assert!(!constant_time_equal(b"token", b"tokens"));
        assert!(!constant_time_equal(b"token", b"tokem"));
    }

    #[test]
    fn origin_accepts_same_host_and_allowlist() {
        let mut headers = HeaderMap::new();
        headers.insert("origin", "http://localhost:8787".parse().unwrap());
        headers.insert("host", "localhost:8787".parse().unwrap());
        assert!(origin_allowed(&headers, &[]));
        assert!(origin_allowed(
            &headers,
            &["http://localhost:8787".to_owned()]
        ));
        headers.insert("origin", "https://evil.example".parse().unwrap());
        assert!(!origin_allowed(&headers, &[]));
    }

    #[test]
    fn origin_without_header_is_allowed_for_non_browser_clients() {
        let headers = HeaderMap::new();
        assert!(origin_allowed(&headers, &[]));
    }

    #[test]
    fn origin_rejects_malformed_and_null_values() {
        let mut headers = HeaderMap::new();
        headers.insert("host", "localhost:8787".parse().unwrap());
        headers.insert("origin", "null".parse().unwrap());
        assert!(!origin_allowed(&headers, &[]));
        headers.insert("origin", "not-an-origin".parse().unwrap());
        assert!(!origin_allowed(&headers, &[]));
    }

    #[test]
    fn empty_configured_gateway_token_rejects_all_clients() {
        let request = ConnectRequest {
            auth_token: Some(String::new()),
            host: "example.com".to_owned(),
            port: 22,
            username: "alice".to_owned(),
            password: Some("secret".to_owned()),
            cols: 80,
            rows: 24,
            terminal: "xterm-256color".to_owned(),
            host_key_policy: ai_crt_protocol::HostKeyPolicy::TrustOnFirstUse,
            expected_fingerprint: None,
        };
        assert!(!authorized(&request, Some("")));
        assert!(!authorized(&request, Some("configured-token")));
    }

    #[test]
    fn ssh_request_validation_bounds_untrusted_fields() {
        let valid = ConnectRequest {
            auth_token: None,
            host: "server.example.com".to_owned(),
            port: 2222,
            username: "alice".to_owned(),
            password: Some("secret".to_owned()),
            cols: 120,
            rows: 36,
            terminal: "xterm-256color".to_owned(),
            host_key_policy: ai_crt_protocol::HostKeyPolicy::TrustOnFirstUse,
            expected_fingerprint: None,
        };
        assert!(validate_ssh_request(&valid).is_ok());

        let mut invalid = valid.clone();
        invalid.host = "bad host".to_owned();
        assert!(validate_ssh_request(&invalid).is_err());

        let mut invalid = valid.clone();
        invalid.port = 0;
        assert!(validate_ssh_request(&invalid).is_err());

        let mut invalid = valid.clone();
        invalid.username = "bad\nuser".to_owned();
        assert!(validate_ssh_request(&invalid).is_err());

        let mut invalid = valid.clone();
        invalid.terminal = "xterm\n".to_owned();
        assert!(validate_ssh_request(&invalid).is_err());

        let mut invalid = valid;
        invalid.host_key_policy = ai_crt_protocol::HostKeyPolicy::Strict;
        assert!(validate_ssh_request(&invalid).is_err());
    }
}
