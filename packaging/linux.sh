#!/usr/bin/env bash
# Richtet Wyrmchime für den eigenen Benutzer ein: Programm, Startmenü und Symbol.
# Liegt dem fertigen Paket bei. Im Quelltext vorher ./build.sh build --release.
set -euo pipefail
cd "$(dirname "$0")"
if [ -f wyrmchime ]; then
    program=wyrmchime icon=icon.png entry=wyrmchime.desktop
else
    cd ..
    target=$(cargo metadata --format-version 1 --no-deps --offline |
        sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
    program=$target/release/wyrmchime icon=assets/icon.png entry=packaging/wyrmchime.desktop
fi
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin/wyrmchime
install -Dm755 "$program" "$bin"
install -Dm644 "$icon" "$data/icons/hicolor/512x512/apps/wyrmchime.png"
install -d "$data/applications"
# Unter Wayland findet das Dock das Symbol nur über diese Datei.
sed "s|^Exec=.*|Exec=\"$bin\"|" "$entry" > "$data/applications/wyrmchime.desktop"
if command -v update-desktop-database > /dev/null; then
    update-desktop-database -q "$data/applications"
fi
if command -v kbuildsycoca6 > /dev/null; then kbuildsycoca6 > /dev/null 2>&1; fi
echo "Eingerichtet: $bin"
