use std::collections::VecDeque;
use std::future::pending;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use bytes::{BufMut, Bytes, BytesMut};
use socket2::SockRef;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch, Mutex, Semaphore};
use tokio::time::{self, Instant, MissedTickBehavior};

pub const IAC: u8 = 255;
pub const DONT: u8 = 254;
pub const DO: u8 = 253;
pub const WONT: u8 = 252;
pub const WILL: u8 = 251;
pub const SB: u8 = 250;
pub const AYT: u8 = 246;
pub const NOP: u8 = 241;
pub const SE: u8 = 240;

pub const OPT_BINARY: u8 = 0;
pub const OPT_ECHO: u8 = 1;
pub const OPT_SUPPRESS_GO_AHEAD: u8 = 3;
pub const OPT_TERMINAL_TYPE: u8 = 24;
pub const OPT_NAWS: u8 = 31;

pub const TTYPE_IS: u8 = 0;
pub const TTYPE_SEND: u8 = 1;

pub const MAX_SUBNEGOTIATION_LEN: usize = 4096;
const READ_BUFFER_LEN: usize = 8192;
const OUTBOUND_QUEUE_LEN: usize = 64;
/// Maximum bytes that may wait in the outbound queue for a slow peer.
const MAX_OUTBOUND_BYTES: usize = 1024 * 1024;
/// Larger writes are split so no single message exceeds the byte budget.
const OUTBOUND_CHUNK_LEN: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TelnetConfig {
    pub host: String,
    pub port: u16,
    pub terminal_type: String,
    pub cols: u16,
    pub rows: u16,
    pub request_remote_echo: bool,
    pub request_remote_suppress_go_ahead: bool,
    pub announce_suppress_go_ahead: bool,
    pub announce_naws: bool,
    pub announce_terminal_type: bool,
    pub nodelay: bool,
    pub connect_timeout: Duration,
    pub keepalive_interval: Option<Duration>,
}

impl TelnetConfig {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            ..Self::default()
        }
    }

    fn validate(&self) -> Result<(), TelnetError> {
        if self.host.is_empty()
            || self.host.len() > 255
            || self.host.bytes().any(|byte| byte.is_ascii_control())
        {
            return Err(TelnetError::InvalidConfig(
                "host must be a non-empty address or hostname without control characters",
            ));
        }
        if self.terminal_type.is_empty()
            || self.terminal_type.len() > 64
            || !self
                .terminal_type
                .bytes()
                .all(|byte| (0x20..=0x7e).contains(&byte))
        {
            return Err(TelnetError::InvalidConfig(
                "terminal_type must contain 1-64 printable ASCII bytes",
            ));
        }
        if self.connect_timeout.is_zero() {
            return Err(TelnetError::InvalidConfig(
                "connect_timeout must be greater than zero",
            ));
        }
        if self
            .keepalive_interval
            .is_some_and(|interval| interval.is_zero())
        {
            return Err(TelnetError::InvalidConfig(
                "keepalive_interval must be None or greater than zero",
            ));
        }
        Ok(())
    }
}

impl Default for TelnetConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 23,
            terminal_type: "XTERM-256COLOR".to_owned(),
            cols: 80,
            rows: 24,
            request_remote_echo: true,
            request_remote_suppress_go_ahead: true,
            announce_suppress_go_ahead: true,
            announce_naws: true,
            announce_terminal_type: true,
            nodelay: true,
            connect_timeout: Duration::from_secs(15),
            keepalive_interval: Some(Duration::from_secs(30)),
        }
    }
}

#[derive(Debug, Error)]
pub enum TelnetError {
    #[error("invalid Telnet configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("Telnet TCP connection timed out")]
    ConnectTimeout,
    #[error("Telnet I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("Telnet writer task is closed")]
    WriterClosed,
    #[error("subnegotiation for Telnet option {option} exceeded {limit} bytes")]
    SubnegotiationTooLong { option: u8, limit: usize },
    #[error("malformed Telnet subnegotiation")]
    MalformedSubnegotiation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TelnetEvent {
    Data(Vec<u8>),
    Subnegotiation { option: u8, data: Vec<u8> },
}

#[derive(Debug)]
pub struct CodecOutput {
    pub events: Vec<TelnetEvent>,
    pub replies: Bytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParseMode {
    Data,
    Iac,
    Negotiation,
    SubnegotiationOption,
    Subnegotiation,
    SubnegotiationIac,
}

#[derive(Debug, PartialEq, Eq)]
enum ParserEvent {
    Data(Vec<u8>),
    Negotiation { verb: u8, option: u8 },
    Subnegotiation { option: u8, data: Vec<u8> },
}

#[derive(Debug)]
struct TelnetParser {
    mode: ParseMode,
    negotiation_verb: u8,
    subnegotiation_option: u8,
    subnegotiation_data: Vec<u8>,
    data: Vec<u8>,
}

impl Default for TelnetParser {
    fn default() -> Self {
        Self {
            mode: ParseMode::Data,
            negotiation_verb: 0,
            subnegotiation_option: 0,
            subnegotiation_data: Vec::new(),
            data: Vec::new(),
        }
    }
}

impl TelnetParser {
    fn feed(&mut self, input: &[u8]) -> Result<Vec<ParserEvent>, TelnetError> {
        let mut events = Vec::new();
        for &byte in input {
            match self.mode {
                ParseMode::Data => {
                    if byte == IAC {
                        self.flush_data(&mut events);
                        self.mode = ParseMode::Iac;
                    } else {
                        self.data.push(byte);
                    }
                }
                ParseMode::Iac => match byte {
                    IAC => {
                        self.data.push(IAC);
                        self.mode = ParseMode::Data;
                    }
                    WILL | WONT | DO | DONT => {
                        self.negotiation_verb = byte;
                        self.mode = ParseMode::Negotiation;
                    }
                    SB => {
                        self.mode = ParseMode::SubnegotiationOption;
                    }
                    _ => {
                        // NOP, AYT, urgent commands and unknown two-byte commands are
                        // transport control and are intentionally consumed here.
                        self.mode = ParseMode::Data;
                    }
                },
                ParseMode::Negotiation => {
                    events.push(ParserEvent::Negotiation {
                        verb: self.negotiation_verb,
                        option: byte,
                    });
                    self.mode = ParseMode::Data;
                }
                ParseMode::SubnegotiationOption => {
                    self.subnegotiation_option = byte;
                    self.subnegotiation_data.clear();
                    self.mode = ParseMode::Subnegotiation;
                }
                ParseMode::Subnegotiation => {
                    if byte == IAC {
                        self.mode = ParseMode::SubnegotiationIac;
                    } else {
                        if self.subnegotiation_data.len() >= MAX_SUBNEGOTIATION_LEN {
                            return Err(TelnetError::SubnegotiationTooLong {
                                option: self.subnegotiation_option,
                                limit: MAX_SUBNEGOTIATION_LEN,
                            });
                        }
                        self.subnegotiation_data.push(byte);
                    }
                }
                ParseMode::SubnegotiationIac => match byte {
                    SE => {
                        events.push(ParserEvent::Subnegotiation {
                            option: self.subnegotiation_option,
                            data: std::mem::take(&mut self.subnegotiation_data),
                        });
                        self.mode = ParseMode::Data;
                    }
                    IAC => {
                        if self.subnegotiation_data.len() >= MAX_SUBNEGOTIATION_LEN {
                            return Err(TelnetError::SubnegotiationTooLong {
                                option: self.subnegotiation_option,
                                limit: MAX_SUBNEGOTIATION_LEN,
                            });
                        }
                        self.subnegotiation_data.push(IAC);
                        self.mode = ParseMode::Subnegotiation;
                    }
                    _ => return Err(TelnetError::MalformedSubnegotiation),
                },
            }
        }
        self.flush_data(&mut events);
        Ok(events)
    }

    fn flush_data(&mut self, events: &mut Vec<ParserEvent>) {
        if !self.data.is_empty() {
            events.push(ParserEvent::Data(std::mem::take(&mut self.data)));
        }
    }
}

#[derive(Debug)]
pub struct TelnetCodec {
    parser: TelnetParser,
    terminal_type: String,
    cols: u16,
    rows: u16,
    local_enabled: [bool; 256],
    local_offered: [bool; 256],
    remote_enabled: [bool; 256],
    remote_requested: [bool; 256],
}

impl TelnetCodec {
    pub fn new(config: &TelnetConfig) -> Self {
        Self {
            parser: TelnetParser::default(),
            terminal_type: config.terminal_type.clone(),
            cols: config.cols.max(1),
            rows: config.rows.max(1),
            local_enabled: [false; 256],
            local_offered: [false; 256],
            remote_enabled: [false; 256],
            remote_requested: [false; 256],
        }
    }

    pub fn initial_negotiation(&mut self, config: &TelnetConfig) -> Bytes {
        let mut output = BytesMut::new();
        if config.request_remote_echo {
            push_command(&mut output, DO, OPT_ECHO);
            self.remote_requested[usize::from(OPT_ECHO)] = true;
        }
        if config.request_remote_suppress_go_ahead {
            push_command(&mut output, DO, OPT_SUPPRESS_GO_AHEAD);
            self.remote_requested[usize::from(OPT_SUPPRESS_GO_AHEAD)] = true;
        }
        if config.announce_suppress_go_ahead {
            push_command(&mut output, WILL, OPT_SUPPRESS_GO_AHEAD);
            self.local_offered[usize::from(OPT_SUPPRESS_GO_AHEAD)] = true;
        }
        if config.announce_naws {
            push_command(&mut output, WILL, OPT_NAWS);
            self.local_offered[usize::from(OPT_NAWS)] = true;
        }
        if config.announce_terminal_type {
            push_command(&mut output, WILL, OPT_TERMINAL_TYPE);
            self.local_offered[usize::from(OPT_TERMINAL_TYPE)] = true;
        }
        output.freeze()
    }

    pub fn feed(&mut self, input: &[u8]) -> Result<CodecOutput, TelnetError> {
        let parser_events = self.parser.feed(input)?;
        let mut events = Vec::new();
        let mut replies = BytesMut::new();
        for event in parser_events {
            match event {
                ParserEvent::Data(data) => events.push(TelnetEvent::Data(data)),
                ParserEvent::Negotiation { verb, option } => {
                    self.handle_negotiation(verb, option, &mut replies);
                }
                ParserEvent::Subnegotiation { option, data } => {
                    self.handle_subnegotiation(option, data, &mut events, &mut replies);
                }
            }
        }
        Ok(CodecOutput {
            events,
            replies: replies.freeze(),
        })
    }

    pub fn set_window_size(&mut self, cols: u16, rows: u16) -> Bytes {
        self.cols = cols.max(1);
        self.rows = rows.max(1);
        if self.local_enabled[usize::from(OPT_NAWS)] {
            encode_subnegotiation(OPT_NAWS, &encode_naws_payload(self.cols, self.rows))
        } else {
            Bytes::new()
        }
    }

    pub fn encode_input(&self, data: &[u8]) -> Bytes {
        let mut output = BytesMut::with_capacity(data.len());
        for &byte in data {
            output.put_u8(byte);
            if byte == IAC {
                output.put_u8(IAC);
            }
        }
        output.freeze()
    }

    fn handle_negotiation(&mut self, verb: u8, option: u8, replies: &mut BytesMut) {
        let index = usize::from(option);
        match verb {
            WILL => {
                if supports_remote_option(option) {
                    if !self.remote_enabled[index] {
                        if !self.remote_requested[index] {
                            push_command(replies, DO, option);
                            self.remote_requested[index] = true;
                        }
                        self.remote_enabled[index] = true;
                    }
                } else {
                    push_command(replies, DONT, option);
                }
            }
            WONT => {
                if self.remote_enabled[index] || self.remote_requested[index] {
                    push_command(replies, DONT, option);
                    self.remote_enabled[index] = false;
                    self.remote_requested[index] = false;
                }
            }
            DO => {
                if supports_local_option(option) {
                    if !self.local_enabled[index] {
                        if !self.local_offered[index] {
                            push_command(replies, WILL, option);
                            self.local_offered[index] = true;
                        }
                        self.local_enabled[index] = true;
                        if option == OPT_NAWS {
                            replies.extend_from_slice(&encode_subnegotiation(
                                OPT_NAWS,
                                &encode_naws_payload(self.cols, self.rows),
                            ));
                        }
                    }
                } else {
                    push_command(replies, WONT, option);
                }
            }
            DONT if self.local_enabled[index] || self.local_offered[index] => {
                push_command(replies, WONT, option);
                self.local_enabled[index] = false;
                self.local_offered[index] = false;
            }
            _ => {}
        }
    }

    fn handle_subnegotiation(
        &self,
        option: u8,
        data: Vec<u8>,
        events: &mut Vec<TelnetEvent>,
        replies: &mut BytesMut,
    ) {
        if option == OPT_TERMINAL_TYPE && data == [TTYPE_SEND] {
            let mut payload = Vec::with_capacity(1 + self.terminal_type.len());
            payload.push(TTYPE_IS);
            payload.extend_from_slice(self.terminal_type.as_bytes());
            replies.extend_from_slice(&encode_subnegotiation(OPT_TERMINAL_TYPE, &payload));
            return;
        }
        events.push(TelnetEvent::Subnegotiation { option, data });
    }
}

pub struct TelnetConnection {
    pub reader: TelnetReader,
    pub writer: TelnetWriter,
}

pub struct TelnetReader {
    stream: OwnedReadHalf,
    codec: Arc<Mutex<TelnetCodec>>,
    outbound: mpsc::Sender<Outbound>,
    outbound_bytes: Arc<Semaphore>,
    events: VecDeque<TelnetEvent>,
    pending_replies: BytesMut,
    closed: bool,
}

pub struct TelnetWriter {
    codec: Arc<Mutex<TelnetCodec>>,
    outbound: mpsc::Sender<Outbound>,
    outbound_bytes: Arc<Semaphore>,
    close: watch::Sender<bool>,
    done: watch::Receiver<bool>,
}

enum Outbound {
    Bytes(Bytes),
    Close,
}

impl TelnetConnection {
    pub async fn connect(config: TelnetConfig) -> Result<Self, TelnetError> {
        config.validate()?;
        let mut codec = TelnetCodec::new(&config);
        let initial_negotiation = codec.initial_negotiation(&config);
        let host = config.host.clone();
        let connect_timeout = config.connect_timeout;
        let nodelay = config.nodelay;
        let keepalive_interval = config.keepalive_interval;

        let stream = time::timeout(connect_timeout, async move {
            let mut stream = TcpStream::connect((host.as_str(), config.port)).await?;
            stream.set_nodelay(nodelay)?;
            SockRef::from(&stream).set_keepalive(true)?;
            if !initial_negotiation.is_empty() {
                stream.write_all(&initial_negotiation).await?;
                stream.flush().await?;
            }
            Ok::<TcpStream, io::Error>(stream)
        })
        .await
        .map_err(|_| TelnetError::ConnectTimeout)??;

        let (read_half, write_half) = stream.into_split();
        let codec = Arc::new(Mutex::new(codec));
        let (outbound, receiver) = mpsc::channel(OUTBOUND_QUEUE_LEN);
        let outbound_bytes = Arc::new(Semaphore::new(MAX_OUTBOUND_BYTES));
        let (close, close_rx) = watch::channel(false);
        let (done, done_rx) = watch::channel(false);
        tokio::spawn(writer_loop(
            write_half,
            receiver,
            keepalive_interval,
            Arc::clone(&outbound_bytes),
            close_rx,
            done,
        ));

        Ok(Self {
            reader: TelnetReader {
                stream: read_half,
                codec: Arc::clone(&codec),
                outbound: outbound.clone(),
                outbound_bytes: Arc::clone(&outbound_bytes),
                events: VecDeque::new(),
                pending_replies: BytesMut::new(),
                closed: false,
            },
            writer: TelnetWriter {
                codec,
                outbound,
                outbound_bytes,
                close,
                done: done_rx,
            },
        })
    }
}

impl TelnetReader {
    /// Read the next terminal event.
    ///
    /// This future is cancel-safe: parsed events and pending negotiation
    /// replies stay in `self` until they are fully queued or returned, so
    /// dropping the future (for example when another `select!` branch wins)
    /// does not lose terminal output.
    pub async fn next_event(&mut self) -> Result<Option<TelnetEvent>, TelnetError> {
        loop {
            if !self.pending_replies.is_empty() {
                self.flush_pending_replies().await?;
                continue;
            }
            if let Some(event) = self.events.pop_front() {
                return Ok(Some(event));
            }
            if self.closed {
                return Ok(None);
            }

            let mut buffer = [0_u8; READ_BUFFER_LEN];
            let count = self.stream.read(&mut buffer).await?;
            if count == 0 {
                self.closed = true;
                return Ok(None);
            }

            let output = {
                let mut codec = self.codec.lock().await;
                codec.feed(&buffer[..count])?
            };
            // Commit parsed results before any further await so a cancelled
            // future cannot drop them.
            self.events.extend(output.events);
            if !output.replies.is_empty() {
                self.pending_replies.extend_from_slice(&output.replies);
            }
        }
    }

    async fn flush_pending_replies(&mut self) -> Result<(), TelnetError> {
        let chunk_len = self.pending_replies.len().min(OUTBOUND_CHUNK_LEN);
        let permits = self
            .outbound_bytes
            .clone()
            .acquire_many_owned(chunk_len as u32)
            .await
            .map_err(|_| TelnetError::WriterClosed)?;
        let slot = self
            .outbound
            .reserve()
            .await
            .map_err(|_| TelnetError::WriterClosed)?;
        // No await past this point: the chunk is removed and queued atomically
        // from the perspective of cancellation.
        let chunk = self.pending_replies.split_to(chunk_len).freeze();
        slot.send(Outbound::Bytes(chunk));
        permits.forget();
        Ok(())
    }
}

impl TelnetWriter {
    pub async fn send_data(&self, data: impl AsRef<[u8]>) -> Result<(), TelnetError> {
        let encoded = {
            let codec = self.codec.lock().await;
            codec.encode_input(data.as_ref())
        };
        if encoded.is_empty() {
            return Ok(());
        }
        self.send_outbound(encoded).await
    }

    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), TelnetError> {
        let payload = {
            let mut codec = self.codec.lock().await;
            codec.set_window_size(cols, rows)
        };
        if payload.is_empty() {
            return Ok(());
        }
        self.send_outbound(payload).await
    }

    pub async fn send_keepalive(&self) -> Result<(), TelnetError> {
        self.send_outbound(Bytes::from_static(&[IAC, NOP])).await
    }

    /// Close the connection. Queued outbound bytes get a brief chance to
    /// flush; if the peer is stalled the connection is closed anyway so a
    /// dead session cannot pin memory indefinitely.
    pub async fn close(&self) -> Result<(), TelnetError> {
        if self.outbound.try_send(Outbound::Close).is_ok() {
            let mut done = self.done.clone();
            if time::timeout(Duration::from_millis(500), done.wait_for(|value| *value))
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        let _ = self.close.send(true);
        Ok(())
    }

    async fn send_outbound(&self, bytes: Bytes) -> Result<(), TelnetError> {
        if *self.close.borrow() {
            return Err(TelnetError::WriterClosed);
        }
        queue_outbound(&self.outbound, &self.outbound_bytes, bytes).await
    }
}

/// Queue outbound bytes in chunks, holding a byte budget while the peer drains
/// them. This bounds how much memory a slow peer can pin.
async fn queue_outbound(
    outbound: &mpsc::Sender<Outbound>,
    budget: &Arc<Semaphore>,
    mut bytes: Bytes,
) -> Result<(), TelnetError> {
    while !bytes.is_empty() {
        let chunk_len = bytes.len().min(OUTBOUND_CHUNK_LEN);
        let chunk = bytes.split_to(chunk_len);
        let permits = chunk.len() as u32;
        let permit = budget
            .clone()
            .acquire_many_owned(permits)
            .await
            .map_err(|_| TelnetError::WriterClosed)?;
        outbound
            .send(Outbound::Bytes(chunk))
            .await
            .map_err(|_| TelnetError::WriterClosed)?;
        // The writer task releases these permits once the chunk is written.
        permit.forget();
    }
    Ok(())
}

async fn writer_loop(
    mut stream: OwnedWriteHalf,
    mut receiver: mpsc::Receiver<Outbound>,
    keepalive_interval: Option<Duration>,
    outbound_bytes: Arc<Semaphore>,
    mut close: watch::Receiver<bool>,
    done: watch::Sender<bool>,
) {
    let mut keepalive = keepalive_interval.map(|interval| {
        let mut ticker = time::interval_at(Instant::now() + interval, interval);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        ticker
    });
    // A second receiver lets the inner write future wait for close without
    // borrowing the same receiver as the outer select.
    let mut close_inner = close.clone();

    loop {
        tokio::select! {
            biased;
            _ = close.changed() => {
                let _ = stream.shutdown().await;
                break;
            }
            message = receiver.recv() => {
                match message {
                    Some(Outbound::Bytes(bytes)) => {
                        let written = tokio::select! {
                            biased;
                            _ = close_inner.changed() => {
                                let _ = stream.shutdown().await;
                                break;
                            }
                            result = stream.write_all(&bytes) => result,
                        };
                        if written.is_err() {
                            break;
                        }
                        outbound_bytes.add_permits(bytes.len());
                    }
                    Some(Outbound::Close) | None => {
                        let _ = stream.shutdown().await;
                        break;
                    }
                }
            }
            () = keepalive_tick(&mut keepalive) => {
                let written = tokio::select! {
                    biased;
                    _ = close_inner.changed() => {
                        let _ = stream.shutdown().await;
                        break;
                    }
                    result = stream.write_all(&[IAC, NOP]) => result,
                };
                if written.is_err() {
                    break;
                }
            }
        }
    }
    let _ = done.send(true);
}

async fn keepalive_tick(keepalive: &mut Option<time::Interval>) {
    match keepalive {
        Some(ticker) => {
            ticker.tick().await;
        }
        None => pending::<()>().await,
    }
}

fn supports_local_option(option: u8) -> bool {
    matches!(
        option,
        OPT_BINARY | OPT_SUPPRESS_GO_AHEAD | OPT_TERMINAL_TYPE | OPT_NAWS
    )
}

fn supports_remote_option(option: u8) -> bool {
    matches!(option, OPT_BINARY | OPT_ECHO | OPT_SUPPRESS_GO_AHEAD)
}

fn push_command(output: &mut BytesMut, verb: u8, option: u8) {
    output.extend_from_slice(&[IAC, verb, option]);
}

fn encode_naws_payload(cols: u16, rows: u16) -> [u8; 4] {
    let mut payload = [0_u8; 4];
    payload[..2].copy_from_slice(&cols.max(1).to_be_bytes());
    payload[2..].copy_from_slice(&rows.max(1).to_be_bytes());
    payload
}

fn encode_subnegotiation(option: u8, payload: &[u8]) -> Bytes {
    let mut output = BytesMut::with_capacity(payload.len() + 5);
    output.extend_from_slice(&[IAC, SB, option]);
    for &byte in payload {
        output.put_u8(byte);
        if byte == IAC {
            output.put_u8(IAC);
        }
    }
    output.extend_from_slice(&[IAC, SE]);
    output.freeze()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codec() -> TelnetCodec {
        TelnetCodec::new(&TelnetConfig::default())
    }

    fn has(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    #[test]
    fn parser_unescapes_iac_and_survives_chunk_boundaries() {
        let mut parser = TelnetParser::default();
        let first = parser.feed(&[b'a', IAC]).unwrap();
        assert_eq!(first, vec![ParserEvent::Data(vec![b'a'])]);
        let second = parser.feed(&[IAC, b'b', b'c']).unwrap();
        assert_eq!(second, vec![ParserEvent::Data(vec![IAC, b'b', b'c'])]);
    }

    #[test]
    fn codec_rejects_unsupported_options_without_exposing_negotiation_bytes() {
        let mut codec = codec();
        let output = codec
            .feed(&[IAC, DO, 99, IAC, WILL, 100, b'o', b'k'])
            .unwrap();
        assert_eq!(output.events, vec![TelnetEvent::Data(b"ok".to_vec())]);
        assert!(has(&output.replies, &[IAC, WONT, 99]));
        assert!(has(&output.replies, &[IAC, DONT, 100]));
    }

    #[test]
    fn codec_accepts_echo_sga_naws_and_terminal_type() {
        let mut codec = TelnetCodec::new(&TelnetConfig::default());
        let initial = codec.initial_negotiation(&TelnetConfig::default());
        assert!(has(&initial, &[IAC, DO, OPT_ECHO]));
        assert!(has(&initial, &[IAC, WILL, OPT_NAWS]));
        assert!(has(&initial, &[IAC, WILL, OPT_TERMINAL_TYPE]));

        let output = codec
            .feed(&[IAC, WILL, OPT_ECHO, IAC, DO, OPT_NAWS])
            .unwrap();
        assert!(!has(&output.replies, &[IAC, DO, OPT_ECHO]));
        assert!(has(
            &output.replies,
            &[IAC, SB, OPT_NAWS, 0, 80, 0, 24, IAC, SE]
        ));

        let output = codec
            .feed(&[IAC, SB, OPT_TERMINAL_TYPE, TTYPE_SEND, IAC, SE])
            .unwrap();
        assert!(has(
            &output.replies,
            b"\xff\xfa\x18\x00XTERM-256COLOR\xff\xf0"
        ));
    }

    #[test]
    fn resize_is_sent_only_after_naws_is_enabled() {
        let mut codec = codec();
        assert!(codec.set_window_size(132, 43).is_empty());
        codec.feed(&[IAC, DO, OPT_NAWS]).unwrap();
        let resize = codec.set_window_size(132, 43);
        assert!(has(&resize, &[IAC, SB, OPT_NAWS, 0, 132, 0, 43, IAC, SE]));
    }

    #[test]
    fn input_escapes_iac_bytes() {
        let codec = codec();
        assert_eq!(
            &codec.encode_input(&[b'a', IAC, b'b'])[..],
            &[b'a', IAC, IAC, b'b']
        );
    }

    #[test]
    fn rejects_oversized_and_malformed_subnegotiations() {
        let mut parser = TelnetParser::default();
        let mut oversized = vec![IAC, SB, 77];
        oversized.resize(oversized.len() + MAX_SUBNEGOTIATION_LEN + 1, b'x');
        assert!(matches!(
            parser.feed(&oversized),
            Err(TelnetError::SubnegotiationTooLong { option: 77, .. })
        ));

        let mut parser = TelnetParser::default();
        assert!(matches!(
            parser.feed(&[IAC, SB, 77, IAC, WILL, 1]),
            Err(TelnetError::MalformedSubnegotiation)
        ));
    }

    #[tokio::test]
    async fn tcp_transport_splits_streams_and_escapes_input() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buffer = [0_u8; 1024];
            let deadline = time::Instant::now() + Duration::from_secs(3);

            while !has(&received, &[IAC, WILL, OPT_NAWS]) || !has(&received, &[IAC, DO, OPT_ECHO]) {
                let count = time::timeout_at(deadline, stream.read(&mut buffer))
                    .await
                    .expect("timed out reading client negotiation")
                    .unwrap();
                assert_ne!(count, 0);
                received.extend_from_slice(&buffer[..count]);
            }

            stream
                .write_all(&[
                    IAC, WILL, OPT_ECHO, IAC, DO, OPT_NAWS, IAC, WILL, 99, b'h', b'i', IAC, IAC,
                ])
                .await
                .unwrap();

            let mut input_seen = false;
            let mut naws_seen = false;
            let mut dont_seen = false;
            while !(input_seen && naws_seen && dont_seen) {
                let count = time::timeout_at(deadline, stream.read(&mut buffer))
                    .await
                    .expect("timed out reading client commands")
                    .unwrap();
                if count == 0 {
                    break;
                }
                received.extend_from_slice(&buffer[..count]);
                input_seen = has(&received, &[b'A', IAC, IAC, b'B']);
                naws_seen = has(&received, &[IAC, SB, OPT_NAWS, 0, 132, 0, 43, IAC, SE]);
                dont_seen = has(&received, &[IAC, DONT, 99]);
            }
            assert!(input_seen, "client input IAC escape missing");
            assert!(naws_seen, "client resize subnegotiation missing");
            assert!(dont_seen, "client refusal missing");
            stream.shutdown().await.unwrap();
        });

        let config = TelnetConfig {
            host: "127.0.0.1".to_owned(),
            port,
            connect_timeout: Duration::from_secs(2),
            keepalive_interval: None,
            ..TelnetConfig::default()
        };
        let mut connection = TelnetConnection::connect(config).await.unwrap();
        let mut received = Vec::new();
        time::timeout(Duration::from_secs(3), async {
            while !has(&received, b"hi\xff") {
                let Some(TelnetEvent::Data(data)) = connection.reader.next_event().await.unwrap()
                else {
                    continue;
                };
                received.extend_from_slice(&data);
            }
        })
        .await
        .expect("timed out waiting for server data");

        connection.writer.resize(132, 43).await.unwrap();
        connection
            .writer
            .send_data([b'A', IAC, b'B'])
            .await
            .unwrap();
        connection.writer.close().await.unwrap();
        time::timeout(Duration::from_secs(3), server)
            .await
            .expect("server timed out")
            .unwrap();
    }
}
