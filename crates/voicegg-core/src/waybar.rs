//! Waybar custom module JSON formatting and Pango markup helpers.

use crate::channel::ChannelId;
use crate::config::calculate_chatmix_volume;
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

/// Per-channel volume and mute entry rendered in the Waybar tooltip breakdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaybarChannelLevel {
    /// Target audio channel.
    pub channel: ChannelId,
    /// Channel volume percentage (0..=150).
    pub volume: u8,
    /// Whether the channel is muted.
    pub muted: bool,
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
    /// Optional per-channel volume and mute breakdown for the tooltip.
    pub channel_levels: Vec<WaybarChannelLevel>,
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
            channel_levels: Vec::new(),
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

/// Formats a [`WaybarStatusInput`] snapshot into a [`WaybarModuleOutput`] payload.
#[must_use]
pub fn format_waybar_status(input: &WaybarStatusInput) -> WaybarModuleOutput {
    let master_vol = input.master_volume.min(150);
    let percentage = if input.master_muted {
        0
    } else {
        master_vol.min(100)
    };

    let chatmix = input.chatmix.clamp(-100, 100);
    let game_ratio = calculate_chatmix_volume(ChannelId::Game, 100, chatmix);
    let chat_ratio = calculate_chatmix_volume(ChannelId::Chat, 100, chatmix);

    let vol_icon = if input.master_muted {
        "󰝟"
    } else if master_vol == 0 {
        "󰕿"
    } else if master_vol <= 50 {
        "󰖀"
    } else {
        "󰕾"
    };

    let mic_icon = if input.mic_muted { "󰍭" } else { "󰍬" };

    let mut text = if input.master_muted {
        format!("{vol_icon} MUTED | {mic_icon}")
    } else {
        format!("{vol_icon} {master_vol}% | {mic_icon}")
    };

    if input.mic_monitor_enabled {
        text.push_str(" 󰋋");
    }

    let active_game_trimmed = input
        .active_game
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(game) = active_game_trimmed {
        text.push_str(&format!(" [󰊴 {}]", escape_pango(game)));
    }

    let mut classes = Vec::with_capacity(2);
    if input.master_muted {
        classes.push("muted".to_string());
    } else if master_vol > 100 {
        classes.push("critical".to_string());
    } else {
        classes.push("active".to_string());
    }
    if input.mic_muted {
        classes.push("mic-muted".to_string());
    }

    let alt = if input.master_muted {
        "muted"
    } else if master_vol > 100 {
        "critical"
    } else if input.mic_muted {
        "mic-muted"
    } else {
        "active"
    }
    .to_string();

    let master_state = if input.master_muted {
        "MUTED"
    } else if master_vol > 100 {
        "BOOST"
    } else {
        "ACTIVE"
    };
    let mic_state = if input.mic_muted { "MUTED" } else { "ACTIVE" };
    let monitor_state = if input.mic_monitor_enabled { "ON" } else { "OFF" };
    let preset_label = input
        .active_game_preset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("game_flat");

    let chatmix_label = if chatmix == 0 {
        "0".to_string()
    } else {
        format!("{chatmix:+}")
    };

    let mut tooltip_lines = vec![
        "VoiceGG — PipeWire Audio Suite".to_string(),
        format!("Master: {master_vol}% [{master_state}]"),
        format!("Mic: {mic_state} | Monitor: {monitor_state}"),
        format!("ChatMix: {chatmix_label} (Game {game_ratio}% / Chat {chat_ratio}%)"),
        format!("Game Preset: {}", escape_pango(preset_label)),
    ];

    if let Some(game) = active_game_trimmed {
        tooltip_lines.push(format!("Active Game: {}", escape_pango(game)));
    }

    if !input.channel_levels.is_empty() {
        let mut sorted = input.channel_levels.clone();
        sorted.sort_by_key(|entry| channel_sort_rank(entry.channel));
        tooltip_lines.push("Channels:".to_string());
        for entry in sorted {
            let vol = entry.volume.min(150);
            if entry.muted {
                tooltip_lines.push(format!(
                    "  {}: {}% [MUTED]",
                    escape_pango(entry.channel.display_name()),
                    vol
                ));
            } else {
                tooltip_lines.push(format!(
                    "  {}: {}%",
                    escape_pango(entry.channel.display_name()),
                    vol
                ));
            }
        }
    }

    WaybarModuleOutput {
        text,
        alt,
        tooltip: tooltip_lines.join("\n"),
        class: classes,
        percentage,
    }
}

const fn channel_sort_rank(channel: ChannelId) -> u8 {
    match channel {
        ChannelId::Master => 0,
        ChannelId::Game => 1,
        ChannelId::Chat => 2,
        ChannelId::Media => 3,
        ChannelId::Aux => 4,
        ChannelId::Mic => 5,
        ChannelId::StreamMix => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_waybar_json_serialization_schema() {
        let input = WaybarStatusInput {
            master_volume: 85,
            master_muted: false,
            mic_muted: false,
            mic_monitor_enabled: true,
            chatmix: 0,
            active_game: Some("Counter-Strike 2".to_string()),
            active_game_preset: Some("game_cs2".to_string()),
            ..Default::default()
        };
        let output = format_waybar_status(&input);
        let json_str = serde_json::to_string(&output).expect("serialize waybar output");
        assert!(!json_str.contains('\n'), "Waybar JSON must be single-line");

        let parsed: serde_json::Value =
            serde_json::from_str(&json_str).expect("parse serialized json");
        assert_eq!(parsed["alt"], "active");
        assert_eq!(parsed["percentage"], 85);
        assert_eq!(parsed["class"], serde_json::json!(["active"]));
        assert!(parsed["text"]
            .as_str()
            .unwrap()
            .contains("Counter-Strike 2"));
        assert!(parsed["tooltip"].as_str().unwrap().contains("game_cs2"));
    }

    #[test]
    fn test_waybar_offline_fallback_serialization() {
        let offline = WaybarModuleOutput::offline();
        let parsed: serde_json::Value =
            serde_json::to_value(&offline).expect("serialize offline output");
        assert_eq!(parsed["alt"], "offline");
        assert_eq!(parsed["percentage"], 0);
        assert_eq!(parsed["class"], serde_json::json!(["offline"]));
        assert!(parsed["text"].as_str().unwrap().contains("OFF"));
        assert!(parsed["tooltip"].as_str().unwrap().contains("offline"));
    }

    #[test]
    fn test_pango_xml_escaping() {
        assert_eq!(
            escape_pango("Tom & Jerry <1> \"Pro\" 'Mix'"),
            "Tom &amp; Jerry &lt;1&gt; &quot;Pro&quot; &apos;Mix&apos;"
        );

        let input = WaybarStatusInput {
            active_game: Some("Dungeons & Dragons <Online>".to_string()),
            active_game_preset: Some("custom_\"rpg\"".to_string()),
            ..Default::default()
        };
        let output = format_waybar_status(&input);
        assert!(output.text.contains("Dungeons &amp; Dragons &lt;Online&gt;"));
        assert!(!output.text.contains('<'));
        assert!(output
            .tooltip
            .contains("Game Preset: custom_&quot;rpg&quot;"));
        assert!(output
            .tooltip
            .contains("Active Game: Dungeons &amp; Dragons &lt;Online&gt;"));
    }

    #[test]
    fn test_waybar_mute_state_icons_and_css_classes() {
        let master_muted = format_waybar_status(&WaybarStatusInput {
            master_volume: 90,
            master_muted: true,
            mic_muted: false,
            ..Default::default()
        });
        assert!(master_muted.text.starts_with("󰝟 MUTED | 󰍬"));
        assert_eq!(master_muted.percentage, 0);
        assert_eq!(master_muted.alt, "muted");
        assert_eq!(master_muted.class, vec!["muted"]);

        let both_muted = format_waybar_status(&WaybarStatusInput {
            master_volume: 60,
            master_muted: true,
            mic_muted: true,
            ..Default::default()
        });
        assert!(both_muted.text.contains("󰝟 MUTED | 󰍭"));
        assert_eq!(both_muted.class, vec!["muted", "mic-muted"]);

        let mic_only_muted = format_waybar_status(&WaybarStatusInput {
            master_volume: 40,
            master_muted: false,
            mic_muted: true,
            ..Default::default()
        });
        assert!(mic_only_muted.text.starts_with("󰖀 40% | 󰍭"));
        assert_eq!(mic_only_muted.alt, "mic-muted");
        assert_eq!(mic_only_muted.class, vec!["active", "mic-muted"]);

        let boosted = format_waybar_status(&WaybarStatusInput {
            master_volume: 135,
            master_muted: false,
            mic_muted: false,
            mic_monitor_enabled: true,
            ..Default::default()
        });
        assert!(boosted.text.starts_with("󰕾 135% | 󰍬 󰋋"));
        assert_eq!(boosted.percentage, 100);
        assert_eq!(boosted.alt, "critical");
        assert_eq!(boosted.class, vec!["critical"]);
        assert!(boosted.tooltip.contains("135% [BOOST]"));
    }

    #[test]
    fn test_waybar_chatmix_and_volume_clamping() {
        let full_game = format_waybar_status(&WaybarStatusInput {
            chatmix: i8::MIN,
            ..Default::default()
        });
        assert!(full_game
            .tooltip
            .contains("ChatMix: -100 (Game 100% / Chat 0%)"));

        let full_chat = format_waybar_status(&WaybarStatusInput {
            chatmix: i8::MAX,
            ..Default::default()
        });
        assert!(full_chat
            .tooltip
            .contains("ChatMix: +100 (Game 0% / Chat 100%)"));

        let neutral = format_waybar_status(&WaybarStatusInput {
            master_volume: 200,
            chatmix: 0,
            ..Default::default()
        });
        assert!(neutral.text.starts_with("󰕾 150%"));
        assert_eq!(neutral.percentage, 100);
        assert!(neutral
            .tooltip
            .contains("ChatMix: 0 (Game 100% / Chat 100%)"));
    }

    #[test]
    fn test_waybar_tooltip_channel_volume_breakdown() {
        let input = WaybarStatusInput {
            master_volume: 90,
            mic_muted: true,
            channel_levels: vec![
                WaybarChannelLevel {
                    channel: ChannelId::Mic,
                    volume: 100,
                    muted: true,
                },
                WaybarChannelLevel {
                    channel: ChannelId::Game,
                    volume: 85,
                    muted: false,
                },
                WaybarChannelLevel {
                    channel: ChannelId::Master,
                    volume: 90,
                    muted: false,
                },
                WaybarChannelLevel {
                    channel: ChannelId::Chat,
                    volume: 180,
                    muted: false,
                },
            ],
            ..Default::default()
        };

        let output = format_waybar_status(&input);
        let expected_section = "Channels:\n  Master: 90%\n  Game: 85%\n  Chat: 150%\n  Mic: 100% [MUTED]";
        assert!(
            output.tooltip.contains(expected_section),
            "Unexpected tooltip:\n{}",
            output.tooltip
        );
    }
}
