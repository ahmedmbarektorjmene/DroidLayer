#!/usr/bin/env bash
# B2 diagnostic: call genuine Android 17 libselinux functions from a Bionic
# process in the production andlinkd session to identify the exact missing
# host SELinux interface that aborts servicemanager/hwservicemanager.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
ROOT="$PWD"
NDK="$ROOT/.phase1-work/android-ndk-r30"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
WORK="$ROOT/.phase2-work/b2-selinux-probe"
BUNDLE="$ROOT/.phase2-work/bundle"
mkdir -p "$WORK"
"$CXX" -O1 -o "$WORK/selinux-probe" "$ROOT/docs/phase-2/experiments/b2-selinux-probe/selinux_probe.c" -ldl
DATA="$WORK/data"
rm -rf "$DATA" "$WORK/logs" "$WORK/state" "$WORK/run"
mkdir -p "$DATA" "$WORK/logs" "$WORK/state" "$WORK/run"
cp "$WORK/selinux-probe" "$DATA/selinux-probe"
chmod 755 "$DATA/selinux-probe"
cat > "$WORK/config.toml" <<EOC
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
id = "selinux-probe"
program = "/data/selinux-probe"
args = []
profile = "system"
restart = "never"
EOC
target/debug/andlinkd --config "$WORK/config.toml" >"$WORK/daemon.out" 2>&1 &
PID=$!
for i in $(seq 1 100); do
  if ! kill -0 "$PID" 2>/dev/null; then break; fi
  if target/debug/andlink --config "$WORK/config.toml" status 2>/dev/null | grep -q "task selinux-probe: state=exited"; then break; fi
  sleep 0.1
done
target/debug/andlink --config "$WORK/config.toml" status || true
target/debug/andlink --config "$WORK/config.toml" shutdown >/dev/null 2>&1 || true
wait "$PID" || true
echo "--- probe output (session.log) ---"
cat "$WORK/logs/session.log"
