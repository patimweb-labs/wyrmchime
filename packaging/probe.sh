#!/usr/bin/env bash
# Spielt die Linux-Pakete in frischen Containern ein, startet die App ohne
# Bildschirm und entfernt sie wieder. Aufruf: probe.sh Ordner
set -euo pipefail
dir=$(cd "$1" && pwd)
run=$(command -v docker || command -v podman)
# Ohne Bildschirm endet die App mit einer Meldung, aber sie muss laden.
check='desktop=/usr/share/applications/wyrmchime.desktop
test -x /usr/bin/wyrmchime && grep -q "^Exec=wyrmchime$" $desktop
! ldd /usr/bin/wyrmchime* | grep "not found"
out=$(wyrmchime 2>&1 || true); ! echo "$out" | grep -E "error while loading|GLIBC"'
"$run" run --rm -v "$dir:/p:ro,z" docker.io/library/ubuntu:24.04 bash -ec "
    apt-get -qq update; apt-get -qq install -y --no-install-recommends /p/Wyrmchime-Linux.deb > /dev/null
    $check
    apt-get -qq remove -y wyrmchime > /dev/null; test ! -e /usr/bin/wyrmchime; echo DEB ok"
"$run" run --rm -v "$dir:/p:ro,z" docker.io/library/fedora:latest bash -ec "
    dnf -q install -y /p/Wyrmchime-Linux.rpm > /dev/null
    $check
    dnf -q remove -y wyrmchime > /dev/null; test ! -e /usr/bin/wyrmchime; echo RPM ok"
