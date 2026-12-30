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
