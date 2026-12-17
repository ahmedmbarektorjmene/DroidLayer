#!/usr/bin/env bash
# Build the genuine pinned AOSP 17 SwiftShader Bionic x86_64 Vulkan ICD
# (vulkan.pastel.so) from android-17.0.0_r2 sources using the locked patch
# series and the Phase 1 SDK-provided NDK r30 clang.
#
# Dev-only toolchain note (blocker B8): the target is cross-compiled with the
# Phase 1 SDK NDK r30 clang against NDK platform stubs; at runtime it resolves
# libnativewindow/libsync/liblog from the Android payload. CMake/ninja are
# host tools and are not pinned by the AOSP manifest. This is a reproducible,
# patch-verified local build, not the release AOSP/Soong build.
#
# Usage: build-swiftshader.sh [--stage]
#   --stage  install vulkan.pastel.so into the overlay bundle
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${ANDLINK_SWIFTSHADER_BUILD_DIR:-$W/build-swiftshader}"
CACHE="${ANDLINK_AOSP_CACHE:-$W/aosp-cache}"
NDK="${ANDLINK_NDK:-$ROOT/.phase1-work/android-ndk-r30}"
PAYLOAD_LIBDIR="${ANDLINK_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
PATCH_DIR="$ROOT/android/patches/external-swiftshader"
STAGE=0
[ "${1:-}" = "--stage" ] && STAGE=1

SWIFTSHADER_COMMIT="f9352b434124feae657abb9bd59ff81223ece1ef"
FRAMEWORKS_NATIVE_COMMIT="593e3052380a5890d9c5fcefcda1e7275f6a2c01"
SYSTEM_CORE_COMMIT="f27a8b52f9bf2b6c185c244ea0d7373df6ecfd8a"
HARDWARE_LIBHARDWARE_COMMIT="702e817de0374fffa5ba6d5edf4a6389cbe54d59"
EXPECTED_PATCHED_TREE="a0c3de6c386f7f0401b0090354f22cb4b9fdfe20"

need() {
  if [ ! -e "$1" ]; then
    echo "build-swiftshader: missing $1${2:+ ($2)}" >&2
    exit 1
  fi
}

need "$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++" "Android NDK r30"
command -v cmake >/dev/null || { echo "build-swiftshader: missing host cmake" >&2; exit 1; }
command -v ninja >/dev/null || { echo "build-swiftshader: missing host ninja" >&2; exit 1; }
for p in "$PATCH_DIR"/*.patch; do need "$p"; done

fetch_pinned() {
  local name="$1"
  local url="$2"
  local commit="$3"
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
    echo "build-swiftshader: $name fetched $got, expected $commit" >&2
    exit 1
  fi
}

echo "== fetching pinned android-17.0.0_r2 sources =="
fetch_pinned external-swiftshader "https://android.googlesource.com/platform/external/swiftshader" "$SWIFTSHADER_COMMIT"
fetch_pinned frameworks-native "https://android.googlesource.com/platform/frameworks/native" "$FRAMEWORKS_NATIVE_COMMIT"
fetch_pinned system-core "https://android.googlesource.com/platform/system/core" "$SYSTEM_CORE_COMMIT"
fetch_pinned hardware-libhardware "https://android.googlesource.com/platform/hardware/libhardware" "$HARDWARE_LIBHARDWARE_COMMIT"

echo "== applying external-swiftshader patch series =="
SRC="$OUT/src"
rm -rf "$OUT"
mkdir -p "$OUT/gen"
git clone -q --no-hardlinks "$CACHE/external-swiftshader" "$SRC"
git -C "$SRC" checkout -q --detach "$SWIFTSHADER_COMMIT"
for p in "$PATCH_DIR"/*.patch; do
  echo "apply $(basename "$p")"
  git -C "$SRC" apply --check "$p"
  git -C "$SRC" apply "$p"
done
git -C "$SRC" add -A
PATCHED_TREE="$(git -C "$SRC" write-tree)"
git -C "$SRC" reset -q
if [ "$PATCHED_TREE" != "$EXPECTED_PATCHED_TREE" ]; then
  echo "build-swiftshader: patched tree $PATCHED_TREE != expected $EXPECTED_PATCHED_TREE" >&2
  exit 1
fi
echo "patched_tree: $PATCHED_TREE"
PATCHED_DIFF_SHA256="$(git -C "$SRC" diff --binary | sha256sum | cut -d' ' -f1)"
PATCH_SERIES_SHA256="$(cat "$PATCH_DIR"/*.patch | sha256sum | cut -d' ' -f1)"
# Remove .git before configuring: the upstream CMakeLists tries to download a
# Gerrit commit-msg hook when it sees a .git directory.
rm -rf "$SRC/.git"

echo "== generating deterministic commit.h =="
COMMIT_DATE="$(git -C "$CACHE/external-swiftshader" show -s --format=%ci "$SWIFTSHADER_COMMIT")"
COMMIT_SHORT="${SWIFTSHADER_COMMIT:0:12}"
cat > "$OUT/gen/commit.h" <<EOF
#define SWIFTSHADER_COMMIT_HASH "$COMMIT_SHORT"
#define SWIFTSHADER_COMMIT_HASH_SIZE 12
#define SWIFTSHADER_COMMIT_DATE "$COMMIT_DATE"
#define SWIFTSHADER_VERSION_STRING    \
MACRO_STRINGIFY(MAJOR_VERSION) "."  \
MACRO_STRINGIFY(MINOR_VERSION) "."  \
MACRO_STRINGIFY(PATCH_VERSION) "."  \
SWIFTSHADER_COMMIT_HASH
EOF

FN="$CACHE/frameworks-native"
SC="$CACHE/system-core"
LH="$CACHE/hardware-libhardware"
PLATFORM_INCLUDES="$OUT/gen;$FN/libs/arect/include;$FN/libs/nativewindow/include;$FN/vulkan/include;$LH/include;$SC/libcutils/include;$SC/libcutils/include_outside_system;$SC/libsystem/include;$SC/libsync/include;$SC/liblog/include"

# SwiftShader uses platform-internal Bionic APIs (sync_wait, AHardwareBuffer_createFromHandle)
# that are exported by the genuine Android 17 payload libraries but not by the NDK
# public stubs. Link the ICD against the pinned payload libnativewindow/libsync so the
# resulting NEEDED/versioned-undefined symbols match the runtime payload.
need "$PAYLOAD_LIBDIR/libnativewindow.so" "Android payload libnativewindow"
need "$PAYLOAD_LIBDIR/libsync.so" "Android payload libsync"
LINK_LIBS="$OUT/linklibs"
mkdir -p "$LINK_LIBS"
ln -sf "$PAYLOAD_LIBDIR/libnativewindow.so" "$LINK_LIBS/libnativewindow.so"
ln -sf "$PAYLOAD_LIBDIR/libsync.so" "$LINK_LIBS/libsync.so"

echo "== configuring SwiftShader (CMake + NDK r30, Subzero backend) =="
cmake -G Ninja -S "$SRC" -B "$OUT/build" \
  -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=x86_64 -DANDROID_PLATFORM=android-37 -DANDROID_STL=c++_static \
  -DCMAKE_BUILD_TYPE=RelWithDebInfo \
  -DCMAKE_C_FLAGS="-ffile-prefix-map=$SRC=swiftshader -fdebug-compilation-dir=swiftshader" \
  -DCMAKE_CXX_FLAGS="-ffile-prefix-map=$SRC=swiftshader -fdebug-compilation-dir=swiftshader" \
  -DSWIFTSHADER_BUILD_TESTS=OFF \
  -DSWIFTSHADER_BUILD_BENCHMARKS=OFF \
  -DSWIFTSHADER_WARNINGS_AS_ERRORS=OFF \
  -DREACTOR_BACKEND=Subzero \
  -DSWIFTSHADER_ANDROID_PLATFORM_INCLUDES="$PLATFORM_INCLUDES" \
  -DCMAKE_SHARED_LINKER_FLAGS="-L$LINK_LIBS" \
  > "$OUT/configure.log" 2>&1
tail -20 "$OUT/configure.log"

echo "== building vulkan.pastel.so =="
cmake --build "$OUT/build" --target vk_swiftshader -j"$(nproc)" > "$OUT/build.log" 2>&1
BIN="$OUT/build/vulkan.pastel.so"
need "$BIN" "built SwiftShader ICD"
file "$BIN"
readelf -d "$BIN" | grep -E "NEEDED|SONAME" || true
nm -D "$BIN" | grep -E " (HMI|vk_icdGetInstanceProcAddr|vk_icdNegotiateLoaderICDInterfaceVersion)$" || true

echo "== provenance =="
{
  echo "component: external/swiftshader"
  echo "source_tag: android-17.0.0_r2"
  echo "upstream: https://android.googlesource.com/platform/external/swiftshader"
  echo "upstream_commit: $SWIFTSHADER_COMMIT"
  echo "patched_tree: $PATCHED_TREE"
  echo "patch_series_sha256: $PATCH_SERIES_SHA256"
  echo "patched_diff_sha256: $PATCHED_DIFF_SHA256"
  echo "helper_frameworks_native_commit: $FRAMEWORKS_NATIVE_COMMIT"
  echo "helper_system_core_commit: $SYSTEM_CORE_COMMIT"
  echo "helper_hardware_libhardware_commit: $HARDWARE_LIBHARDWARE_COMMIT"
  echo "compiler: $("$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++" --version | head -1)"
  echo "cmake: $(cmake --version | head -1)"
  echo "ninja: $(ninja --version)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "build_type: RelWithDebInfo"
  echo "reactor_backend: Subzero"
  echo "wsi: none (Android headless ICD; presentation is brokered by the host runtime)"
  echo "android_hardware_buffer_external_memory: enabled"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum build/vulkan.pastel.so > SHA256SUMS)
cat "$OUT/SHA256SUMS"

if [ "$STAGE" = 1 ]; then
  echo "== staging into overlay bundle =="
  "$SCRIPT_DIR/prepare-overlay-bundle.sh" >/dev/null
  for dest in "$OVERLAY/system/lib64/hw/vulkan.pastel.so" "$OVERLAY/vendor/lib64/hw/vulkan.pastel.so"; do
    mkdir -p "$(dirname "$dest")"
    rm -f "$dest"
    cp "$BIN" "$dest"
    chmod 755 "$dest"
  done
  echo "staged: $OVERLAY/system/lib64/hw/vulkan.pastel.so and $OVERLAY/vendor/lib64/hw/vulkan.pastel.so"
fi
