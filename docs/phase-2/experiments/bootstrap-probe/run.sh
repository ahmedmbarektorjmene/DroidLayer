#!/usr/bin/env bash
# Phase 2 diagnostic (B4): try genuine servicemanager and hwservicemanager as
# production system tasks with no Phase 1 shims. Documents the property-service
# dependency that currently prevents Android bootstrap.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
ROOT="$PWD"
BUNDLE="$ROOT/.phase2-work/bundle"
WORK="$ROOT/.phase2-work/bootstrap-probe"
rm -rf "$WORK"; mkdir -p "$WORK"/{logs,state,run,data}
cat > "$WORK/config.toml" <<EOF
version = 1

[paths]
bundle = "$BUNDLE"
data_dir = "$WORK/data"
logs_dir = "$WORK/logs"
state_dir = "$WORK/state"
run_dir = "$WORK/run"

[daemon]
shutdown_grace_ms = 500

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
id = "hwservicemanager"
program = "/system_ext/bin/hwservicemanager"
args = []
profile = "system"
restart = "never"
property_permissions = ["hwservicemanager.*"]
EOF
target/debug/andlinkd --config "$WORK/config.toml" >"$WORK/daemon.out" 2>&1 &
PID=$!
sleep 3
target/debug/andlink --config "$WORK/config.toml" status || true
target/debug/andlink --config "$WORK/config.toml" shutdown >/dev/null || true
wait "$PID" || true
echo "--- daemon ---"; cat "$WORK/daemon.out"
echo "--- session ---"; cat "$WORK/logs/session.log"
