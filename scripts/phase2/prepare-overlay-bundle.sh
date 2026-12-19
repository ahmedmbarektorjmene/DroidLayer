#!/usr/bin/env bash
# Prepare the development overlay bundle used for Phase 2 component builds.
# The official Android 17 SDK payload is large (~14 GB), so the overlay keeps
# unmodified files as hardlinks to the Phase 1 payload and replaces only files
# we build or stage. Staging must always unlink the destination before writing
# so a hardlinked payload file is never modified in place.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
OUT="${PHASE2_OVERLAY_BUNDLE:-$ROOT/.phase2-work/overlay-bundle}"

for d in root/system/system root/system_ext root/product root/vendor apexroot rootfs/linkerconfig extra/property_info; do
  if [ ! -e "$W/$d" ]; then
    echo "prepare-overlay-bundle: missing $W/$d; run scripts/prepare-payload.sh first" >&2
    exit 1
  fi
done

mkdir -p "$OUT"
copy_tree() {
  local src="$1" dst="$2"
  if [ -e "$dst" ]; then
    return 0
  fi
  if ! cp -al "$src" "$dst" 2>/dev/null; then
    echo "prepare-overlay-bundle: hardlink copy failed for $dst; copying (uses more space)" >&2
    cp -a "$src" "$dst"
  fi
}
copy_tree "$W/root/system/system" "$OUT/system"
copy_tree "$W/root/system_ext" "$OUT/system_ext"
copy_tree "$W/root/product" "$OUT/product"
copy_tree "$W/root/vendor" "$OUT/vendor"
ln -sfn "$W/apexroot" "$OUT/apex"
ln -sfn "$W/rootfs/linkerconfig" "$OUT/linkerconfig"
ln -sfn "$W/extra/property_info" "$OUT/property_info"

# The sandbox cannot mount APEX payload images (no CAP_SYS_ADMIN outside its
# user namespace), so the prepared payload exposes the pre-extracted APEX
# payloads under /apex. ApexManager only scans APKs reportet by apexd; because
# apexd cannot mount in the sandbox, expose the same APEX APK directories in
# the system app scan paths so PackageManager still parses the genuine APKs.
expose_apex_apps() {
  local kind src dir name rel
  for kind in priv-app app; do
    mkdir -p "$OUT/system/$kind"
    for src in "$OUT"/apex/*/"$kind"/*; do
      [ -d "$src" ] || continue
      dir="$(basename "$src")"
      name="${dir%%@*}"
      rel="../../apex/${src#"$OUT"/apex/}"
      ln -sfn "$rel" "$OUT/system/$kind/$name"
    done
  done
}
expose_apex_apps
cat > "$OUT/manifest.toml" <<'EOM'
schema = 1
android_version = "17"
source_build = "CE2A.260420.051.A3"
provenance = "official-android-17-sdk-system-image-dev-stage"
source_tag = "android-17.0.0_r2"
EOM
echo "prepare-overlay-bundle: ready at $OUT"