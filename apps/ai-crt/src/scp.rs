use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ai_crt_ssh::{SshReader, SshSession, TerminalEvent};
use anyhow::{anyhow, bail, Context, Result};
use uuid::Uuid;

use crate::remote::{self, RemoteOptions};

const SCP_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const SCP_ACK_TIMEOUT: Duration = Duration::from_secs(60);
const SCP_CHUNK_SIZE: usize = 32 * 1024;
const MAX_REMOTE_PATH_LEN: usize = 4096;

pub(crate) enum ScpAction {
    Get { remote: String, local: PathBuf },
    Put { local: PathBuf, remote: String },
}

struct Outcome {
    action: &'static str,
    path: String,
    size: u64,
}

pub(crate) async fn run(options: RemoteOptions, action: ScpAction) -> Result<()> {
    let session = remote::connect(&options).await?;
    let json = options.json;
    let outcome = match action {
        ScpAction::Get { remote, local } => get_file(&session, &remote, &local).await?,
        ScpAction::Put { local, remote } => put_file(&session, &local, &remote).await?,
    };
    if json {
        let document = serde_json::json!({
            "action": outcome.action,
            "path": outcome.path,
            "size": outcome.size,
        });
        println!("{}", serde_json::to_string_pretty(&document)?);
    } else {
        println!(
            "{} {} ({} bytes)",
            outcome.action, outcome.path, outcome.size
        );
    }
    Ok(())
}

async fn put_file(session: &SshSession, local: &Path, remote: &str) -> Result<Outcome> {
    validate_remote_path(remote)?;
    let metadata =
        fs::metadata(local).with_context(|| format!("failed to stat {}", local.display()))?;
    if !metadata.is_file() {
        bail!("upload source {} is not a regular file", local.display());
    }
    let size = metadata.len();
    let name = remote_basename(remote);
    let mode = local_mode(&metadata);
    let command = format!("scp -t {}", shell_quote(&remote_command_path(remote)));
    let (reader, writer) = session.open_exec(&command).await?;
    let mut reader = ScpReader::new(reader);
    let result = async {
        reader
            .read_response(SCP_HANDSHAKE_TIMEOUT)
            .await
            .context("remote scp did not become ready")?;
        let header = format!("C{mode:04o} {size} {name}\n");
        writer.send_data(header.into_bytes()).await?;
        reader
            .read_response(SCP_ACK_TIMEOUT)
            .await
            .context("remote scp rejected the file header")?;

        let mut file =
            File::open(local).with_context(|| format!("failed to open {}", local.display()))?;
        let mut buffer = vec![0_u8; SCP_CHUNK_SIZE];
        let mut sent = 0_u64;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            writer.send_data(buffer[..count].to_vec()).await?;
            sent = sent
                .checked_add(count as u64)
                .ok_or_else(|| anyhow!("upload byte count overflow"))?;
        }
        if sent != size {
            bail!("local file changed during upload: expected {size} bytes, sent {sent}");
        }
        writer.send_data(vec![0_u8]).await?;
        reader
            .read_response(SCP_ACK_TIMEOUT)
            .await
            .context("remote scp did not confirm the file")?;
        // End-of-transfer marker, then half-close and wait for the remote exit.
        writer.send_data(vec![0_u8]).await?;
        writer.eof().await?;
        drain_to_exit(&mut reader).await?;
        let _ = writer.close().await;
        Ok::<Outcome, anyhow::Error>(Outcome {
            action: "put",
            path: remote.to_owned(),
            size,
        })
    }
    .await;
    if result.is_err() {
        let _ = writer.close().await;
    }
    result
}

async fn get_file(session: &SshSession, remote: &str, local: &Path) -> Result<Outcome> {
    validate_remote_path(remote)?;
    let command = format!("scp -f {}", shell_quote(&remote_command_path(remote)));
    let (reader, writer) = session.open_exec(&command).await?;
    let mut reader = ScpReader::new(reader);
    let result = async {
        writer.send_data(vec![0_u8]).await?;
        let header = reader
            .read_header(SCP_HANDSHAKE_TIMEOUT)
            .await?
            .ok_or_else(|| anyhow!("remote scp returned no file for {remote}"))?;

        let parent = local
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        fs::create_dir_all(&parent)
            .with_context(|| format!("failed to create local directory {}", parent.display()))?;
        let temp_path = local_temp_path(local);
        let write_result = async {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .with_context(|| format!("failed to create {}", temp_path.display()))?;
            writer.send_data(vec![0_u8]).await?;
            let mut remaining = header.size;
            let buffer = vec![0_u8; SCP_CHUNK_SIZE];
            while remaining > 0 {
                let want = (remaining as usize).min(buffer.len());
                let chunk = reader.read_exact(want, SCP_ACK_TIMEOUT).await?;
                output
                    .write_all(&chunk)
                    .with_context(|| format!("failed to write {}", temp_path.display()))?;
                remaining -= chunk.len() as u64;
            }
            reader
                .read_response(SCP_ACK_TIMEOUT)
                .await
                .context("remote scp did not terminate the file correctly")?;
            output.sync_all()?;
            drop(output);
            writer.send_data(vec![0_u8]).await?;
            fs::rename(&temp_path, local).with_context(|| {
                format!(
                    "failed to move {} into {}",
                    temp_path.display(),
                    local.display()
                )
            })?;
            Ok::<(), anyhow::Error>(())
        }
        .await;
        if write_result.is_err() {
            let _ = fs::remove_file(&temp_path);
        }
        write_result?;

        writer.eof().await.ok();
        drain_to_exit(&mut reader).await?;
        let _ = writer.close().await;
        Ok::<Outcome, anyhow::Error>(Outcome {
            action: "get",
            path: remote.to_owned(),
            size: header.size,
        })
    }
    .await;
    if result.is_err() {
        let _ = writer.close().await;
    }
    result
}

async fn drain_to_exit(reader: &mut ScpReader) -> Result<()> {
    while reader.fill(SCP_ACK_TIMEOUT).await? {}
    reader.finish_check()
}

struct ScpFileHeader {
    #[allow(dead_code)]
    mode: u32,
    size: u64,
    #[allow(dead_code)]
    name: String,
}

const MAX_STDERR_BYTES: usize = 8 * 1024;

struct ScpReader {
    reader: SshReader,
    buffer: Vec<u8>,
    stderr: Vec<u8>,
    exit_status: Option<u32>,
    closed: bool,
}

impl ScpReader {
    fn new(reader: SshReader) -> Self {
        Self {
            reader,
            buffer: Vec::new(),
            stderr: Vec::new(),
            exit_status: None,
            closed: false,
        }
    }

    fn stderr_tail(&self) -> String {
        let start = self.stderr.len().saturating_sub(512);
        String::from_utf8_lossy(&self.stderr[start..])
            .trim()
            .to_owned()
    }

    async fn fill(&mut self, timeout: Duration) -> Result<bool> {
        if self.closed {
            return Ok(false);
        }
        loop {
            let event = tokio::time::timeout(timeout, self.reader.next_event())
                .await
                .map_err(|_| anyhow!("timed out waiting for the remote scp process"))?;
            match event {
                Some(TerminalEvent::Data(data)) => {
                    if !data.is_empty() {
                        self.buffer.extend_from_slice(&data);
                        return Ok(true);
                    }
                }
                // stderr is not part of the SCP protocol stream: remote login
                // scripts or qemu warnings may write there, so keep it aside.
                Some(TerminalEvent::ExtendedData { data, .. }) => {
                    let room = MAX_STDERR_BYTES.saturating_sub(self.stderr.len());
                    self.stderr.extend_from_slice(&data[..data.len().min(room)]);
                }
                Some(TerminalEvent::ExitStatus(status)) => self.exit_status = Some(status),
                Some(TerminalEvent::ExitSignal { name, message }) => {
                    bail!("remote scp process ended by {name}: {message}");
                }
                Some(TerminalEvent::Eof) | Some(TerminalEvent::Closed) | None => {
                    self.closed = true;
                    return Ok(false);
                }
            }
        }
    }

    async fn read_byte(&mut self, timeout: Duration) -> Result<Option<u8>> {
        while self.buffer.is_empty() {
            if !self.fill(timeout).await? {
                return Ok(None);
            }
        }
        Ok(Some(self.buffer.remove(0)))
    }

    async fn read_exact(&mut self, len: usize, timeout: Duration) -> Result<Vec<u8>> {
        while self.buffer.len() < len {
            if !self.fill(timeout).await? {
                bail!("remote scp stream ended early");
            }
        }
        Ok(self.buffer.drain(..len).collect())
    }

    async fn read_line(&mut self, timeout: Duration) -> Result<Option<String>> {
        loop {
            if let Some(index) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=index).collect();
                let line = String::from_utf8_lossy(&line[..line.len() - 1])
                    .trim_end_matches('\r')
                    .to_owned();
                return Ok(Some(line));
            }
            if !self.fill(timeout).await? {
                if self.buffer.is_empty() {
                    return Ok(None);
                }
                let line = String::from_utf8_lossy(&std::mem::take(&mut self.buffer)).into_owned();
                return Ok(Some(line));
            }
        }
    }

    /// Read a single-byte SCP response (`0` = ok, `1`/`2` = error message).
    async fn read_response(&mut self, timeout: Duration) -> Result<()> {
        match self.read_byte(timeout).await? {
            Some(0) => Ok(()),
            Some(1) | Some(2) => {
                let message = self.read_line(timeout).await?.unwrap_or_default();
                bail!("remote scp error: {message}");
            }
            Some(other) => bail!("unexpected scp response byte 0x{other:02x}"),
            None => bail!("remote scp stream ended unexpectedly"),
        }
    }

    /// Read the next `C` file header; `Ok(None)` means the remote sent the
    /// end-of-transfer marker, and `T` timestamp lines are skipped.
    async fn read_header(&mut self, timeout: Duration) -> Result<Option<ScpFileHeader>> {
        loop {
            while self.buffer.is_empty() {
                if !self.fill(timeout).await? {
                    return Ok(None);
                }
            }
            match self.buffer[0] {
                0 => {
                    self.buffer.remove(0);
                    return Ok(None);
                }
                1 | 2 => {
                    self.buffer.remove(0);
                    let message = self.read_line(timeout).await?.unwrap_or_default();
                    bail!("remote scp error: {message}");
                }
                b'T' => {
                    let _ = self.read_line(timeout).await?;
                }
                b'C' | b'D' => {
                    let line = self
                        .read_line(timeout)
                        .await?
                        .ok_or_else(|| anyhow!("remote scp stream ended early"))?;
                    return parse_header(&line).map(Some);
                }
                other => bail!("unexpected scp header byte 0x{other:02x}"),
            }
        }
    }

    fn finish_check(&self) -> Result<()> {
        if let Some(status) = self.exit_status {
            if status != 0 {
                let detail = self.stderr_tail();
                if detail.is_empty() {
                    bail!("remote scp exited with status {status}");
                }
                bail!("remote scp exited with status {status}: {detail}");
            }
        }
        Ok(())
    }
}

fn parse_header(line: &str) -> Result<ScpFileHeader> {
    let mut parts = line.splitn(3, ' ');
    let kind = parts.next().unwrap_or_default();
    let Some(mode_text) = kind.strip_prefix('C') else {
        bail!("unsupported scp file header: {line}");
    };
    let mode = u32::from_str_radix(mode_text, 8)
        .with_context(|| format!("invalid scp mode in header: {line}"))?;
    let size: u64 = parts
        .next()
        .ok_or_else(|| anyhow!("malformed scp header: {line}"))?
        .parse()
        .with_context(|| format!("invalid scp size in header: {line}"))?;
    let name = parts
        .next()
        .ok_or_else(|| anyhow!("malformed scp header: {line}"))?
        .to_owned();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.chars().any(char::is_control)
    {
        bail!("remote scp offered an unsafe file name: {name:?}");
    }
    Ok(ScpFileHeader { mode, size, name })
}

fn validate_remote_path(path: &str) -> Result<()> {
    if path.is_empty() || path.chars().count() > MAX_REMOTE_PATH_LEN {
        bail!("remote path must contain 1-{MAX_REMOTE_PATH_LEN} characters");
    }
    if path.chars().any(char::is_control) {
        bail!("remote path must not contain control characters");
    }
    Ok(())
}

fn remote_basename(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.is_empty() || name == "." || name == ".." {
        "file".to_owned()
    } else {
        name.to_owned()
    }
}

fn remote_command_path(path: &str) -> String {
    if path.starts_with('-') {
        format!("./{path}")
    } else {
        path.to_owned()
    }
}

fn shell_quote(value: &str) -> String {
    let mut output = String::with_capacity(value.len() + 2);
    output.push('\'');
    for character in value.chars() {
        if character == '\'' {
            output.push_str("'\\''");
        } else {
            output.push(character);
        }
    }
    output.push('\'');
    output
}

fn local_mode(metadata: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o7777
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0o644
    }
}

fn local_temp_path(local: &Path) -> PathBuf {
    let name = local
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("download");
    let parent = local
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    parent.join(format!(".{name}.ai-crt-{}.part", Uuid::new_v4().simple()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_remote_paths_for_the_remote_shell() {
        assert_eq!(shell_quote("/srv/data/file.txt"), "'/srv/data/file.txt'");
        assert_eq!(
            shell_quote("/srv/it's here.txt"),
            "'/srv/it'\\''s here.txt'"
        );
        assert_eq!(remote_command_path("-rf"), "./-rf");
        assert_eq!(remote_command_path("/srv/a"), "/srv/a");
        assert_eq!(remote_basename("/srv/data/report.bin"), "report.bin");
        assert_eq!(remote_basename("/"), "file");
    }

    #[test]
    fn parses_and_validates_scp_headers() {
        let header = parse_header("C0644 1234 report.bin").expect("header");
        assert_eq!(header.mode, 0o644);
        assert_eq!(header.size, 1234);
        assert_eq!(header.name, "report.bin");

        assert!(parse_header("D0755 0 dir").is_err());
        assert!(parse_header("C0644 12 ../escape").is_err());
        assert!(parse_header("C0644 12 a/b").is_err());
        assert!(parse_header("C0644 notanumber file").is_err());
    }

    #[test]
    fn rejects_unsafe_remote_paths() {
        assert!(validate_remote_path("/srv/data/file.txt").is_ok());
        assert!(validate_remote_path("").is_err());
        assert!(validate_remote_path("/srv/bad\nname").is_err());
        assert!(validate_remote_path(&"a".repeat(MAX_REMOTE_PATH_LEN + 1)).is_err());
    }
}
