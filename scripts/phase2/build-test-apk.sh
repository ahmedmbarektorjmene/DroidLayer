#!/usr/bin/env bash
# Build the project-owned Andlink test APK with pinned SDK tools.
# Uses only javac, aapt2, d8, zipalign, apksigner and keytool from the pinned
# JDK/Android SDK; the generated APK and test keystore stay in .phase2-work/.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"

SDK_ROOT="${ANDROID_SDK_ROOT:-/opt/android-sdk}"
BT_VERSION="37.0.0"
PLATFORM_DIR="${ANDROID_PLATFORM_DIR:-$SDK_ROOT/platforms/android-37.0}"
BT=""
if [ -d "$SDK_ROOT/build-tools/$BT_VERSION" ]; then
  BT="$SDK_ROOT/build-tools/$BT_VERSION"
elif [ -x "$ROOT/.phase1-work/android-37.0/aapt2" ]; then
  BT="$ROOT/.phase1-work/android-37.0"
else
  echo "FAIL: Android build-tools $BT_VERSION not found under $SDK_ROOT or .phase1-work" >&2
  exit 1
fi
ANDROID_JAR="$PLATFORM_DIR/android.jar"
for tool in aapt2 d8 zipalign apksigner; do
  [ -x "$BT/$tool" ] || { echo "FAIL: missing $BT/$tool" >&2; exit 1; }
done
[ -f "$ANDROID_JAR" ] || { echo "FAIL: missing $ANDROID_JAR" >&2; exit 1; }

PROJECT="$ROOT/tests/apk/droidlinux-test"
WORK="${ANDLINK_TEST_APK_WORK:-$ROOT/.phase2-work/test-apk}"
OUT_DIR="$WORK/out"
GEN="$WORK/gen"
CLASSES="$WORK/classes"
DEX="$WORK/dex"
LOG="$WORK/build.log"
rm -rf "$OUT_DIR" "$GEN" "$CLASSES" "$DEX"
mkdir -p "$OUT_DIR" "$GEN" "$CLASSES" "$DEX"

{
  echo "== droidlinux test APK build =="
  echo "project: $PROJECT"
  echo "build-tools: $BT ($("$BT/aapt2" version))"
  echo "android.jar: $ANDROID_JAR"
  echo "javac: $(javac -version 2>&1)"

  echo "-- aapt2 compile --"
  "$BT/aapt2" compile --dir "$PROJECT/res" -o "$WORK/res.zip"

  echo "-- aapt2 link --"
  "$BT/aapt2" link \
    -o "$OUT_DIR/unsigned.apk" \
    -I "$ANDROID_JAR" \
    --manifest "$PROJECT/AndroidManifest.xml" \
    --java "$GEN" \
    --min-sdk-version 28 \
    --target-sdk-version 37 \
    --version-code 1 \
    --version-name 1.0 \
    "$WORK/res.zip"

  echo "-- javac --"
  mapfile -t SOURCES < <(find "$PROJECT/src" "$GEN" -name '*.java' | sort)
  javac -source 8 -target 8 -Xlint:-options -classpath "$ANDROID_JAR" \
    -d "$CLASSES" "${SOURCES[@]}"

  echo "-- d8 --"
  mapfile -t CLASS_FILES < <(find "$CLASSES" -name '*.class' | sort)
  "$BT/d8" --min-api 28 --lib "$ANDROID_JAR" --output "$DEX" "${CLASS_FILES[@]}"

  echo "-- package classes.dex --"
  cp "$OUT_DIR/unsigned.apk" "$OUT_DIR/unaligned.apk"
  (cd "$DEX" && zip -q -j "$OUT_DIR/unaligned.apk" classes.dex)

  echo "-- zipalign --"
  "$BT/zipalign" -f -p 4 "$OUT_DIR/unaligned.apk" "$OUT_DIR/aligned.apk"

  echo "-- signing key --"
  KEYSTORE="${ANDLINK_TEST_KEYSTORE:-$WORK/test.keystore}"
  if [ ! -f "$KEYSTORE" ]; then
    keytool -genkeypair -v \
      -keystore "$KEYSTORE" \
      -alias andlinktest \
      -keyalg RSA -keysize 2048 -validity 10000 \
      -storepass android -keypass android \
      -dname "CN=Andlink Test, O=Andlink, C=US" >/dev/null 2>&1
    chmod 600 "$KEYSTORE"
  fi

  echo "-- apksigner --"
  "$BT/apksigner" sign \
    --ks "$KEYSTORE" --ks-key-alias andlinktest \
    --ks-pass pass:android --key-pass pass:android \
    --v1-signing-enabled true --v2-signing-enabled true --v3-signing-enabled true \
    --out "$OUT_DIR/droidlinux-test.apk" "$OUT_DIR/aligned.apk"

  echo "-- apksigner verify --"
  "$BT/apksigner" verify --verbose --print-certs "$OUT_DIR/droidlinux-test.apk"

  echo "-- aapt2 dump badging --"
  "$BT/aapt2" dump badging "$OUT_DIR/droidlinux-test.apk"
} >"$LOG" 2>&1

cp "$OUT_DIR/droidlinux-test.apk" "$WORK/droidlinux-test.apk"
echo "built $WORK/droidlinux-test.apk"
grep -E "^(Verifies|Verified using|Signer #1 certificate SHA-256 digest|package:|launchable-activity:|native-code:|sdkVersion:|targetSdkVersion:)" "$LOG" || true
