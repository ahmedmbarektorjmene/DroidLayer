#!/usr/bin/env bash
# Build the DEX helper jars that droidlinuxd loads into the Android guest:
#   system/framework/droidlinux-launcher.jar      (system_server entry point)
#   system/framework/droidlinux-input-bridge.jar  (Wayland input injection)
#
# The jars are standalone classes.dex archives. InputManagerGlobal is a hidden
# framework class, so a compile-only stub supplies its signature for javac; the
# stub is never packaged into the DEX output.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUTPUT_DIR="${DROIDLINUX_GUEST_HELPER_OUT:-$ROOT/.phase2-work/overlay-bundle/system/framework}"
ANDROID_JAR="${ANDROID_JAR:-}"
D8_BIN="${D8_BIN:-}"

usage() {
  cat <<'EOF'
usage: scripts/build-guest-helpers.sh [OPTIONS]

Options:
  --output DIR       Directory for the built jars
                     (default: .phase2-work/overlay-bundle/system/framework)
  --android-jar PATH Android platform android.jar
  --d8 PATH          Android build-tools d8 executable
  -h, --help         Show this help

Environment overrides: DROIDLINUX_GUEST_HELPER_OUT, ANDROID_JAR, D8_BIN.
EOF
}

die() {
  echo "build-guest-helpers: $*" >&2
  exit 1
}

need_arg() {
  local opt="$1" val="${2:-}"
  [ -n "$val" ] || die "option $opt requires a value"
  printf '%s' "$val"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) OUTPUT_DIR="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --android-jar) ANDROID_JAR="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --d8) D8_BIN="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

discover_android_jar() {
  if [ -n "$ANDROID_JAR" ]; then
    printf '%s' "$ANDROID_JAR"
    return
  fi
  local candidate
  for candidate in "${HOME}/.proto/bin/android-platform" "$(command -v android-platform 2>/dev/null || true)"; do
    if [ -n "$candidate" ] && [ -e "$candidate" ]; then
      readlink -f "$candidate"
      return 0
    fi
  done
  local sdk
  for sdk in "${ANDROID_SDK_ROOT:-}" "${ANDROID_HOME:-}" /opt/android-sdk "$HOME/Android/Sdk"; do
    [ -n "$sdk" ] || continue
    for ver in android-37.0 android-37 android-36; do
      if [ -f "$sdk/platforms/$ver/android.jar" ]; then
        printf '%s' "$sdk/platforms/$ver/android.jar"
        return
      fi
    done
  done
  return 1
}

discover_d8() {
  if [ -n "$D8_BIN" ]; then
    printf '%s' "$D8_BIN"
    return
  fi
  local candidate
  for candidate in "$(command -v d8 2>/dev/null || true)" "$HOME/.proto/bin/d8"; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
      printf '%s' "$candidate"
      return 0
    fi
  done
  local sdk dir
  for sdk in "${ANDROID_SDK_ROOT:-}" "${ANDROID_HOME:-}" /opt/android-sdk "$HOME/Android/Sdk"; do
    [ -n "$sdk" ] || continue
    for dir in "$sdk"/build-tools/*; do
      candidate="$dir/d8"
      if [ -x "$candidate" ]; then
        printf '%s' "$candidate"
        return
      fi
    done
  done
  return 1
}

ANDROID_JAR="$(discover_android_jar)" || die "android.jar not found (pass --android-jar or set ANDROID_JAR)"
D8_BIN="$(discover_d8)" || die "d8 not found (pass --d8 or set D8_BIN)"
command -v javac >/dev/null 2>&1 || die "javac not found in PATH"
command -v python3 >/dev/null 2>&1 || die "python3 not found in PATH"
[ -f "$ANDROID_JAR" ] || die "android.jar not found: $ANDROID_JAR"
[ -x "$D8_BIN" ] || die "d8 not executable: $D8_BIN"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/droidlinux-guest-helpers.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK"/{stub-classes,launcher-stub-classes,launcher-classes,input-classes,launcher-dex,input-dex}

javac -source 8 -target 8 -Xlint:-options -cp "$ANDROID_JAR" \
  -d "$WORK/stub-classes" "$ROOT/android/input/stubs/android/hardware/input/InputManagerGlobal.java"
javac -source 8 -target 8 -Xlint:-options -cp "$ANDROID_JAR" \
  -d "$WORK/launcher-stub-classes" \
  "$ROOT"/android/launcher/stubs/android/net/*.java
javac -source 8 -target 8 -Xlint:-options \
  -cp "$WORK/launcher-stub-classes:$ANDROID_JAR" \
  -d "$WORK/launcher-classes" \
  "$ROOT/android/launcher/SystemServerLauncher.java" \
  "$ROOT/android/launcher/HostNetworkAgent.java"
javac -source 8 -target 8 -Xlint:-options -cp "$ANDROID_JAR:$WORK/stub-classes" \
  -d "$WORK/input-classes" "$ROOT/android/input/InputBridge.java"

(cd "$WORK/launcher-classes" && jar cf "$WORK/launcher-classes.jar" .)
(cd "$WORK/input-classes" && jar cf "$WORK/input-classes.jar" .)

"$D8_BIN" --min-api 35 --release --lib "$ANDROID_JAR" \
  --output "$WORK/launcher-dex" "$WORK/launcher-classes.jar"
"$D8_BIN" --min-api 35 --release --lib "$ANDROID_JAR" \
  --output "$WORK/input-dex" "$WORK/input-classes.jar"

mkdir -p "$OUTPUT_DIR"
python3 - "$WORK" "$OUTPUT_DIR" <<'PY'
import pathlib
import sys
import zipfile

work = pathlib.Path(sys.argv[1])
out = pathlib.Path(sys.argv[2])
for jar_name, dex_dir in (
    ("droidlinux-launcher.jar", "launcher-dex"),
    ("droidlinux-input-bridge.jar", "input-dex"),
):
    dex = (work / dex_dir / "classes.dex").read_bytes()
    target = out / jar_name
    tmp = out / f".{jar_name}.tmp"
    with zipfile.ZipFile(tmp, "w") as archive:
        info = zipfile.ZipInfo("classes.dex", date_time=(2008, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_STORED
        info.external_attr = 0o644 << 16
        # Keep the stored DEX 4-byte aligned so ART mmaps it directly.
        info.extra = b"\0" * ((-(30 + len(info.filename))) % 4)
        archive.writestr(info, dex)
    tmp.replace(target)
for stale in ("andlink-launcher.jar", "andlink-input-bridge.jar"):
    old = out / stale
    if old.exists():
        old.unlink()
PY

echo "build-guest-helpers: wrote $OUTPUT_DIR/droidlinux-launcher.jar"
echo "build-guest-helpers: wrote $OUTPUT_DIR/droidlinux-input-bridge.jar"
