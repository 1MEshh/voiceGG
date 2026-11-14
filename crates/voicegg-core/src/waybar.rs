//! Waybar custom module JSON formatting and Pango markup helpers.

use serde::{Deserialize, Serialize};

/// JSON payload expected by Waybar's `custom/*` module (`return-type: "json"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaybarModuleOutput {
    /// Primary text displayed inside the Waybar pill (Pango-escaped).
    pub text: String,
    /// Alternate state identifier usable via `{alt}` or `format-icons`.
    pub alt: String,
    /// Multi-line tooltip text displayed on hover (Pango-escaped).
    pub tooltip: String,
    /// CSS classes applied to the `#custom-voicegg` widget.
    pub class: Vec<String>,
    /// Normalized master level percentage (0..=100) for `{percentage}` and icon tiers.
    pub percentage: u8,
}

impl WaybarModuleOutput {
    /// Returns a safe offline fallback payload so Waybar never errors when the daemon is stopped.
    #[must_use]
    pub fn offline() -> Self {
        Self {
            text: "󰝟 OFF".to_string(),
            alt: "offline".to_string(),
            tooltip: "VoiceGG daemon is offline.\nClick to launch.".to_string(),
            class: vec!["offline".to_string()],
            percentage: 0,
        }
    }
}

/// Snapshot of VoiceGG daemon state used to render a Waybar module payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaybarStatusInput {
    /// Master channel volume percentage (0..=150).
    pub master_volume: u8,
    /// Whether the Master output channel is muted.
    pub master_muted: bool,
    /// Whether the Microphone input channel is muted.
    pub mic_muted: bool,
    /// Whether live microphone monitoring (sidetone) is active.
    pub mic_monitor_enabled: bool,
    /// ChatMix balance between -100 (Full Game) and +100 (Full Chat).
    pub chatmix: i8,
    /// Currently auto-detected running game display name, if any.
    pub active_game: Option<String>,
    /// Active EQ preset identifier on the Game channel, if any.
    pub active_game_preset: Option<String>,
}

impl Default for WaybarStatusInput {
    fn default() -> Self {
        Self {
            master_volume: 100,
            master_muted: false,
            mic_muted: false,
            mic_monitor_enabled: false,
            chatmix: 0,
            active_game: None,
            active_game_preset: None,
        }
    }
}

/// Escapes special XML characters so dynamic labels are safe for Waybar Pango markup.
#[must_use]
pub fn escape_pango(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}
