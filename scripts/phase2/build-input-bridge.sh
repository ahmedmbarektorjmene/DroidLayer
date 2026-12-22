#!/usr/bin/env bash
# Build the guest-side input bridge jar from android/input/InputBridge.java.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE1_WORK:-$ROOT/.phase1-work}"
OUT="${PHASE2_OVERLAY_BUNDLE:-$ROOT/.phase2-work/overlay-bundle}"
D8="$W/android-37.0/d8"
ANDROID_JAR="${ANDROID_JAR:-/opt/android-sdk/platforms/android-37.0/android.jar}"
SRC="$ROOT/android/input/InputBridge.java"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/stub/android/hardware/input" "$TMP/stub-classes" "$TMP/classes" "$TMP/dex" "$OUT/system/framework"
cat > "$TMP/stub/android/hardware/input/InputManagerGlobal.java" <<'JAVA'
package android.hardware.input;
import android.view.InputEvent;
public class InputManagerGlobal {
    public static InputManagerGlobal getInstance() { throw new RuntimeException("stub"); }
    public boolean injectInputEvent(InputEvent event, int mode) { throw new RuntimeException("stub"); }
}
JAVA
javac -source 8 -target 8 -bootclasspath "$ANDROID_JAR" -d "$TMP/stub-classes" \
  "$TMP/stub/android/hardware/input/InputManagerGlobal.java"
javac -source 8 -target 8 -bootclasspath "$ANDROID_JAR" -cp "$TMP/stub-classes" -d "$TMP/classes" "$SRC"
"$D8" --lib "$W/android-37.0/lib/d8.jar" --min-api 26 --output "$TMP/dex" \
  $(find "$TMP/classes" -name '*.class' -print)
rm -f "$OUT/system/framework/droidlinux-input-bridge.jar"
(cd "$TMP/dex" && zip -q -j "$OUT/system/framework/droidlinux-input-bridge.jar" classes.dex)
echo "build-input-bridge: staged $OUT/system/framework/droidlinux-input-bridge.jar"