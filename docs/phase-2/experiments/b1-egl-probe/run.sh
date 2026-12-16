#!/usr/bin/env bash
# B1 diagnostic: compile a Bionic x86_64 EGL/GLES2 probe and run it as a
# system task through the production andlinkd session (no Phase 1 shims).
set -euo pipefail
cd /home/torchi/Projects/Android-Linux
NDK="$PWD/.phase1-work/android-ndk-r30"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
WORK="$PWD/.phase2-work/b1-egl-probe"
BUNDLE="$PWD/.phase2-work/bundle"
mkdir -p "$WORK"
"$CXX" -O1 -o "$WORK/egl-probe" "$PWD/docs/phase-2/experiments/b1-egl-probe/egl_probe.c" -lEGL -lGLESv2
ls -l "$WORK/egl-probe"
# The probe is copied into the persistent data dir so the session root can
# execute it under /data without modifying the staged payload bundle.
DATA="$WORK/data"
rm -rf "$DATA" "$WORK/logs" "$WORK/state" "$WORK/run"
mkdir -p "$DATA" "$WORK/logs" "$WORK/state" "$WORK/run"
cp "$WORK/egl-probe" "$DATA/egl-probe"
chmod 755 "$DATA/egl-probe"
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
boot_properties = { "ro.hardware.vulkan" = "pastel" }

[[tasks]]
id = "egl-probe"
program = "/data/egl-probe"
args = []
profile = "system"
restart = "never"
EOF
target/debug/andlinkd --config "$WORK/config.toml" >"$WORK/daemon.out" 2>&1 &
PID=$!
for i in $(seq 1 50); do
  if ! kill -0 "$PID" 2>/dev/null; then break; fi
  if target/debug/andlink --config "$WORK/config.toml" status 2>/dev/null | grep -q "task egl-probe: state=exited"; then break; fi
  sleep 0.1
done
target/debug/andlink --config "$WORK/config.toml" status || true
target/debug/andlink --config "$WORK/config.toml" shutdown >/dev/null 2>&1 || true
wait "$PID" || true
echo "--- probe output (session.log) ---"
cat "$WORK/logs/session.log"
