#!/usr/bin/env bash
# Richtet Wyrmchime für den eigenen Benutzer ein: Programm, Startmenü und Symbol.
# Vorher bauen: ./build.sh build --release
set -euo pipefail
cd "$(dirname "$0")/.."
target=$(cargo metadata --format-version 1 --no-deps --offline |
    sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin/wyrmchime
install -Dm755 "$target/release/wyrmchime" "$bin"
install -Dm644 assets/icon.png "$data/icons/hicolor/512x512/apps/wyrmchime.png"
install -d "$data/applications"
# Unter Wayland findet das Dock das Symbol nur über diese Datei.
sed "s|^Exec=.*|Exec=\"$bin\"|" packaging/wyrmchime.desktop > "$data/applications/wyrmchime.desktop"
if command -v update-desktop-database > /dev/null; then
    update-desktop-database -q "$data/applications"
fi
if command -v kbuildsycoca6 > /dev/null; then kbuildsycoca6 > /dev/null 2>&1; fi
echo "Eingerichtet: $bin"
