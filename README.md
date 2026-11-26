<p align="center">
  <img src="packaging/icons/voicegg.svg" alt="VoiceGG" width="84" height="84" />
</p>

<h1 align="center">VoiceGG</h1>

<p align="center">
  Native PipeWire audio mixer, 10-band parametric equalizer, ChatMix controller, and DeepFilterNet3 AI microphone processor for Linux.
</p>

<p align="center">
  <a href="https://github.com/1MEshh/voiceGG/releases"><img src="https://img.shields.io/badge/Version-2.0.0-e05d26?style=flat-square" alt="Version 2.0.0" /></a>
  <img src="https://img.shields.io/badge/Audio-PipeWire-3b82f6?style=flat-square" alt="PipeWire" />
  <img src="https://img.shields.io/badge/DSP-Rust_%2B_DeepFilterNet3-d97706?style=flat-square" alt="Rust + DeepFilterNet3" />
  <img src="https://img.shields.io/badge/GUI-Tauri_v2_%2B_Svelte_5-1e293b?style=flat-square" alt="Tauri v2 + Svelte 5" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--only-16a34a?style=flat-square" alt="GPL-3.0-only" /></a>
</p>

<p align="center">
  <a href="#installation">Installation</a> •
  <a href="#features">Features</a> •
  <a href="#cli--window-manager-integration">CLI &amp; Waybar</a> •
  <a href="#window-lifecycle--safe-teardown">Safe Teardown</a> •
  <a href="README.ar.md">العربية</a>
</p>

---

VoiceGG brings dedicated per-channel audio routing, competitive parametric EQ presets, ChatMix balancing, and neural microphone cleanup to Linux desktops on top of **PipeWire** — completely offline with zero accounts or background telemetry.

<p align="center">
  <img src="docs/screenshots/mixer.png" alt="VoiceGG 2.0 Multi-Channel Mixer and ChatMix" width="100%" />
</p>

---

## Features

### 1. Multi-Channel Mixer, App Routing & ChatMix
- **6 Independent Buses**: Separate **Master**, **Game**, **Chat**, **Media**, **Aux**, and **Mic** channels processed in-process and summed cleanly to your selected physical output with a true-peak limiter ceiling.
- **Drag-and-Drop App Routing**: Drag running applications (`Google Chrome`, `Discord`, `Spotify`, games) directly between buses with persistent per-app routing, volume, and mute state.
- **ChatMix Dial**: Balance **Game** vs. **Chat** volume in real time (`-100` Full Game to `+100` Full Chat) from the bottom bar, CLI, or window-manager keybinds without requiring proprietary headset hardware.
- **Streamer Mode**: Toggle dual-bus routing from the top bar when separating personal headphone monitoring from stream output.

### 2. Microphone Studio & DeepFilterNet3 AI Noise Cancellation
<p align="center">
  <img src="docs/screenshots/mic-studio.png" alt="VoiceGG 2.0 Microphone Studio and DeepFilterNet3 AI" width="100%" />
</p>

- **Built-in DeepFilterNet3 AI**: Neural voice isolation compiled directly into the Rust DSP engine — no external LADSPA plugins required.
  - Modes for **Off**, **Light**, **Studio**, and **Voice-Only**, paired with a **0–100% Strength** slider (**70–100% Voice-Only Isolation**) and toggles for **Background Suppression** (AC/fans), **Impact Suppression** (mechanical keyboards/clicks), and **Ambient Reduction**.
- **12 Studio Microphone Presets**: Instant switching between **Podcast Studio**, **Flat / Reference**, **Balanced**, **Broadcast Low Pitch**, **Broadcast High Pitch**, **Deep Radio Voice**, **Crisp**, **Less Nasal**, **Less Harsh (De-Essed)**, **Noisy Room / Anti-Keyboard**, **Clarity Low Pitch**, and **Walkie-Talkie**, plus custom user presets.
- **10-Second Mic Test & Live Sidetone**: Record up to 10 seconds of raw microphone input and loop it continuously through your live AI, EQ, Noise Gate, and Compressor settings while tuning, or toggle **Listen Live** for low-latency monitoring.
- **Dynamics Chain**: Configurable **Noise Gate** (threshold, attack, hold, release, hysteresis) and **Compressor** (threshold, ratio, attack, release, makeup gain, soft knee).

### 3. 10-Band Parametric Equalizer & Spatial Controls
<p align="center">
  <img src="docs/screenshots/parametric-eq.png" alt="VoiceGG 2.0 10-Band Parametric Equalizer" width="100%" />
</p>

- **Interactive 10-Band Parametric EQ**: RBJ biquad filter curve spanning Sub-Bass (`32 Hz`) through Highs (`16 kHz`) with draggable nodes, filter type selection (`Peak`, `Low Shelf`, `High Shelf`, `Low Pass`, `High Pass`, `Notch`), per-band Frequency / Gain / Q controls, and quick **Bass / Voice / Treble** tone sliders.
- **Channel Presets**: Built-in presets across **Game** (19 profiles including CS2, Valorant, Apex Legends, Overwatch 2, Escape from Tarkov, Rainbow Six Siege, PUBG, Warzone, Footsteps, Immersive), **Chat** (5 profiles), **Media** (4 profiles), and **Aux** (3 profiles).
- **Spatial Audio & Smart Volume**: Optional spatial immersion/distance virtualization and loudness leveling per playback channel.

### 4. Localization & Desktop Ergonomics
- **English & Arabic (RTL)**: Complete bilingual interface with native right-to-left layout mirroring for Arabic.
- **High-Contrast Dark Studio UI**: Clean color-coded channels, tabular numeric readouts, and responsive layout built with **Tauri v2** and **Svelte 5**.

---

## Installation

### Quick Install (Recommended)

Supported automatically on **Arch Linux** (`pacman`), **Fedora** (`dnf`), and **Ubuntu 24.04+ / Debian 13+** (`apt-get`) with PipeWire and `pipewire-pulse`:

```bash
curl -fsSL https://raw.githubusercontent.com/1MEshh/voiceGG/main/install.sh | bash
```

What `install.sh` does:
1. Verifies it is running as your regular user (never `root`).
2. Installs any missing build/runtime dependencies (`rust`/`cargo`, `nodejs`/`npm`, `pipewire`, `pipewire-pulse`, `webkit2gtk-4.1`, `gtk3`, `libayatana-appindicator`).
3. Builds release Rust binaries (`voicegg`, `voicegg-daemon`, `voicegg-gui`) and the Svelte frontend.
4. Installs binaries rootlessly into `~/.local/bin/` along with `voicegg-launcher`, `voicegg-uninstall`, and the `.desktop` entry.

Launch VoiceGG anytime from your app launcher (**Rofi**, **Wofi**, **tofi**, **GNOME/KDE menu**) or via:

```bash
voicegg-launcher
```

### Build From Source

```bash
git clone https://github.com/1MEshh/voiceGG.git
cd voiceGG
./install.sh
```

Or compile manually without installing desktop integration:

```bash
cd app && npm ci && npm run build && cd ..
cargo build --release --workspace
```

### Uninstall

```bash
voicegg-uninstall
```

Or directly via curl:

```bash
curl -fsSL https://raw.githubusercontent.com/1MEshh/voiceGG/main/uninstall.sh | bash
```

---

## Window Lifecycle & Safe Teardown

VoiceGG cleanly separates closing the UI window from shutting down the audio engine so active browser tabs and games never end up stranded on dead virtual sinks:

- **Close Window (`Super+Q` / Window `×`)**: When **Close to Tray** is enabled (default), closing the window hides the GUI while `voicegg-daemon` keeps your virtual buses, ChatMix, and AI microphone active in the background. Running `voicegg-launcher` again focuses the existing window.
- **Quit VoiceGG (Tray Menu → *Quit VoiceGG* or Settings → *Quit*)**:
  1. Migrates active audio streams (Chrome, Firefox, Discord, games) back to your physical hardware first.
  2. Tears down all virtual PipeWire sinks/sources (`voicegg_sink_*`, `voicegg_mic_sink`, processed mic source) cleanly.
  3. Restores default PipeWire hardware devices and clears temporary WirePlumber persistence.
- **Watchdog & Emergency Reset**: A pipe-monitored janitor process cleans up automatically if the daemon exits unexpectedly. You can also reset all virtual devices to system defaults at any time with:

```bash
voicegg panic
```

---

## CLI & Window Manager Integration

Control every channel, preset, mute state, ChatMix balance, and PipeWire quantum from scripts or keybinds:

```bash
# Status output (human-readable, JSON, or Waybar module JSON)
voicegg status
voicegg status --json
voicegg status --waybar

# Volume (0 - 150%) & mute (toggle | on | off)
voicegg ctl volume master 85
voicegg ctl mute mic toggle
voicegg ctl mute master toggle

# ChatMix (-100 = Full Game, 0 = Balanced, 100 = Full Chat)
voicegg ctl chatmix -25
voicegg ctl chatmix 0

# Route apps & toggle per-app mute
voicegg ctl route discord chat
voicegg ctl mute-app discord toggle

# Presets & PipeWire buffer quantum (0 = auto, 64, 128, 256, 512, 1024)
voicegg ctl preset mic mic_podcast
voicegg ctl cycle-preset game
voicegg ctl reset-preset game game_flat
voicegg ctl quantum 128

# Live voice monitoring (sidetone) & emergency restore
voicegg ctl monitor toggle --volume 50
voicegg panic
```

### Waybar Module

Add `custom/voicegg` to `~/.config/waybar/config.jsonc` (see [`packaging/waybar/`](packaging/waybar) for ready-to-use files):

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

### Hyprland Keybinds

Example snippet for `~/.config/hypr/hyprland.conf`:

```ini
bind = SUPER, F8, exec, voicegg ctl cycle-preset game
bind = SUPER, F9, exec, voicegg ctl mute mic toggle
bind = SUPER, F10, exec, voicegg ctl chatmix -35
bind = SUPER, F11, exec, voicegg ctl chatmix 35
bind = SUPER SHIFT, F10, exec, voicegg ctl chatmix 0
bind = SUPER, F12, exec, voicegg ctl mute-app discord toggle
bind = SUPER CTRL, ESCAPE, exec, voicegg panic
```

---

## Troubleshooting

- **Audio crackle or underruns in demanding games**: Adjust the PipeWire buffer quantum live with `voicegg ctl quantum 128` (or `256`, back to auto with `0`), or set `PIPEWIRE_LATENCY=128/48000 %command%` in Steam launch options.
- **Application still muted or routed incorrectly after a crash**: Run `voicegg panic` to restore hardware routing immediately.
- **Minimal desktops without StatusNotifier/AppIndicator tray support**: VoiceGG detects missing tray support safely and disables close-to-tray automatically instead of crashing or stranding background audio.

---

## Security & Privacy

- **Memory & Socket Safety**: `#![forbid(unsafe_code)]` across workspace crates, `0700` per-UID runtime directory, and `0600` Unix domain sockets (`daemon.sock`, `gui.sock`) verified with bidirectional `SO_PEERCRED` peer UID checks.
- **Offline Only**: Zero network requests, zero analytics, and strict Tauri v2 Content Security Policy (`unsafe-eval` / external scripts disallowed).
- **Automated Repo Audit**: Verify clean build hygiene before contributing via `bash scripts/security-audit.sh`.

See [SECURITY.md](SECURITY.md) for vulnerability reporting and security design details.

---

## Documentation & Packaging

| Document / Resource | Purpose |
|:---|:---|
| [CLI Reference](docs/CLI_REFERENCE.md) | Full CLI flags, exit codes, and automation examples |
| [Presets Guide](docs/PRESETS.md) | Game, Chat, Media, Aux, and Studio Mic preset reference |
| [Desktop Integration](docs/DESKTOP_INTEGRATION.md) | Waybar CSS/JSON, Hyprland, and systemd service setup |
| [Troubleshooting](docs/TROUBLESHOOTING.md) | Quantum tuning, xruns, and PipeWire recovery |
| [Localization Guide](docs/LOCALIZATION.md) | English / Arabic RTL localization notes |
| [Packaging](packaging/) | `PKGBUILD` (Arch), `.desktop` entry, `systemd` unit, Waybar configs |
| [النسخة العربية](README.ar.md) | Arabic documentation |

---

## License

VoiceGG is free software licensed under the **GNU General Public License v3.0 (`GPL-3.0-only`)**.
See [LICENSE](LICENSE) for details.
