use std::collections::HashMap;
use std::time::UNIX_EPOCH;

use ai_crt_protocol::{
    FileCommand, FileEntry, FileKind, FileResponse, Frame, FrameKind, FILE_CHUNK_SIZE,
    MAX_FILE_TRANSFER_LEN,
};
use anyhow::{anyhow, bail, Result};
use axum::extract::ws::Message;
use bytes::Bytes;
use futures_util::Sink;
use russh_sftp::client::fs::File;
use russh_sftp::client::{RawSftpSession, SftpSession};
use russh_sftp::protocol::{FileType, OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::ws::send_sink_frame;

const MAX_DIRECTORY_ENTRIES: usize = 100_000;
const MAX_DIRECTORY_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_ACTIVE_UPLOADS: usize = 8;

struct UploadTransfer {
    target_path: String,
    temp_path: String,
    file: File,
    expected_size: u64,
    received: u64,
    overwrite: bool,
}

pub(crate) struct FileSession {
    sftp: SftpSession,
    raw_sftp: Option<RawSftpSession>,
    uploads: HashMap<u32, UploadTransfer>,
}

impl FileSession {
    pub(crate) fn new(sftp: SftpSession, raw_sftp: Option<RawSftpSession>) -> Self {
        Self {
            sftp,
            raw_sftp,
            uploads: HashMap::new(),
        }
    }

    pub(crate) async fn handle_command<S>(
        &mut self,
        command: FileCommand,
        sink: &mut S,
        output_seq: &mut u32,
    ) -> Result<()>
    where
        S: Sink<Message, Error = axum::Error> + Unpin,
    {
        let request_id = command.request_id();
        if let FileCommand::Download { path, .. } = &command {
            let path = path.clone();
            if let Err(error) = self.download(request_id, &path, sink, output_seq).await {
                let _ = send_file_response(
                    sink,
                    &FileResponse::error(request_id, "download", error.to_string()),
                    output_seq,
                )
                .await;
            }
            return Ok(());
        }
        let result = match command {
            FileCommand::List { path, .. } => self.list(&path).await,
            FileCommand::Download { .. } => unreachable!("handled above"),
            FileCommand::UploadStart {
                path,
                size,
                overwrite,
                ..
            } => self.start_upload(request_id, path, size, overwrite).await,
            FileCommand::UploadFinish { .. } => self.finish_upload(request_id).await,
            FileCommand::Mkdir { path, .. } => self.mkdir(&path).await,
            FileCommand::Remove { path, .. } => self.remove(&path).await,
            FileCommand::Rename { from, to, .. } => self.rename(&from, &to).await,
            FileCommand::Cancel { .. } => self.cancel(request_id).await,
        };

        match result {
            Ok(mut response) => {
                response.request_id = request_id;
                let _ = send_file_response(sink, &response, output_seq).await;
            }
            Err(error) => {
                let _ = send_file_response(
                    sink,
                    &FileResponse::error(request_id, "file_error", error.to_string()),
                    output_seq,
                )
                .await;
            }
        }
        Ok(())
    }

    pub(crate) async fn handle_chunk<S>(
        &mut self,
        stream_id: u32,
        payload: Bytes,
        sink: &mut S,
        output_seq: &mut u32,
    ) -> Result<()>
    where
        S: Sink<Message, Error = axum::Error> + Unpin,
    {
        let Some((received, expected_size, failure)) =
            self.write_upload_chunk(stream_id, &payload).await
        else {
            let _ = send_file_response(
                sink,
                &FileResponse::error(
                    stream_id,
                    "upload_chunk",
                    "no upload is active for this stream",
                ),
                output_seq,
            )
            .await;
            return Ok(());
        };
        if let Some(error) = failure {
            self.drop_upload(stream_id).await;
            let _ = send_file_response(
                sink,
                &FileResponse::error(stream_id, "upload_chunk", error),
                output_seq,
            )
            .await;
            return Ok(());
        }
        if received > expected_size {
            self.drop_upload(stream_id).await;
            let _ = send_file_response(
                sink,
                &FileResponse::error(
                    stream_id,
                    "upload_chunk",
                    "upload exceeded the declared file size",
                ),
                output_seq,
            )
            .await;
        }
        Ok(())
    }

    pub(crate) async fn cleanup(&mut self) {
        let ids: Vec<u32> = self.uploads.keys().copied().collect();
        for id in ids {
            self.drop_upload(id).await;
        }
    }

    async fn list(&self, path: &str) -> Result<FileResponse> {
        validate_path(path)?;
        let mut entries = Vec::new();
        let mut estimated_bytes = 0_usize;
        match &self.raw_sftp {
            Some(raw) => {
                collect_directory_raw(raw, path, &mut entries, &mut estimated_bytes).await?
            }
            None => bail!(
                "this SSH server did not provide the extra SFTP channel required for a bounded directory listing"
            ),
        }
        entries.sort_by(|left, right| {
            kind_rank(left.kind)
                .cmp(&kind_rank(right.kind))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        let mut response = FileResponse::ok(0, "list");
        response.path = Some(path.to_owned());
        response.entries = Some(entries);
        Ok(response)
    }

    async fn download<S>(
        &self,
        request_id: u32,
        path: &str,
        sink: &mut S,
        output_seq: &mut u32,
    ) -> Result<()>
    where
        S: Sink<Message, Error = axum::Error> + Unpin,
    {
        validate_path(path)?;
        let metadata = self
            .sftp
            .metadata(path)
            .await
            .map_err(|error| anyhow!("stat {path}: {error}"))?;
        if !metadata.file_type().is_file() {
            bail!("download target is not a regular file");
        }
        let size = metadata.len();
        if size > MAX_FILE_TRANSFER_LEN {
            bail!(
                "file is {size} bytes; this release limits direct transfers to {MAX_FILE_TRANSFER_LEN} bytes"
            );
        }
        let mut file = self
            .sftp
            .open(path)
            .await
            .map_err(|error| anyhow!("open {path}: {error}"))?;
        let mut started = FileResponse::ok(request_id, "download_start");
        started.path = Some(path.to_owned());
        started.size = Some(size);
        send_file_response(sink, &started, output_seq).await?;

        let mut buffer = vec![0_u8; FILE_CHUNK_SIZE];
        let mut bytes_sent = 0_u64;
        loop {
            let remaining = MAX_FILE_TRANSFER_LEN.saturating_sub(bytes_sent);
            if remaining == 0 {
                let mut probe = [0_u8; 1];
                let count = file
                    .read(&mut probe)
                    .await
                    .map_err(|error| anyhow!("read {path}: {error}"))?;
                if count == 0 {
                    break;
                }
                bail!(
                    "file grew beyond the direct transfer limit of {MAX_FILE_TRANSFER_LEN} bytes"
                );
            }
            let read_limit = (FILE_CHUNK_SIZE as u64).min(remaining) as usize;
            let count = file
                .read(&mut buffer[..read_limit])
                .await
                .map_err(|error| anyhow!("read {path}: {error}"))?;
            if count == 0 {
                break;
            }
            bytes_sent = bytes_sent
                .checked_add(count as u64)
                .ok_or_else(|| anyhow!("download byte count overflow"))?;
            let frame = Frame::new(
                FrameKind::FileProgress,
                *output_seq,
                Bytes::copy_from_slice(&buffer[..count]),
            );
            let mut frame = frame;
            frame.stream_id = request_id;
            send_sink_frame(sink, &frame)
                .await
                .map_err(|_| anyhow!("websocket closed"))?;
            *output_seq = output_seq.wrapping_add(1);
        }
        let mut completed = FileResponse::ok(request_id, "download_complete");
        completed.path = Some(path.to_owned());
        completed.size = Some(bytes_sent);
        send_file_response(sink, &completed, output_seq).await?;
        Ok(())
    }

    async fn start_upload(
        &mut self,
        request_id: u32,
        path: String,
        size: u64,
        overwrite: bool,
    ) -> Result<FileResponse> {
        validate_upload_target(&path)?;
        if size > MAX_FILE_TRANSFER_LEN {
            bail!(
                "file is {size} bytes; this release limits direct transfers to {MAX_FILE_TRANSFER_LEN} bytes"
            );
        }
        if self.uploads.contains_key(&request_id) {
            bail!("request id {request_id} already has an active upload");
        }
        ensure_upload_capacity(self.uploads.len())?;
        if let Some(metadata) = remote_symlink_metadata(&self.sftp, &path).await? {
            if !metadata.file_type().is_file() {
                bail!("remote upload target exists and is not a regular file");
            }
            if !overwrite {
                bail!("remote file already exists");
            }
        }
        let temp_path = make_temp_path(&path, request_id);
        let file = self
            .sftp
            .open_with_flags(
                &temp_path,
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            )
            .await
            .map_err(|error| anyhow!("create temporary upload file: {error}"))?;
        self.uploads.insert(
            request_id,
            UploadTransfer {
                target_path: path.clone(),
                temp_path,
                file,
                expected_size: size,
                received: 0,
                overwrite,
            },
        );
        let mut response = FileResponse::ok(request_id, "upload_ready");
        response.path = Some(path);
        response.size = Some(size);
        Ok(response)
    }

    async fn write_upload_chunk(
        &mut self,
        request_id: u32,
        payload: &[u8],
    ) -> Option<(u64, u64, Option<String>)> {
        let transfer = self.uploads.get_mut(&request_id)?;
        let next_received =
            match plan_upload_chunk(transfer.received, transfer.expected_size, payload.len()) {
                Ok(next_received) => next_received,
                Err(error) => {
                    return Some((
                        transfer.received,
                        transfer.expected_size,
                        Some(error.to_owned()),
                    ));
                }
            };
        let error = match transfer.file.write_all(payload).await {
            Ok(()) => None,
            Err(error) => Some(format!("write upload chunk: {error}")),
        };
        if error.is_none() {
            transfer.received = next_received;
        }
        Some((transfer.received, transfer.expected_size, error))
    }

    async fn finish_upload(&mut self, request_id: u32) -> Result<FileResponse> {
        let Some(mut transfer) = self.uploads.remove(&request_id) else {
            bail!("no upload is active for request id {request_id}");
        };
        if transfer.received != transfer.expected_size {
            let _ = self.sftp.remove_file(&transfer.temp_path).await;
            bail!(
                "upload size mismatch: declared {} bytes, received {} bytes",
                transfer.expected_size,
                transfer.received
            );
        }
        if let Err(error) = transfer.file.flush().await {
            let _ = self.sftp.remove_file(&transfer.temp_path).await;
            bail!("flush upload: {error}");
        }
        if let Err(error) = transfer.file.sync_all().await {
            let _ = self.sftp.remove_file(&transfer.temp_path).await;
            bail!("sync upload: {error}");
        }
        if let Err(error) = transfer.file.shutdown().await {
            let _ = self.sftp.remove_file(&transfer.temp_path).await;
            bail!("close upload: {error}");
        }

        let target_exists = match remote_symlink_metadata(&self.sftp, &transfer.target_path).await {
            Ok(Some(metadata)) => {
                if !metadata.file_type().is_file() {
                    let _ = self.sftp.remove_file(&transfer.temp_path).await;
                    bail!("upload target exists and is not a regular file");
                }
                if !transfer.overwrite {
                    let _ = self.sftp.remove_file(&transfer.temp_path).await;
                    bail!("remote file already exists");
                }
                true
            }
            Ok(None) => false,
            Err(error) => {
                let _ = self.sftp.remove_file(&transfer.temp_path).await;
                return Err(error);
            }
        };

        let backup_path = if target_exists {
            let backup_path = make_backup_path(&transfer.target_path, request_id);
            if let Err(error) = self.sftp.rename(&transfer.target_path, &backup_path).await {
                let _ = self.sftp.remove_file(&transfer.temp_path).await;
                bail!("stage existing upload target: {error}");
            }
            Some(backup_path)
        } else {
            None
        };

        if let Err(error) = self
            .sftp
            .rename(&transfer.temp_path, &transfer.target_path)
            .await
        {
            if let Some(backup_path) = &backup_path {
                if let Err(restore_error) =
                    self.sftp.rename(backup_path, &transfer.target_path).await
                {
                    tracing::error!(
                        backup = %backup_path,
                        target = %transfer.target_path,
                        %restore_error,
                        "upload replacement failed and the previous target could not be restored"
                    );
                }
            }
            let _ = self.sftp.remove_file(&transfer.temp_path).await;
            return Err(anyhow!("rename upload into place: {error}"));
        }
        if let Some(backup_path) = backup_path {
            if let Err(error) = self.sftp.remove_file(&backup_path).await {
                tracing::warn!(
                    path = %backup_path,
                    %error,
                    "upload succeeded but temporary backup cleanup failed"
                );
            }
        }
        let mut response = FileResponse::ok(request_id, "upload_complete");
        response.path = Some(transfer.target_path);
        response.size = Some(transfer.received);
        Ok(response)
    }

    async fn mkdir(&self, path: &str) -> Result<FileResponse> {
        validate_mutable_path(path)?;
        self.sftp
            .create_dir(path)
            .await
            .map_err(|error| anyhow!("create directory {path}: {error}"))?;
        let mut response = FileResponse::ok(0, "mkdir");
        response.path = Some(path.to_owned());
        Ok(response)
    }

    async fn remove(&self, path: &str) -> Result<FileResponse> {
        validate_mutable_path(path)?;
        let metadata = self
            .sftp
            .symlink_metadata(path)
            .await
            .map_err(|error| anyhow!("stat {path}: {error}"))?;
        if metadata.file_type().is_dir() {
            self.sftp
                .remove_dir(path)
                .await
                .map_err(|error| anyhow!("remove directory {path}: {error}"))?;
        } else {
            self.sftp
                .remove_file(path)
                .await
                .map_err(|error| anyhow!("remove file {path}: {error}"))?;
        }
        let mut response = FileResponse::ok(0, "remove");
        response.path = Some(path.to_owned());
        Ok(response)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<FileResponse> {
        validate_mutable_path(from)?;
        validate_mutable_path(to)?;
        if from == to {
            let mut response = FileResponse::ok(0, "rename");
            response.path = Some(to.to_owned());
            return Ok(response);
        }
        if remote_symlink_metadata(&self.sftp, to).await?.is_some() {
            bail!("rename destination already exists: {to}");
        }
        self.sftp
            .rename(from, to)
            .await
            .map_err(|error| anyhow!("rename {from} to {to}: {error}"))?;
        let mut response = FileResponse::ok(0, "rename");
        response.path = Some(to.to_owned());
        Ok(response)
    }

    async fn cancel(&mut self, request_id: u32) -> Result<FileResponse> {
        self.drop_upload(request_id).await;
        Ok(FileResponse::ok(request_id, "cancel"))
    }

    async fn drop_upload(&mut self, request_id: u32) {
        // Keep the upload registered until its temporary file is removed, so a
        // cancellation mid-cleanup can be retried by a later cleanup pass.
        let Some(transfer) = self.uploads.get_mut(&request_id) else {
            return;
        };
        let temp_path = transfer.temp_path.clone();
        let _ = transfer.file.shutdown().await;
        let _ = self.sftp.remove_file(&temp_path).await;
        self.uploads.remove(&request_id);
    }
}

async fn send_file_response<S>(
    sink: &mut S,
    response: &FileResponse,
    output_seq: &mut u32,
) -> Result<()>
where
    S: Sink<Message, Error = axum::Error> + Unpin,
{
    let frame = Frame::control(FrameKind::FileCommand, *output_seq, response)
        .map_err(|error| anyhow!("encode file response: {error}"))?;
    send_sink_frame(sink, &frame)
        .await
        .map_err(|_| anyhow!("websocket closed"))?;
    *output_seq = output_seq.wrapping_add(1);
    Ok(())
}

fn validate_path(path: &str) -> Result<()> {
    if path.is_empty() {
        bail!("path must not be empty");
    }
    if path.len() > 4096 || path.contains('\0') {
        bail!("path is invalid or too long");
    }
    Ok(())
}

fn validate_mutable_path(path: &str) -> Result<()> {
    validate_path(path)?;
    let trimmed = path.trim_end_matches('/');
    let final_component = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || final_component == "."
        || final_component == ".."
        || path.split('/').any(|component| component == "..")
    {
        bail!("refusing to mutate the root or parent directory");
    }
    Ok(())
}

fn validate_upload_target(path: &str) -> Result<()> {
    validate_mutable_path(path)?;
    if path.ends_with('/') {
        bail!("upload target must be a file path, not a directory");
    }
    Ok(())
}

fn make_temp_path(path: &str, request_id: u32) -> String {
    make_sidecar_path(
        path,
        &format!("part-{request_id}-{}", Uuid::new_v4().simple()),
    )
}

fn make_backup_path(path: &str, request_id: u32) -> String {
    make_sidecar_path(
        path,
        &format!("backup-{request_id}-{}", Uuid::new_v4().simple()),
    )
}

fn make_sidecar_path(path: &str, suffix: &str) -> String {
    let marker = format!("ai-crt-{suffix}");
    match path.rsplit_once('/') {
        Some(("", _)) => format!("/.{marker}"),
        Some((directory, _)) => format!("{directory}/.{marker}"),
        None => format!(".{marker}"),
    }
}

fn plan_upload_chunk(
    received: u64,
    expected_size: u64,
    payload_len: usize,
) -> std::result::Result<u64, &'static str> {
    if payload_len > FILE_CHUNK_SIZE {
        return Err("upload chunk exceeds the 65536-byte protocol limit");
    }
    let next_received = received
        .checked_add(payload_len as u64)
        .ok_or("upload byte count overflow")?;
    if next_received > expected_size {
        return Err("upload exceeded the declared file size");
    }
    Ok(next_received)
}

fn ensure_upload_capacity(active_uploads: usize) -> Result<()> {
    if active_uploads >= MAX_ACTIVE_UPLOADS {
        bail!("at most {MAX_ACTIVE_UPLOADS} uploads may be active in one session");
    }
    Ok(())
}

async fn remote_symlink_metadata(
    sftp: &SftpSession,
    path: &str,
) -> Result<Option<russh_sftp::client::fs::Metadata>> {
    match sftp.symlink_metadata(path).await {
        Ok(metadata) => Ok(Some(metadata)),
        Err(russh_sftp::client::error::Error::Status(status))
            if status.status_code == StatusCode::NoSuchFile =>
        {
            Ok(None)
        }
        Err(error) => Err(anyhow!("stat {path}: {error}")),
    }
}

fn push_listing_entry(
    entries: &mut Vec<FileEntry>,
    estimated_bytes: &mut usize,
    entry: FileEntry,
) -> Result<()> {
    if entries.len() >= MAX_DIRECTORY_ENTRIES {
        bail!("directory contains more than {MAX_DIRECTORY_ENTRIES} entries");
    }
    let entry_bytes = entry.name.len() + entry.path.len() + 160;
    let next = estimated_bytes.saturating_add(entry_bytes);
    if next > MAX_DIRECTORY_RESPONSE_BYTES {
        bail!(
            "directory listing exceeds the {MAX_DIRECTORY_RESPONSE_BYTES}-byte response limit; open a narrower directory"
        );
    }
    *estimated_bytes = next;
    entries.push(entry);
    Ok(())
}

fn join_remote_path(parent: &str, name: &str) -> String {
    let mut path = parent.to_owned();
    let has_separator = path.is_empty() || path.ends_with('/');
    if !has_separator {
        path.push('/');
    }
    path.push_str(name);
    path
}

async fn collect_directory_raw(
    raw: &RawSftpSession,
    path: &str,
    entries: &mut Vec<FileEntry>,
    estimated_bytes: &mut usize,
) -> Result<()> {
    let handle = raw
        .opendir(path)
        .await
        .map_err(|error| anyhow!("list {path}: {error}"))?
        .handle;
    let result = async {
        loop {
            match raw.readdir(handle.clone()).await {
                Ok(name) => {
                    for file in name.files {
                        let kind = match file.attrs.file_type() {
                            FileType::Dir => FileKind::Directory,
                            FileType::File => FileKind::File,
                            FileType::Symlink => FileKind::Symlink,
                            FileType::Other => FileKind::Other,
                        };
                        let modified_unix = file
                            .attrs
                            .modified()
                            .ok()
                            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                            .map(|duration| duration.as_secs());
                        let entry = FileEntry {
                            path: join_remote_path(path, &file.filename),
                            name: file.filename,
                            kind,
                            size: file.attrs.len(),
                            permissions: file.attrs.permissions().to_string(),
                            modified_unix,
                        };
                        push_listing_entry(entries, estimated_bytes, entry)?;
                    }
                }
                Err(russh_sftp::client::error::Error::Status(status))
                    if status.status_code == StatusCode::Eof =>
                {
                    break;
                }
                Err(error) => return Err(anyhow!("list {path}: {error}")),
            }
        }
        Ok(())
    }
    .await;
    let _ = raw.close(handle).await;
    result
}

fn kind_rank(kind: FileKind) -> u8 {
    match kind {
        FileKind::Directory => 0,
        FileKind::File => 1,
        FileKind::Symlink => 2,
        FileKind::Other => 3,
    }
}

pub(crate) async fn send_file_error<S>(
    sink: &mut S,
    request_id: u32,
    message: &str,
    output_seq: &mut u32,
) where
    S: Sink<Message, Error = axum::Error> + Unpin,
{
    let _ = send_file_response(
        sink,
        &FileResponse::error(request_id, "bad_file_command", message),
        output_seq,
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_validation_rejects_empty_null_and_oversized_values() {
        assert!(validate_path("").is_err());
        assert!(validate_path("bad\0path").is_err());
        assert!(validate_path(&"a".repeat(4097)).is_err());
        assert!(validate_path("/tmp/file").is_ok());
    }

    #[test]
    fn mutable_paths_reject_root_dot_and_parent_components() {
        for path in [
            "/", ".", "..", "/tmp/.", "/tmp/..", "a/../b", "a/b/.", "a/b/..",
        ] {
            assert!(
                validate_mutable_path(path).is_err(),
                "{path} should be rejected"
            );
        }
        assert!(validate_mutable_path("/tmp/file").is_ok());
        assert!(validate_mutable_path("relative/file").is_ok());
    }

    #[test]
    fn upload_target_rejects_directory_paths() {
        assert!(validate_upload_target("/tmp/directory/").is_err());
        assert!(validate_upload_target("/tmp/file").is_ok());
        assert!(validate_upload_target("file").is_ok());
    }

    #[test]
    fn sidecar_paths_stay_in_the_target_directory() {
        assert!(make_temp_path("file.txt", 7).starts_with(".ai-crt-part-7-"));
        assert!(make_temp_path("/file.txt", 7).starts_with("/.ai-crt-part-7-"));
        assert!(make_temp_path("/tmp/file.txt", 7).starts_with("/tmp/.ai-crt-part-7-"));
        assert!(make_backup_path("/tmp/file.txt", 8).starts_with("/tmp/.ai-crt-backup-8-"));
        assert!(!make_temp_path("/tmp/file.txt", 7).contains("file.txt"));
    }

    #[test]
    fn upload_chunk_plan_enforces_chunk_and_declared_size_limits() {
        assert_eq!(plan_upload_chunk(0, 10, 10), Ok(10));
        assert_eq!(
            plan_upload_chunk(0, FILE_CHUNK_SIZE as u64, FILE_CHUNK_SIZE),
            Ok(FILE_CHUNK_SIZE as u64)
        );
        assert!(plan_upload_chunk(0, 1, 2).is_err());
        assert!(plan_upload_chunk(0, u64::MAX, FILE_CHUNK_SIZE + 1).is_err());
        assert!(plan_upload_chunk(u64::MAX, u64::MAX, 1).is_err());
    }

    #[test]
    fn active_upload_capacity_is_bounded() {
        assert!(ensure_upload_capacity(0).is_ok());
        assert!(ensure_upload_capacity(MAX_ACTIVE_UPLOADS - 1).is_ok());
        assert!(ensure_upload_capacity(MAX_ACTIVE_UPLOADS).is_err());
    }

    #[test]
    fn directory_sort_places_directories_first() {
        assert!(kind_rank(FileKind::Directory) < kind_rank(FileKind::File));
        assert!(kind_rank(FileKind::File) < kind_rank(FileKind::Symlink));
        assert!(kind_rank(FileKind::Symlink) < kind_rank(FileKind::Other));
    }
}
