#!/usr/bin/env bash
# Patch framework permission/app-op initialization for bundle-pruned optional
# apps. When an optional permission-declaring app (for example Health Connect
# Controller) is removed, AppOpsService must skip app-op permission mappings
# whose permission definition is no longer present instead of aborting
# system_server startup. The DEX edit is checked against exact instruction
# bytes and the DEX SHA-1/Adler32 header is recomputed. The script is
# idempotent.
set -Eeuo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd -P)"
BUNDLE="${DROIDLAYER_OVERLAY_BUNDLE:-${PHASE2_OVERLAY_BUNDLE:-$REPO_ROOT/.phase2-work/overlay-bundle}}"

usage() {
  cat <<'EOF'
usage: android/patches/patch-guest-permissions.sh [OPTIONS] [BUNDLE_DIR]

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
      [ "$#" -ge 2 ] || { echo "patch-guest-permissions: --bundle requires a value" >&2; exit 2; }
      BUNDLE="$2"
      shift 2
      ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "patch-guest-permissions: unknown option $1 (try --help)" >&2; exit 2 ;;
    *) BUNDLE="$1"; shift ;;
  esac
done

[ -d "$BUNDLE" ] || { echo "patch-guest-permissions: bundle not found: $BUNDLE" >&2; exit 1; }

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
    raise SystemExit(f"patch-guest-permissions: missing {jar_rel} in {out}")

# In AppOpService.createPermissionAppOpMapping(), a missing permission
# definition throws IllegalStateException. With HealthConnectController pruned
# from the desktop bundle, the health app-op permission names have no declaring
# package. Redirect the null-permission branch to the loop-continue label
# (:cond_a0) instead of the throw block (:cond_80):
#     if-eqz v3, +0x44 (throw)  ->  if-eqz v3, +0x64 (continue)
# Surrounding bytes are matched so the edit is deterministic and idempotent.
OLD = bytes.fromhex("6e20fea320000c03380344001f039e1b")
NEW = bytes.fromhex("6e20fea320000c03380364001f039e1b")


def patch_dex(dex: bytes) -> bytes:
    if len(dex) < 32 or dex[:4] != b"dex\n":
        raise SystemExit("patch-guest-permissions: unexpected DEX header")
    old_count = dex.count(OLD)
    new_count = dex.count(NEW)
    if old_count == 0 and new_count == 1:
        return dex
    if old_count != 1 or new_count != 0:
        raise SystemExit(
            "patch-guest-permissions: unexpected AppOpService bytecode "
            f"(old={old_count}, new={new_count})"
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
    tmp = path.with_name(f".{path.name}.permissions.tmp")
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
if "classes2.dex" not in entries:
    raise SystemExit(f"patch-guest-permissions: classes2.dex missing from {jar_rel}")
original_dex = entries["classes2.dex"]
patched_dex = patch_dex(original_dex)
if patched_dex != original_dex or zip_entry_needs_alignment(jar_path, infos):
    entries["classes2.dex"] = patched_dex
    write_aligned_zip(jar_path, infos, entries)
    if patched_dex != original_dex:
        print(
            "patch-guest-permissions: skip missing app-op permission definitions in "
            + jar_rel
        )
    else:
        print("patch-guest-permissions: aligned stored entries in " + jar_rel)
PY

echo "patch-guest-permissions: ready at $BUNDLE"
