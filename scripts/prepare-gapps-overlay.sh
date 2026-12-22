#!/usr/bin/env bash
# Verify a pinned LiteGapps archive and stage the curated GApps overlay.
#
# The overlay keeps only Google Play Store (com.android.vending), Google Play
# services (com.google.android.gms), Google Services Framework
# (com.google.android.gsf), and the permission/sysconfig files those packages
# require. No other Google apps are copied.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DATA_DIR="$ROOT/packaging/gapps"
ARCHIVE="${LITEGAPPS_ARCHIVE:-}"
OUT="${ANDLINK_GAPPS_OVERLAY:-$ROOT/.phase2-work/gapps-overlay}"
APKSIGNER="${APKSIGNER:-}"

EXPECTED_NAME="LiteGapps-x86_64-17.0-20261204-official.zip"
EXPECTED_SIZE=131215152
EXPECTED_SHA256="664da494bde0ca2d11e68905137738da81b3c4b1da716784ac20e487e4823fc1"
EXPECTED_MD5="34cd88ffc3ed86d41a766c8ed4135990"
SOURCE_URL="https://sourceforge.net/projects/litegapps/files/litegapps/x86_64/37/lite/2026-12-04/LiteGapps-x86_64-17.0-20261204-official.zip/download"

usage() {
  cat <<'EOF'
usage: scripts/prepare-gapps-overlay.sh --archive ZIP [OPTIONS]

Options:
  --archive ZIP       Verified LiteGapps x86_64 Android 17 archive
                      (or set LITEGAPPS_ARCHIVE)
  --out DIR           Overlay output root (default: .phase2-work/gapps-overlay,
                      or ANDLINK_GAPPS_OVERLAY)
  --apksigner PATH    apksigner binary used for optional signature re-check
  -h, --help          Show this help

The archive must match the pinned name, size, SHA-256 and exact member lists in
packaging/gapps/. Extracted files are verified against curated-files.sha256 and
native libraries must be x86_64 (GmsCore also carries its x86 fallback).
EOF
}

die() {
  echo "prepare-gapps-overlay: $*" >&2
  exit 1
}

need_arg() {
  local opt="$1" val="${2:-}"
  [ -n "$val" ] || die "option $opt requires a value"
  printf '%s' "$val"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --archive) ARCHIVE="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --out) OUT="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --apksigner) APKSIGNER="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

[ -n "$ARCHIVE" ] || die "--archive ZIP is required (or set LITEGAPPS_ARCHIVE)"
[ -f "$ARCHIVE" ] || die "archive not found: $ARCHIVE"
[ -f "$DATA_DIR/curated-files.sha256" ] || die "missing $DATA_DIR/curated-files.sha256"
if [ -z "$APKSIGNER" ]; then
  APKSIGNER="$(command -v apksigner 2>/dev/null || true)"
fi
[ -n "$APKSIGNER" ] && [ -x "$APKSIGNER" ] \
  || die "apksigner not found (pass --apksigner PATH or set APKSIGNER)"
command -v unzip >/dev/null 2>&1 || die "unzip not found"
command -v tar >/dev/null 2>&1 || die "tar not found"
command -v python3 >/dev/null 2>&1 || die "python3 not found"

size="$(stat -c '%s' "$ARCHIVE")"
[ "$size" = "$EXPECTED_SIZE" ] || die "archive size $size, expected $EXPECTED_SIZE"
actual_sha256="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
[ "$actual_sha256" = "$EXPECTED_SHA256" ] || die "archive SHA-256 $actual_sha256, expected $EXPECTED_SHA256"
actual_md5="$(md5sum "$ARCHIVE" | awk '{print $1}')"
[ "$actual_md5" = "$EXPECTED_MD5" ] || die "archive MD5 $actual_md5, expected $EXPECTED_MD5"
echo "prepare-gapps-overlay: archive verified (size=$size sha256=$actual_sha256 md5=$actual_md5)"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/andlink-gapps.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

unzip -Z1 "$ARCHIVE" | LC_ALL=C sort > "$WORK/archive-files.actual"
LC_ALL=C sort "$DATA_DIR/archive-files.txt" > "$WORK/archive-files.expected"
diff -u "$WORK/archive-files.expected" "$WORK/archive-files.actual" >/dev/null \
  || die "ZIP member list differs from packaging/gapps/archive-files.txt"
echo "prepare-gapps-overlay: exact ZIP member list verified ($(wc -l < "$WORK/archive-files.actual") entries)"

unzip -p "$ARCHIVE" files/files.tar.xz > "$WORK/files.tar.xz"
tar -tJf "$WORK/files.tar.xz" | LC_ALL=C sort > "$WORK/tar-files.actual"
LC_ALL=C sort "$DATA_DIR/tar-files.txt" > "$WORK/tar-files.expected"
diff -u "$WORK/tar-files.expected" "$WORK/tar-files.actual" >/dev/null \
  || die "nested files.tar.xz list differs from packaging/gapps/tar-files.txt"
echo "prepare-gapps-overlay: exact nested tar member list verified ($(wc -l < "$WORK/tar-files.actual") entries)"

mkdir -p "$WORK/root"
awk 'NF == 2 && $1 !~ /^#/ { print "x86_64/37/system/" $2 }' \
  "$DATA_DIR/curated-files.sha256" > "$WORK/members"
tar -xJf "$WORK/files.tar.xz" --strip-components=3 -C "$WORK/root" -T "$WORK/members"
(cd "$WORK/root" && sha256sum -c "$DATA_DIR/curated-files.sha256")

# Supplementary allowlist configuration required by Android 17 (kept outside
# the archive checksums so the extracted LiteGapps files stay unchanged).
cp -a "$DATA_DIR/overlay/." "$WORK/root/"

verify_apk() {
  local apk="$1" expected="$2" out
  out="$("$APKSIGNER" verify --verbose --print-certs "$apk" 2>&1)" \
    || { printf '%s\n' "$out" >&2; die "APK signature verification failed: ${apk#"$WORK/root/"}"; }
  grep -q '^Verifies$' <<<"$out" || die "APK does not verify: ${apk#"$WORK/root/"}"
  grep -q "certificate SHA-256 digest: $expected" <<<"$out" \
    || die "unexpected signer certificate for ${apk#"$WORK/root/"}"
}
verify_apk "$WORK/root/product/priv-app/GmsCore/GmsCore.apk" \
  "5f2391277b1dbd489000467e4c2fa6af802430080457dce2f618992e9dfb5402"
verify_apk "$WORK/root/product/priv-app/Phonesky/Phonesky.apk" \
  "f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83"
verify_apk "$WORK/root/system_ext/priv-app/GoogleServicesFramework/GoogleServicesFramework.apk" \
  "7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053"
echo "prepare-gapps-overlay: APK signatures and signer certificates verified"

python3 - "$WORK/root" <<'PY'
import pathlib
import struct
import sys
import zipfile

root = pathlib.Path(sys.argv[1])
apks = sorted(root.rglob("*.apk"))
if len(apks) != 3:
    raise SystemExit(f"expected 3 curated APKs, found {len(apks)}")
for apk in apks:
    with zipfile.ZipFile(apk) as z:
        so_names = [n for n in z.namelist() if n.endswith(".so")]
        has_x86_64 = False
        for name in so_names:
            data = z.read(name)
            if len(data) < 20 or data[:4] != b"\x7fELF":
                raise SystemExit(f"{apk.name}: {name} is not ELF")
            cls, endian = data[4], data[5]
            machine = struct.unpack_from("<H", data, 18)[0]
            if name.startswith("lib/x86_64/") and cls == 2 and endian == 1 and machine == 62:
                has_x86_64 = True
            elif name.startswith("lib/x86/") and cls == 1 and endian == 1 and machine == 3:
                pass
            else:
                raise SystemExit(
                    f"{apk.name}: unsupported native library {name} (class={cls}, machine={machine})"
                )
        if so_names and not has_x86_64:
            raise SystemExit(f"{apk.name}: native libraries lack x86_64 ABI")
        if so_names:
            print(f"prepare-gapps-overlay: {apk.name}: {len(so_names)} native libraries, primary x86_64")
PY

cat > "$WORK/root/gapps-overlay.toml" <<EOF
schema = 1
source_archive = "$EXPECTED_NAME"
source_url = "$SOURCE_URL"
source_size = $EXPECTED_SIZE
source_sha256 = "$EXPECTED_SHA256"
source_md5 = "$EXPECTED_MD5"
packages = ["com.android.vending", "com.google.android.gms", "com.google.android.gsf"]
EOF

chmod -R u=rwX,go=rX "$WORK/root"
mkdir -p "$(dirname "$OUT")"
rm -rf "$OUT.new.$$"
mv "$WORK/root" "$OUT.new.$$"
rm -rf "$OUT"
mv "$OUT.new.$$" "$OUT"
echo "prepare-gapps-overlay: staged curated overlay at $OUT"
