use std::sync::Arc;
use std::time::Duration;

use ai_crt_protocol::{
    decode_resize, ConnectRequest, ConnectResult, ConnectionProtocol, ErrorMessage, FileCommand,
    Frame, FrameKind, HostKeyPolicy, SessionStateMessage, SshAuthMethod,
};
use ai_crt_ssh::{SshConnection, SshError, SshPrivateKey, SshTarget, TerminalEvent};
use ai_crt_telnet::{TelnetConfig, TelnetConnection, TelnetError, TelnetEvent};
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
use crate::metrics::{Metrics, SessionGuard, SessionKind};
use crate::AppState;

const FILE_COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
const FILE_CHUNK_TIMEOUT: Duration = Duration::from_secs(30);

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

    let demo_host = request.host.eq_ignore_ascii_case("demo");
    let kind = match request.protocol {
        ConnectionProtocol::Demo => SessionKind::Demo,
        ConnectionProtocol::Telnet => SessionKind::Telnet,
        ConnectionProtocol::Ssh if demo_host => SessionKind::Demo,
        ConnectionProtocol::Ssh => SessionKind::Ssh,
    };
    let _session_guard = SessionGuard::start(Arc::clone(&state.metrics), kind);

    match request.protocol {
        ConnectionProtocol::Demo => handle_demo(socket, request, Arc::clone(&state.metrics)).await,
        ConnectionProtocol::Telnet => {
            handle_telnet(socket, request, Arc::clone(&state.metrics)).await
        }
        ConnectionProtocol::Ssh if demo_host => {
            handle_demo(socket, request, Arc::clone(&state.metrics)).await;
        }
        ConnectionProtocol::Ssh => handle_ssh(socket, request, state).await,
    }
}

async fn handle_ssh(mut socket: WebSocket, mut request: ConnectRequest, state: AppState) {
    if let Err(message) = validate_ssh_request(&request) {
        let _ = send_error(&mut socket, 0, "invalid_connect_request", message).await;
        return;
    }
    let stored_fingerprint = match lookup_known_host(&state, &request.host, request.port) {
        Ok(fingerprint) => fingerprint,
        Err(()) => {
            let _ = send_error(
                &mut socket,
                0,
                "known_hosts_error",
                "known-host store lock was poisoned",
            )
            .await;
            return;
        }
    };
    if let Err(error) = prepare_host_key(&mut request, stored_fingerprint.as_deref()) {
        let (code, message) = match error {
            HostKeyPreparationError::Mismatch => (
                "host_key_mismatch",
                "the requested fingerprint does not match the stored host key",
            ),
            HostKeyPreparationError::Untrusted => (
                "host_key_not_trusted",
                "strict host-key policy requires a stored or explicitly supplied fingerprint",
            ),
        };
        let _ = send_error(&mut socket, 0, code, message).await;
        return;
    }
    let private_key = if request.auth_method == SshAuthMethod::PublicKey {
        Some(SshPrivateKey {
            pem: request.private_key.clone().unwrap_or_default(),
            passphrase: request.passphrase.clone(),
        })
    } else {
        None
    };
    let password = if private_key.is_some() {
        String::new()
    } else {
        match request.password.clone() {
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
        }
    };

    let target = SshTarget {
        host: request.host.clone(),
        port: request.port,
        username: request.username.clone(),
        password,
        private_key,
        terminal: request.terminal.clone(),
        cols: request.cols.clamp(1, 1024),
        rows: request.rows.clamp(1, 1024),
        host_key_policy: request.host_key_policy,
        expected_fingerprint: request.expected_fingerprint.clone(),
    };

    let mut connection =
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
    if let Err((code, message)) = record_known_host(
        &state,
        &request.host,
        request.port,
        &connection.host_fingerprint,
    )
    .await
    {
        let _ = connection.reader.disconnect().await;
        let _ = send_error(&mut socket, 0, code, &message).await;
        return;
    }

    let session_id = Uuid::new_v4().to_string();
    let (sftp_result, raw_sftp_result) = tokio::join!(
        time::timeout(Duration::from_secs(10), connection.open_sftp()),
        time::timeout(Duration::from_secs(10), connection.open_raw_sftp()),
    );
    let sftp = match sftp_result {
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
    let raw_sftp = match raw_sftp_result {
        Ok(Ok(raw)) => Some(raw),
        Ok(Err(error)) => {
            tracing::debug!(%error, "low-level SFTP listing channel unavailable; using buffered listing");
            None
        }
        Err(_) => {
            tracing::debug!("low-level SFTP listing channel negotiation timed out");
            None
        }
    };
    let sftp_available = sftp.is_some();
    let mut file_session = sftp.map(|sftp| FileSession::new(sftp, raw_sftp));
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
        protocol: ConnectionProtocol::Ssh,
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
    let session_log: Option<Arc<std::sync::Mutex<std::fs::File>>> = match state.log_dir.as_deref() {
        Some(dir) => match open_session_log(dir, "ssh", &request.host, request.port) {
            Ok(file) => Some(Arc::new(std::sync::Mutex::new(file))),
            Err(error) => {
                tracing::warn!(%error, "failed to open session log");
                None
            }
        },
        None => None,
    };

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
                                state.metrics.add_input_bytes(frame.payload.len());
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
                                state.metrics.record_file_operation();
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
                                    let request_id = command.request_id();
                                    match time::timeout(
                                        FILE_COMMAND_TIMEOUT,
                                        files.handle_command(command, &mut sink, &mut output_seq),
                                    )
                                    .await
                                    {
                                        Ok(Ok(())) => {}
                                        Ok(Err(error)) => {
                                            let _ = send_sink_error(
                                                &mut sink,
                                                frame.seq,
                                                "file_operation_failed",
                                                &error.to_string(),
                                            )
                                            .await;
                                        }
                                        Err(_) => {
                                            let _ = send_file_error(
                                                &mut sink,
                                                request_id,
                                                "the remote SFTP server did not respond in time",
                                                &mut output_seq,
                                            )
                                            .await;
                                        }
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
                                state.metrics.add_input_bytes(frame.payload.len());
                                if let Some(files) = &mut file_session {
                                    match time::timeout(
                                        FILE_CHUNK_TIMEOUT,
                                        files.handle_chunk(
                                            frame.stream_id,
                                            frame.payload,
                                            &mut sink,
                                            &mut output_seq,
                                        ),
                                    )
                                    .await
                                    {
                                        Ok(Ok(())) => {}
                                        Ok(Err(error)) => {
                                            let _ = send_file_error(
                                                &mut sink,
                                                frame.stream_id,
                                                &error.to_string(),
                                                &mut output_seq,
                                            )
                                            .await;
                                        }
                                        Err(_) => {
                                            let _ = send_file_error(
                                                &mut sink,
                                                frame.stream_id,
                                                "the remote SFTP server did not accept the upload chunk in time",
                                                &mut output_seq,
                                            )
                                            .await;
                                        }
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
                            FrameKind::Ack | FrameKind::FlowCredit | FrameKind::Pong => {}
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
                        state.metrics.add_output_bytes(data.len());
                        if let Some(log) = &session_log {
                            if let Ok(mut file) = log.lock() {
                                use std::io::Write;
                                let _ = file.write_all(&data);
                                let _ = file.flush();
                            }
                        }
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

    if let Some(mut files) = file_session.take() {
        if time::timeout(Duration::from_secs(5), files.cleanup())
            .await
            .is_err()
        {
            tracing::warn!(
                "timed out while cleaning up pending SFTP uploads; continuing cleanup in background"
            );
            tokio::spawn(async move {
                files.cleanup().await;
                if !connection_closed {
                    let _ = reader.disconnect().await;
                }
            });
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
    }
    if !connection_closed {
        let _ = reader.disconnect().await;
    }
    let _ = sink.send(Message::Close(None)).await;
}

async fn handle_telnet(mut socket: WebSocket, request: ConnectRequest, metrics: Arc<Metrics>) {
    if let Err(message) = validate_telnet_request(&request) {
        let _ = send_error(&mut socket, 0, "invalid_connect_request", message).await;
        return;
    }

    let cols = request.cols.clamp(1, u16::MAX as u32) as u16;
    let rows = request.rows.clamp(1, u16::MAX as u32) as u16;
    let mut config = TelnetConfig::new(request.host.clone(), request.port);
    config.terminal_type = request.terminal.to_ascii_uppercase();
    config.cols = cols;
    config.rows = rows;
    config.connect_timeout = Duration::from_secs(15);

    let connection =
        match time::timeout(Duration::from_secs(20), TelnetConnection::connect(config)).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(error)) => {
                let _ = send_telnet_error(&mut socket, &error).await;
                return;
            }
            Err(_) => {
                let _ = send_error(
                    &mut socket,
                    0,
                    "connect_timeout",
                    "Telnet connection timed out after 20 seconds",
                )
                .await;
                return;
            }
        };

    let result = ConnectResult {
        ok: true,
        session_id: Uuid::new_v4().to_string(),
        message: "Telnet session connected".to_owned(),
        host_fingerprint: None,
        demo: false,
        sftp_available: false,
        protocol: ConnectionProtocol::Telnet,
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

    let TelnetConnection {
        mut reader, writer, ..
    } = connection;
    let (mut sink, mut stream) = socket.split();
    let mut heartbeat = time::interval_at(
        Instant::now() + Duration::from_secs(15),
        Duration::from_secs(15),
    );
    let mut output_seq = 0_u32;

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
                                metrics.add_input_bytes(frame.payload.len());
                                if let Err(error) = writer.send_data(frame.payload.as_ref()).await {
                                    let _ = send_sink_error(&mut sink, frame.seq, "telnet_write_failed", &error.to_string()).await;
                                    break;
                                }
                            }
                            FrameKind::PtyResize => {
                                match decode_resize(&frame.payload) {
                                    Ok(resize) => {
                                        let cols = resize.cols.clamp(1, u16::MAX as u32) as u16;
                                        let rows = resize.rows.clamp(1, u16::MAX as u32) as u16;
                                        if let Err(error) = writer.resize(cols, rows).await {
                                            let _ = send_sink_error(&mut sink, frame.seq, "telnet_resize_failed", &error.to_string()).await;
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
                                let state = Frame::control(FrameKind::SessionState, output_seq, &state)
                                    .expect("serializable state");
                                let _ = send_sink_frame(&mut sink, &state).await;
                                break;
                            }
                            FrameKind::FileCommand | FrameKind::FileProgress => {
                                let _ = send_sink_error(
                                    &mut sink,
                                    frame.seq,
                                    "sftp_unavailable",
                                    "Telnet sessions do not provide an SFTP filesystem",
                                ).await;
                            }
                            FrameKind::Ack | FrameKind::FlowCredit | FrameKind::Pong => {}
                            _ => {
                                let _ = send_sink_error(
                                    &mut sink,
                                    frame.seq,
                                    "unexpected_frame",
                                    "message kind is not valid during an active Telnet session",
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
                    Ok(Some(TelnetEvent::Data(data))) if !data.is_empty() => {
                        metrics.add_output_bytes(data.len());
                        let frame = Frame::new(FrameKind::PtyOutput, output_seq, Bytes::from(data));
                        if send_sink_frame(&mut sink, &frame).await.is_err() {
                            break;
                        }
                        output_seq = output_seq.wrapping_add(1);
                    }
                    Ok(Some(TelnetEvent::Data(_))) | Ok(Some(TelnetEvent::Subnegotiation { .. })) => {}
                    Ok(None) => {
                        let state = SessionStateMessage {
                            state: "closed".to_owned(),
                            exit_code: None,
                        };
                        let state = Frame::control(FrameKind::SessionState, output_seq, &state)
                            .expect("serializable state");
                        let _ = send_sink_frame(&mut sink, &state).await;
                        break;
                    }
                    Err(error) => {
                        let _ = send_sink_error(
                            &mut sink,
                            output_seq,
                            "telnet_read_failed",
                            &error.to_string(),
                        ).await;
                        break;
                    }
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

    let _ = writer.close().await;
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
        SshError::PrivateKeyInvalid(_) => "private_key_invalid",
        SshError::Connect(_) => "ssh_connect_failed",
        SshError::Channel(_) => "ssh_channel_failed",
        SshError::Sftp(_) => "sftp_failed",
    };
    send_error(socket, 0, code, &error.to_string()).await
}

async fn send_telnet_error(socket: &mut WebSocket, error: &TelnetError) -> Result<(), ()> {
    let code = match error {
        TelnetError::InvalidConfig(_) => "invalid_telnet_config",
        TelnetError::ConnectTimeout => "connect_timeout",
        TelnetError::Io(_) => "telnet_connect_failed",
        TelnetError::WriterClosed => "telnet_writer_closed",
        TelnetError::SubnegotiationTooLong { .. } | TelnetError::MalformedSubnegotiation => {
            "telnet_protocol_error"
        }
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

fn lookup_known_host(state: &AppState, host: &str, port: u16) -> Result<Option<String>, ()> {
    let mut store = state.known_host_store.lock().map_err(|_| ())?;
    store.refresh().map_err(|_| ())?;
    Ok(store.get(host, port).map(|entry| entry.fingerprint.clone()))
}

async fn record_known_host(
    state: &AppState,
    host: &str,
    port: u16,
    fingerprint: &str,
) -> Result<(), (&'static str, String)> {
    let store = std::sync::Arc::clone(&state.known_host_store);
    let host = host.to_owned();
    let fingerprint = fingerprint.to_owned();
    // The store fsyncs on every write; keep that blocking work off the async
    // worker threads so one slow disk cannot stall other sessions.
    tokio::task::spawn_blocking(move || {
        let mut store = store.lock().map_err(|_| {
            (
                "known_hosts_error",
                "known-host store lock was poisoned".to_owned(),
            )
        })?;
        store
            .record(&host, port, &fingerprint)
            .map(|_| ())
            .map_err(|error| match error {
                ai_crt_store::KnownHostError::Conflict { .. } => (
                    "host_key_mismatch",
                    "the observed host key conflicts with the stored fingerprint".to_owned(),
                ),
                error => ("known_hosts_error", error.to_string()),
            })
    })
    .await
    .unwrap_or_else(|error| {
        Err((
            "known_hosts_error",
            format!("known-host store task failed: {error}"),
        ))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostKeyPreparationError {
    Mismatch,
    Untrusted,
}

fn prepare_host_key(
    request: &mut ConnectRequest,
    stored_fingerprint: Option<&str>,
) -> Result<(), HostKeyPreparationError> {
    if let Some(stored) = stored_fingerprint {
        if request
            .expected_fingerprint
            .as_deref()
            .is_some_and(|requested| {
                normalize_fingerprint(requested) != normalize_fingerprint(stored)
            })
        {
            return Err(HostKeyPreparationError::Mismatch);
        }
        request.expected_fingerprint = Some(stored.to_owned());
        return Ok(());
    }
    if request.host_key_policy == HostKeyPolicy::Strict && request.expected_fingerprint.is_none() {
        return Err(HostKeyPreparationError::Untrusted);
    }
    Ok(())
}

fn normalize_fingerprint(input: &str) -> String {
    input
        .trim()
        .strip_prefix("SHA256:")
        .unwrap_or(input.trim())
        .trim_end_matches('=')
        .to_owned()
}

fn validate_ssh_request(request: &ConnectRequest) -> Result<(), &'static str> {
    if request.host.is_empty()
        || request.host.chars().count() > 255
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
        || request.username.chars().count() > 255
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
    if request.auth_method == SshAuthMethod::PublicKey {
        let Some(private_key) = request.private_key.as_deref() else {
            return Err("public-key authentication requires a private key");
        };
        if private_key.is_empty() || private_key.len() > 262_144 || private_key.contains('\0') {
            return Err("private key is empty, too large, or contains NUL bytes");
        }
        if request
            .passphrase
            .as_deref()
            .is_some_and(|passphrase| passphrase.len() > 8192)
        {
            return Err("private-key passphrase is too long");
        }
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
    }
    Ok(())
}

fn validate_telnet_request(request: &ConnectRequest) -> Result<(), &'static str> {
    if request.host.is_empty()
        || request.host.chars().count() > 255
        || request
            .host
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("Telnet host must be 1-255 non-whitespace characters");
    }
    if request.port == 0 {
        return Err("Telnet port must be between 1 and 65535");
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
    if request.cols == 0 || request.rows == 0 {
        return Err("terminal dimensions must be greater than zero");
    }
    Ok(())
}

/// Open a new session log file `<dir>/session-<millis>-<protocol>-<host>-<port>.log`.
fn open_session_log(
    dir: &std::path::Path,
    protocol: &str,
    host: &str,
    port: u16,
) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let safe_host: String = host
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ':') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!(
        "session-{millis}-{protocol}-{safe_host}-{port}.log"
    ));
    std::fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(path)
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
            protocol: ConnectionProtocol::Ssh,
            host: "example.com".to_owned(),
            port: 22,
            username: "alice".to_owned(),
            password: Some("secret".to_owned()),
            auth_method: SshAuthMethod::Password,
            private_key: None,
            passphrase: None,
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
            protocol: ConnectionProtocol::Ssh,
            host: "server.example.com".to_owned(),
            port: 2222,
            username: "alice".to_owned(),
            password: Some("secret".to_owned()),
            auth_method: SshAuthMethod::Password,
            private_key: None,
            passphrase: None,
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

        let mut strict = valid;
        strict.host_key_policy = HostKeyPolicy::Strict;
        assert!(validate_ssh_request(&strict).is_ok());
    }

    #[test]
    fn host_key_preparation_resolves_store_and_rejects_conflicts() {
        let mut request = ConnectRequest {
            auth_token: None,
            protocol: ConnectionProtocol::Ssh,
            host: "server.example.com".to_owned(),
            port: 2222,
            username: "alice".to_owned(),
            password: Some("secret".to_owned()),
            auth_method: SshAuthMethod::Password,
            private_key: None,
            passphrase: None,
            cols: 120,
            rows: 36,
            terminal: "xterm-256color".to_owned(),
            host_key_policy: HostKeyPolicy::Strict,
            expected_fingerprint: None,
        };
        assert_eq!(
            prepare_host_key(&mut request, None),
            Err(HostKeyPreparationError::Untrusted)
        );
        assert_eq!(prepare_host_key(&mut request, Some("stored")), Ok(()));
        assert_eq!(request.expected_fingerprint.as_deref(), Some("stored"));

        request.expected_fingerprint = Some("SHA256:stored=".to_owned());
        assert_eq!(prepare_host_key(&mut request, Some("stored")), Ok(()));
        request.expected_fingerprint = Some("different".to_owned());
        assert_eq!(
            prepare_host_key(&mut request, Some("stored")),
            Err(HostKeyPreparationError::Mismatch)
        );
    }

    #[tokio::test]
    async fn known_host_store_records_keys_and_detects_changes() {
        let state = AppState {
            log_dir: None,
            auth_token: None,
            allowed_origins: std::sync::Arc::new(Vec::new()),
            profile_store: std::sync::Arc::new(std::sync::Mutex::new(
                ai_crt_store::ProfileStore::open(std::env::temp_dir().join(format!(
                    "ai-crt-ws-profile-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("open profile store"),
            )),
            known_host_store: std::sync::Arc::new(std::sync::Mutex::new(
                ai_crt_store::KnownHostStore::open(std::env::temp_dir().join(format!(
                    "ai-crt-ws-known-hosts-{}.json",
                    Uuid::new_v4().simple()
                )))
                .expect("open known-host store"),
            )),
            metrics: std::sync::Arc::new(crate::metrics::Metrics::default()),
            update_feed: None,
            update_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
        };
        assert_eq!(lookup_known_host(&state, "Example.COM", 2222), Ok(None));
        assert_eq!(
            record_known_host(&state, "Example.COM", 2222, "SHA256:first=").await,
            Ok(())
        );
        assert_eq!(
            lookup_known_host(&state, "example.com", 2222),
            Ok(Some("first".to_owned()))
        );
        assert!(matches!(
            record_known_host(&state, "example.com", 2222, "second").await,
            Err(("host_key_mismatch", _))
        ));
        assert_eq!(
            lookup_known_host(&state, "EXAMPLE.COM", 2222),
            Ok(Some("first".to_owned()))
        );
    }
}
