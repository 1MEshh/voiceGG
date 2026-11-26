#![forbid(unsafe_code)]
#![deny(missing_docs)]

//! Core types, configuration, and data structures for VoiceGG.

pub mod channel;
pub mod config;
pub mod dsp_types;
pub mod error;
pub mod preset;
pub mod theme;
pub mod waybar;

pub use channel::ChannelId;
pub use config::{calculate_chatmix_volume, AppRouteRule, VoiceggConfig};
pub use dsp_types::{
    validate_pw_node_name, BiquadCoefficients, CompressorConfig, EqBand, EqConfig, FilterType,
    LimiterConfig, MicTestState, NoiseCancellerConfig, NoiseGateConfig, PluginCapabilities,
    SmartVolumeConfig, SpatialConfig,
};
pub use error::{CoreError, Result};
pub use preset::{Preset, PresetCategory};
pub use theme::{ChannelTheme, ThemeConfig};
pub use waybar::{
    escape_pango, format_waybar_status, WaybarChannelLevel, WaybarModuleOutput,
    WaybarStatusInput,
};
