#!/usr/bin/env bash
# Build the native guest input bridge (Wayland presenter -> IInputManager).
#
# Produces system/bin/droidlayer-input-bridge for the Android guest payload.
# It is compiled with the Android NDK clang against the payload's Bionic
# libbinder_ndk.so and serializes genuine KeyEvent/MotionEvent Parcels without
# any Java/ART/JNI runtime.
#
# Usage: scripts/build-input-bridge.sh [--stage] [--output DIR]
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${DROIDLAYER_INPUT_BRIDGE_BUILD_DIR:-$W/build-input-bridge}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
STAGE=0
OUTPUT_DIR=""

usage() {
  cat <<'EOF'
usage: scripts/build-input-bridge.sh [OPTIONS]

Options:
  --stage          Stage the binary into the development overlay bundle
  --output DIR     Override the build output directory
  --help           Show this help

Environment overrides: DROIDLAYER_NDK, DROIDLAYER_PAYLOAD_LIBDIR,
DROIDLAYER_INPUT_BRIDGE_BUILD_DIR, PHASE2_OVERLAY_BUNDLE.
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --stage) STAGE=1; shift ;;
    --output) [ -n "${2:-}" ] || { echo "build-input-bridge: --output needs a value" >&2; exit 2; }; OUT="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "build-input-bridge: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

discover_ndk() {
  if [ -n "${DROIDLAYER_NDK:-}" ]; then
    printf '%s' "$DROIDLAYER_NDK"
    return 0
  fi
  local candidate
  for candidate in "$(command -v ndk-build 2>/dev/null || true)" "$HOME/.proto/bin/ndk-build"; do
    if [ -n "$candidate" ] && [ -e "$candidate" ]; then
      dirname "$(readlink -f "$candidate")"
      return 0
    fi
  done
  return 1
}

NDK="$(discover_ndk)" || {
  echo "build-input-bridge: Android NDK not found; run 'proto install' (or set DROIDLAYER_NDK)" >&2
  exit 1
}
SYSTEM_LIBDIR="${DROIDLAYER_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
SRC="$ROOT/android/input/droidlayer_input_bridge.c"

need() {
  if [ ! -e "$1" ]; then
    echo "build-input-bridge: missing $1${2:+ ($2)}" >&2
    exit 1
  fi
}

CC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
if [ ! -x "$CC" ]; then
  CC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang"
fi
need "$CC" "Android NDK r30"
need "$SYSTEM_LIBDIR/libbinder_ndk.so" "payload system libs"
need "$SRC"

rm -rf "$OUT"
mkdir -p "$OUT"

COMMON_FLAGS=(
  -std=gnu11 -O2 -fPIE -fno-exceptions -fno-rtti
  -Wall -Wextra -Werror
  -DANDROID_UTILS_REF_BASE_DISABLE_IMPL_CONSTRUCTION
)
INCLUDES=(
  -I"$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/include"
)
LIB_SEARCH=(-L"$SYSTEM_LIBDIR")

echo "== building droidlayer-input-bridge =="
"$CC" "${COMMON_FLAGS[@]}" "${INCLUDES[@]}" -pie "$SRC"   -o "$OUT/droidlayer-input-bridge" "${LIB_SEARCH[@]}"   -Wl,--no-undefined -Wl,-z,relro,-z,now   -lbinder_ndk

{
  echo "component: native guest input bridge (IInputManager parcel injection)"
  echo "source: android/input/droidlayer_input_bridge.c"
  echo "compiler: $("$CC" --version | head -1)"
  echo "payload_libdir: $SYSTEM_LIBDIR"
  echo "note: native Bionic binary; no Java/ART/JNI runtime"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum droidlayer-input-bridge > SHA256SUMS)
cat "$OUT/SHA256SUMS"

if [ "$STAGE" = 1 ]; then
  echo "== staging into overlay bundle =="
  mkdir -p "$OVERLAY/system/bin"
  install -m 0755 "$OUT/droidlayer-input-bridge" "$OVERLAY/system/bin/droidlayer-input-bridge"
  rm -f "$OVERLAY/system/framework/droidlayer-input-bridge.jar"
  echo "staged: system/bin/droidlayer-input-bridge"
fi
