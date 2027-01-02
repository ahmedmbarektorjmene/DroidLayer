#!/usr/bin/env bash
# Build the host PipeWire audio bridge (droidlayer-audio-bridge).
#
# Usage: scripts/build-audio-bridge.sh [--output PATH]
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
OUT="${DROIDLAYER_AUDIO_BRIDGE_OUT:-$ROOT/target/release/droidlayer-audio-bridge}"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) OUT="${2:?--output requires a path}"; shift 2 ;;
    -h|--help) echo "usage: scripts/build-audio-bridge.sh [--output PATH]"; exit 0 ;;
    *) echo "build-audio-bridge: unknown option $1" >&2; exit 2 ;;
  esac
done
command -v cc >/dev/null 2>&1 || { echo "build-audio-bridge: cc not found" >&2; exit 1; }
command -v pkg-config >/dev/null 2>&1 || { echo "build-audio-bridge: pkg-config not found" >&2; exit 1; }
pkg-config --exists libpipewire-0.3 || {
  echo "build-audio-bridge: libpipewire-0.3 development files not found (install libpipewire-0.3-dev)" >&2
  exit 1
}
mkdir -p "$(dirname "$OUT")"
tmp="$OUT.tmp.$$"
cc -std=gnu11 -O2 -Wall -Wextra -Wno-unused-parameter \
  $(pkg-config --cflags libpipewire-0.3) \
  "$ROOT/android/audio/audio_bridge.c" \
  -o "$tmp" \
  $(pkg-config --libs libpipewire-0.3) -lm
strip "$tmp" 2>/dev/null || true
chmod 0755 "$tmp"
mv -f "$tmp" "$OUT"
echo "build-audio-bridge: wrote $OUT"
