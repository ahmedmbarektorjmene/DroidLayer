#!/usr/bin/env bash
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
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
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
