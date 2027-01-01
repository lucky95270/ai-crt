//! One-way directory synchronization over SFTP (`ai-crt sync`): local ➜ remote
//! (upload) or remote ➜ local (download), transferring only files whose size
//! differs or that are missing, with optional deletion of extra destination
//! files.

use std::collections::HashSet;
use std::path::Path;

use ai_crt_protocol::FileKind;
use anyhow::{bail, Context, Result};
use russh_sftp::client::SftpSession;

use crate::remote::{self, RemoteOptions};
use crate::sftp::{download_file, list_directory, upload_file};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncDirection {
    Upload,
    Download,
}

#[derive(Debug, Default)]
pub(crate) struct SyncReport {
    pub transferred: usize,
    pub skipped: usize,
    pub removed: usize,
    pub bytes: u64,
}

pub(crate) async fn run(
    options: RemoteOptions,
    direction: SyncDirection,
    local_root: &Path,
    remote_root: &str,
    delete: bool,
    json: bool,
) -> Result<()> {
    let remote_root = normalize_remote_root(remote_root);
    let session = remote::connect(&options).await?;
    let sftp = session.open_sftp().await?;
    let mut report = SyncReport::default();
    match direction {
        SyncDirection::Upload => {
            if !local_root.is_dir() {
                bail!("local source {} is not a directory", local_root.display());
            }
            sync_upload(&sftp, local_root, &remote_root, delete, &mut report).await?;
        }
        SyncDirection::Download => {
            std::fs::create_dir_all(local_root)
                .with_context(|| format!("failed to create {}", local_root.display()))?;
            sync_download(&sftp, &remote_root, local_root, delete, &mut report).await?;
        }
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "direction": match direction { SyncDirection::Upload => "upload", SyncDirection::Download => "download" },
                "local": local_root.display().to_string(),
                "remote": remote_root,
                "delete": delete,
                "transferred": report.transferred,
                "skipped": report.skipped,
                "removed": report.removed,
                "bytes": report.bytes,
            }))?
        );
    } else {
        println!(
            "sync {}: transferred={} skipped={} removed={} bytes={}",
            match direction {
                SyncDirection::Upload => "upload",
                SyncDirection::Download => "download",
            },
            report.transferred,
            report.skipped,
            report.removed,
            report.bytes
        );
    }
    Ok(())
}

fn normalize_remote_root(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_owned();
    }
    let without_trailing = trimmed.trim_end_matches('/');
    if without_trailing.is_empty() {
        "/".to_owned()
    } else {
        without_trailing.to_owned()
    }
}

pub(crate) fn join_remote(base: &str, name: &str) -> String {
    if base == "/" {
        format!("/{name}")
    } else {
        format!("{base}/{name}")
    }
}

async fn ensure_remote_dir(sftp: &SftpSession, path: &str) -> Result<()> {
    match sftp.create_dir(path).await {
        Ok(()) => Ok(()),
        Err(_) => {
            // Already exists (or was created concurrently): accept when it is
            // a directory now.
            let metadata = sftp
                .metadata(path)
                .await
                .with_context(|| format!("failed to create remote directory {path}"))?;
            if metadata.is_dir() {
                Ok(())
            } else {
                bail!("remote path {path} exists and is not a directory");
            }
        }
    }
}

async fn remote_file_size(sftp: &SftpSession, path: &str) -> Option<u64> {
    sftp.metadata(path)
        .await
        .ok()
        .map(|metadata| metadata.len())
}

async fn sync_upload(
    sftp: &SftpSession,
    local_root: &Path,
    remote_root: &str,
    delete: bool,
    report: &mut SyncReport,
) -> Result<()> {
    ensure_remote_dir(sftp, remote_root).await?;
    let mut stack = vec![(local_root.to_path_buf(), remote_root.to_owned())];
    while let Some((local_dir, remote_dir)) = stack.pop() {
        let mut local_names = HashSet::new();
        let mut entries: Vec<_> = std::fs::read_dir(&local_dir)
            .with_context(|| format!("failed to read {}", local_dir.display()))?
            .collect::<std::io::Result<Vec<_>>>()
            .with_context(|| format!("failed to read {}", local_dir.display()))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let file_type = entry
                .file_type()
                .with_context(|| format!("failed to stat {}", entry.path().display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let remote_path = join_remote(&remote_dir, &name);
            if file_type.is_dir() {
                local_names.insert(name);
                ensure_remote_dir(sftp, &remote_path).await?;
                stack.push((entry.path(), remote_path));
            } else if file_type.is_file() {
                local_names.insert(name);
                let local_size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                if remote_file_size(sftp, &remote_path).await == Some(local_size) {
                    report.skipped += 1;
                } else {
                    let sent = upload_file(sftp, &entry.path(), &remote_path).await?;
                    report.transferred += 1;
                    report.bytes += sent;
                }
            }
        }
        if delete {
            for remote_entry in list_directory(sftp, &remote_dir).await? {
                if local_names.contains(&remote_entry.name) {
                    continue;
                }
                if remote_entry.kind == FileKind::Directory {
                    // Only remove directories that are already empty.
                    if sftp.remove_dir(&remote_entry.path).await.is_ok() {
                        report.removed += 1;
                    }
                } else if sftp.remove_file(&remote_entry.path).await.is_ok() {
                    report.removed += 1;
                }
            }
        }
    }
    Ok(())
}

async fn sync_download(
    sftp: &SftpSession,
    remote_root: &str,
    local_root: &Path,
    delete: bool,
    report: &mut SyncReport,
) -> Result<()> {
    let mut stack = vec![(remote_root.to_owned(), local_root.to_path_buf())];
    while let Some((remote_dir, local_dir)) = stack.pop() {
        std::fs::create_dir_all(&local_dir)
            .with_context(|| format!("failed to create {}", local_dir.display()))?;
        let mut remote_names = HashSet::new();
        for remote_entry in list_directory(sftp, &remote_dir).await? {
            let local_path = local_dir.join(&remote_entry.name);
            if remote_entry.kind == FileKind::Directory {
                remote_names.insert(remote_entry.name.clone());
                stack.push((remote_entry.path.clone(), local_path));
            } else if remote_entry.kind == FileKind::File {
                remote_names.insert(remote_entry.name.clone());
                let local_size = std::fs::metadata(&local_path).ok().map(|meta| meta.len());
                if local_size == Some(remote_entry.size) {
                    report.skipped += 1;
                } else {
                    let received = download_file(sftp, &remote_entry.path, &local_path).await?;
                    report.transferred += 1;
                    report.bytes += received;
                }
            }
        }
        if delete {
            let entries = std::fs::read_dir(&local_dir)
                .with_context(|| format!("failed to read {}", local_dir.display()))?;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if remote_names.contains(&name) {
                    continue;
                }
                let path = entry.path();
                let removed = match entry.file_type() {
                    Ok(file_type) if file_type.is_dir() => std::fs::remove_dir(&path).is_ok(),
                    Ok(_) => std::fs::remove_file(&path).is_ok(),
                    Err(_) => false,
                };
                if removed {
                    report.removed += 1;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_and_normalizes_remote_paths() {
        assert_eq!(normalize_remote_root(""), "/");
        assert_eq!(normalize_remote_root("/srv/data/"), "/srv/data");
        assert_eq!(normalize_remote_root("/"), "/");
        assert_eq!(join_remote("/", "etc"), "/etc");
        assert_eq!(join_remote("/srv/data", "a.txt"), "/srv/data/a.txt");
    }

    #[test]
    fn remote_roots_are_single_slash_normalized() {
        assert_eq!(normalize_remote_root("  /tmp/ai-crt/  "), "/tmp/ai-crt");
        assert_eq!(normalize_remote_root("relative/dir/"), "relative/dir");
    }

    #[test]
    fn local_test_paths_are_not_remote() {
        let path = std::path::PathBuf::from("a/b");
        assert_eq!(path.to_string_lossy(), "a/b");
    }
}
