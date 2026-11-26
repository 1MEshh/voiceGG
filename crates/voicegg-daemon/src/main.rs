#![forbid(unsafe_code)]

//! VoiceGG Background Daemon.
//!
//! Owns the PipeWire audio graph, runs the game detection engine,
//! auto-routes application streams, self-heals after PipeWire restarts or
//! USB audio hotplug events, and serves client IPC requests.

mod game_detector;

use anyhow::Result;
use game_detector::GameDetector;
use std::collections::HashSet;
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;
use tokio::signal::unix::{signal, SignalKind};
use tokio::time::sleep;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
use voicegg_core::{
    validate_pw_node_name, ChannelId, Preset, PresetCategory, VoiceggConfig,
};
use voicegg_ipc::{IpcRequest, IpcResponse, IpcServer, RequestHandler, SystemStatus};
use voicegg_pw::GraphManager;

/// Maximum number of user custom presets permitted in configuration.
const MAX_CUSTOM_PRESETS: usize = 64;

/// Recovers a `MutexGuard` even if a prior thread panicked while holding the lock.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        tracing::error!("Recovering from poisoned Mutex");
        poisoned.into_inner()
    })
}

/// Recovers an `RwLockReadGuard` even if a prior writer panicked while holding the lock.
fn read_recover<T>(rw: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    rw.read().unwrap_or_else(|poisoned| {
        tracing::error!("Recovering from poisoned RwLock (read)");
        poisoned.into_inner()
    })
}

/// Recovers an `RwLockWriteGuard` even if a prior writer panicked while holding the lock.
fn write_recover<T>(rw: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    rw.write().unwrap_or_else(|poisoned| {
        tracing::error!("Recovering from poisoned RwLock (write)");
        poisoned.into_inner()
    })
}

/// Sanitizes and validates an application binary name supplied over IPC.
fn sanitize_binary_name(raw: &str) -> std::result::Result<String, String> {
    let raw_trimmed = raw.trim();
    let clean_name = std::path::Path::new(raw_trimmed)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or(raw_trimmed);
    if clean_name.is_empty()
        || clean_name.len() > 128
        || clean_name.contains('\0')
        || clean_name.chars().any(|c| c.is_control())
    {
        return Err(format!("Invalid binary name '{raw}'"));
    }
    Ok(clean_name.to_string())
}

/// Validates a `#RRGGBB` 7-character ASCII hex color code.
fn validate_hex_color(hex: &str) -> bool {
    hex.len() == 7
        && hex.starts_with('#')
        && hex.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

/// Allowlist for PipeWire `clock.force-quantum` buffer sizes.
fn is_valid_quantum(quantum: u32) -> bool {
    matches!(quantum, 0 | 32 | 64 | 128 | 256 | 512 | 1024 | 2048)
}

/// Applies a validated quantum override to PipeWire settings metadata.
fn apply_quantum(quantum: u32) {
    if !is_valid_quantum(quantum) {
        return;
    }
    let _ = std::process::Command::new("pw-metadata")
        .env("LC_ALL", "C")
        .args([
            "-n",
            "settings",
            "0",
            "clock.force-quantum",
            &quantum.to_string(),
        ])
        .output();
}

/// Strictly validates all fields of an incoming `Preset` before accepting it over IPC.
fn validate_full_preset(preset: &Preset) -> std::result::Result<(), String> {
    preset.validate().map_err(|e| e.to_string())?;
    if preset.id.len() > 128
        || preset.name.len() > 128
        || preset.description.len() > 512
        || preset.id.chars().any(|c| c.is_control())
        || preset.name.chars().any(|c| c.is_control())
    {
        return Err("Preset identifier, name, or description is invalid or too long".to_string());
    }
    if let Some(ref nc) = preset.noise_canceller {
        nc.validate().map_err(|e| e.to_string())?;
    }
    if let Some(ref comp) = preset.compressor {
        comp.validate().map_err(|e| e.to_string())?;
    }
    if let Some(ref gate) = preset.noise_gate {
        gate.validate().map_err(|e| e.to_string())?;
    }
    if let Some(ref lim) = preset.limiter {
        lim.validate().map_err(|e| e.to_string())?;
    }
    if let Some(ref spatial) = preset.spatial {
        spatial.validate().map_err(|e| e.to_string())?;
    }
    if let Some(ref sv) = preset.smart_volume {
        sv.validate().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Collects all selectable presets for a channel (built-ins merged with matching user custom presets).
fn presets_for_channel(channel: ChannelId, cfg: &VoiceggConfig) -> Vec<Preset> {
    let target_category = match channel {
        ChannelId::Game => Some(PresetCategory::Game),
        ChannelId::Chat => Some(PresetCategory::Chat),
        ChannelId::Media => Some(PresetCategory::Media),
        ChannelId::Aux => Some(PresetCategory::Aux),
        ChannelId::Mic => Some(PresetCategory::Mic),
        ChannelId::Master | ChannelId::StreamMix => None,
    };

    let mut list: Vec<Preset> = Preset::builtin_presets()
        .into_iter()
        .filter(|p| target_category.map_or(true, |cat| p.category == cat))
        .map(|p| cfg.custom_presets.get(&p.id).cloned().unwrap_or(p))
        .collect();

    let existing_ids: HashSet<String> = list.iter().map(|p| p.id.clone()).collect();
    let mut extra_customs: Vec<Preset> = cfg
        .custom_presets
        .values()
        .filter(|p| !existing_ids.contains(&p.id))
        .filter(|p| target_category.map_or(true, |cat| p.category == cat))
        .cloned()
        .collect();
    extra_customs.sort_by(|a, b| a.id.cmp(&b.id));
    list.extend(extra_customs);

    list
}

/// Synchronizes all persistent `VoiceggConfig` audio settings onto `GraphManager` and `DspEngine`.
fn apply_config_to_graph(gm: &mut GraphManager, cfg: &VoiceggConfig) {
    for ch in [
        ChannelId::Master,
        ChannelId::Game,
        ChannelId::Chat,
        ChannelId::Media,
        ChannelId::Aux,
        ChannelId::Mic,
    ] {
        let vol = cfg.effective_volume(ch);
        let muted = cfg.muted.get(&ch).copied().unwrap_or(false);
        let _ = gm.set_channel_volume(ch, vol);
        let _ = gm.set_channel_mute(ch, muted);
        gm.dsp_engine.set_channel_volume(ch, vol);
        gm.dsp_engine.set_channel_mute(ch, muted);
        if let Some(&pm) = cfg.personal_mix.get(&ch) {
            gm.dsp_engine.set_personal_mix(ch, pm);
        }
        if let Some(&sm) = cfg.stream_mix.get(&ch) {
            gm.dsp_engine.set_stream_mix(ch, sm);
        }
    }
    gm.dsp_engine.set_streamer_mode(cfg.streamer_mode);

    let builtin_presets = Preset::builtin_presets();
    for (ch, preset_id) in &cfg.active_presets {
        let preset = cfg
            .custom_presets
            .get(preset_id)
            .cloned()
            .or_else(|| {
                builtin_presets
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(preset_id))
                    .cloned()
            });
        if let Some(p) = preset {
            let _ = gm.apply_preset(*ch, &p);
        }
    }
}

struct DaemonHandler {
    graph: Arc<Mutex<GraphManager>>,
    config: Arc<RwLock<VoiceggConfig>>,
    active_game: Arc<RwLock<Option<String>>>,
    dirty: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    already_torn_down: Arc<AtomicBool>,
    mic_monitor_state: Arc<Mutex<(bool, u8)>>,
    shutdown_tx: tokio::sync::mpsc::UnboundedSender<()>,
}

impl RequestHandler for DaemonHandler {
    fn handle_request(&self, req: IpcRequest) -> IpcResponse {
        match req {
            IpcRequest::GetStatus => {
                let cfg = read_recover(&self.config).clone();
                let (devices, streams, caps, mic_test_state, engine_mon) = {
                    let gm = lock_recover(&self.graph);
                    (
                        gm.list_devices().unwrap_or_default(),
                        gm.list_active_streams().unwrap_or_default(),
                        gm.get_capabilities(),
                        gm.dsp_engine.mic_test_state(),
                        gm.dsp_engine.get_mic_monitor_state(),
                    )
                };
                {
                    let mut mon = lock_recover(&self.mic_monitor_state);
                    *mon = engine_mon;
                }
                let game = read_recover(&self.active_game).clone();
                IpcResponse::Status(Box::new(SystemStatus {
                    config: cfg,
                    devices,
                    streams,
                    active_game: game,
                    capabilities: caps,
                    mic_monitor_enabled: engine_mon.0,
                    mic_monitor_volume: engine_mon.1,
                    mic_test_state,
                }))
            }
            IpcRequest::SetVolume { channel, volume } => {
                let volume = volume.min(150);
                let effective_vol = {
                    let mut cfg = write_recover(&self.config);
                    cfg.volumes.insert(channel, volume);
                    cfg.effective_volume(channel)
                };
                {
                    let gm = lock_recover(&self.graph);
                    let _ = gm.set_channel_volume(channel, effective_vol);
                    gm.dsp_engine.set_channel_volume(channel, effective_vol);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!(
                    "Volume for {} set to {}% (effective: {}%)",
                    channel,
                    volume,
                    effective_vol
                );
                IpcResponse::Success
            }
            IpcRequest::SetMute { channel, muted } => {
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.muted.insert(channel, muted);
                }
                {
                    let gm = lock_recover(&self.graph);
                    let _ = gm.set_channel_mute(channel, muted);
                    gm.dsp_engine.set_channel_mute(channel, muted);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Mute for {} set to {}", channel, muted);
                IpcResponse::Success
            }
            IpcRequest::SetChatMix { value } => {
                let clamped = value.clamp(-100, 100);
                let (game_vol, chat_vol) = {
                    let mut cfg = write_recover(&self.config);
                    cfg.chatmix = clamped;
                    (
                        cfg.effective_volume(ChannelId::Game),
                        cfg.effective_volume(ChannelId::Chat),
                    )
                };
                {
                    let gm = lock_recover(&self.graph);
                    let _ = gm.set_channel_volume(ChannelId::Game, game_vol);
                    let _ = gm.set_channel_volume(ChannelId::Chat, chat_vol);
                    gm.dsp_engine
                        .set_channel_volume(ChannelId::Game, game_vol);
                    gm.dsp_engine
                        .set_channel_volume(ChannelId::Chat, chat_vol);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!(
                    "ChatMix balance set to {} (game: {}%, chat: {}%)",
                    clamped,
                    game_vol,
                    chat_vol
                );
                IpcResponse::Success
            }
            IpcRequest::SetPreset { channel, preset } => {
                if let Err(err) = validate_full_preset(&preset) {
                    tracing::warn!("Rejected invalid preset '{}': {}", preset.id, err);
                    return IpcResponse::Error(err);
                }
                {
                    let mut cfg = write_recover(&self.config);
                    let factory = Preset::get_preset_by_id(&preset.id);
                    match factory {
                        Some(ref builtin) if *builtin == preset => {
                            // Unmodified factory preset: do not pollute custom_presets
                            cfg.custom_presets.remove(&preset.id);
                        }
                        _ => {
                            // Modified built-in override or user custom preset: enforce cap
                            if !cfg.custom_presets.contains_key(&preset.id)
                                && cfg.custom_presets.len() >= MAX_CUSTOM_PRESETS
                            {
                                return IpcResponse::Error(format!(
                                    "Custom preset limit reached (maximum {MAX_CUSTOM_PRESETS})"
                                ));
                            }
                            cfg.custom_presets.insert(preset.id.clone(), preset.clone());
                        }
                    }
                    cfg.active_presets.insert(channel, preset.id.clone());
                }
                {
                    let mut gm = lock_recover(&self.graph);
                    if let Err(e) = gm.apply_preset(channel, &preset) {
                        tracing::warn!(
                            "Failed to apply preset '{}' to {}: {e}",
                            preset.name,
                            channel
                        );
                    }
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Preset '{}' applied to {}", preset.name, channel);
                IpcResponse::Success
            }
            IpcRequest::SetMicMonitor { enabled, volume } => {
                let clamped = volume.min(100);
                let mut gm = lock_recover(&self.graph);
                match gm.set_mic_monitor(enabled, clamped) {
                    Ok(()) => {
                        let mut mon = lock_recover(&self.mic_monitor_state);
                        *mon = (enabled, clamped);
                        tracing::info!(
                            "Mic monitor set to enabled={}, volume={}",
                            enabled,
                            clamped
                        );
                        IpcResponse::Success
                    }
                    Err(e) => {
                        tracing::error!("Failed to set mic monitor: {e}");
                        IpcResponse::Error(e.to_string())
                    }
                }
            }
            IpcRequest::StartMicTestRecord => {
                let gm = lock_recover(&self.graph);
                gm.dsp_engine.start_mic_test_record();
                tracing::info!("Started microphone test recording");
                IpcResponse::Success
            }
            IpcRequest::StopMicTest => {
                let gm = lock_recover(&self.graph);
                gm.dsp_engine.stop_mic_test();
                tracing::info!("Stopped microphone test");
                IpcResponse::Success
            }
            IpcRequest::PlayMicTestLoop => {
                let gm = lock_recover(&self.graph);
                gm.dsp_engine.play_mic_test_loop();
                tracing::info!("Started microphone test playback loop");
                IpcResponse::Success
            }
            IpcRequest::GetCapabilities => {
                let gm = lock_recover(&self.graph);
                IpcResponse::Capabilities(gm.get_capabilities())
            }
            IpcRequest::GetMeters => {
                let gm = lock_recover(&self.graph);
                IpcResponse::Meters(gm.sample_channel_meters())
            }
            IpcRequest::RouteApp {
                binary_name,
                target_channel,
            } => {
                let binary_name = match sanitize_binary_name(&binary_name) {
                    Ok(clean) => clean,
                    Err(err) => {
                        tracing::warn!("Rejected RouteApp binary name: {err}");
                        return IpcResponse::Error(err);
                    }
                };

                tracing::info!(
                    "Routing application '{}' to {}",
                    binary_name,
                    target_channel
                );
                let gm = lock_recover(&self.graph);
                match gm.route_app_by_name(&binary_name, target_channel) {
                    Ok(()) => {
                        let mut cfg = write_recover(&self.config);
                        if let Some(existing) = cfg
                            .routing_rules
                            .iter_mut()
                            .find(|r| r.binary_name.eq_ignore_ascii_case(&binary_name))
                        {
                            existing.target_channel = target_channel;
                        } else {
                            cfg.routing_rules.push(voicegg_core::AppRouteRule {
                                binary_name: binary_name.clone(),
                                target_channel,
                                volume: 100,
                            });
                        }
                        self.dirty.store(true, Ordering::Relaxed);
                        IpcResponse::Success
                    }
                    Err(e) => IpcResponse::Error(e.to_string()),
                }
            }
            IpcRequest::GetDevices => {
                let gm = lock_recover(&self.graph);
                match gm.list_devices() {
                    Ok(devs) => IpcResponse::Devices(devs),
                    Err(e) => IpcResponse::Error(e.to_string()),
                }
            }
            IpcRequest::SetDevice {
                device_type,
                device_name,
            } => {
                if device_name != "default" {
                    if let Err(e) = validate_pw_node_name(&device_name) {
                        tracing::warn!("Rejected invalid SetDevice name '{}': {e}", device_name);
                        return IpcResponse::Error(e.to_string());
                    }
                }
                let mut gm = lock_recover(&self.graph);
                let res = match device_type {
                    voicegg_pw::DeviceType::Sink => {
                        let r = gm.set_output_sink(&device_name);
                        if r.is_ok() {
                            let mut cfg = write_recover(&self.config);
                            cfg.preferred_output_device = if device_name == "default" {
                                None
                            } else {
                                Some(device_name.clone())
                            };
                            self.dirty.store(true, Ordering::Relaxed);
                        }
                        r
                    }
                    voicegg_pw::DeviceType::Source => {
                        let r = gm.set_input_source(&device_name);
                        if r.is_ok() {
                            let mut cfg = write_recover(&self.config);
                            cfg.preferred_input_device = if device_name == "default" {
                                None
                            } else {
                                Some(device_name.clone())
                            };
                            self.dirty.store(true, Ordering::Relaxed);
                        }
                        r
                    }
                };
                match res {
                    Ok(()) => IpcResponse::Success,
                    Err(e) => IpcResponse::Error(e.to_string()),
                }
            }
            IpcRequest::PanicReset => {
                tracing::warn!("PanicReset requested: resetting audio graph to system defaults");
                self.paused.store(true, Ordering::SeqCst);
                {
                    let mut mon = lock_recover(&self.mic_monitor_state);
                    *mon = (false, 50);
                }
                let mut gm = lock_recover(&self.graph);
                gm.dsp_engine.stop_mic_test();
                let _ = gm.teardown_virtual_devices();
                IpcResponse::Success
            }
            IpcRequest::Shutdown => {
                tracing::info!("Shutdown requested via IPC: initiating graceful termination");
                self.paused.store(true, Ordering::SeqCst);
                if self.dirty.swap(false, Ordering::SeqCst) {
                    let cfg = read_recover(&self.config);
                    if let Err(e) = cfg.save() {
                        tracing::error!("Failed to flush VoiceGG config before shutdown: {e}");
                    }
                }
                {
                    let mut mon = lock_recover(&self.mic_monitor_state);
                    *mon = (false, 50);
                }
                if !self.already_torn_down.swap(true, Ordering::SeqCst) {
                    let mut gm = lock_recover(&self.graph);
                    gm.dsp_engine.stop_mic_test();
                    let _ = gm.teardown_virtual_devices();
                }
                let _ = self.shutdown_tx.send(());
                IpcResponse::Success
            }
            IpcRequest::SetLanguage { language } => {
                if !matches!(language.as_str(), "en" | "ar") {
                    return IpcResponse::Error(format!(
                        "Unsupported language '{language}' (allowed: \"en\", \"ar\")"
                    ));
                }
                tracing::info!(language = %language, "Setting application language");
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.language = language;
                }
                self.dirty.store(true, Ordering::Relaxed);
                IpcResponse::Success
            }
            IpcRequest::SetAppVolume {
                binary_name,
                volume,
            } => {
                let binary_name = match sanitize_binary_name(&binary_name) {
                    Ok(clean) => clean,
                    Err(err) => {
                        tracing::warn!("Rejected SetAppVolume binary name: {err}");
                        return IpcResponse::Error(err);
                    }
                };
                let volume = volume.min(150);
                tracing::info!(binary = %binary_name, volume, "Setting application volume");
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.set_app_volume(binary_name.clone(), volume);
                    if let Some(rule) = cfg
                        .routing_rules
                        .iter_mut()
                        .find(|r| r.binary_name.eq_ignore_ascii_case(&binary_name))
                    {
                        rule.volume = volume;
                    }
                }
                self.dirty.store(true, Ordering::Relaxed);
                let gm = lock_recover(&self.graph);
                let _ = gm.set_app_volume_by_name(&binary_name, volume);
                IpcResponse::Success
            }
            IpcRequest::CyclePreset { channel } => {
                let next_preset = {
                    let cfg = read_recover(&self.config);
                    let all_presets = presets_for_channel(channel, &cfg);
                    if all_presets.is_empty() {
                        None
                    } else {
                        let current_id = cfg.active_presets.get(&channel);
                        let idx = current_id
                            .and_then(|id| all_presets.iter().position(|p| &p.id == id))
                            .map(|i| (i + 1) % all_presets.len())
                            .unwrap_or(0);
                        Some(all_presets[idx].clone())
                    }
                };

                match next_preset {
                    None => IpcResponse::Error("No presets available for channel".to_string()),
                    Some(preset) => {
                        {
                            let mut cfg = write_recover(&self.config);
                            cfg.active_presets.insert(channel, preset.id.clone());
                        }
                        {
                            let mut gm = lock_recover(&self.graph);
                            if let Err(e) = gm.apply_preset(channel, &preset) {
                                tracing::warn!("Failed to apply cycled preset: {e}");
                            }
                        }
                        self.dirty.store(true, Ordering::Relaxed);
                        IpcResponse::Success
                    }
                }
            }
            IpcRequest::SetStreamerMode { enabled } => {
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.streamer_mode = enabled;
                }
                {
                    let mut gm = lock_recover(&self.graph);
                    let _ = gm.set_streamer_mode(enabled);
                    gm.dsp_engine.set_streamer_mode(enabled);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Streamer mode set to {}", enabled);
                IpcResponse::Success
            }
            IpcRequest::SetPersonalMix { channel, enabled } => {
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.personal_mix.insert(channel, enabled);
                }
                {
                    let gm = lock_recover(&self.graph);
                    gm.dsp_engine.set_personal_mix(channel, enabled);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Personal mix for {} set to {}", channel, enabled);
                IpcResponse::Success
            }
            IpcRequest::SetStreamMix { channel, enabled } => {
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.stream_mix.insert(channel, enabled);
                }
                {
                    let gm = lock_recover(&self.graph);
                    gm.dsp_engine.set_stream_mix(channel, enabled);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Stream mix for {} set to {}", channel, enabled);
                IpcResponse::Success
            }
            IpcRequest::ToggleFavoritePreset { channel, preset_id } => {
                if preset_id.is_empty()
                    || preset_id.len() > 128
                    || preset_id.chars().any(|c| c.is_control())
                {
                    return IpcResponse::Error("Invalid preset_id".to_string());
                }
                {
                    let mut cfg = write_recover(&self.config);
                    let list = cfg.favorite_presets.entry(channel).or_default();
                    if let Some(pos) = list.iter().position(|id| id == &preset_id) {
                        list.remove(pos);
                    } else if list.len() < MAX_CUSTOM_PRESETS {
                        list.push(preset_id);
                    }
                }
                self.dirty.store(true, Ordering::Relaxed);
                IpcResponse::Success
            }
            IpcRequest::SetChannelColor { channel, hex } => {
                if !validate_hex_color(&hex) {
                    return IpcResponse::Error(format!(
                        "Invalid hex color '{hex}' (expected #RRGGBB)"
                    ));
                }
                {
                    let mut cfg = write_recover(&self.config);
                    if let Some(ch_theme) = cfg.theme.channels.get_mut(&channel) {
                        ch_theme.accent_hex = hex.clone();
                    } else {
                        cfg.theme.channels.insert(
                            channel,
                            voicegg_core::ChannelTheme {
                                accent_hex: hex.clone(),
                                secondary_hex: hex.clone(),
                            },
                        );
                    }
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Channel color for {} set to {}", channel, hex);
                IpcResponse::Success
            }
            IpcRequest::SaveCustomPreset { channel, preset } => {
                if let Err(err) = validate_full_preset(&preset) {
                    tracing::warn!("Rejected invalid custom preset '{}': {}", preset.id, err);
                    return IpcResponse::Error(err);
                }
                {
                    let mut cfg = write_recover(&self.config);
                    if !cfg.custom_presets.contains_key(&preset.id)
                        && cfg.custom_presets.len() >= MAX_CUSTOM_PRESETS
                    {
                        return IpcResponse::Error(format!(
                            "Custom preset limit reached (maximum {MAX_CUSTOM_PRESETS})"
                        ));
                    }
                    cfg.custom_presets.insert(preset.id.clone(), preset.clone());
                    cfg.active_presets.insert(channel, preset.id.clone());
                }
                {
                    let mut gm = lock_recover(&self.graph);
                    let _ = gm.apply_preset(channel, &preset);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Saved custom preset '{}' for {}", preset.name, channel);
                IpcResponse::Success
            }
            IpcRequest::DeleteCustomPreset { preset_id } => {
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.custom_presets.remove(&preset_id);
                }
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Deleted custom preset '{}'", preset_id);
                IpcResponse::Success
            }
            IpcRequest::SetQuantum { quantum } => {
                if !is_valid_quantum(quantum) {
                    return IpcResponse::Error(format!(
                        "Unsupported buffer quantum {quantum} (allowed: 0, 32, 64, 128, 256, 512, 1024, 2048)"
                    ));
                }
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.buffer_quantum = quantum;
                }
                apply_quantum(quantum);
                self.dirty.store(true, Ordering::Relaxed);
                tracing::info!("Buffer quantum set to {}", quantum);
                IpcResponse::Success
            }
            IpcRequest::RegisterClientPid { pid } => {
                tracing::debug!("GUI client registered PID: {}", pid);
                IpcResponse::Success
            }
            IpcRequest::SetAutoGameDetection { enabled } => {
                tracing::info!("Setting auto game detection: {}", enabled);
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.set_auto_game_detection(enabled);
                }
                self.dirty.store(true, Ordering::Relaxed);
                IpcResponse::Success
            }
            IpcRequest::SetCloseToTray { enabled } => {
                tracing::info!("Setting close-to-tray: {}", enabled);
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.set_close_to_tray(enabled);
                }
                self.dirty.store(true, Ordering::Relaxed);
                IpcResponse::Success
            }
            IpcRequest::SetAppMute { binary_name, muted } => {
                let binary_name = match sanitize_binary_name(&binary_name) {
                    Ok(clean) => clean,
                    Err(err) => {
                        tracing::warn!("Rejected SetAppMute binary name: {err}");
                        return IpcResponse::Error(err);
                    }
                };
                tracing::info!(binary = %binary_name, muted, "Setting application mute");
                {
                    let mut cfg = write_recover(&self.config);
                    cfg.set_app_mute(binary_name.clone(), muted);
                }
                self.dirty.store(true, Ordering::Relaxed);
                let mut gm = lock_recover(&self.graph);
                let _ = gm.set_app_mute_by_name(&binary_name, muted);
                IpcResponse::Success
            }
            IpcRequest::ResetPreset { channel, preset_id } => {
                tracing::info!("Resetting preset '{}' for channel {}", preset_id, channel);
                let factory = Preset::builtin_presets()
                    .into_iter()
                    .find(|p| p.id.eq_ignore_ascii_case(&preset_id));

                if let Some(preset) = factory {
                    {
                        let mut cfg = write_recover(&self.config);
                        cfg.custom_presets.remove(&preset_id);
                        cfg.active_presets.insert(channel, preset.id.clone());
                    }
                    {
                        let mut gm = lock_recover(&self.graph);
                        let _ = gm.apply_preset(channel, &preset);
                    }
                    self.dirty.store(true, Ordering::Relaxed);
                    IpcResponse::Success
                } else {
                    IpcResponse::Error(format!("Unknown built-in preset '{preset_id}'"))
                }
            }
            IpcRequest::Ping => IpcResponse::Pong,
        }
    }
}

/// Automatically classifies an unrouted binary into a recommended channel.
fn smart_classify_app(binary: &str) -> ChannelId {
    let lower = binary.to_ascii_lowercase();

    // Voice & Chat communication
    if lower.contains("discord")
        || lower.contains("vesktop")
        || lower.contains("webcord")
        || lower.contains("mumble")
        || lower.contains("ts3")
        || lower.contains("teamspeak")
        || lower.contains("skype")
        || lower.contains("zoom")
        || lower.contains("slack")
    {
        return ChannelId::Chat;
    }

    // Browsers and Media Players
    if lower.contains("spotify")
        || lower.contains("firefox")
        || lower.contains("chrome")
        || lower.contains("chromium")
        || lower.contains("brave")
        || lower.contains("vlc")
        || lower.contains("mpv")
        || lower.contains("audacious")
        || lower.contains("cider")
    {
        return ChannelId::Media;
    }

    // Default to Game for gaming launchers and wine
    if lower.contains("steam")
        || lower.contains("lutris")
        || lower.contains("heroic")
        || lower.contains("wine")
    {
        return ChannelId::Game;
    }

    // Fallback to Media for audio playback
    ChannelId::Media
}

/// Resolves the sibling `voicegg` CLI binary beside `voicegg-daemon`, falling back to `PATH`.
fn resolve_janitor_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("voicegg")))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("voicegg"))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    tracing::info!("Starting voicegg-daemon...");

    // Register SIGHUP handler immediately and drain it continuously so terminal/parent HUP never kills the daemon
    let mut sighup = signal(SignalKind::hangup())?;
    tokio::spawn(async move {
        while sighup.recv().await.is_some() {
            tracing::debug!("Received SIGHUP; ignoring to remain resident");
        }
    });

    // 1. Load saved configuration BEFORE creating PipeWire virtual devices (LOW-03)
    let loaded_config = VoiceggConfig::load();
    tracing::info!(
        "Loaded configuration with {} routing rules",
        loaded_config.routing_rules.len()
    );

    // 2. Initialize GraphManager with preferred devices and streamer mode pre-configured
    let mut graph_manager = GraphManager::new();
    graph_manager.init()?;
    graph_manager.configure_startup(
        loaded_config.preferred_output_device.as_deref(),
        loaded_config.preferred_input_device.as_deref(),
        loaded_config.streamer_mode,
    );
    graph_manager.setup_virtual_devices()?;

    // 3. Synchronize initial configuration onto audio graph, DSP engine, and PipeWire quantum
    apply_config_to_graph(&mut graph_manager, &loaded_config);
    apply_quantum(loaded_config.buffer_quantum);

    // 4. Spawn janitor watchdog child with piped stdin using sibling `voicegg` binary.
    //    If voicegg-daemon is killed (even with kill -9) or crashes, the OS kernel
    //    closes the pipe, causing the janitor to immediately restore system audio.
    let (janitor_sink, janitor_source) = (
        graph_manager.active_output_sink().map(String::from),
        graph_manager.active_input_source().map(String::from),
    );
    let mut janitor_child = {
        let mut cmd = std::process::Command::new(resolve_janitor_binary());
        cmd.arg("janitor-watch");
        if let Some(ref s) = janitor_sink {
            if validate_pw_node_name(s).is_ok() {
                cmd.arg(format!("--phys-sink={s}"));
            }
        }
        if let Some(ref s) = janitor_source {
            if validate_pw_node_name(s).is_ok() {
                cmd.arg(format!("--phys-source={s}"));
            }
        }
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()
    };

    let graph = Arc::new(Mutex::new(graph_manager));
    let config = Arc::new(RwLock::new(loaded_config));
    let active_game = Arc::new(RwLock::new(None));
    let dirty = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let already_torn_down = Arc::new(AtomicBool::new(false));
    let mic_monitor_state = Arc::new(Mutex::new((false, 50_u8)));

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::mpsc::unbounded_channel();

    let handler = Arc::new(DaemonHandler {
        graph: Arc::clone(&graph),
        config: Arc::clone(&config),
        active_game: Arc::clone(&active_game),
        dirty: Arc::clone(&dirty),
        paused: Arc::clone(&paused),
        already_torn_down: Arc::clone(&already_torn_down),
        mic_monitor_state,
        shutdown_tx,
    });

    let socket_path = voicegg_ipc::default_socket_path();
    tracing::info!("Binding IPC socket at {:?}", socket_path);
    let server = IpcServer::bind(&socket_path)?;

    tokio::spawn(async move {
        if let Err(e) = server.run(handler).await {
            tracing::error!("IPC server encountered error: {}", e);
        }
    });

    // Background router, game detector, and PipeWire self-healing loop
    let bg_graph = Arc::clone(&graph);
    let bg_config = Arc::clone(&config);
    let bg_active_game = Arc::clone(&active_game);
    let bg_dirty = Arc::clone(&dirty);
    let bg_paused = Arc::clone(&paused);
    let detector = GameDetector::new();

    tokio::spawn(async move {
        let mut routed_stream_ids = HashSet::<u32>::new();
        let mut previous_game_preset: Option<String> = None;
        let mut tick_count: u64 = 0;

        loop {
            sleep(Duration::from_millis(1500)).await;
            tick_count = tick_count.wrapping_add(1);

            if bg_paused.load(Ordering::SeqCst) {
                if bg_dirty.swap(false, Ordering::SeqCst) {
                    let cfg = read_recover(&bg_config);
                    if let Err(e) = cfg.save() {
                        tracing::error!("Failed to persist VoiceGG config while paused: {}", e);
                    }
                }
                continue;
            }

            // 0. Self-healing PipeWire & hotplug health check (~4.5s cadence)
            if tick_count % 3 == 0 {
                let mut gm = lock_recover(&bg_graph);
                let (virtual_sinks_alive, hardware_changed) = gm.check_health_and_devices();
                if !virtual_sinks_alive {
                    tracing::warn!(
                        "VoiceGG virtual sinks vanished (PipeWire likely restarted); self-healing audio graph..."
                    );
                    let cfg_snapshot = read_recover(&bg_config).clone();
                    gm.reset_for_pipewire_restart();
                    gm.configure_startup(
                        cfg_snapshot.preferred_output_device.as_deref(),
                        cfg_snapshot.preferred_input_device.as_deref(),
                        cfg_snapshot.streamer_mode,
                    );
                    if let Err(e) = gm.setup_virtual_devices() {
                        tracing::error!("Failed to rebuild VoiceGG graph after PipeWire restart: {e}");
                    } else {
                        apply_config_to_graph(&mut gm, &cfg_snapshot);
                        apply_quantum(cfg_snapshot.buffer_quantum);
                        routed_stream_ids.clear();
                        tracing::info!("VoiceGG audio graph self-healed cleanly.");
                    }
                } else if hardware_changed {
                    let (pref_out, pref_in) = {
                        let cfg = read_recover(&bg_config);
                        (
                            cfg.preferred_output_device.clone(),
                            cfg.preferred_input_device.clone(),
                        )
                    };
                    gm.reconcile_hardware_devices(pref_out.as_deref(), pref_in.as_deref());
                }
            }

            // 1. Process active stream discovery & auto-routing
            {
                let mut gm = lock_recover(&bg_graph);
                if let Ok(streams) = gm.list_active_streams() {
                    let active_stream_ids: HashSet<u32> =
                        streams.iter().map(|s| s.id).collect();
                    routed_stream_ids.retain(|id| active_stream_ids.contains(id));

                    let cfg_snapshot = read_recover(&bg_config).clone();
                    for stream in streams {
                        let name_lower = stream.binary_name.to_ascii_lowercase();
                        let app_lower = stream.app_name.to_ascii_lowercase();
                        if name_lower.contains("loopback")
                            || app_lower.contains("loopback")
                            || name_lower == "pacat"
                            || name_lower == "parec"
                            || name_lower.starts_with("voicegg")
                            || app_lower.starts_with("voicegg")
                        {
                            continue;
                        }

                        // Route every newly discovered stream ID, or streams on Master/None
                        let is_new = routed_stream_ids.insert(stream.id);
                        if is_new
                            || stream.current_channel.is_none()
                            || stream.current_channel == Some(ChannelId::Master)
                        {
                            let target = if let Some(rule) =
                                cfg_snapshot.routing_rules.iter().find(|r| {
                                    r.binary_name.eq_ignore_ascii_case(&stream.binary_name)
                                        || r.binary_name.eq_ignore_ascii_case(&stream.app_name)
                                }) {
                                rule.target_channel
                            } else {
                                smart_classify_app(&format!(
                                    "{} {}",
                                    stream.binary_name, stream.app_name
                                ))
                            };

                            if stream.current_channel != Some(target) {
                                let _ = gm.route_stream(stream.id, target);
                            }

                            let vol = cfg_snapshot.get_app_volume(&stream.binary_name);
                            if vol != 100 {
                                let _ = gm.set_stream_volume(stream.id, vol);
                            }

                            if cfg_snapshot.get_app_mute(&stream.binary_name)
                                || cfg_snapshot.get_app_mute(&stream.app_name)
                            {
                                let _ = gm.set_stream_mute(stream.id, true);
                            }
                        }
                    }
                }
            }

            // 2. Scan for running games
            let auto_detect = read_recover(&bg_config).auto_game_detection;

            if auto_detect {
                let detected = detector.scan_processes();
                let mut current = write_recover(&bg_active_game);

                match detected {
                    Some(game) => {
                        if current.as_deref() != Some(&game.name) {
                            tracing::info!(
                                "Game detected: '{}' (applying preset '{}')",
                                game.name,
                                game.preset_id
                            );
                            *current = Some(game.name);

                            if previous_game_preset.is_none() {
                                let prev = read_recover(&bg_config)
                                    .active_presets
                                    .get(&ChannelId::Game)
                                    .cloned()
                                    .unwrap_or_else(|| "game_flat".to_string());
                                previous_game_preset = Some(prev);
                            }

                            let custom_preset = {
                                let mut cfg = write_recover(&bg_config);
                                cfg.active_presets
                                    .insert(ChannelId::Game, game.preset_id.clone());
                                cfg.custom_presets.get(&game.preset_id).cloned()
                            };
                            bg_dirty.store(true, Ordering::Relaxed);

                            let mut gm = lock_recover(&bg_graph);
                            let _ = gm.route_app_by_name(&game.matched_binary, ChannelId::Game);
                            let builtin = Preset::builtin_presets();
                            if let Some(p) = custom_preset.or_else(|| {
                                builtin
                                    .into_iter()
                                    .find(|p| p.id.eq_ignore_ascii_case(&game.preset_id))
                            }) {
                                let _ = gm.apply_preset(ChannelId::Game, &p);
                            }
                        }
                    }
                    None => {
                        if current.is_some() {
                            tracing::info!("Game exited. Reverting Game channel preset.");
                            *current = None;
                            let restore_preset_id = previous_game_preset
                                .take()
                                .unwrap_or_else(|| "game_flat".to_string());
                            let (preset_to_apply, custom) = {
                                let mut cfg = write_recover(&bg_config);
                                cfg.active_presets
                                    .insert(ChannelId::Game, restore_preset_id.clone());
                                let c = cfg.custom_presets.get(&restore_preset_id).cloned();
                                (restore_preset_id, c)
                            };
                            bg_dirty.store(true, Ordering::Relaxed);
                            let mut gm = lock_recover(&bg_graph);
                            let builtin = Preset::builtin_presets();
                            if let Some(p) = custom.or_else(|| {
                                builtin
                                    .into_iter()
                                    .find(|p| p.id.eq_ignore_ascii_case(&preset_to_apply))
                            }) {
                                let _ = gm.apply_preset(ChannelId::Game, &p);
                            }
                        }
                    }
                }
            }

            // 3. Debounced config persistence
            if bg_dirty.swap(false, Ordering::Relaxed) {
                let cfg = read_recover(&bg_config);
                if let Err(e) = cfg.save() {
                    tracing::error!("Failed to persist VoiceGG config: {}", e);
                } else {
                    tracing::debug!("VoiceGG config saved to disk.");
                }
            }
        }
    });

    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigquit = signal(SignalKind::quit())?;

    tracing::info!("voicegg-daemon running. Waiting for termination signals...");

    tokio::select! {
        res = tokio::signal::ctrl_c() => {
            if let Err(e) = res {
                tracing::warn!("Failed to listen for Ctrl-C: {e}");
            }
            tracing::info!("Shutdown signal received via SIGINT (Ctrl-C), cleaning up virtual devices...");
        }
        _ = sigterm.recv() => {
            tracing::info!("Shutdown signal received via SIGTERM, cleaning up virtual devices...");
        }
        _ = sigquit.recv() => {
            tracing::info!("Shutdown signal received via SIGQUIT, cleaning up virtual devices...");
        }
        _ = shutdown_rx.recv() => {
            tracing::info!("Shutdown signal received via IPC, finalizing termination...");
        }
    }

    paused.store(true, Ordering::SeqCst);

    // Flush any remaining dirty config changes before exiting
    if dirty.swap(false, Ordering::SeqCst) {
        let cfg = read_recover(&config);
        if let Err(e) = cfg.save() {
            tracing::error!("Failed to flush VoiceGG config on exit: {}", e);
        }
    }

    // Run teardown ONLY if IPC Shutdown hasn't already completed it
    if !already_torn_down.swap(true, Ordering::SeqCst) {
        let mut gm = lock_recover(&graph);
        let _ = gm.teardown_virtual_devices();
    }

    if let Ok(meta) = std::fs::symlink_metadata(&socket_path) {
        if !meta.file_type().is_symlink() && meta.file_type().is_socket() {
            let _ = std::fs::remove_file(&socket_path);
            tracing::info!("Cleaned up IPC socket file at {:?}", socket_path);
        }
    }

    if let Some(mut child) = janitor_child.take() {
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = writeln!(stdin, "CLEAN");
            let _ = stdin.flush();
        }
        let _ = child.wait();
    }

    tracing::info!("voicegg-daemon exited cleanly.");

    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_binary_name() {
        assert_eq!(sanitize_binary_name("discord").unwrap(), "discord");
        assert_eq!(sanitize_binary_name("/usr/bin/firefox").unwrap(), "firefox");
        assert!(sanitize_binary_name("").is_err());
        assert!(sanitize_binary_name("   ").is_err());
        assert!(sanitize_binary_name("bad\nname").is_err());
        assert!(sanitize_binary_name(&"a".repeat(200)).is_err());
    }

    #[test]
    fn test_validate_hex_color() {
        assert!(validate_hex_color("#FF0077"));
        assert!(validate_hex_color("#00aaff"));
        assert!(!validate_hex_color("FF0077"));
        assert!(!validate_hex_color("#FFF"));
        assert!(!validate_hex_color("#GGGGGG"));
        assert!(!validate_hex_color("#FF0077AA"));
    }

    #[test]
    fn test_quantum_allowlist() {
        for valid in [0, 32, 64, 128, 256, 512, 1024, 2048] {
            assert!(is_valid_quantum(valid));
        }
        for invalid in [1, 16, 48, 100, 300, 4096, u32::MAX] {
            assert!(!is_valid_quantum(invalid));
        }
    }

    #[test]
    fn test_validate_full_preset_rejects_bad_values() {
        let valid = Preset::get_preset_by_id("mic_broadcast").unwrap();
        assert!(validate_full_preset(&valid).is_ok());

        let mut bad_nc = valid.clone();
        bad_nc.noise_canceller.as_mut().unwrap().amount = f32::NAN;
        assert!(validate_full_preset(&bad_nc).is_err());

        let mut bad_eq = valid.clone();
        bad_eq.eq.bands[0].gain_db = 999.0;
        assert!(validate_full_preset(&bad_eq).is_err());
    }

    #[test]
    fn test_presets_for_channel_aux_strict_and_includes_customs() {
        let mut cfg = VoiceggConfig::default();
        let mut custom_aux = Preset::get_preset_by_id("aux_flat").unwrap();
        custom_aux.id = "custom_aux_studio".to_string();
        custom_aux.name = "Studio Aux".to_string();
        custom_aux.category = PresetCategory::Aux;
        cfg.custom_presets
            .insert(custom_aux.id.clone(), custom_aux.clone());

        let aux_presets = presets_for_channel(ChannelId::Aux, &cfg);
        assert!(aux_presets.iter().all(|p| p.category == PresetCategory::Aux));
        assert!(aux_presets.iter().any(|p| p.id == "aux_flat"));
        assert!(aux_presets.iter().any(|p| p.id == "custom_aux_studio"));
        assert!(!aux_presets.iter().any(|p| p.category == PresetCategory::Mic));
    }

    #[test]
    fn test_lock_recover_survives_poison() {
        let m = Arc::new(Mutex::new(42_u32));
        let m_clone = Arc::clone(&m);
        let _ = std::thread::spawn(move || {
            let mut g = m_clone.lock().unwrap();
            *g = 99;
            panic!("intentional poison");
        })
        .join();
        assert_eq!(*lock_recover(&m), 99);

        let rw = Arc::new(RwLock::new(String::from("init")));
        let rw_clone = Arc::clone(&rw);
        let _ = std::thread::spawn(move || {
            let mut g = rw_clone.write().unwrap();
            *g = "poisoned_ok".to_string();
            panic!("intentional rw poison");
        })
        .join();
        assert_eq!(*read_recover(&rw), "poisoned_ok");
        write_recover(&rw).push_str("_recovered");
        assert_eq!(*read_recover(&rw), "poisoned_ok_recovered");
    }
}
