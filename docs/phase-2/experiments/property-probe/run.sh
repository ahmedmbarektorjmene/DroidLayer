#!/usr/bin/env bash
# B4 diagnostic: exercise the production Rust property service through the
# production andlinkd session using genuine Android 17 getprop/setprop
# binaries. Verifies boot props, explicit ACL grant, default deny, property
# type validation, ro.* write-once semantics and control-property rejection.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
ROOT="$PWD"
BUNDLE="$ROOT/.phase2-work/bundle"
WORK="$ROOT/.phase2-work/property-probe"
rm -rf "$WORK"
mkdir -p "$WORK"/{logs,state,run,data}
cat > "$WORK/data/allowed_probe.sh" <<'EOS'
#!/system/bin/sh
echo "PROBE allowed: ro.property_service.version=$(getprop ro.property_service.version)"
echo "PROBE allowed: ro.build.fingerprint=$(getprop ro.build.fingerprint)"
echo "PROBE allowed: ro.product.cpu.abilist=$(getprop ro.product.cpu.abilist)"
echo "PROBE allowed: ro.vendor.api_level=$(getprop ro.vendor.api_level)"
echo "PROBE allowed: ro.build.version.sdk=$(getprop ro.build.version.sdk)"
setprop test.andlink.value hello
echo "PROBE allowed: set hello rc=$? get=$(getprop test.andlink.value)"
setprop test.andlink.value world
echo "PROBE allowed: set world rc=$? get=$(getprop test.andlink.value)"
setprop denied.andlink.value hacked
echo "PROBE allowed: ungranted rc=$? get=$(getprop denied.andlink.value)"
setprop servicemanager.ready true
echo "PROBE allowed: bool true rc=$? get=$(getprop servicemanager.ready)"
setprop servicemanager.ready yes
echo "PROBE allowed: bool invalid rc=$? get=$(getprop servicemanager.ready)"
setprop ro.build.version.sdk 99
echo "PROBE allowed: ro update rc=$? get=$(getprop ro.build.version.sdk)"
setprop ctl.start surfaceflinger
echo "PROBE allowed: ctl rc=$?"
echo "PROBE allowed: ALLOWED_DONE"
EOS
chmod 755 "$WORK/data/allowed_probe.sh"
cat > "$WORK/data/ungranted_probe.sh" <<'EOS'
#!/system/bin/sh
setprop ungranted.andlink.value hacked
echo "PROBE ungranted: rc=$? get=$(getprop ungranted.andlink.value)"
sleep 1
echo "PROBE ungranted: UNGRANTED_DONE"
EOS
chmod 755 "$WORK/data/ungranted_probe.sh"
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
id = "allowed-probe"
program = "/system/bin/sh"
args = ["/data/allowed_probe.sh"]
profile = "system"
restart = "never"
property_permissions = ["test.andlink.*", "servicemanager.ready", "ro.build.version.sdk"]

[[tasks]]
id = "ungranted-probe"
program = "/system/bin/sh"
args = ["/data/ungranted_probe.sh"]
profile = "system"
restart = "never"

[[tasks]]
id = "app-probe"
program = "/system/bin/sh"
args = ["-c", "setprop app.andlink.value hacked; echo app_rc=$?; echo app_get=\$(getprop app.andlink.value); echo PROBE app: APP_DONE"]
profile = "app"
uid = 10001
gid = 10001
restart = "never"
EOF
target/debug/andlinkd --config "$WORK/config.toml" >"$WORK/daemon.out" 2>&1 &
PID=$!
sleep 4
target/debug/andlink --config "$WORK/config.toml" status || true
target/debug/andlink --config "$WORK/config.toml" shutdown >/dev/null || true
wait "$PID" || true
echo "--- daemon ---"; cat "$WORK/daemon.out"
echo "--- session ---"; cat "$WORK/logs/session.log"
