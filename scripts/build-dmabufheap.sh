#!/usr/bin/env bash
# Build the DroidLayer guest libdmabufheap replacement from pinned
# android-17.0.0_r2 libdmabufheap headers/wrapper plus the host-backed
# BufferAllocator implementation.
#
# The replacement preserves the android-17 BufferAllocator ABI and layout.
# When /dev/dma_heap/<name> cannot be opened inside the unprivileged sandbox,
# Alloc() delegates a linear dma-buf allocation to the host
# droidlayer-gpu-allocator over its existing SOCK_SEQPACKET socket (the host
# performs a real /dev/udmabuf allocation and passes the fd via SCM_RIGHTS).
#
# Usage: scripts/build-dmabufheap.sh [--stage]
set -Eeuo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${DROIDLAYER_DMABUFHEAP_BUILD_DIR:-$W/build-dmabufheap}"
CACHE="${DROIDLAYER_AOSP_CACHE:-$W/aosp-cache}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
SRC_DIR="$ROOT/android/dmabufheap"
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
  echo "build-dmabufheap: Android NDK not found; run 'proto install' (or set DROIDLAYER_NDK)" >&2
  exit 1
}
SYSTEM_LIBDIR="${DROIDLAYER_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++"
if [ ! -x "$CXX" ]; then
  CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang++"
fi
[ -x "$CXX" ] || { echo "build-dmabufheap: Android NDK r30 clang++ not found" >&2; exit 1; }
[ -e "$SYSTEM_LIBDIR/libc++.so" ] || { echo "build-dmabufheap: missing $SYSTEM_LIBDIR/libc++.so" >&2; exit 1; }
[ -e "$SRC_DIR/BufferAllocator.cpp" ] || { echo "build-dmabufheap: missing $SRC_DIR/BufferAllocator.cpp" >&2; exit 1; }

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
    echo "build-dmabufheap: $name fetched $got, expected $commit" >&2
    exit 1
  fi
}

DMABUFHEAP_COMMIT="2b24eeb3ee79c84007d9801df4a8ef94a8a7a289"
SYSTEM_LIBBASE_COMMIT="fb6ac5c11eca32643491c8132575f33418d7f545"
SYSTEM_CORE_COMMIT="f27a8b52f9bf2b6c185c244ea0d7373df6ecfd8a"

echo "== fetching pinned sources =="
fetch_pinned libdmabufheap "https://android.googlesource.com/platform/system/memory/libdmabufheap" "$DMABUFHEAP_COMMIT"
fetch_pinned system-libbase "https://android.googlesource.com/platform/system/libbase" "$SYSTEM_LIBBASE_COMMIT"
fetch_pinned system-core "https://android.googlesource.com/platform/system/core" "$SYSTEM_CORE_COMMIT"

rm -rf "$OUT"
mkdir -p "$OUT/libcxx-config"
NDK_SYSROOT="$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot"
sed 's/#define _LIBCPP_ABI_NAMESPACE __ndk1$/#define _LIBCPP_ABI_NAMESPACE __1/' \
  "$NDK_SYSROOT/usr/include/c++/v1/__config_site" > "$OUT/libcxx-config/__config_site"
grep -q '^#define _LIBCPP_ABI_NAMESPACE __1$' "$OUT/libcxx-config/__config_site"

COMMON_FLAGS=(
  -std=gnu++23 -O2 -fPIC -fno-rtti -nostdinc++
  -isystem "$OUT/libcxx-config"
  -isystem "$NDK_SYSROOT/usr/include/c++/v1"
  -DANDROID_UTILS_REF_BASE_DISABLE_IMPL_CONSTRUCTION
  -Wall -Wextra -Wno-unused-parameter
)
INC=(
  -I"$CACHE/libdmabufheap/include"
  -I"$CACHE/system-libbase/include"
  -I"$CACHE/system-core/libcutils/include"
  -I"$ROOT/android/graphics"
)

echo "== building libdmabufheap.so =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" -shared \
  "$SRC_DIR/BufferAllocator.cpp" \
  "$CACHE/libdmabufheap/BufferAllocatorWrapper.cpp" \
  -o "$OUT/libdmabufheap.so" -Wl,-soname,libdmabufheap.so \
  -L"$SYSTEM_LIBDIR" -lc++ -lc -lm -ldl

echo "== provenance =="
{
  echo "component: DroidLayer guest libdmabufheap replacement (host-backed linear dma-buf fallback)"
  echo "source_tag: android-17.0.0_r2"
  echo "upstream_libdmabufheap: https://android.googlesource.com/platform/system/memory/libdmabufheap $DMABUFHEAP_COMMIT"
  echo "upstream_system_libbase: https://android.googlesource.com/platform/system/libbase $SYSTEM_LIBBASE_COMMIT"
  echo "upstream_system_core: https://android.googlesource.com/platform/system/core $SYSTEM_CORE_COMMIT"
  echo "compiler: $("$CXX" --version | head -1)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "fallback: host droidlayer-gpu-allocator SOCK_SEQPACKET /dev/udmabuf allocation via SCM_RIGHTS"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum libdmabufheap.so > SHA256SUMS)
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
  stage "$OUT/libdmabufheap.so" "$OVERLAY/system/lib64/libdmabufheap.so" 644
  stage "$OUT/libdmabufheap.so" "$OVERLAY/vendor/lib64/libdmabufheap.so" 644
  stage "$OUT/libdmabufheap.so" "$OVERLAY/apex/com.android.media.swcodec/lib64/libdmabufheap.so" 644
  echo "staged: DroidLayer guest libdmabufheap replacement (system, vendor, media.swcodec apex)"
fi
