#!/usr/bin/env bash
# VoiceGG 2.0 Rootless Multi-Distro Installer (Arch, Fedora, Ubuntu/Debian & PipeWire)
# Repo: https://github.com/1MEshh/voiceGG
# Can be run directly from a cloned repo or piped via curl:
#   curl -fsSL https://raw.githubusercontent.com/1MEshh/voiceGG/main/install.sh | bash

set -euo pipefail

# 1. Safety check: never run as root
if [ "$(id -u)" -eq 0 ]; then
    echo "ERROR: Do NOT run this installer as root or with sudo!" >&2
    echo "VoiceGG is designed to run entirely within your user session." >&2
    exit 1
fi

echo "============================================================"
echo "          VoiceGG 2.0 Installer (Linux / PipeWire)          "
echo "============================================================"
echo ""

# 2. Detect package manager (Arch pacman, Fedora dnf, Ubuntu/Debian apt-get)
PKG_MGR="unknown"
if command -v pacman > /dev/null 2>&1; then
    PKG_MGR="pacman"
elif command -v dnf > /dev/null 2>&1; then
    PKG_MGR="dnf"
elif command -v apt-get > /dev/null 2>&1; then
    PKG_MGR="apt"
fi

# 3. Check build and runtime dependencies across distros
NEEDED_PKGS=()
add_pkg() {
    local pkg="$1"
    local existing
    for existing in "${NEEDED_PKGS[@]}"; do
        if [ "$existing" = "$pkg" ]; then
            return
        fi
    done
    NEEDED_PKGS+=("$pkg")
}

check_pkg_config() {
    local pc_name="$1"
    command -v pkg-config > /dev/null 2>&1 && pkg-config --exists "$pc_name" > /dev/null 2>&1
}

case "$PKG_MGR" in
    pacman)
        command -v git > /dev/null 2>&1 || add_pkg "git"
        command -v cargo > /dev/null 2>&1 || add_pkg "rust"
        command -v npm > /dev/null 2>&1 || add_pkg "nodejs"
        command -v npm > /dev/null 2>&1 || add_pkg "npm"
        command -v pkg-config > /dev/null 2>&1 || add_pkg "pkgconf"
        command -v pipewire > /dev/null 2>&1 || add_pkg "pipewire"
        (command -v pactl > /dev/null 2>&1 && command -v parec > /dev/null 2>&1 && command -v pacat > /dev/null 2>&1) || {
            add_pkg "pipewire-pulse"
            add_pkg "libpulse"
        }
        check_pkg_config "libpipewire-0.3" || add_pkg "pipewire"
        check_pkg_config "webkit2gtk-4.1" || add_pkg "webkit2gtk-4.1"
        check_pkg_config "gtk+-3.0" || add_pkg "gtk3"
        (check_pkg_config "ayatana-appindicator3-0.1" || pacman -Qi libayatana-appindicator > /dev/null 2>&1) || add_pkg "libayatana-appindicator"
        ;;
    dnf)
        command -v git > /dev/null 2>&1 || add_pkg "git"
        command -v cargo > /dev/null 2>&1 || add_pkg "cargo"
        command -v npm > /dev/null 2>&1 || add_pkg "nodejs"
        command -v npm > /dev/null 2>&1 || add_pkg "npm"
        command -v pkg-config > /dev/null 2>&1 || add_pkg "pkgconf-pkg-config"
        command -v pipewire > /dev/null 2>&1 || add_pkg "pipewire"
        (command -v pactl > /dev/null 2>&1 && command -v parec > /dev/null 2>&1 && command -v pacat > /dev/null 2>&1) || {
            add_pkg "pipewire-pulseaudio"
            add_pkg "pulseaudio-utils"
        }
        check_pkg_config "libpipewire-0.3" || add_pkg "pipewire-devel"
        check_pkg_config "webkit2gtk-4.1" || add_pkg "webkit2gtk4.1-devel"
        check_pkg_config "gtk+-3.0" || add_pkg "gtk3-devel"
        check_pkg_config "ayatana-appindicator3-0.1" || add_pkg "libayatana-appindicator-gtk3-devel"
        ;;
    apt)
        command -v git > /dev/null 2>&1 || add_pkg "git"
        command -v cargo > /dev/null 2>&1 || add_pkg "cargo"
        command -v npm > /dev/null 2>&1 || add_pkg "nodejs"
        command -v npm > /dev/null 2>&1 || add_pkg "npm"
        command -v pkg-config > /dev/null 2>&1 || add_pkg "pkg-config"
        command -v pipewire > /dev/null 2>&1 || add_pkg "pipewire"
        (command -v pactl > /dev/null 2>&1 && command -v parec > /dev/null 2>&1 && command -v pacat > /dev/null 2>&1) || {
            add_pkg "pipewire-pulse"
            add_pkg "pulseaudio-utils"
        }
        check_pkg_config "libpipewire-0.3" || {
            add_pkg "libpipewire-0.3-dev"
            add_pkg "libspa-0.2-dev"
        }
        check_pkg_config "webkit2gtk-4.1" || add_pkg "libwebkit2gtk-4.1-dev"
        check_pkg_config "gtk+-3.0" || add_pkg "libgtk-3-dev"
        check_pkg_config "ayatana-appindicator3-0.1" || add_pkg "libayatana-appindicator3-dev"
        ;;
    *)
        echo "WARNING: Unsupported package manager (expected pacman, dnf, or apt-get)." >&2
        echo "Please ensure the following dependencies are installed:" >&2
        echo "  git, rust/cargo, nodejs/npm, pkg-config, pipewire, pipewire-pulse," >&2
        echo "  pactl/parec/pacat (pulseaudio-utils/libpulse), libpipewire-0.3 dev," >&2
        echo "  webkit2gtk-4.1 dev, gtk3 dev, libayatana-appindicator3 dev." >&2
        ;;
esac

if [ ${#NEEDED_PKGS[@]} -gt 0 ]; then
    echo "==> Missing required build/runtime packages ($PKG_MGR): ${NEEDED_PKGS[*]}"
    echo ""
    case "$PKG_MGR" in
        pacman)
            read -r -p "Install missing packages now using 'sudo pacman -S --needed'? [y/N] " response </dev/tty || response="n"
            if [[ "$response" =~ ^([yY][eE][sS]|[yY])$ ]]; then
                sudo pacman -S --needed "${NEEDED_PKGS[@]}"
            else
                echo "Aborted. Please install dependencies manually and re-run:"
                echo "  sudo pacman -S --needed ${NEEDED_PKGS[*]}"
                exit 1
            fi
            ;;
        dnf)
            read -r -p "Install missing packages now using 'sudo dnf install -y'? [y/N] " response </dev/tty || response="n"
            if [[ "$response" =~ ^([yY][eE][sS]|[yY])$ ]]; then
                sudo dnf install -y "${NEEDED_PKGS[@]}"
            else
                echo "Aborted. Please install dependencies manually and re-run:"
                echo "  sudo dnf install -y ${NEEDED_PKGS[*]}"
                exit 1
            fi
            ;;
        apt)
            read -r -p "Install missing packages now using 'sudo apt-get install -y'? [y/N] " response </dev/tty || response="n"
            if [[ "$response" =~ ^([yY][eE][sS]|[yY])$ ]]; then
                sudo apt-get update
                sudo apt-get install -y "${NEEDED_PKGS[@]}"
            else
                echo "Aborted. Please install dependencies manually and re-run:"
                echo "  sudo apt-get update && sudo apt-get install -y ${NEEDED_PKGS[*]}"
                exit 1
            fi
            ;;
    esac
fi

if ! command -v pipewire > /dev/null 2>&1; then
    echo "ERROR: PipeWire is not installed. VoiceGG requires a running PipeWire audio server." >&2
    exit 1
fi

for required_cmd in pactl parec pacat; do
    if ! command -v "$required_cmd" > /dev/null 2>&1; then
        echo "ERROR: '$required_cmd' is missing. Please install pipewire-pulse and pulseaudio-utils/libpulse." >&2
        exit 1
    fi
done

echo "==> AI Noise Cancellation (DeepFilterNet3) is built directly into VoiceGG 2.0 (no external LADSPA plugins required)."

if command -v fc-list > /dev/null 2>&1 && ! fc-list : family 2>/dev/null | grep -iq "thmanyah"; then
    echo "  [INFO] Thmanyah typography not detected (optional for Arabic UI)."
    echo "         Download from https://font.thmanyah.com/ and extract to ~/.local/share/fonts/."
fi

# 4. Determine repository source (local workspace or clone into temporary directory)
TEMP_DIR=""
cleanup() {
    if [ -n "$TEMP_DIR" ] && [ -d "$TEMP_DIR" ]; then
        rm -rf -- "$TEMP_DIR"
    fi
}
trap cleanup EXIT

if [ -f "./Cargo.toml" ] && [ -d "./crates" ] && [ -d "./app" ]; then
    ROOT_DIR="$(pwd)"
    echo "==> Building from local workspace: $ROOT_DIR"
else
    TEMP_DIR="$(mktemp -d -t voicegg-build-XXXXXX)"
    echo "==> Cloning VoiceGG repository to temporary workspace..."
    REPO_URL="${VOICEGG_REPO_URL:-https://github.com/1MEshh/voiceGG.git}"
    REPO_REF="${VOICEGG_REF:-main}"
    git clone --depth 1 --branch "$REPO_REF" "$REPO_URL" "$TEMP_DIR"
    ROOT_DIR="$TEMP_DIR"
fi

cd "$ROOT_DIR"

# 5. Build release binaries
echo "==> Building VoiceGG release binaries (daemon & CLI)..."
cargo build --release -p voicegg-cli -p voicegg-daemon

echo "==> Building VoiceGG GUI release binary (with embedded frontend)..."
(
    cd "$ROOT_DIR/app"
    if [ ! -d "node_modules" ]; then
        npm ci --prefer-offline 2>/dev/null || npm install
    fi
    npx tauri build --no-bundle
)

# 6. Installation directories
BIN_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"
SYSTEMD_DIR="$HOME/.config/systemd/user"
MANIFEST_DIR="$HOME/.local/share/voicegg"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR" "$SYSTEMD_DIR" "$MANIFEST_DIR"

echo "==> Installing binaries to $BIN_DIR..."
install -m 755 "$ROOT_DIR/target/release/voicegg-daemon" "$BIN_DIR/voicegg-daemon"
install -m 755 "$ROOT_DIR/target/release/voicegg" "$BIN_DIR/voicegg"
if [ -f "$ROOT_DIR/target/release/voicegg-gui" ]; then
    install -m 755 "$ROOT_DIR/target/release/voicegg-gui" "$BIN_DIR/voicegg-gui"
fi
install -m 755 "$ROOT_DIR/scripts/voicegg-launcher" "$BIN_DIR/voicegg-launcher"

# Install desktop entry (with explicit Exec path), icon, and systemd unit
echo "==> Installing desktop entry and assets..."
awk -v exec_path="$BIN_DIR/voicegg-launcher" '
    /^Exec=/ { print "Exec=" exec_path; next }
    { print }
' "$ROOT_DIR/packaging/voicegg.desktop" > "$APP_DIR/voicegg.desktop"
chmod 644 "$APP_DIR/voicegg.desktop"

install -m 644 "$ROOT_DIR/packaging/icons/voicegg.svg" "$ICON_DIR/voicegg.svg"
install -m 644 "$ROOT_DIR/packaging/systemd/voicegg-daemon.service" "$SYSTEMD_DIR/voicegg-daemon.service"

# Install uninstall script for user convenience
install -m 755 "$ROOT_DIR/scripts/uninstall.sh" "$BIN_DIR/voicegg-uninstall"

# Install waybar helper if present
if [ -f "$ROOT_DIR/packaging/waybar/waybar-voicegg.sh" ]; then
    install -m 755 "$ROOT_DIR/packaging/waybar/waybar-voicegg.sh" "$BIN_DIR/waybar-voicegg.sh"
fi

# 7. Write installation manifest for safe uninstallation
cat <<EOF > "$MANIFEST_DIR/installed-files"
$BIN_DIR/voicegg-daemon
$BIN_DIR/voicegg
$BIN_DIR/voicegg-gui
$BIN_DIR/voicegg-launcher
$BIN_DIR/voicegg-uninstall
$BIN_DIR/waybar-voicegg.sh
$APP_DIR/voicegg.desktop
$ICON_DIR/voicegg.svg
$SYSTEMD_DIR/voicegg-daemon.service
EOF

# 8. Update desktop and icon caches
echo "==> Updating desktop and icon caches..."
if command -v update-desktop-database > /dev/null 2>&1; then
    update-desktop-database "$APP_DIR" || true
fi
if command -v gtk-update-icon-cache > /dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
fi

# 9. Reload systemd user daemon
systemctl --user daemon-reload || true

echo ""
echo "============================================================"
echo "  VoiceGG 2.0 successfully installed!"
echo ""
echo "  How to use:"
echo "    - Launch GUI:          voicegg-launcher (or search in Rofi/Wofi)"
echo "    - Command Line Status: voicegg status"
echo "    - Restore Audio/Panic: voicegg panic"
echo "    - Safe Uninstall:      voicegg-uninstall"
echo "============================================================"
