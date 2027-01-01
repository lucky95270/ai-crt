use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ai_crt_protocol::{
    decode_resize, ConnectRequest, ConnectionProtocol, Frame, FrameKind, SessionStateMessage,
};
use axum::extract::ws::{Message, WebSocket};
use bytes::Bytes;
use futures_util::SinkExt;
use uuid::Uuid;

use crate::metrics::Metrics;
use crate::ws::{send_error, send_frame};

const WELCOME: &[u8] = concat!(
    "\x1b[2J\x1b[H",
    "\x1b[1;38;2;0;191;165mAI CRT\x1b[0m  clean-room remote terminal\r\n",
    "Demo shell is connected. Type \x1b[1mhelp\x1b[0m for available commands.\r\n\r\n",
    "\x1b[32mai-crt\x1b[0m:\x1b[36m~\x1b[0m$ "
)
.as_bytes();

const PROMPT: &[u8] = b"\x1b[32mai-crt\x1b[0m:\x1b[36mdemo\x1b[0m$ ";

pub(crate) async fn handle_demo(
    mut socket: WebSocket,
    request: ConnectRequest,
    metrics: Arc<Metrics>,
) {
    let session_id = Uuid::new_v4().to_string();
    let result = ai_crt_protocol::ConnectResult {
        ok: true,
        session_id,
        message: "demo session connected".to_owned(),
        host_fingerprint: None,
        demo: true,
        sftp_available: false,
        protocol: ConnectionProtocol::Demo,
    };
    if send_frame(
        &mut socket,
        &Frame::control(FrameKind::ConnectResult, 0, &result).expect("static frame"),
    )
    .await
    .is_err()
    {
        return;
    }
    if send_frame(
        &mut socket,
        &Frame::new(FrameKind::PtyOutput, 1, Bytes::copy_from_slice(WELCOME)),
    )
    .await
    .is_err()
    {
        return;
    }

    let mut output_seq = 2_u32;
    let mut line = Vec::new();
    let mut escape = EscapeState::Ground;
    let mut last_was_carriage_return = false;
    let mut cols = request.cols.clamp(1, 1024);
    let mut rows = request.rows.clamp(1, 1024);

    while let Some(Ok(message)) = socket.recv().await {
        let Message::Binary(bytes) = message else {
            if matches!(message, Message::Close(_)) {
                break;
            }
            continue;
        };
        let frame = match Frame::decode(&bytes) {
            Ok(frame) => frame,
            Err(error) => {
                let _ = send_error(&mut socket, 0, "bad_frame", &error.to_string()).await;
                continue;
            }
        };

        match frame.kind {
            FrameKind::PtyInput => {
                metrics.add_input_bytes(frame.payload.len());
                let mut output = Vec::new();
                let mut should_close = false;
                for &byte in frame.payload.iter() {
                    if escape != EscapeState::Ground {
                        match escape {
                            EscapeState::Escape => {
                                escape = if byte == b'[' || byte == b'O' {
                                    EscapeState::Csi
                                } else {
                                    EscapeState::Ground
                                };
                            }
                            EscapeState::Csi => {
                                if (0x40..=0x7e).contains(&byte) {
                                    escape = EscapeState::Ground;
                                }
                            }
                            EscapeState::Ground => {}
                        }
                        continue;
                    }

                    match byte {
                        0x1b => escape = EscapeState::Escape,
                        0x03 => {
                            line.clear();
                            output.extend_from_slice(b"^C\r\n");
                            output.extend_from_slice(PROMPT);
                        }
                        0x04 if line.is_empty() => {
                            output.extend_from_slice(b"logout\r\n");
                            should_close = true;
                        }
                        b'\r' | b'\n' => {
                            if byte == b'\n' && last_was_carriage_return {
                                last_was_carriage_return = false;
                                continue;
                            }
                            last_was_carriage_return = byte == b'\r';
                            output.extend_from_slice(b"\r\n");
                            let command = String::from_utf8_lossy(&line);
                            if !process_command(
                                command.trim(),
                                &mut output,
                                &mut should_close,
                                cols,
                                rows,
                            ) {
                                output.extend_from_slice(PROMPT);
                            }
                            line.clear();
                        }
                        0x7f | 0x08 => {
                            if line.pop().is_some() {
                                output.extend_from_slice(b"\x08 \x08");
                            }
                        }
                        0x20..=0x7e => {
                            line.push(byte);
                            output.push(byte);
                        }
                        0x09 => {
                            line.push(b' ');
                            output.push(b' ');
                        }
                        _ => {}
                    }
                }
                if !output.is_empty() {
                    metrics.add_output_bytes(output.len());
                    if send_frame(
                        &mut socket,
                        &Frame::new(FrameKind::PtyOutput, output_seq, Bytes::from(output)),
                    )
                    .await
                    .is_err()
                    {
                        break;
                    }
                    output_seq = output_seq.wrapping_add(1);
                }
                if should_close {
                    let state = SessionStateMessage {
                        state: "closed".to_owned(),
                        exit_code: Some(0),
                    };
                    let _ = send_frame(
                        &mut socket,
                        &Frame::control(FrameKind::SessionState, output_seq, &state)
                            .expect("static state"),
                    )
                    .await;
                    let _ = socket.close().await;
                    break;
                }
            }
            FrameKind::PtyResize => {
                if let Ok(resize) = decode_resize(&frame.payload) {
                    cols = resize.cols.clamp(1, 1024);
                    rows = resize.rows.clamp(1, 1024);
                }
            }
            FrameKind::Ping => {
                let _ = send_frame(
                    &mut socket,
                    &Frame::new(FrameKind::Pong, frame.seq, frame.payload),
                )
                .await;
            }
            FrameKind::Close => {
                let state = SessionStateMessage {
                    state: "closed".to_owned(),
                    exit_code: None,
                };
                let _ = send_frame(
                    &mut socket,
                    &Frame::control(FrameKind::SessionState, output_seq, &state)
                        .expect("static state"),
                )
                .await;
                let _ = socket.close().await;
                break;
            }
            FrameKind::Ack | FrameKind::FlowCredit | FrameKind::Pong => {}
            _ => {
                let _ = send_error(
                    &mut socket,
                    frame.seq,
                    "unexpected_frame",
                    "message kind is not valid after session setup",
                )
                .await;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscapeState {
    Ground,
    Escape,
    Csi,
}

fn process_command(
    command: &str,
    output: &mut Vec<u8>,
    should_close: &mut bool,
    cols: u32,
    rows: u32,
) -> bool {
    let mut parts = command.split_whitespace();
    let name = parts.next().unwrap_or("");
    match name {
        "" => true,
        "help" => {
            output.extend_from_slice(
                b"Commands:\r\n  help      show this command list\r\n  status    show session status\r\n  version   show ai-crt version\r\n  echo      print arguments\r\n  date      print current Unix time\r\n  clear     clear the terminal\r\n  exit      close the demo session\r\n",
            );
            false
        }
        "status" => {
            output.extend_from_slice(
                format!("status=connected mode=demo terminal={cols}x{rows}\r\n").as_bytes(),
            );
            false
        }
        "version" => {
            output
                .extend_from_slice(format!("ai-crt {}\r\n", env!("CARGO_PKG_VERSION")).as_bytes());
            false
        }
        "echo" => {
            output.extend_from_slice(parts.collect::<Vec<_>>().join(" ").as_bytes());
            output.extend_from_slice(b"\r\n");
            false
        }
        "date" => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            output.extend_from_slice(format!("{now}\r\n").as_bytes());
            false
        }
        "clear" => {
            output.extend_from_slice(b"\x1b[2J\x1b[H");
            false
        }
        "exit" | "logout" | "quit" => {
            *should_close = true;
            true
        }
        _ => {
            output.extend_from_slice(format!("{name}: command not found\r\n").as_bytes());
            false
        }
    }
}
