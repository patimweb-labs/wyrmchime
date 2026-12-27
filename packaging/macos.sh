#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
app=dist/Wyrmchime.app
icons=target/Wyrmchime.iconset
mkdir -p "$app/Contents/"{MacOS,Resources} "$icons"
cp target/release/wyrmchime "$app/Contents/MacOS/Wyrmchime"
for size in 16 32 128 256 512;do
 sips -z "$size" "$size" assets/dragon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
 sips -z "$((size*2))" "$((size*2))" assets/dragon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Wyrmchime.icns"
cp packaging/Info.plist "$app/Contents/"
codesign --force --deep --sign - "$app"
ditto -c -k --keepParent "$app" dist/Wyrmchime-macOS.zip
