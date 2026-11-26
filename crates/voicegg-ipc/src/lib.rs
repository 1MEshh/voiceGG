#![forbid(unsafe_code)]

//! Inter-Process Communication (IPC) library for VoiceGG.
//!
//! Provides a secure, local-only Unix domain socket server and client
//! for communication between `voicegg-daemon`, `voicegg-cli`, and the GUI.

pub mod client;
pub mod error;
pub mod protocol;
pub mod server;

pub use client::IpcClient;
pub use error::{IpcError, Result};
pub use protocol::{ChannelMeter, IpcEvent, IpcRequest, IpcResponse, RequestConfig, SystemStatus};
pub use server::{IpcServer, RequestHandler};

use std::path::PathBuf;

/// Securely retrieves the current process effective UID without unsafe code.
pub fn current_process_uid() -> std::io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    if let Ok(meta) = std::fs::metadata("/proc/self") {
        return Ok(meta.uid());
    }
    if let Ok(content) = std::fs::read_to_string("/proc/self/status") {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                let mut parts = rest.split_whitespace();
                if let Some(uid_str) = parts.next() {
                    if let Ok(uid) = uid_str.parse::<u32>() {
                        return Ok(uid);
                    }
                }
            }
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "Unable to determine current process UID",
    ))
}

/// Resolves and securely creates/verifies the per-UID runtime directory (0700, non-symlink, owned by current UID).
/// Never falls back to a shared world-writable `/tmp/voicegg` path.
pub fn secure_runtime_dir() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let uid = current_process_uid()?;
    let dir = if let Some(runtime_dir) = dirs::runtime_dir() {
        runtime_dir.join("voicegg")
    } else {
        PathBuf::from(format!("/tmp/voicegg-{uid}"))
    };

    if !dir.exists() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(&dir)?;
    }

    let meta = std::fs::symlink_metadata(&dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("Runtime directory {:?} is not a real directory", dir),
        ));
    }
    if meta.uid() != uid {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "Runtime directory {:?} owned by UID {}, expected {}",
                dir,
                meta.uid(),
                uid
            ),
        ));
    }
    if (meta.mode() & 0o077) != 0 {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }

    Ok(dir)
}

/// Computes the default Unix domain socket path in `$XDG_RUNTIME_DIR/voicegg/daemon.sock`
/// (falling back to a per-UID `/tmp/voicegg-<uid>/daemon.sock`).
#[must_use]
pub fn default_socket_path() -> PathBuf {
    if let Ok(dir) = secure_runtime_dir() {
        dir.join("daemon.sock")
    } else if let Some(runtime_dir) = dirs::runtime_dir() {
        runtime_dir.join("voicegg").join("daemon.sock")
    } else {
        let uid = current_process_uid().unwrap_or(0);
        PathBuf::from(format!("/tmp/voicegg-{uid}")).join("daemon.sock")
    }
}

/// Computes the GUI single-instance Unix domain socket path inside the verified per-UID runtime dir.
#[must_use]
pub fn gui_socket_path() -> PathBuf {
    if let Ok(dir) = secure_runtime_dir() {
        dir.join("gui.sock")
    } else if let Some(runtime_dir) = dirs::runtime_dir() {
        runtime_dir.join("voicegg").join("gui.sock")
    } else {
        let uid = current_process_uid().unwrap_or(0);
        PathBuf::from(format!("/tmp/voicegg-{uid}")).join("gui.sock")
    }
}
