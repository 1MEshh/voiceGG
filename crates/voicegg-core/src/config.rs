//! Persistent application configuration and user settings.

use crate::channel::ChannelId;
use crate::preset::Preset;
use crate::theme::ThemeConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// An application stream routing rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRouteRule {
    /// Binary executable name (e.g. "discord", "firefox", "cs2").
    pub binary_name: String,
    /// Destination channel to automatically route audio to.
    pub target_channel: ChannelId,
    /// Custom volume multiplier (0.0 .. 2.0).
    #[serde(default = "default_app_volume")]
    pub volume: u8,
}

fn default_app_volume() -> u8 {
    100
}

fn default_language() -> String {
    "en".to_string()
}

fn default_true() -> bool {
    true
}

fn default_personal_mix() -> HashMap<ChannelId, bool> {
    let mut map = HashMap::new();
    for channel in [
        ChannelId::Master,
        ChannelId::Game,
        ChannelId::Chat,
        ChannelId::Media,
        ChannelId::Aux,
        ChannelId::Mic,
        ChannelId::StreamMix,
    ] {
        map.insert(channel, true);
    }
    map
}

fn default_stream_mix() -> HashMap<ChannelId, bool> {
    let mut map = HashMap::new();
    for channel in [
        ChannelId::Master,
        ChannelId::Game,
        ChannelId::Chat,
        ChannelId::Media,
        ChannelId::Aux,
        ChannelId::Mic,
        ChannelId::StreamMix,
    ] {
        map.insert(channel, true);
    }
    map
}

fn default_favorite_presets() -> HashMap<ChannelId, Vec<String>> {
    let mut map = HashMap::new();
    map.insert(ChannelId::Master, vec!["game_flat".to_string()]);
    map.insert(
        ChannelId::Game,
        vec![
            "game_flat".to_string(),
            "game_cs2".to_string(),
            "game_apex".to_string(),
        ],
    );
    map.insert(
        ChannelId::Chat,
        vec![
            "chat_flat".to_string(),
            "chat_clear_voice".to_string(),
            "chat_reduce_boom".to_string(),
        ],
    );
    map.insert(
        ChannelId::Media,
        vec![
            "media_flat".to_string(),
            "media_music_bass".to_string(),
            "media_podcast".to_string(),
        ],
    );
    map.insert(ChannelId::Aux, vec!["aux_flat".to_string()]);
    map.insert(
        ChannelId::Mic,
        vec![
            "mic_flat".to_string(),
            "mic_broadcast_low".to_string(),
            "mic_deep_voice".to_string(),
            "mic_crisp".to_string(),
            "mic_streamer".to_string(),
        ],
    );
    map.insert(ChannelId::StreamMix, vec!["game_flat".to_string()]);
    map
}

/// Calculates the effective volume for a channel taking ChatMix into account (-100 Game to +100 Chat).
#[must_use]
#[allow(clippy::collapsible_match)]
pub fn calculate_chatmix_volume(channel: ChannelId, base_volume: u8, chatmix: i8) -> u8 {
    let base = f32::from(base_volume);
    let factor = match channel {
        ChannelId::Game => {
            if chatmix > 0 {
                1.0 - (f32::from(chatmix) / 100.0)
            } else {
                1.0
            }
        }
        ChannelId::Chat => {
            if chatmix < 0 {
                1.0 + (f32::from(chatmix) / 100.0)
            } else {
                1.0
            }
        }
        _ => 1.0,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        ((base * factor).round() as u8).min(150)
    }
}

/// Global VoiceGG state and configuration saved to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceggConfig {
    /// Schema version for future migrations.
    pub version: u32,
    /// Selected UI language code (e.g. "en", "ar").
    #[serde(default = "default_language")]
    pub language: String,
    /// Application routing rules.
    pub routing_rules: Vec<AppRouteRule>,
    /// Active preset IDs per channel.
    pub active_presets: HashMap<ChannelId, String>,
    /// Volume per channel in percentage (0 .. 150).
    pub volumes: HashMap<ChannelId, u8>,
    /// Mute state per channel.
    pub muted: HashMap<ChannelId, bool>,
    /// ChatMix value between -100 (Full Game) and +100 (Full Chat). 0 is balanced.
    pub chatmix: i8,
    /// Auto game detection enabled.
    pub auto_game_detection: bool,
    /// Low-latency buffer quantum (e.g. 128 or 256).
    pub buffer_quantum: u32,
    /// Preferred physical audio output sink name.
    pub preferred_output_device: Option<String>,
    /// Preferred physical audio input source name.
    pub preferred_input_device: Option<String>,
    /// Visual UI theme settings.
    pub theme: ThemeConfig,
    /// User customized presets persisted across sessions.
    #[serde(default)]
    pub custom_presets: HashMap<String, Preset>,
    /// Individual application volume overrides (binary_name -> volume percentage 0..150).
    #[serde(default)]
    pub app_volumes: HashMap<String, u8>,
    /// Individual application mute overrides (binary_name -> muted bool).
    #[serde(default)]
    pub app_muted: HashMap<String, bool>,
    /// Whether closing window minimizes to background tray (true) or quits (false).
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    /// Whether streamer dual-mix mode is active.
    #[serde(default)]
    pub streamer_mode: bool,
    /// Personal headphone monitor mix channel toggles.
    #[serde(default = "default_personal_mix")]
    pub personal_mix: HashMap<ChannelId, bool>,
    /// Stream audience broadcast mix channel toggles.
    #[serde(default = "default_stream_mix")]
    pub stream_mix: HashMap<ChannelId, bool>,
    /// Favorite presets per channel for quick switching.
    #[serde(default = "default_favorite_presets")]
    pub favorite_presets: HashMap<ChannelId, Vec<String>>,
}

impl Default for VoiceggConfig {
    fn default() -> Self {
        let mut volumes = HashMap::new();
        let mut muted = HashMap::new();
        let mut active_presets = HashMap::new();
        let mut personal_mix = HashMap::new();
        let mut stream_mix = HashMap::new();

        for channel in [
            ChannelId::Master,
            ChannelId::Game,
            ChannelId::Chat,
            ChannelId::Media,
            ChannelId::Aux,
            ChannelId::Mic,
            ChannelId::StreamMix,
        ] {
            volumes.insert(channel, 100);
            muted.insert(channel, false);
            personal_mix.insert(channel, true);
            stream_mix.insert(channel, true);
        }

        active_presets.insert(ChannelId::Master, "game_flat".to_string());
        active_presets.insert(ChannelId::Game, "game_flat".to_string());
        active_presets.insert(ChannelId::Chat, "chat_flat".to_string());
        active_presets.insert(ChannelId::Media, "media_flat".to_string());
        active_presets.insert(ChannelId::Aux, "aux_flat".to_string());
        active_presets.insert(ChannelId::Mic, "mic_broadcast_low".to_string());
        active_presets.insert(ChannelId::StreamMix, "game_flat".to_string());

        // Sensible default routing rules
        let routing_rules = vec![
            AppRouteRule {
                binary_name: "discord".to_string(),
                target_channel: ChannelId::Chat,
                volume: 100,
            },
            AppRouteRule {
                binary_name: "vesktop".to_string(),
                target_channel: ChannelId::Chat,
                volume: 100,
            },
            AppRouteRule {
                binary_name: "spotify".to_string(),
                target_channel: ChannelId::Media,
                volume: 100,
            },
            AppRouteRule {
                binary_name: "firefox".to_string(),
                target_channel: ChannelId::Media,
                volume: 100,
            },
            AppRouteRule {
                binary_name: "chromium".to_string(),
                target_channel: ChannelId::Media,
                volume: 100,
            },
            AppRouteRule {
                binary_name: "chrome".to_string(),
                target_channel: ChannelId::Media,
                volume: 100,
            },
            AppRouteRule {
                binary_name: "cs2".to_string(),
                target_channel: ChannelId::Game,
                volume: 100,
            },
        ];

        Self {
            version: 1,
            language: "en".to_string(),
            routing_rules,
            active_presets,
            volumes,
            muted,
            chatmix: 0,
            auto_game_detection: true,
            buffer_quantum: 256,
            preferred_output_device: None,
            preferred_input_device: None,
            theme: ThemeConfig::default(),
            custom_presets: HashMap::new(),
            app_volumes: HashMap::new(),
            app_muted: HashMap::new(),
            close_to_tray: true,
            streamer_mode: false,
            personal_mix,
            stream_mix,
            favorite_presets: default_favorite_presets(),
        }
    }
}

impl VoiceggConfig {
    /// Returns the effective output volume for a channel taking ChatMix into account.
    #[must_use]
    pub fn effective_volume(&self, channel: ChannelId) -> u8 {
        let base_vol = self.volumes.get(&channel).copied().unwrap_or(100);
        calculate_chatmix_volume(channel, base_vol, self.chatmix)
    }

    /// Returns the configured volume for a given application binary (case-insensitive, clamped to 0..=150, defaults to 100).
    #[must_use]
    pub fn get_app_volume(&self, binary_name: &str) -> u8 {
        let clean = binary_name.trim();
        for (k, &v) in &self.app_volumes {
            if k.eq_ignore_ascii_case(clean) {
                return v.min(150);
            }
        }
        100
    }

    /// Sets the volume override for a given application binary (case-insensitive, clamped to 0..=150).
    pub fn set_app_volume(&mut self, binary_name: String, volume: u8) {
        let clean = binary_name.trim();
        let vol = volume.min(150);
        if let Some(existing_key) = self
            .app_volumes
            .keys()
            .find(|k| k.eq_ignore_ascii_case(clean))
            .cloned()
        {
            self.app_volumes.insert(existing_key, vol);
        } else {
            self.app_volumes.insert(clean.to_string(), vol);
        }
    }

    /// Returns whether a given application binary is muted (case-insensitive, defaults to false).
    #[must_use]
    pub fn get_app_mute(&self, binary_name: &str) -> bool {
        let clean = binary_name.trim();
        for (k, &v) in &self.app_muted {
            if k.eq_ignore_ascii_case(clean) {
                return v;
            }
        }
        false
    }

    /// Sets the mute status for a given application binary (case-insensitive).
    pub fn set_app_mute(&mut self, binary_name: String, muted: bool) {
        let clean = binary_name.trim();
        if let Some(existing_key) = self
            .app_muted
            .keys()
            .find(|k| k.eq_ignore_ascii_case(clean))
            .cloned()
        {
            self.app_muted.insert(existing_key, muted);
        } else {
            self.app_muted.insert(clean.to_string(), muted);
        }
    }

    /// Sets auto game detection enabled.
    pub fn set_auto_game_detection(&mut self, enabled: bool) {
        self.auto_game_detection = enabled;
    }

    /// Sets close-to-tray window behavior.
    pub fn set_close_to_tray(&mut self, enabled: bool) {
        self.close_to_tray = enabled;
    }
    /// Returns the standard config file path ($XDG_CONFIG_HOME/voicegg/config.toml).
    #[must_use]
    pub fn config_path() -> std::path::PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        base.join("voicegg").join("config.toml")
    }

    /// Loads the configuration from disk, creating default config only if the file does not exist.
    ///
    /// Never overwrites an existing `config.toml` if reading fails due to a transient I/O error.
    pub fn load() -> Self {
        Self::load_from_path(&Self::config_path())
    }

    fn load_from_path(path: &std::path::Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(content) => {
                if let Ok(config) = toml::from_str::<Self>(&content) {
                    return config;
                }
                // Backup corrupt file before saving a fresh default config
                let corrupt_path = path.with_extension("toml.corrupt");
                if std::fs::rename(path, &corrupt_path).is_ok() {
                    let default_config = Self::default();
                    let _ = default_config.save_to_path(path);
                    return default_config;
                }
                // If backup rename failed, return defaults without overwriting the existing file
                Self::default()
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let default_config = Self::default();
                let _ = default_config.save_to_path(path);
                default_config
            }
            Err(_) => {
                // Transient I/O or permission error: do NOT overwrite existing config.toml
                Self::default()
            }
        }
    }

    /// Atomically saves the configuration to disk with `0600` permissions and `sync_all()`.
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to_path(&Self::config_path())
    }

    fn save_to_path(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let tmp_path = path.with_extension(format!("toml.tmp.{}", std::process::id()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(&tmp_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);

        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_chatmix_volume_neutral() {
        assert_eq!(calculate_chatmix_volume(ChannelId::Game, 100, 0), 100);
        assert_eq!(calculate_chatmix_volume(ChannelId::Chat, 100, 0), 100);
        assert_eq!(calculate_chatmix_volume(ChannelId::Media, 100, 0), 100);
    }

    #[test]
    fn test_calculate_chatmix_volume_favor_chat() {
        // Chatmix > 0 favors chat, reduces game
        assert_eq!(calculate_chatmix_volume(ChannelId::Game, 100, 50), 50);
        assert_eq!(calculate_chatmix_volume(ChannelId::Game, 100, 100), 0);
        assert_eq!(calculate_chatmix_volume(ChannelId::Chat, 100, 50), 100);
        assert_eq!(calculate_chatmix_volume(ChannelId::Media, 100, 50), 100);
    }

    #[test]
    fn test_calculate_chatmix_volume_favor_game() {
        // Chatmix < 0 favors game, reduces chat
        assert_eq!(calculate_chatmix_volume(ChannelId::Game, 100, -50), 100);
        assert_eq!(calculate_chatmix_volume(ChannelId::Chat, 100, -50), 50);
        assert_eq!(calculate_chatmix_volume(ChannelId::Chat, 100, -100), 0);
        assert_eq!(calculate_chatmix_volume(ChannelId::Media, 100, -50), 100);
    }

    #[test]
    fn test_effective_volume_method() {
        let mut config = VoiceggConfig {
            chatmix: 50,
            ..Default::default()
        };
        config.volumes.insert(ChannelId::Game, 80);
        config.volumes.insert(ChannelId::Chat, 90);

        // Game reduced by 50% from 80 -> 40
        assert_eq!(config.effective_volume(ChannelId::Game), 40);
        // Chat remains 90
        assert_eq!(config.effective_volume(ChannelId::Chat), 90);
    }

    #[test]
    fn test_streamer_mode_and_mix_defaults() {
        let config = VoiceggConfig::default();
        assert!(!config.streamer_mode);

        for channel in [
            ChannelId::Master,
            ChannelId::Game,
            ChannelId::Chat,
            ChannelId::Media,
            ChannelId::Aux,
            ChannelId::Mic,
            ChannelId::StreamMix,
        ] {
            assert_eq!(config.personal_mix.get(&channel), Some(&true));
            assert_eq!(config.stream_mix.get(&channel), Some(&true));
            assert!(config.favorite_presets.contains_key(&channel));
        }
    }

    #[test]
    fn test_default_preset_ids() {
        let config = VoiceggConfig::default();
        assert_eq!(
            config.active_presets.get(&ChannelId::Master),
            Some(&"game_flat".to_string())
        );
        assert_eq!(
            config.active_presets.get(&ChannelId::Game),
            Some(&"game_flat".to_string())
        );
        assert_eq!(
            config.active_presets.get(&ChannelId::Chat),
            Some(&"chat_flat".to_string())
        );
        assert_eq!(
            config.active_presets.get(&ChannelId::Media),
            Some(&"media_flat".to_string())
        );
        assert_eq!(
            config.active_presets.get(&ChannelId::Aux),
            Some(&"aux_flat".to_string())
        );
        assert_eq!(
            config.active_presets.get(&ChannelId::Mic),
            Some(&"mic_broadcast_low".to_string())
        );
        assert!(config.close_to_tray);

        // Every default active preset and favorite preset MUST resolve to a real built-in preset
        for (ch, id) in &config.active_presets {
            assert!(
                Preset::get_preset_by_id(id).is_some(),
                "Default active preset '{id}' for {ch:?} does not exist"
            );
        }
        for (ch, favs) in &config.favorite_presets {
            assert!(!favs.is_empty(), "Favorite presets for {ch:?} must not be empty");
            for id in favs {
                assert!(
                    Preset::get_preset_by_id(id).is_some(),
                    "Default favorite preset '{id}' for {ch:?} does not exist"
                );
            }
        }
    }

    #[test]
    fn test_atomic_save_permissions_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "voicegg_config_test_{}",
            std::process::id()
        ));
        let path = dir.join("config.toml");
        let _ = std::fs::remove_dir_all(&dir);

        let cfg = VoiceggConfig {
            chatmix: -25,
            ..Default::default()
        };
        cfg.save_to_path(&path).expect("atomic save failed");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "config.toml must have 0600 permissions");
        }

        let loaded = VoiceggConfig::load_from_path(&path);
        assert_eq!(loaded.chatmix, -25);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_app_volume_and_mute_case_insensitivity() {
        let mut config = VoiceggConfig::default();
        config.set_app_volume("Discord".to_string(), 120);
        assert_eq!(config.get_app_volume("discord"), 120);
        assert_eq!(config.get_app_volume("DISCORD"), 120);

        config.set_app_mute("Spotify".to_string(), true);
        assert!(config.get_app_mute("spotify"));
        assert!(config.get_app_mute("SPOTIFY"));

        // Overwrite volume clamped to 150
        config.set_app_volume("discord".to_string(), 200);
        assert_eq!(config.get_app_volume("Discord"), 150);
    }
}
