use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "ai-crt",
    version,
    about = "Clean-room remote terminal platform"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the HTTP/WebSocket gateway and optional embedded web root.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8787")]
        bind: SocketAddr,
        #[arg(long, env = "AI_CRT_WEB_ROOT", default_value = "web/dist")]
        web_root: PathBuf,
        #[arg(long, env = "AI_CRT_AUTH_TOKEN", hide_env_values = true)]
        auth_token: Option<String>,
        #[arg(long)]
        allow_insecure_public: bool,
        #[arg(long)]
        allowed_origin: Vec<String>,
    },
    /// Print build and protocol information.
    Version,
    /// Validate a protocol frame from stdin hex and print its metadata.
    InspectFrame { hex: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("ai_crt=info")),
        )
        .compact()
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Serve {
            bind,
            web_root,
            auth_token,
            allow_insecure_public,
            mut allowed_origin,
        } => {
            if allowed_origin.is_empty() {
                allowed_origin = vec![
                    "http://localhost:5173".to_owned(),
                    "http://127.0.0.1:5173".to_owned(),
                ];
            }
            ai_crt_server::run(ai_crt_server::ServerConfig {
                bind,
                auth_token,
                allow_insecure_public,
                web_root,
                allowed_origins: allowed_origin,
            })
            .await
        }
        Command::Version => {
            println!(
                "ai-crt {} protocol-v{}",
                env!("CARGO_PKG_VERSION"),
                ai_crt_protocol::PROTOCOL_VERSION
            );
            Ok(())
        }
        Command::InspectFrame { hex } => {
            let bytes = decode_hex(&hex)
                .map_err(anyhow::Error::msg)
                .context("frame argument must be hexadecimal")?;
            let frame = ai_crt_protocol::Frame::decode(&bytes)?;
            println!(
                "kind={:?} flags={} stream_id={} seq={} payload_len={}",
                frame.kind,
                frame.flags,
                frame.stream_id,
                frame.seq,
                frame.payload.len()
            );
            Ok(())
        }
    }
}

fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() % 2 != 0 {
        return Err("hex input has an odd number of digits".to_owned());
    }
    let mut output = Vec::with_capacity(cleaned.len() / 2);
    let (pairs, remainder) = cleaned.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("hex input has an odd number of digits".to_owned());
    }
    for pair in pairs {
        let pair = std::str::from_utf8(pair).map_err(|_| "hex input is not ASCII")?;
        let byte = u8::from_str_radix(pair, 16).map_err(|_| format!("invalid hex byte {pair}"))?;
        output.push(byte);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_hex_with_whitespace() {
        assert_eq!(decode_hex("01 0a ff").unwrap(), vec![1, 10, 255]);
    }
}
