#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Provenance: original
set -eu
if [ "$#" -lt 1 ]; then
    echo 'Usage: scripts/screenoff.sh frame.png [mica-gui screenshot options]' >&2
    exit 2
fi
project=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
settings=$(mktemp -d "${TMPDIR:-/tmp}/bambu-mica-screenoff.XXXXXXXX")
trap 'rm -rf -- "$settings"' EXIT
export BAMBU_MICA_SCREENOFF=1 MICA_ISOLATED=1 MICA_CONFIG_DIR="$settings"
export SDL_AUDIODRIVER=dummy GST_AUDIO_SINK=fakesink PULSE_SERVER="unix:$settings/no-audio"
unset DISPLAY WAYLAND_DISPLAY
cargo run --quiet --locked --manifest-path "$project/Cargo.toml" -p mica-gui --bin mica-gui -- --screenshot "$@"
