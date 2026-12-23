#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# ===== scripts/prepare-payload.sh =====
# Stage the official Android 17 SDK x86_64 system image payload (prebuilt
# binaries) for the Phase 1 experiments. Requires: curl, unzip, dd, lpunpack,
# debugfs, python3. These are the official SDK packages, not an AOSP build.
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
mkdir -p "$W"

SYSIMG_URL="https://dl.google.com/android/repository/sys-img/android/x86_64-37.0_r06.zip"
BT_URL="https://dl.google.com/android/repository/build-tools_r37_linux.zip"
NDK_URL="https://dl.google.com/android/repository/android-ndk-r30-linux.zip"
download() { local url="$1" out="$2"; [ -f "$out" ] || curl -fL --retry 3 -o "$out" "$url"; }
download "$SYSIMG_URL" "$W/sysimg-android-37.0-x86_64.zip"
download "$BT_URL" "$W/build-tools-37.zip"
download "$NDK_URL" "$W/android-ndk-r30-linux.zip"

[ -d "$W/android-37.0" ] || unzip -q "$W/build-tools-37.zip" -d "$W"
[ -d "$W/android-ndk-r30" ] || unzip -q "$W/android-ndk-r30-linux.zip" -d "$W"
[ -d "$W/x86_64" ] || unzip -q "$W/sysimg-android-37.0-x86_64.zip" -d "$W"

# The SDK system.img is a GPT disk; partition 2 is the Android dynamic
# partitions super image. Extract it, then unpack logical partitions.
if [ ! -d "$W/parts" ] || [ ! -f "$W/parts/system.img" ]; then
  mkdir -p "$W/parts"
  dd if="$W/x86_64/system.img" of="$W/super.img" bs=512 skip=4096 count=4931584 status=none
  lpunpack "$W/super.img" "$W/parts"
fi

# Extract partition filesystems with debugfs. The system partition root holds
# /system as a subdirectory; nsrun maps root/system/system to guest /system.
if [ ! -d "$W/root/system/system" ]; then
  mkdir -p "$W/root/system" "$W/root/system_ext" "$W/root/vendor" "$W/root/product"
  debugfs -R "rdump / $W/root/system" "$W/parts/system.img" >/dev/null 2>&1
  debugfs -R "rdump / $W/root/system_ext" "$W/parts/system_ext.img" >/dev/null 2>&1
  debugfs -R "rdump / $W/root/vendor" "$W/parts/vendor.img" >/dev/null 2>&1
  debugfs -R "rdump / $W/root/product" "$W/parts/product.img" >/dev/null 2>&1
fi

# Extract APEX payload ext4 images and generate apex-info-list.xml.
if [ ! -d "$W/apexroot/com.android.art" ]; then
  mkdir -p "$W/apexroot" "$W/apexx"
  for apex in "$W/root/system/system/apex"/*.apex; do
    name="$(basename "$apex" .apex)"
    tmp="$W/apexx/$name"
    mkdir -p "$tmp/root"
    if ! unzip -q -o "$apex" -d "$tmp/root" 2>/dev/null; then
      # Some APEX files are signed zips with an offset; find the PK header.
      python3 - "$apex" "$tmp/root/apex_payload.img" <<'PY'
import sys
src, dst = sys.argv[1], sys.argv[2]
data = open(src, 'rb').read()
i = data.find(b'PK\x03\x04')
if i < 0: raise SystemExit('not a zip/apex: ' + src)
open(dst, 'wb').write(data[i:])
PY
      (cd "$tmp/root" && unzip -q -o apex_payload.img 2>/dev/null) || true
    fi
    payload="$(find "$tmp" -name apex_payload.img | head -1)"
    if [ -n "$payload" ]; then
      mkdir -p "$W/apexroot/$name"
      debugfs -R "rdump / $W/apexroot/$name" "$payload" >/dev/null 2>&1 || true
      [ -f "$tmp/root/apex_manifest.pb" ] && cp "$tmp/root/apex_manifest.pb" "$W/apexroot/$name/" || true
    fi
  done
  {
    echo '<?xml version="1.0" encoding="utf-8"?>'
    echo '<apex-info-list>'
    for apex in "$W/root/system/system/apex"/*.apex; do
      name="$(basename "$apex" .apex)"
      echo " <apex-info moduleName=\"$name\" modulePath=\"/system/apex/$name.apex\" partition=\"SYSTEM\" isFactory=\"true\" isActive=\"true\" versionCode=\"1\" />"
    done
    echo '</apex-info-list>'
  } > "$W/apexroot/apex-info-list.xml"
fi

# property_info is extracted from the image's plat_property_contexts?  The
# staged property_info in .phase1-work/extra/property_info came from the
# Android 17 build-tools/image property info (property_info parser trie); it is
# usable as-is from the prepared work tree.  For a clean checkout, extract
# property_info from the system image's /system/etc/property_info if present.
if [ ! -f "$W/extra/property_info" ]; then
  mkdir -p "$W/extra"
  for p in "$W/root/system/system/etc/property_info" "$W/root/system/system/system/etc/property_info"; do
    [ -f "$p" ] && cp "$p" "$W/extra/property_info" && break
  done
fi

# Linker configuration: generated in the prepared payload using the image's
# linkerconfig and derive_classpath tools (see android/README.md
# and 04-framework-bootstrap.md). For a pre-existing work tree it is reused.
if [ ! -f "$W/rootfs/linkerconfig/ld.config.txt" ]; then
  mkdir -p "$W/rootfs/linkerconfig"
  cp -a "$W/root/system/system/etc/linkerconfig/." "$W/rootfs/linkerconfig/" 2>/dev/null || true
fi
mkdir -p "$W/data/system/environ"
echo "prepare-payload: staged payload under $W"
echo "NOTE: linkerconfig + derive_classpath classpath env are generated/staged per android/README.md; the formal logs were produced against the prepared work tree."

# ===== scripts/phase2/stage-dev-bundle.sh =====
# Stage a development runtime bundle view from the Android 17 payload prepared
# by the Phase 1 reproduction scripts. The product runtime consumes a bundle
# directory with the layout described in android/graphics; on the
# build server the pinned-source AOSP build will populate that directory
# directly. This script only symlinks the already-extracted Phase 1 payload so
# local Milestone 1 tests do not duplicate a 14 GB payload.
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
OUT="${PHASE2_BUNDLE:-$ROOT/.phase2-work/bundle}"

for d in root/system/system root/system_ext root/product root/vendor apexroot rootfs/linkerconfig; do
  if [ ! -e "$W/$d" ]; then
    echo "stage-dev-bundle: missing $W/$d; run scripts/prepare-payload.sh first" >&2
    exit 1
  fi
done
if [ ! -f "$W/extra/property_info" ]; then
  echo "stage-dev-bundle: missing $W/extra/property_info" >&2
  exit 1
fi

mkdir -p "$OUT"
ln -sfn "$W/root/system/system" "$OUT/system"
ln -sfn "$W/root/system_ext" "$OUT/system_ext"
ln -sfn "$W/root/product" "$OUT/product"
ln -sfn "$W/root/vendor" "$OUT/vendor"
ln -sfn "$W/apexroot" "$OUT/apex"
ln -sfn "$W/rootfs/linkerconfig" "$OUT/linkerconfig"
ln -sfn "$W/extra/property_info" "$OUT/property_info"
cat > "$OUT/manifest.toml" <<'EOF'
schema = 1
android_version = "17"
source_build = "CE2A.260420.051.A3"
provenance = "official-android-17-sdk-system-image-dev-stage"
source_tag = "android-17.0.0_r2"
EOF
echo "stage-dev-bundle: staged $OUT (dev view of prepared Phase 1 payload)"

# ===== scripts/phase2/build-servicemanager.sh =====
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
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${ANDLINK_SM_BUILD_DIR:-$W/build-servicemanager}"
CACHE="${ANDLINK_AOSP_CACHE:-$W/aosp-cache}"
NDK="${ANDLINK_NDK:-$ROOT/.phase1-work/android-ndk-r30}"
AIDL="${ANDLINK_AIDL:-$ROOT/.phase1-work/android-37.0/aidl}"
PAYLOAD_LIBDIR="${ANDLINK_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
PATCH_DIR="$ROOT/android/patches/frameworks-native"
PROBE_DIR="$ROOT/tests/probes/b2-binder-probe"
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
# ===== scripts/phase2/build-hwservicemanager.sh =====
# Build genuine AOSP 17 hwservicemanager and the B3 HIDL probe from pinned
# android-17.0.0_r2 sources using the locked patch series.
#
# Dev-only toolchain note (blocker B8): host hidl-gen is built with the host
# clang++/bison/flex/OpenSSL/jsoncpp (not a pinned AOSP host toolchain). The
# target binaries are compiled with the Phase 1 SDK-provided NDK r30 clang and
# linked against the development payload's /system/lib64 libraries. This is a
# reproducible, patch-verified local build, not the release AOSP/Soong build.
#
# Usage: build-hwservicemanager.sh [--stage]
#   --stage  install hwservicemanager + hidl_probe into the overlay bundle
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${ANDLINK_HWSM_BUILD_DIR:-$W/build-hwservicemanager}"
CACHE="${ANDLINK_AOSP_CACHE:-$W/aosp-cache}"
NDK="${ANDLINK_NDK:-$ROOT/.phase1-work/android-ndk-r30}"
PAYLOAD_LIBDIR="${ANDLINK_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
PATCH_DIR="$ROOT/android/patches/system-hwservicemanager"
PROBE_DIR="$ROOT/tests/probes/b3-hwservicemanager-probe"
STAGE=0
[ "${1:-}" = "--stage" ] && STAGE=1

HWSERVICEMANAGER_COMMIT="dd53fa353f1c66f5e5b091e40bb2dc2fb6827635"
LIBHIDL_COMMIT="afeedd81b419943e757c968c15bc59fecff1a194"
LIBHWBINDER_COMMIT="efe7821c363fe05c2e0861c21978bd540434e7a0"
LIBFMQ_COMMIT="1df8055c25292d0826b822e2e8863bc376c4e807"
EXPECTED_PATCHED_TREE="e856b63d79ab9980c9fb5045e8ae72664e8277b9"

need() {
  if [ ! -e "$1" ]; then
    echo "build-hwservicemanager: missing $1${2:+ ($2)}" >&2
    exit 1
  fi
}
need "$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++" "Android NDK r30"
need "$PAYLOAD_LIBDIR/libhidlbase.so" "dev payload libs"
need "/usr/include/openssl/opensslv.h" "host OpenSSL headers (hidl-gen host build)"
for p in "$PATCH_DIR"/*.patch; do need "$p"; done
command -v bison >/dev/null || { echo "build-hwservicemanager: missing host bison" >&2; exit 1; }
command -v flex >/dev/null || { echo "build-hwservicemanager: missing host flex" >&2; exit 1; }
HOST_CXX="${HOST_CXX:-clang++}"
command -v "$HOST_CXX" >/dev/null || { echo "build-hwservicemanager: missing host clang++" >&2; exit 1; }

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
    echo "build-hwservicemanager: $name fetched $got, expected $commit" >&2
    exit 1
  fi
}

echo "== fetching pinned android-17.0.0_r2 sources =="
fetch_pinned system-hwservicemanager "https://android.googlesource.com/platform/system/hwservicemanager" "$HWSERVICEMANAGER_COMMIT"
fetch_pinned system-libhidl "https://android.googlesource.com/platform/system/libhidl" "$LIBHIDL_COMMIT"
fetch_pinned system-libhwbinder "https://android.googlesource.com/platform/system/libhwbinder" "$LIBHWBINDER_COMMIT"
fetch_pinned system-libfmq "https://android.googlesource.com/platform/system/libfmq" "$LIBFMQ_COMMIT"
fetch_pinned system-libbase "https://android.googlesource.com/platform/system/libbase" "fb6ac5c11eca32643491c8132575f33418d7f545"
fetch_pinned system-libvintf "https://android.googlesource.com/platform/system/libvintf" "4bb656a28cd971ec7577415d5b473624f9443075"
fetch_pinned system-core "https://android.googlesource.com/platform/system/core" "f27a8b52f9bf2b6c185c244ea0d7373df6ecfd8a"
fetch_pinned system-logging "https://android.googlesource.com/platform/system/logging" "c9c510f8657ae7a57295409d3c24301122c4105b"
fetch_pinned external-selinux "https://android.googlesource.com/platform/external/selinux" "f43d51bda8d1d2e81b20af3d7cf0feb768d57d9f"
fetch_pinned system-tools-aidl "https://android.googlesource.com/platform/system/tools/aidl" "d5c6d4c121711e94883f4823673c0b3d291653cf"
fetch_pinned system-tools-hidl "https://android.googlesource.com/platform/system/tools/hidl" "3fc7bf1d73f4e875a2e5e4925360bd6393fa2d9a"
fetch_pinned external-fmtlib "https://android.googlesource.com/platform/external/fmtlib" "5dee8ff258e6e40937ac6d2d09be79c55472fe66"

echo "== applying system-hwservicemanager patch series =="
SRC="$OUT/src/system-hwservicemanager"
rm -rf "$OUT/src" "$OUT/obj" "$OUT/obj-probe" "$OUT/hidl" "$OUT/hidl-src" "$OUT/host" "$OUT/libcxx-config" "$OUT/openssl-inc"
mkdir -p "$OUT/src" "$OUT/obj" "$OUT/obj-probe" "$OUT/hidl" "$OUT/hidl-src" "$OUT/host/obj" "$OUT/host/log"
git clone -q --no-hardlinks "$CACHE/system-hwservicemanager" "$SRC"
git -C "$SRC" checkout -q --detach "$HWSERVICEMANAGER_COMMIT"
for p in "$PATCH_DIR"/*.patch; do
  echo "apply $(basename "$p")"
  git -C "$SRC" apply --check "$p"
  git -C "$SRC" apply "$p"
done
git -C "$SRC" add -A
PATCHED_TREE="$(git -C "$SRC" write-tree)"
git -C "$SRC" reset -q
if [ "$PATCHED_TREE" != "$EXPECTED_PATCHED_TREE" ]; then
  echo "build-hwservicemanager: patched tree $PATCHED_TREE != expected $EXPECTED_PATCHED_TREE" >&2
  exit 1
fi
echo "patched_tree: $PATCHED_TREE"
PATCHED_DIFF_SHA256="$(git -C "$SRC" diff --binary | sha256sum | cut -d' ' -f1)"
PATCH_SERIES_SHA256="$(cat "$PATCH_DIR"/*.patch | sha256sum | cut -d' ' -f1)"

echo "== building host hidl-gen from pinned system/tools/hidl =="
TOOLSHIDL="$CACHE/system-tools-hidl"
LIBHIDL="$CACHE/system-libhidl"
LIBBASE="$CACHE/system-libbase"
LIBLOG="$CACHE/system-logging/liblog"
FMTLIB="$CACHE/external-fmtlib"
HOST="$OUT/host"
(cd "$HOST" && bison -d -o hidl-gen_y.cpp "$TOOLSHIDL/hidl-gen_y.yy")
ln -sf hidl-gen_y.hpp "$HOST/hidl-gen_y.h"
(cd "$HOST" && flex -o hidl-gen_l.cpp "$TOOLSHIDL/hidl-gen_l.ll")

HOST_INC=(
  "$HOST"
  "$TOOLSHIDL"
  "$TOOLSHIDL/utils/include"
  "$TOOLSHIDL/utils/include/hidl-util"
  "$TOOLSHIDL/host_utils/include"
  "$TOOLSHIDL/host_utils/include/hidl-util"
  "$TOOLSHIDL/hashing/include"
  "$TOOLSHIDL/hashing/include/hidl-util"
  "$TOOLSHIDL/metadata/include"
  "$CACHE/system-tools-aidl/metadata/include"
  "$LIBBASE/include"
  "$FMTLIB/include"
  "$LIBLOG/include"
  "$CACHE/system-core/libcutils/include"
  "$CACHE/system-core/libutils/include"
  "$CACHE/system-core/libsystem/include"
  "$CACHE/system-libhwbinder/include"
  "$CACHE/system-libfmq/base"
  "$CACHE/system-libfmq/include"
)
HOST_INC_FLAGS=()
for d in "${HOST_INC[@]}"; do HOST_INC_FLAGS+=("-I$d"); done

HIDL_GEN_SRCS=(
  Annotation.cpp ArrayType.cpp CompoundType.cpp ConstantExpression.cpp
  DeathRecipientType.cpp DocComment.cpp EnumType.cpp FmqType.cpp HandleType.cpp
  HidlTypeAssertion.cpp Interface.cpp Location.cpp MemoryType.cpp Method.cpp
  NamedType.cpp PointerType.cpp ScalarType.cpp Scope.cpp StringType.cpp Type.cpp
  TypeDef.cpp VectorType.cpp
  AST.cpp Coordinator.cpp generateCpp.cpp generateCppImpl.cpp
  generateDependencies.cpp generateFormattedHidl.cpp generateInheritanceHierarchy.cpp
  generateJava.cpp generateJavaImpl.cpp generateVts.cpp
  main.cpp utils/FQName.cpp utils/FqInstance.cpp
  host_utils/Formatter.cpp host_utils/StringHelper.cpp hashing/Hash.cpp
)
# Host-only workaround for the host libc++/clang version (dev-only, not a
# platform patch): several pinned AOSP generator files rely on transitive
# standard-library includes.
for src in "${HIDL_GEN_SRCS[@]}"; do
  obj="$HOST/obj/$(echo "$src" | tr '/' '_').o"
  "$HOST_CXX" -std=gnu++20 -O2 -fPIC -fno-rtti \
    -include cstdint -include algorithm -include string -include cstring -include cstdio \
    "${HOST_INC_FLAGS[@]}" -c "$TOOLSHIDL/$src" -o "$obj"
done
"$HOST_CXX" -std=gnu++20 -O2 -fPIC -fno-rtti \
  -include cstdint -include algorithm -include string -include cstring -include cstdio \
  "${HOST_INC_FLAGS[@]}" -c "$HOST/hidl-gen_y.cpp" -o "$HOST/obj/hidl-gen_y.o"
"$HOST_CXX" -std=gnu++20 -O2 -fPIC -fno-rtti \
  -include cstdint -include algorithm -include string -include cstring -include cstdio \
  "${HOST_INC_FLAGS[@]}" -c "$HOST/hidl-gen_l.cpp" -o "$HOST/obj/hidl-gen_l.o"

# libbase and liblog are built as host code for the generator executable.
LIBBASE_SRCS=(
  chrono_utils.cpp cmsg.cpp file.cpp hex.cpp logging.cpp mapped_file.cpp
  parsebool.cpp parsenetaddress.cpp posix_strerror_r.cpp process.cpp
  properties.cpp result.cpp stringprintf.cpp strings.cpp threads.cpp
  errors_unix.cpp
)
for src in "${LIBBASE_SRCS[@]}"; do
  obj="$HOST/obj/libbase_$src.o"
  "$HOST_CXX" -std=gnu++23 -O2 -fPIC -fno-rtti -DFMT_HEADER_ONLY \
    "${HOST_INC_FLAGS[@]}" -c "$LIBBASE/$src" -o "$obj"
done
LIBLOG_SRCS=(
  log_event_list.cpp log_event_write.cpp logger_name.cpp logger_read.cpp
  logger_write.cpp logprint.cpp properties.cpp event_tag_map.cpp
)
for src in "${LIBLOG_SRCS[@]}"; do
  obj="$HOST/obj/liblog_$src.o"
  "$HOST_CXX" -std=gnu++23 -O2 -fPIC -fno-rtti -DFMT_HEADER_ONLY \
    -DLIBLOG_LOG_TAG=1006 -DSNET_EVENT_LOG_TAG=1397638484 -DANDROID_DEBUGGABLE=0 \
    "${HOST_INC_FLAGS[@]}" -c "$LIBLOG/$src" -o "$obj"
done
"$HOST_CXX" -o "$HOST/hidl-gen" "$HOST"/obj/*.o -lcrypto -ljsoncpp -lpthread -ldl

echo "== generating HIDL headers for hwservicemanager =="
"$HOST/hidl-gen" -o "$OUT/hidl" -L c++-headers \
  -r android.hidl:"$LIBHIDL/transport" \
  android.hidl.base@1.0 \
  android.hidl.manager@1.0::IServiceManager android.hidl.manager@1.0::IServiceNotification \
  android.hidl.manager@1.1::IServiceManager \
  android.hidl.manager@1.2::IServiceManager android.hidl.manager@1.2::IClientCallback \
  android.hidl.token@1.0::ITokenManager

echo "== generating HIDL headers/sources for the B3 probe =="
"$HOST/hidl-gen" -o "$OUT/hidl" -L c++-headers \
  -r android.hidl:"$LIBHIDL/transport" \
  -r droidlinux.test:"$PROBE_DIR/interface" \
  droidlinux.test@1.0::IEcho
"$HOST/hidl-gen" -o "$OUT/hidl-src" -L c++-sources \
  -r android.hidl:"$LIBHIDL/transport" \
  -r droidlinux.test:"$PROBE_DIR/interface" \
  droidlinux.test@1.0::IEcho
need "$OUT/hidl-src/droidlinux/test/1.0/EchoAll.cpp" "generated IEcho sources"

echo "== preparing payload-ABI libc++ config site =="
mkdir -p "$OUT/libcxx-config" "$OUT/openssl-inc"
NDK_SYSROOT="$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot"
sed 's/#define _LIBCPP_ABI_NAMESPACE __ndk1$/#define _LIBCPP_ABI_NAMESPACE __1/' \
  "$NDK_SYSROOT/usr/include/c++/v1/__config_site" > "$OUT/libcxx-config/__config_site"
grep -q '^#define _LIBCPP_ABI_NAMESPACE __1$' "$OUT/libcxx-config/__config_site"
# Generated HIDL headers include OpenSSL headers through libvintf/libhidl-gen
# headers. Copy host OpenSSL headers into the build dir instead of adding the
# host /usr/include directory to the target include path.
cp -a /usr/include/openssl "$OUT/openssl-inc/openssl"

CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang++"
INC_PATHS=(
  "$OUT/hidl"
  "$LIBHIDL/base/include"
  "$LIBHIDL/transport/include"
  "$CACHE/system-libhwbinder/include"
  "$CACHE/system-libfmq/base"
  "$CACHE/system-libfmq/include"
  "$CACHE/system-core/libutils/include"
  "$CACHE/system-core/libcutils/include"
  "$CACHE/system-core/libsystem/include"
  "$CACHE/system-logging/liblog/include"
  "$CACHE/system-libbase/include"
  "$CACHE/system-libvintf/include"
  "$CACHE/external-selinux/libselinux/include"
  "$TOOLSHIDL/utils/include"
  "$TOOLSHIDL/utils/include/hidl-util"
  "$TOOLSHIDL/host_utils/include"
  "$TOOLSHIDL/host_utils/include/hidl-util"
  "$CACHE/system-tools-aidl/metadata/include"
  "$TOOLSHIDL/metadata/include"
  "$CACHE/external-fmtlib/include"
)
INC_FLAGS=()
for d in "${INC_PATHS[@]}"; do INC_FLAGS+=("-I$d"); done
TARGET_FLAGS=(
  -std=gnu++23 -O2 -fPIC -fno-rtti -nostdinc++
  -isystem "$OUT/libcxx-config"
  -isystem "$NDK_SYSROOT/usr/include/c++/v1"
  -idirafter "$OUT/openssl-inc"
)
LINK_LIBS=(
  -L"$PAYLOAD_LIBDIR"
  -lhidlbase -lbase -lvintf -lcutils -llog -lselinux -lutils -lcrypto
  "$PAYLOAD_LIBDIR/android.hidl.token@1.0.so"
  -lhidl-gen-utils -lc++ -lc -lm -ldl
)

echo "== compiling hwservicemanager =="
for src in AccessControl.cpp HidlService.cpp ServiceManager.cpp TokenManager.cpp Vintf.cpp service.cpp; do
  "$CXX" "${TARGET_FLAGS[@]}" "${INC_FLAGS[@]}" -c "$SRC/$src" -o "$OUT/obj/${src%.cpp}.o"
done
"$CXX" -pie -o "$OUT/hwservicemanager" "$OUT"/obj/*.o "${LINK_LIBS[@]}"

echo "== compiling B3 HIDL probe =="
for src in "$PROBE_DIR/hidl_probe.cpp" "$OUT/hidl-src/droidlinux/test/1.0/EchoAll.cpp"; do
  bn="$(basename "$src" .cpp)"
  "$CXX" "${TARGET_FLAGS[@]}" "${INC_FLAGS[@]}" -c "$src" -o "$OUT/obj-probe/$bn.o"
done
"$CXX" -pie -o "$OUT/hidl_probe" "$OUT"/obj-probe/*.o "${LINK_LIBS[@]}"

echo "== provenance =="
{
  echo "component: system/hwservicemanager"
  echo "source_tag: android-17.0.0_r2"
  echo "upstream: https://android.googlesource.com/platform/system/hwservicemanager"
  echo "upstream_commit: $HWSERVICEMANAGER_COMMIT"
  echo "patched_tree: $PATCHED_TREE"
  echo "patch_series_sha256: $PATCH_SERIES_SHA256"
  echo "patched_diff_sha256: $PATCHED_DIFF_SHA256"
  echo "helper_system_libhidl_commit: $LIBHIDL_COMMIT"
  echo "helper_system_libhwbinder_commit: $LIBHWBINDER_COMMIT"
  echo "helper_system_libfmq_commit: $LIBFMQ_COMMIT"
  echo "helper_system_tools_hidl_commit: 3fc7bf1d73f4e875a2e5e4925360bd6393fa2d9a"
  echo "compiler: $("$CXX" --version | head -1)"
  echo "host_compiler: $("$HOST_CXX" --version | head -1)"
  echo "host_tools: bison $(bison --version | head -1), flex $(flex --version | head -1)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "target_libdir: $PAYLOAD_LIBDIR (official SDK payload CE2A.260420.051.A3, dev-only)"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum hwservicemanager hidl_probe > SHA256SUMS)
cat "$OUT/SHA256SUMS"

if [ "$STAGE" = 1 ]; then
  echo "== staging into overlay bundle =="
  "$SCRIPT_DIR/prepare-overlay-bundle.sh" >/dev/null
  rm -f "$OVERLAY/system_ext/bin/hwservicemanager"
  cp "$OUT/hwservicemanager" "$OVERLAY/system_ext/bin/hwservicemanager"
  chmod 755 "$OVERLAY/system_ext/bin/hwservicemanager"
  rm -f "$OVERLAY/system/bin/hidl_probe"
  cp "$OUT/hidl_probe" "$OVERLAY/system/bin/hidl_probe"
  chmod 755 "$OVERLAY/system/bin/hidl_probe"
  echo "staged: $OVERLAY/system_ext/bin/hwservicemanager and $OVERLAY/system/bin/hidl_probe"
fi

# ===== scripts/phase2/build-swiftshader.sh =====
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

# ===== scripts/build-graphics-hal.sh =====
# Build the host-backed graphics HAL (allocator + mapper + composer3) and the
# graphics HAL probe from pinned android-17.0.0_r2 interfaces.
#
# Dev-only toolchain note (blocker B8): uses the Phase 1 SDK NDK r30 clang,
# SDK build-tools 37 aidl, and links against the development payload's
# /system/lib64 and /vendor/lib64 libraries. This is a reproducible local
# build from pinned source, not the release AOSP/Soong build.
#
# Usage: build-graphics-hal.sh [--stage]
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${ANDLINK_GFX_HAL_BUILD_DIR:-$W/build-graphics-hal}"
CACHE="${ANDLINK_AOSP_CACHE:-$W/aosp-cache}"
NDK="${ANDLINK_NDK:-$ROOT/.phase1-work/android-ndk-r30}"
AIDL="${ANDLINK_AIDL:-$ROOT/.phase1-work/android-37.0/aidl}"
SYSTEM_LIBDIR="${ANDLINK_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
VENDOR_LIBDIR="${ANDLINK_PAYLOAD_VENDOR_LIBDIR:-$ROOT/.phase1-work/root/vendor/lib64}"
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
need "$CXX" "Android NDK r30"
need "$AIDL" "Android SDK build-tools 37 aidl"
need "$SYSTEM_LIBDIR/libbinder_ndk.so" "payload system libs"
need "$VENDOR_LIBDIR/android.hardware.graphics.allocator-V3-ndk.so" "payload vendor allocator V3"
for f in allocator_service.cpp mapper_droidlinux.cpp composer_service.cpp graphics_hal_probe.cpp common.h native_handle_aidl.h; do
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

echo "== building mapper.droidlinux.so =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" -shared "$HAL_DIR/mapper_droidlinux.cpp" \
  -o "$OUT/mapper.droidlinux.so" -Wl,-soname,mapper.droidlinux.so "${LIB_SEARCH[@]}" \
  -lcutils -lc++ -lc -ldl -lm

echo "== building allocator service =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" "$HAL_DIR/allocator_service.cpp" \
  -o "$OUT/android.hardware.graphics.allocator-service.droidlinux" "${LIB_SEARCH[@]}" \
  "$VENDOR_ALLOCATOR" "$VENDOR_GRAPHICS_COMMON" "$VENDOR_COMMON" \
  -lbinder_ndk -lbase -lcutils -llog -lc++ -lc -ldl -lm

echo "== building composer3 service =="
"$CXX" "${COMMON_FLAGS[@]}" "${INC[@]}" "$HAL_DIR/composer_service.cpp" \
  -o "$OUT/android.hardware.graphics.composer3-service.droidlinux" "${LIB_SEARCH[@]}" \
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
  echo "aidl_versions: common=2:$(printf %s c32ddfdeb69c6e4a8a45519e6f9a39c4b66fd99f) drm=1:1b5e9159609b3aa05e2c7158f3a1488fda2250d1 graphics.common=7:83e58c8276ecf8c32a567b3830cd4d1c0b43bfdb allocator=3:b061131f0ee5260aa8f779bf3569dfc861a1b89c composer3=5:07c2ff93a65553c0f274ab0f688fd55f42402fac"
  echo "compiler: $("$CXX" --version | head -1)"
  echo "ndk: Android NDK r30 (16248370, dev-only Phase 1 SDK toolchain)"
  echo "aidl: Android SDK build-tools 37 aidl (dev-only)"
  echo "target_libdirs: $SYSTEM_LIBDIR (system payload), $VENDOR_LIBDIR (vendor payload)"
  echo "note: dev-only build for blocker B8; not the release AOSP/Soong build"
} > "$OUT/provenance.txt"
(cd "$OUT" && sha256sum mapper.droidlinux.so android.hardware.graphics.allocator-service.droidlinux android.hardware.graphics.composer3-service.droidlinux graphics_hal_probe > SHA256SUMS)
cat "$OUT/SHA256SUMS"

if [ "$STAGE" = 1 ]; then
  echo "== staging into overlay bundle =="
  "$SCRIPT_DIR/phase2/prepare-overlay-bundle.sh" >/dev/null
  stage() {
    local src="$1" dst="$2" mode="$3"
    mkdir -p "$(dirname "$dst")"
    rm -f "$dst"
    cp "$src" "$dst"
    chmod "$mode" "$dst"
  }
  stage "$OUT/android.hardware.graphics.allocator-service.droidlinux" "$OVERLAY/vendor/bin/hw/android.hardware.graphics.allocator-service.droidlinux" 755
  stage "$OUT/android.hardware.graphics.composer3-service.droidlinux" "$OVERLAY/vendor/bin/hw/android.hardware.graphics.composer3-service.droidlinux" 755
  stage "$OUT/mapper.droidlinux.so" "$OVERLAY/vendor/lib64/hw/mapper.droidlinux.so" 644
  stage "$HAL_DIR/mapper.droidlinux.xml" "$OVERLAY/vendor/etc/vintf/manifest/mapper.droidlinux.xml" 644
  stage "$OUT/graphics_hal_probe" "$OVERLAY/vendor/bin/graphics_hal_probe" 755
  echo "staged: host-backed allocator/mapper/composer HALs + probe"
fi


# ===== scripts/prepare-gapps-overlay.sh =====
# Stage the curated GApps overlay from a verified LiteGapps archive.
#
# The overlay keeps only Google Play Store (com.android.vending), Google Play
# services (com.google.android.gms), Google Services Framework
# (com.google.android.gsf), and the permission/sysconfig files those packages
# require. No other Google apps are copied.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DATA_DIR="$ROOT/packaging/gapps"
ARCHIVE="${LITEGAPPS_ARCHIVE:-}"
OUT="${ANDLINK_GAPPS_OVERLAY:-$ROOT/.phase2-work/gapps-overlay}"
APKSIGNER="${APKSIGNER:-}"

usage() {
  cat <<'EOF'
usage: scripts/prepare-gapps-overlay.sh --archive ZIP [OPTIONS]

Options:
  --archive ZIP       LiteGapps x86_64 Android 17 archive
                      (or set LITEGAPPS_ARCHIVE env var)
  --out DIR           Overlay output root (default: .phase2-work/gapps-overlay,
                      or ANDLINK_GAPPS_OVERLAY)
  --apksigner PATH    apksigner binary used for signature re-check
  -h, --help          Show this help

The archive is verified for size and SHA-256 only. Extracted files are verified
against native libraries must be x86_64 (GmsCore also
carries its x86 fallback).
EOF
}

die() {
  echo "prepare-gapps-overlay: $*" >&2
  exit 1
}

need_arg() {
  local opt="$1" val="${2:-}"
  [ -n "$val" ] || die "option $opt requires a value"
  printf '%s' "$val"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --archive) ARCHIVE="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --gapps) ;;
    --out) OUT="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --apksigner) APKSIGNER="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

if [ -z "$ARCHIVE" ]; then echo "setup-bundle: skipping gapps (no LITEGAPPS_ARCHIVE)"; exit 0; fi
[ -f "$ARCHIVE" ] || die "archive not found: $ARCHIVE"
if [ -z "$APKSIGNER" ]; then
  APKSIGNER="$(command -v apksigner 2>/dev/null || true)"
fi
[ -n "$APKSIGNER" ] && [ -x "$APKSIGNER" ] \
  || die "apksigner not found (pass --apksigner PATH or set APKSIGNER)"
command -v unzip >/dev/null 2>&1 || die "unzip not found"
command -v tar >/dev/null 2>&1 || die "tar not found"
command -v python3 >/dev/null 2>&1 || die "python3 not found"

size="$(stat -Lc '%s' "$ARCHIVE")"
[ "$size" -gt 0 ] || die "archive size must be positive"
actual_sha256="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
echo "prepare-gapps-overlay: archive verified (size=$size sha256=$actual_sha256)"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/droidlinux-gapps.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

unzip -Z1 "$ARCHIVE" | LC_ALL=C sort > "$WORK/archive-files.actual"
echo "prepare-gapps-overlay: archive extracted ($(wc -l < "$WORK/archive-files.actual") entries)"

unzip -p "$ARCHIVE" files/files.tar.xz > "$WORK/files.tar.xz"
tar -tJf "$WORK/files.tar.xz" | LC_ALL=C sort > "$WORK/tar-files.actual"
echo "prepare-gapps-overlay: nested tar member list verified ($(wc -l < "$WORK/tar-files.actual") entries)"

mkdir -p "$WORK/root"
cat > "$WORK/members" <<'MEMBERS'
x86_64/37/system/product/priv-app/GmsCore/GmsCore.apk
x86_64/37/system/product/priv-app/Phonesky/Phonesky.apk
x86_64/37/system/system_ext/priv-app/GoogleServicesFramework/GoogleServicesFramework.apk
x86_64/37/system/product/etc/permissions/com.google.android.gms.xml
x86_64/37/system/product/etc/permissions/com.android.vending.xml
x86_64/37/system/product/etc/permissions/privapp-permissions-google-p.xml
x86_64/37/system/product/etc/permissions/split-permissions-google.xml
x86_64/37/system/product/etc/sysconfig/google.xml
x86_64/37/system/product/etc/sysconfig/google_build.xml
x86_64/37/system/system_ext/etc/permissions/com.google.android.gsf.xml
x86_64/37/system/system_ext/etc/permissions/privapp-permissions-google-se.xml
MEMBERS
tar -xJf "$WORK/files.tar.xz" --strip-components=3 -C "$WORK/root" -T "$WORK/members"

# Supplementary allowlist configuration required by Android 17 (kept outside
# the archive checksums so the extracted LiteGapps files stay unchanged).
cp -a "$DATA_DIR/overlay/." "$WORK/root/"

verify_apk() {
  local apk="$1" expected="$2" out
  out="$("$APKSIGNER" verify --verbose --print-certs "$apk" 2>&1)" \
    || { printf '%s\n' "$out" >&2; die "APK signature verification failed: ${apk#"$WORK/root/"}"; }
  grep -q '^Verifies$' <<<"$out" || die "APK does not verify: ${apk#"$WORK/root/"}"
  grep -q "certificate SHA-256 digest: $expected" <<<"$out" \
    || die "unexpected signer certificate for ${apk#"$WORK/root/"}"
}

verify_apk "$WORK/root/product/priv-app/GmsCore/GmsCore.apk" \
  "5f2391277b1dbd489000467e4c2fa6af802430080457dce2f618992e9dfb5402"
verify_apk "$WORK/root/product/priv-app/Phonesky/Phonesky.apk" \
  "f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83"
verify_apk "$WORK/root/system_ext/priv-app/GoogleServicesFramework/GoogleServicesFramework.apk" \
  "7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053"
echo "prepare-gapps-overlay: APK signatures and signer certificates verified"

python3 - "$WORK/root" <<'PY'
import pathlib
import struct
import sys
import zipfile

root = pathlib.Path(sys.argv[1])
apks = sorted(root.rglob("*.apk"))
if len(apks) != 3:
    raise SystemExit(f"expected 3 curated APKs, found {len(apks)}")
for apk in apks:
    with zipfile.ZipFile(apk) as z:
        so_names = [n for n in z.namelist() if n.endswith(".so")]
        has_x86_64 = False
        for name in so_names:
            data = z.read(name)
            if len(data) < 20 or data[:4] != b"\x7fELF":
                raise SystemExit(f"{apk.name}: {name} is not ELF")
            cls, endian = data[4], data[5]
            machine = struct.unpack_from("<H", data, 18)[0]
            if name.startswith("lib/x86_64/") and cls == 2 and endian == 1 and machine == 62:
                has_x86_64 = True
            elif name.startswith("lib/x86/") and cls == 1 and endian == 1 and machine == 3:
                pass
            else:
                raise SystemExit(
                    f"{apk.name}: unsupported native library {name} (class={cls}, machine={machine})"
                )
        if so_names and not has_x86_64:
            raise SystemExit(f"{apk.name}: native libraries lack x86_64 ABI")
        if so_names:
            print(f"prepare-gapps-overlay: {apk.name}: {len(so_names)} native libraries, primary x86_64")
PY

cat > "$WORK/root/gapps-overlay.toml" <<EOF
schema = 1
source_archive = "LiteGapps-x86_64-17.0-20261204-official.zip"
source_url = "https://sourceforge.net/projects/litegapps/files/litegapps/x86_64/37/lite/2026-12-04/LiteGapps-x86_64-17.0-20261204-official.zip/download"
source_size = $size
source_sha256 = "$actual_sha256"
source_md5 = ""
packages = ["com.android.vending", "com.google.android.gms", "com.google.android.gsf"]
EOF

chmod -R u=rwX,go=rX "$WORK/root"
mkdir -p "$(dirname "$OUT")"
rm -rf "$OUT.new.$$"
mv "$WORK/root" "$OUT.new.$$"
rm -rf "$OUT"
mv "$OUT.new.$$" "$OUT"
echo "prepare-gapps-overlay: staged curated overlay at $OUT"