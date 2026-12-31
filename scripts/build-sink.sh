#!/usr/bin/env bash
# Build the guest JNI dma-buf frame sink for droidlayer virtual displays.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${DROIDLAYER_SINK_BUILD_DIR:-$W/build-sink}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
STAGE=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --stage) STAGE=1; shift ;;
    --output) [ -n "${2:-}" ] || { echo "build-sink: --output needs value" >&2; exit 2; }; OUT="$2"; shift 2 ;;
    -h|--help) echo "usage: scripts/build-sink.sh [--stage] [--output DIR]"; exit 0 ;;
    *) echo "build-sink: unknown argument: $1" >&2; exit 2 ;;
  esac
done
discover_ndk() {
  if [ -n "${DROIDLAYER_NDK:-}" ]; then printf '%s' "$DROIDLAYER_NDK"; return 0; fi
  local c
  for c in "$(command -v ndk-build 2>/dev/null || true)" "$HOME/.proto/bin/ndk-build"; do
    if [ -n "$c" ] && [ -e "$c" ]; then dirname "$(readlink -f "$c")"; return 0; fi
  done
  return 1
}
NDK="$(discover_ndk)" || { echo "build-sink: Android NDK not found" >&2; exit 1; }
CC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
[ -x "$CC" ] || CC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang"
SRC="$ROOT/android/sink/droidlayer_sink.c"
[ -x "$CC" ] || { echo "build-sink: missing NDK clang" >&2; exit 1; }
[ -f "$SRC" ] || { echo "build-sink: missing $SRC" >&2; exit 1; }
rm -rf "$OUT"; mkdir -p "$OUT"
"$CC" -std=gnu11 -O2 -fPIC -shared -fno-exceptions -fno-rtti \
  -Wall -Wextra -Werror \
  -I"$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/include" \
  "$SRC" -o "$OUT/libdroidlayer_sink.so" -ldl -Wl,--no-undefined -Wl,-z,relro,-z,now
(cd "$OUT" && sha256sum libdroidlayer_sink.so > SHA256SUMS)
cat "$OUT/SHA256SUMS"
if [ "$STAGE" = 1 ]; then
  mkdir -p "$OVERLAY/system/lib64"
  install -m 0755 "$OUT/libdroidlayer_sink.so" "$OVERLAY/system/lib64/libdroidlayer_sink.so"
  echo "staged: system/lib64/libdroidlayer_sink.so"
fi
