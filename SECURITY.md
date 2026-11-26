# Security Policy

## Supported Versions

Only the latest release line on the `main` branch receives security updates.

| Version | Supported          |
| ------- | ------------------ |
| 2.0.x   | :white_check_mark: |
| < 2.0.0 | :x:                |

## Reporting a Vulnerability

If you discover a security vulnerability in VoiceGG, please **do not** open a public GitHub issue.

Instead, submit a confidential report via **GitHub Private Vulnerability Reporting** under the **Security** tab of [https://github.com/1MEshh/voiceGG](https://github.com/1MEshh/voiceGG).

### What to include
- Clear description of the vulnerability and security impact.
- Reproduction steps or proof-of-concept.
- Affected components (`voicegg-daemon`, `voicegg-ipc`, `voicegg-pw`, `voicegg-dsp`, `voicegg-cli`, `voicegg-gui`, or packaging/scripts).
- Suggested remediation if known.

We will acknowledge receipt within 48 hours and coordinate a fix and advisory promptly.

## Security Architecture Principles

- **100% Safe Rust (`#![forbid(unsafe_code)]`)**: Every workspace crate — including `voicegg-core`, `voicegg-dsp`, `voicegg-pw`, `voicegg-ipc`, `voicegg-daemon`, `voicegg-cli`, and `voicegg-gui` — enforces `#![forbid(unsafe_code)]` at compile time.
- **No Root Privileges**: VoiceGG runs strictly inside your unprivileged user session (`systemd --user`). Neither installation nor runtime execution modifies `/etc`, `/usr`, or system-wide audio configurations.
- **Authenticated Local-Only Unix Sockets**: Both the daemon IPC socket (`daemon.sock`) and the GUI single-instance focus socket (`gui.sock`) live inside a verified `0700` per-UID runtime directory (`$XDG_RUNTIME_DIR/voicegg`), enforce `0600` file permissions, verify `symlink_metadata().file_type().is_socket()` before unlinking stale sockets, and validate `SO_PEERCRED` peer UID equality on both client connect and server accept.
- **Hardened Tauri 2 WebView Boundary**: The GUI enforces a strict Content Security Policy (`default-src 'self'; script-src 'self'; object-src 'none'; form-action 'none'`), strips unused plugins (`tauri-plugin-opener` removed), and grants only the minimal `core:default` window capability.
- **Perimeter Input Validation**: PipeWire node names are strictly validated via `validate_pw_node_name()`, buffer quantum values are allowlisted, Waybar strings are Pango-escaped, and `uninstall.sh` canonicalizes target paths to block directory traversal outside `$HOME/.local` and `$HOME/.config/systemd/user`.
- **Zero Telemetry & Zero-Leak CI Gate**: VoiceGG performs zero network calls, zero telemetry, and enforces `scripts/security-audit.sh` in CI to block PII, local paths, hardcoded secrets, unsafe Rust blocks, and dangerous frontend XSS/eval sinks from ever entering the repository.
