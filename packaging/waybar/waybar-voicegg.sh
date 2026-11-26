#!/usr/bin/env bash
# VoiceGG Waybar Custom Module Status Provider
# Delegates directly to the native Rust CLI formatter (Pango-escaped, zero shell parsing).
set -euo pipefail
exec voicegg status --waybar
