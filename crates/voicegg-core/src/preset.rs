//! Audio preset representations and serialization.

use crate::dsp_types::{
    CompressorConfig, EqConfig, LimiterConfig, NoiseCancellerConfig, NoiseGateConfig,
    SmartVolumeConfig, SpatialConfig,
};
use crate::error::{CoreError, Result};
use serde::{Deserialize, Serialize};

/// Categories for VoiceGG presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetCategory {
    /// Presets tailored for specific games or gaming audio.
    Game,
    /// Presets tailored for voice chat clarity and intelligibility.
    Chat,
    /// Presets tailored for music, movies, or media consumption.
    Media,
    /// Presets tailored for auxiliary audio devices.
    Aux,
    /// Presets tailored for microphone processing and voice broadcast.
    Mic,
    /// User-created custom presets.
    Custom,
}

/// A complete audio processing preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// Schema version for forward/backward compatibility.
    pub schema: u32,
    /// Unique identifier for the preset.
    pub id: String,
    /// Human-readable title of the preset.
    pub name: String,
    /// Optional description of the sound profile or intended game.
    #[serde(default)]
    pub description: String,
    /// Primary category of the preset.
    pub category: PresetCategory,
    /// Tags for categorization and quick search (e.g. "fps", "footsteps", "apex").
    #[serde(default)]
    pub tags: Vec<String>,
    /// Equalizer settings.
    pub eq: EqConfig,
    /// Optional noise cancellation settings (primarily used for Mic and Chat).
    #[serde(default)]
    pub noise_canceller: Option<NoiseCancellerConfig>,
    /// Optional compressor settings (primarily used for Mic).
    #[serde(default)]
    pub compressor: Option<CompressorConfig>,
    /// Optional noise gate settings (primarily used for Mic).
    #[serde(default)]
    pub noise_gate: Option<NoiseGateConfig>,
    /// Optional output limiter settings.
    #[serde(default)]
    pub limiter: Option<LimiterConfig>,
    /// Optional 3D spatial surround virtualization configuration.
    #[serde(default)]
    pub spatial: Option<SpatialConfig>,
    /// Optional smart volume leveling configuration.
    #[serde(default)]
    pub smart_volume: Option<SmartVolumeConfig>,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            schema: Self::CURRENT_SCHEMA,
            id: "flat".to_string(),
            name: "Flat".to_string(),
            description: "Flat reference audio preset".to_string(),
            category: PresetCategory::Game,
            tags: vec!["flat".to_string(), "neutral".to_string()],
            eq: EqConfig::default(),
            noise_canceller: None,
            compressor: None,
            noise_gate: None,
            limiter: Some(LimiterConfig::default()),
            spatial: None,
            smart_volume: None,
        }
    }
}

impl Preset {
    /// Current schema version.
    pub const CURRENT_SCHEMA: u32 = 1;

    /// Validates preset values to ensure they do not exceed safe DSP limits.
    pub fn validate(&self) -> Result<()> {
        let trimmed_id = self.id.trim();
        if trimmed_id.is_empty() || self.id != trimmed_id {
            return Err(CoreError::InvalidPreset(
                "Preset ID cannot be empty or have leading/trailing whitespace".to_string(),
            ));
        }
        if self.id.len() > 64 {
            return Err(CoreError::InvalidPreset(format!(
                "Preset ID length {} exceeds maximum of 64 characters",
                self.id.len()
            )));
        }
        if !self
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(CoreError::InvalidPreset(format!(
                "Preset ID '{}' contains disallowed characters (allowed: [a-zA-Z0-9_-])",
                self.id
            )));
        }

        let trimmed_name = self.name.trim();
        if trimmed_name.is_empty() {
            return Err(CoreError::InvalidPreset(
                "Preset name cannot be empty".to_string(),
            ));
        }
        if self.name.chars().count() > 100 {
            return Err(CoreError::InvalidPreset(
                "Preset name length exceeds maximum of 100 characters".to_string(),
            ));
        }
        if self.description.chars().count() > 500 {
            return Err(CoreError::InvalidPreset(
                "Preset description length exceeds maximum of 500 characters".to_string(),
            ));
        }
        if self.tags.len() > 16 {
            return Err(CoreError::InvalidPreset(format!(
                "Preset tag count {} exceeds maximum of 16",
                self.tags.len()
            )));
        }
        for tag in &self.tags {
            if tag.chars().count() > 64 {
                return Err(CoreError::InvalidPreset(
                    "Preset tag length exceeds maximum of 64 characters".to_string(),
                ));
            }
        }

        self.eq.validate()?;
        if let Some(ref nc) = self.noise_canceller {
            nc.validate()?;
        }
        if let Some(ref comp) = self.compressor {
            comp.validate()?;
        }
        if let Some(ref gate) = self.noise_gate {
            gate.validate()?;
        }
        if let Some(ref lim) = self.limiter {
            lim.validate()?;
        }
        if let Some(ref sp) = self.spatial {
            sp.validate()?;
        }
        if let Some(ref sv) = self.smart_volume {
            sv.validate()?;
        }
        Ok(())
    }

    /// Returns a list of all built-in presets across Game, Chat, Media, and Mic.
    #[must_use]
    pub fn builtin_presets() -> Vec<Preset> {
        vec![
            // Game Presets
            Self::create_game_preset(
                "game_flat",
                "Flat (Gaming)",
                "Neutral reference response without frequency coloration",
                &["flat", "reference", "neutral"],
                [0.0; 10],
            ),
            Self::create_game_preset(
                "game_cs2",
                "Counter-Strike 2",
                "Footstep isolation, bomb defusal cues, and gunshot punch for CS2",
                &["cs2", "tactical", "footsteps", "fps"],
                [-3.0, -1.5, 0.0, 0.5, 1.5, 3.0, 4.5, 3.5, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_apex",
                "Apex Legends",
                "Shield cracking, sliding cues, and directional footsteps for Apex",
                &["apex", "battle_royale", "footsteps", "fps"],
                [-2.5, -1.0, 0.0, 0.5, 2.0, 4.0, 4.5, 3.5, 1.5, 0.0],
            ),
            Self::create_game_preset(
                "game_overwatch2",
                "Overwatch 2",
                "Character footsteps and ultimate audio cue enhancement",
                &["overwatch", "hero_shooter", "cues", "fps"],
                [-1.0, 0.0, 0.5, 1.0, 2.0, 3.5, 4.0, 2.5, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_valorant",
                "Valorant",
                "Precision footstep clarity and ability detection (headphone tuning)",
                &["valorant", "tactical", "footsteps", "fps"],
                [-4.0, -2.0, 0.0, 1.0, 2.0, 3.5, 5.0, 4.0, 1.5, 0.0],
            ),
            Self::create_game_preset(
                "game_r6",
                "Rainbow Six Siege",
                "Barricade destruction isolation and vertical footstep cues",
                &["r6", "siege", "tactical", "footsteps", "fps"],
                [-3.0, -1.0, 0.0, 1.0, 2.0, 3.5, 4.0, 3.0, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_warzone",
                "Call of Duty: Warzone",
                "Suppresses explosion rumble and amplifies sprint footsteps and armor breaks",
                &["warzone", "cod", "battle_royale", "footsteps", "fps"],
                [-4.0, -2.0, 0.0, 0.5, 1.5, 3.0, 4.5, 3.5, 1.0, -1.0],
            ),
            Self::create_game_preset(
                "game_tarkov",
                "Escape from Tarkov",
                "Softens ear-piercing gunshots while isolating grass movement and wood footsteps",
                &["tarkov", "hardcore", "footsteps", "fps"],
                [-2.0, 0.0, 0.5, 1.5, 2.5, 4.0, 3.5, 2.0, 0.0, -2.0],
            ),
            Self::create_game_preset(
                "game_pubg",
                "PUBG: BATTLEGROUNDS",
                "Enhances distant vehicle engine audio and grass crawling footsteps",
                &["pubg", "battle_royale", "footsteps", "fps"],
                [-3.0, -1.5, 0.0, 1.0, 2.0, 3.5, 4.0, 3.0, 1.5, 0.0],
            ),
            Self::create_game_preset(
                "game_fortnite",
                "Fortnite",
                "Building placement audio cues, chest hum clarity, and glider positioning",
                &["fortnite", "battle_royale", "building", "fps"],
                [-1.0, 0.0, 1.0, 1.5, 2.0, 3.0, 3.5, 2.5, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_footsteps",
                "Competitive Footsteps",
                "Universal footstep isolation by attenuating masking bass rumble",
                &["footsteps", "competitive", "fps"],
                [-6.0, -3.0, -1.0, 1.0, 2.5, 4.5, 5.0, 3.0, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_immersive",
                "Deep Immersion",
                "Cinematic sub-bass rumble with detailed top-end spatial cues",
                &["immersive", "cinematic", "bass", "rpg"],
                [5.0, 4.0, 2.0, 0.0, -1.0, 0.0, 1.5, 2.5, 3.5, 4.0],
            ),
            Self::create_game_preset(
                "game_finals",
                "The Finals",
                "Destruction debris attenuation and sprint audio cue clarity",
                &["finals", "fps", "destruction", "footsteps"],
                [-3.0, -1.5, 0.0, 1.0, 2.0, 3.5, 4.5, 3.5, 1.5, 0.0],
            ),
            Self::create_game_preset(
                "game_rust",
                "Rust",
                "Isolates footstep rustling, gunshot directionality, and code lock beeps",
                &["rust", "survival", "footsteps", "pvp"],
                [-4.0, -2.0, 0.0, 1.0, 2.5, 4.0, 4.5, 3.0, 1.0, -1.0],
            ),
            Self::create_game_preset(
                "game_dota2",
                "Dota 2",
                "Spell cast clarity and ping intelligibility during teamfights",
                &["dota2", "moba", "teamfight", "strategy"],
                [-2.0, 0.0, 1.0, 1.5, 2.0, 2.5, 2.5, 2.0, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_league",
                "League of Legends",
                "Skillshot audio cue isolation and objective ping clarity",
                &["league", "lol", "moba", "esports"],
                [-2.0, 0.0, 1.0, 1.5, 2.0, 2.5, 3.0, 2.0, 1.0, 0.0],
            ),
            Self::create_game_preset(
                "game_minecraft",
                "Minecraft",
                "Subtle cave ambiances, mob footsteps, and mining audio enhancement",
                &["minecraft", "sandbox", "cues", "mining"],
                [1.0, 1.5, 1.0, 0.5, 1.0, 2.0, 3.0, 2.5, 1.5, 0.5],
            ),
            Self::create_game_preset(
                "game_deadlock",
                "Deadlock",
                "Zipline, ability cooldown cues, and third-person lane footstep clarity for Deadlock",
                &["deadlock", "moba", "shooter", "cues", "fps"],
                [-2.5, -1.0, 0.0, 1.0, 2.0, 3.5, 4.0, 3.0, 1.5, 0.0],
            ),
            Self::create_game_preset(
                "game_marvel_rivals",
                "Marvel Rivals",
                "Tames teamfight explosion low-end while lifting ultimate callouts and flanker footsteps",
                &["marvel_rivals", "hero_shooter", "cues", "footsteps"],
                [-1.5, -0.5, 0.5, 1.0, 2.5, 3.5, 4.5, 3.0, 1.5, 0.0],
            ),
            // Chat Presets
            Self::create_chat_preset_with_ai(
                "chat_flat",
                "Flat (Chat)",
                "Neutral uncolored voice chat reference",
                &["chat", "flat", "neutral"],
                [0.0; 10],
                NoiseCancellerConfig {
                    enabled: false,
                    amount: 0.0,
                    ..Default::default()
                },
            ),
            Self::create_chat_preset(
                "chat_clear_voice",
                "Clear Voice",
                "Enhances vocal intelligibility by cutting low boom and boosting presence",
                &["voice", "clarity", "discord"],
                [-6.0, -3.0, 0.0, 1.0, 2.5, 3.5, 4.0, 2.5, 0.0, -2.0],
            ),
            Self::create_chat_preset(
                "chat_esports_comms",
                "Esports Comms",
                "Bandpass speech isolation for Discord during loud tournament play",
                &["comms", "esports", "clarity", "discord"],
                [-8.0, -4.0, 0.0, 2.0, 3.5, 4.5, 4.0, 2.0, -2.0, -6.0],
            ),
            Self::create_chat_preset(
                "chat_reduce_boom",
                "Reduce Boom",
                "Cuts muddy 150-300 Hz frequencies from cheap or bass-heavy mics",
                &["voice", "anti_boom", "clean"],
                [-4.0, -3.0, -4.0, -3.0, 0.0, 1.5, 2.0, 1.5, 0.0, 0.0],
            ),
            Self::create_chat_preset(
                "chat_warm",
                "Warm Voice",
                "Full-bodied, smooth vocal tone for prolonged listening comfort",
                &["voice", "warm", "smooth"],
                [0.0, 1.0, 2.0, 1.5, 0.5, 0.0, 1.0, 1.5, 0.0, -1.0],
            ),
            // Media Presets
            Self::create_media_preset(
                "media_flat",
                "Flat (Media)",
                "Clean uncolored media listening reference",
                &["media", "flat", "neutral"],
                [0.0; 10],
            ),
            Self::create_media_preset(
                "media_music_bass",
                "Music Bass Boost",
                "Punchy low-end emphasis for electronic, hip-hop, and rock tracks",
                &["music", "bass", "edm", "rock"],
                [5.5, 4.5, 3.0, 1.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.5],
            ),
            Self::create_media_preset(
                "media_podcast",
                "Podcast & Speech",
                "Optimized for dialogue clarity, interviews, and audiobooks",
                &["podcast", "speech", "dialogue"],
                [-4.0, -2.0, 0.0, 1.0, 2.5, 3.0, 3.5, 2.0, -1.0, -3.0],
            ),
            Self::create_media_preset(
                "media_movie",
                "Movie Theater",
                "Expansive dynamic range with impactful cinematic bass and crisp dialogue",
                &["movie", "cinema", "wide"],
                [4.0, 3.0, 1.5, 0.0, 0.0, 1.5, 2.0, 2.5, 3.0, 3.5],
            ),
            // Aux Presets
            Self::create_aux_preset(
                "aux_flat",
                "Flat (Aux)",
                "Neutral reference response for auxiliary audio",
                &["aux", "flat", "neutral"],
                [0.0; 10],
            ),
            Self::create_aux_preset(
                "aux_warm",
                "Warm Aux",
                "Full-bodied sound with gentle low-mid presence",
                &["aux", "warm", "smooth"],
                [1.5, 2.0, 1.5, 1.0, 0.5, 0.0, 0.0, 0.5, 0.0, -0.5],
            ),
            Self::create_aux_preset(
                "aux_voice",
                "Voice Aux",
                "Optimized speech clarity for auxiliary voice inputs",
                &["aux", "voice", "speech"],
                [-3.0, -1.0, 0.0, 1.5, 2.5, 3.0, 3.0, 2.0, 0.0, -1.0],
            ),
            // Mic Presets (Complete 12-Preset SteelSeries-Parity Studio Suite)
            Self::create_mic_preset(
                "mic_flat",
                "Flat / Reference",
                "Uncolored neutral studio reference with AI suppression, gate, and compression bypassed",
                &["mic", "flat", "reference", "neutral"],
                [
                    (32.0, crate::dsp_types::FilterType::LowShelf, 0.0, 1.0),
                    (64.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (125.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (250.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (500.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (2000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (4000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (8000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (16000.0, crate::dsp_types::FilterType::HighShelf, 0.0, 1.0),
                ],
                NoiseCancellerConfig {
                    enabled: false,
                    amount: 0.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: false,
                    threshold_db: -45.0,
                    attack_ms: 4.0,
                    hold_ms: 160.0,
                    release_ms: 200.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: false,
                    threshold_db: -20.0,
                    ratio: 2.0,
                    attack_ms: 10.0,
                    release_ms: 140.0,
                    makeup_gain_db: 0.0,
                    knee_db: 3.0,
                },
            ),
            Self::create_mic_preset(
                "mic_balanced",
                "Balanced",
                "Clean everyday vocal balance with 80 Hz rumble cut, gentle 3 kHz clarity, and 50% AI noise suppression",
                &["mic", "balanced", "natural", "everyday"],
                [
                    (80.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (140.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (260.0, crate::dsp_types::FilterType::Peak, -0.5, 1.1),
                    (500.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (2000.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (3000.0, crate::dsp_types::FilterType::Peak, 1.5, 1.1),
                    (5500.0, crate::dsp_types::FilterType::Peak, 0.0, 1.1),
                    (9000.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (14000.0, crate::dsp_types::FilterType::HighShelf, 0.5, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 50.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -46.0,
                    attack_ms: 4.0,
                    hold_ms: 180.0,
                    release_ms: 220.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -22.0,
                    ratio: 2.2,
                    attack_ms: 12.0,
                    release_ms: 150.0,
                    makeup_gain_db: 1.0,
                    knee_db: 4.0,
                },
            ),
            Self::create_mic_preset(
                "mic_broadcast_low",
                "Broadcast Low Pitch",
                "Rich studio broadcast sound tailored for deeper voices with 80 Hz HPF, 120 Hz body, 300 Hz mud cut, and 75% AI suppression",
                &["mic", "broadcast", "studio", "streaming", "low_pitch"],
                [
                    (80.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (120.0, crate::dsp_types::FilterType::Peak, 3.0, 1.0),
                    (200.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (300.0, crate::dsp_types::FilterType::Peak, -2.5, 1.3),
                    (600.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1200.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (2200.0, crate::dsp_types::FilterType::Peak, 1.0, 1.0),
                    (3500.0, crate::dsp_types::FilterType::Peak, 2.5, 1.1),
                    (6500.0, crate::dsp_types::FilterType::Peak, 0.5, 1.2),
                    (10000.0, crate::dsp_types::FilterType::HighShelf, 1.5, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 75.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -44.0,
                    attack_ms: 3.0,
                    hold_ms: 170.0,
                    release_ms: 200.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -20.0,
                    ratio: 3.0,
                    attack_ms: 8.0,
                    release_ms: 140.0,
                    makeup_gain_db: 1.5,
                    knee_db: 3.5,
                },
            ),
            Self::create_mic_preset(
                "mic_broadcast_high",
                "Broadcast High Pitch",
                "Warm studio broadcast profile for higher-pitched voices with 160 Hz fullness, 6.5 kHz de-essing, and 75% AI suppression",
                &["mic", "broadcast", "studio", "streaming", "high_pitch"],
                [
                    (85.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (160.0, crate::dsp_types::FilterType::Peak, 2.0, 1.0),
                    (280.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (450.0, crate::dsp_types::FilterType::Peak, -2.0, 1.3),
                    (900.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1600.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (2500.0, crate::dsp_types::FilterType::Peak, 2.0, 1.1),
                    (4500.0, crate::dsp_types::FilterType::Peak, 0.0, 1.2),
                    (6500.0, crate::dsp_types::FilterType::Peak, -2.0, 1.8),
                    (11000.0, crate::dsp_types::FilterType::HighShelf, 1.0, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 75.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -44.0,
                    attack_ms: 3.0,
                    hold_ms: 170.0,
                    release_ms: 200.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -20.0,
                    ratio: 3.0,
                    attack_ms: 8.0,
                    release_ms: 140.0,
                    makeup_gain_db: 1.5,
                    knee_db: 3.5,
                },
            ),
            Self::create_mic_preset(
                "mic_deep_voice",
                "Deep Voice",
                "Authoritative deep radio warmth (+4.5 dB @ 110 Hz, +2.5 dB @ 180 Hz) with 350 Hz mud scoop and 75% AI suppression",
                &["mic", "deep", "radio", "warm", "bass"],
                [
                    (70.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (110.0, crate::dsp_types::FilterType::Peak, 4.5, 1.0),
                    (180.0, crate::dsp_types::FilterType::Peak, 2.5, 1.1),
                    (350.0, crate::dsp_types::FilterType::Peak, -3.0, 1.4),
                    (700.0, crate::dsp_types::FilterType::Peak, -0.5, 1.0),
                    (1400.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (3000.0, crate::dsp_types::FilterType::Peak, 1.5, 1.1),
                    (5500.0, crate::dsp_types::FilterType::Peak, 0.0, 1.2),
                    (8500.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (12000.0, crate::dsp_types::FilterType::HighShelf, 0.5, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 75.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -44.0,
                    attack_ms: 3.5,
                    hold_ms: 180.0,
                    release_ms: 220.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -19.0,
                    ratio: 3.2,
                    attack_ms: 9.0,
                    release_ms: 150.0,
                    makeup_gain_db: 1.5,
                    knee_db: 4.0,
                },
            ),
            Self::create_mic_preset(
                "mic_crisp",
                "Crisp",
                "Articulate high-definition clarity with 95 Hz HPF, 250 Hz de-mud, +3.5 dB @ 3.5 kHz presence, and +3.0 dB @ 8 kHz air",
                &["mic", "crisp", "bright", "clarity", "air"],
                [
                    (95.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (150.0, crate::dsp_types::FilterType::Peak, -1.0, 1.0),
                    (250.0, crate::dsp_types::FilterType::Peak, -2.5, 1.3),
                    (500.0, crate::dsp_types::FilterType::Peak, -0.5, 1.0),
                    (1000.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (2000.0, crate::dsp_types::FilterType::Peak, 1.5, 1.0),
                    (3500.0, crate::dsp_types::FilterType::Peak, 3.5, 1.1),
                    (5500.0, crate::dsp_types::FilterType::Peak, 1.5, 1.2),
                    (8000.0, crate::dsp_types::FilterType::Peak, 3.0, 1.0),
                    (12000.0, crate::dsp_types::FilterType::HighShelf, 1.5, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 75.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -43.0,
                    attack_ms: 3.0,
                    hold_ms: 160.0,
                    release_ms: 200.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -20.0,
                    ratio: 2.8,
                    attack_ms: 8.0,
                    release_ms: 130.0,
                    makeup_gain_db: 1.2,
                    knee_db: 3.5,
                },
            ),
            Self::create_mic_preset(
                "mic_less_nasal",
                "Less Nasal",
                "Surgical nasal resonance reduction (-4.5 dB @ 950 Hz, -2.5 dB @ 1.6 kHz) with natural low warmth and 70% AI suppression",
                &["mic", "less_nasal", "corrective", "clean"],
                [
                    (85.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (140.0, crate::dsp_types::FilterType::Peak, 1.5, 1.0),
                    (300.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (600.0, crate::dsp_types::FilterType::Peak, -0.5, 1.0),
                    (950.0, crate::dsp_types::FilterType::Peak, -4.5, 2.2),
                    (1600.0, crate::dsp_types::FilterType::Peak, -2.5, 1.6),
                    (2800.0, crate::dsp_types::FilterType::Peak, 1.0, 1.1),
                    (4500.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (6000.0, crate::dsp_types::FilterType::Peak, 1.5, 1.1),
                    (11000.0, crate::dsp_types::FilterType::HighShelf, 0.5, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 70.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -44.0,
                    attack_ms: 3.5,
                    hold_ms: 170.0,
                    release_ms: 210.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -21.0,
                    ratio: 2.6,
                    attack_ms: 10.0,
                    release_ms: 145.0,
                    makeup_gain_db: 1.2,
                    knee_db: 4.0,
                },
            ),
            Self::create_mic_preset(
                "mic_less_harsh",
                "Less Harsh (De-Essed)",
                "Smooths piercing sibilance and bright condenser harshness (-4.0 dB @ 5.5 kHz, -3.5 dB @ 8 kHz) with 70% AI suppression",
                &["mic", "de_esser", "smooth", "less_harsh"],
                [
                    (85.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (160.0, crate::dsp_types::FilterType::Peak, 1.5, 1.0),
                    (320.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (700.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1500.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (2800.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (4200.0, crate::dsp_types::FilterType::Peak, -1.5, 1.5),
                    (5500.0, crate::dsp_types::FilterType::Peak, -4.0, 2.0),
                    (8000.0, crate::dsp_types::FilterType::Peak, -3.5, 1.8),
                    (12000.0, crate::dsp_types::FilterType::HighShelf, -1.0, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 70.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -44.0,
                    attack_ms: 3.5,
                    hold_ms: 170.0,
                    release_ms: 210.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -21.0,
                    ratio: 2.6,
                    attack_ms: 10.0,
                    release_ms: 150.0,
                    makeup_gain_db: 1.0,
                    knee_db: 4.0,
                },
            ),
            Self::create_mic_preset(
                "mic_podcast",
                "Podcast Studio",
                "Polished long-form studio voiceover with 80 Hz HPF, 130 Hz warmth, 320 Hz cleanup, 3.2:1 broadcast compression, and 70% AI suppression",
                &["mic", "podcast", "warm", "studio", "voiceover"],
                [
                    (80.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (130.0, crate::dsp_types::FilterType::Peak, 2.5, 1.0),
                    (220.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (320.0, crate::dsp_types::FilterType::Peak, -2.0, 1.3),
                    (650.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1300.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (2500.0, crate::dsp_types::FilterType::Peak, 1.0, 1.0),
                    (4000.0, crate::dsp_types::FilterType::Peak, 2.0, 1.1),
                    (7500.0, crate::dsp_types::FilterType::Peak, 0.5, 1.1),
                    (12000.0, crate::dsp_types::FilterType::HighShelf, 1.0, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 70.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -45.0,
                    attack_ms: 4.0,
                    hold_ms: 190.0,
                    release_ms: 230.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -21.0,
                    ratio: 3.2,
                    attack_ms: 10.0,
                    release_ms: 160.0,
                    makeup_gain_db: 1.5,
                    knee_db: 4.0,
                },
            ),
            Self::create_mic_preset(
                "mic_streamer",
                "Noisy Room / Anti-Keyboard",
                "Maximum 88% Voice-Only AI isolation, 100 Hz HPF, tight -38 dBFS RMS gate, and 3.5:1 compression for AC/fan/mechanical keyboard rejection",
                &["mic", "streamer", "anti_keyboard", "noisy_room", "gaming"],
                [
                    (100.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (160.0, crate::dsp_types::FilterType::Peak, 1.5, 1.1),
                    (280.0, crate::dsp_types::FilterType::Peak, -2.0, 1.3),
                    (550.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1100.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (2000.0, crate::dsp_types::FilterType::Peak, 1.5, 1.0),
                    (3000.0, crate::dsp_types::FilterType::Peak, 2.5, 1.2),
                    (5500.0, crate::dsp_types::FilterType::Peak, 0.0, 1.2),
                    (8500.0, crate::dsp_types::FilterType::Peak, -1.0, 1.2),
                    (12000.0, crate::dsp_types::FilterType::HighShelf, 0.0, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 88.0,
                    vad_threshold: 0.55,
                    background_suppression: true,
                    impact_suppression: true,
                    ambient_reduction: true,
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -38.0,
                    attack_ms: 3.0,
                    hold_ms: 150.0,
                    release_ms: 190.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -18.0,
                    ratio: 3.5,
                    attack_ms: 7.0,
                    release_ms: 130.0,
                    makeup_gain_db: 1.2,
                    knee_db: 3.5,
                },
            ),
            Self::create_mic_preset(
                "mic_clarity_low",
                "Clarity Low Pitch",
                "De-booms deep or proximity-heavy voices (90 Hz HPF, -3.0 dB @ 180 Hz) while lifting 2.5 kHz & 6 kHz intelligibility",
                &["mic", "clarity", "de_boom", "low_pitch"],
                [
                    (90.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (180.0, crate::dsp_types::FilterType::Peak, -3.0, 1.3),
                    (320.0, crate::dsp_types::FilterType::Peak, -1.5, 1.2),
                    (650.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (1200.0, crate::dsp_types::FilterType::Peak, 1.0, 1.0),
                    (2500.0, crate::dsp_types::FilterType::Peak, 3.0, 1.1),
                    (4000.0, crate::dsp_types::FilterType::Peak, 1.5, 1.1),
                    (6000.0, crate::dsp_types::FilterType::Peak, 2.0, 1.1),
                    (9500.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (13000.0, crate::dsp_types::FilterType::HighShelf, 0.5, 0.707),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 70.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -44.0,
                    attack_ms: 3.5,
                    hold_ms: 170.0,
                    release_ms: 210.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -20.0,
                    ratio: 2.8,
                    attack_ms: 9.0,
                    release_ms: 145.0,
                    makeup_gain_db: 1.2,
                    knee_db: 3.5,
                },
            ),
            Self::create_mic_preset(
                "mic_walkie",
                "Walkie-Talkie",
                "Tactical radio bandpass (320 Hz HighPass + 3.2 kHz LowPass, +4.0 dB @ 1.5 kHz) with punchy 6:1 radio compression",
                &["mic", "walkie", "radio", "tactical", "fx"],
                [
                    (320.0, crate::dsp_types::FilterType::HighPass, 0.0, 0.707),
                    (500.0, crate::dsp_types::FilterType::Peak, -1.5, 1.0),
                    (800.0, crate::dsp_types::FilterType::Peak, 1.0, 1.0),
                    (1100.0, crate::dsp_types::FilterType::Peak, 2.0, 1.2),
                    (1500.0, crate::dsp_types::FilterType::Peak, 4.0, 1.4),
                    (2100.0, crate::dsp_types::FilterType::Peak, 2.0, 1.2),
                    (2600.0, crate::dsp_types::FilterType::Peak, 0.5, 1.0),
                    (3200.0, crate::dsp_types::FilterType::LowPass, 0.0, 0.707),
                    (6000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                    (10000.0, crate::dsp_types::FilterType::Peak, 0.0, 1.0),
                ],
                NoiseCancellerConfig {
                    enabled: true,
                    amount: 65.0,
                    ..Default::default()
                },
                NoiseGateConfig {
                    enabled: true,
                    threshold_db: -40.0,
                    attack_ms: 2.5,
                    hold_ms: 140.0,
                    release_ms: 180.0,
                    hysteresis_db: 6.0,
                },
                CompressorConfig {
                    enabled: true,
                    threshold_db: -24.0,
                    ratio: 6.0,
                    attack_ms: 5.0,
                    release_ms: 120.0,
                    makeup_gain_db: 1.5,
                    knee_db: 2.5,
                },
            ),
        ]
    }

    /// Looks up a built-in preset by its unique ID (with legacy alias resolution for `mic_broadcast`).
    #[must_use]
    pub fn get_preset_by_id(id: &str) -> Option<Preset> {
        let resolved_id = if id.eq_ignore_ascii_case("mic_broadcast") {
            "mic_broadcast_low"
        } else {
            id
        };
        Self::builtin_presets()
            .into_iter()
            .find(|p| p.id.eq_ignore_ascii_case(resolved_id))
    }

    fn create_game_preset(
        id: &str,
        name: &str,
        desc: &str,
        tags: &[&str],
        gains: [f32; 10],
    ) -> Self {
        Self {
            schema: Self::CURRENT_SCHEMA,
            id: id.to_string(),
            name: name.to_string(),
            description: desc.to_string(),
            category: PresetCategory::Game,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            eq: Self::make_10_band_eq(gains, 0.0, 0.0, 0.0),
            noise_canceller: None,
            compressor: None,
            noise_gate: None,
            limiter: Some(LimiterConfig {
                enabled: true,
                ceiling_db: -0.5,
                release_ms: 50.0,
            }),
            spatial: None,
            smart_volume: None,
        }
    }

    fn create_chat_preset(
        id: &str,
        name: &str,
        desc: &str,
        tags: &[&str],
        gains: [f32; 10],
    ) -> Self {
        Self::create_chat_preset_with_ai(
            id,
            name,
            desc,
            tags,
            gains,
            NoiseCancellerConfig {
                enabled: true,
                amount: 60.0,
                vad_threshold: 0.5,
                ..Default::default()
            },
        )
    }

    fn create_chat_preset_with_ai(
        id: &str,
        name: &str,
        desc: &str,
        tags: &[&str],
        gains: [f32; 10],
        noise_canceller: NoiseCancellerConfig,
    ) -> Self {
        Self {
            schema: Self::CURRENT_SCHEMA,
            id: id.to_string(),
            name: name.to_string(),
            description: desc.to_string(),
            category: PresetCategory::Chat,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            eq: Self::make_10_band_eq(gains, 0.0, 0.0, 0.0),
            noise_canceller: Some(noise_canceller),
            compressor: None,
            noise_gate: None,
            limiter: Some(LimiterConfig {
                enabled: true,
                ceiling_db: -0.5,
                release_ms: 50.0,
            }),
            spatial: None,
            smart_volume: None,
        }
    }

    fn create_media_preset(
        id: &str,
        name: &str,
        desc: &str,
        tags: &[&str],
        gains: [f32; 10],
    ) -> Self {
        Self {
            schema: Self::CURRENT_SCHEMA,
            id: id.to_string(),
            name: name.to_string(),
            description: desc.to_string(),
            category: PresetCategory::Media,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            eq: Self::make_10_band_eq(gains, 0.0, 0.0, 0.0),
            noise_canceller: None,
            compressor: None,
            noise_gate: None,
            limiter: Some(LimiterConfig {
                enabled: true,
                ceiling_db: -0.5,
                release_ms: 50.0,
            }),
            spatial: None,
            smart_volume: None,
        }
    }

    fn create_aux_preset(
        id: &str,
        name: &str,
        desc: &str,
        tags: &[&str],
        gains: [f32; 10],
    ) -> Self {
        Self {
            schema: Self::CURRENT_SCHEMA,
            id: id.to_string(),
            name: name.to_string(),
            description: desc.to_string(),
            category: PresetCategory::Aux,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            eq: Self::make_10_band_eq(gains, 0.0, 0.0, 0.0),
            noise_canceller: None,
            compressor: None,
            noise_gate: None,
            limiter: Some(LimiterConfig {
                enabled: true,
                ceiling_db: -0.5,
                release_ms: 50.0,
            }),
            spatial: None,
            smart_volume: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn create_mic_preset(
        id: &str,
        name: &str,
        desc: &str,
        tags: &[&str],
        band_specs: [(f32, crate::dsp_types::FilterType, f32, f32); 10],
        noise_canceller: NoiseCancellerConfig,
        noise_gate: NoiseGateConfig,
        compressor: CompressorConfig,
    ) -> Self {
        use crate::dsp_types::EqBand;
        let bands = band_specs
            .iter()
            .map(|&(freq_hz, filter_type, gain_db, q)| EqBand {
                freq_hz,
                gain_db,
                q,
                filter_type,
                enabled: true,
            })
            .collect();

        Self {
            schema: Self::CURRENT_SCHEMA,
            id: id.to_string(),
            name: name.to_string(),
            description: desc.to_string(),
            category: PresetCategory::Mic,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            eq: EqConfig {
                enabled: true,
                bands,
                bass_db: 0.0,
                voice_db: 0.0,
                treble_db: 0.0,
                input_gain_db: 0.0,
            },
            noise_canceller: Some(noise_canceller),
            compressor: Some(compressor),
            noise_gate: Some(noise_gate),
            limiter: Some(LimiterConfig {
                enabled: true,
                ceiling_db: -0.5,
                release_ms: 40.0,
            }),
            spatial: None,
            smart_volume: None,
        }
    }

    fn make_10_band_eq(gains: [f32; 10], bass: f32, voice: f32, treble: f32) -> EqConfig {
        use crate::dsp_types::{EqBand, FilterType};
        let freqs = [
            (32.0, FilterType::LowShelf),
            (64.0, FilterType::Peak),
            (125.0, FilterType::Peak),
            (250.0, FilterType::Peak),
            (500.0, FilterType::Peak),
            (1000.0, FilterType::Peak),
            (2000.0, FilterType::Peak),
            (4000.0, FilterType::Peak),
            (8000.0, FilterType::Peak),
            (16000.0, FilterType::HighShelf),
        ];

        let bands = freqs
            .iter()
            .zip(gains.iter())
            .map(|(&(freq_hz, filter_type), &gain_db)| EqBand {
                freq_hz,
                gain_db,
                q: 1.0,
                filter_type,
                enabled: true,
            })
            .collect();

        EqConfig {
            enabled: true,
            bands,
            bass_db: bass,
            voice_db: voice,
            treble_db: treble,
            input_gain_db: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_builtin_presets_are_valid() {
        let presets = Preset::builtin_presets();
        assert!(!presets.is_empty(), "Builtin presets should not be empty");
        for p in &presets {
            assert!(
                p.validate().is_ok(),
                "Preset '{}' failed validation: {:?}",
                p.name,
                p.validate()
            );
        }
    }

    #[test]
    fn test_lookup_game_preset() {
        let cs2 = Preset::get_preset_by_id("game_cs2");
        assert!(cs2.is_some());
        assert_eq!(cs2.unwrap().category, PresetCategory::Game);
    }

    #[test]
    fn test_lookup_apex_and_finals_presets() {
        let apex = Preset::get_preset_by_id("game_apex").expect("game_apex preset missing");
        assert_eq!(apex.category, PresetCategory::Game);
        assert!(apex.tags.contains(&"apex".to_string()));

        let finals = Preset::get_preset_by_id("game_finals").expect("game_finals preset missing");
        assert_eq!(finals.category, PresetCategory::Game);
        assert!(finals.tags.contains(&"finals".to_string()));
    }

    #[test]
    fn test_lookup_deadlock_and_marvel_rivals_presets() {
        let deadlock =
            Preset::get_preset_by_id("game_deadlock").expect("game_deadlock preset missing");
        assert_eq!(deadlock.category, PresetCategory::Game);
        assert!(deadlock.tags.contains(&"deadlock".to_string()));
        assert!(deadlock.validate().is_ok());

        let rivals = Preset::get_preset_by_id("game_marvel_rivals")
            .expect("game_marvel_rivals preset missing");
        assert_eq!(rivals.category, PresetCategory::Game);
        assert!(rivals.tags.contains(&"marvel_rivals".to_string()));
        assert!(rivals.validate().is_ok());
    }

    #[test]
    fn test_all_12_mic_presets_and_legacy_alias() {
        let mic_presets: Vec<Preset> = Preset::builtin_presets()
            .into_iter()
            .filter(|p| p.category == PresetCategory::Mic)
            .collect();
        assert_eq!(mic_presets.len(), 12, "Expected all 12 built-in Mic presets");

        let expected_ids = [
            "mic_flat",
            "mic_balanced",
            "mic_broadcast_low",
            "mic_broadcast_high",
            "mic_deep_voice",
            "mic_crisp",
            "mic_less_nasal",
            "mic_less_harsh",
            "mic_podcast",
            "mic_streamer",
            "mic_clarity_low",
            "mic_walkie",
        ];
        for id in expected_ids {
            let p = Preset::get_preset_by_id(id)
                .unwrap_or_else(|| panic!("Missing Mic preset '{id}'"));
            assert!(p.validate().is_ok());
            assert_eq!(p.eq.bands.len(), 10);
            if id != "mic_flat" {
                assert_eq!(
                    p.eq.bands[0].filter_type,
                    crate::dsp_types::FilterType::HighPass,
                    "Non-flat Mic preset '{id}' must have HighPass on band 0"
                );
                let comp = p.compressor.as_ref().unwrap();
                assert!(comp.makeup_gain_db <= 1.5);
                assert!((120.0..=180.0).contains(&comp.release_ms));
                let gate = p.noise_gate.as_ref().unwrap();
                assert!((140.0..=200.0).contains(&gate.hold_ms));
                assert!((180.0..=240.0).contains(&gate.release_ms));
            } else {
                assert!(!p.noise_canceller.as_ref().unwrap().enabled);
                assert!(!p.noise_gate.as_ref().unwrap().enabled);
                assert!(!p.compressor.as_ref().unwrap().enabled);
            }
        }

        // Legacy alias resolution: mic_broadcast -> mic_broadcast_low
        let legacy = Preset::get_preset_by_id("mic_broadcast").expect("legacy alias missing");
        assert_eq!(legacy.id, "mic_broadcast_low");

        // Flat chat must truly have AI disabled
        let chat_flat = Preset::get_preset_by_id("chat_flat").expect("chat_flat missing");
        assert!(!chat_flat.noise_canceller.as_ref().unwrap().enabled);
        assert_eq!(chat_flat.noise_canceller.as_ref().unwrap().amount, 0.0);
    }

    #[test]
    fn test_preset_validation_rejects_bad_metadata_and_subconfigs() {
        let mut p = Preset {
            id: "bad id with spaces!".to_string(),
            ..Default::default()
        };
        assert!(p.validate().is_err());

        p.id = "valid_id".to_string();
        p.noise_canceller = Some(NoiseCancellerConfig {
            amount: 150.0,
            ..Default::default()
        });
        assert!(p.validate().is_err());

        p.noise_canceller = None;
        p.compressor = Some(CompressorConfig {
            ratio: 0.5,
            ..Default::default()
        });
        assert!(p.validate().is_err());

        p.compressor = None;
        p.spatial = Some(SpatialConfig {
            enabled: true,
            immersion_pct: 120,
            distance_pct: 50,
        });
        assert!(p.validate().is_err());
    }

    #[test]
    #[ignore = "Manual export only to prevent dirtying git worktree during automated tests"]
    fn test_export_builtin_presets_to_repo() {
        let repo_presets = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("presets");
        if repo_presets.exists() {
            for p in Preset::builtin_presets() {
                let file_path = repo_presets.join(format!("{}.json", p.id));
                let json = serde_json::to_string_pretty(&p).unwrap();
                let _ = std::fs::write(file_path, json);
            }
        }
    }
}
