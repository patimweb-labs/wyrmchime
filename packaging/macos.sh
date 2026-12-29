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
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
version=${version%%-*}
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" -c "Set :CFBundleVersion $version" "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
ditto -c -k --keepParent "$app" dist/Wyrmchime-macOS.zip
# Zum Installieren: ein Fenster mit der App und dem Ordner Programme.
stage=target/dmg
rm -rf "$stage"
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname Wyrmchime -srcfolder "$stage" -ov -format UDZO dist/Wyrmchime-macOS.dmg
