# VoiceGG — High-Performance PipeWire Audio Suite & Gaming Mixer for Linux

<p align="center">
  <img src="packaging/icons/voicegg.svg" alt="VoiceGG Logo" width="120" height="120" />
</p>

<p align="center">
  <b>The ultra-fast, zero-telemetry gaming audio router, 10-band parametric equalizer, ChatMix controller, and DeepFilterNet3 AI microphone suite for Linux &amp; PipeWire.</b>
  <br />
  <i>Engineered in pure safe Rust for Arch Linux, Fedora, Ubuntu/Debian, Hyprland, Sway, KDE Plasma, and GNOME.</i>
</p>

<p align="center">
  <a href="https://github.com/1MEshh/voiceGG/releases/tag/v2.0.0"><img src="https://img.shields.io/badge/Release-v2.0.0-FF5200?style=for-the-badge&logo=rocket" alt="Release 2.0.0" /></a>
  <img src="https://img.shields.io/badge/Language-Rust%202021%20(100%25%20Safe)-orange?style=for-the-badge&logo=rust" alt="Rust" />
  <img src="https://img.shields.io/badge/Audio%20Server-PipeWire%20Native-blue?style=for-the-badge&logo=buffer" alt="PipeWire Native" />
  <img src="https://img.shields.io/badge/AI%20Noise%20Cancel-DeepFilterNet3%20Built--In-8B5CF6?style=for-the-badge" alt="DeepFilterNet3" />
  <img src="https://img.shields.io/badge/GUI-Tauri%20v2%20%2B%20Svelte%205-FF3E00?style=for-the-badge&logo=svelte" alt="Tauri + Svelte" />
  <img src="https://img.shields.io/badge/RAM%20Idle-~6.1%20MB-success?style=for-the-badge" alt="6MB RAM" />
  <img src="https://img.shields.io/badge/Telemetry-0%25%20(Offline%20Only)-brightgreen?style=for-the-badge" alt="Zero Telemetry" />
  <img src="https://img.shields.io/badge/License-GPL--3.0--only-green?style=for-the-badge" alt="GPL-3.0-only" />
</p>

<p align="center">
  <b>Language:</b> <a href="README.md">English</a> | <a href="README.ar.md">العربية (Arabic)</a>
</p>

---

## ⚡ Quick Install (Arch, Fedora, Ubuntu/Debian & Any PipeWire Distro)

Run this single command in your terminal to detect dependencies automatically and build/install VoiceGG 2.0.0 rootlessly into `~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/1MEshh/voiceGG/main/install.sh | bash
```

> [!TIP]
> Launch anytime from your application runner (**Rofi**, **Wofi**, **tofi**, **dmenu**) or run `voicegg-launcher` in your terminal.

---

## ✨ What's New in VoiceGG 2.0.0

- **Built-in DeepFilterNet3 AI Noise Cancellation**: Studio-grade neural voice isolation compiled directly into the Rust DSP engine — suppresses AC hum, PC fans, mechanical keyboard impacts, and room reverb with **zero external LADSPA plugins required**.
- **12 Studio Microphone Presets**: Professionally calibrated broadcast, podcast, streamer, deep-voice, clarity, and vocal-isolation chains ready out of the box, plus custom preset saving and one-click factory reset.
- **10-Second Mic Test & Live Loop Audition**: Record up to 10 seconds of your microphone and loop playback continuously through your live Mic DSP chain (DeepFilterNet3 AI, 10-band EQ, Noise Gate, Compressor) so you hear every slider change immediately.
- **Rock-Solid `Super+Q` vs. Tray Quit Lifecycle**:
  - Closing the window (`Super+Q` or titlebar close) cleanly hides VoiceGG to the system tray while keeping your audio buses, EQ, and AI mic processing running in the background.
  - Clicking **Quit VoiceGG** (from the system tray or Settings) executes an ordered graceful teardown (up to 3 seconds) that migrates Chrome, Firefox, Discord, and games back to your physical hardware *before* removing virtual sinks and atomically scrubs WirePlumber state — zero broken browser audio.
  - Non-fatal system tray fallback automatically disables close-to-tray on minimal Wayland/GNOME desktops without AppIndicator.
- **Zero-Unsafe & Zero-Trust Security Architecture**: `#![forbid(unsafe_code)]` enforced across every crate, `0700` per-UID runtime directory, `0600` Unix sockets (`daemon.sock` and `gui.sock`) with bidirectional `SO_PEERCRED` UID checks, strict Tauri 2 CSP, and an automated CI zero-leak audit gate (`scripts/security-audit.sh`).

---

## 📖 The Story Behind VoiceGG

When switching full-time from Windows to **Arch Linux with Hyprland**, one gaming workflow was noticeably missing on Linux: a dedicated, low-overhead multi-channel audio mixer like **SteelSeries Sonar (SteelSeries GG)** with separate **Game / Chat / Media / Aux / Mic** buses, a real-time **ChatMix** dial, competitive 10-band parametric EQ profiles, and studio microphone processing.

Traditional Linux audio patchbays expose hundreds of raw PipeWire ports without per-app persistent routing, ChatMix logic, or gaming presets, while proprietary Windows suites idle near 1 GB of RAM with background telemetry.

**VoiceGG** solves this natively on Linux in **Rust** on top of **PipeWire**:
- Consumes only **~6 MB of RAM** and **0.0% CPU when idle** with low-latency DSP processing.
- Runs **100% offline** with **zero accounts** and **zero telemetry**.
- Ships with full **English** and **Arabic (RTL)** localization plus optional **Thmanyah (`ثمانية`)** typography.

— Built for the Linux gaming community by [@1MEshh](https://github.com/1MEshh)

---

## 📚 Table of Contents & Documentation

| Document | Description |
|:---|:---|
| **[⚡ Quick Install](#-quick-install-arch-fedora-ubuntudebian--any-pipewire-distro)** | Multi-distro rootless installer and dependencies |
| **[✨ What's New in 2.0.0](#-whats-new-in-voicegg-200)** | DeepFilterNet3 AI, 12 Studio Mic Presets, 10s Mic Test, safe lifecycle |
| **[🏗️ PipeWire DSP Architecture](docs/ARCHITECTURE.md)** | Technical specification of the virtual node graph and DSP chain |
| **[🎯 Competitive Presets & Audio Tuning](docs/PRESETS.md)** | Calibrated 10-band EQ curves for CS2, Apex, Valorant, Tarkov, and R6 |
| **[🖥️ Desktop Integration (Waybar & Hyprland)](docs/DESKTOP_INTEGRATION.md)** | Keybindings, Waybar status modules, SwayOSD, and Rofi selectors |
| **[📊 Benchmarks & Performance Audit](docs/BENCHMARKS.md)** | Resource footprint, latency tuning, and efficiency benchmarks |
| **[🌍 Localization Architecture](docs/LOCALIZATION.md)** | Arabic pro-audio terminology and Thmanyah font setup |
| **[🔧 Diagnostic & Troubleshooting Playbook](docs/TROUBLESHOOTING.md)** | Xruns, latency quantum tuning, and emergency panic reset |
| **[💻 CLI Reference Manual](docs/CLI_REFERENCE.md)** | Complete CLI syntax for scripting, hotkeys, ChatMix, and routing |
| **[🔒 Security Policy](SECURITY.md)** | Threat model, IPC authentication, and vulnerability reporting |
| **[🇸🇦 الدليل باللغة العربية](README.ar.md)** | التوثيق الكامل باللغة العربية مع دعم اتجاه اليمين-إلى-اليسار (RTL) |

---

## Interface Showcase

### 1. Multi-Channel Mixer & ChatMix
Dedicated virtual channels for **Master**, **Game**, **Chat**, **Media**, **Aux**, **Stream Mix**, and **Mic**. Drag and drop running applications (Spotify, Chrome, Discord, Steam) directly between channels with persistent per-app routing, volume, and mute overrides alongside a real-time **ChatMix** balance slider.

<p align="center">
  <img src="docs/screenshots/mixer.png" alt="VoiceGG Multi-Channel Mixer and ChatMix" width="100%" />
</p>

---

### 2. 10-Band Parametric Equalizer & Game Profiles
Interactive parametric EQ graph with draggable frequency nodes. Includes built-in competitive profiles for **Apex Legends**, **Counter-Strike 2**, **Valorant**, **Overwatch 2**, **Rainbow Six**, **Escape from Tarkov**, and more, quick Bass/Voice/Treble macro sliders, custom preset saving, and **Spatial Audio** virtualization.

<p align="center">
  <img src="docs/screenshots/eq-game.png" alt="10-Band Parametric Equalizer & Footstep Presets" width="100%" />
</p>

---

### 3. Microphone DSP Suite, DeepFilterNet3 AI & 10-Second Mic Test
Studio-grade microphone processing running directly in-process inside the VoiceGG Rust DSP engine:
- **Built-in DeepFilterNet3 AI Noise Cancellation**: Suppresses steady background noise, keyboard impacts, and room ambience with adjustable strength and LSNR voice-only gating — no third-party LADSPA setup required.
- **12 Studio Mic Presets**: Instant switching between Broadcast, Podcast, Streamer, Clarity, Deep Voice, and studio profiles.
- **10-Second Mic Test & Loop Audition**: Record a short sample and loop it live through your active EQ, AI, Gate, and Compressor settings while dialing in your sound.
- **Live Voice Monitoring (Sidetone)**: Low-latency hardware loopback with cycle-detection feedback protection and dedicated monitor volume.
- **Noise Gate & Dynamic Compressor**: Calibrated gating and broadcast dynamics with live peak/RMS metering.

<p align="center">
  <img src="docs/screenshots/mic-dsp.png" alt="VoiceGG Microphone DSP Suite" width="100%" />
</p>

---

## Head-to-Head Comparison

| Feature | VoiceGG 2.0 (Linux) | Proprietary Windows Gaming Mixers | Generic Linux Patchbays |
|:---|:---:|:---:|:---:|
| **Operating System** | **Linux (Arch, Fedora, Ubuntu/Debian, Wayland/X11)** | Windows 10/11 only | Linux |
| **Idle Memory Footprint** | **~6.1 MB RSS** | ~650 MB – 1.2 GB | ~80 MB – 250 MB |
| **Idle CPU Utilization** | **0.0%** | 1.5% – 5.0% | 0.5% – 2.0% |
| **Telemetry & Tracking** | **Zero (0%) — 100% Offline & Private** | Cloud telemetry & accounts | None |
| **Dedicated Channels** | **Master, Game, Chat, Media, Aux, Stream Mix, Mic** | 5–6 channels | Manual wire patching |
| **Drag & Drop App Routing** | **Yes (Automatic & Persistent)** | Yes | Manual wire links |
| **Streamer Mode (Dual-Bus)** | **Yes (Personal Headphone vs. Stream Mix)** | Yes | No |
| **ChatMix Balance** | **Yes (Hotkeys, GUI & Waybar module)** | Yes | No |
| **10-Band Parametric EQ** | **Yes (Interactive Canvas + RBJ Biquad Math)** | Yes | Third-party plugins |
| **AI Noise Cancellation** | **Yes (Built-in DeepFilterNet3 + 10s Mic Test)** | Yes | External LADSPA setup |
| **12 Studio Mic Presets** | **Yes (Built-in + Custom Presets)** | Yes | Manual setup |
| **Safe Lifecycle Teardown** | **Yes (Ordered teardown + kernel-pipe janitor)** | System driver hook | Ghost virtual nodes |
| **Arabic & RTL Localization** | **Yes (Full RTL layout + Thmanyah typography)** | Partial / LTR only | No |
| **Emergency Audio Reset** | **Yes (`voicegg panic` 1-click hardware restore)** | Reinstall driver | Restart PipeWire |

---

## System Tray, Window Lifecycle & Waybar Integration

### `Super+Q` (Close Window) vs. Tray Quit
- **Close Window (`Super+Q` / `×`)**: When **Close to Tray** is enabled (default), closing the GUI hides the window immediately so your virtual channels, ChatMix, and AI microphone stay active in the background. Relaunching `voicegg-launcher` focuses the existing window via the authenticated `gui.sock`.
- **Quit VoiceGG (Tray Menu → *Quit VoiceGG* or Settings → *Quit*)**: Gracefully shuts down `voicegg-daemon`, migrates all running audio streams (Chrome, Firefox, Discord, games) back to your physical hardware before tearing down virtual nodes, resets PipeWire defaults and WirePlumber persistence, and exits cleanly.

### Waybar Status Bar Module
`voicegg` provides native, zero-dependency, Pango-escaped Waybar JSON output via `voicegg status --waybar` (including a clean `offline` state when the daemon is stopped):

1. **Add custom module to `~/.config/waybar/config.jsonc`**:
```jsonc
"custom/voicegg": {
    "format": "{}",
    "exec": "voicegg status --waybar",
    "return-type": "json",
    "interval": 2,
    "on-click": "voicegg-launcher",
    "on-click-middle": "voicegg ctl cycle-preset game",
    "on-click-right": "voicegg ctl mute mic toggle",
    "tooltip": true
}
```

2. **Style states in `~/.config/waybar/style.css`** (`active`, `muted`, `mic-muted`, `critical`, `offline`):
```css
#custom-voicegg {
    padding: 0 10px;
    margin: 3px 4px;
    background: #11151F;
    border: 1px solid #262E40;
    border-radius: 6px;
    color: #10B981;
    font-weight: 700;
}
#custom-voicegg.muted {
    color: #F59E0B;
    border-color: #78350F;
}
#custom-voicegg.mic-muted {
    border-bottom: 2px solid #EF4444;
}
#custom-voicegg.critical {
    color: #EF4444;
    border-color: #991B1B;
}
#custom-voicegg.offline {
    color: #64748B;
    border-color: #1C2230;
}
```

---

## CLI Quick Reference & Hyprland / Sway Hotkeys

All controls are scriptable via `voicegg ctl`:

```bash
# Inspect status (human-readable, JSON, or Waybar JSON)
voicegg status
voicegg status --json
voicegg status --waybar

# Channel volume & mute
voicegg ctl volume master 85
voicegg ctl mute mic toggle
voicegg ctl mute master toggle

# Per-application routing & mute toggle
voicegg ctl route discord chat
voicegg ctl mute-app discord toggle

# ChatMix balance (-100 = Full Game, 0 = Balanced, +100 = Full Chat)
voicegg ctl chatmix -25
voicegg ctl chatmix 0

# Presets (built-in and custom) & PipeWire buffer quantum
voicegg ctl preset mic mic_podcast
voicegg ctl cycle-preset game
voicegg ctl reset-preset game game_flat
voicegg ctl quantum 128          # Allowed: 0 (auto), 64, 128, 256, 512, 1024

# Live mic sidetone monitor & emergency hardware restore
voicegg ctl monitor toggle --volume 50
voicegg panic
```

Example `~/.config/hypr/hyprland.conf` bindings:

```ini
# Toggle Microphone Mute
bind = SUPER, F9, exec, voicegg ctl mute mic toggle

# Quick ChatMix presets (Focus Game / Balanced / Focus Comms)
bind = SUPER, F10, exec, voicegg ctl chatmix -35
bind = SUPER, F11, exec, voicegg ctl chatmix 35
bind = SUPER SHIFT, F10, exec, voicegg ctl chatmix 0

# Cycle active Game EQ preset
bind = SUPER, F8, exec, voicegg ctl cycle-preset game

# Toggle per-app mute (e.g. Discord)
bind = SUPER, F12, exec, voicegg ctl mute-app discord toggle

# Emergency audio reset (Instantly restore hardware routing)
bind = SUPER CTRL, ESCAPE, exec, voicegg panic
```

---

## Audio Pipeline Architecture

VoiceGG creates virtual sink and source nodes directly in the PipeWire graph. Applications connect into their respective virtual bus, processed through low-overhead Rust DSP filters (10-band biquad EQ, DeepFilterNet3 AI, gate, compressor, limiter), and summed cleanly into your physical playback device.

<p align="center">
  <img src="docs/routing.svg" alt="VoiceGG PipeWire Routing Architecture" width="100%" />
</p>

---

## Frequently Asked Questions (FAQ)

### Does ChatMix require specific gaming headset hardware?
**No.** VoiceGG works with **any** headset, headphone, USB DAC, or audio interface. ChatMix operates directly inside the PipeWire audio engine.

### Which Linux distributions are supported?
`install.sh` automatically supports **Arch Linux** (and Arch-based distros via `pacman`), **Fedora** (`dnf`), and **Ubuntu 24.04+ / Debian 13+** (`apt-get`), and VoiceGG runs on any Linux distribution with PipeWire and `pipewire-pulse`.

### How do I eliminate audio crackle or buffer underruns in heavy games?
Add `PIPEWIRE_LATENCY=128/48000 %command%` to your Steam launch options or adjust the PipeWire buffer quantum live via:
```bash
voicegg ctl quantum 128
```
Reset back to automatic at any time with `voicegg ctl quantum 0`. See the [PipeWire Troubleshooting Guide](docs/TROUBLESHOOTING.md) for more details.

### How do I cleanly uninstall?
VoiceGG includes a rootless, path-validated uninstaller that stops the daemon and restores default PipeWire routing:
```bash
voicegg-uninstall
```
Or directly via curl:
```bash
curl -fsSL https://raw.githubusercontent.com/1MEshh/voiceGG/main/uninstall.sh | bash
```

---

## Contributing & License

VoiceGG is free, open source software licensed under the **GNU General Public License v3.0 (`GPL-3.0-only`)**. Pull requests, bug reports, and preset contributions are welcome!

- **GitHub Repository**: [https://github.com/1MEshh/voiceGG](https://github.com/1MEshh/voiceGG)
- **Author**: [@1MEshh](https://github.com/1MEshh)
