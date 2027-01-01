use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{Algorithm, PrivateKey};
use russh::server::{Auth, Msg, Server as _, Session};
use russh::{Channel, ChannelId};
use tokio::net::TcpListener;
use uuid::Uuid;

const BIN: &str = env!("CARGO_BIN_EXE_ai-crt");

#[derive(Clone)]
struct ScpTestServer {
    root: Arc<PathBuf>,
}

impl russh::server::Server for ScpTestServer {
    type Handler = ScpTestSession;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self::Handler {
        ScpTestSession {
            root: Arc::clone(&self.root),
            channel: None,
            state: Mode::Idle,
        }
    }
}

enum Mode {
    Idle,
    Upload(UploadState),
    Download(DownloadState),
    Done,
}

struct UploadState {
    target: PathBuf,
    buffer: Vec<u8>,
    phase: UploadPhase,
    size: u64,
    data: Vec<u8>,
}

enum UploadPhase {
    Header,
    Data,
    Final,
}

struct DownloadState {
    name: String,
    data: Vec<u8>,
    buffer: Vec<u8>,
    stage: DownloadStage,
}

enum DownloadStage {
    Handshake,
    Header,
    Data,
}

struct ScpTestSession {
    root: Arc<PathBuf>,
    channel: Option<ChannelId>,
    state: Mode,
}

impl ScpTestSession {
    fn send(&self, session: &mut Session, bytes: Vec<u8>) -> Result<(), russh::Error> {
        let channel = self.channel.expect("active channel");
        session.data(channel, bytes)
    }

    fn finish(&self, session: &mut Session, status: u32) -> Result<(), russh::Error> {
        let channel = self.channel.expect("active channel");
        session.exit_status_request(channel, status)?;
        session.eof(channel)?;
        session.close(channel)
    }

    fn fail(&mut self, session: &mut Session, message: &str) -> Result<(), russh::Error> {
        self.state = Mode::Done;
        self.send(session, format!("\x01scp: {message}\n").into_bytes())?;
        self.finish(session, 1)
    }

    fn advance(&mut self, session: &mut Session) -> Result<(), russh::Error> {
        loop {
            match std::mem::replace(&mut self.state, Mode::Done) {
                Mode::Idle | Mode::Done => return Ok(()),
                Mode::Upload(mut upload) => match upload.phase {
                    UploadPhase::Header => {
                        let Some(index) = upload.buffer.iter().position(|byte| *byte == b'\n')
                        else {
                            self.state = Mode::Upload(upload);
                            return Ok(());
                        };
                        let line: Vec<u8> = upload.buffer.drain(..=index).collect();
                        let line = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
                        let Some(rest) = line.strip_prefix("C0644 ") else {
                            return self.fail(session, "unsupported header");
                        };
                        let Some((size_text, _name)) = rest.split_once(' ') else {
                            return self.fail(session, "malformed header");
                        };
                        let Ok(size) = size_text.parse::<u64>() else {
                            return self.fail(session, "invalid size");
                        };
                        upload.size = size;
                        upload.phase = UploadPhase::Data;
                        self.state = Mode::Upload(upload);
                        self.send(session, vec![0_u8])?;
                    }
                    UploadPhase::Data => {
                        let needed = upload.size as usize;
                        if upload.buffer.len() < needed + 1 {
                            self.state = Mode::Upload(upload);
                            return Ok(());
                        }
                        let end_marker = upload.buffer[needed];
                        if end_marker != 0 {
                            return self.fail(session, "missing end-of-file marker");
                        }
                        upload.data = upload.buffer.drain(..needed).collect();
                        upload.buffer.remove(0);
                        upload.phase = UploadPhase::Final;
                        self.state = Mode::Upload(upload);
                        self.send(session, vec![0_u8])?;
                    }
                    UploadPhase::Final => {
                        if upload.buffer.is_empty() {
                            self.state = Mode::Upload(upload);
                            return Ok(());
                        }
                        let marker = upload.buffer.remove(0);
                        if marker != 0 {
                            return self.fail(session, "missing end-of-transfer marker");
                        }
                        if let Some(parent) = upload.target.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        if fs::write(&upload.target, &upload.data).is_err() {
                            return self.fail(session, "could not write target");
                        }
                        self.state = Mode::Done;
                        self.finish(session, 0)?;
                        return Ok(());
                    }
                },
                Mode::Download(mut download) => match download.stage {
                    DownloadStage::Handshake => {
                        if download.buffer.is_empty() {
                            self.state = Mode::Download(download);
                            return Ok(());
                        }
                        let marker = download.buffer.remove(0);
                        if marker != 0 {
                            return self.fail(session, "unexpected download handshake");
                        }
                        let header = format!("C0644 {} {}\n", download.data.len(), download.name);
                        self.send(session, header.into_bytes())?;
                        download.stage = DownloadStage::Header;
                        self.state = Mode::Download(download);
                    }
                    DownloadStage::Header => {
                        if download.buffer.is_empty() {
                            self.state = Mode::Download(download);
                            return Ok(());
                        }
                        let marker = download.buffer.remove(0);
                        if marker != 0 {
                            return self.fail(session, "unexpected header ack");
                        }
                        let mut payload = download.data.clone();
                        payload.push(0);
                        self.send(session, payload)?;
                        download.stage = DownloadStage::Data;
                        self.state = Mode::Download(download);
                    }
                    DownloadStage::Data => {
                        if download.buffer.is_empty() {
                            self.state = Mode::Download(download);
                            return Ok(());
                        }
                        let marker = download.buffer.remove(0);
                        if marker != 0 {
                            return self.fail(session, "unexpected data ack");
                        }
                        self.state = Mode::Done;
                        self.finish(session, 0)?;
                        return Ok(());
                    }
                },
            }
        }
    }
}

impl russh::server::Handler for ScpTestSession {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == "tester" && password == "correct-password" {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let id = channel.id();
        self.channel = Some(id);
        reply.accept().await;
        let _ = session;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = Some(channel);
        session.channel_success(channel)?;
        let command = String::from_utf8_lossy(data);
        let Some((upload, remote_path)) = parse_scp_command(&command) else {
            return self.fail(session, "unsupported test command");
        };
        let Some(path) = resolve_path(&self.root, &remote_path) else {
            return self.fail(session, "invalid path");
        };
        if upload {
            self.state = Mode::Upload(UploadState {
                target: path,
                buffer: Vec::new(),
                phase: UploadPhase::Header,
                size: 0,
                data: Vec::new(),
            });
            self.send(session, vec![0_u8])?;
            Ok(())
        } else {
            let Ok(data) = fs::read(&path) else {
                return self.fail(session, "No such file or directory");
            };
            let name = remote_path.rsplit('/').next().unwrap_or("file").to_owned();
            self.state = Mode::Download(DownloadState {
                name,
                data,
                stage: DownloadStage::Handshake,
                buffer: Vec::new(),
            });
            Ok(())
        }
    }

    async fn data(
        &mut self,
        _channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match &mut self.state {
            Mode::Upload(upload) => upload.buffer.extend_from_slice(data),
            Mode::Download(download) => download.buffer.extend_from_slice(data),
            Mode::Idle | Mode::Done => return Ok(()),
        }
        self.advance(session)
    }
}

fn parse_scp_command(command: &str) -> Option<(bool, String)> {
    let rest = command.strip_prefix("scp -")?;
    let (flag, argument) = rest.split_once(' ')?;
    let argument = argument.trim();
    let inner = argument.strip_prefix('\'')?.strip_suffix('\'')?;
    let path = inner.replace("'\\''", "'");
    match flag {
        "t" => Some((true, path)),
        "f" => Some((false, path)),
        _ => None,
    }
}

fn resolve_path(root: &Path, remote: &str) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    for part in remote.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            other => path.push(other),
        }
    }
    Some(path)
}

async fn start_server(root: PathBuf) -> (u16, russh::server::RunningServerHandle) {
    let listener: &'static TcpListener =
        Box::leak(Box::new(TcpListener::bind(("127.0.0.1", 0)).await.unwrap()));
    let port = listener.local_addr().unwrap().port();
    let mut config = russh::server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys =
        vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key")];
    let server: &'static mut ScpTestServer = Box::leak(Box::new(ScpTestServer {
        root: Arc::new(root),
    }));
    let running = server.run_on_socket(Arc::new(config), listener);
    let handle = running.handle();
    tokio::spawn(async move {
        let _ = running.await;
    });
    (port, handle)
}

async fn run_cli<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    tokio::process::Command::new(BIN)
        .args(args)
        .output()
        .await
        .expect("run ai-crt")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn scp_cli_pins_host_keys_and_transfers_files() {
    let base = std::env::temp_dir().join(format!("ai-crt-scp-cli-{}", Uuid::new_v4().simple()));
    let root = base.join("remote");
    let local = base.join("local");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&local).unwrap();
    let download_payload: Vec<u8> = (0..180_000_u32).map(|index| (index % 251) as u8).collect();
    fs::write(root.join("download.bin"), &download_payload).unwrap();
    fs::write(root.join("hello world.txt"), b"spaces in name\n").unwrap();
    let known_hosts = base.join("known_hosts.json");
    let kh = known_hosts.to_string_lossy().into_owned();

    let (port, handle) = start_server(root.clone()).await;
    let port_text = port.to_string();
    let target = [
        "--host",
        "127.0.0.1",
        "--port",
        port_text.as_str(),
        "--user",
        "tester",
        "--password",
        "correct-password",
        "--known-hosts",
        kh.as_str(),
    ];
    let cli = |extra: &[&str]| -> Vec<String> {
        let mut args: Vec<String> = vec!["scp".to_owned()];
        args.extend(target.iter().map(|value| (*value).to_owned()));
        args.extend(extra.iter().map(|value| (*value).to_owned()));
        args
    };

    // Unknown host keys are refused before dialing.
    let upload_path = local.join("payload.bin");
    let upload_payload: Vec<u8> = (0..150_000_u32).map(|index| (index % 239) as u8).collect();
    fs::write(&upload_path, &upload_payload).unwrap();
    let upload_text = upload_path.to_string_lossy().into_owned();
    let out = run_cli(cli(&["put", upload_text.as_str(), "/upload.bin"])).await;
    assert!(!out.status.success(), "unknown host must be refused");
    assert!(
        stderr(&out).contains("no host key is pinned"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(!known_hosts.exists());

    // --accept-new pins the key and uploads the file.
    let out = run_cli(cli(&[
        "--accept-new",
        "put",
        upload_text.as_str(),
        "/upload.bin",
    ]))
    .await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("put /upload.bin (150000 bytes)"),
        "stdout: {}",
        stdout(&out)
    );
    assert_eq!(fs::read(root.join("upload.bin")).unwrap(), upload_payload);
    let raw = fs::read_to_string(&known_hosts).expect("known-hosts store written");
    let document: serde_json::Value = serde_json::from_str(&raw).expect("store json");
    assert_eq!(document["hosts"][0]["host"], "127.0.0.1");
    assert_eq!(document["hosts"][0]["port"], port);

    // Download reuses the pinned key and preserves the content.
    let download_path = local.join("downloaded.bin");
    let download_text = download_path.to_string_lossy().into_owned();
    let out = run_cli(cli(&[
        "--json",
        "get",
        "/download.bin",
        download_text.as_str(),
    ]))
    .await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("get json");
    assert_eq!(result["action"], "get");
    assert_eq!(result["path"], "/download.bin");
    assert_eq!(result["size"], download_payload.len());
    assert_eq!(fs::read(&download_path).unwrap(), download_payload);
    let leftovers: Vec<_> = fs::read_dir(&local)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".part"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary download files must be cleaned"
    );

    // Remote paths with spaces are quoted for the remote shell.
    let spaced_path = local.join("spaced.txt");
    let spaced_text = spaced_path.to_string_lossy().into_owned();
    let out = run_cli(cli(&["get", "/hello world.txt", spaced_text.as_str()])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(fs::read(&spaced_path).unwrap(), b"spaces in name\n");

    // Existing local destinations are replaced atomically.
    fs::write(&download_path, b"stale").unwrap();
    let out = run_cli(cli(&["get", "/download.bin", download_text.as_str()])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(fs::read(&download_path).unwrap(), download_payload);

    // Remote errors are reported and leave no partial local file.
    let missing_path = local.join("missing.bin");
    let missing_text = missing_path.to_string_lossy().into_owned();
    let out = run_cli(cli(&["get", "/missing.bin", missing_text.as_str()])).await;
    assert!(!out.status.success(), "missing remote file must fail");
    assert!(
        stderr(&out).contains("remote scp error"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(!missing_path.exists());

    // Wrong credentials fail.
    let out = run_cli([
        "scp",
        "--host",
        "127.0.0.1",
        "--port",
        port_text.as_str(),
        "--user",
        "tester",
        "--password",
        "wrong-password",
        "--known-hosts",
        kh.as_str(),
        "get",
        "/download.bin",
        missing_text.as_str(),
    ])
    .await;
    assert!(!out.status.success(), "wrong password must fail");
    assert!(
        stderr(&out).contains("rejected"),
        "stderr: {}",
        stderr(&out)
    );

    handle.shutdown("test complete".into());
    let _ = fs::remove_dir_all(&base);
}
