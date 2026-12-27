#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
# Fedora and Debian may supply only versioned shared objects on desktops.
if [[ $(uname) == Linux ]]; then
    libs="$PWD/target/local-libs"
    mkdir -p "$libs"
    for pair in opus:libopus.so.0 SDL2:libSDL2-2.0.so.0; do
        path=$(ldconfig -p | awk -v lib="${pair#*:}" '$1==lib && !seen++{print $NF}')
        if [[ -n "$path" ]]; then ln -sfn "$path" "$libs/lib${pair%:*}.so"; fi
    done
    if [[ -e "$libs/libopus.so" ]]; then export OPUS_LIB_DIR="$libs"; fi
    export LIBRARY_PATH="$libs${LIBRARY_PATH:+:$LIBRARY_PATH}"
fi
if [[ $# == 0 ]]; then set -- build; fi
command=$1
shift
exec cargo "$command" --locked "$@"
