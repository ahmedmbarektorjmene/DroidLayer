#!/usr/bin/env bash
# Build the DroidLayer native PipeWire audio HAL modules (primary + r_submix)
# from pinned android-17.0.0_r2 legacy audio HAL headers.
#
# The modules are ordinary audio_hw_device_t legacy modules loaded by the
# genuine Android HIDL audio service. Output and input streams are transported
# over a shared memfd ring to the host droidlayer-audio-bridge, which publishes
# one PipeWire stream per Android stream.
#
# Usage: scripts/build-audio-hal.sh [--stage]
set -Eeuo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${DROIDLAYER_AUDIO_HAL_BUILD_DIR:-$W/build-audio-hal}"
CACHE="${DROIDLAYER_AOSP_CACHE:-$W/aosp-cache}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
HAL_DIR="$ROOT/android/audio"
STAGE=0
[ "${1:-}" = "--stage" ] && STAGE=1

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
  echo "build-audio-hal: Android NDK not found; run 'proto install' (or set DROIDLAYER_NDK)" >&2
  exit 1
}
SYSTEM_LIBDIR="${DROIDLAYER_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"

LIBCXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++"
if [ ! -x "$LIBCXX" ]; then
  LIBCXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang++"
fi
[ -x "$LIBCXX" ] || { echo "build-audio-hal: Android NDK r30 clang++ not found" >&2; exit 1; }
[ -e "$SYSTEM_LIBDIR/liblog.so" ] || { echo "build-audio-hal: missing $SYSTEM_LIBDIR/liblog.so (payload library)" >&2; exit 1; }
for f in audio_module.cpp audio_ring.h; do
  [ -e "$HAL_DIR/$f" ] || { echo "build-audio-hal: missing $HAL_DIR/$f" >&2; exit 1; }
done

fetch_pinned() {
  local name="$1" url="$2" commit="$3"
  local dir="$CACHE/$name"
  if [ -d "$dir/.git" ] && [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null || true)" = "$commit" ]; then
    return 0
  fi
  rm -rf "$dir"
  mkdir -p "$dir"
  git -C "$dir" init -q
  git -C "$dir" remote add origin "$url"
  GIT_TERMINAL_PROMPT=0 git -C "$dir" fetch -q --depth 1 origin "$commit"
  git -C "$dir" checkout -q --detach FETCH_HEAD
  local got
  got="$(git -C "$dir" rev-parse HEAD)"
  if [ "$got" != "$commit" ]; then
    echo "build-audio-hal: $name fetched $got, expected $commit" >&2
    exit 1
  fi
}

LH_COMMIT="702e817de0374fffa5ba6d5edf4a6389cbe54d59"
SM_COMMIT="db3f396719824a3a68b3722767f1d6682b5355d5"
SC_COMMIT="f27a8b52f9bf2b6c185c244ea0d7373df6ecfd8a"
SL_COMMIT="c9c510f8657ae7a57295409d3c24301122c4105b"

echo "== fetching pinned audio HAL headers =="
fetch_pinned hardware-libhardware "https://android.googlesource.com/platform/hardware/libhardware" "$LH_COMMIT"
fetch_pinned system-media "https://android.googlesource.com/platform/system/media" "$SM_COMMIT"
fetch_pinned system-core "https://android.googlesource.com/platform/system/core" "$SC_COMMIT"
fetch_pinned system-logging "https://android.googlesource.com/platform/system/logging" "$SL_COMMIT"

rm -rf "$OUT"
mkdir -p "$OUT"

INC=(
  -I"$HAL_DIR"
  -I"$CACHE/system-media/audio/include"
  -I"$CACHE/hardware-libhardware/include"
  -I"$CACHE/system-core/libcutils/include"
  -I"$CACHE/system-core/libsystem/include"
  -I"$CACHE/system-logging/liblog/include"
)
COMMON_FLAGS=(
  -std=gnu++20 -O2 -fPIC -shared -static-libstdc++
  -Wno-deprecated-anon-enum-enum-conversion
  -Wall -Wextra -Wno-unused-parameter
)
LIB_SEARCH=(-L"$SYSTEM_LIBDIR")

build_module() {
  local name="$1" submix="$2"
  echo "== building $name =="
  "$LIBCXX" "${COMMON_FLAGS[@]}" "${INC[@]}" -DMODULE_SUBMIX="$submix" \
    "$HAL_DIR/audio_module.cpp" -o "$OUT/$name" \
    -Wl,-soname,"$name" "${LIB_SEARCH[@]}" -llog -lc -lm
  chmod 0644 "$OUT/$name"
}
build_module audio.primary.default.so 0
build_module audio.r_submix.default.so 1

echo "== provenance =="
{
  echo "component: DroidLayer native legacy audio HAL modules (primary + r_submix) backed by PipeWire bridge"
  echo "source_tag: android-17.0.0_r2"
  echo "upstream_hardware_libhardware: https://android.googlesource.com/platform/hardware/libhardware $LH_COMMIT"
  echo "upstream_system_media: https://android.googlesource.com/platform/system/media $SM_COMMIT"
  echo "upstream_system_core: https://android.googlesource.com/platform/system/core $SC_COMMIT"
  echo "upstream_system_logging: https://android.googlesource.com/platform/system/logging $SL_COMMIT"
  echo "compiler: $("$LIBCXX" --version | head -1)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "transport: shared memfd ring between guest HAL and host droidlayer-audio-bridge (no PCM over control socket)"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum audio.primary.default.so audio.r_submix.default.so > SHA256SUMS)
cat "$OUT/SHA256SUMS"

if [ "$STAGE" = 1 ]; then
  echo "== staging into overlay bundle =="
  stage() {
    local src="$1" dst="$2" mode="$3"
    mkdir -p "$(dirname "$dst")"
    rm -f "$dst"
    cp "$src" "$dst"
    chmod "$mode" "$dst"
  }
  stage "$OUT/audio.primary.default.so" "$OVERLAY/vendor/lib64/hw/audio.primary.default.so" 644
  stage "$OUT/audio.r_submix.default.so" "$OVERLAY/vendor/lib64/hw/audio.r_submix.default.so" 644
  echo "staged: DroidLayer PipeWire audio HAL modules"
fi
