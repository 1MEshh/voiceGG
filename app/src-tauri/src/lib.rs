#![forbid(unsafe_code)]

//! Tauri 2 backend bridge connecting the GUI to voicegg-daemon via Unix socket IPC.

use std::collections::HashMap;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{Emitter, Manager, State};
use tokio::sync::Mutex;
use tokio::time::sleep;
use voicegg_core::{ChannelId, PluginCapabilities, Preset, VoiceggConfig};
use voicegg_ipc::{ChannelMeter, IpcClient, IpcRequest, IpcResponse, SystemStatus};
use voicegg_pw::AudioDevice;

struct IpcState {
    client: Mutex<Option<IpcClient>>,
    shutting_down: AtomicBool,
    close_to_tray: AtomicBool,
    tray_available: AtomicBool,
}

impl Default for IpcState {
    fn default() -> Self {
        let initial_close_to_tray = VoiceggConfig::load().close_to_tray;
        Self {
            client: Mutex::new(None),
            shutting_down: AtomicBool::new(false),
            close_to_tray: AtomicBool::new(initial_close_to_tray),
            tray_available: AtomicBool::new(true),
        }
    }
}

fn resolve_daemon_binary() -> PathBuf {
    if let Some(sibling) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("voicegg-daemon")))
    {
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from("voicegg-daemon")
}

impl IpcState {
    async fn send_request(&self, req: IpcRequest) -> Result<IpcResponse, String> {
        // Immediate guard against sending requests (or spawning daemon) during shutdown
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err("Application is shutting down".into());
        }

        let mut lock = self.client.lock().await;

        if self.shutting_down.load(Ordering::SeqCst) {
            return Err("Application is shutting down".into());
        }

        if lock.is_none() {
            match IpcClient::connect_default().await {
                Ok(mut c) => {
                    let pid = std::process::id();
                    let _ = c.request(IpcRequest::RegisterClientPid { pid }).await;
                    *lock = Some(c);
                }
                Err(_) => {
                    if self.shutting_down.load(Ordering::SeqCst) {
                        return Err("Application is shutting down".into());
                    }

                    // Attempt to start the daemon if not running, preferring sibling binary with detached stdio
                    let daemon_bin = resolve_daemon_binary();
                    let _ = Command::new(&daemon_bin)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                    sleep(Duration::from_millis(400)).await;

                    if self.shutting_down.load(Ordering::SeqCst) {
                        return Err("Application is shutting down".into());
                    }

                    match IpcClient::connect_default().await {
                        Ok(mut c) => {
                            let pid = std::process::id();
                            let _ = c.request(IpcRequest::RegisterClientPid { pid }).await;
                            *lock = Some(c);
                        }
                        Err(e) => {
                            return Err(format!(
                                "Could not connect to voicegg-daemon: {e}. Is PipeWire running?"
                            ));
                        }
                    }
                }
            }
        }

        if let Some(ref mut client) = *lock {
            match client.request(req.clone()).await {
                Ok(res) => Ok(res),
                Err(_) => {
                    if self.shutting_down.load(Ordering::SeqCst) {
                        return Err("Application is shutting down".into());
                    }
                    // Reconnect attempt on broken pipe
                    *lock = None;
                    if let Ok(mut c) = IpcClient::connect_default().await {
                        let pid = std::process::id();
                        let _ = c.request(IpcRequest::RegisterClientPid { pid }).await;
                        let res = c.request(req).await.map_err(|e| e.to_string())?;
                        *lock = Some(c);
                        Ok(res)
                    } else {
                        Err("Daemon disconnected".to_string())
                    }
                }
            }
        } else {
            Err("Failed to initialize IPC connection".to_string())
        }
    }
}

#[tauri::command]
async fn get_status(state: State<'_, IpcState>) -> Result<SystemStatus, String> {
    match state.send_request(IpcRequest::GetStatus).await? {
        IpcResponse::Status(status) => Ok(*status),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response type from daemon".into()),
    }
}

#[tauri::command]
async fn set_volume(channel: String, volume: u8, state: State<'_, IpcState>) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SetVolume {
            channel: ch,
            volume,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_mute(channel: String, muted: bool, state: State<'_, IpcState>) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SetMute { channel: ch, muted })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_chatmix(value: i8, state: State<'_, IpcState>) -> Result<(), String> {
    match state.send_request(IpcRequest::SetChatMix { value }).await? {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_preset(
    channel: String,
    preset_id: String,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    let custom_preset =
        if let Ok(IpcResponse::Status(status)) = state.send_request(IpcRequest::GetStatus).await {
            status.config.custom_presets.get(&preset_id).cloned()
        } else {
            None
        };
    let preset = custom_preset
        .or_else(|| Preset::get_preset_by_id(&preset_id))
        .ok_or_else(|| format!("Preset '{preset_id}' not found"))?;

    match state
        .send_request(IpcRequest::SetPreset {
            channel: ch,
            preset,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn route_app(
    binary_name: String,
    target_channel: String,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&target_channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::RouteApp {
            binary_name,
            target_channel: ch,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn get_devices(state: State<'_, IpcState>) -> Result<Vec<AudioDevice>, String> {
    match state.send_request(IpcRequest::GetDevices).await? {
        IpcResponse::Devices(devices) => Ok(devices),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
fn get_builtin_presets() -> Vec<Preset> {
    Preset::builtin_presets()
}

#[tauri::command]
async fn set_audio_device(
    device_type: String,
    device_name: String,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let dt = match device_type.to_lowercase().as_str() {
        "sink" => voicegg_pw::DeviceType::Sink,
        "source" => voicegg_pw::DeviceType::Source,
        _ => return Err(format!("Invalid device type: {device_type}")),
    };

    match state
        .send_request(IpcRequest::SetDevice {
            device_type: dt,
            device_name,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn panic_reset(state: State<'_, IpcState>) -> Result<(), String> {
    match state.send_request(IpcRequest::PanicReset).await? {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_mic_monitor(
    enabled: bool,
    volume: u8,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetMicMonitor { enabled, volume })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn get_capabilities(state: State<'_, IpcState>) -> Result<PluginCapabilities, String> {
    match state.send_request(IpcRequest::GetCapabilities).await? {
        IpcResponse::Capabilities(caps) => Ok(caps),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn get_meters(
    state: State<'_, IpcState>,
) -> Result<HashMap<ChannelId, ChannelMeter>, String> {
    match state.send_request(IpcRequest::GetMeters).await? {
        IpcResponse::Meters(meters) => Ok(meters),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn save_preset(
    channel: String,
    preset: Preset,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SetPreset {
            channel: ch,
            preset,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_language(language: String, state: State<'_, IpcState>) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetLanguage { language })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_app_volume(
    binary_name: String,
    volume: u8,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetAppVolume {
            binary_name,
            volume,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_streamer_mode(enabled: bool, state: State<'_, IpcState>) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetStreamerMode { enabled })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_personal_mix(
    channel: String,
    enabled: bool,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SetPersonalMix {
            channel: ch,
            enabled,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_stream_mix(
    channel: String,
    enabled: bool,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SetStreamMix {
            channel: ch,
            enabled,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn toggle_favorite_preset(
    channel: String,
    preset_id: String,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::ToggleFavoritePreset {
            channel: ch,
            preset_id,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_channel_color(
    channel: String,
    hex: String,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SetChannelColor { channel: ch, hex })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn save_custom_preset(
    channel: String,
    preset: Preset,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::SaveCustomPreset {
            channel: ch,
            preset,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn delete_custom_preset(preset_id: String, state: State<'_, IpcState>) -> Result<(), String> {
    match state
        .send_request(IpcRequest::DeleteCustomPreset { preset_id })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_quantum(quantum: u32, state: State<'_, IpcState>) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetQuantum { quantum })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_auto_game_detection(enabled: bool, state: State<'_, IpcState>) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetAutoGameDetection { enabled })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_close_to_tray(enabled: bool, state: State<'_, IpcState>) -> Result<(), String> {
    let effective = enabled && state.tray_available.load(Ordering::SeqCst);
    state.close_to_tray.store(effective, Ordering::SeqCst);
    match state
        .send_request(IpcRequest::SetCloseToTray { enabled })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn set_app_mute(
    binary_name: String,
    muted: bool,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    match state
        .send_request(IpcRequest::SetAppMute { binary_name, muted })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn reset_preset(
    channel: String,
    preset_id: String,
    state: State<'_, IpcState>,
) -> Result<(), String> {
    let ch = ChannelId::from_str(&channel).map_err(|e| e.to_string())?;
    match state
        .send_request(IpcRequest::ResetPreset {
            channel: ch,
            preset_id,
        })
        .await?
    {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn start_mic_test_record(state: State<'_, IpcState>) -> Result<(), String> {
    match state.send_request(IpcRequest::StartMicTestRecord).await? {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn stop_mic_test(state: State<'_, IpcState>) -> Result<(), String> {
    match state.send_request(IpcRequest::StopMicTest).await? {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

#[tauri::command]
async fn play_mic_test_loop(state: State<'_, IpcState>) -> Result<(), String> {
    match state.send_request(IpcRequest::PlayMicTestLoop).await? {
        IpcResponse::Success => Ok(()),
        IpcResponse::Error(e) => Err(e),
        _ => Err("Unexpected response from daemon".into()),
    }
}

fn kill_voicegg_daemon_processes() {
    let Ok(my_uid) = voicegg_ipc::current_process_uid() else {
        return;
    };
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let pid_str = file_name.to_string_lossy();
            if !pid_str.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let proc_path = entry.path();
            let Ok(meta) = std::fs::metadata(&proc_path) else {
                continue;
            };
            if meta.uid() != my_uid {
                continue;
            }
            let comm_path = proc_path.join("comm");
            if let Ok(comm) = std::fs::read_to_string(&comm_path) {
                if comm.trim() == "voicegg-daemon" {
                    let _ = Command::new("kill").args(["-9", &pid_str]).status();
                }
            }
        }
    }
}

/// Removes a stale `gui.sock` ONLY after verifying via `symlink_metadata` that it is
/// a real Unix domain socket (never a symlink or regular file) owned by the current UID.
/// Returns `true` if the path does not exist or was safely removed.
fn remove_stale_gui_socket(path: &Path, expected_uid: u32) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_socket() && meta.uid() == expected_uid {
                std::fs::remove_file(path).is_ok()
            } else {
                eprintln!(
                    "[voicegg-gui] Refusing to unlink unexpected path at {:?}",
                    path
                );
                false
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

fn ensure_single_instance_or_focus() -> bool {
    let Ok(expected_uid) = voicegg_ipc::current_process_uid() else {
        return true;
    };
    if let Err(e) = voicegg_ipc::secure_runtime_dir() {
        eprintln!("[voicegg-gui] Runtime directory verification failed: {e}");
        return true;
    }

    let socket_path = voicegg_ipc::gui_socket_path();
    let meta = match std::fs::symlink_metadata(&socket_path) {
        Ok(m) => m,
        Err(_) => return true,
    };

    if !meta.file_type().is_socket() || meta.uid() != expected_uid {
        eprintln!(
            "[voicegg-gui] Ignoring untrusted non-socket or foreign path at {:?}",
            socket_path
        );
        return true;
    }

    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    else {
        return true;
    };

    rt.block_on(async {
        match tokio::time::timeout(
            Duration::from_millis(500),
            tokio::net::UnixStream::connect(&socket_path),
        )
        .await
        {
            Ok(Ok(mut stream)) => {
                let peer_uid = match stream.peer_cred() {
                    Ok(cred) => cred.uid(),
                    Err(_) => return false,
                };
                if peer_uid != expected_uid {
                    eprintln!(
                        "[voicegg-gui] Refusing to signal gui.sock owned by UID {} (expected {})",
                        peer_uid, expected_uid
                    );
                    return false;
                }
                use tokio::io::AsyncWriteExt;
                let _ = tokio::time::timeout(Duration::from_millis(250), async {
                    let _ = stream.write_all(b"FOCUS\n").await;
                    let _ = stream.flush().await;
                })
                .await;
                false
            }
            _ => {
                let _ = remove_stale_gui_socket(&socket_path, expected_uid);
                true
            }
        }
    })
}

async fn perform_full_shutdown(app: &tauri::AppHandle) {
    let state = app.state::<IpcState>();

    // 1. Atomic re-entrancy guard: gate all requests and prevent duplicate shutdown sequences
    if state.shutting_down.swap(true, Ordering::SeqCst) {
        return;
    }

    // 2. Request graceful daemon shutdown with a 3000ms budget so PipeWire/WirePlumber
    //    ordered teardown migrates Chrome/app streams safely and sends CLEAN to janitor-watch.
    let clean_shutdown = matches!(
        tokio::time::timeout(Duration::from_millis(3000), async {
            let mut client = IpcClient::connect_default().await?;
            client
                .request_with_timeout(IpcRequest::Shutdown, Duration::from_millis(3000))
                .await
        })
        .await,
        Ok(Ok(IpcResponse::Success))
    );

    // 3. ONLY IF graceful IPC shutdown failed or timed out: run fallback teardown off the async runtime
    if !clean_shutdown {
        let _ = tokio::task::spawn_blocking(|| {
            let _ = Command::new("systemctl")
                .args(["--user", "stop", "voicegg-daemon.service"])
                .status();
            kill_voicegg_daemon_processes();
            voicegg_pw::GraphManager::cleanup_stale_modules();
        })
        .await;
    }

    // 4. Safely remove GUI single-instance socket
    if let Ok(my_uid) = voicegg_ipc::current_process_uid() {
        let _ = remove_stale_gui_socket(&voicegg_ipc::gui_socket_path(), my_uid);
    }

    // 5. Exit GUI process
    app.exit(0);
}

#[tauri::command]
fn hide_window(window: tauri::Window) {
    let _ = window.hide();
}

#[tauri::command]
async fn quit_app(app: tauri::AppHandle) -> Result<(), String> {
    perform_full_shutdown(&app).await;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if !ensure_single_instance_or_focus() {
        return;
    }

    tauri::Builder::default()
        .manage(IpcState::default())
        .setup(|app| {
            use tauri::{
                menu::{Menu, MenuItem, PredefinedMenuItem},
                tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
            };

            // Hardened single-instance GUI listener (0700 dir, 0600 sock, SO_PEERCRED, 250ms read timeout)
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let Ok(expected_uid) = voicegg_ipc::current_process_uid() else {
                    return;
                };
                if let Err(e) = voicegg_ipc::secure_runtime_dir() {
                    eprintln!("[voicegg-gui] Failed to prepare secure runtime dir: {e}");
                    return;
                }
                let socket_path = voicegg_ipc::gui_socket_path();
                if !remove_stale_gui_socket(&socket_path, expected_uid) {
                    return;
                }

                let Ok(listener) = tokio::net::UnixListener::bind(&socket_path) else {
                    return;
                };
                if let Err(e) =
                    std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))
                {
                    eprintln!("[voicegg-gui] Failed to set 0600 permissions on gui.sock: {e}");
                    let _ = remove_stale_gui_socket(&socket_path, expected_uid);
                    return;
                }

                loop {
                    match listener.accept().await {
                        Ok((stream, _)) => {
                            let app_clone = app_handle.clone();
                            tokio::spawn(async move {
                                let Ok(cred) = stream.peer_cred() else {
                                    return;
                                };
                                if cred.uid() != expected_uid {
                                    eprintln!(
                                        "[voicegg-gui] Rejected gui.sock peer UID {} (expected {})",
                                        cred.uid(),
                                        expected_uid
                                    );
                                    return;
                                }

                                use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
                                let mut limited = BufReader::new(stream.take(32));
                                let mut line = String::new();
                                match tokio::time::timeout(
                                    Duration::from_millis(250),
                                    limited.read_line(&mut line),
                                )
                                .await
                                {
                                    Ok(Ok(_)) if line == "FOCUS\n" => {
                                        if let Some(window) = app_clone.get_webview_window("main") {
                                            let _ = window.show();
                                            let _ = window.unminimize();
                                            let _ = window.set_focus();
                                        }
                                    }
                                    _ => {}
                                }
                            });
                        }
                        Err(e) => {
                            eprintln!("[voicegg-gui] gui.sock accept error: {e}");
                            break;
                        }
                    }
                }
            });

            // Non-fatal system tray setup so minimal Wayland/GNOME environments never crash
            let tray_result: tauri::Result<_> = (|| {
                let title_i = MenuItem::with_id(
                    app,
                    "title",
                    "VoiceGG — PipeWire Audio Suite",
                    false,
                    None::<&str>,
                )?;
                let show_i = MenuItem::with_id(
                    app,
                    "toggle_win",
                    "Show / Hide VoiceGG",
                    true,
                    None::<&str>,
                )?;
                let sep1 = PredefinedMenuItem::separator(app)?;
                let mute_master_i = MenuItem::with_id(
                    app,
                    "mute_master",
                    "Toggle Mute Master",
                    true,
                    None::<&str>,
                )?;
                let mute_mic_i = MenuItem::with_id(
                    app,
                    "mute_mic",
                    "Toggle Mute Microphone",
                    true,
                    None::<&str>,
                )?;
                let monitor_mic_i = MenuItem::with_id(
                    app,
                    "monitor_mic",
                    "Toggle Voice Monitor",
                    true,
                    None::<&str>,
                )?;
                let sep2 = PredefinedMenuItem::separator(app)?;
                let panic_i =
                    MenuItem::with_id(app, "panic", "Emergency Reset Audio", true, None::<&str>)?;
                let quit_i = MenuItem::with_id(app, "quit", "Quit VoiceGG", true, None::<&str>)?;

                let menu = Menu::with_items(
                    app,
                    &[
                        &title_i,
                        &show_i,
                        &sep1,
                        &mute_master_i,
                        &mute_mic_i,
                        &monitor_mic_i,
                        &sep2,
                        &panic_i,
                        &quit_i,
                    ],
                )?;

                // Safe handling for window icon (avoids panicking if icon is missing)
                let mut tray_builder = TrayIconBuilder::new()
                    .tooltip("VoiceGG — PipeWire Audio Suite")
                    .menu(&menu);

                if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }

                tray_builder
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            ..
                        } = event
                        {
                            let app = tray.app_handle();
                            if let Some(window) = app.get_webview_window("main") {
                                if window.is_visible().unwrap_or(false) {
                                    let _ = window.hide();
                                } else {
                                    let _ = window.show();
                                    let _ = window.set_focus();
                                }
                            }
                        }
                    })
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => {
                            let app_handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                perform_full_shutdown(&app_handle).await;
                            });
                        }
                        "toggle_win" => {
                            if let Some(window) = app.get_webview_window("main") {
                                if window.is_visible().unwrap_or(false) {
                                    let _ = window.hide();
                                } else {
                                    let _ = window.show();
                                    let _ = window.set_focus();
                                }
                            }
                        }
                        "mute_master" => {
                            let app_handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let state = app_handle.state::<IpcState>();
                                if let Ok(voicegg_ipc::IpcResponse::Status(status)) =
                                    state.send_request(voicegg_ipc::IpcRequest::GetStatus).await
                                {
                                    let current = status
                                        .config
                                        .muted
                                        .get(&voicegg_core::ChannelId::Master)
                                        .copied()
                                        .unwrap_or(false);
                                    let _ = state
                                        .send_request(voicegg_ipc::IpcRequest::SetMute {
                                            channel: voicegg_core::ChannelId::Master,
                                            muted: !current,
                                        })
                                        .await;
                                    let _ = app_handle.emit("voicegg://status-changed", ());
                                }
                            });
                        }
                        "mute_mic" => {
                            let app_handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let state = app_handle.state::<IpcState>();
                                if let Ok(voicegg_ipc::IpcResponse::Status(status)) =
                                    state.send_request(voicegg_ipc::IpcRequest::GetStatus).await
                                {
                                    let current = status
                                        .config
                                        .muted
                                        .get(&voicegg_core::ChannelId::Mic)
                                        .copied()
                                        .unwrap_or(false);
                                    let _ = state
                                        .send_request(voicegg_ipc::IpcRequest::SetMute {
                                            channel: voicegg_core::ChannelId::Mic,
                                            muted: !current,
                                        })
                                        .await;
                                    let _ = app_handle.emit("voicegg://status-changed", ());
                                }
                            });
                        }
                        "monitor_mic" => {
                            let app_handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let state = app_handle.state::<IpcState>();
                                if let Ok(voicegg_ipc::IpcResponse::Status(status)) =
                                    state.send_request(voicegg_ipc::IpcRequest::GetStatus).await
                                {
                                    let current = status.mic_monitor_enabled;
                                    let vol = status.mic_monitor_volume;
                                    let _ = state
                                        .send_request(voicegg_ipc::IpcRequest::SetMicMonitor {
                                            enabled: !current,
                                            volume: vol,
                                        })
                                        .await;
                                    let _ = app_handle.emit("voicegg://status-changed", ());
                                }
                            });
                        }
                        "panic" => {
                            let app_handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let state = app_handle.state::<IpcState>();
                                let _ = state
                                    .send_request(voicegg_ipc::IpcRequest::PanicReset)
                                    .await;
                            });
                        }
                        _ => {}
                    })
                    .build(app)
            })();

            match tray_result {
                Ok(_tray) => {
                    app.state::<IpcState>()
                        .tray_available
                        .store(true, Ordering::SeqCst);
                }
                Err(e) => {
                    eprintln!(
                        "[voicegg-gui] System tray unavailable ({e}); falling back to exit-on-close"
                    );
                    let state = app.state::<IpcState>();
                    state.tray_available.store(false, Ordering::SeqCst);
                    state.close_to_tray.store(false, Ordering::SeqCst);
                }
            }

            // Re-sync close_to_tray from live daemon config once connected (if tray is available)
            let init_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = init_app.state::<IpcState>();
                if !state.tray_available.load(Ordering::SeqCst) {
                    return;
                }
                if let Ok(IpcResponse::Status(status)) =
                    state.send_request(IpcRequest::GetStatus).await
                {
                    if state.tray_available.load(Ordering::SeqCst) {
                        state
                            .close_to_tray
                            .store(status.config.close_to_tray, Ordering::SeqCst);
                    }
                }
            });

            let sig_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                use tokio::signal::unix::{signal, SignalKind};
                let mut sigterm = signal(SignalKind::terminate()).ok();
                let mut sigint = signal(SignalKind::interrupt()).ok();
                tokio::select! {
                    _ = async {
                        if let Some(ref mut s) = sigterm {
                            let _ = s.recv().await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    } => {}
                    _ = async {
                        if let Some(ref mut s) = sigint {
                            let _ = s.recv().await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    } => {}
                }
                perform_full_shutdown(&sig_app).await;
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<IpcState>();
                if state.shutting_down.load(Ordering::SeqCst) {
                    return;
                }
                if state.tray_available.load(Ordering::SeqCst)
                    && state.close_to_tray.load(Ordering::SeqCst)
                {
                    let _ = window.hide();
                    api.prevent_close();
                } else {
                    api.prevent_close();
                    let app_handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        perform_full_shutdown(&app_handle).await;
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            set_volume,
            set_mute,
            set_chatmix,
            set_preset,
            save_preset,
            route_app,
            get_devices,
            set_audio_device,
            get_builtin_presets,
            panic_reset,
            set_mic_monitor,
            get_capabilities,
            get_meters,
            set_language,
            set_app_volume,
            set_streamer_mode,
            set_personal_mix,
            set_stream_mix,
            toggle_favorite_preset,
            set_channel_color,
            save_custom_preset,
            delete_custom_preset,
            set_quantum,
            hide_window,
            quit_app,
            set_auto_game_detection,
            set_close_to_tray,
            set_app_mute,
            reset_preset,
            start_mic_test_record,
            stop_mic_test,
            play_mic_test_loop
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoiceGG GUI application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_daemon_binary_name() {
        let bin = resolve_daemon_binary();
        assert_eq!(
            bin.file_name().and_then(|s| s.to_str()),
            Some("voicegg-daemon")
        );
    }

    #[test]
    fn test_remove_stale_gui_socket_guards_non_sockets() {
        let uid = voicegg_ipc::current_process_uid().expect("uid");
        let unique = format!("voicegg-gui-test-{}-{}", uid, std::process::id());
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        // Regular file must NOT be removed
        let regular_file = dir.join("not-a-socket");
        std::fs::write(&regular_file, b"keep").expect("write regular file");
        assert!(!remove_stale_gui_socket(&regular_file, uid));
        assert!(regular_file.exists());

        // Symlink to regular file must NOT be removed
        let symlink_path = dir.join("sym-sock");
        std::os::unix::fs::symlink(&regular_file, &symlink_path).expect("create symlink");
        assert!(!remove_stale_gui_socket(&symlink_path, uid));
        assert!(symlink_path.symlink_metadata().is_ok());

        // Real stale Unix socket owned by current UID MUST be removed
        let sock_path = dir.join("gui.sock");
        {
            let _listener = std::os::unix::net::UnixListener::bind(&sock_path).expect("bind sock");
        }
        assert!(sock_path.symlink_metadata().is_ok());
        assert!(remove_stale_gui_socket(&sock_path, uid));
        assert!(sock_path.symlink_metadata().is_err());

        // Non-existent path returns true
        assert!(remove_stale_gui_socket(&sock_path, uid));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
