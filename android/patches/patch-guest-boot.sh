#!/usr/bin/env bash
# Apply deterministic boot-path compatibility patches to a prepared Android
# bundle. The guest runs without SELinux, so installd's restorecon_app_data_lazy
# verification must follow libselinux's disabled-mode semantics (no-op success)
# instead of failing every app-data directory on a missing security.selinux
# xattr and forcing PackageManager to delete and recreate each directory.
#
# Every edit is checked against the exact upstream bytes at the pinned
# android-17.0.0_r2 payload offsets. The script is idempotent: already patched
# bytes are accepted, unexpected bytes abort without writing.
set -Eeuo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd -P)"
BUNDLE="${DROIDLAYER_OVERLAY_BUNDLE:-${PHASE2_OVERLAY_BUNDLE:-$REPO_ROOT/.phase2-work/overlay-bundle}}"

usage() {
  cat <<'USAGE'
usage: android/patches/patch-guest-boot.sh [OPTIONS] [BUNDLE_DIR]

Arguments:
  BUNDLE_DIR         Bundle root to patch in place
                     (default: .phase2-work/overlay-bundle)

Options:
  --bundle DIR       Bundle root to patch in place
  -h, --help         Show this help

Environment overrides: DROIDLAYER_OVERLAY_BUNDLE, PHASE2_OVERLAY_BUNDLE.
USAGE
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle)
      [ "$#" -ge 2 ] || { echo "patch-guest-boot: --bundle requires a value" >&2; exit 2; }
      BUNDLE="$2"
      shift 2
      ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "patch-guest-boot: unknown option $1 (try --help)" >&2; exit 2 ;;
    *) BUNDLE="$1"; shift ;;
  esac
done

[ -d "$BUNDLE" ] || { echo "patch-guest-boot: bundle not found: $BUNDLE" >&2; exit 1; }

python3 - "$BUNDLE" <<'PY'
import os
import stat
import sys
from pathlib import Path

out = Path(sys.argv[1])

# (file, [(offset, old_bytes, new_bytes, description)])
patches = (
    (
        "system/bin/installd",
        [
            (0x3EF80, bytes.fromhex("554889e5"), bytes.fromhex("31c0c390"),
             "installd restorecon_app_data_lazy success without SELinux"),
        ],
    ),
)

for rel, edits in patches:
    path = out / rel
    if not path.is_file():
        raise SystemExit(f"patch-guest-boot: missing {rel} in {out}")
    data = path.read_bytes()
    mode = stat.S_IMODE(path.stat().st_mode)
    changed = False
    for off, old, new, label in edits:
        if len(old) != len(new):
            raise SystemExit(f"patch-guest-boot: internal width mismatch for {label}")
        current = data[off : off + len(old)]
        if current == old:
            data = data[:off] + new + data[off + len(old) :]
            changed = True
        elif current == new:
            continue
        else:
            raise SystemExit(
                f"patch-guest-boot: unexpected bytes for {label} at "
                f"{off:#x} in {rel}: {current.hex()}"
            )
        print(f"patch-guest-boot: patched {label} in {rel}")
    if changed:
        tmp = path.with_name(f".{path.name}.boot.tmp")
        tmp.write_bytes(data)
        tmp.chmod(mode)
        os.replace(tmp, path)
PY

echo "patch-guest-boot: ready at $BUNDLE"
