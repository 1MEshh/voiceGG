//! IPC Server for VoiceGG daemon.

use crate::error::{IpcError, Result};
use crate::protocol::{IpcRequest, IpcResponse};
use futures_util::{SinkExt, StreamExt};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Semaphore;
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

/// Maximum accepted inbound request line length (64 KiB).
const MAX_INBOUND_LINE_BYTES: usize = 64 * 1024;
/// Maximum outbound serialized response line length (512 KiB).
const MAX_OUTBOUND_LINE_BYTES: usize = 512 * 1024;
/// Maximum simultaneous IPC client connections.
const MAX_CONCURRENT_CLIENTS: usize = 32;
/// Per-connection idle read timeout.
const IDLE_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Per-message write timeout.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Handler trait for processing incoming requests from clients.
pub trait RequestHandler: Send + Sync + 'static {
    /// Handles an incoming request and returns a response.
    fn handle_request(&self, req: IpcRequest) -> IpcResponse;
}

impl<F> RequestHandler for F
where
    F: Fn(IpcRequest) -> IpcResponse + Send + Sync + 'static,
{
    fn handle_request(&self, req: IpcRequest) -> IpcResponse {
        self(req)
    }
}

/// Validates and creates (with `0700`) a socket parent directory, guaranteeing it is
/// a real non-symlink directory owned by the current UID.
fn ensure_secure_parent_dir(parent: &Path, expected_uid: u32) -> Result<()> {
    // Reuse crate::secure_runtime_dir() whenever binding inside the standard runtime dir
    if let Ok(runtime_dir) = crate::secure_runtime_dir() {
        if parent == runtime_dir {
            return Ok(());
        }
    }

    if !parent.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(parent)?;
    }

    let meta = fs::symlink_metadata(parent)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(IpcError::ServerError(format!(
            "Socket parent {:?} is not a real directory",
            parent
        )));
    }
    if meta.uid() != expected_uid {
        return Err(IpcError::ServerError(format!(
            "Socket parent {:?} owned by UID {}, expected {}",
            parent,
            meta.uid(),
            expected_uid
        )));
    }
    if (meta.mode() & 0o077) != 0 {
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Unix domain socket server running inside the daemon.
pub struct IpcServer {
    socket_path: PathBuf,
    listener: UnixListener,
}

impl IpcServer {
    /// Binds the server to the default verified per-UID runtime directory socket (`daemon.sock`).
    pub fn bind_default() -> Result<Self> {
        let runtime_dir = crate::secure_runtime_dir()?;
        Self::bind(runtime_dir.join("daemon.sock"))
    }

    /// Binds the server to the given socket path, verifying directory ownership (`0700`),
    /// socket-only stale cleanup, and enforcing `0600` permissions on the bound socket.
    pub fn bind<P: AsRef<Path>>(socket_path: P) -> Result<Self> {
        let path = socket_path.as_ref().to_path_buf();
        let expected_uid = crate::current_process_uid()?;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                ensure_secure_parent_dir(parent, expected_uid)?;
            }
        }

        // Verify any pre-existing path is strictly a stale Unix domain socket (never a symlink or regular file)
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
                return Err(IpcError::ServerError(format!(
                    "Refusing to overwrite non-socket path at {:?}",
                    path
                )));
            }
            if std::os::unix::net::UnixStream::connect(&path).is_ok() {
                return Err(IpcError::ServerError(
                    "Another voicegg-daemon instance is already running on this socket".into(),
                ));
            }
            fs::remove_file(&path)?;
        }

        let listener = UnixListener::bind(&path)?;

        // Enforce 0600 on the bound Unix domain socket
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;

        Ok(Self {
            socket_path: path,
            listener,
        })
    }

    /// Runs the request acceptance loop with bounded concurrency (`MAX_CONCURRENT_CLIENTS`).
    pub async fn run<H: RequestHandler>(self, handler: Arc<H>) -> Result<()> {
        let client_limiter = Arc::new(Semaphore::new(MAX_CONCURRENT_CLIENTS));

        loop {
            match self.listener.accept().await {
                Ok((stream, _addr)) => {
                    let permit = match Arc::clone(&client_limiter).try_acquire_owned() {
                        Ok(p) => p,
                        Err(_) => {
                            tracing::warn!(
                                "IPC server reached maximum concurrent clients ({}); rejecting connection",
                                MAX_CONCURRENT_CLIENTS
                            );
                            drop(stream);
                            continue;
                        }
                    };
                    let handler_clone = Arc::clone(&handler);
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(e) = Self::handle_connection(stream, handler_clone).await {
                            tracing::debug!("IPC client connection closed: {}", e);
                        }
                    });
                }
                Err(e) => {
                    tracing::error!("IPC accept error: {}", e);
                }
            }
        }
    }

    async fn handle_connection<H: RequestHandler>(
        stream: UnixStream,
        handler: Arc<H>,
    ) -> Result<()> {
        let peer_cred = stream.peer_cred().map_err(IpcError::Io)?;
        let peer_uid = peer_cred.uid();
        let expected_uid = crate::current_process_uid().map_err(IpcError::Io)?;
        if peer_uid != expected_uid {
            tracing::warn!("Unauthorized IPC client: UID {peer_uid} != expected {expected_uid}");
            return Err(IpcError::ServerError(format!(
                "Unauthorized client UID: {peer_uid}"
            )));
        }

        let (read_half, write_half) = stream.into_split();
        let mut reader = FramedRead::new(
            read_half,
            LinesCodec::new_with_max_length(MAX_INBOUND_LINE_BYTES),
        );
        let mut writer = FramedWrite::new(
            write_half,
            LinesCodec::new_with_max_length(MAX_OUTBOUND_LINE_BYTES),
        );

        loop {
            let line = match tokio::time::timeout(IDLE_READ_TIMEOUT, reader.next()).await {
                Ok(Some(res)) => res.map_err(|e| IpcError::Protocol(e.to_string()))?,
                Ok(None) => break,
                Err(_) => {
                    tracing::debug!("IPC client idle timeout ({:?}); closing", IDLE_READ_TIMEOUT);
                    break;
                }
            };

            let req: IpcRequest = match serde_json::from_str(&line) {
                Ok(r) => r,
                Err(e) => {
                    let err_resp = IpcResponse::Error(format!("Malformed request JSON: {e}"));
                    let serialized = serde_json::to_string(&err_resp)?;
                    Self::send_with_timeout(&mut writer, serialized).await?;
                    continue;
                }
            };

            // Dispatch synchronous handler onto Tokio's blocking thread pool so pactl/PipeWire I/O
            // never stalls async reactor worker threads.
            let handler_for_blocking = Arc::clone(&handler);
            let resp = tokio::task::spawn_blocking(move || handler_for_blocking.handle_request(req))
                .await
                .map_err(|e| IpcError::ServerError(format!("IPC handler task failed: {e}")))?;

            let serialized = serde_json::to_string(&resp)?;
            if serialized.len() > MAX_OUTBOUND_LINE_BYTES {
                let err_resp = IpcResponse::Error(format!(
                    "Serialized IPC response exceeded limit ({} > {} bytes)",
                    serialized.len(),
                    MAX_OUTBOUND_LINE_BYTES
                ));
                let fallback = serde_json::to_string(&err_resp)?;
                Self::send_with_timeout(&mut writer, fallback).await?;
                continue;
            }
            Self::send_with_timeout(&mut writer, serialized).await?;
        }

        Ok(())
    }

    async fn send_with_timeout(
        writer: &mut FramedWrite<tokio::net::unix::OwnedWriteHalf, LinesCodec>,
        payload: String,
    ) -> Result<()> {
        tokio::time::timeout(WRITE_TIMEOUT, writer.send(payload))
            .await
            .map_err(|_| {
                IpcError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "IPC response write timed out",
                ))
            })?
            .map_err(|err| IpcError::Io(std::io::Error::new(std::io::ErrorKind::BrokenPipe, err)))
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        if let Ok(meta) = fs::symlink_metadata(&self.socket_path) {
            if !meta.file_type().is_symlink() && meta.file_type().is_socket() {
                let _ = fs::remove_file(&self.socket_path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bind_rejects_regular_file_and_symlink_at_socket_path() {
        let temp_dir = std::env::temp_dir().join(format!(
            "voicegg_ipc_bind_guard_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let regular = temp_dir.join("not_a_socket.sock");
        fs::write(&regular, "important data").unwrap();
        assert!(IpcServer::bind(&regular).is_err());
        assert_eq!(fs::read_to_string(&regular).unwrap(), "important data");

        let link = temp_dir.join("symlink.sock");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(IpcServer::bind(&link).is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
