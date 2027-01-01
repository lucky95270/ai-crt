//! Plain FTP (RFC 959) client with passive data connections (EPSV / PASV),
//! used by `ai-crt ftp` for SecureFX-style FTP file transfers.
//!
//! TLS (FTPS), active mode and proxies are not implemented yet.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;

const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FtpEntry {
    pub name: String,
    pub size: Option<u64>,
    pub is_dir: bool,
}

pub(crate) struct FtpClient {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl FtpClient {
    pub(crate) async fn connect(host: &str, port: u16) -> Result<Self> {
        let stream = tokio::time::timeout(TIMEOUT, TcpStream::connect((host, port)))
            .await
            .with_context(|| format!("timed out connecting to FTP server {host}:{port}"))?
            .with_context(|| format!("failed to connect to FTP server {host}:{port}"))?;
        let _ = stream.set_nodelay(true);
        let (read_half, write_half) = stream.into_split();
        let mut client = Self {
            reader: BufReader::new(read_half),
            writer: write_half,
        };
        let (code, text) = client.read_reply().await?;
        if code != 220 {
            bail!("FTP server rejected connection: {code} {text}");
        }
        Ok(client)
    }

    pub(crate) async fn login(&mut self, user: &str, password: &str) -> Result<()> {
        if user.is_empty() {
            bail!("FTP user name must not be empty");
        }
        let (code, text) = self.command(&format!("USER {user}")).await?;
        match code {
            230 => return Ok(()),
            331 | 332 => {}
            _ => bail!("FTP USER failed: {code} {text}"),
        }
        let (code, text) = self.command(&format!("PASS {password}")).await?;
        if code != 230 && code != 202 {
            bail!("FTP authentication failed: {code} {text}");
        }
        Ok(())
    }

    pub(crate) async fn quit(&mut self) {
        let _ = self.command("QUIT").await;
    }

    async fn read_reply(&mut self) -> Result<(u16, String)> {
        let mut buffer = String::new();
        let mut message = String::new();
        for _ in 0..512 {
            buffer.clear();
            let read = tokio::time::timeout(TIMEOUT, self.reader.read_line(&mut buffer))
                .await
                .context("timed out waiting for an FTP server reply")?
                .context("failed to read from the FTP control connection")?;
            if read == 0 {
                bail!("FTP server closed the control connection");
            }
            let line = buffer.trim_end_matches(['\r', '\n']);
            if line.len() < 3 || !line.as_bytes()[..3].iter().all(u8::is_ascii_digit) {
                bail!("malformed FTP reply: {line:?}");
            }
            let parsed: u16 = line[..3].parse().context("invalid FTP reply code")?;
            let continuation = line.as_bytes().get(3) == Some(&b'-');
            if !message.is_empty() {
                message.push('\n');
            }
            if line.len() > 4 {
                message.push_str(&line[4..]);
            } else if line.len() == 4 && !continuation {
                message.push_str(line[3..].trim());
            }
            if !continuation {
                return Ok((parsed, message));
            }
        }
        bail!("FTP multiline reply exceeded 512 lines")
    }

    async fn send(&mut self, line: &str) -> Result<()> {
        self.writer
            .write_all(format!("{line}\r\n").as_bytes())
            .await
            .context("failed to write to the FTP control connection")?;
        self.writer
            .flush()
            .await
            .context("failed to flush FTP command")?;
        Ok(())
    }

    async fn command(&mut self, line: &str) -> Result<(u16, String)> {
        self.send(line).await?;
        self.read_reply().await
    }

    async fn command_ok(&mut self, line: &str) -> Result<String> {
        let (code, text) = self.command(line).await?;
        if !(200..300).contains(&code) {
            bail!("FTP {line} failed: {code} {text}");
        }
        Ok(text)
    }

    async fn binary(&mut self) -> Result<()> {
        let (_code, _text) = self.command("TYPE I").await?;
        Ok(())
    }

    /// Enter passive mode, preferring EPSV (IPv4/IPv6) and falling back to PASV.
    async fn passive(&mut self) -> Result<SocketAddr> {
        let (code, text) = self.command("EPSV").await?;
        if code == 229 {
            if let Some(port) = parse_epsv_port(&text) {
                let peer = self
                    .writer
                    .peer_addr()
                    .context("FTP control connection has no peer address")?;
                return Ok(SocketAddr::new(peer.ip(), port));
            }
        }
        let (code, text) = self.command("PASV").await?;
        if code != 227 {
            bail!("FTP server refused passive mode: {code} {text}");
        }
        parse_pasv_address(&text).context("could not parse PASV reply")
    }

    async fn data_connect(&mut self, addr: SocketAddr) -> Result<TcpStream> {
        tokio::time::timeout(TIMEOUT, TcpStream::connect(addr))
            .await
            .context("timed out opening the FTP data connection")?
            .context("failed to open the FTP data connection")
    }

    async fn finish_transfer(&mut self) -> Result<()> {
        let (code, text) = self.read_reply().await?;
        if !(200..300).contains(&code) {
            bail!("FTP transfer failed: {code} {text}");
        }
        Ok(())
    }
}

/// Parse the port from an EPSV reply like `229 Entering Extended Passive Mode (|||6446|)`.
pub(crate) fn parse_epsv_port(text: &str) -> Option<u16> {
    let start = text.find("(|||")? + 4;
    let rest = &text[start..];
    let end = rest.find('|')?;
    rest[..end].parse().ok()
}

/// Parse an IPv4 address/port tuple from a PASV reply like
/// `227 Entering Passive Mode (127,0,0,1,195,80)`.
pub(crate) fn parse_pasv_address(text: &str) -> Option<SocketAddr> {
    let start = text.find('(')? + 1;
    let end = text[start..].find(')')? + start;
    let numbers: Vec<u16> = text[start..end]
        .split(',')
        .map(|part| part.trim().parse().ok())
        .collect::<Option<Vec<u16>>>()?;
    if numbers.len() != 6 || numbers.iter().any(|value| *value > 255) {
        return None;
    }
    let ip = std::net::Ipv4Addr::new(
        numbers[0] as u8,
        numbers[1] as u8,
        numbers[2] as u8,
        numbers[3] as u8,
    );
    let port = (numbers[4] << 8) | numbers[5];
    Some(SocketAddr::new(std::net::IpAddr::V4(ip), port))
}

/// Parse one MLSD line: `type=file;size=12;modify=...; name`.
pub(crate) fn parse_mlsd_line(line: &str) -> Option<FtpEntry> {
    let (facts, name) = line.split_once(' ')?;
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let mut is_dir = false;
    let mut size = None;
    for fact in facts.split(';').filter(|item| !item.is_empty()) {
        let Some((key, value)) = fact.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "type" => {
                let value = value.to_ascii_lowercase();
                is_dir = value == "dir" || value == "cdir" || value == "pdir";
            }
            "size" => size = value.parse().ok(),
            _ => {}
        }
    }
    Some(FtpEntry {
        name: name.to_owned(),
        size,
        is_dir,
    })
}

/// Fallback parser for Unix-style `LIST` output.
pub(crate) fn parse_list_line(line: &str) -> Option<FtpEntry> {
    let line = line.trim_end();
    let first = line.chars().next()?;
    let is_dir = first == 'd';
    if first != '-' && first != 'd' && first != 'l' {
        return None;
    }
    let name = line
        .split_whitespace()
        .skip(8)
        .collect::<Vec<_>>()
        .join(" ");
    let name = name.rsplit(" -> ").next()?.to_string();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    Some(FtpEntry {
        name,
        size: None,
        is_dir,
    })
}

pub(crate) async fn list(client: &mut FtpClient, path: &str) -> Result<Vec<FtpEntry>> {
    let path = if path.trim().is_empty() {
        "."
    } else {
        path.trim()
    };
    client.binary().await?;
    let addr = client.passive().await?;
    let mut data = client.data_connect(addr).await?;
    client.send(&format!("MLSD {path}")).await?;
    let (code, text) = client.read_reply().await?;
    let mut entries = Vec::new();
    if (150..200).contains(&code) || code == 125 {
        let mut body = String::new();
        data.read_to_string(&mut body).await?;
        drop(data);
        client.finish_transfer().await?;
        for line in body.lines() {
            if let Some(entry) = parse_mlsd_line(line) {
                entries.push(entry);
            }
        }
    } else if code == 500 || code == 501 || code == 502 {
        // Server does not support MLSD; fall back to LIST.
        let addr = client.passive().await?;
        let mut data = client.data_connect(addr).await?;
        client.send(&format!("LIST {path}")).await?;
        let (code, _text) = client.read_reply().await?;
        if !(125..200).contains(&code) {
            bail!("FTP LIST failed: {code}");
        }
        let mut body = String::new();
        data.read_to_string(&mut body).await?;
        drop(data);
        client.finish_transfer().await?;
        for line in body.lines() {
            if let Some(entry) = parse_list_line(line) {
                entries.push(entry);
            }
        }
    } else {
        bail!("FTP listing failed: {code} {text}");
    }
    Ok(entries)
}

pub(crate) async fn get(client: &mut FtpClient, remote: &str, local: &Path) -> Result<u64> {
    client.binary().await?;
    let addr = client.passive().await?;
    let mut data = client.data_connect(addr).await?;
    client.send(&format!("RETR {remote}")).await?;
    let (code, text) = client.read_reply().await?;
    if !(125..200).contains(&code) {
        bail!("FTP RETR failed: {code} {text}");
    }
    let temp = local.with_extension(format!(
        "{}.part-{}",
        local
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("ftp"),
        std::process::id()
    ));
    let mut file = tokio::fs::File::create(&temp)
        .await
        .with_context(|| format!("failed to create {}", temp.display()))?;
    let copied = tokio::io::copy(&mut data, &mut file).await?;
    file.flush().await?;
    drop(file);
    drop(data);
    client.finish_transfer().await?;
    tokio::fs::rename(&temp, local).await?;
    Ok(copied)
}

pub(crate) async fn put(client: &mut FtpClient, local: &Path, remote: &str) -> Result<u64> {
    let bytes = tokio::fs::read(local)
        .await
        .with_context(|| format!("failed to read {}", local.display()))?;
    client.binary().await?;
    let addr = client.passive().await?;
    let mut data = client.data_connect(addr).await?;
    client.send(&format!("STOR {remote}")).await?;
    let (code, text) = client.read_reply().await?;
    if !(125..200).contains(&code) {
        bail!("FTP STOR failed: {code} {text}");
    }
    data.write_all(&bytes).await?;
    data.shutdown().await?;
    drop(data);
    client.finish_transfer().await?;
    Ok(bytes.len() as u64)
}

pub(crate) async fn size(client: &mut FtpClient, remote: &str) -> Result<Option<u64>> {
    client.binary().await?;
    let (code, text) = client.command(&format!("SIZE {remote}")).await?;
    if code == 213 {
        Ok(text.trim().parse().ok())
    } else {
        Ok(None)
    }
}

pub(crate) async fn mkdir(client: &mut FtpClient, path: &str) -> Result<()> {
    client.command_ok(&format!("MKD {path}")).await?;
    Ok(())
}

pub(crate) async fn remove_file(client: &mut FtpClient, path: &str) -> Result<()> {
    client.command_ok(&format!("DELE {path}")).await?;
    Ok(())
}

pub(crate) async fn remove_dir(client: &mut FtpClient, path: &str) -> Result<()> {
    client.command_ok(&format!("RMD {path}")).await?;
    Ok(())
}

pub(crate) async fn rename(client: &mut FtpClient, from: &str, to: &str) -> Result<()> {
    let (code, text) = client.command(&format!("RNFR {from}")).await?;
    if code != 350 {
        bail!("FTP RNFR failed: {code} {text}");
    }
    client.command_ok(&format!("RNTO {to}")).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_epsv_and_pasv_replies() {
        assert_eq!(
            parse_epsv_port("Entering Extended Passive Mode (|||6446|)"),
            Some(6446)
        );
        assert_eq!(parse_epsv_port("no port here"), None);
        assert_eq!(
            parse_pasv_address("Entering Passive Mode (127,0,0,1,195,80).").unwrap(),
            "127.0.0.1:50000".parse::<SocketAddr>().unwrap()
        );
        assert!(parse_pasv_address("Entering Passive Mode (300,0,0,1,1,1)").is_none());
    }

    #[test]
    fn parses_mlsd_and_list_lines() {
        let entry =
            parse_mlsd_line("type=file;size=1234;modify=20270101120000; report final.txt").unwrap();
        assert_eq!(entry.name, "report final.txt");
        assert_eq!(entry.size, Some(1234));
        assert!(!entry.is_dir);
        let dir = parse_mlsd_line("type=dir;modify=20270101120000; logs").unwrap();
        assert!(dir.is_dir);
        assert!(parse_mlsd_line("type=cdir; .").is_none());
        let unix =
            parse_list_line("-rw-r--r-- 1 root root 42 Jan 01 12:00 hello world.txt").unwrap();
        assert_eq!(unix.name, "hello world.txt");
        assert!(!unix.is_dir);
        let d = parse_list_line("drwxr-xr-x 2 root root 4096 Jan 01 12:00 sub").unwrap();
        assert!(d.is_dir);
    }
}
