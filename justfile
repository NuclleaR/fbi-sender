bin_dir := env("HOME") / ".local/bin"
apps_dir := env("HOME") / ".local/share/applications"
icon_dir := env("HOME") / ".local/share/icons/hicolor/scalable/apps"

# Show this help
[private]
default:
    @just --list --unsorted --list-heading $'FBI Sender — send games to FBI Remote Install on a 3DS\n\nUsage: just <recipe>\n\nRecipes:\n'

# Build the optimized binary into target/release/fbi-sender
build:
    mise exec -- cargo build --release

# Start the app from source (debug build, no install)
run:
    mise exec -- cargo run

# Run all unit tests
test:
    mise exec -- cargo test

# Build and add "FBI Sender" to the application menu (binary, icon, .desktop in ~/.local)
install: build
    install -Dm755 target/release/fbi-sender "{{bin_dir}}/fbi-sender"
    install -Dm644 assets/fbi-sender.svg "{{icon_dir}}/fbi-sender.svg"
    mkdir -p "{{apps_dir}}"
    sed "s|@BIN@|{{bin_dir}}/fbi-sender|" assets/fbi-sender.desktop > "{{apps_dir}}/fbi-sender.desktop"
    just _refresh-menu
    @echo "Installed: {{bin_dir}}/fbi-sender"

# Remove the binary, icon and menu entry that `install` added
uninstall:
    rm -f "{{bin_dir}}/fbi-sender" "{{icon_dir}}/fbi-sender.svg" "{{apps_dir}}/fbi-sender.desktop"
    just _refresh-menu

_refresh-menu:
    -command -v update-desktop-database >/dev/null && update-desktop-database "{{apps_dir}}" 2>/dev/null
    -command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 --noincremental 2>/dev/null
