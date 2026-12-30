#!/usr/bin/env bash
# Build the automated filesystem/storage test APK. It packages the production
# picker/provider sources plus FsTestActivity under a separate test package and
# authority so it can be installed alongside the system picker and removed
# without touching production app data.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${DROIDLINUX_FSTEST_BUILD_DIR:-$W/build-fstest}"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) [ -n "${2:-}" ] || { echo "build-fstest: --output needs value" >&2; exit 2; }; OUT="$2"; shift 2 ;;
    -h|--help) echo "usage: scripts/build-fstest.sh [--output DIR]"; exit 0 ;;
    *) echo "build-fstest: unknown argument: $1" >&2; exit 2 ;;
  esac
done

find_proto() {
  local name="$1"
  local c
  for c in "$HOME/.proto/bin/$name" "$(command -v "$name" 2>/dev/null || true)"; do
    if [ -n "$c" ] && [ -x "$c" ]; then printf '%s' "$c"; return 0; fi
  done
  return 1
}

AAPT2="$(find_proto aapt2)" || { echo "build-fstest: aapt2 not found" >&2; exit 1; }
D8="$(find_proto d8)" || { echo "build-fstest: d8 not found" >&2; exit 1; }
APKSIGNER="$(find_proto apksigner)" || { echo "build-fstest: apksigner not found" >&2; exit 1; }
ZIPALIGN="$(find_proto zipalign)" || { echo "build-fstest: zipalign not found" >&2; exit 1; }
ANDROID_JAR="${ANDROID_JAR:-}"
if [ -z "$ANDROID_JAR" ]; then
  for c in "$HOME/.proto/bin/android-platform" "$(command -v android-platform 2>/dev/null || true)"; do
    if [ -n "$c" ] && [ -e "$c" ]; then ANDROID_JAR="$(readlink -f "$c")"; break; fi
  done
fi
[ -n "$ANDROID_JAR" ] && [ -f "$ANDROID_JAR" ] || { echo "build-fstest: android.jar not found" >&2; exit 1; }
command -v javac >/dev/null 2>&1 || { echo "build-fstest: javac not found" >&2; exit 1; }
command -v jar >/dev/null 2>&1 || { echo "build-fstest: jar not found" >&2; exit 1; }
KEYSTORE="$ROOT/android/files/droidlinux-files.p12"
[ -f "$KEYSTORE" ] || { echo "build-fstest: missing $KEYSTORE" >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/droidlinux-fs-test.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK"/{classes,gen,dex,out}

"$AAPT2" link -o "$WORK/base.apk" \
  --manifest "$ROOT/android/fstest/AndroidManifest.xml" \
  -I "$ANDROID_JAR" \
  --min-sdk-version 35 --target-sdk-version 37 \
  --java "$WORK/gen"

find "$ROOT/android/files/src" "$ROOT/android/fstest/src" -name '*.java' -print0 | \
  xargs -0 javac -source 8 -target 8 -Xlint:-options -cp "$ANDROID_JAR" -d "$WORK/classes"
if [ -d "$WORK/gen" ]; then
  find "$WORK/gen" -name '*.java' -print0 | \
    xargs -0 -r javac -source 8 -target 8 -Xlint:-options -cp "$WORK/classes:$ANDROID_JAR" -d "$WORK/classes"
fi
(cd "$WORK/classes" && jar cf "$WORK/classes.jar" .)

"$D8" --min-api 35 --release --lib "$ANDROID_JAR" \
  --output "$WORK/dex" "$WORK/classes.jar"

python3 - "$WORK/base.apk" "$WORK/dex/classes.dex" "$WORK/unsigned.apk" <<'PY'
import sys, zipfile
base, dex, out = sys.argv[1:4]
with zipfile.ZipFile(base, "r") as zin, zipfile.ZipFile(out, "w") as zout:
    for item in zin.infolist():
        zout.writestr(item, zin.read(item.filename))
    info = zipfile.ZipInfo("classes.dex", date_time=(2008, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    with open(dex, "rb") as f:
        zout.writestr(info, f.read())
PY

"$ZIPALIGN" -f 4 "$WORK/unsigned.apk" "$WORK/aligned.apk" >/dev/null
"$APKSIGNER" sign --ks "$KEYSTORE" --ks-key-alias droidlinux-files \
  --ks-pass pass:droidlinux --key-pass pass:droidlinux \
  --out "$WORK/signed.apk" "$WORK/aligned.apk"
"$APKSIGNER" verify --verbose "$WORK/signed.apk" >/dev/null

mkdir -p "$OUT"
cp -f "$WORK/signed.apk" "$OUT/DroidlinuxFsTest.apk"
echo "build-fstest: wrote $OUT/DroidlinuxFsTest.apk"
