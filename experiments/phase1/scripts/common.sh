#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/experiments/phase1/target}"
NDK="${ANDROID_NDK_HOME:-$W/android-ndk-r30}"
CLANG="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
NSRUN="$TARGET_DIR/debug/andlink-nsrun"
BRIDGE="$TARGET_DIR/debug/andlink-wayland-bridge"
LOGS="${PHASE1_LOGS:-$ROOT/docs/phase-1/experiments/logs}"
# Common read-only runtime bundle mounts plus staged property_info.
base_nsrun_args() {
  printf '%s\n' \
    --rootfs "$W/rootfs" \
    --system "$W/root/system/system" \
    --system-ext "$W/root/system_ext" \
    --product "$W/root/product" \
    --vendor "$W/root/vendor" \
    --apex "$W/apexroot" \
    --linkerconfig "$W/rootfs/linkerconfig" \
    --property-info "$W/extra/property_info"
}
require_payload() {
  [ -x "$NSRUN" ] || { echo "missing $NSRUN; run build-host.sh" >&2; exit 1; }
  [ -d "$W/root/system/system" ] || { echo "missing payload; run prepare-payload.sh" >&2; exit 1; }
  [ -d "$W/apesx" ] || true
  [ -d "$W/apexroot" ] || { echo "missing $W/apexroot; run prepare-payload.sh" >&2; exit 1; }
}
