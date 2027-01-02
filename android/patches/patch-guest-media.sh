#!/usr/bin/env bash
# Remove the Goldfish Codec2 HAL manifest from the staged guest bundle.
#
# The sandbox does not provide /dev/goldfish_address_space, so the Goldfish
# Codec2 service cannot register its IComponentStore/default instance. Media
# frameworks enumerate Codec2 stores from VINTF manifests and block waiting for
# every declared store during MediaCodecList initialization. The software
# Codec2 service runs inside the guest and serves all software codecs, so drop
# only the hardware Goldfish manifest declaration. The rewrite is deterministic
# and idempotent.
set -Eeuo pipefail
umask 022

usage() {
    cat >&2 <<'EOF'
Usage: patch-guest-media.sh BUNDLE_DIR
EOF
}

[[ $# -eq 1 ]] || { usage; exit 2; }
BUNDLE="$1"
[[ -d "$BUNDLE" ]] || { printf 'patch-guest-media: not a directory: %s\n' "$BUNDLE" >&2; exit 1; }

MANIFEST="$BUNDLE/vendor/etc/vintf/manifest/android.hardware.media.c2-service-goldfish.xml"
if [[ -e "$MANIFEST" ]]; then
    rm -f "$MANIFEST"
fi
[[ ! -e "$MANIFEST" ]] || {
    printf 'patch-guest-media: failed to remove %s\n' "$MANIFEST" >&2
    exit 1
}

# The DroidLayer libdmabufheap replacement falls back to the host allocator
# over a Unix socket when the sandbox cannot open /dev/dma_heap/<heap>. Allow
# the media software codec seccomp policy to perform that socket round-trip.
POLICY="$BUNDLE/apex/com.android.media.swcodec/etc/seccomp_policy/mediaswcodec.policy"
[[ -f "$POLICY" ]] || {
    printf 'patch-guest-media: missing %s\n' "$POLICY" >&2
    exit 1
}
python3 - "$POLICY" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
lines = path.read_text().splitlines()
required = ["socket: 1", "connect: 1", "setsockopt: 1", "sendto: 1", "recvmsg: 1"]
stripped = {line.strip() for line in lines}
missing = [line for line in required if line not in stripped]
if not missing:
    raise SystemExit(0)
if "writev: 1" not in stripped:
    raise SystemExit("patch-guest-media: missing writev anchor in mediaswcodec.policy")
out = []
inserted = False
for line in lines:
    out.append(line)
    if not inserted and line.strip() == "writev: 1":
        out.append("")
        out.append("# DroidLayer: host-backed libdmabufheap allocator transport")
        out.extend(missing)
        inserted = True
path.write_text("\n".join(out) + "\n")
PY
