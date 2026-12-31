#!/usr/bin/env bash
# Build the host-backed graphics HAL (allocator + mapper + composer3) and the
# graphics HAL probe from pinned android-17.0.0_r2 interfaces.
#
# Dev-only toolchain note (blocker B8): uses the Phase 1 SDK NDK r30 clang,
# SDK build-tools 37 aidl, and links against the development payload's
# /system/lib64 and /vendor/lib64 libraries. This is a reproducible local
# build from pinned source, not the release AOSP/Soong build.
#
# Usage: scripts/build-graphics-hal.sh [--stage]
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${DROIDLAYER_GFX_HAL_BUILD_DIR:-$W/build-graphics-hal}"
CACHE="${DROIDLAYER_AOSP_CACHE:-$W/aosp-cache}"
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
discover_aidl() {
  if [ -n "${DROIDLAYER_AIDL:-}" ]; then
    printf '%s' "$DROIDLAYER_AIDL"
    return 0
  fi
  local candidate
  for candidate in "$(command -v aidl 2>/dev/null || true)" "$HOME/.proto/bin/aidl"; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
      printf '%s' "$candidate"
      return 0
    fi
  done
  return 1
}
NDK="$(discover_ndk)" || {
  echo "build-graphics-hal: Android NDK not found; run 'proto install' (or set DROIDLAYER_NDK)" >&2
  exit 1
}
AIDL="$(discover_aidl)" || {
  echo "build-graphics-hal: Android SDK aidl not found; run 'proto install' (or set DROIDLAYER_AIDL)" >&2
  exit 1
}
SYSTEM_LIBDIR="${DROIDLAYER_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
VENDOR_LIBDIR="${DROIDLAYER_PAYLOAD_VENDOR_LIBDIR:-$ROOT/.phase1-work/root/vendor/lib64}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
HAL_DIR="$ROOT/android/graphics"
STAGE=0
[ "${1:-}" = "--stage" ] && STAGE=1

# Dev payload CE2A.260420.051.A3 was built from Android 17 r1 AIDL
# (DisplayCommand is 328 bytes, no vsyncId). r2 added vsyncId (336 bytes),
# which breaks the Binder vector ABI against the r1 payload libraries.
# Production builds from the r2 pin rebuild HAL and payload together (B9).
HI_COMMIT="0162af698935100a590b7359581ac8b1b80693e5"
FRAMEWORKS_NATIVE_COMMIT="593e3052380a5890d9c5fcefcda1e7275f6a2c01"
SYSTEM_CORE_COMMIT="f27a8b52f9bf2b6c185c244ea0d7373df6ecfd8a"
SYSTEM_LIBBASE_COMMIT="fb6ac5c11eca32643491c8132575f33418d7f545"

need() {
  if [ ! -e "$1" ]; then
    echo "build-graphics-hal: missing $1${2:+ ($2)}" >&2
    exit 1
  fi
}
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++"
if [ ! -x "$CXX" ]; then
  CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang++"
fi
need "$CXX" "Android NDK r30"
need "$AIDL" "Android SDK build-tools 37 aidl"
need "$SYSTEM_LIBDIR/libbinder_ndk.so" "payload system libs"
need "$VENDOR_LIBDIR/android.hardware.graphics.allocator-V3-ndk.so" "payload vendor allocator V3"
for f in allocator_service.cpp mapper_droidlayer.cpp composer_service.cpp graphics_hal_probe.cpp common.h native_handle_aidl.h; do
  need "$HAL_DIR/$f"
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
    echo "build-graphics-hal: $name fetched $got, expected $commit" >&2
    exit 1
  fi
}

echo "== fetching pinned sources =="
fetch_pinned hardware-interfaces "https://android.googlesource.com/platform/hardware/interfaces" "$HI_COMMIT"
fetch_pinned frameworks-native "https://android.googlesource.com/platform/frameworks/native" "$FRAMEWORKS_NATIVE_COMMIT"
fetch_pinned system-core "https://android.googlesource.com/platform/system/core" "$SYSTEM_CORE_COMMIT"
fetch_pinned system-libbase "https://android.googlesource.com/platform/system/libbase" "$SYSTEM_LIBBASE_COMMIT"
HI="$CACHE/hardware-interfaces"
FN="$CACHE/frameworks-native"
SC="$CACHE/system-core"
SB="$CACHE/system-libbase"
SL="$CACHE/system-logging"

rm -rf "$OUT"
mkdir -p "$OUT/obj" "$OUT/aidl-out" "$OUT/aidl-include" "$OUT/libcxx-config"

echo "== generating AIDL NDK headers =="
AIDL_INCS=(
  -I"$HI/common/aidl"
  -I"$HI/graphics/common/aidl"
  -I"$HI/drm/common/aidl"
  -I"$HI/graphics/allocator/aidl"
  -I"$HI/graphics/composer/aidl"
)
gen_aidl() {
  local ver="$1" hash="$2" dir="$3"
  "$AIDL" --lang=ndk --stability=vintf --structured "--version=$ver" "--hash=$hash" \
    "${AIDL_INCS[@]}" -o "$OUT/aidl-out" -h "$OUT/aidl-include" "$dir"/*.aidl
}
gen_aidl 2 c32ddfdeb69c6e4a8a45519e6f9a39c4b66fd99f "$HI/common/aidl/android/hardware/common"
gen_aidl 1 1b5e9159609b3aa05e2c7158f3a1488fda2250d1 "$HI/drm/common/aidl/android/hardware/drm"
gen_aidl 7 83e58c8276ecf8c32a567b3830cd4d1c0b43bfdb "$HI/graphics/common/aidl/android/hardware/graphics/common"
gen_aidl 3 b061131f0ee5260aa8f779bf3569dfc861a1b89c "$HI/graphics/allocator/aidl/android/hardware/graphics/allocator"
gen_aidl 5 07c2ff93a65553c0f274ab0f688fd55f42402fac "$HI/graphics/composer/aidl/android/hardware/graphics/composer3"

NDK_SYSROOT="$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot"
sed 's/#define _LIBCPP_ABI_NAMESPACE __ndk1$/#define _LIBCPP_ABI_NAMESPACE __1/' \
  "$NDK_SYSROOT/usr/include/c++/v1/__config_site" > "$OUT/libcxx-config/__config_site"
grep -q '^#define _LIBCPP_ABI_NAMESPACE __1$' "$OUT/libcxx-config/__config_site"

COMMON_FLAGS=(
  -std=gnu++23 -O2 -fPIC -fno-rtti -nostdinc++
  -isystem "$OUT/libcxx-config"
  -isystem "$NDK_SYSROOT/usr/include/c++/v1"
  -DANDROID_UTILS_REF_BASE_DISABLE_IMPL_CONSTRUCTION
)
INC=(
  -I"$OUT/aidl-include"
  -I"$FN/libs/binder/ndk/include_cpp"
  -I"$FN/libs/binder/ndk/include_platform"
  -I"$FN/libs/binder/ndk/include"
  -I"$SC/libcutils/include"
  -I"$SB/include"
  -I"$SL/liblog/include"
  -I"$HI/graphics/mapper/stable-c/include"
  -I"$HI/graphics/mapper/stable-c/implutils/include"
  -I"$HAL_DIR"
)
LIB_SEARCH=(-L"$SYSTEM_LIBDIR" -L"$VENDOR_LIBDIR")
SYS_AIDL="$SYSTEM_LIBDIR/android.hardware.graphics.composer3-V5-ndk.so"
SYS_GRAPHICS_COMMON="$SYSTEM_LIBDIR/android.hardware.graphics.common-V7-ndk.so"
SYS_COMMON="$SYSTEM_LIBDIR/android.hardware.common-V2-ndk.so"
SYS_DRM="$SYSTEM_LIBDIR/android.hardware.drm.common-V1-ndk.so"
VENDOR_ALLOCATOR="$VENDOR_LIBDIR/android.hardware.graphics.allocator-V3-ndk.so"
VENDOR_GRAPHICS_COMMON="$VENDOR_LIBDIR/android.hardware.graphics.common-V7-ndk.so"
VENDOR_COMMON="$VENDOR_LIBDIR/android.hardware.common-V2-ndk.so"
VENDOR_DRM="$VENDOR_LIBDIR/android.hardware.drm.common-V1-ndk.so"
VENDOR_COMPOSER="$VENDOR_LIBDIR/android.hardware.graphics.composer3-V5-ndk.so"

echo "== building mapper.droidlayer.so =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" -shared "$HAL_DIR/mapper_droidlayer.cpp" \
  -o "$OUT/mapper.droidlayer.so" -Wl,-soname,mapper.droidlayer.so "${LIB_SEARCH[@]}" \
  -lcutils -lc++ -lc -ldl -lm

echo "== building allocator service =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" "$HAL_DIR/allocator_service.cpp" \
  -o "$OUT/android.hardware.graphics.allocator-service.droidlayer" "${LIB_SEARCH[@]}" \
  "$VENDOR_ALLOCATOR" "$VENDOR_GRAPHICS_COMMON" "$VENDOR_COMMON" \
  -lbinder_ndk -lbase -lcutils -llog -lc++ -lc -ldl -lm

echo "== building composer3 service =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" "$HAL_DIR/composer_service.cpp" \
  -o "$OUT/android.hardware.graphics.composer3-service.droidlayer" "${LIB_SEARCH[@]}" \
  "$SYS_AIDL" "$SYS_GRAPHICS_COMMON" "$SYS_COMMON" "$SYS_DRM" \
  -lbinder_ndk -lbase -lcutils -llog -lc++ -lc -ldl -lm

echo "== building graphics_hal_probe =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" "$HAL_DIR/graphics_hal_probe.cpp" \
  -o "$OUT/graphics_hal_probe" "${LIB_SEARCH[@]}" \
  "$VENDOR_ALLOCATOR" "$VENDOR_COMPOSER" "$VENDOR_GRAPHICS_COMMON" \
  "$VENDOR_COMMON" "$VENDOR_DRM" \
  -lbinder_ndk -lbase -lcutils -llog -lc++ -lc -ldl -lm

echo "== provenance =="
{
  echo "component: hardware/interfaces graphics AIDL (host-backed allocator/mapper/composer HAL implementation)"
  echo "source_tag: android-17.0.0_r1 (payload ABI match; r2 source pin requires matching r2 payload, B9)"
  echo "upstream: https://android.googlesource.com/platform/hardware/interfaces"
  echo "upstream_commit: $HI_COMMIT"
  echo "helper_frameworks_native_commit: $FRAMEWORKS_NATIVE_COMMIT"
  echo "helper_system_core_commit: $SYSTEM_CORE_COMMIT"
  echo "helper_system_libbase_commit: $SYSTEM_LIBBASE_COMMIT"
  echo "compiler: $("$CXX" --version | head -1)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "aidl: Android SDK build-tools 37 aidl (dev-only)"
  echo "target_libdirs: $SYSTEM_LIBDIR (system payload), $VENDOR_LIBDIR (vendor payload)"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum mapper.droidlayer.so android.hardware.graphics.allocator-service.droidlayer android.hardware.graphics.composer3-service.droidlayer graphics_hal_probe > SHA256SUMS)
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
  stage "$OUT/android.hardware.graphics.allocator-service.droidlayer" "$OVERLAY/vendor/bin/hw/android.hardware.graphics.allocator-service.droidlayer" 755
  stage "$OUT/android.hardware.graphics.composer3-service.droidlayer" "$OVERLAY/vendor/bin/hw/android.hardware.graphics.composer3-service.droidlayer" 755
  stage "$OUT/mapper.droidlayer.so" "$OVERLAY/vendor/lib64/hw/mapper.droidlayer.so" 644
  stage "$HAL_DIR/mapper.droidlayer.xml" "$OVERLAY/vendor/etc/vintf/manifest/mapper.droidlayer.xml" 644
  stage "$OUT/graphics_hal_probe" "$OVERLAY/vendor/bin/graphics_hal_probe" 755
  echo "staged: host-backed allocator/mapper/composer HALs + probe"
fi
