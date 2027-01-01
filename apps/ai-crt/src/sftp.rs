use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ai_crt_protocol::{FileEntry, FileKind, HostKeyPolicy};
use ai_crt_ssh::{SshPrivateKey, SshSession, SshTarget};
use ai_crt_store::KnownHostStore;
use anyhow::{anyhow, bail, Context, Result};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileType, OpenFlags};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

const FILE_CHUNK_SIZE: usize = 64 * 1024;
const MAX_DIRECTORY_ENTRIES: usize = 100_000;
const MAX_REMOTE_PATH_LEN: usize = 4096;

pub(crate) struct SftpOptions {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub identity: Option<PathBuf>,
    pub passphrase: Option<String>,
    pub fingerprint: Option<String>,
    pub accept_new: bool,
    pub known_hosts: PathBuf,
    pub json: bool,
}

pub(crate) enum SftpAction {
    Ls { path: String },
    Stat { path: String },
    Mkdir { path: String },
    Rm { path: String },
    Mv { from: String, to: String },
    Get { remote: String, local: PathBuf },
    Put { local: PathBuf, remote: String },
}

pub(crate) async fn run(options: SftpOptions, action: SftpAction) -> Result<()> {
    let mut known_hosts = KnownHostStore::open(&options.known_hosts).with_context(|| {
        format!(
            "failed to open known-host store {}",
            options.known_hosts.display()
        )
    })?;
    let private_key = match &options.identity {
        Some(path) => {
            let pem = fs::read_to_string(path)
                .with_context(|| format!("failed to read private key {}", path.display()))?;
            if pem.trim().is_empty() {
                bail!("private key {} is empty", path.display());
            }
            Some(SshPrivateKey {
                pem,
                passphrase: options.passphrase.clone(),
            })
        }
        None => None,
    };
    let password = if private_key.is_some() {
        String::new()
    } else {
        match options.password.clone() {
            Some(password) if !password.is_empty() => password,
            _ => bail!(
                "an SSH password (--password or AI_CRT_SSH_PASSWORD) or --identity is required"
            ),
        }
    };

    let stored_fingerprint = known_hosts
        .get(&options.host, options.port)
        .map(|entry| entry.fingerprint.clone());
    let (policy, expected_fingerprint, remember) = match (
        options.fingerprint.as_deref(),
        stored_fingerprint,
    ) {
        (Some(requested), Some(stored)) => {
            if normalize_fingerprint(requested) != stored {
                bail!(
                    "the supplied fingerprint does not match the pinned host key for {}:{}",
                    options.host,
                    options.port
                );
            }
            (HostKeyPolicy::Strict, Some(stored), false)
        }
        (Some(requested), None) => {
            let requested = requested.trim();
            if requested.is_empty() {
                bail!("--fingerprint must not be empty");
            }
            (HostKeyPolicy::Strict, Some(requested.to_owned()), true)
        }
        (None, Some(stored)) => (HostKeyPolicy::Strict, Some(stored), false),
        (None, None) if options.accept_new => (HostKeyPolicy::TrustOnFirstUse, None, true),
        (None, None) => bail!(
            "no host key is pinned for {}:{}; pass --fingerprint <SHA256:...> or --accept-new to trust it on first use",
            options.host,
            options.port
        ),
    };

    let target = SshTarget {
        host: options.host.clone(),
        port: options.port,
        username: options.user.clone(),
        password,
        private_key,
        terminal: "xterm-256color".to_owned(),
        cols: 120,
        rows: 36,
        host_key_policy: policy,
        expected_fingerprint,
    };
    let session = SshSession::connect(target).await?;
    if remember {
        known_hosts
            .record(&options.host, options.port, &session.host_fingerprint)
            .map_err(|error| anyhow!(error))
            .with_context(|| {
                format!(
                    "failed to pin host key for {}:{} in {}",
                    options.host,
                    options.port,
                    options.known_hosts.display()
                )
            })?;
        eprintln!(
            "pinned host key for {}:{}: {}",
            options.host, options.port, session.host_fingerprint
        );
    }
    let sftp = session.open_sftp().await?;
    let outcome = execute(&sftp, action).await;
    let _ = sftp.close().await;
    print_outcome(outcome?, options.json)
}

async fn execute(sftp: &SftpSession, action: SftpAction) -> Result<Outcome> {
    match action {
        SftpAction::Ls { path } => {
            validate_remote_path(&path)?;
            let entries = list_directory(sftp, &path).await?;
            Ok(Outcome::Entries { path, entries })
        }
        SftpAction::Stat { path } => {
            validate_remote_path(&path)?;
            let metadata = sftp
                .metadata(&path)
                .await
                .map_err(|error| anyhow!("stat {path}: {error}"))?;
            Ok(Outcome::Stat {
                entry: file_entry(&path, &path, &metadata),
            })
        }
        SftpAction::Mkdir { path } => {
            validate_remote_path(&path)?;
            sftp.create_dir(&path)
                .await
                .map_err(|error| anyhow!("create directory {path}: {error}"))?;
            Ok(Outcome::Done {
                action: "mkdir",
                path,
                size: None,
            })
        }
        SftpAction::Rm { path } => {
            validate_remote_path(&path)?;
            let metadata = sftp
                .symlink_metadata(&path)
                .await
                .map_err(|error| anyhow!("stat {path}: {error}"))?;
            if metadata.file_type().is_dir() {
                sftp.remove_dir(&path)
                    .await
                    .map_err(|error| anyhow!("remove directory {path}: {error}"))?;
            } else {
                sftp.remove_file(&path)
                    .await
                    .map_err(|error| anyhow!("remove file {path}: {error}"))?;
            }
            Ok(Outcome::Done {
                action: "rm",
                path,
                size: None,
            })
        }
        SftpAction::Mv { from, to } => {
            validate_remote_path(&from)?;
            validate_remote_path(&to)?;
            sftp.rename(&from, &to)
                .await
                .map_err(|error| anyhow!("rename {from} to {to}: {error}"))?;
            Ok(Outcome::Done {
                action: "mv",
                path: to,
                size: None,
            })
        }
        SftpAction::Get { remote, local } => {
            validate_remote_path(&remote)?;
            let size = download_file(sftp, &remote, &local).await?;
            Ok(Outcome::Done {
                action: "get",
                path: remote,
                size: Some(size),
            })
        }
        SftpAction::Put { local, remote } => {
            validate_remote_path(&remote)?;
            let size = upload_file(sftp, &local, &remote).await?;
            Ok(Outcome::Done {
                action: "put",
                path: remote,
                size: Some(size),
            })
        }
    }
}

enum Outcome {
    Entries {
        path: String,
        entries: Vec<FileEntry>,
    },
    Stat {
        entry: FileEntry,
    },
    Done {
        action: &'static str,
        path: String,
        size: Option<u64>,
    },
}

fn print_outcome(outcome: Outcome, json: bool) -> Result<()> {
    match outcome {
        Outcome::Entries { path, entries } => {
            if json {
                let document = serde_json::json!({ "path": path, "entries": entries });
                println!("{}", serde_json::to_string_pretty(&document)?);
            } else {
                print!("{}", render_entries_table(&entries));
            }
        }
        Outcome::Stat { entry } => {
            if json {
                println!("{}", serde_json::to_string_pretty(&entry)?);
            } else {
                println!(
                    "{} {} {} {} {}",
                    kind_char(entry.kind),
                    entry.permissions,
                    entry.size,
                    entry.modified_unix.unwrap_or(0),
                    entry.path
                );
            }
        }
        Outcome::Done { action, path, size } => {
            if json {
                let document = serde_json::json!({
                    "action": action,
                    "path": path,
                    "size": size,
                });
                println!("{}", serde_json::to_string_pretty(&document)?);
            } else if let Some(size) = size {
                println!("{action} {path} ({size} bytes)");
            } else {
                println!("{action} {path}");
            }
        }
    }
    Ok(())
}

async fn list_directory(sftp: &SftpSession, path: &str) -> Result<Vec<FileEntry>> {
    let directory = sftp
        .read_dir(path)
        .await
        .map_err(|error| anyhow!("list {path}: {error}"))?;
    let mut entries = Vec::new();
    for entry in directory {
        if entries.len() >= MAX_DIRECTORY_ENTRIES {
            bail!("directory contains more than {MAX_DIRECTORY_ENTRIES} entries");
        }
        let metadata = entry.metadata();
        let kind = match entry.file_type() {
            FileType::Dir => FileKind::Directory,
            FileType::File => FileKind::File,
            FileType::Symlink => FileKind::Symlink,
            FileType::Other => FileKind::Other,
        };
        let modified_unix = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs());
        entries.push(FileEntry {
            name: entry.file_name(),
            path: entry.path(),
            kind,
            size: metadata.len(),
            permissions: metadata.permissions().to_string(),
            modified_unix,
        });
    }
    entries.sort_by(|left, right| {
        kind_rank(left.kind)
            .cmp(&kind_rank(right.kind))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    Ok(entries)
}

fn file_entry(path: &str, name: &str, metadata: &russh_sftp::client::fs::Metadata) -> FileEntry {
    let kind = match metadata.file_type() {
        FileType::Dir => FileKind::Directory,
        FileType::File => FileKind::File,
        FileType::Symlink => FileKind::Symlink,
        FileType::Other => FileKind::Other,
    };
    let modified_unix = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs());
    FileEntry {
        name: name.to_owned(),
        path: path.to_owned(),
        kind,
        size: metadata.len(),
        permissions: metadata.permissions().to_string(),
        modified_unix,
    }
}

async fn download_file(sftp: &SftpSession, remote: &str, local: &Path) -> Result<u64> {
    let metadata = sftp
        .metadata(remote)
        .await
        .map_err(|error| anyhow!("stat {remote}: {error}"))?;
    if !metadata.file_type().is_file() {
        bail!("download source {remote} is not a regular file");
    }
    let expected_size = metadata.len();
    let mut file = sftp
        .open(remote)
        .await
        .map_err(|error| anyhow!("open {remote}: {error}"))?;

    let parent = local
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&parent)
        .with_context(|| format!("failed to create local directory {}", parent.display()))?;
    let temp_path = local_temp_path(local);
    let result = async {
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .with_context(|| format!("failed to create {}", temp_path.display()))?;
        let mut buffer = vec![0_u8; FILE_CHUNK_SIZE];
        let mut received = 0_u64;
        loop {
            let count = file
                .read(&mut buffer)
                .await
                .map_err(|error| anyhow!("read {remote}: {error}"))?;
            if count == 0 {
                break;
            }
            output
                .write_all(&buffer[..count])
                .with_context(|| format!("failed to write {}", temp_path.display()))?;
            received = received
                .checked_add(count as u64)
                .ok_or_else(|| anyhow!("download byte count overflow"))?;
        }
        output.sync_all()?;
        drop(output);
        if received != expected_size {
            bail!(
                "remote file changed during download: expected {expected_size} bytes, received {received}"
            );
        }
        fs::rename(&temp_path, local).with_context(|| {
            format!(
                "failed to move {} into {}",
                temp_path.display(),
                local.display()
            )
        })?;
        Ok::<u64, anyhow::Error>(received)
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

async fn upload_file(sftp: &SftpSession, local: &Path, remote: &str) -> Result<u64> {
    let metadata =
        fs::metadata(local).with_context(|| format!("failed to stat {}", local.display()))?;
    if !metadata.is_file() {
        bail!("upload source {} is not a regular file", local.display());
    }
    let expected_size = metadata.len();
    let mut input =
        File::open(local).with_context(|| format!("failed to open {}", local.display()))?;
    let temp_path = sibling_temp_path(remote, "upload");
    let mut output = sftp
        .open_with_flags(
            &temp_path,
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
        )
        .await
        .map_err(|error| anyhow!("create temporary upload file {temp_path}: {error}"))?;
    let result = async {
        let mut buffer = vec![0_u8; FILE_CHUNK_SIZE];
        let mut sent = 0_u64;
        loop {
            let count = input
                .read(&mut buffer)
                .with_context(|| format!("failed to read {}", local.display()))?;
            if count == 0 {
                break;
            }
            output
                .write_all(&buffer[..count])
                .await
                .map_err(|error| anyhow!("write {temp_path}: {error}"))?;
            sent = sent
                .checked_add(count as u64)
                .ok_or_else(|| anyhow!("upload byte count overflow"))?;
        }
        output
            .flush()
            .await
            .map_err(|error| anyhow!("flush {temp_path}: {error}"))?;
        output
            .sync_all()
            .await
            .map_err(|error| anyhow!("sync {temp_path}: {error}"))?;
        output
            .shutdown()
            .await
            .map_err(|error| anyhow!("close {temp_path}: {error}"))?;
        if sent != expected_size {
            bail!("local file changed during upload: expected {expected_size} bytes, sent {sent}");
        }
        replace_remote_file(sftp, &temp_path, remote).await?;
        Ok::<u64, anyhow::Error>(sent)
    }
    .await;
    if result.is_err() {
        let _ = sftp.remove_file(&temp_path).await;
    }
    result
}

async fn remote_symlink_metadata(
    sftp: &SftpSession,
    path: &str,
) -> Result<Option<russh_sftp::client::fs::Metadata>> {
    match sftp.symlink_metadata(path).await {
        Ok(metadata) => Ok(Some(metadata)),
        Err(russh_sftp::client::error::Error::Status(status))
            if status.status_code == russh_sftp::protocol::StatusCode::NoSuchFile =>
        {
            Ok(None)
        }
        Err(error) => Err(anyhow!("stat {path}: {error}")),
    }
}

async fn replace_remote_file(sftp: &SftpSession, temp_path: &str, target_path: &str) -> Result<()> {
    let target_exists = match remote_symlink_metadata(sftp, target_path).await? {
        Some(metadata) => {
            if !metadata.file_type().is_file() {
                bail!("remote target {target_path} exists and is not a regular file");
            }
            true
        }
        None => false,
    };
    let backup_path = if target_exists {
        let backup_path = sibling_temp_path(target_path, "backup");
        sftp.rename(target_path, &backup_path)
            .await
            .map_err(|error| anyhow!("stage existing remote file {target_path}: {error}"))?;
        Some(backup_path)
    } else {
        None
    };
    if let Err(error) = sftp.rename(temp_path, target_path).await {
        if let Some(backup_path) = &backup_path {
            let _ = sftp.rename(backup_path, target_path).await;
        }
        return Err(anyhow!("rename upload into place: {error}"));
    }
    if let Some(backup_path) = backup_path {
        if let Err(error) = sftp.remove_file(&backup_path).await {
            eprintln!("warning: uploaded but could not remove backup {backup_path}: {error}");
        }
    }
    Ok(())
}

fn validate_remote_path(path: &str) -> Result<()> {
    if path.is_empty() || path.len() > MAX_REMOTE_PATH_LEN {
        bail!("remote path must contain 1-{MAX_REMOTE_PATH_LEN} characters");
    }
    if path.chars().any(|character| character.is_control()) {
        bail!("remote path must not contain control characters");
    }
    Ok(())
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

fn sibling_temp_path(target: &str, suffix: &str) -> String {
    let (directory, name) = match target.rfind('/') {
        Some(index) => (&target[..=index], &target[index + 1..]),
        None => ("", target),
    };
    let name = if name.is_empty() { "file" } else { name };
    format!(
        "{directory}.{name}.ai-crt-{suffix}-{}.part",
        Uuid::new_v4().simple()
    )
}

fn normalize_fingerprint(input: &str) -> String {
    input
        .trim()
        .strip_prefix("SHA256:")
        .unwrap_or(input.trim())
        .trim_end_matches('=')
        .to_owned()
}

fn kind_rank(kind: FileKind) -> u8 {
    match kind {
        FileKind::Directory => 0,
        FileKind::File => 1,
        FileKind::Symlink => 2,
        FileKind::Other => 3,
    }
}

fn kind_char(kind: FileKind) -> char {
    match kind {
        FileKind::Directory => 'd',
        FileKind::File => '-',
        FileKind::Symlink => 'l',
        FileKind::Other => '?',
    }
}

fn render_entries_table(entries: &[FileEntry]) -> String {
    if entries.is_empty() {
        return String::from("(empty directory)\n");
    }
    let mut output = String::new();
    for entry in entries {
        output.push_str(&format!(
            "{} {:<10} {:>12}  {}\n",
            kind_char(entry.kind),
            entry.permissions,
            entry.size,
            entry.name
        ));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_temp_paths_stay_in_the_target_directory() {
        let path = sibling_temp_path("/srv/data/report.txt", "upload");
        assert!(path.starts_with("/srv/data/.report.txt.ai-crt-upload-"));
        assert!(path.ends_with(".part"));

        let root = sibling_temp_path("file.txt", "upload");
        assert!(root.starts_with(".file.txt.ai-crt-upload-"));

        let trailing = sibling_temp_path("/srv/dir/", "backup");
        assert!(trailing.starts_with("/srv/dir/."));
    }

    #[test]
    fn local_temp_paths_stay_next_to_the_destination() {
        let path = local_temp_path(Path::new("out/report.bin"));
        assert_eq!(path.parent(), Some(Path::new("out")));
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(".report.bin.ai-crt-"));
        assert!(name.ends_with(".part"));

        let bare = local_temp_path(Path::new("report.bin"));
        assert_eq!(bare.parent(), Some(Path::new(".")));
    }

    #[test]
    fn remote_paths_reject_control_characters_and_empty_values() {
        assert!(validate_remote_path("/srv/data/file.txt").is_ok());
        assert!(validate_remote_path("").is_err());
        assert!(validate_remote_path("/srv/bad\nname").is_err());
        assert!(validate_remote_path(&"a".repeat(MAX_REMOTE_PATH_LEN + 1)).is_err());
    }

    #[test]
    fn fingerprints_normalize_prefix_and_padding() {
        assert_eq!(normalize_fingerprint("SHA256:abc="), "abc");
        assert_eq!(normalize_fingerprint(" abc "), "abc");
    }

    #[test]
    fn renders_entries_with_kind_markers() {
        let entries = vec![
            FileEntry {
                name: "docs".to_owned(),
                path: "docs".to_owned(),
                kind: FileKind::Directory,
                size: 0,
                permissions: "drwxr-xr-x".to_owned(),
                modified_unix: None,
            },
            FileEntry {
                name: "readme.md".to_owned(),
                path: "readme.md".to_owned(),
                kind: FileKind::File,
                size: 12,
                permissions: "-rw-r--r--".to_owned(),
                modified_unix: None,
            },
        ];
        let table = render_entries_table(&entries);
        assert!(table.contains("d drwxr-xr-x"));
        assert!(table.contains("- -rw-r--r--"));
        assert!(table.contains("readme.md"));
    }
}
