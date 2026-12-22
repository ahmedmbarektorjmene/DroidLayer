#!/usr/bin/env bash
# B3 acceptance probe: run genuine AOSP 17 hwservicemanager (built from pinned
# source + locked patch series) in the production andlinkd session and exercise
# HIDL service registration/discovery/list, VINTF getTransport, transactions,
# FD passing, UID/PID attribution, death notifications, service notifications,
# the token manager, concurrency, UID authorization denial for non-system UIDs,
# and app-profile device isolation using genuine libhidlbase/libhwbinder clients.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
WORK="$W/b3-hwservicemanager-probe"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
DAEMON_PID=""

"$SCRIPT_DIR/build-hwservicemanager.sh" --stage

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
id = "hwservicemanager"
program = "/system/system_ext/bin/hwservicemanager"
args = []
profile = "system"
restart = "never"
property_permissions = ["hwservicemanager.disabled", "hwservicemanager.ready"]

[[tasks]]
id = "echo-service"
program = "/system/bin/hidl_probe"
args = ["service"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "die-service"
program = "/system/bin/hidl_probe"
args = ["die-service"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "late-service"
program = "/system/bin/hidl_probe"
args = ["late-service"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "system-client"
program = "/system/bin/hidl_probe"
args = ["client"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "root-client"
program = "/system/bin/hidl_probe"
args = ["root-client"]
profile = "system"
restart = "never"

[[tasks]]
id = "concurrency-client"
program = "/system/bin/hidl_probe"
args = ["concurrency"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "death-client"
program = "/system/bin/hidl_probe"
args = ["death"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

[[tasks]]
id = "late-client"
program = "/system/bin/hidl_probe"
args = ["late-client"]
profile = "system"
uid = 1000
gid = 1000
restart = "never"

# Non-system UID policy check. The tasks run in the system profile so they can
# reach /dev/hwbinder, but carry app-range UIDs that hwservicemanager must deny
# add/list while allowing find/transaction.
[[tasks]]
id = "uid10000-auth"
program = "/system/bin/hidl_probe"
args = ["app-auth"]
profile = "system"
uid = 10000
gid = 10000
restart = "never"

[[tasks]]
id = "uid10001-auth"
program = "/system/bin/hidl_probe"
args = ["app-auth"]
profile = "system"
uid = 10001
gid = 10001
restart = "never"

# Confinement check: an app-profile task must not be able to open /dev/hwbinder.
[[tasks]]
id = "app-device-denial"
program = "/system/bin/hidl_probe"
args = ["app-device"]
profile = "app"
uid = 10000
gid = 10000
restart = "never"
EOC

echo "== launching production andlinkd with genuine hwservicemanager =="
target/debug/andlinkd --config "$CFG" >"$WORK/daemon.out" 2>&1 &
DAEMON_PID=$!

for _ in $(seq 1 150); do
  out="$("$ROOT/target/debug/droidlinux" --config "$CFG" status 2>/dev/null || true)"
  if printf '%s\n' "$out" | grep -q 'task system-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task root-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task concurrency-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task death-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task late-client: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task uid10000-auth: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task uid10001-auth: state=exited' && \
     printf '%s\n' "$out" | grep -q 'task app-device-denial: state=exited' && \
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
  "set hwservicemanager.disabled=false" \
  "set hwservicemanager.ready=true" \
  "PASS: defaultServiceManager1_2 non-null" \
  "PASS: IEcho/default discovered via hwservicemanager" \
  "PASS: manager list includes manager, token and IEcho" \
  "PASS: getTransport(IServiceManager) is HWBINDER from VINTF" \
  "PASS: HIDL PING reply and UID/PID attribution" \
  "PASS: HIDL ping transaction ok" \
  "PASS: HIDL echo reply and caller UID" \
  "PASS: HIDL echo transaction ok" \
  "PASS: HIDL FD passing and caller UID/PID" \
  "PASS: HIDL fdEcho transaction ok" \
  "PASS: HIDL preexisting service notification delivered" \
  "PASS: HIDL unregisterForNotifications succeeds" \
  "PASS: ITokenManager/default resolved via hwservicemanager" \
  "PASS: ITokenManager createToken returns token" \
  "PASS: ITokenManager get(token) returns interface" \
  "PASS: ITokenManager unregister(token) succeeds" \
  "CLIENT=PASS" \
  "CONCURRENCY_RESULT=PASS" \
  "LATE_NOTIFY=PASS" \
  "DEATH=PASS" \
  "PASS: app list() returns empty under UID policy" \
  "PASS: app add() denied" \
  "PASS: app transaction allowed" \
  "PASS: forged app service not registered" \
  "APP_AUTH=PASS" \
  "PASS: app profile cannot open /dev/hwbinder" \
  "DEVICE_DENIAL=PASS"; do
  if ! grep -Fq -- "$needle" "$WORK/logs/session.log"; then
    echo "FAIL: missing expected log marker: $needle" >&2
    fail=1
  fi
done
if [ "$(grep -Fc -- "APP_AUTH=PASS" "$WORK/logs/session.log")" -lt 2 ]; then
  echo "FAIL: expected two non-system UID authorization passes" >&2
  fail=1
fi
if [ "$(grep -Fc -- "CLIENT=PASS" "$WORK/logs/session.log")" -lt 2 ]; then
  echo "FAIL: expected system and root HIDL client passes" >&2
  fail=1
fi
if grep -Eq '\[client\] FAIL|CLIENT=FAIL|CONCURRENCY_RESULT=FAIL|DEATH=FAIL|LATE_NOTIFY=FAIL|APP_AUTH=FAIL|DEVICE_DENIAL=FAIL|state=failed|Binder driver could not be opened' "$WORK/logs/session.log" "$WORK/daemon.out"; then
  echo "FAIL: probe reported a failure" >&2
  fail=1
fi
if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "B3_HWSERVICEMANAGER_PROBE=PASS"
