#!/usr/bin/env bash
# B1 diagnostic: load the pinned-source Bionic SwiftShader vulkan.pastel.so
# directly through the genuine Android 17 ICD/HAL interface in a production
# andlinkd session (bypassing the framework loader property selection).
set -euo pipefail
cd "$(dirname "$0")/../../../.."
ROOT="$PWD"
NDK="$ROOT/.phase1-work/android-ndk-r30"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
WORK="$ROOT/.phase2-work/b1-icd-probe"
BUNDLE="$ROOT/.phase2-work/bundle"
SWIFTSHADER="$ROOT/.phase2-work/swiftshader/vulkan.pastel.so"
if [ ! -f "$SWIFTSHADER" ]; then
  echo "missing $SWIFTSHADER; run scripts/phase2/build-swiftshader.sh first" >&2
  exit 1
fi
mkdir -p "$WORK"
"$CXX" -O1 -o "$WORK/icd-probe" "$ROOT/docs/phase-2/experiments/b1-vulkan-probe/icd_probe.c" -ldl
DATA="$WORK/data"
rm -rf "$DATA" "$WORK/logs" "$WORK/state" "$WORK/run"
mkdir -p "$DATA" "$WORK/logs" "$WORK/state" "$WORK/run"
cp "$WORK/icd-probe" "$DATA/icd-probe"
chmod 755 "$DATA/icd-probe"
cat > "$WORK/config.toml" <<EOF
version = 1

[paths]
bundle = "$BUNDLE"
data_dir = "$DATA"
logs_dir = "$WORK/logs"
state_dir = "$WORK/state"
run_dir = "$WORK/run"

[daemon]
shutdown_grace_ms = 500

[session]
binderfs = true

[[tasks]]
id = "icd-probe"
program = "/data/icd-probe"
args = []
profile = "system"
restart = "never"
EOF
target/debug/andlinkd --config "$WORK/config.toml" >"$WORK/daemon.out" 2>&1 &
PID=$!
for i in $(seq 1 100); do
  if ! kill -0 "$PID" 2>/dev/null; then break; fi
  if target/debug/andlink --config "$WORK/config.toml" status 2>/dev/null | grep -q "task icd-probe: state=exited"; then break; fi
  sleep 0.1
done
target/debug/andlink --config "$WORK/config.toml" status || true
target/debug/andlink --config "$WORK/config.toml" shutdown >/dev/null 2>&1 || true
wait "$PID" || true
echo "--- probe output (session.log) ---"
cat "$WORK/logs/session.log"
