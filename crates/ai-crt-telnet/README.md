# ai-crt-telnet

Clean-room Telnet transport for `ai-crt`.

## Implemented

- TCP connection with configurable timeout, `TCP_NODELAY`, and TCP keepalive.
- Streaming RFC 854 IAC parser that survives arbitrary packet boundaries.
- Negotiation for remote ECHO/SGA/BINARY and local SGA/NAWS/BINARY/TTYPE.
- Unsupported options are explicitly refused with `WONT`/`DONT`.
- NAWS window-size subnegotiations, with initial size and live resize updates.
- Terminal-type responses to `TTYPE SEND`.
- Input escaping (`0xff` -> `0xff 0xff`) and stripping of all negotiation from
  application data.
- Split read/write API and background writer with optional application-level
  `IAC NOP` keepalives.

## TLS boundary

This crate is intentionally a **clear Telnet baseline**. It does not claim
Telnet/TLS support. Production deployments should tunnel clear Telnet through a
private network/mTLS connector, or add a `tokio-rustls` transport layer with
explicit certificate and SNI policy before exposing Telnet/TLS to users.

## Example

```rust
use ai_crt_telnet::{TelnetConfig, TelnetConnection};

let config = TelnetConfig::new("192.0.2.10", 23);
let connection = TelnetConnection::connect(config).await?;
connection.writer.send_data(b"show version\r").await?;
while let Some(event) = connection.reader.next_event().await? {
    // Render TelnetEvent::Data bytes in the terminal engine.
    let _ = event;
}
```
