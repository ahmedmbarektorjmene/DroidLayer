#!/usr/bin/env bash
# Build the single installable DroidLayer Android 17 x86_64 image.
#
# The output is a reproducible tar.gz containing a materialized runtime bundle
# (system, system_ext, product, vendor, apex, linkerconfig, property_info,
# manifest.toml), plus a .sha256 file and a JSON metadata sidecar. The same
# script is used locally and by GitHub Actions.
set -Eeuo pipefail
umask 022

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"
cd "$REPO_ROOT"

BASELINE_URL="https://dl.google.com/android/repository/sys-img/android/x86_64-37.0_r06.zip"
BASELINE_SHA1="8842a57a6b146423debb46c1496a9c0986aa1b9e"
BASELINE_NAME="x86_64-37.0_r06.zip"
IMAGE_NAME="DroidLayer-android-17-x86_64.tar.gz"
MANIFEST_COMMIT="4d72de2fe043005a7b716283d562c4211bd9f02c"
SOURCE_TAG="android-17.0.0_r2"

SOURCE_BUNDLE=""
OVERLAY_BUNDLE=""
CACHE_DIR="${DROIDLAYER_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/droidlayer}"
OUTPUT_DIR="$REPO_ROOT/dist"
WORK_DIR=""
INSTALL_GAPPS=0
ARCHIVE=""
APKSIGNER=""
PREPARE_BASELINE=0
BUILD_GUEST=0
SKIP_ASSEMBLE=0

die() { printf 'build-image: ERROR: %s\n' "$*" >&2; exit 1; }
log() { printf 'build-image: %s\n' "$*"; }
need_value() { [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"; }

usage() {
  cat <<'EOF'
Usage: scripts/build-image.sh [options]

Options:
  --bundle DIR          Prepared Android bundle to assemble from
                        (default: .phase2-work/bundle, or reconstructed from
                        the cached official Android 17 baseline).
  --overlay DIR         Compiled guest overlay bundle
                        (default: .phase2-work/overlay-bundle when present).
  --cache DIR           Download/build cache directory
                        (default: ~/.cache/droidlayer).
  --output DIR          Output directory (default: ./dist).
  --prepare-baseline    Reconstruct a baseline bundle from the cached SDK
                        system image if --bundle is not usable.
  --build-guest         Run guest helper/GPU/HAL build scripts before assembly.
  --gapps               Patch verified LiteGapps into the image (optional;
                        the GUI can also patch GApps during installation).
  --archive PATH        LiteGapps archive for --gapps.
  --apksigner PATH      Android SDK apksigner executable.
  --skip-assemble       Package --bundle directly (already patched bundle).
  --help                Show this help.

Environment:
  DROIDLAYER_CACHE_DIR   Cache for the baseline zip and extracted payloads.
  LITEGAPPS_ARCHIVE      Default GApps archive for --gapps.
  APKSIGNER              Default apksigner executable.

Caching:
  The baseline SDK zip is verified against its pinned SHA-1 and kept in the
  cache directory. GitHub Actions persists this cache (and the cargo/AOSP
  source caches) so rebuilding the image never re-downloads unchanged inputs.
EOF
}

while (($#)); do
  case "$1" in
    --bundle) need_value "$@"; SOURCE_BUNDLE="$2"; shift 2 ;;
    --overlay) need_value "$@"; OVERLAY_BUNDLE="$2"; shift 2 ;;
    --cache) need_value "$@"; CACHE_DIR="$2"; shift 2 ;;
    --output) need_value "$@"; OUTPUT_DIR="$2"; shift 2 ;;
    --prepare-baseline) PREPARE_BASELINE=1; shift ;;
    --build-guest) BUILD_GUEST=1; shift ;;
    --gapps) INSTALL_GAPPS=1; shift ;;
    --archive) need_value "$@"; ARCHIVE="$2"; INSTALL_GAPPS=1; shift 2 ;;
    --apksigner) need_value "$@"; APKSIGNER="$2"; shift 2 ;;
    --skip-assemble) SKIP_ASSEMBLE=1; shift ;;
    --help|-h) usage; exit 0 ;;
    *) die "unknown option: $1 (use --help)" ;;
  esac
done

for cmd in curl sha1sum sha256sum tar gzip python3 mktemp mkdir cp rm mv awk stat dd unzip; do
  command -v "$cmd" >/dev/null 2>&1 || die "missing dependency: $cmd"
done

mkdir -p "$CACHE_DIR" "$OUTPUT_DIR"
CACHE_DIR="$(cd "$CACHE_DIR" && pwd -P)"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd -P)"

WORK_DIR="$(mktemp -d "$CACHE_DIR/build-image.XXXXXX")"
cleanup() {
  local status=$?
  trap - EXIT
  [[ -n "$WORK_DIR" && -d "$WORK_DIR" ]] && rm -rf -- "$WORK_DIR"
  exit "$status"
}
trap cleanup EXIT

download_baseline() {
  local zip="$CACHE_DIR/$BASELINE_NAME"
  if [[ ! -f "$zip" ]]; then
    log "downloading official Android 17 baseline image (cached afterwards)"
    local tmp="$zip.part.$$"
    curl -fL --retry 3 --connect-timeout 30 -o "$tmp" "$BASELINE_URL" ||
      die "failed to download baseline image"
    mv -f "$tmp" "$zip"
  fi
  local actual
  actual="$(sha1sum "$zip" | awk '{print $1}')"
  [[ "$actual" == "$BASELINE_SHA1" ]] ||
    die "baseline SHA-1 mismatch: expected $BASELINE_SHA1, got $actual"
  printf '%s' "$zip"
}

prepare_baseline_bundle() {
  local dest="$1"
  local zip
  zip="$(download_baseline)"
  local work="$WORK_DIR/baseline"
  mkdir -p "$work"

  log "extracting baseline system image from cached SDK zip"
  unzip -p "$zip" x86_64/system.img > "$work/system-disk.img" ||
    die "baseline zip does not contain x86_64/system.img"

  log "extracting dynamic partitions from super image"
  python3 - "$work/system-disk.img" "$work/super.img" <<'PY'
import struct, sys
src, dst = sys.argv[1], sys.argv[2]
with open(src, "rb") as f:
    f.seek(512)
    hdr = f.read(92)
    if hdr[:8] != b"EFI PART":
        raise SystemExit("build-image: baseline disk is not GPT")
    part_lba = struct.unpack_from("<Q", hdr, 72)[0]
    num = struct.unpack_from("<I", hdr, 80)[0]
    size = struct.unpack_from("<I", hdr, 84)[0]
    f.seek(part_lba * 512)
    entries = f.read(num * size)
    best = None
    for i in range(num):
        e = entries[i * size:(i + 1) * size]
        if e[:16] == b"\0" * 16:
            continue
        first, last = struct.unpack_from("<QQ", e, 32)
        if best is None or last - first > best[1] - best[0]:
            best = (first, last)
    if best is None:
        raise SystemExit("build-image: no GPT partitions in baseline image")
    first, last = best
    f.seek(first * 512)
    remaining = (last - first + 1) * 512
    with open(dst, "wb") as out:
        while remaining:
            chunk = f.read(min(remaining, 8 * 1024 * 1024))
            if not chunk:
                raise SystemExit("build-image: truncated baseline disk")
            out.write(chunk)
            remaining -= len(chunk)
PY

  command -v lpunpack >/dev/null 2>&1 || die "lpunpack (android-sdk-libsparse-utils) is required"
  command -v debugfs >/dev/null 2>&1 || die "debugfs (e2fsprogs) is required"
  local parts="$work/parts"
  mkdir -p "$parts"
  lpunpack "$work/super.img" "$parts" >/dev/null || die "lpunpack failed"
  rm -f "$work/super.img" "$work/system-disk.img"

  mkdir -p "$dest/system" "$dest/system_ext" "$dest/product" "$dest/vendor" "$dest/apex"
  for part in system system_ext product vendor; do
    local img="$parts/$part.img"
    [[ -f "$img" ]] || die "missing baseline partition: $part"
    log "extracting baseline $part partition"
    debugfs -R "rdump / $dest/$part" "$img" >/dev/null 2>&1 ||
      die "debugfs failed to extract $part"
  done

  log "extracting baseline APEX payloads"
  local apex_src="$dest/system/system/apex"
  if [[ -d "$apex_src" ]]; then
    local apex_file name payload
    for apex_file in "$apex_src"/*.apex; do
      [[ -f "$apex_file" ]] || continue
      name="$(basename "$apex_file" .apex)"
      payload="$work/$name.payload.img"
      unzip -p "$apex_file" apex_payload.img > "$payload" 2>/dev/null || continue
      mkdir -p "$dest/apex/$name"
      debugfs -R "rdump / $dest/apex/$name" "$payload" >/dev/null 2>&1 || true
      rm -f "$payload"
    done
  fi

  cp -a "$REPO_ROOT/android/baseline-linkerconfig" "$dest/linkerconfig"
  cp -a "$REPO_ROOT/android/baseline-property_info" "$dest/property_info"
  cat > "$dest/manifest.toml" <<EOF
schema = 1
android_version = "17"
source_build = "CE2A.260420.051.A3"
provenance = "official-android-17-sdk-system-image-dev-stage"
source_tag = "$SOURCE_TAG"
EOF
}

if [[ -z "$SOURCE_BUNDLE" ]]; then
  if [[ -d "$REPO_ROOT/.phase2-work/bundle" && -e "$REPO_ROOT/.phase2-work/bundle/manifest.toml" ]]; then
    SOURCE_BUNDLE="$REPO_ROOT/.phase2-work/bundle"
  else
    PREPARE_BASELINE=1
  fi
fi

if [[ -n "$SOURCE_BUNDLE" && ! -e "$SOURCE_BUNDLE/manifest.toml" ]]; then
  if [[ "$PREPARE_BASELINE" == 1 ]]; then
    SOURCE_BUNDLE=""
  else
    die "source bundle is missing manifest.toml: $SOURCE_BUNDLE"
  fi
fi

if [[ -z "$SOURCE_BUNDLE" ]]; then
  [[ "$PREPARE_BASELINE" == 1 ]] || die "no source bundle found (use --bundle or --prepare-baseline)"
  SOURCE_BUNDLE="$WORK_DIR/source-bundle"
  prepare_baseline_bundle "$SOURCE_BUNDLE"
fi

if [[ -z "$OVERLAY_BUNDLE" && -d "$REPO_ROOT/.phase2-work/overlay-bundle" ]]; then
  OVERLAY_BUNDLE="$REPO_ROOT/.phase2-work/overlay-bundle"
fi

if [[ "$BUILD_GUEST" == 1 ]]; then
  export DROIDLAYER_PAYLOAD_LIBDIR="$SOURCE_BUNDLE/system/system/lib64"
  export DROIDLAYER_PAYLOAD_VENDOR_LIBDIR="$SOURCE_BUNDLE/vendor/lib64"
  log "building guest helper, GPU and graphics artifacts"
  [[ -x scripts/build-guest-helpers.sh ]] && scripts/build-guest-helpers.sh
  [[ -x scripts/build-input-bridge.sh ]] && scripts/build-input-bridge.sh --stage
  [[ -x scripts/build-sink.sh ]] && scripts/build-sink.sh --stage
  [[ -x scripts/build-files-app.sh ]] && scripts/build-files-app.sh --stage
  [[ -x scripts/build-gpu-forward.sh ]] && scripts/build-gpu-forward.sh --stage
  [[ -x scripts/build-graphics-hal.sh ]] && scripts/build-graphics-hal.sh --stage
  if [[ -x scripts/build-audio-hal.sh ]]; then scripts/build-audio-hal.sh --stage; fi
  if [[ -x scripts/build-audio-bridge.sh ]]; then scripts/build-audio-bridge.sh; fi
  if [[ -x scripts/build-dmabufheap.sh ]]; then scripts/build-dmabufheap.sh --stage; fi
fi

STAGED="$WORK_DIR/staged"
if [[ "$SKIP_ASSEMBLE" == 1 ]]; then
  log "copying already assembled bundle"
  mkdir -p "$STAGED"
  for entry in system system_ext product vendor apex linkerconfig property_info manifest.toml; do
    [[ -e "$SOURCE_BUNDLE/$entry" || -L "$SOURCE_BUNDLE/$entry" ]] ||
      die "bundle is missing $entry"
    cp -a -- "$(readlink -f -- "$SOURCE_BUNDLE/$entry")" "$STAGED/$entry"
  done
else
  assemble_args=(--source "$SOURCE_BUNDLE" --destination "$STAGED")
  if [[ -n "$OVERLAY_BUNDLE" && -d "$OVERLAY_BUNDLE" ]]; then
    assemble_args+=(--overlay "$OVERLAY_BUNDLE")
  fi
  if [[ "$INSTALL_GAPPS" == 1 ]]; then
    [[ -n "$ARCHIVE" ]] || ARCHIVE="${LITEGAPPS_ARCHIVE:-}"
    [[ -n "$ARCHIVE" ]] || die "--gapps requires --archive PATH or LITEGAPPS_ARCHIVE"
    [[ -f "$ARCHIVE" ]] || die "GApps archive not found: $ARCHIVE"
    assemble_args+=(--gapps --archive "$ARCHIVE")
    [[ -n "$APKSIGNER" ]] && assemble_args+=(--apksigner "$APKSIGNER")
  fi
  log "assembling patched Android bundle"
  "$REPO_ROOT/scripts/assemble-bundle.sh" "${assemble_args[@]}" ||
    die "bundle assembly failed"
fi

for partition in system system_ext product vendor apex linkerconfig; do
  [[ -d "$STAGED/$partition" ]] || die "staged bundle missing $partition/"
done
[[ -e "$STAGED/property_info" ]] || die "staged bundle missing property_info"
[[ -f "$STAGED/manifest.toml" ]] || die "staged bundle missing manifest.toml"

PUBLISH_ROOT="$WORK_DIR/publish"
mkdir -p "$PUBLISH_ROOT"
mv "$STAGED" "$PUBLISH_ROOT/DroidLayer"

log "creating reproducible image archive"
OUT_ARCHIVE="$OUTPUT_DIR/$IMAGE_NAME"
TMP_ARCHIVE="$OUTPUT_DIR/.$IMAGE_NAME.part.$$"
tar --sort=name --mtime='UTC 2020-01-01' --owner=0 --group=0 --numeric-owner \
    -C "$PUBLISH_ROOT" -cf - DroidLayer | gzip -n -6 > "$TMP_ARCHIVE"
mv -f "$TMP_ARCHIVE" "$OUT_ARCHIVE"
SHA256="$(sha256sum "$OUT_ARCHIVE" | awk '{print $1}')"
printf '%s  %s\n' "$SHA256" "$IMAGE_NAME" > "$OUTPUT_DIR/$IMAGE_NAME.sha256"

python3 - "$OUTPUT_DIR/DroidLayer-android-17-x86_64.json" "$SHA256" \
  "$OUT_ARCHIVE" "$SOURCE_TAG" "$MANIFEST_COMMIT" "$BASELINE_SHA1" "$INSTALL_GAPPS" <<'PY'
import datetime, json, os, sys
path, sha, archive, source_tag, commit, baseline_sha1, gapps = sys.argv[1:]
meta = {
    "schema": 1,
    "asset": os.path.basename(archive),
    "sha256": sha,
    "size": os.path.getsize(archive),
    "source_tag": source_tag,
    "manifest_commit": commit,
    "baseline_archive_sha1": baseline_sha1,
    "gapps_patched": gapps == "1",
    "created_at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
}
with open(path, "w", encoding="utf-8") as fh:
    json.dump(meta, fh, indent=2, sort_keys=True)
    fh.write("\n")
PY

log "image ready: $OUT_ARCHIVE"
log "sha256: $SHA256"