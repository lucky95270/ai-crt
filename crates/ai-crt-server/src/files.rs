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
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileType, OpenFlags};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::ws::send_sink_frame;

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
    uploads: HashMap<u32, UploadTransfer>,
}

impl FileSession {
    pub(crate) fn new(sftp: SftpSession) -> Self {
        Self {
            sftp,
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
                self.drop_upload(request_id).await;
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
        let directory = self
            .sftp
            .read_dir(path)
            .await
            .map_err(|error| anyhow!("list {path}: {error}"))?;
        for entry in directory {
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
        loop {
            let count = file
                .read(&mut buffer)
                .await
                .map_err(|error| anyhow!("read {path}: {error}"))?;
            if count == 0 {
                break;
            }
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
        completed.size = Some(size);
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
        validate_path(&path)?;
        if size > MAX_FILE_TRANSFER_LEN {
            bail!(
                "file is {size} bytes; this release limits direct transfers to {MAX_FILE_TRANSFER_LEN} bytes"
            );
        }
        if self.uploads.contains_key(&request_id) {
            bail!("request id {request_id} already has an active upload");
        }
        if !overwrite && self.sftp.metadata(&path).await.is_ok() {
            bail!("remote file already exists");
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
        let error = match transfer.file.write_all(payload).await {
            Ok(()) => None,
            Err(error) => Some(format!("write upload chunk: {error}")),
        };
        if error.is_none() {
            transfer.received = transfer.received.saturating_add(payload.len() as u64);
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

        if let Err(error) = self
            .sftp
            .rename(&transfer.temp_path, &transfer.target_path)
            .await
        {
            if !transfer.overwrite {
                let _ = self.sftp.remove_file(&transfer.temp_path).await;
                return Err(anyhow!("rename upload into place: {error}"));
            }
            let _ = self.sftp.remove_file(&transfer.target_path).await;
            if let Err(rename_error) = self
                .sftp
                .rename(&transfer.temp_path, &transfer.target_path)
                .await
            {
                let _ = self.sftp.remove_file(&transfer.temp_path).await;
                return Err(anyhow!(
                    "rename upload into place after replacement: {rename_error}"
                ));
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
        if let Some(mut transfer) = self.uploads.remove(&request_id) {
            let _ = transfer.file.shutdown().await;
            let _ = self.sftp.remove_file(&transfer.temp_path).await;
        }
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
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || path.split('/').any(|component| component == "..")
    {
        bail!("refusing to mutate the root or parent directory");
    }
    Ok(())
}

fn make_temp_path(path: &str, request_id: u32) -> String {
    let marker = format!("ai-crt-{request_id}-{}", Uuid::new_v4().simple());
    match path.rsplit_once('/') {
        Some((directory, name)) => format!("{directory}/.{name}.{marker}.part"),
        None => format!(".{path}.{marker}.part"),
    }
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
