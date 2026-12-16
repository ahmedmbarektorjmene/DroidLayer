#!/usr/bin/env bash
# Stage the official Android 17 SDK x86_64 system image payload (prebuilt
# binaries) for the Phase 1 experiments. Requires: curl, unzip, dd, lpunpack,
# debugfs, python3. These are the official SDK packages, not an AOSP build.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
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
# linkerconfig and derive_classpath tools (see docs/phase-1/experiments/03-binder.md
# and 04-framework-bootstrap.md). For a pre-existing work tree it is reused.
if [ ! -f "$W/rootfs/linkerconfig/ld.config.txt" ]; then
  mkdir -p "$W/rootfs/linkerconfig"
  cp -a "$W/root/system/system/etc/linkerconfig/." "$W/rootfs/linkerconfig/" 2>/dev/null || true
fi
mkdir -p "$W/data/system/environ"
echo "prepare-payload: staged payload under $W"
echo "NOTE: linkerconfig + derive_classpath classpath env are generated/staged per docs/phase-1/experiments/03-binder.md; the formal logs were produced against the prepared work tree."
