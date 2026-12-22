#!/usr/bin/env bash
# B2/B3 acceptance probe: run genuine AOSP 17 servicemanager (built from pinned
# source + locked patch series) in the production andlinkd session and exercise
# Binder service registration, discovery/list, transactions, FD passing,
# UID/PID attribution, death notifications, concurrency and authorization
# denial for app UIDs using genuine libbinder clients/services.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
WORK="$W/b2-binder-probe"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
DAEMON_PID=""

"$SCRIPT_DIR/build-servicemanager.sh" --stage

clean_workdir() {
  local dir="$1"
  [ -e "$dir" ] || return 0
  if rm -rf "$dir" 2>/dev/null; then
    return 0
  fi
  local host_uid host_gid subuid_base subgid_base
  host_uid="$(id -u)"
  host_gid="$(id -g)"
  subuid_base="$(awk -F: -v u="$(id -un)" '$1 == u { print $2; exit }' /etc/subuid)"
  subgid_base="$(awk -F: -v u="$(id -un)" '$1 == u { print $2; exit }' /etc/subgid)"
  unshare --user \
    --map-users "0:${host_uid}:1" --map-users "1:${subuid_base}:65535" \
    --map-groups "0:${host_gid}:1" --map-groups "1:${subgid_base}:65535" \
    --setgroups allow \
    sh -c 'chown -R 0:0 "$1" && chmod -R u+rwX "$1"' sh "$dir"
  rm -rf "$dir"
}

cleanup() {
  if [ -n "$DAEMON_PID" ] && kill -0 "$DAEMON_PID" 2>/dev/null; then
    "$ROOT/target/debug/droidlinux" --config "$WORK/config.toml" shutdown >/dev/null 2>&1 || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

cargo build --workspace --offline --quiet
clean_workdir "$WORK"
mkdir -p "$WORK"/{logs,state,run,data}
CFG="$WORK/config.toml"
cat > "$CFG" <<EOC
version = 1

[paths]
bundle = "$OVERLAY"
data_dir = "$WORK/data"
logs_dir = "$WORK/logs"
state_dir = "$WORK/state"
run_dir = "$WORK/run"

[daemon]
shutdown_grace_ms = 1000

[session]
binderfs = true

[[tasks]]
id = "servicemanager"
program = "/system/bin/servicemanager"
args = []
profile = "system"
restart = "never"
property_permissions = ["servicemanager.ready"]

[[tasks]]
id = "echo-service"
program = "/system/bin/binder_service"
args = ["echo"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "die-service"
program = "/system/bin/binder_service"
args = ["die"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "system-client"
program = "/system/bin/binder_client"
args = ["client"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "root-client"
program = "/system/bin/binder_client"
args = ["client"]
profile = "system"
restart = "never"

[[tasks]]
id = "concurrency-client"
program = "/system/bin/binder_client"
args = ["concurrency"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "death-client"
program = "/system/bin/binder_client"
args = ["death"]
profile = "system"
restart = "never"

[[tasks]]
id = "app-client"
program = "/system/bin/binder_client"
args = ["client"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"

[[tasks]]
id = "app-auth"
program = "/system/bin/binder_client"
args = ["app-auth"]
profile = "app"
uid = 10001
gid = 10001
restart = "never"
EOC

echo "== launching production andlinkd with genuine servicemanager =="
target/debug/andlinkd --config "$CFG" >"$WORK/daemon.out" 2>&1 &
DAEMON_PID=$!

# Wait for all probe clients to finish (they bound their own waits; this gives
# the death probe its 3s live window plus a margin).
for _ in $(seq 1 100); do
  out="$("$ROOT/target/debug/droidlinux" --config "$CFG" status 2>/dev/null || true)"
  if printf '%s\n' "$out" | grep -q 'task system-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task root-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task concurrency-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task death-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task app-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task app-auth: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task die-service: state=exited'; then
    break
  fi
  sleep 0.1
done

echo "== status =="
"$ROOT/target/debug/droidlinux" --config "$CFG" status
"$ROOT/target/debug/droidlinux" --config "$CFG" shutdown >/dev/null 2>&1 || true
wait "$DAEMON_PID" || true
DAEMON_PID=""

echo "== session log =="
cat "$WORK/logs/session.log"

fail=0
for needle in \
  "PASS: system listServices includes manager and echo" \
  "PASS: PING reply and UID/PID attribution" \
  "PASS: ECHO_STRING and caller UID" \
  "PASS: FD passing and caller UID" \
  "WHO caller/server identity (service uid 1000)" \
  "CLIENT=PASS" \
  "CONCURRENCY_RESULT=PASS" \
  "DEATH=PASS" \
  "PASS: linkToDeath" \
  "PASS: death notification received" \
  "PASS: app listServices denied with EX_SECURITY" \
  "PASS: app addService denied with EX_SECURITY" \
  "PASS: app checkService(find) allowed" \
  "PASS: app transaction to service allowed" \
  "PASS: forged app service not registered" \
  "APP_AUTH=PASS" \
  "SELinux unavailable; using UID-based service manager access policy"; do
  if ! grep -Fq -- "$needle" "$WORK/logs/session.log"; then
    echo "FAIL: missing expected log marker: $needle" >&2
    fail=1
  fi
done
if grep -Eq '\[client\] FAIL|CLIENT=FAIL|CONCURRENCY_RESULT=FAIL|DEATH=FAIL|APP_AUTH=FAIL|state=failed' "$WORK/logs/session.log" "$WORK/daemon.out"; then
  echo "FAIL: probe reported a failure" >&2
  fail=1
fi
if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "B2_B3_PROBE=PASS"