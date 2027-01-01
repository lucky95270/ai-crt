use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{Algorithm, PrivateKey};
use russh::server::{Auth, Msg, Server as _, Session};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
    StatusCode,
};
use russh_sftp::server::{Handler, StatusReply};
use tokio::net::TcpListener;
use uuid::Uuid;

const BIN: &str = env!("CARGO_BIN_EXE_ai-crt");

#[derive(Clone)]
struct TestServer {
    root: Arc<PathBuf>,
}

impl russh::server::Server for TestServer {
    type Handler = TestSession;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self::Handler {
        TestSession {
            root: Arc::clone(&self.root),
            channel: None,
        }
    }
}

struct TestSession {
    root: Arc<PathBuf>,
    channel: Option<Channel<Msg>>,
}

impl russh::server::Handler for TestSession {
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
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = Some(channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            session.channel_failure(channel)?;
            return Ok(());
        }
        session.channel_success(channel)?;
        if let Some(channel) = self.channel.take() {
            let handler = TestFs::new((*self.root).clone());
            russh_sftp::server::run(channel.into_stream(), handler).await;
        }
        Ok(())
    }
}

struct OpenEntry {
    path: PathBuf,
    file: fs::File,
}

struct DirState {
    entries: Vec<(String, PathBuf)>,
    next: usize,
}

struct TestFs {
    root: PathBuf,
    next_id: u32,
    files: HashMap<u32, OpenEntry>,
    dirs: HashMap<u32, DirState>,
}

impl TestFs {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            next_id: 0,
            files: HashMap::new(),
            dirs: HashMap::new(),
        }
    }

    fn alloc_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    fn resolve(&self, path: &SftpString) -> Result<PathBuf, StatusReply> {
        let raw = path.as_str();
        if raw.contains('\0') {
            return Err(StatusReply::new(StatusCode::BadMessage));
        }
        let mut resolved = self.root.clone();
        for part in raw.split('/') {
            match part {
                "" | "." => {}
                ".." => return Err(StatusReply::new(StatusCode::PermissionDenied)),
                other => resolved.push(other),
            }
        }
        Ok(resolved)
    }

    fn handle_id(handle: &SftpHandle) -> Result<u32, StatusReply> {
        let bytes: [u8; 4] = handle
            .as_bytes()
            .try_into()
            .map_err(|_| StatusReply::new(StatusCode::Failure))?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn status_ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: "en-US".to_owned(),
        }
    }

    fn io_error(error: std::io::Error) -> StatusReply {
        let code = match error.kind() {
            std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
            std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
            _ => StatusCode::Failure,
        };
        StatusReply::new(code).with_message(error.to_string())
    }

    fn attrs_for(path: &Path, symlink: bool) -> Result<FileAttributes, StatusReply> {
        let metadata = if symlink {
            fs::symlink_metadata(path)
        } else {
            fs::metadata(path)
        }
        .map_err(Self::io_error)?;
        Ok(FileAttributes::from(&metadata))
    }
}

impl Handler for TestFs {
    type Error = StatusReply;

    fn unimplemented(&self) -> StatusReply {
        StatusReply::new(StatusCode::OpUnsupported)
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, StatusReply> {
        let path = self.resolve(&filename)?;
        let options: OpenOptions = pflags.into();
        let file = options.open(&path).map_err(Self::io_error)?;
        let handle_id = self.alloc_id();
        self.files.insert(handle_id, OpenEntry { path, file });
        Ok(Handle {
            id,
            handle: SftpHandle::from(handle_id.to_le_bytes().to_vec()),
        })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusReply> {
        let handle_id = Self::handle_id(&handle)?;
        self.files.remove(&handle_id);
        self.dirs.remove(&handle_id);
        Ok(Self::status_ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusReply> {
        let handle_id = Self::handle_id(&handle)?;
        let entry = self
            .files
            .get_mut(&handle_id)
            .ok_or_else(|| StatusReply::new(StatusCode::Failure))?;
        entry
            .file
            .seek(SeekFrom::Start(offset))
            .map_err(Self::io_error)?;
        let mut buffer = vec![0_u8; len as usize];
        let count = entry.file.read(&mut buffer).map_err(Self::io_error)?;
        if count == 0 {
            return Err(StatusCode::Eof.into());
        }
        buffer.truncate(count);
        Ok(Data { id, data: buffer })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusReply> {
        let handle_id = Self::handle_id(&handle)?;
        let entry = self
            .files
            .get_mut(&handle_id)
            .ok_or_else(|| StatusReply::new(StatusCode::Failure))?;
        entry
            .file
            .seek(SeekFrom::Start(offset))
            .map_err(Self::io_error)?;
        entry.file.write_all(&data).map_err(Self::io_error)?;
        Ok(Self::status_ok(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusReply> {
        let path = self.resolve(&path)?;
        Ok(Attrs {
            id,
            attrs: Self::attrs_for(&path, true)?,
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusReply> {
        let path = self.resolve(&path)?;
        Ok(Attrs {
            id,
            attrs: Self::attrs_for(&path, false)?,
        })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusReply> {
        let handle_id = Self::handle_id(&handle)?;
        let entry = self
            .files
            .get(&handle_id)
            .ok_or_else(|| StatusReply::new(StatusCode::Failure))?;
        Ok(Attrs {
            id,
            attrs: Self::attrs_for(&entry.path, false)?,
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        _path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, StatusReply> {
        Ok(Self::status_ok(id))
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        _handle: SftpHandle,
        _attrs: FileAttributes,
    ) -> Result<Status, StatusReply> {
        Ok(Self::status_ok(id))
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusReply> {
        let path = self.resolve(&path)?;
        let mut entries = Vec::new();
        for item in fs::read_dir(&path).map_err(Self::io_error)? {
            let item = item.map_err(Self::io_error)?;
            entries.push((item.file_name().to_string_lossy().into_owned(), item.path()));
        }
        let handle_id = self.alloc_id();
        self.dirs.insert(handle_id, DirState { entries, next: 0 });
        Ok(Handle {
            id,
            handle: SftpHandle::from(handle_id.to_le_bytes().to_vec()),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusReply> {
        let handle_id = Self::handle_id(&handle)?;
        let state = self
            .dirs
            .get_mut(&handle_id)
            .ok_or_else(|| StatusReply::new(StatusCode::Failure))?;
        if state.next >= state.entries.len() {
            return Err(StatusCode::Eof.into());
        }
        let end = (state.next + 64).min(state.entries.len());
        let mut files = Vec::new();
        for (name, path) in &state.entries[state.next..end] {
            let attrs = Self::attrs_for(path, true)?;
            files.push(File::new(name.clone(), attrs));
        }
        state.next = end;
        Ok(Name { id, files })
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, StatusReply> {
        let path = self.resolve(&filename)?;
        fs::remove_file(path).map_err(Self::io_error)?;
        Ok(Self::status_ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, StatusReply> {
        let path = self.resolve(&path)?;
        fs::create_dir(path).map_err(Self::io_error)?;
        Ok(Self::status_ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, StatusReply> {
        let path = self.resolve(&path)?;
        fs::remove_dir(path).map_err(Self::io_error)?;
        Ok(Self::status_ok(id))
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusReply> {
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, StatusReply> {
        let oldpath = self.resolve(&oldpath)?;
        let newpath = self.resolve(&newpath)?;
        fs::rename(oldpath, newpath).map_err(Self::io_error)?;
        Ok(Self::status_ok(id))
    }
}

async fn start_server(root: PathBuf) -> (u16, russh::server::RunningServerHandle) {
    // The server future is spawned, so its listener must outlive this function.
    let listener: &'static TcpListener =
        Box::leak(Box::new(TcpListener::bind(("127.0.0.1", 0)).await.unwrap()));
    let port = listener.local_addr().unwrap().port();
    let mut config = russh::server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys =
        vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key")];
    let server: &'static mut TestServer = Box::leak(Box::new(TestServer {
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
async fn sftp_cli_pins_host_keys_and_transfers_files() {
    let base = std::env::temp_dir().join(format!("ai-crt-sftp-cli-{}", Uuid::new_v4().simple()));
    let root = base.join("remote");
    let local = base.join("local");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&local).unwrap();
    fs::write(root.join("hello.txt"), b"hello from server\n").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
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
        let mut args: Vec<String> = vec!["sftp".to_owned()];
        args.extend(target.iter().map(|value| (*value).to_owned()));
        args.extend(extra.iter().map(|value| (*value).to_owned()));
        args
    };

    // Unknown host keys are refused before any network traffic.
    let out = run_cli(&cli(&["ls", "/"])).await;
    assert!(!out.status.success(), "unknown host must be refused");
    assert!(
        stderr(&out).contains("no host key is pinned"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(!known_hosts.exists(), "refusal must not write the store");

    // --accept-new pins the observed key and lists the remote root.
    let out = run_cli(&cli(&["--accept-new", "ls", "/"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("hello.txt"), "listing: {listing}");
    assert!(listing.contains("sub"), "listing: {listing}");
    let raw = fs::read_to_string(&known_hosts).expect("known-hosts store written");
    let document: serde_json::Value = serde_json::from_str(&raw).expect("store json");
    let pinned = document["hosts"][0]["fingerprint"]
        .as_str()
        .expect("fingerprint");
    assert!(pinned.len() > 20, "fingerprint: {pinned}");
    assert_eq!(document["hosts"][0]["host"], "127.0.0.1");
    assert_eq!(document["hosts"][0]["port"], port);

    // Later commands reuse the stored pin without --accept-new.
    let out = run_cli(&cli(&["--json", "ls", "/"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let listed: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("ls json");
    assert_eq!(listed["path"], "/");
    let names: Vec<&str> = listed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"hello.txt"));
    assert!(names.contains(&"sub"));

    // Upload a multi-chunk file, overwrite an existing one, download both back.
    let payload: Vec<u8> = (0..200_000_u32).map(|index| (index % 251) as u8).collect();
    let upload_path = local.join("payload.bin");
    fs::write(&upload_path, &payload).unwrap();
    let upload_text = upload_path.to_string_lossy().into_owned();
    let out = run_cli(&cli(&[
        "--json",
        "put",
        upload_text.as_str(),
        "/payload.bin",
    ]))
    .await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("put json");
    assert_eq!(result["action"], "put");
    assert_eq!(result["size"], payload.len());
    assert_eq!(fs::read(root.join("payload.bin")).unwrap(), payload);

    let replaced = local.join("replacement.txt");
    fs::write(&replaced, b"replaced content\n").unwrap();
    let replaced_text = replaced.to_string_lossy().into_owned();
    let out = run_cli(&cli(&["put", replaced_text.as_str(), "/hello.txt"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        fs::read(root.join("hello.txt")).unwrap(),
        b"replaced content\n"
    );
    let leftovers: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".part"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary upload files must be cleaned"
    );

    let download_path = local.join("downloaded.bin");
    let download_text = download_path.to_string_lossy().into_owned();
    let out = run_cli(&cli(&["get", "/payload.bin", download_text.as_str()])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(fs::read(&download_path).unwrap(), payload);

    let out = run_cli(&cli(&["--json", "stat", "/payload.bin"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let stat: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("stat json");
    assert_eq!(stat["kind"], "file");
    assert_eq!(stat["size"], payload.len());

    // Directory and rename operations.
    let out = run_cli(&cli(&["mkdir", "/archive"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let out = run_cli(&cli(&["mv", "/payload.bin", "/archive/payload.bin"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(root.join("archive/payload.bin").is_file());
    assert!(!root.join("payload.bin").exists());
    let out = run_cli(&cli(&["rm", "/archive/payload.bin"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let out = run_cli(&cli(&["rm", "/archive"])).await;
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(!root.join("archive").exists());

    // Wrong credentials fail and a conflicting pin blocks the connection.
    let out = run_cli([
        "sftp",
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
        "ls",
        "/",
    ])
    .await;
    assert!(!out.status.success(), "wrong password must fail");
    assert!(
        stderr(&out).contains("rejected"),
        "stderr: {}",
        stderr(&out)
    );

    let conflicting = base.join("conflicting.json");
    fs::write(
        &conflicting,
        format!(
            r#"{{"schema":1,"hosts":[{{"host":"127.0.0.1","port":{port},"fingerprint":"definitely-wrong","recorded_unix":0}}]}}"#
        ),
    )
    .unwrap();
    let out = run_cli([
        "sftp",
        "--host",
        "127.0.0.1",
        "--port",
        port_text.as_str(),
        "--user",
        "tester",
        "--password",
        "correct-password",
        "--known-hosts",
        conflicting.to_string_lossy().as_ref(),
        "ls",
        "/",
    ])
    .await;
    assert!(!out.status.success(), "mismatched pin must fail");
    assert!(
        stderr(&out).contains("host key mismatch"),
        "stderr: {}",
        stderr(&out)
    );

    // An explicit fingerprint that disagrees with the stored pin is refused
    // before dialing.
    let out = run_cli(&cli(&["--fingerprint", "SHA256:another-key", "ls", "/"])).await;
    assert!(!out.status.success(), "conflicting fingerprint must fail");
    assert!(
        stderr(&out).contains("does not match the pinned host key"),
        "stderr: {}",
        stderr(&out)
    );

    handle.shutdown("test complete".into());
    let _ = fs::remove_dir_all(&base);
}
