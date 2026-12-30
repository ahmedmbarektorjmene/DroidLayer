#!/usr/bin/env bash
# Make the guest fstab compatible with the no-device-mapper sandbox.
#
# The x86_64 emulator fstab marks the system partitions as dynamic "logical"
# partitions. vold parses this fstab at startup and aborts when device-mapper
# is unavailable, which in turn takes down system_server. The runtime bundle
# already bind-mounts the system partitions, so remove only the logical flag
# from the staged fstab. The rewrite is deterministic and idempotent.
set -Eeuo pipefail
umask 022

usage() {
    cat >&2 <<'EOF'
Usage: patch-guest-storage.sh BUNDLE_DIR
EOF
}

[[ $# -eq 1 ]] || { usage; exit 2; }
BUNDLE="$1"
[[ -d "$BUNDLE" ]] || { printf 'patch-guest-storage: not a directory: %s\n' "$BUNDLE" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { printf 'patch-guest-storage: missing python3\n' >&2; exit 1; }

python3 - "$BUNDLE" <<'PY'
import sys
from pathlib import Path

bundle = Path(sys.argv[1]).resolve()
fstabs = [bundle / "vendor" / "etc" / "fstab.ranchu"]
# Include any other vendor fstab variant present in the staged bundle.
for extra in sorted((bundle / "vendor" / "etc").glob("fstab.*")):
    if extra not in fstabs:
        fstabs.append(extra)

TARGET_MOUNTS = {"/system", "/vendor", "/product", "/system_dlkm", "/system_ext"}

for path in fstabs:
    if not path.is_file():
        continue
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    out = []
    changed = False
    for line in lines:
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            out.append(line)
            continue
        ending = "\n" if line.endswith("\n") else ""
        fields = line.split()
        if len(fields) >= 5 and fields[1] in TARGET_MOUNTS:
            flags = fields[4].split(",")
            if "logical" in flags:
                flags = [f for f in flags if f != "logical"]
                fields[4] = ",".join(flags)
                line = "  ".join(fields) + ending
                changed = True
        out.append(line)
    if changed:
        tmp = path.with_suffix(path.suffix + ".tmp")
        tmp.write_text("".join(out), encoding="utf-8")
        tmp.replace(path)

# Verify no logical flag remains on the managed fstab.
fstab = bundle / "vendor" / "etc" / "fstab.ranchu"
if not fstab.is_file():
    raise SystemExit("patch-guest-storage: missing vendor/etc/fstab.ranchu")
for line in fstab.read_text(encoding="utf-8").splitlines():
    stripped = line.strip()
    if not stripped or stripped.startswith("#"):
        continue
    fields = stripped.split()
    if len(fields) >= 5 and fields[1] in TARGET_MOUNTS:
        if "logical" in fields[4].split(","):
            raise SystemExit(f"patch-guest-storage: logical flag remains: {line}")
PY