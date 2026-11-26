//! PipeWire and PulseAudio audio graph manager.

use crate::chain::{
    detect_capabilities, generate_channel_chain_conf, generate_mic_chain_conf, FilterChainRunner,
};
use crate::device::{ActiveStream, AudioDevice, DeviceType};
use crate::dsp_engine::{ChannelMeter, DspEngine};
use crate::error::{PwError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use voicegg_core::{validate_pw_node_name, ChannelId, PluginCapabilities, Preset};

static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Securely retrieves the current process effective UID without unsafe code.
pub(crate) fn current_process_uid() -> std::io::Result<u32> {
    if let Ok(meta) = fs::metadata("/proc/self") {
        return Ok(meta.uid());
    }
    if let Ok(content) = fs::read_to_string("/proc/self/status") {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                if let Some(uid_str) = rest.split_whitespace().next() {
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

/// Resolves and verifies the per-UID runtime directory (`0700`, non-symlink, owned by current UID).
/// Never falls back to a shared world-writable `/tmp/voicegg` path.
pub(crate) fn secure_runtime_dir() -> std::io::Result<PathBuf> {
    let uid = current_process_uid()?;
    let dir = if let Some(runtime_dir) = dirs::runtime_dir() {
        runtime_dir.join("voicegg")
    } else {
        PathBuf::from(format!("/tmp/voicegg-{uid}"))
    };

    if !dir.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(&dir)?;
    }

    let meta = fs::symlink_metadata(&dir)?;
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
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }

    Ok(dir)
}

/// Atomically writes `content` to `path` via a unique sibling temp file (`0600`), `sync_all()`,
/// symlink verification, and `fs::rename()`. Skips writing if existing file contents are unchanged.
pub(crate) fn write_file_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Refusing to overwrite symlink {:?}", path),
            ));
        }
        if meta.is_file() {
            if let Ok(existing) = fs::read_to_string(path) {
                if existing == content {
                    return Ok(());
                }
            }
        }
    }

    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Path {:?} has no parent directory", path),
        )
    })?;

    if !parent.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(parent)?;
    }

    let parent_meta = fs::symlink_metadata(parent)?;
    if parent_meta.file_type().is_symlink() || !parent_meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("Parent path {:?} is not a real directory", parent),
        ));
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid filename"))?;

    let pid = std::process::id();
    let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{pid}.{seq}"));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(&tmp_path);
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Target {:?} became a symlink before rename", path),
            ));
        }
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    Ok(())
}

/// Validates a PipeWire/PulseAudio node name against command/modargs injection.
fn validate_node_name(name: &str) -> Result<()> {
    validate_pw_node_name(name).map_err(|e| PwError::Generic(e.to_string()))
}

/// Validates a human-readable PipeWire description for safe `pa_modargs` quoting.
fn validate_description(desc: &str) -> Result<()> {
    if desc.is_empty()
        || desc.len() > 256
        || desc.contains('\'')
        || desc.contains('"')
        || desc.contains('\\')
        || desc.chars().any(|c| c.is_control())
    {
        return Err(PwError::Generic(format!(
            "Invalid PipeWire device description: '{desc}'"
        )));
    }
    Ok(())
}

/// Helper to create a `Command` invoking `pactl --` with `LC_ALL=C`
/// to guarantee standard English output across all locales and terminate option parsing.
fn pactl_cmd() -> Command {
    let mut cmd = Command::new("pactl");
    cmd.env("LC_ALL", "C");
    cmd.arg("--");
    cmd
}

/// Helper to create a `Command` invoking `pw-metadata` with `LC_ALL=C`.
fn pw_metadata_cmd() -> Command {
    let mut cmd = Command::new("pw-metadata");
    cmd.env("LC_ALL", "C");
    cmd
}

/// Represents a live node returned by `pactl list sinks short` or `pactl list sources short`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LiveNode {
    id: u32,
    name: String,
    state: String,
}

fn parse_short_nodes(text: &str) -> Vec<LiveNode> {
    let mut nodes = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 2 {
            if let Ok(id) = parts[0].trim().parse::<u32>() {
                let name = parts[1].trim().to_string();
                let state = parts
                    .last()
                    .map(|s| s.trim().to_ascii_uppercase())
                    .unwrap_or_default();
                if !name.is_empty() {
                    nodes.push(LiveNode { id, name, state });
                }
            }
        }
    }
    nodes
}

fn is_valid_physical_sink(name: &str) -> bool {
    !name.is_empty()
        && validate_pw_node_name(name).is_ok()
        && !name.starts_with("voicegg_")
        && !name.contains("voicegg_")
        && !name.ends_with(".monitor")
}

fn is_valid_physical_source(name: &str) -> bool {
    is_valid_physical_sink(name)
        && !name.starts_with("alsa_output")
        && !name.starts_with("bluez_output")
}

fn state_priority(state: &str) -> u8 {
    match state {
        "RUNNING" => 0,
        "IDLE" => 1,
        "SUSPENDED" => 2,
        _ => 3,
    }
}

/// Selects the highest-priority verified live physical sink.
/// Candidates are accepted IF AND ONLY IF they are valid physical sinks AND currently live.
/// Fallback prioritizes `RUNNING` > `IDLE` > `SUSPENDED` hardware (`alsa_output.`/`bluez_output.`)
/// over any other non-voicegg non-monitor sink.
fn select_physical_sink(live_sinks: &[LiveNode], candidates: &[&str]) -> Option<String> {
    for &cand in candidates {
        if is_valid_physical_sink(cand) && live_sinks.iter().any(|n| n.name == cand) {
            return Some(cand.to_string());
        }
    }

    live_sinks
        .iter()
        .filter(|n| is_valid_physical_sink(&n.name))
        .min_by_key(|n| {
            let is_hw =
                n.name.starts_with("alsa_output.") || n.name.starts_with("bluez_output.");
            let tier: u8 = if is_hw { 0 } else { 4 };
            tier + state_priority(&n.state)
        })
        .map(|n| n.name.clone())
}

/// Selects the highest-priority verified live physical source (microphone).
/// Candidates are accepted IF AND ONLY IF they are valid physical sources AND currently live.
fn select_physical_source(live_sources: &[LiveNode], candidates: &[&str]) -> Option<String> {
    for &cand in candidates {
        if is_valid_physical_source(cand) && live_sources.iter().any(|n| n.name == cand) {
            return Some(cand.to_string());
        }
    }

    live_sources
        .iter()
        .filter(|n| is_valid_physical_source(&n.name))
        .min_by_key(|n| {
            let is_hw = n.name.starts_with("alsa_input.") || n.name.starts_with("bluez_input.");
            let tier: u8 = if is_hw { 0 } else { 4 };
            tier + state_priority(&n.state)
        })
        .map(|n| n.name.clone())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct GraphState {
    original_default_sink: Option<String>,
    original_default_source: Option<String>,
    loaded_modules: Vec<u32>,
    master_output_module: Option<u32>,
    mic_input_module: Option<u32>,
    #[serde(default)]
    mic_monitor_module: Option<u32>,
    #[serde(default)]
    stream_mix_module: Option<u32>,
    #[serde(default)]
    active_hardware_sink: Option<String>,
    #[serde(default)]
    active_hardware_source: Option<String>,
    #[serde(default)]
    muted_sink_inputs: Vec<u32>,
}

/// Directed graph cycle detector to prevent audio feedback loops.
#[derive(Debug, Default, Clone)]
pub struct GraphCycleDetector {
    edges: HashMap<String, Vec<String>>,
}

impl GraphCycleDetector {
    /// Creates a new cycle detector.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks if adding a directed edge `from -> to` would create a cycle.
    #[must_use]
    pub fn would_cycle(&self, from: &str, to: &str) -> bool {
        if from == to {
            return true;
        }
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        queue.push_back(to.to_string());

        while let Some(current) = queue.pop_front() {
            if current == from {
                return true;
            }
            if visited.insert(current.clone()) {
                if let Some(neighbors) = self.edges.get(&current) {
                    for neighbor in neighbors {
                        if !visited.contains(neighbor) {
                            queue.push_back(neighbor.clone());
                        }
                    }
                }
            }
        }
        false
    }

    /// Records a directed edge.
    pub fn add_edge(&mut self, from: String, to: String) {
        self.edges.entry(from).or_default().push(to);
    }

    /// Removes one occurrence of a directed edge `from -> to`.
    pub fn remove_edge(&mut self, from: &str, to: &str) {
        if let Some(targets) = self.edges.get_mut(from) {
            if let Some(pos) = targets.iter().position(|t| t == to) {
                targets.remove(pos);
            }
            if targets.is_empty() {
                self.edges.remove(from);
            }
        }
    }

    /// Clears all recorded edges.
    pub fn clear(&mut self) {
        self.edges.clear();
    }
}

/// Manages virtual devices, hardware discovery, and audio routing inside PipeWire.
pub struct GraphManager {
    initialized: bool,
    torn_down: bool,
    state: GraphState,
    cycle_detector: GraphCycleDetector,
    loopback_edges: HashMap<u32, (String, String)>,
    capabilities: PluginCapabilities,
    filter_chains: HashMap<ChannelId, FilterChainRunner>,
    pub dsp_engine: DspEngine,
    active_hardware_sink: Option<String>,
    active_hardware_source: Option<String>,
    preferred_startup_sink: Option<String>,
    preferred_startup_source: Option<String>,
    streamer_mode: bool,
    mic_monitor_volume: u8,
    last_known_hardware: (Vec<String>, Vec<String>),
}

impl Default for GraphManager {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphManager {
    /// Creates a new uninitialized graph manager.
    #[must_use]
    pub fn new() -> Self {
        Self {
            initialized: false,
            torn_down: false,
            state: GraphState::default(),
            cycle_detector: GraphCycleDetector::new(),
            loopback_edges: HashMap::new(),
            capabilities: detect_capabilities(),
            filter_chains: HashMap::new(),
            dsp_engine: DspEngine::new(),
            active_hardware_sink: None,
            active_hardware_source: None,
            preferred_startup_sink: None,
            preferred_startup_source: None,
            streamer_mode: false,
            mic_monitor_volume: 50,
            last_known_hardware: (Vec::new(), Vec::new()),
        }
    }

    /// Pre-configures preferred physical devices and streamer mode before `setup_virtual_devices()`
    /// so virtual channels and the mic DSP worker launch with the right devices on the first pass.
    pub fn configure_startup(
        &mut self,
        preferred_output: Option<&str>,
        preferred_input: Option<&str>,
        streamer_mode: bool,
    ) {
        self.preferred_startup_sink = preferred_output
            .filter(|s| !s.is_empty() && *s != "default" && is_valid_physical_sink(s))
            .map(String::from);
        self.preferred_startup_source = preferred_input
            .filter(|s| !s.is_empty() && *s != "default" && is_valid_physical_source(s))
            .map(String::from);
        self.streamer_mode = streamer_mode;
    }

    fn state_file_path() -> Option<PathBuf> {
        secure_runtime_dir().ok().map(|dir| dir.join("modules.json"))
    }

    fn save_state(&self) {
        if let Some(path) = Self::state_file_path() {
            if let Ok(json) = serde_json::to_string_pretty(&self.state) {
                if let Err(e) = write_file_atomic(&path, &json) {
                    tracing::warn!("Failed to atomically persist graph state: {e}");
                }
            }
        }
    }

    /// Returns the currently active hardware output sink.
    #[must_use]
    pub fn active_output_sink(&self) -> Option<&str> {
        self.active_hardware_sink.as_deref()
    }

    /// Returns the currently active hardware microphone source.
    #[must_use]
    pub fn active_input_source(&self) -> Option<&str> {
        self.active_hardware_source.as_deref()
    }

    /// Returns the original system default output sink recorded at startup.
    #[must_use]
    pub fn original_default_sink(&self) -> Option<&str> {
        self.state.original_default_sink.as_deref()
    }

    /// Returns the original system default input source recorded at startup.
    #[must_use]
    pub fn original_default_source(&self) -> Option<&str> {
        self.state.original_default_source.as_deref()
    }

    /// Returns whether streamer mode is currently enabled.
    #[must_use]
    pub fn is_streamer_mode(&self) -> bool {
        self.streamer_mode
    }

    fn list_live_sinks() -> Vec<LiveNode> {
        pactl_cmd()
            .args(["list", "sinks", "short"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_short_nodes(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default()
    }

    fn list_live_sources() -> Vec<LiveNode> {
        pactl_cmd()
            .args(["list", "sources", "short"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_short_nodes(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default()
    }

    /// Terminates any orphaned `parec` or `pacat` worker processes spawned by VoiceGG
    /// belonging strictly to the current user's UID via `/proc/<pid>`.
    fn kill_orphaned_dsp_processes() {
        let Ok(my_uid) = current_process_uid() else {
            tracing::warn!("Could not determine current process UID; skipping orphan process cleanup");
            return;
        };
        let my_pid = std::process::id();

        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                let pid_str = file_name.to_string_lossy();
                if !pid_str.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let Ok(pid) = pid_str.parse::<u32>() else {
                    continue;
                };
                if pid == my_pid {
                    continue;
                }

                // Strict UID ownership filter: never signal processes owned by another user.
                let Ok(meta) = fs::metadata(entry.path()) else {
                    continue;
                };
                if meta.uid() != my_uid {
                    continue;
                }

                let comm_path = entry.path().join("comm");
                let cmdline_path = entry.path().join("cmdline");
                if let Ok(comm) = fs::read_to_string(&comm_path) {
                    let comm_trimmed = comm.trim();
                    if comm_trimmed == "parec" || comm_trimmed == "pacat" {
                        if let Ok(cmdline_bytes) = fs::read(&cmdline_path) {
                            let cmdline = String::from_utf8_lossy(&cmdline_bytes);
                            if cmdline.contains("VoiceGG") || cmdline.contains("voicegg_") {
                                let _ = Command::new("kill")
                                    .args(["-9", &pid.to_string()])
                                    .status();
                            }
                        }
                    }
                }
            }
        }
    }

    /// Emergency restoration of system audio without requiring an active `GraphManager` instance.
    /// Can be invoked by watchdog/janitor, CLI recovery, and signal crash handlers.
    pub fn emergency_restore_system_audio() {
        Self::restore_and_unload_all(None, None);
    }

    /// Removes any stale loaded VoiceGG modules from PipeWire and restores defaults.
    pub fn cleanup_stale_modules() {
        Self::restore_and_unload_all(None, None);
    }

    /// Updates WirePlumber 0.5's live `default` metadata so in-memory `WpState` immediately
    /// switches away from VoiceGG virtual devices before modules are unloaded.
    fn update_pipewire_default_metadata(phys_sink: Option<&str>, phys_source: Option<&str>) {
        if let Some(sink) = phys_sink {
            if validate_pw_node_name(sink).is_ok() {
                let json = serde_json::json!({ "name": sink }).to_string();
                let _ = pw_metadata_cmd()
                    .args([
                        "-n",
                        "default",
                        "0",
                        "default.configured.audio.sink",
                        &json,
                        "Spa:String:JSON",
                    ])
                    .output();
                let _ = pw_metadata_cmd()
                    .args([
                        "-n",
                        "default",
                        "0",
                        "default.audio.sink",
                        &json,
                        "Spa:String:JSON",
                    ])
                    .output();
            }
        }
        if let Some(source) = phys_source {
            if validate_pw_node_name(source).is_ok() {
                let json = serde_json::json!({ "name": source }).to_string();
                let _ = pw_metadata_cmd()
                    .args([
                        "-n",
                        "default",
                        "0",
                        "default.configured.audio.source",
                        &json,
                        "Spa:String:JSON",
                    ])
                    .output();
                let _ = pw_metadata_cmd()
                    .args([
                        "-n",
                        "default",
                        "0",
                        "default.audio.source",
                        &json,
                        "Spa:String:JSON",
                    ])
                    .output();
            }
        }
    }

    /// Clears stale per-node `target.object` / `target.node` metadata keys for a specific object ID.
    fn clear_node_target_metadata(obj_id: u32) {
        let id_str = obj_id.to_string();
        let _ = pw_metadata_cmd()
            .args(["-n", "default", "-d", &id_str, "target.object"])
            .output();
        let _ = pw_metadata_cmd()
            .args(["-n", "default", "-d", &id_str, "target.node"])
            .output();
    }

    /// Scans live `pw-metadata -n default` and deletes any stale `target.object` or `target.node`
    /// entries still referencing VoiceGG sinks/sources.
    fn clear_stale_voicegg_target_metadata() {
        let Ok(output) = pw_metadata_cmd().args(["-n", "default"]).output() else {
            return;
        };
        if !output.status.success() {
            return;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if !line.contains("voicegg_") && !line.contains("VoiceGG") {
                continue;
            }
            let key = if line.contains("key:'target.object'") {
                Some("target.object")
            } else if line.contains("key:'target.node'") {
                Some("target.node")
            } else {
                None
            };
            if let Some(k) = key {
                if let Some(rest) = line.split("id:").nth(1) {
                    if let Some(id_str) = rest.split_whitespace().next() {
                        if let Ok(obj_id) = id_str.parse::<u32>() {
                            let _ = pw_metadata_cmd()
                                .args(["-n", "default", "-d", &obj_id.to_string(), k])
                                .output();
                        }
                    }
                }
            }
        }
    }

    /// 5-layer Chrome-safe restoration pipeline:
    /// 1. Resolve verified live physical sink and source.
    /// 2. Update PulseAudio defaults AND WirePlumber 0.5 live `pw-metadata` FIRST.
    /// 3. Migrate all active user sink-inputs & source-outputs (with retry + Chrome un-wedge +
    ///    clearing per-node `target.object`/`target.node` metadata) and wait 120ms for WirePlumber.
    /// 4. Kill UID-filtered orphaned VoiceGG `parec`/`pacat` processes.
    /// 5. Unload all VoiceGG modules in reverse order + final sweep.
    /// 6. Reset `clock.force-quantum` to `0`.
    /// 7. Atomically scrub WirePlumber persistent `default-nodes` and `stream-properties`.
    fn restore_and_unload_all(preferred_sink: Option<&str>, preferred_source: Option<&str>) {
        // Read saved state up front so we have loaded_modules and voicegg-muted stream IDs
        let state_path = Self::state_file_path();
        let saved_state: Option<GraphState> = state_path
            .as_ref()
            .filter(|p| p.exists())
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|c| serde_json::from_str::<GraphState>(&c).ok());

        let voicegg_muted_streams: HashSet<u32> = saved_state
            .as_ref()
            .map(|s| s.muted_sink_inputs.iter().copied().collect())
            .unwrap_or_default();

        // 1. Resolve verified live connected physical sink and source
        let phys_sink = Self::resolve_physical_sink(preferred_sink);
        let phys_source = Self::resolve_physical_source(preferred_source);

        // 2. Set system defaults AND live WirePlumber 0.5 metadata FIRST so WirePlumber
        //    never redirects streams onto dying virtual sinks
        if let Some(ref sink) = phys_sink {
            if validate_pw_node_name(sink).is_ok() {
                tracing::info!("Restoring system default sink to '{}'", sink);
                let _ = pactl_cmd().args(["set-default-sink", sink]).output();
            }
        }
        if let Some(ref source) = phys_source {
            if validate_pw_node_name(source).is_ok() {
                tracing::info!("Restoring system default source to '{}'", source);
                let _ = pactl_cmd().args(["set-default-source", source]).output();
            }
        }
        Self::update_pipewire_default_metadata(phys_sink.as_deref(), phys_source.as_deref());

        // 3. Migrate ALL active user sink-inputs & source-outputs BEFORE unloading modules
        let mut migrated_any = false;
        if let Some(ref sink) = phys_sink {
            if Self::migrate_sink_inputs_to(sink, &voicegg_muted_streams) {
                migrated_any = true;
            }
        }
        if let Some(ref source) = phys_source {
            if Self::migrate_source_outputs_to(source) {
                migrated_any = true;
            }
        }
        Self::clear_stale_voicegg_target_metadata();

        // Wait 120ms so PipeWire/WirePlumber finishes re-linking Chrome/browser nodes to physical
        // hardware before virtual sinks are destroyed.
        if migrated_any || phys_sink.is_some() || phys_source.is_some() {
            std::thread::sleep(Duration::from_millis(120));
        }

        // 4. Kill any orphaned VoiceGG parec/pacat processes (strictly UID-filtered)
        Self::kill_orphaned_dsp_processes();

        // 5. Unload all VoiceGG modules in reverse order + final sweep
        if let Some(ref old_state) = saved_state {
            for &id in old_state.loaded_modules.iter().rev() {
                let _ = pactl_cmd()
                    .args(["unload-module", &id.to_string()])
                    .output();
            }
        }
        if let Some(ref sp) = state_path {
            let _ = fs::remove_file(sp);
        }

        if let Ok(output) = pactl_cmd().args(["list", "modules", "short"]).output() {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if line.contains("voicegg_") || line.contains("VoiceGG") {
                    if let Some(id_str) = line.split('\t').next() {
                        if let Ok(id) = id_str.trim().parse::<u32>() {
                            tracing::info!("Sweep: unloading orphaned module {id}");
                            let _ = pactl_cmd()
                                .args(["unload-module", &id.to_string()])
                                .output();
                        }
                    }
                }
            }
        }

        // 6. Reset PipeWire clock quantum override
        let _ = pw_metadata_cmd()
            .args(["-n", "settings", "0", "clock.force-quantum", "0"])
            .output();

        // 7. Atomically scrub WirePlumber persistent state
        Self::scrub_wireplumber_state(phys_sink.as_deref(), phys_source.as_deref());
    }

    /// Resolves a genuine, CURRENTLY CONNECTED physical hardware sink that does not belong to VoiceGG.
    fn resolve_physical_sink(preferred: Option<&str>) -> Option<String> {
        let live_sinks = Self::list_live_sinks();
        if live_sinks.is_empty() {
            return None;
        }

        let mut owned_candidates: Vec<String> = Vec::new();
        if let Some(pref) = preferred {
            owned_candidates.push(pref.to_string());
        }

        if let Some(state_path) = Self::state_file_path() {
            if let Ok(content) = fs::read_to_string(&state_path) {
                if let Ok(state) = serde_json::from_str::<GraphState>(&content) {
                    if let Some(sink) = state.active_hardware_sink {
                        owned_candidates.push(sink);
                    }
                    if let Some(sink) = state.original_default_sink {
                        owned_candidates.push(sink);
                    }
                }
            }
        }

        if let Ok(out) = pactl_cmd().arg("get-default-sink").output() {
            if out.status.success() {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !name.is_empty() {
                    owned_candidates.push(name);
                }
            }
        }

        let cand_refs: Vec<&str> = owned_candidates.iter().map(String::as_str).collect();
        select_physical_sink(&live_sinks, &cand_refs)
    }

    /// Resolves a genuine, CURRENTLY CONNECTED physical hardware source (mic) that does not belong to VoiceGG.
    fn resolve_physical_source(preferred: Option<&str>) -> Option<String> {
        let live_sources = Self::list_live_sources();
        if live_sources.is_empty() {
            return None;
        }

        let mut owned_candidates: Vec<String> = Vec::new();
        if let Some(pref) = preferred {
            owned_candidates.push(pref.to_string());
        }

        if let Some(state_path) = Self::state_file_path() {
            if let Ok(content) = fs::read_to_string(&state_path) {
                if let Ok(state) = serde_json::from_str::<GraphState>(&content) {
                    if let Some(src) = state.active_hardware_source {
                        owned_candidates.push(src);
                    }
                    if let Some(src) = state.original_default_source {
                        owned_candidates.push(src);
                    }
                }
            }
        }

        if let Ok(out) = pactl_cmd().arg("get-default-source").output() {
            if out.status.success() {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !name.is_empty() {
                    owned_candidates.push(name);
                }
            }
        }

        let cand_refs: Vec<&str> = owned_candidates.iter().map(String::as_str).collect();
        select_physical_source(&live_sources, &cand_refs)
    }

    /// Detects whether a sink-input or source-output block belongs to internal VoiceGG workers/loopbacks.
    fn is_internal_stream_block(block: &str) -> bool {
        let lower = block.to_ascii_lowercase();
        lower.contains("media.role = \"filter\"")
            || lower.contains("node.link-group = \"loopback-")
            || lower.contains("voicegg_loopback_")
            || lower.contains("application.process.binary = \"pacat\"")
            || lower.contains("application.process.binary = \"parec\"")
            || lower.contains("application.name = \"voicegg")
    }

    /// Moves all active user sink inputs attached to VoiceGG sinks back to the verified physical sink,
    /// retrying once on transient failure, clearing stale `target.object`/`target.node` metadata,
    /// and un-wedging accidentally muted/zeroed Chrome/Chromium streams.
    fn migrate_sink_inputs_to(
        target_sink: &str,
        voicegg_muted_streams: &HashSet<u32>,
    ) -> bool {
        if validate_pw_node_name(target_sink).is_err() {
            return false;
        }
        let mut migrated_any = false;
        let sink_map = Self::get_sink_id_to_name_map();
        if let Ok(output) = pactl_cmd().args(["list", "sink-inputs"]).output() {
            let text = String::from_utf8_lossy(&output.stdout);
            for block in text.split("Sink Input #") {
                if block.trim().is_empty() || Self::is_internal_stream_block(block) {
                    continue;
                }
                let mut input_id: u32 = 0;
                let mut input_sink = String::new();
                let mut object_id: Option<u32> = None;
                let mut is_muted = false;
                let mut is_zero_volume = false;
                let mut app_name = String::new();
                let mut binary_name = String::new();

                if let Some(first_line) = block.lines().next() {
                    input_id = first_line.trim().parse().unwrap_or(0);
                }

                for line in block.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("Sink: ") {
                        let s_str = trimmed.trim_start_matches("Sink: ").trim();
                        if let Ok(s_id) = s_str.parse::<u32>() {
                            input_sink = sink_map
                                .get(&s_id)
                                .cloned()
                                .unwrap_or_else(|| s_str.to_string());
                        } else {
                            input_sink = s_str.to_string();
                        }
                    } else if trimmed == "Mute: yes" {
                        is_muted = true;
                    } else if trimmed.starts_with("Volume: ") {
                        // Detect completely zeroed volume (e.g. "0 /   0% / -inf dB")
                        let has_nonzero_pct = trimmed.split('/').any(|part| {
                            let p = part.trim();
                            p.ends_with('%')
                                && p.trim_end_matches('%')
                                    .trim()
                                    .parse::<u32>()
                                    .is_ok_and(|v| v > 0)
                        });
                        if !has_nonzero_pct && trimmed.contains('%') {
                            is_zero_volume = true;
                        }
                    } else if trimmed.starts_with("object.id = \"") {
                        let oid_str = trimmed
                            .trim_start_matches("object.id = \"")
                            .trim_end_matches('"');
                        object_id = oid_str.parse::<u32>().ok();
                    } else if trimmed.starts_with("application.name = \"") {
                        app_name = trimmed
                            .trim_start_matches("application.name = \"")
                            .trim_end_matches('"')
                            .to_string();
                    } else if trimmed.starts_with("application.process.binary = \"") {
                        binary_name = trimmed
                            .trim_start_matches("application.process.binary = \"")
                            .trim_end_matches('"')
                            .to_string();
                    }
                }

                if input_id > 0
                    && (input_sink.starts_with("voicegg_")
                        || input_sink.contains("voicegg_")
                        || block.contains("voicegg_sink_"))
                {
                    tracing::info!(
                        "Migrating sink-input {} ({}) from '{}' to '{}'",
                        input_id,
                        app_name,
                        input_sink,
                        target_sink
                    );
                    let id_str = input_id.to_string();
                    let moved = match pactl_cmd()
                        .args(["move-sink-input", &id_str, target_sink])
                        .output()
                    {
                        Ok(out) if out.status.success() => true,
                        _ => {
                            std::thread::sleep(Duration::from_millis(25));
                            pactl_cmd()
                                .args(["move-sink-input", &id_str, target_sink])
                                .output()
                                .is_ok_and(|out| out.status.success())
                        }
                    };
                    if moved {
                        migrated_any = true;
                    } else {
                        tracing::warn!(
                            "Failed to migrate sink-input {} to '{}' after retry",
                            input_id,
                            target_sink
                        );
                    }

                    // Clear stale per-node target.object / target.node metadata
                    if let Some(oid) = object_id {
                        Self::clear_node_target_metadata(oid);
                    }

                    // Un-wedge streams muted by VoiceGG or Chrome/Chromium wedged at Mute:yes + 0%
                    let app_lower = app_name.to_ascii_lowercase();
                    let bin_lower = binary_name.to_ascii_lowercase();
                    let is_chromium = bin_lower.contains("chrome")
                        || bin_lower.contains("chromium")
                        || bin_lower.contains("brave")
                        || app_lower.contains("chrome")
                        || app_lower.contains("chromium")
                        || app_lower.contains("brave");

                    let muted_by_voicegg = voicegg_muted_streams.contains(&input_id);
                    if muted_by_voicegg {
                        tracing::info!(
                            "Unmuting sink-input {} previously muted by VoiceGG",
                            input_id
                        );
                        let _ = pactl_cmd()
                            .args(["set-sink-input-mute", &id_str, "0"])
                            .output();
                    } else if is_chromium && is_muted && is_zero_volume {
                        tracing::info!(
                            "Un-wedging Chromium sink-input {} stuck at Mute:yes / 0%",
                            input_id
                        );
                        let _ = pactl_cmd()
                            .args(["set-sink-input-mute", &id_str, "0"])
                            .output();
                        let _ = pactl_cmd()
                            .args(["set-sink-input-volume", &id_str, "100%"])
                            .output();
                    }
                }
            }
        }
        migrated_any
    }

    /// Moves all active user source outputs attached to VoiceGG sources back to the verified physical source.
    fn migrate_source_outputs_to(target_source: &str) -> bool {
        if validate_pw_node_name(target_source).is_err() {
            return false;
        }
        let mut migrated_any = false;
        let source_map = Self::get_source_id_to_name_map();
        if let Ok(output) = pactl_cmd().args(["list", "source-outputs"]).output() {
            let text = String::from_utf8_lossy(&output.stdout);
            for block in text.split("Source Output #") {
                if block.trim().is_empty() || Self::is_internal_stream_block(block) {
                    continue;
                }
                let mut output_id: u32 = 0;
                let mut output_source = String::new();
                let mut object_id: Option<u32> = None;

                if let Some(first_line) = block.lines().next() {
                    output_id = first_line.trim().parse().unwrap_or(0);
                }

                for line in block.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("Source: ") {
                        let s_str = trimmed.trim_start_matches("Source: ").trim();
                        if let Ok(s_id) = s_str.parse::<u32>() {
                            output_source = source_map
                                .get(&s_id)
                                .cloned()
                                .unwrap_or_else(|| s_str.to_string());
                        } else {
                            output_source = s_str.to_string();
                        }
                    } else if trimmed.starts_with("object.id = \"") {
                        let oid_str = trimmed
                            .trim_start_matches("object.id = \"")
                            .trim_end_matches('"');
                        object_id = oid_str.parse::<u32>().ok();
                    }
                }

                if output_id > 0
                    && (output_source.starts_with("voicegg_")
                        || output_source.contains("voicegg_")
                        || block.contains("voicegg_source_"))
                {
                    tracing::info!(
                        "Migrating source-output {} from '{}' to '{}'",
                        output_id,
                        output_source,
                        target_source
                    );
                    let id_str = output_id.to_string();
                    let moved = match pactl_cmd()
                        .args(["move-source-output", &id_str, target_source])
                        .output()
                    {
                        Ok(out) if out.status.success() => true,
                        _ => {
                            std::thread::sleep(Duration::from_millis(25));
                            pactl_cmd()
                                .args(["move-source-output", &id_str, target_source])
                                .output()
                                .is_ok_and(|out| out.status.success())
                        }
                    };
                    if moved {
                        migrated_any = true;
                    } else {
                        tracing::warn!(
                            "Failed to migrate source-output {} to '{}' after retry",
                            output_id,
                            target_source
                        );
                    }

                    if let Some(oid) = object_id {
                        Self::clear_node_target_metadata(oid);
                    }
                }
            }
        }
        migrated_any
    }

    /// Scrubs WirePlumber's persistent state files (`stream-properties` and `default-nodes`)
    /// removing any target overrides pointing to VoiceGG virtual sinks/sources.
    /// Returns early without touching `/tmp` if user state/home directory cannot be resolved.
    pub fn scrub_wireplumber_state(phys_sink: Option<&str>, phys_source: Option<&str>) {
        let Some(base_dir) =
            dirs::state_dir().or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))
        else {
            tracing::warn!(
                "Neither XDG_STATE_HOME nor HOME resolved; skipping WirePlumber state scrub"
            );
            return;
        };
        let wp_dir = base_dir.join("wireplumber");
        Self::scrub_wireplumber_in_dir(&wp_dir, phys_sink, phys_source);
    }

    /// Atomically scrubs WirePlumber state files in a specified directory (skips write if unchanged).
    pub fn scrub_wireplumber_in_dir(
        wp_dir: &Path,
        phys_sink: Option<&str>,
        phys_source: Option<&str>,
    ) {
        if !wp_dir.exists() {
            return;
        }

        let safe_sink = phys_sink.filter(|s| is_valid_physical_sink(s));
        let safe_source = phys_source.filter(|s| is_valid_physical_source(s));

        // 1. Scrub default-nodes
        let default_nodes_path = wp_dir.join("default-nodes");
        if default_nodes_path.exists() {
            if let Ok(content) = fs::read_to_string(&default_nodes_path) {
                let mut cleaned_lines = Vec::new();
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("default.configured.audio.sink=") {
                        if trimmed.contains("voicegg_") || trimmed.contains("VoiceGG") {
                            if let Some(sink) = safe_sink {
                                cleaned_lines.push(format!("default.configured.audio.sink={sink}"));
                            }
                        } else {
                            cleaned_lines.push(line.to_string());
                        }
                    } else if trimmed.starts_with("default.configured.audio.source=") {
                        if trimmed.contains("voicegg_") || trimmed.contains("VoiceGG") {
                            if let Some(src) = safe_source {
                                cleaned_lines
                                    .push(format!("default.configured.audio.source={src}"));
                            }
                        } else {
                            cleaned_lines.push(line.to_string());
                        }
                    } else if trimmed.contains("voicegg_") || trimmed.contains("VoiceGG") {
                        // Drop any numbered or extra voicegg defaults (e.g. default.configured.audio.sink.0=voicegg_sink_game)
                        continue;
                    } else {
                        cleaned_lines.push(line.to_string());
                    }
                }
                let new_content = if cleaned_lines.is_empty() {
                    String::new()
                } else {
                    cleaned_lines.join("\n") + "\n"
                };
                if new_content != content {
                    let _ = write_file_atomic(&default_nodes_path, &new_content);
                }
            }
        }

        // 2. Scrub stream-properties
        let stream_props_path = wp_dir.join("stream-properties");
        if stream_props_path.exists() {
            if let Ok(content) = fs::read_to_string(&stream_props_path) {
                let mut cleaned_lines = Vec::new();
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty()
                        || trimmed.starts_with('[')
                        || trimmed.starts_with('#')
                        || trimmed.starts_with(';')
                    {
                        cleaned_lines.push(line.to_string());
                        continue;
                    }

                    if let Some((key, val)) = trimmed.split_once('=') {
                        // If the key is for a VoiceGG device itself, drop it entirely
                        if key.contains("voicegg_") || key.contains("VoiceGG") {
                            continue;
                        }

                        // If the value JSON contains voicegg, scrub target / target.object / target.node
                        if val.contains("voicegg_") || val.contains("VoiceGG") {
                            if let Ok(mut json_val) = serde_json::from_str::<serde_json::Value>(val)
                            {
                                if let Some(obj) = json_val.as_object_mut() {
                                    for prop in ["target", "target.object", "target.node"] {
                                        let points_to_voicegg = obj
                                            .get(prop)
                                            .and_then(|t| t.as_str())
                                            .is_some_and(|t| {
                                                t.contains("voicegg_") || t.contains("VoiceGG")
                                            });
                                        if points_to_voicegg {
                                            obj.remove(prop);
                                        }
                                    }
                                }
                                if let Ok(compact_json) = serde_json::to_string(&json_val) {
                                    cleaned_lines.push(format!("{key}={compact_json}"));
                                    continue;
                                }
                            }
                        }

                        cleaned_lines.push(line.to_string());
                    } else {
                        cleaned_lines.push(line.to_string());
                    }
                }
                let new_content = if cleaned_lines.is_empty() {
                    String::new()
                } else {
                    cleaned_lines.join("\n") + "\n"
                };
                if new_content != content {
                    let _ = write_file_atomic(&stream_props_path, &new_content);
                }
            }
        }
    }

    /// Initializes PipeWire connection and cleans up any old dangling modules.
    pub fn init(&mut self) -> Result<()> {
        pipewire::init();
        Self::cleanup_stale_modules();
        self.initialized = true;
        Ok(())
    }

    fn load_null_sink(&mut self, name: &str, desc: &str, is_source: bool) -> Result<u32> {
        validate_node_name(name)?;
        validate_description(desc)?;

        let prop_arg = if is_source {
            format!("sink_properties=\"media.class='Audio/Source/Virtual' device.description='{desc}'\"")
        } else {
            format!("sink_properties=\"device.description='{desc}'\"")
        };
        let name_arg = format!("sink_name={name}");

        let output = pactl_cmd()
            .args(["load-module", "module-null-sink", &name_arg, &prop_arg])
            .output()
            .map_err(|e| PwError::Generic(format!("Failed to execute pactl load-module: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(PwError::Generic(format!(
                "Failed to create virtual device '{name}': {err}"
            )));
        }

        let out_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let module_id: u32 = out_str.parse().map_err(|_| {
            PwError::Generic(format!("pactl did not return a valid module ID: {out_str}"))
        })?;

        self.state.loaded_modules.push(module_id);
        self.save_state();
        Ok(module_id)
    }

    fn load_remap_source(&mut self, master: &str, name: &str, desc: &str) -> Result<u32> {
        validate_node_name(master)?;
        validate_node_name(name)?;
        validate_description(desc)?;

        let master_arg = format!("master={master}");
        let name_arg = format!("source_name={name}");
        let prop_arg = format!("source_properties=\"device.description='{desc}'\"");

        let output = pactl_cmd()
            .args([
                "load-module",
                "module-remap-source",
                &master_arg,
                &name_arg,
                &prop_arg,
            ])
            .output()
            .map_err(|e| {
                PwError::Generic(format!(
                    "Failed to execute pactl load-module remap-source: {e}"
                ))
            })?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(PwError::Generic(format!(
                "Failed to create virtual remap source '{name}': {err}"
            )));
        }

        let out_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let module_id: u32 = out_str.parse().map_err(|_| {
            PwError::Generic(format!("pactl did not return a valid module ID: {out_str}"))
        })?;

        self.state.loaded_modules.push(module_id);
        self.save_state();
        Ok(module_id)
    }

    fn load_loopback(&mut self, source: &str, sink: &str, node_name: &str) -> Result<u32> {
        validate_node_name(source)?;
        validate_node_name(sink)?;
        validate_node_name(node_name)?;

        // SAFETY GUARD: Check for cycles before creating loopback
        if self.cycle_detector.would_cycle(source, sink) {
            return Err(PwError::Generic(format!(
                "Feedback loop prevented: linking '{source}' to '{sink}' would create an audio feedback loop"
            )));
        }

        let src_arg = format!("source={source}");
        let sink_arg = format!("sink={sink}");
        // Keep media.role='filter' and node.name so UI/router filters hide internal loopback,
        // without setting node.passive='true' which prevents PipeWire from waking the physical DAC.
        let sink_input_props =
            format!("sink_input_properties=\"media.role='filter' node.name='{node_name}'\"");
        let source_output_props =
            format!("source_output_properties=\"media.role='filter' node.name='{node_name}'\"");

        let output = pactl_cmd()
            .args([
                "load-module",
                "module-loopback",
                &src_arg,
                &sink_arg,
                "latency_msec=5",
                "sink_dont_move=true",
                "source_dont_move=true",
                &sink_input_props,
                &source_output_props,
            ])
            .output()
            .map_err(|e| PwError::Generic(format!("Failed to execute pactl load-module: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(PwError::Generic(format!(
                "Failed to link '{source}' to '{sink}': {err}"
            )));
        }

        let out_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let module_id: u32 = out_str.parse().map_err(|_| {
            PwError::Generic(format!("pactl did not return a valid module ID: {out_str}"))
        })?;

        self.cycle_detector
            .add_edge(source.to_string(), sink.to_string());
        self.loopback_edges
            .insert(module_id, (source.to_string(), sink.to_string()));
        self.state.loaded_modules.push(module_id);
        self.save_state();
        Ok(module_id)
    }

    fn unload_module_tracked(&mut self, mod_id: u32) {
        let _ = pactl_cmd()
            .args(["unload-module", &mod_id.to_string()])
            .output();
        self.state.loaded_modules.retain(|&id| id != mod_id);
        if let Some((from, to)) = self.loopback_edges.remove(&mod_id) {
            self.cycle_detector.remove_edge(&from, &to);
        }
    }

    fn snapshot_hardware_devices(
        live_sinks: &[LiveNode],
        live_sources: &[LiveNode],
    ) -> (Vec<String>, Vec<String>) {
        let mut sinks: Vec<String> = live_sinks
            .iter()
            .filter(|n| is_valid_physical_sink(&n.name))
            .map(|n| n.name.clone())
            .collect();
        sinks.sort();

        let mut sources: Vec<String> = live_sources
            .iter()
            .filter(|n| is_valid_physical_source(&n.name))
            .map(|n| n.name.clone())
            .collect();
        sources.sort();

        (sinks, sources)
    }

    /// Sets up all VoiceGG virtual sinks, sources, DSP workers, and internal master loopback link.
    pub fn setup_virtual_devices(&mut self) -> Result<()> {
        tracing::info!("Creating VoiceGG virtual channels in PipeWire...");
        self.torn_down = false;
        self.initialized = true;

        let live_sinks = Self::list_live_sinks();
        let live_sources = Self::list_live_sources();
        self.last_known_hardware = Self::snapshot_hardware_devices(&live_sinks, &live_sources);

        // 1. Detect and verify live physical default sink
        let system_default_sink = pactl_cmd()
            .arg("get-default-sink")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| is_valid_physical_sink(s) && live_sinks.iter().any(|n| n.name == *s));

        if self.state.original_default_sink.is_none()
            || !self
                .state
                .original_default_sink
                .as_deref()
                .is_some_and(|s| live_sinks.iter().any(|n| n.name == s))
        {
            let mut cands: Vec<&str> = Vec::new();
            if let Some(ref sys) = system_default_sink {
                cands.push(sys.as_str());
            }
            if let Some(found) = select_physical_sink(&live_sinks, &cands) {
                self.state.original_default_sink = Some(found);
            }
        }

        {
            let mut active_cands: Vec<&str> = Vec::new();
            if let Some(ref pref) = self.preferred_startup_sink {
                active_cands.push(pref.as_str());
            }
            if let Some(ref cur) = self.active_hardware_sink {
                active_cands.push(cur.as_str());
            }
            if let Some(ref orig) = self.state.original_default_sink {
                active_cands.push(orig.as_str());
            }
            if let Some(ref sys) = system_default_sink {
                active_cands.push(sys.as_str());
            }
            if let Some(verified_sink) = select_physical_sink(&live_sinks, &active_cands) {
                tracing::info!("Selected verified live physical sink: {}", verified_sink);
                self.active_hardware_sink = Some(verified_sink.clone());
                self.state.active_hardware_sink = Some(verified_sink);
            }
        }

        // Detect and verify live physical default source
        let system_default_source = pactl_cmd()
            .arg("get-default-source")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| is_valid_physical_source(s) && live_sources.iter().any(|n| n.name == *s));

        if self.state.original_default_source.is_none()
            || !self
                .state
                .original_default_source
                .as_deref()
                .is_some_and(|s| live_sources.iter().any(|n| n.name == s))
        {
            let mut cands: Vec<&str> = Vec::new();
            if let Some(ref sys) = system_default_source {
                cands.push(sys.as_str());
            }
            if let Some(found) = select_physical_source(&live_sources, &cands) {
                self.state.original_default_source = Some(found);
            }
        }

        {
            let mut active_cands: Vec<&str> = Vec::new();
            if let Some(ref pref) = self.preferred_startup_source {
                active_cands.push(pref.as_str());
            }
            if let Some(ref cur) = self.active_hardware_source {
                active_cands.push(cur.as_str());
            }
            if let Some(ref orig) = self.state.original_default_source {
                active_cands.push(orig.as_str());
            }
            if let Some(ref sys) = system_default_source {
                active_cands.push(sys.as_str());
            }
            if let Some(verified_source) = select_physical_source(&live_sources, &active_cands) {
                tracing::info!("Selected verified live physical source: {}", verified_source);
                self.active_hardware_source = Some(verified_source.clone());
                self.state.active_hardware_source = Some(verified_source);
            }
        }

        // 2. Create the virtual sinks reliably using load_null_sink
        self.load_null_sink("voicegg_sink_master", "VoiceGG Master Output", false)?;
        self.load_null_sink("voicegg_sink_game", "VoiceGG Game Audio", false)?;
        self.load_null_sink("voicegg_sink_chat", "VoiceGG Voice Chat", false)?;
        self.load_null_sink("voicegg_sink_media", "VoiceGG Media Audio", false)?;
        self.load_null_sink("voicegg_sink_aux", "VoiceGG Aux Audio", false)?;

        // Virtual Microphone: dedicated isolated playback sink + remap-source
        self.load_null_sink("voicegg_mic_sink", "VoiceGG Microphone Internal Sink", false)?;
        self.load_remap_source(
            "voicegg_mic_sink.monitor",
            "voicegg_source_mic",
            "VoiceGG Processed Microphone",
        )?;

        // Single-Stage Volume Law: pin all virtual channel sinks and mic source at unity 100%
        // so DSP workers perform the single clean linear volume scaling without double attenuation.
        for sink_name in [
            "voicegg_sink_game",
            "voicegg_sink_chat",
            "voicegg_sink_media",
            "voicegg_sink_aux",
            "voicegg_mic_sink",
        ] {
            let _ = pactl_cmd()
                .args(["set-sink-volume", sink_name, "100%"])
                .output();
            let _ = pactl_cmd()
                .args(["set-sink-mute", sink_name, "0"])
                .output();
        }
        let _ = pactl_cmd()
            .args(["set-source-volume", "voicegg_source_mic", "100%"])
            .output();
        let _ = pactl_cmd()
            .args(["set-source-mute", "voicegg_source_mic", "0"])
            .output();

        // Only create stream mix if streamer_mode is true
        if self.streamer_mode {
            self.load_null_sink(
                "voicegg_stream_mix_sink",
                "VoiceGG Stream Mix Internal Sink",
                false,
            )?;
            let mod_id = self.load_remap_source(
                "voicegg_stream_mix_sink.monitor",
                "voicegg_source_stream_mix",
                "VoiceGG Stream Mix",
            )?;
            self.state.stream_mix_module = Some(mod_id);
            let _ = pactl_cmd()
                .args(["set-sink-volume", "voicegg_stream_mix_sink", "100%"])
                .output();
        }

        // 3. Link voicegg_sink_master.monitor to active hardware sink with loopback
        let target_sink = self
            .active_hardware_sink
            .as_ref()
            .or(self.state.original_default_sink.as_ref())
            .cloned();

        if let Some(sink) = target_sink {
            tracing::info!("Connecting VoiceGG Master to physical sink '{}'", sink);
            if let Ok(id) = self.load_loopback(
                "voicegg_sink_master.monitor",
                &sink,
                "voicegg_loopback_master",
            ) {
                self.state.master_output_module = Some(id);
            }
        }

        // 4. Initialize dsp_engine, bind sidetone/mic-test sink, and spawn stereo DSP workers
        self.dsp_engine = DspEngine::new();
        self.dsp_engine
            .set_mic_monitor_sink(self.active_hardware_sink.clone());

        for ch in [
            ChannelId::Game,
            ChannelId::Chat,
            ChannelId::Media,
            ChannelId::Aux,
        ] {
            let src = format!("{}.monitor", ch.pipewire_node_name());
            self.dsp_engine
                .spawn_playback_worker(ch, &src, "voicegg_sink_master");
        }

        // 5. Spawn mic capture DSP worker directly to isolated voicegg_mic_sink with verified physical source
        let physical_source = self
            .active_hardware_source
            .as_ref()
            .or(self.state.original_default_source.as_ref())
            .cloned();

        self.dsp_engine
            .spawn_mic_worker(physical_source.as_deref(), Some("voicegg_mic_sink"));

        // 6. Set VoiceGG as system default sink & source for instant routing
        let _ = pactl_cmd()
            .args(["set-default-sink", "voicegg_sink_game"])
            .output();
        let _ = pactl_cmd()
            .args(["set-default-source", "voicegg_source_mic"])
            .output();

        self.save_state();
        tracing::info!(
            "VoiceGG virtual devices created reliably. System defaults updated to VoiceGG."
        );
        Ok(())
    }

    /// Destroys all VoiceGG virtual devices and restores original default audio devices.
    /// Guarded so duplicate teardown invocations are safe no-ops until `setup_virtual_devices()` runs again.
    pub fn teardown_virtual_devices(&mut self) -> Result<()> {
        if self.torn_down {
            tracing::debug!("VoiceGG virtual devices already torn down; skipping duplicate call");
            return Ok(());
        }
        self.torn_down = true;
        tracing::info!("Tearing down VoiceGG virtual devices...");

        // 1. Stop mic test & all DSP engine workers first so parec/pacat streams close cleanly
        self.dsp_engine.stop_mic_test();
        self.dsp_engine.set_mic_monitor(false, self.mic_monitor_volume);
        self.dsp_engine.stop_all();

        // 2. Clear filter chains
        self.filter_chains.clear();

        // 3. Run unified 5-layer Chrome-safe restoration pipeline
        let pref_sink = self
            .active_hardware_sink
            .as_deref()
            .or(self.state.original_default_sink.as_deref());
        let pref_source = self
            .active_hardware_source
            .as_deref()
            .or(self.state.original_default_source.as_deref());

        Self::restore_and_unload_all(pref_sink, pref_source);

        self.state.loaded_modules.clear();
        self.state.master_output_module = None;
        self.state.mic_input_module = None;
        self.state.mic_monitor_module = None;
        self.state.stream_mix_module = None;
        self.state.muted_sink_inputs.clear();
        self.cycle_detector.clear();
        self.loopback_edges.clear();

        tracing::info!("VoiceGG teardown complete. System audio restored to original state.");
        Ok(())
    }

    /// Resets internal module tracking after an external PipeWire daemon restart
    /// so `setup_virtual_devices()` can rebuild the graph cleanly.
    pub fn reset_for_pipewire_restart(&mut self) {
        self.dsp_engine.stop_mic_test();
        self.dsp_engine.stop_all();
        self.filter_chains.clear();
        self.state.loaded_modules.clear();
        self.state.master_output_module = None;
        self.state.mic_input_module = None;
        self.state.mic_monitor_module = None;
        self.state.stream_mix_module = None;
        self.cycle_detector.clear();
        self.loopback_edges.clear();
        self.torn_down = false;
    }

    /// Checks whether essential VoiceGG virtual sinks/sources are still alive in PipeWire
    /// and whether the connected physical hardware device set has changed (hotplug/unplug).
    /// Returns `(virtual_sinks_alive, hardware_changed)`.
    pub fn check_health_and_devices(&mut self) -> (bool, bool) {
        if self.torn_down {
            return (false, false);
        }

        let live_sinks = Self::list_live_sinks();
        let live_sources = Self::list_live_sources();

        let required_sinks = [
            "voicegg_sink_master",
            "voicegg_sink_game",
            "voicegg_sink_chat",
            "voicegg_sink_media",
            "voicegg_sink_aux",
            "voicegg_mic_sink",
        ];

        let mut virtual_sinks_alive = required_sinks
            .iter()
            .all(|req| live_sinks.iter().any(|n| n.name == *req))
            && live_sources
                .iter()
                .any(|n| n.name == "voicegg_source_mic");

        if self.streamer_mode && virtual_sinks_alive {
            virtual_sinks_alive = live_sinks
                .iter()
                .any(|n| n.name == "voicegg_stream_mix_sink")
                && live_sources
                    .iter()
                    .any(|n| n.name == "voicegg_source_stream_mix");
        }

        let current_hw = Self::snapshot_hardware_devices(&live_sinks, &live_sources);
        let active_sink_missing = self
            .active_hardware_sink
            .as_deref()
            .is_some_and(|s| !live_sinks.iter().any(|n| n.name == s));
        let active_source_missing = self
            .active_hardware_source
            .as_deref()
            .is_some_and(|s| !live_sources.iter().any(|n| n.name == s));

        let hardware_changed =
            current_hw != self.last_known_hardware || active_sink_missing || active_source_missing;

        if current_hw != self.last_known_hardware {
            self.last_known_hardware = current_hw;
        }

        (virtual_sinks_alive, hardware_changed)
    }

    /// Reconciles active hardware output/input devices after hotplug or unplug events:
    /// - Restores `preferred_output` / `preferred_input` automatically if reconnected.
    /// - Seamlessly fails over to a verified connected physical device if the active device vanished.
    pub fn reconcile_hardware_devices(
        &mut self,
        preferred_output: Option<&str>,
        preferred_input: Option<&str>,
    ) {
        let live_sinks = Self::list_live_sinks();
        let live_sources = Self::list_live_sources();

        // Output sink reconciliation
        let pref_sink = preferred_output
            .filter(|s| !s.is_empty() && *s != "default" && is_valid_physical_sink(s));
        let pref_sink_live = pref_sink.is_some_and(|p| live_sinks.iter().any(|n| n.name == p));
        let active_sink_live = self
            .active_hardware_sink
            .as_deref()
            .is_some_and(|s| live_sinks.iter().any(|n| n.name == s));

        if pref_sink_live {
            if let Some(p) = pref_sink {
                if self.active_hardware_sink.as_deref() != Some(p) {
                    tracing::info!("Preferred output sink '{}' reconnected; switching back", p);
                    let _ = self.set_output_sink(p);
                }
            }
        } else if !active_sink_live {
            let mut cands: Vec<&str> = Vec::new();
            if let Some(ref orig) = self.state.original_default_sink {
                cands.push(orig.as_str());
            }
            if let Some(fallback) = select_physical_sink(&live_sinks, &cands) {
                tracing::warn!(
                    "Active output sink disappeared; failing over to connected sink '{}'",
                    fallback
                );
                let _ = self.set_output_sink(&fallback);
            }
        }

        // Input source reconciliation
        let pref_src = preferred_input
            .filter(|s| !s.is_empty() && *s != "default" && is_valid_physical_source(s));
        let pref_src_live = pref_src.is_some_and(|p| live_sources.iter().any(|n| n.name == p));
        let active_src_live = self
            .active_hardware_source
            .as_deref()
            .is_some_and(|s| live_sources.iter().any(|n| n.name == s));

        if pref_src_live {
            if let Some(p) = pref_src {
                if self.active_hardware_source.as_deref() != Some(p) {
                    tracing::info!("Preferred microphone '{}' reconnected; switching back", p);
                    let _ = self.set_input_source(p);
                }
            }
        } else if !active_src_live {
            let mut cands: Vec<&str> = Vec::new();
            if let Some(ref orig) = self.state.original_default_source {
                cands.push(orig.as_str());
            }
            if let Some(fallback) = select_physical_source(&live_sources, &cands) {
                tracing::warn!(
                    "Active microphone source disappeared; failing over to connected source '{}'",
                    fallback
                );
                let _ = self.set_input_source(&fallback);
            }
        }
    }

    /// Discovers physical hardware audio devices (sinks and sources), filtering out VoiceGG virtual devices.
    pub fn list_devices(&self) -> Result<Vec<AudioDevice>> {
        let mut devices = Vec::new();

        let default_sink = self
            .active_hardware_sink
            .clone()
            .or_else(|| self.state.original_default_sink.clone())
            .or_else(|| {
                pactl_cmd()
                    .arg("get-default-sink")
                    .output()
                    .ok()
                    .and_then(|out| {
                        if out.status.success() {
                            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                            if !name.is_empty() && !name.starts_with("voicegg_") {
                                Some(name)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    })
            });

        let default_source = self
            .active_hardware_source
            .clone()
            .or_else(|| self.state.original_default_source.clone())
            .or_else(|| {
                pactl_cmd()
                    .arg("get-default-source")
                    .output()
                    .ok()
                    .and_then(|out| {
                        if out.status.success() {
                            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                            if !name.is_empty()
                                && !name.starts_with("voicegg_")
                                && !name.ends_with(".monitor")
                            {
                                Some(name)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    })
            });

        // Output Sinks
        if let Ok(output) = pactl_cmd().args(["list", "sinks"]).output() {
            let text = String::from_utf8_lossy(&output.stdout);
            devices.extend(Self::parse_pactl_devices(
                &text,
                DeviceType::Sink,
                default_sink.as_deref(),
            ));
        }

        // Input Sources
        if let Ok(output) = pactl_cmd().args(["list", "sources"]).output() {
            let text = String::from_utf8_lossy(&output.stdout);
            devices.extend(Self::parse_pactl_devices(
                &text,
                DeviceType::Source,
                default_source.as_deref(),
            ));
        }

        Ok(devices)
    }

    /// Parses pactl device list text, extracting genuine IDs and attributes.
    pub(crate) fn parse_pactl_devices(
        text: &str,
        device_type: DeviceType,
        default_dev_name: Option<&str>,
    ) -> Vec<AudioDevice> {
        let mut devices = Vec::new();
        let prefix = match device_type {
            DeviceType::Sink => "Sink #",
            DeviceType::Source => "Source #",
        };

        let mut current_id: Option<u32> = None;
        let mut current_name = String::new();
        let mut current_desc = String::new();

        let finalize_device = |devices: &mut Vec<AudioDevice>,
                               id: u32,
                               name: String,
                               mut desc: String| {
            if !name.is_empty() && !name.starts_with("voicegg_") && !name.ends_with(".monitor") {
                if desc.is_empty() {
                    desc = name.clone();
                }
                let is_default = default_dev_name.is_some_and(|d| d == name);
                devices.push(AudioDevice {
                    id,
                    name,
                    description: desc,
                    device_type,
                    is_default,
                });
            }
        };

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with(prefix) {
                if let Some(id) = current_id {
                    finalize_device(
                        &mut devices,
                        id,
                        std::mem::take(&mut current_name),
                        std::mem::take(&mut current_desc),
                    );
                }
                let num_str = trimmed.trim_start_matches(prefix).trim();
                current_id = num_str.parse().ok();
            } else if current_id.is_some() {
                if trimmed.starts_with("Name: ") {
                    current_name = trimmed.trim_start_matches("Name: ").trim().to_string();
                } else if trimmed.starts_with("Description: ") {
                    current_desc = trimmed
                        .trim_start_matches("Description: ")
                        .trim()
                        .to_string();
                }
            }
        }

        if let Some(id) = current_id {
            finalize_device(&mut devices, id, current_name, current_desc);
        }

        devices
    }

    fn get_sink_id_to_name_map() -> HashMap<u32, String> {
        let mut map = HashMap::new();
        for node in Self::list_live_sinks() {
            map.insert(node.id, node.name);
        }
        map
    }

    fn get_source_id_to_name_map() -> HashMap<u32, String> {
        let mut map = HashMap::new();
        for node in Self::list_live_sources() {
            map.insert(node.id, node.name);
        }
        map
    }

    /// Lists active application audio playback streams.
    pub fn list_active_streams(&self) -> Result<Vec<ActiveStream>> {
        let sink_map = Self::get_sink_id_to_name_map();
        let output = pactl_cmd()
            .args(["list", "sink-inputs"])
            .output()
            .map_err(|e| PwError::Generic(format!("Failed to run pactl list sink-inputs: {e}")))?;

        let text = String::from_utf8_lossy(&output.stdout);
        Ok(Self::parse_sink_inputs_text(&text, &sink_map))
    }

    pub(crate) fn parse_sink_inputs_text(
        text: &str,
        sink_map: &HashMap<u32, String>,
    ) -> Vec<ActiveStream> {
        let mut streams = Vec::new();

        for block in text.split("Sink Input #") {
            if block.trim().is_empty() {
                continue;
            }
            let mut id = 0;
            let mut app_name = String::new();
            let mut binary_name = String::new();
            let mut media_name = String::new();
            let mut node_name = String::new();
            let mut pid = None;
            let mut sink_name = String::new();

            for line in block.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("Sink: ") {
                    let s_str = trimmed.trim_start_matches("Sink: ").trim();
                    if let Ok(s_id) = s_str.parse::<u32>() {
                        sink_name = sink_map
                            .get(&s_id)
                            .cloned()
                            .unwrap_or_else(|| s_str.to_string());
                    } else {
                        sink_name = s_str.to_string();
                    }
                } else if trimmed.starts_with("application.name = \"") {
                    app_name = trimmed
                        .trim_start_matches("application.name = \"")
                        .trim_end_matches('"')
                        .to_string();
                } else if trimmed.starts_with("application.process.binary = \"") {
                    binary_name = trimmed
                        .trim_start_matches("application.process.binary = \"")
                        .trim_end_matches('"')
                        .to_string();
                } else if trimmed.starts_with("application.process.id = \"") {
                    let p_str = trimmed
                        .trim_start_matches("application.process.id = \"")
                        .trim_end_matches('"');
                    pid = p_str.parse().ok();
                } else if trimmed.starts_with("media.name = \"") {
                    media_name = trimmed
                        .trim_start_matches("media.name = \"")
                        .trim_end_matches('"')
                        .to_string();
                } else if trimmed.starts_with("node.name = \"") {
                    node_name = trimmed
                        .trim_start_matches("node.name = \"")
                        .trim_end_matches('"')
                        .to_string();
                }
            }

            if let Some(first_line) = block.lines().next() {
                id = first_line.trim().parse().unwrap_or(0);
            }

            // Exclude internal VoiceGG infrastructure, loopback streams, and audio DSP workers
            let app_lower = app_name.to_ascii_lowercase();
            let bin_lower = binary_name.to_ascii_lowercase();
            let media_lower = media_name.to_ascii_lowercase();
            let node_lower = node_name.to_ascii_lowercase();
            let is_internal = node_lower.contains("loopback")
                || media_lower.contains("loopback")
                || app_lower.contains("loopback")
                || bin_lower.contains("loopback")
                || bin_lower.contains("pacat")
                || bin_lower.contains("parec")
                || app_lower.contains("pacat")
                || app_lower.contains("parec")
                || media_lower.contains("pacat")
                || media_lower.contains("parec")
                || app_lower.contains("voicegg")
                || bin_lower.contains("voicegg")
                || media_lower.contains("voicegg")
                || node_lower.contains("voicegg")
                || block.contains("media.role = \"filter\"")
                || block.contains("node.link-group = \"loopback-");

            if is_internal {
                continue;
            }

            // Fallbacks for empty or generic names
            if app_name.is_empty() {
                if !node_name.is_empty() {
                    app_name = node_name.clone();
                } else if !media_name.is_empty() {
                    app_name = media_name.clone();
                } else if !binary_name.is_empty() {
                    app_name = binary_name.clone();
                }
            }
            let bin_is_generic = binary_name.is_empty()
                || binary_name.eq_ignore_ascii_case("unknown")
                || binary_name.eq_ignore_ascii_case("electron")
                || binary_name.eq_ignore_ascii_case("wine64-preloader")
                || binary_name.eq_ignore_ascii_case("wine-preloader");
            if bin_is_generic {
                if !app_name.is_empty()
                    && !app_name.eq_ignore_ascii_case("AudioStream")
                    && !app_name.eq_ignore_ascii_case("Playback")
                {
                    binary_name = app_name.clone();
                } else if !node_name.is_empty() {
                    binary_name = node_name.clone();
                }
            }

            // Recognize Discord
            let is_discord = binary_name.eq_ignore_ascii_case("discord")
                || binary_name.eq_ignore_ascii_case("discordcanary")
                || binary_name.eq_ignore_ascii_case("vesktop")
                || binary_name.eq_ignore_ascii_case("webcord")
                || app_name.contains("WEBRTC")
                || app_name.eq_ignore_ascii_case("Discord");

            if is_discord {
                if binary_name.is_empty() || binary_name.contains("WEBRTC") {
                    binary_name = "Discord".to_string();
                }
                if app_name.is_empty() {
                    app_name = "Discord".to_string();
                }
            }

            // Recognize Chrome / Chromium
            let is_chrome = binary_name.eq_ignore_ascii_case("chrome")
                || binary_name.eq_ignore_ascii_case("chromium")
                || binary_name.eq_ignore_ascii_case("google-chrome")
                || binary_name.eq_ignore_ascii_case("google-chrome-stable")
                || binary_name.eq_ignore_ascii_case("brave")
                || app_name.to_ascii_lowercase().contains("google chrome")
                || app_name.to_ascii_lowercase().contains("chromium");

            if is_chrome {
                if binary_name.is_empty() {
                    binary_name = "chrome".to_string();
                }
                if app_name.is_empty() {
                    app_name = "Google Chrome".to_string();
                }
            }

            // Recognize Firefox
            if binary_name.eq_ignore_ascii_case("firefox")
                || app_name.to_ascii_lowercase().contains("firefox")
            {
                if binary_name.is_empty() {
                    binary_name = "firefox".to_string();
                }
                if app_name.is_empty() {
                    app_name = "Firefox".to_string();
                }
            }

            // Recognize Spotify
            if binary_name.eq_ignore_ascii_case("spotify")
                || app_name.to_ascii_lowercase().contains("spotify")
            {
                if binary_name.is_empty() {
                    binary_name = "spotify".to_string();
                }
                if app_name.is_empty() {
                    app_name = "Spotify".to_string();
                }
            }

            let current_channel = match sink_name.as_str() {
                "voicegg_sink_game" => Some(ChannelId::Game),
                "voicegg_sink_chat" => Some(ChannelId::Chat),
                "voicegg_sink_media" => Some(ChannelId::Media),
                "voicegg_sink_aux" => Some(ChannelId::Aux),
                "voicegg_sink_master" => Some(ChannelId::Master),
                _ => None,
            };

            if id > 0 && (!app_name.is_empty() || !binary_name.is_empty()) {
                streams.push(ActiveStream {
                    id,
                    app_name,
                    binary_name,
                    pid,
                    current_channel,
                });
            }
        }

        streams
    }

    /// Moves a specific playback stream to a VoiceGG target channel.
    pub fn route_stream(&self, stream_id: u32, target: ChannelId) -> Result<()> {
        let sink_name = target.pipewire_node_name();
        validate_node_name(sink_name)?;
        let output = pactl_cmd()
            .args(["move-sink-input", &stream_id.to_string(), sink_name])
            .output()
            .map_err(|e| PwError::RoutingFailed(format!("Failed to move sink input: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(PwError::RoutingFailed(format!(
                "Failed to route stream {stream_id} to {sink_name}: {err}"
            )));
        }

        tracing::info!("Stream {} routed to {}", stream_id, sink_name);
        Ok(())
    }

    /// Routes any active application matching the executable binary name, application name, or stream ID to the specified channel.
    pub fn route_app_by_name(&self, binary: &str, target: ChannelId) -> Result<()> {
        let streams = self.list_active_streams()?;
        for stream in streams {
            let is_match = stream.binary_name.eq_ignore_ascii_case(binary)
                || stream.app_name.eq_ignore_ascii_case(binary)
                || stream.id.to_string() == binary
                || (binary.eq_ignore_ascii_case("discord") && stream.app_name.contains("WEBRTC"));

            if is_match {
                self.route_stream(stream.id, target)?;
            }
        }
        Ok(())
    }

    /// Sets the volume of a specific playback stream (sink-input) by ID (clamped to 0 ..= 150%).
    pub fn set_stream_volume(&self, stream_id: u32, volume: u8) -> Result<()> {
        let clamped = volume.min(150);
        let vol_str = format!("{clamped}%");
        let output = pactl_cmd()
            .args(["set-sink-input-volume", &stream_id.to_string(), &vol_str])
            .output()
            .map_err(|e| PwError::Generic(format!("Failed to set sink input volume: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(PwError::Generic(format!(
                "Failed to set volume on stream {stream_id}: {err}"
            )));
        }
        Ok(())
    }

    /// Sets the volume for all active streams matching the binary name, application name, or stream ID.
    pub fn set_app_volume_by_name(&self, binary: &str, volume: u8) -> Result<()> {
        let clamped = volume.min(150);
        if let Ok(streams) = self.list_active_streams() {
            for stream in streams {
                if stream.binary_name.eq_ignore_ascii_case(binary)
                    || stream.app_name.eq_ignore_ascii_case(binary)
                    || stream.id.to_string() == binary
                {
                    let _ = self.set_stream_volume(stream.id, clamped);
                }
            }
        }
        Ok(())
    }

    /// Sets the mute state of a specific playback stream (sink-input) by ID and tracks VoiceGG-applied mutes.
    pub fn set_stream_mute(&mut self, stream_id: u32, muted: bool) -> Result<()> {
        let mute_str = if muted { "1" } else { "0" };
        let output = pactl_cmd()
            .args(["set-sink-input-mute", &stream_id.to_string(), mute_str])
            .output()
            .map_err(|e| PwError::Generic(format!("Failed to set sink input mute: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(PwError::Generic(format!(
                "Failed to set mute on stream {stream_id}: {err}"
            )));
        }

        if muted {
            if !self.state.muted_sink_inputs.contains(&stream_id) {
                self.state.muted_sink_inputs.push(stream_id);
                self.save_state();
            }
        } else if self.state.muted_sink_inputs.contains(&stream_id) {
            self.state.muted_sink_inputs.retain(|&id| id != stream_id);
            self.save_state();
        }
        Ok(())
    }

    /// Sets the mute state for all active streams matching the binary name, application name, or stream ID.
    pub fn set_app_mute_by_name(&mut self, binary: &str, muted: bool) -> Result<()> {
        if let Ok(streams) = self.list_active_streams() {
            for stream in streams {
                if stream.binary_name.eq_ignore_ascii_case(binary)
                    || stream.app_name.eq_ignore_ascii_case(binary)
                    || stream.id.to_string() == binary
                {
                    let _ = self.set_stream_mute(stream.id, muted);
                }
            }
        }
        Ok(())
    }

    /// Single-Stage Volume Law:
    /// Only scales `voicegg_sink_master` in PipeWire (`0..=150%`).
    /// `Game`, `Chat`, `Media`, `Aux`, and `Mic` stay pinned at unity `100%` in PipeWire and are
    /// scaled cleanly once inside `DspEngine` to eliminate double-attenuation distortion.
    pub fn set_channel_volume(&self, channel: ChannelId, volume: u8) -> Result<()> {
        if channel != ChannelId::Master {
            return Ok(());
        }
        let clamped = volume.min(150);
        let vol_str = format!("{clamped}%");
        let _ = pactl_cmd()
            .args(["set-sink-volume", "voicegg_sink_master", &vol_str])
            .output();
        Ok(())
    }

    /// Single-Stage Mute Law:
    /// Only toggles PipeWire sink mute on `voicegg_sink_master`.
    /// `Game`, `Chat`, `Media`, `Aux`, and `Mic` are muted instantly with zero clicks inside `DspEngine`.
    pub fn set_channel_mute(&self, channel: ChannelId, muted: bool) -> Result<()> {
        if channel != ChannelId::Master {
            return Ok(());
        }
        let mute_str = if muted { "1" } else { "0" };
        let _ = pactl_cmd()
            .args(["set-sink-mute", "voicegg_sink_master", mute_str])
            .output();
        Ok(())
    }

    /// Changes the hardware output sink that VoiceGG Master forwards to.
    /// Strictly validates that the target is connected and never overwrites `original_default_sink`.
    pub fn set_output_sink(&mut self, sink_name: &str) -> Result<()> {
        let target = if sink_name == "default" || sink_name.is_empty() {
            self.state
                .original_default_sink
                .clone()
                .unwrap_or_default()
        } else {
            sink_name.to_string()
        };

        if !is_valid_physical_sink(&target) {
            return Err(PwError::Generic(format!(
                "Invalid target output sink: '{target}'"
            )));
        }

        // Strict hardware validation: verify target exists in live connected sinks
        let live_sinks = Self::list_live_sinks();
        let exists = live_sinks.iter().any(|n| n.name == target);
        if !exists {
            tracing::warn!(
                "Target output sink '{}' not found in connected devices; keeping active device",
                target
            );
            return Err(PwError::Generic(format!(
                "Device '{target}' is not currently connected"
            )));
        }

        if let Some(ref current) = self.active_hardware_sink {
            if current == &target && self.state.master_output_module.is_some() {
                self.dsp_engine
                    .set_mic_monitor_sink(self.active_hardware_sink.clone());
                return Ok(());
            }
        }

        if let Some(mod_id) = self.state.master_output_module.take() {
            self.unload_module_tracked(mod_id);
        }

        tracing::info!("Switching VoiceGG Master output to '{}'", target);
        let mod_id = self.load_loopback(
            "voicegg_sink_master.monitor",
            &target,
            "voicegg_loopback_master",
        )?;
        self.state.master_output_module = Some(mod_id);
        self.active_hardware_sink = Some(target.clone());
        self.state.active_hardware_sink = Some(target);
        self.save_state();

        // Immediately rebind in-engine sidetone & Mic Test playback sink to new headphones
        self.dsp_engine
            .set_mic_monitor_sink(self.active_hardware_sink.clone());

        Ok(())
    }

    /// Changes the hardware input microphone source feeding into VoiceGG Mic.
    /// Strictly validates that the target is connected and never overwrites `original_default_source`.
    pub fn set_input_source(&mut self, source_name: &str) -> Result<()> {
        let target = if source_name == "default" || source_name.is_empty() {
            self.state
                .original_default_source
                .clone()
                .unwrap_or_default()
        } else {
            source_name.to_string()
        };

        if !is_valid_physical_source(&target) {
            return Err(PwError::Generic(format!(
                "Cannot use '{target}' as microphone source: feedback safety protection."
            )));
        }

        // Strict hardware validation: verify target exists in live connected sources
        let live_sources = Self::list_live_sources();
        let exists = live_sources.iter().any(|n| n.name == target);
        if !exists {
            tracing::warn!(
                "Target microphone source '{}' not found in connected devices; keeping active source",
                target
            );
            return Err(PwError::Generic(format!(
                "Device '{target}' is not currently connected"
            )));
        }

        self.active_hardware_source = Some(target.clone());
        self.state.active_hardware_source = Some(target.clone());
        tracing::info!("Switching VoiceGG Mic input to '{}'", target);
        self.dsp_engine
            .spawn_mic_worker(Some(&target), Some("voicegg_mic_sink"));
        self.save_state();
        Ok(())
    }

    /// Enables or disables real-time microphone sidetone monitoring via the in-process `DspEngine`
    /// with strict feedback protection (no `module-loopback` storms).
    pub fn set_mic_monitor(&mut self, enabled: bool, volume: u8) -> Result<()> {
        let clamped_vol = volume.min(100);
        self.mic_monitor_volume = clamped_vol;

        // Clean up any legacy loopback monitor module if somehow still present
        if let Some(old_id) = self.state.mic_monitor_module.take() {
            self.unload_module_tracked(old_id);
            self.save_state();
        }

        if enabled {
            let output_sink = match self
                .active_hardware_sink
                .as_ref()
                .or(self.state.original_default_sink.as_ref())
            {
                Some(s) if !s.is_empty() => s.clone(),
                _ => {
                    return Err(PwError::Generic(
                        "No physical output sink available for microphone monitoring".into(),
                    ));
                }
            };

            validate_node_name(&output_sink)?;

            // Feedback guard: physical output sink cannot match physical input mic
            if let Some(input_mic) = self
                .active_hardware_source
                .as_ref()
                .or(self.state.original_default_source.as_ref())
            {
                if &output_sink == input_mic {
                    return Err(PwError::Generic(
                        "Feedback guard: cannot route microphone monitor to input source".into(),
                    ));
                }
            }

            if output_sink.starts_with("voicegg_")
                || output_sink.contains("voicegg_")
                || output_sink.ends_with(".monitor")
            {
                return Err(PwError::Generic(
                    "Feedback guard: cannot monitor microphone into a VoiceGG virtual channel"
                        .into(),
                ));
            }

            if self
                .cycle_detector
                .would_cycle("voicegg_source_mic", &output_sink)
            {
                return Err(PwError::Generic(format!(
                    "Feedback loop prevented: linking 'voicegg_source_mic' to '{output_sink}' would cycle"
                )));
            }

            self.dsp_engine.set_mic_monitor_sink(Some(output_sink));
            self.dsp_engine.set_mic_monitor(true, clamped_vol);
            Ok(())
        } else {
            self.dsp_engine.set_mic_monitor(false, clamped_vol);
            Ok(())
        }
    }

    /// Dynamically enables or disables streamer mode.
    /// When enabled, creates the `voicegg_source_stream_mix` virtual source.
    /// When disabled, unloads the module immediately so it does not clutter the system.
    pub fn set_streamer_mode(&mut self, enabled: bool) -> Result<()> {
        if enabled {
            if self.state.stream_mix_module.is_none() {
                let _ = self.load_null_sink(
                    "voicegg_stream_mix_sink",
                    "VoiceGG Stream Mix Internal Sink",
                    false,
                )?;
                let mod_id = self.load_remap_source(
                    "voicegg_stream_mix_sink.monitor",
                    "voicegg_source_stream_mix",
                    "VoiceGG Stream Mix",
                )?;
                self.state.stream_mix_module = Some(mod_id);
                let _ = pactl_cmd()
                    .args(["set-sink-volume", "voicegg_stream_mix_sink", "100%"])
                    .output();
                self.save_state();
            }
        } else {
            if let Some(mod_id) = self.state.stream_mix_module.take() {
                self.unload_module_tracked(mod_id);
            }
            if let Ok(output) = pactl_cmd().args(["list", "modules", "short"]).output() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    if line.contains("voicegg_stream_mix") {
                        if let Some(id_str) = line.split('\t').next() {
                            if let Ok(id) = id_str.trim().parse::<u32>() {
                                self.unload_module_tracked(id);
                            }
                        }
                    }
                }
            }
            self.save_state();
        }
        self.streamer_mode = enabled;
        Ok(())
    }

    /// Returns detected DSP capabilities.
    #[must_use]
    pub fn get_capabilities(&self) -> PluginCapabilities {
        self.capabilities
    }

    /// Samples full real-time channel meters (peak, RMS, gate state, compressor GR, AI LSNR)
    /// across all VoiceGG channels directly from `DspEngine` in O(1) memory with zero subprocesses.
    #[must_use]
    pub fn sample_channel_meters(&self) -> HashMap<ChannelId, ChannelMeter> {
        let mut meters = self.dsp_engine.sample_meters();

        for channel in [
            ChannelId::Master,
            ChannelId::Game,
            ChannelId::Chat,
            ChannelId::Media,
            ChannelId::Aux,
            ChannelId::Mic,
            ChannelId::StreamMix,
        ] {
            meters.entry(channel).or_default();
        }

        meters
    }

    /// Samples peak and RMS meter levels (in dBFS) across channels in O(1) memory
    /// directly from `DspEngine` with zero subprocess calls.
    #[must_use]
    pub fn sample_meters(&self) -> HashMap<ChannelId, (f32, f32)> {
        self.sample_channel_meters()
            .into_iter()
            .map(|(ch, m)| (ch, (m.peak_dbfs, m.rms_dbfs)))
            .collect()
    }

    /// Re-applies an audio preset to a channel's filter chain runner and DSP engine.
    pub fn apply_preset(&mut self, channel: ChannelId, preset: &Preset) -> Result<()> {
        self.dsp_engine.update_channel_preset(channel, preset);

        if channel == ChannelId::Mic {
            let conf = generate_mic_chain_conf(preset, &self.capabilities);
            if let Some(runner) = self.filter_chains.get_mut(&ChannelId::Mic) {
                let _ = runner.reload(&conf);
            }
        } else if [
            ChannelId::Game,
            ChannelId::Chat,
            ChannelId::Media,
            ChannelId::Aux,
        ]
        .contains(&channel)
        {
            let conf = generate_channel_chain_conf(channel, preset, &self.capabilities);
            if let Some(runner) = self.filter_chains.get_mut(&channel) {
                let _ = runner.reload(&conf);
            }
        }
        Ok(())
    }
}

impl Drop for GraphManager {
    fn drop(&mut self) {
        if self.initialized && !self.torn_down && !self.state.loaded_modules.is_empty() {
            let _ = self.teardown_virtual_devices();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cycle_detector_direct_loop() {
        let detector = GraphCycleDetector::new();
        assert!(detector.would_cycle("nodeA", "nodeA"));
    }

    #[test]
    fn test_cycle_detector_multi_hop_loop_and_edge_removal() {
        let mut detector = GraphCycleDetector::new();
        detector.add_edge("A".to_string(), "B".to_string());
        detector.add_edge("B".to_string(), "C".to_string());

        // A -> B -> C: adding C -> A should be detected as a cycle
        assert!(detector.would_cycle("C", "A"));

        // Adding A -> D should be completely safe
        assert!(!detector.would_cycle("A", "D"));
        detector.add_edge("A".to_string(), "D".to_string());

        // D -> C is safe
        assert!(!detector.would_cycle("D", "C"));

        // D -> A would cycle (A -> D -> A)
        assert!(detector.would_cycle("D", "A"));

        // Removing A -> D breaks that potential cycle cleanly
        detector.remove_edge("A", "D");
        assert!(!detector.would_cycle("D", "A"));
        // Removing B -> C allows C -> A
        detector.remove_edge("B", "C");
        assert!(!detector.would_cycle("C", "A"));
    }

    #[test]
    fn test_select_physical_sink_verifies_live_and_prioritizes_state() {
        let live = vec![
            LiveNode {
                id: 10,
                name: "voicegg_sink_game".to_string(),
                state: "RUNNING".to_string(),
            },
            LiveNode {
                id: 11,
                name: "alsa_output.pci-0000_01_00.1.hdmi-stereo".to_string(),
                state: "SUSPENDED".to_string(),
            },
            LiveNode {
                id: 12,
                name: "alsa_output.usb-Generic_DAC-00.analog-stereo".to_string(),
                state: "IDLE".to_string(),
            },
            LiveNode {
                id: 13,
                name: "alsa_output.pci-0000_00_1f.3.analog-stereo".to_string(),
                state: "RUNNING".to_string(),
            },
        ];

        // Disconnected Bluetooth candidate must NOT be chosen even if preferred
        let offline_bt = ["bluez_output.AA_BB_CC_DD_EE_FF.1"];
        assert_eq!(
            select_physical_sink(&live, &offline_bt).as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo")
        );

        // Connected preferred USB DAC must be honored
        let online_dac = ["alsa_output.usb-Generic_DAC-00.analog-stereo"];
        assert_eq!(
            select_physical_sink(&live, &online_dac).as_deref(),
            Some("alsa_output.usb-Generic_DAC-00.analog-stereo")
        );

        // VoiceGG sink candidate must be ignored
        let voicegg_cand = ["voicegg_sink_game"];
        assert_eq!(
            select_physical_sink(&live, &voicegg_cand).as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo")
        );
    }

    #[test]
    fn test_select_physical_sink_fallback_order_running_idle_suspended_other() {
        let live = vec![
            LiveNode {
                id: 1,
                name: "other_virtual_sink".to_string(),
                state: "RUNNING".to_string(),
            },
            LiveNode {
                id: 2,
                name: "alsa_output.pci-0000_00_1f.3.analog-stereo".to_string(),
                state: "SUSPENDED".to_string(),
            },
            LiveNode {
                id: 3,
                name: "bluez_output.00_11_22_33_44_55.1".to_string(),
                state: "IDLE".to_string(),
            },
        ];
        // IDLE bluez_output beats SUSPENDED alsa_output and RUNNING non-hw virtual sink
        assert_eq!(
            select_physical_sink(&live, &[]).as_deref(),
            Some("bluez_output.00_11_22_33_44_55.1")
        );
    }

    #[test]
    fn test_write_file_atomic_skips_unchanged_and_blocks_symlinks() {
        let temp_dir = std::env::temp_dir().join(format!(
            "voicegg_atomic_test_{}_{}",
            std::process::id(),
            ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&temp_dir).unwrap();

        let target = temp_dir.join("state.json");
        write_file_atomic(&target, "{\"ok\":true}\n").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"ok\":true}\n");

        // Writing identical content succeeds cleanly
        write_file_atomic(&target, "{\"ok\":true}\n").unwrap();

        // Symlink target must be rejected
        let link_path = temp_dir.join("link.json");
        std::os::unix::fs::symlink(&target, &link_path).unwrap();
        assert!(write_file_atomic(&link_path, "evil").is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_capabilities_and_full_channel_meters() {
        let gm = GraphManager::new();
        let caps = gm.get_capabilities();
        assert!(caps.rnnoise);
        assert!(caps.gate);
        assert!(caps.compressor);
        assert!(caps.biquad_eq);

        let full_meters = gm.sample_channel_meters();
        assert!(full_meters.contains_key(&ChannelId::Master));
        assert!(full_meters.contains_key(&ChannelId::Mic));
        let mic = full_meters.get(&ChannelId::Mic).copied().unwrap();
        assert!(mic.peak_dbfs <= 0.0);
        assert!(mic.rms_dbfs <= 0.0);

        let meters = gm.sample_meters();
        let (peak, rms) = meters.get(&ChannelId::Mic).copied().unwrap();
        assert!(peak <= 0.0);
        assert!(rms <= 0.0);
    }

    #[test]
    fn test_mic_monitor_safety_checks_and_in_engine_delegation() {
        let mut gm = GraphManager::new();
        // Without physical sink configured, enabling mic monitor must return an error
        assert!(gm.set_mic_monitor(true, 50).is_err());

        // Disabling mic monitor when none is active should succeed cleanly
        assert!(gm.set_mic_monitor(false, 0).is_ok());

        // Test feedback guard when physical output matches microphone input
        gm.state.original_default_sink = Some("device_mic".to_string());
        gm.state.original_default_source = Some("device_mic".to_string());
        let res = gm.set_mic_monitor(true, 50);
        assert!(res.is_err());
        assert!(res.unwrap_err().to_string().contains("Feedback guard"));

        // Valid physical sink delegates cleanly to DspEngine without spawning module-loopback
        gm.state.original_default_sink =
            Some("alsa_output.usb-Generic_DAC-00.analog-stereo".to_string());
        gm.state.original_default_source =
            Some("alsa_input.usb-Generic_Mic-00.analog-stereo".to_string());
        assert!(gm.set_mic_monitor(true, 65).is_ok());
        assert_eq!(gm.dsp_engine.get_mic_monitor_state(), (true, 65));
        assert!(gm.state.mic_monitor_module.is_none());
        assert!(gm.set_mic_monitor(false, 65).is_ok());
        assert_eq!(gm.dsp_engine.get_mic_monitor_state(), (false, 65));
    }

    #[test]
    fn test_parse_active_streams_discord_and_chrome() {
        let sample = r#"
Sink Input #42
	Driver: PipeWire
	Sink: 10
	application.name = "WEBRTC VoiceEngine"
	application.process.binary = "Discord"
	application.process.id = "12345"

Sink Input #43
	Driver: PipeWire
	Sink: 11
	application.name = "Google Chrome"
	application.process.binary = "chrome"
	application.process.id = "54321"

Sink Input #44
	Driver: PipeWire
	Sink: 12
	application.name = "Spotify"
	application.process.binary = "spotify"
"#;
        let mut map = HashMap::new();
        map.insert(10, "voicegg_sink_chat".to_string());
        map.insert(11, "voicegg_sink_media".to_string());
        map.insert(12, "voicegg_sink_game".to_string());

        let streams = GraphManager::parse_sink_inputs_text(sample, &map);
        assert_eq!(streams.len(), 3);

        let discord = streams.iter().find(|s| s.id == 42).unwrap();
        assert_eq!(discord.binary_name, "Discord");
        assert_eq!(discord.current_channel, Some(ChannelId::Chat));

        let chrome = streams.iter().find(|s| s.id == 43).unwrap();
        assert_eq!(chrome.binary_name, "chrome");
        assert_eq!(chrome.current_channel, Some(ChannelId::Media));

        let spotify = streams.iter().find(|s| s.id == 44).unwrap();
        assert_eq!(spotify.binary_name, "spotify");
        assert_eq!(spotify.current_channel, Some(ChannelId::Game));
    }

    #[test]
    fn test_parse_pactl_devices_multi_device_ids_and_defaults() {
        let sample = r#"
Sink #0
	State: SUSPENDED
	Name: alsa_output.pci-0000_00_1f.3.analog-stereo
	Description: Built-in Audio Analog Stereo
	Driver: PipeWire

Sink #15
	State: RUNNING
	Name: alsa_output.usb-Generic_DAC-00.analog-stereo
	Description: USB Audio DAC
	Driver: PipeWire

Sink #22
	State: IDLE
	Name: voicegg_sink_game
	Description: VoiceGG Game Audio
	Driver: PipeWire

Sink #35
	State: IDLE
	Name: alsa_output.pci-0000_01_00.1.hdmi-stereo
	Description: HDMI Audio
	Driver: PipeWire
"#;
        let devices = GraphManager::parse_pactl_devices(
            sample,
            DeviceType::Sink,
            Some("alsa_output.usb-Generic_DAC-00.analog-stereo"),
        );

        assert_eq!(devices.len(), 3); // voicegg_sink_game must be filtered out!

        let dev0 = &devices[0];
        assert_eq!(dev0.id, 0);
        assert_eq!(dev0.name, "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(dev0.description, "Built-in Audio Analog Stereo");
        assert!(!dev0.is_default);

        let dev1 = &devices[1];
        assert_eq!(dev1.id, 15);
        assert_eq!(dev1.name, "alsa_output.usb-Generic_DAC-00.analog-stereo");
        assert_eq!(dev1.description, "USB Audio DAC");
        assert!(dev1.is_default);

        let dev2 = &devices[2];
        assert_eq!(dev2.id, 35);
        assert_eq!(dev2.name, "alsa_output.pci-0000_01_00.1.hdmi-stereo");
        assert_eq!(dev2.description, "HDMI Audio");
        assert!(!dev2.is_default);
    }

    #[test]
    fn test_scrub_wireplumber_state_in_temp_dir() {
        let temp_dir = std::env::temp_dir().join(format!("voicegg_test_wp_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);

        // 1. Create mock default-nodes
        let default_nodes = r#"[default-nodes]
default.configured.audio.sink=voicegg_sink_game
default.configured.audio.sink.0=voicegg_sink_game
default.configured.audio.sink.1=alsa_output.pci-0000_00_1f.3.analog-stereo
default.configured.audio.source=voicegg_source_mic
default.configured.audio.source.0=voicegg_source_mic
default.configured.audio.source.1=alsa_input.usb-Generic_Mic-00.analog-stereo
"#;
        let dn_path = temp_dir.join("default-nodes");
        fs::write(&dn_path, default_nodes).unwrap();

        // 2. Create mock stream-properties
        let stream_props = r#"[stream-properties]
Output/Audio:application.name:Brave={"channelVolumes":[1.0, 1.0], "target":"voicegg_sink_media", "mute":false}
Output/Audio:application.name:Spotify={"volume":1.0, "target":"voicegg_sink_game"}
Audio/Sink:node.name:voicegg_sink_master={"volume":1.0, "channelMap":["FL", "FR"]}
Audio/Source/Virtual:node.name:voicegg_source_mic={"volume":1.0}
Output/Audio:application.name:Discord={"channelVolumes":[0.8, 0.8], "target":"alsa_output.pci-0000_00_1f.3.analog-stereo", "mute":false}
"#;
        let sp_path = temp_dir.join("stream-properties");
        fs::write(&sp_path, stream_props).unwrap();

        // Run scrubbing
        GraphManager::scrub_wireplumber_in_dir(
            &temp_dir,
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo"),
            Some("alsa_input.usb-Generic_Mic-00.analog-stereo"),
        );

        // Verify default-nodes
        let scrubbed_dn = fs::read_to_string(&dn_path).unwrap();
        assert!(scrubbed_dn
            .contains("default.configured.audio.sink=alsa_output.pci-0000_00_1f.3.analog-stereo"));
        assert!(scrubbed_dn
            .contains("default.configured.audio.source=alsa_input.usb-Generic_Mic-00.analog-stereo"));
        assert!(!scrubbed_dn.contains("voicegg_sink_game"));
        assert!(!scrubbed_dn.contains("voicegg_source_mic"));

        // Verify stream-properties
        let scrubbed_sp = fs::read_to_string(&sp_path).unwrap();
        assert!(!scrubbed_sp.contains("voicegg_sink_master"));
        assert!(!scrubbed_sp.contains("voicegg_source_mic"));
        assert!(!scrubbed_sp.contains("voicegg_sink_media"));
        assert!(!scrubbed_sp.contains("voicegg_sink_game"));
        // Brave and Spotify should still exist but without target
        assert!(scrubbed_sp.contains("application.name:Brave"));
        assert!(scrubbed_sp.contains("application.name:Spotify"));
        // Discord's physical target must remain untouched
        assert!(scrubbed_sp.contains("target\":\"alsa_output.pci-0000_00_1f.3.analog-stereo"));

        // Cleanup
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_device_separation_and_state() {
        let mut gm = GraphManager::new();
        gm.state.original_default_sink = Some("phys_sink_orig".to_string());
        gm.state.original_default_source = Some("phys_source_orig".to_string());
        gm.active_hardware_sink = Some("phys_sink_active".to_string());
        gm.active_hardware_source = Some("phys_source_active".to_string());

        assert_eq!(gm.original_default_sink(), Some("phys_sink_orig"));
        assert_eq!(gm.original_default_source(), Some("phys_source_orig"));
        assert_eq!(gm.active_output_sink(), Some("phys_sink_active"));
        assert_eq!(gm.active_input_source(), Some("phys_source_active"));
    }

    #[test]
    fn test_unplugged_device_validation_rejects_invalid() {
        let mut gm = GraphManager::new();
        // Target starting with voicegg_ must be rejected
        assert!(gm.set_output_sink("voicegg_sink_game").is_err());
        assert!(gm.set_input_source("voicegg_source_mic").is_err());
        // Target ending with .monitor must be rejected
        assert!(gm.set_output_sink("alsa_output.pci.monitor").is_err());
        assert!(gm.set_input_source("alsa_input.pci.monitor").is_err());
        // Injection payloads must be rejected
        assert!(gm.set_output_sink("--flag-inject").is_err());
        assert!(gm.set_output_sink("sink; rm -rf /").is_err());
        // Non-existent target must be rejected
        assert!(gm.set_output_sink("non_existent_unplugged_dac_12345").is_err());
        assert!(gm
            .set_input_source("non_existent_unplugged_mic_12345")
            .is_err());
    }

    #[test]
    fn test_streamer_mode_state() {
        let mut gm = GraphManager::new();
        assert!(!gm.is_streamer_mode());
        gm.streamer_mode = true;
        assert!(gm.is_streamer_mode());
    }
}
