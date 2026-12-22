#!/usr/bin/env bash
# Phase 2 Milestone 1 end-to-end acceptance test.
# Exercises the production Rust host runtime (andlinkd, droidlinux, droidlinux-sandbox)
# against the genuine Android 17 runtime bundle payload prepared for local
# verification. It proves session creation, multi-UID app isolation, Landlock,
# persistent /data across daemon restarts, binderfs presence, restart policy,
# control socket, single-instance lock and graceful shutdown.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"

echo "== Phase 2 Milestone 1 runtime acceptance =="
echo "root: $ROOT"
cargo build --workspace --offline --quiet

BUNDLE="${PHASE2_BUNDLE:-$ROOT/.phase2-work/bundle}"
if [ ! -d "$BUNDLE/system" ] || [ ! -f "$BUNDLE/manifest.toml" ]; then
  "$ROOT/scripts/phase2/stage-dev-bundle.sh"
fi

WORK="${PHASE2_M1_WORK:-$ROOT/.phase2-work/m1-e2e}"
CFG="$WORK/config.toml"
DAEMON_PID=""

cleanup_daemon() {
  if [ -n "$DAEMON_PID" ] && kill -0 "$DAEMON_PID" 2>/dev/null; then
    kill -TERM "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  DAEMON_PID=""
}

clean_workdir() {
  local dir="$1"
  [ -e "$dir" ] || return 0
  if rm -rf "$dir" 2>/dev/null; then
    return 0
  fi
  # App data is owned by host subordinate IDs after a session has run.
  # Enter the session's user-namespace ID layout to hand ownership back to
  # the invoking host user before removing the temporary test directory.
  local host_uid host_gid subuid_base subgid_base
  host_uid="$(id -u)"
  host_gid="$(id -g)"
  subuid_base="$(awk -F: -v u="$(id -un)" '$1 == u { print $2; exit }' /etc/subuid)"
  subgid_base="$(awk -F: -v u="$(id -un)" '$1 == u { print $2; exit }' /etc/subgid)"
  if [ -z "$subuid_base" ] || [ -z "$subgid_base" ]; then
    echo "FAIL: cannot clean $dir: subordinate ID ranges missing" >&2
    return 1
  fi
  unshare --user \
    --map-users "0:${host_uid}:1" --map-users "1:${subuid_base}:65535" \
    --map-groups "0:${host_gid}:1" --map-groups "1:${subgid_base}:65535" \
    --setgroups allow \
    sh -c 'chown -R 0:0 "$1" && chmod -R u+rwX "$1"' sh "$dir"
  rm -rf "$dir"
}

cleanup() {
  cleanup_daemon
}
trap cleanup EXIT

clean_workdir "$WORK"
mkdir -p "$WORK"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

assert_contains() {
  local file="$1" needle="$2"
  grep -Fq -- "$needle" "$file" || fail "expected $file to contain: $needle"
}

wait_status() {
  local pattern="$1" tries="${2:-100}" out=""
  local i
  for ((i = 0; i < tries; i++)); do
    if out="$("$ROOT/target/debug/droidlinux" --config "$CFG" status 2>/dev/null)"; then
      if printf '%s\n' "$out" | grep -Eq -- "$pattern"; then
        printf '%s\n' "$out"
        return 0
      fi
    fi
    sleep 0.1
  done
  echo "---- last status output ----" >&2
  printf '%s\n' "$out" >&2
  echo "---- session log ----" >&2
  tail -40 "$WORK/logs/session.log" >&2 2>/dev/null || true
  fail "status did not match pattern: $pattern"
}

echo "-- CLI init / doctor --"
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-1}"
(
  export XDG_CONFIG_HOME="$WORK/xdg"
  "$ROOT/target/debug/droidlinux" init --bundle "$BUNDLE" >/dev/null
  test -f "$WORK/xdg/droidlinux/config.toml" || fail "init did not write default config"
  if "$ROOT/target/debug/droidlinux" init --bundle "$BUNDLE" >/dev/null 2>&1; then
    fail "init overwrote existing config without --force"
  fi
  "$ROOT/target/debug/droidlinux" init --bundle "$BUNDLE" --force >/dev/null
)

cat > "$CFG" <<EOF
version = 1

[paths]
bundle = "$BUNDLE"
data_dir = "$WORK/data"
logs_dir = "$WORK/logs"
state_dir = "$WORK/state"
run_dir = "$WORK/run"

[daemon]
shutdown_grace_ms = 1500

[session]
binderfs = true

[[tasks]]
id = "persist-write"
program = "/system/bin/sh"
args = ["-c", "echo m1-persistence-token > /data/user/10000/persist.txt && echo write-task-ok"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"
EOF

doctor_out="$("$ROOT/target/debug/droidlinux" --config "$CFG" doctor)"
printf '%s\n' "$doctor_out"
printf '%s\n' "$doctor_out" | grep -Fq "doctor: OK" || fail "doctor did not report OK"

echo "-- run 1: boot session, write persistent app data, single-instance lock, graceful shutdown --"
"$ROOT/target/debug/andlinkd" --config "$CFG" >"$WORK/daemon1.out" 2>&1 &
DAEMON_PID=$!
status1="$(wait_status 'task persist-write: state=exited' 100)"
printf '%s\n' "$status1"
assert_contains "$WORK/logs/session.log" "write-task-ok"

set +e
lock_out="$("$ROOT/target/debug/andlinkd" --config "$CFG" 2>&1)"
lock_rc=$?
set -e
if [ "$lock_rc" -eq 0 ]; then
  fail "second andlinkd instance unexpectedly started while first held the lock"
fi
printf '%s\n' "$lock_out" | grep -Fq "another andlinkd instance holds" || fail "second daemon did not report lock conflict: $lock_out"

DATA_FILE="$WORK/data/user/10000/persist.txt"
[ -f "$DATA_FILE" ] || fail "persistent app data file was not created at $DATA_FILE"
[ "$(cat "$DATA_FILE")" = "m1-persistence-token" ] || fail "persistent app data content mismatch"
SUBUID_BASE="$(awk -F: -v u="$(id -un)" '$1 == u { print $2; exit }' /etc/subuid)"
[ -n "$SUBUID_BASE" ] || fail "cannot find subordinate UID base in /etc/subuid"
EXPECTED_OWNER="$((SUBUID_BASE + 10000 - 1))"
ACTUAL_OWNER="$(stat -c %u "$DATA_FILE")"
[ "$ACTUAL_OWNER" = "$EXPECTED_OWNER" ] || fail "persistent app file owner $ACTUAL_OWNER != expected host subordinate id $EXPECTED_OWNER"

"$ROOT/target/debug/droidlinux" --config "$CFG" shutdown >/dev/null
wait "$DAEMON_PID"
DAEMON_PID=""
[ -f "$WORK/state/state.json" ] || fail "state.json missing after shutdown"
assert_contains "$WORK/state/state.json" '"clean_shutdown": true'
[ ! -e "$WORK/run/andlinkd.sock" ] || fail "control socket not removed on shutdown"
[ ! -e "$WORK/run/andlinkd.pid" ] || fail "pid file not removed on shutdown"
cp "$WORK/logs/session.log" "$WORK/run1-session.log"

echo "-- run 2: persistence, cross-UID denial, Landlock denial, binderfs, restart policy, clean shutdown --"
rm -f "$WORK/logs/session.log"
# A world-readable file under /data is visible through the bind mount and
# readable by DAC, so denial proves the app's Landlock ruleset restricts it.
printf 'host-readable\n' > "$WORK/data/landlock-probe.txt"
chmod 0644 "$WORK/data/landlock-probe.txt"
cat > "$CFG" <<EOF
version = 1

[paths]
bundle = "$BUNDLE"
data_dir = "$WORK/data"
logs_dir = "$WORK/logs"
state_dir = "$WORK/state"
run_dir = "$WORK/run"

[daemon]
shutdown_grace_ms = 1500

[session]
binderfs = true

[[tasks]]
id = "persist-check"
program = "/system/bin/sh"
args = ["-c", "cat /data/user/10000/persist.txt"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"

[[tasks]]
id = "cross-uid"
program = "/system/bin/sh"
args = ["-c", "if cat /data/user/10000/persist.txt >/dev/null 2>&1; then echo CROSS_UID_READ_SUCCEEDED; exit 42; else echo CROSS_UID_DENIED; exit 0; fi"]
profile = "app"
uid = 10001
gid = 10001
restart = "never"

[[tasks]]
id = "landlock-probe"
program = "/system/bin/sh"
args = ["-c", "if cat /data/landlock-probe.txt >/dev/null 2>&1; then echo LANDLOCK_READ_SUCCEEDED; exit 42; else echo LANDLOCK_DENIED; exit 0; fi"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"

[[tasks]]
id = "binder-check"
program = "/system/bin/sh"
args = ["-c", "ls -l /dev/binder /dev/binderfs/binder"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"

[[tasks]]
id = "tmpfs-check"
program = "/system/bin/sh"
args = ["-c", "echo tmp-ok > /tmp/m1-tmpfile && cat /tmp/m1-tmpfile"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"

[[tasks]]
id = "restart-probe"
program = "/system/bin/sh"
args = ["-c", "exit 3"]
profile = "app"
uid = 10002
gid = 10002
restart = "on_failure"
restart_backoff_ms = 100
EOF

"$ROOT/target/debug/andlinkd" --config "$CFG" >"$WORK/daemon2.out" 2>&1 &
DAEMON_PID=$!
wait_status 'task persist-check: state=exited' 100 >/dev/null
wait_status 'task cross-uid: state=exited' 100 >/dev/null
wait_status 'task landlock-probe: state=exited' 100 >/dev/null
wait_status 'task binder-check: state=exited' 100 >/dev/null
wait_status 'task tmpfs-check: state=exited' 100 >/dev/null
wait_status 'task restart-probe: state=(running|restarting|starting).*restarts=[1-9]' 100 >/dev/null
status2="$("$ROOT/target/debug/droidlinux" --config "$CFG" status)"
printf '%s\n' "$status2"

LOG2="$WORK/logs/session.log"
assert_contains "$LOG2" "m1-persistence-token"
assert_contains "$LOG2" "CROSS_UID_DENIED"
assert_contains "$LOG2" "LANDLOCK_DENIED"
assert_contains "$LOG2" "/dev/binderfs/binder"
assert_contains "$LOG2" "tmp-ok"
if grep -Fq "CROSS_UID_READ_SUCCEEDED" "$LOG2"; then
  fail "cross-UID read was not blocked"
fi
if grep -Fq "LANDLOCK_READ_SUCCEEDED" "$LOG2"; then
  fail "Landlock did not block reading a world-readable file outside app data"
fi
ACTUAL_OWNER_10001="$(stat -c %u "$WORK/data/user/10001")"
EXPECTED_OWNER_10001="$((SUBUID_BASE + 10001 - 1))"
[ "$ACTUAL_OWNER_10001" = "$EXPECTED_OWNER_10001" ] || fail "app 10001 data owner mismatch: $ACTUAL_OWNER_10001 != $EXPECTED_OWNER_10001"

"$ROOT/target/debug/droidlinux" --config "$CFG" shutdown >/dev/null
wait "$DAEMON_PID"
DAEMON_PID=""
assert_contains "$WORK/state/state.json" '"clean_shutdown": true'
[ ! -e "$WORK/run/andlinkd.sock" ] || fail "control socket not removed after run 2"
cp "$WORK/logs/session.log" "$WORK/run2-session.log"

echo "PASS: Milestone 1 acceptance (session sandbox, multi-UID isolation, Landlock, persistent /data, binderfs, restart policy, control plane, graceful shutdown)"
