#!/usr/bin/env bash
# Install the latest FBI Sender release into ~/.local and the application menu
# (KDE, GNOME and other XDG desktops):
#   curl -fsSL https://github.com/NuclleaR/fbi-sender/releases/latest/download/install.sh | bash
# Remove it again:
#   curl -fsSL https://github.com/NuclleaR/fbi-sender/releases/latest/download/install.sh | bash -s -- -rm
set -euo pipefail

repo="NuclleaR/fbi-sender"
base="https://github.com/$repo/releases/latest/download"

bin_dir="$HOME/.local/bin"
apps_dir="$HOME/.local/share/applications"
icon_dir="$HOME/.local/share/icons/hicolor/scalable/apps"

refresh_menu() {
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database "$apps_dir" 2>/dev/null || true
    fi
    if command -v kbuildsycoca6 >/dev/null; then
        kbuildsycoca6 --noincremental 2>/dev/null || true
    fi
}

usage() {
    cat <<EOF
FBI Sender installer — send games to FBI Remote Install on a 3DS

Usage: install.sh [option]

  (no option)  Download the latest release and add FBI Sender to the application menu
  -rm          Remove the binary, icon and menu entry (settings are kept)
  -h, --help   Show this help

Files:
  $bin_dir/fbi-sender
  $icon_dir/fbi-sender.svg
  $apps_dir/fbi-sender.desktop

Through curl:
  curl -fsSL $base/install.sh | bash
  curl -fsSL $base/install.sh | bash -s -- -rm
EOF
}

case "${1:-}" in
    "") ;;
    -h | --help)
        usage
        exit 0
        ;;
    -rm)
        rm -f "$bin_dir/fbi-sender" "$icon_dir/fbi-sender.svg" "$apps_dir/fbi-sender.desktop"
        refresh_menu
        echo "Removed FBI Sender. Settings are kept in ~/.config/fbi-sender."
        exit 0
        ;;
    *)
        echo "Unknown option: $1" >&2
        usage >&2
        exit 2
        ;;
esac

if [ "$(uname -s)" != "Linux" ] || [ "$(uname -m)" != "x86_64" ]; then
    echo "FBI Sender releases are built for Linux x86_64 only." >&2
    exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading FBI Sender…"
curl -fsSL "$base/fbi-sender-linux-x86_64" -o "$tmp/fbi-sender"
curl -fsSL "$base/fbi-sender.svg" -o "$tmp/fbi-sender.svg"

install -Dm755 "$tmp/fbi-sender" "$bin_dir/fbi-sender"
install -Dm644 "$tmp/fbi-sender.svg" "$icon_dir/fbi-sender.svg"
mkdir -p "$apps_dir"
cat > "$apps_dir/fbi-sender.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=FBI Sender
Comment=Send games to FBI on a Nintendo 3DS
Exec=$bin_dir/fbi-sender
Icon=fbi-sender
Terminal=false
Categories=Game;Utility;
StartupWMClass=fbi-sender
EOF

refresh_menu

echo "Installed: $bin_dir/fbi-sender"
echo "FBI Sender is in the application menu."
