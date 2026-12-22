#!/usr/bin/env bash
# Build the development SystemServer launcher jar for the prepared overlay.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
OUT="${PHASE2_OVERLAY_BUNDLE:-$ROOT/.phase2-work/overlay-bundle}"
D8="$W/android-37.0/d8"
SRC="$ROOT/android/launcher/SystemServerLauncher.java"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/classes" "$TMP/dex" "$OUT/system/framework"
javac --release 8 -d "$TMP/classes" "$SRC"
"$D8" --lib "$W/android-37.0/lib/d8.jar" --min-api 26 --output "$TMP/dex" \
  "$TMP"/classes/droidlinux/dev/*.class
rm -f "$OUT/system/framework/droidlinux-launcher.jar"
(cd "$TMP/dex" && zip -q -j "$OUT/system/framework/droidlinux-launcher.jar" classes.dex)
echo "build-dev-launcher: staged $OUT/system/framework/droidlinux-launcher.jar"
