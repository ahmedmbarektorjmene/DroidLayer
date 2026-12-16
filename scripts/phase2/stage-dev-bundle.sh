#!/usr/bin/env bash
# Stage a development runtime bundle view from the Android 17 payload prepared
# by the Phase 1 reproduction scripts. The product runtime consumes a bundle
# directory with the layout described in docs/phase-2/architecture.md; on the
# build server the pinned-source AOSP build will populate that directory
# directly. This script only symlinks the already-extracted Phase 1 payload so
# local Milestone 1 tests do not duplicate a 14 GB payload.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
OUT="${PHASE2_BUNDLE:-$ROOT/.phase2-work/bundle}"

for d in root/system/system root/system_ext root/product root/vendor apexroot rootfs/linkerconfig; do
  if [ ! -e "$W/$d" ]; then
    echo "stage-dev-bundle: missing $W/$d; run experiments/phase1/scripts/prepare-payload.sh first" >&2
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
