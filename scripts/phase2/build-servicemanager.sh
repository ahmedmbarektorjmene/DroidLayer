#!/usr/bin/env bash
# Build genuine AOSP 17 servicemanager and the B2/B3 Binder probe binaries from
# pinned android-17.0.0_r2 sources using the locked patch series.
#
# Dev-only toolchain note (blocker B8): this script compiles with the Phase 1
# SDK-provided NDK r30 clang and SDK build-tools 37 aidl, and links against the
# development payload's /system/lib64 libbinder/libbase/libvintf/etc. It is a
# reproducible, patch-verified local build, not the release AOSP/Soong build
# with matching target libraries.
#
# Usage: build-servicemanager.sh [--stage]
#   --stage  install servicemanager + probe binaries into the overlay bundle
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${ANDLINK_SM_BUILD_DIR:-$W/build-servicemanager}"
CACHE="${ANDLINK_AOSP_CACHE:-$W/aosp-cache}"
NDK="${ANDLINK_NDK:-$ROOT/.phase1-work/android-ndk-r30}"
AIDL="${ANDLINK_AIDL:-$ROOT/.phase1-work/android-37.0/aidl}"
PAYLOAD_LIBDIR="${ANDLINK_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
PATCH_DIR="$ROOT/android/patches/frameworks-native"
PROBE_DIR="$ROOT/docs/phase-2/experiments/b2-binder-probe"
STAGE=0
[ "${1:-}" = "--stage" ] && STAGE=1

FRAMEWORKS_NATIVE_COMMIT="593e3052380a5890d9c5fcefcda1e7275f6a2c01"
EXPECTED_PATCHED_TREE="3a49c5a76a6bf13308b33861fee3c061aaa035c9"

need() {
  if [ ! -e "$1" ]; then
    echo "build-servicemanager: missing $1${2:+ ($2)}" >&2
    exit 1
  fi
}
need "$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++" "Android NDK r30"
need "$AIDL" "Android SDK build-tools 37 aidl"
need "$PAYLOAD_LIBDIR/libbinder.so" "dev payload libs"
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
    echo "build-servicemanager: $name fetched $got, expected $commit" >&2
    exit 1
  fi
}

echo "== fetching pinned android-17.0.0_r2 sources =="
fetch_pinned frameworks-native "https://android.googlesource.com/platform/frameworks/native" "$FRAMEWORKS_NATIVE_COMMIT"
fetch_pinned system-libbase "https://android.googlesource.com/platform/system/libbase" "fb6ac5c11eca32643491c8132575f33418d7f545"
fetch_pinned system-libvintf "https://android.googlesource.com/platform/system/libvintf" "4bb656a28cd971ec7577415d5b473624f9443075"
fetch_pinned system-core "https://android.googlesource.com/platform/system/core" "f27a8b52f9bf2b6c185c244ea0d7373df6ecfd8a"
fetch_pinned system-logging "https://android.googlesource.com/platform/system/logging" "c9c510f8657ae7a57295409d3c24301122c4105b"
fetch_pinned external-selinux "https://android.googlesource.com/platform/external/selinux" "f43d51bda8d1d2e81b20af3d7cf0feb768d57d9f"
fetch_pinned system-tools-aidl "https://android.googlesource.com/platform/system/tools/aidl" "d5c6d4c121711e94883f4823673c0b3d291653cf"
fetch_pinned system-tools-hidl "https://android.googlesource.com/platform/system/tools/hidl" "3fc7bf1d73f4e875a2e5e4925360bd6393fa2d9a"
fetch_pinned external-fmtlib "https://android.googlesource.com/platform/external/fmtlib" "5dee8ff258e6e40937ac6d2d09be79c55472fe66"

echo "== applying frameworks-native patch series =="
SRC="$OUT/src/frameworks-native"
rm -rf "$OUT/src" "$OUT/obj" "$OUT/aidl" "$OUT/libcxx-config"
mkdir -p "$OUT/src" "$OUT/obj"
git clone -q --no-hardlinks "$CACHE/frameworks-native" "$SRC"
git -C "$SRC" checkout -q --detach "$FRAMEWORKS_NATIVE_COMMIT"
for p in "$PATCH_DIR"/*.patch; do
  echo "apply $(basename "$p")"
  git -C "$SRC" apply --check "$p"
  git -C "$SRC" apply "$p"
done
git -C "$SRC" add -A
PATCHED_TREE="$(git -C "$SRC" write-tree)"
git -C "$SRC" reset -q
if [ "$PATCHED_TREE" != "$EXPECTED_PATCHED_TREE" ]; then
  echo "build-servicemanager: patched tree $PATCHED_TREE != expected $EXPECTED_PATCHED_TREE" >&2
  exit 1
fi
echo "patched_tree: $PATCHED_TREE"
PATCHED_DIFF_SHA256="$(git -C "$SRC" diff --binary | sha256sum | cut -d' ' -f1)"
PATCH_SERIES_SHA256="$(cat "$PATCH_DIR"/*.patch | sha256sum | cut -d' ' -f1)"

echo "== generating AIDL C++ headers (SDK aidl, dev-only) =="
mkdir -p "$OUT/aidl"
"$AIDL" --lang=cpp \
  -I "$SRC/libs/binder/aidl" \
  -o "$OUT/aidl" -h "$OUT/aidl" \
  "$SRC"/libs/binder/aidl/android/os/*.aidl
# The payload libbinder uses android::String16 for descriptor tokens; newer
# aidl output uses StaticString16 (an ABI-compatible refinement not exported by
# the older dev payload libbinder headers). Pinned-source build (B8) drops this.
find "$OUT/aidl" -type f \( -name '*.h' -o -name '*.cpp' \) -print0 |
  xargs -0 sed -i 's/::android::StaticString16/::android::String16/g'

echo "== preparing payload-ABI libc++ config site =="
mkdir -p "$OUT/libcxx-config"
NDK_SYSROOT="$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot"
sed 's/#define _LIBCPP_ABI_NAMESPACE __ndk1$/#define _LIBCPP_ABI_NAMESPACE __1/' \
  "$NDK_SYSROOT/usr/include/c++/v1/__config_site" > "$OUT/libcxx-config/__config_site"
grep -q '^#define _LIBCPP_ABI_NAMESPACE __1$' "$OUT/libcxx-config/__config_site"

CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++"
INC_PATHS=(
  "$OUT/aidl"
  "$SRC/libs/binder/include"
  "$SRC/libs/binder/ndk/include_cpp"
  "$SRC/libs/binder/ndk/include"
  "$CACHE/system-core/libutils/include"
  "$SRC/cmds/servicemanager"
  "$CACHE/system-libbase/include"
  "$CACHE/system-libvintf/include"
  "$CACHE/system-core/libcutils/include"
  "$CACHE/system-core/libsystem/include"
  "$CACHE/system-logging/liblog/include"
  "$CACHE/external-selinux/libselinux/include"
  "$CACHE/system-tools-aidl/metadata/include"
  "$CACHE/system-tools-hidl/metadata/include"
  "$CACHE/external-fmtlib/include"
  "$PROBE_DIR"
)
INC_FLAGS=()
for d in "${INC_PATHS[@]}"; do INC_FLAGS+=("-I$d"); done
COMMON_FLAGS=(
  -std=gnu++23 -O2 -fPIC -fno-rtti -nostdinc++
  -isystem "$OUT/libcxx-config"
  -isystem "$NDK_SYSROOT/usr/include/c++/v1"
  -DANDROID_UTILS_REF_BASE_DISABLE_IMPLICIT_CONSTRUCTION
)
SM_FLAGS=(
  "${COMMON_FLAGS[@]}"
  -DANDLINK_NO_PERFETTO
  -DANDLINK_NO_VINTF_AIDL_ACCESSOR
)
LINK_LIBS=(-L"$PAYLOAD_LIBDIR" -lbinder -lbase -lvintf -lcutils -llog -lselinux -lutils -lc++ -lc -lm -ldl)

echo "== compiling servicemanager =="
for src in Access.cpp ServiceManager.cpp main.cpp; do
  "$CXX" "${SM_FLAGS[@]}" "${INC_FLAGS[@]}" -c "$SRC/cmds/servicemanager/$src" \
    -o "$OUT/obj/${src%.cpp}.o"
done
"$CXX" -pie -o "$OUT/servicemanager" "$OUT"/obj/*.o "${LINK_LIBS[@]}"

echo "== compiling B2/B3 Binder probe =="
for src in binder_service binder_client; do
  "$CXX" "${COMMON_FLAGS[@]}" "${INC_FLAGS[@]}" -o "$OUT/$src" "$PROBE_DIR/$src.cpp" "${LINK_LIBS[@]}"
done

echo "== provenance =="
{
  echo "component: frameworks/native servicemanager (partial: cmds/servicemanager)"
  echo "source_tag: android-17.0.0_r2"
  echo "upstream: https://android.googlesource.com/platform/frameworks/native"
  echo "upstream_commit: $FRAMEWORKS_NATIVE_COMMIT"
  echo "patched_tree: $PATCHED_TREE"
  echo "patch_series_sha256: $PATCH_SERIES_SHA256"
  echo "patched_diff_sha256: $PATCHED_DIFF_SHA256"
  echo "compiler: $("$CXX" --version | head -1)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "aidl: Android SDK build-tools 37 aidl (dev-only)"
  echo "target_libdir: $PAYLOAD_LIBDIR (official SDK payload CE2A.260420.051.A3, dev-only)"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum servicemanager binder_service binder_client > SHA256SUMS)
cat "$OUT/SHA256SUMS"

if [ "$STAGE" = 1 ]; then
  echo "== staging into overlay bundle =="
  "$SCRIPT_DIR/prepare-overlay-bundle.sh" >/dev/null
  for b in servicemanager binder_service binder_client; do
    rm -f "$OVERLAY/system/bin/$b"
    cp "$OUT/$b" "$OVERLAY/system/bin/$b"
    chmod 755 "$OVERLAY/system/bin/$b"
  done
  echo "staged: $OVERLAY/system/bin/{servicemanager,binder_service,binder_client}"
fi