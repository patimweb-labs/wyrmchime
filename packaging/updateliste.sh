#!/usr/bin/env bash
# Schreibt dist/update.txt: Zeile 1 die Signatur, danach Version und Prüfsummen.
# Aufruf: updateliste.sh 0.2.0 schluessel.pem
set -euo pipefail
cd "$(dirname "$0")/../dist"
version=$1 key=$2 files=
for pair in linux-x86_64=Wyrmchime-Linux-x86_64 windows-x86_64=Wyrmchime-Windows-x86_64.exe \
    macos-aarch64=Wyrmchime-macOS-Apple.zip macos-x86_64=Wyrmchime-macOS-Intel.zip \
    windows-x86_64-setup=Wyrmchime-Windows-Setup.exe \
    linux-x86_64-deb=Wyrmchime-Linux.deb linux-x86_64-rpm=Wyrmchime-Linux.rpm; do
    name=${pair#*=}
    sum=$(sha256sum "$name" | cut -d' ' -f1)
    files+="${files:+,}\"${pair%%=*}\":{\"name\":\"$name\",\"size\":$(stat -c %s "$name"),\"sha256\":\"$sum\"}"
done
body=$(mktemp)
trap 'rm -f "$body"' EXIT
printf '{"version":"%s","files":{%s}}' "$version" "$files" > "$body"
sign=$(openssl pkeyutl -sign -rawin -inkey "$key" -in "$body" | od -An -v -tx1 | tr -d ' \n')
[ ${#sign} = 128 ]
{ echo "$sign"; cat "$body"; } > update.txt
