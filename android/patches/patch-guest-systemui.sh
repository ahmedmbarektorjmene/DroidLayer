#!/usr/bin/env bash
# Remove the mobile SystemUI stack from a prepared Android bundle and patch
# WindowManager boot completion so it no longer waits for the absent
# ImageWallpaper window. The desktop runtime has no status bar, notification
# shade, Quick Settings, navigation bar, recents, volume panel, screenshot UI,
# keyguard or power menu; permission and system confirmation dialogs remain in
# the genuine PermissionController/framework components.
#
# The DEX edit is checked against the exact expected instruction bytes and the
# DEX SHA-1/Adler32 header is recomputed. The script is idempotent.
set -Eeuo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd -P)"
BUNDLE="${DROIDLAYER_OVERLAY_BUNDLE:-${PHASE2_OVERLAY_BUNDLE:-$REPO_ROOT/.phase2-work/overlay-bundle}}"

usage() {
  cat <<'EOF'
usage: android/patches/patch-guest-systemui.sh [OPTIONS] [BUNDLE_DIR]

Arguments:
  BUNDLE_DIR         Bundle root to patch in place
                     (default: .phase2-work/overlay-bundle)

Options:
  --bundle DIR       Bundle root to patch in place
  -h, --help         Show this help

Environment overrides: DROIDLAYER_OVERLAY_BUNDLE, PHASE2_OVERLAY_BUNDLE.
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle)
      [ "$#" -ge 2 ] || { echo "patch-guest-systemui: --bundle requires a value" >&2; exit 2; }
      BUNDLE="$2"
      shift 2
      ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "patch-guest-systemui: unknown option $1 (try --help)" >&2; exit 2 ;;
    *) BUNDLE="$1"; shift ;;
  esac
done

[ -d "$BUNDLE" ] || { echo "patch-guest-systemui: bundle not found: $BUNDLE" >&2; exit 1; }

python3 - "$BUNDLE" <<'PY'
import os
import shutil
import sys
from pathlib import Path

bundle = Path(sys.argv[1]).resolve()

# Explicit mobile-UI artifacts. Core permission dialogs and system confirmation
# dialogs live in PermissionController and the framework, not in these paths.
REMOVE_PATHS = (
    "system_ext/priv-app/SystemUI",
    "system_ext/app/AccessibilityMenu",
    "product/overlay/SystemUIEmulation*",
    "product/overlay/NavigationBarMode*",
    "product/overlay/TransparentNavigationBar",
    "vendor/overlay/SystemUI__sdk_phone64_x86_64__auto_generated_rro_vendor.apk",
    "system_ext/etc/permissions/com.android.systemui.xml",
    "system/etc/compatconfig/SystemUI-application-compat-config.xml",
)

removed = []
for rel in REMOVE_PATHS:
    matches = sorted(bundle.glob(rel)) if "*" in rel else [bundle / rel]
    matches = [p for p in matches if p.exists() or p.is_symlink()]
    for path in matches:
        if path.is_symlink() or path.is_file():
            path.unlink()
        elif path.is_dir():
            shutil.rmtree(path)
        else:
            raise SystemExit(
                f"patch-guest-systemui: unsupported entry: {path.relative_to(bundle)}"
            )
        removed.append(str(path.relative_to(bundle)))

print(
    "patch-guest-systemui: removed "
    f"{len(removed)} mobile-UI paths"
)
PY

python3 - "$BUNDLE" <<'PY'
import hashlib
import os
import stat
import struct
import sys
import zipfile
import zlib
from pathlib import Path

out = Path(sys.argv[1])
jar_rel = "system/framework/services.jar"
jar_path = out / jar_rel
if not jar_path.is_file():
    raise SystemExit(f"patch-guest-systemui: missing {jar_rel} in {out}")

# In DisplayContent.shouldWaitForSystemDecorWindowsOnBoot(), the final block
# returns true while wallpaper is enabled and no TYPE_WALLPAPER window exists:
#     if (wallpaperEnabled && !haveWallpaper) return true;
# That is encoded as:
#     if-eqz v5, :cond_ac        (v5 = wallpaperEnabled)
#     if-nez v8, :cond_ac        (v8 = haveWallpaper)
#     return v4
# v2 is the constant 0 that is live across the method. Testing v2 instead of
# v5 skips the absent-ImageWallpaper wait while preserving all other boot
# checks (home app, keyguard drawn, theme ready).
OLD = bytes.fromhex("38050500390803000f0455004a29")
NEW = bytes.fromhex("38020500390803000f0455004a29")

def patch_dex(dex: bytes) -> bytes:
    if len(dex) < 32 or dex[:4] != b"dex\n":
        raise SystemExit("patch-guest-systemui: unexpected DEX header")
    old_count = dex.count(OLD)
    new_count = dex.count(NEW)
    if old_count == 0 and new_count == 1:
        return dex
    if old_count != 1 or new_count != 0:
        raise SystemExit(
            "patch-guest-systemui: unexpected DisplayContent boot-wallpaper "
            f"bytecode (old={old_count}, new={new_count})"
        )
    pos = dex.index(OLD)
    result = dex[:pos] + NEW + dex[pos + len(OLD) :]
    signature = hashlib.sha1(result[32:]).digest()
    updated = result[:12] + signature + result[32:]
    checksum = zlib.adler32(updated[12:]) & 0xFFFFFFFF
    return updated[:8] + struct.pack("<I", checksum) + updated[12:]


def zip_entry_needs_alignment(path, infos):
    data = path.read_bytes()
    for info in infos:
        if info.compress_type != zipfile.ZIP_STORED:
            continue
        off = info.header_offset
        if off + 30 > len(data) or data[off : off + 4] != b"PK\x03\x04":
            return True
        name_len = struct.unpack_from("<H", data, off + 26)[0]
        extra_len = struct.unpack_from("<H", data, off + 28)[0]
        data_off = off + 30 + name_len + extra_len
        align = 4096 if info.filename.endswith(".so") else 4
        if data_off % align != 0:
            return True
    return False

def write_aligned_zip(path, infos, entries):
    mode = stat.S_IMODE(path.stat().st_mode)
    tmp = path.with_name(f".{path.name}.systemui.tmp")
    with zipfile.ZipFile(tmp, "w") as target:
        for info in infos:
            out_info = zipfile.ZipInfo(info.filename, info.date_time)
            out_info.compress_type = info.compress_type
            out_info.comment = info.comment
            out_info.extra = info.extra
            out_info.create_system = info.create_system
            out_info.external_attr = info.external_attr
            out_info.internal_attr = info.internal_attr
            out_info.flag_bits = info.flag_bits
            if info.compress_type == zipfile.ZIP_STORED:
                align = 4096 if info.filename.endswith(".so") else 4
                name_len = len(info.filename.encode("utf-8"))
                pad = (-(target.fp.tell() + 30 + name_len + len(info.extra))) % align
                out_info.extra = info.extra + b"\0" * pad
            target.writestr(out_info, entries[info.filename])
    tmp.chmod(mode)
    os.replace(tmp, path)

with zipfile.ZipFile(jar_path) as source:
    infos = source.infolist()
    entries = {info.filename: source.read(info.filename) for info in infos}
if "classes3.dex" not in entries:
    raise SystemExit(
        f"patch-guest-systemui: classes3.dex missing from {jar_rel}"
    )
original_dex = entries["classes3.dex"]
patched_dex = patch_dex(original_dex)
if patched_dex != original_dex or zip_entry_needs_alignment(jar_path, infos):
    entries["classes3.dex"] = patched_dex
    write_aligned_zip(jar_path, infos, entries)
    if patched_dex != original_dex:
        print(
            "patch-guest-systemui: skipped absent-wallpaper boot wait in "
            + jar_rel
        )
    else:
        print("patch-guest-systemui: aligned stored entries in " + jar_rel)
PY

echo "patch-guest-systemui: ready at $BUNDLE"
