#!/usr/bin/env bash
# Phase 2 APK preflight acceptance test.
# Builds the project-owned test APK, validates it through the production
# 'andlink apk' CLI/library, and checks negative cases (corrupt, unsupported
# ABI, unsigned). This does NOT claim PackageManager installation; see
# docs/phase-2/apk-installation.md.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"

ANDLINK="$ROOT/target/debug/andlink"
cargo build --workspace --offline --quiet
"$ROOT/scripts/phase2/build-test-apk.sh"

WORK="${ANDLINK_PREFLIGHT_WORK:-$ROOT/.phase2-work/apk-preflight}"
APK="$ROOT/.phase2-work/test-apk/andlink-test.apk"
LOG="$ROOT/.phase2-work/test-apk/build.log"
rm -rf "$WORK"
mkdir -p "$WORK"

fail() { echo "FAIL: $*" >&2; exit 1; }
assert_contains() {
  local file="$1" needle="$2"
  grep -Fq -- "$needle" "$file" || fail "expected $file to contain: $needle"
}

echo "== Phase 2 APK preflight acceptance =="
[ -f "$APK" ] || fail "test APK missing at $APK"

echo "-- apksigner/build evidence --"
assert_contains "$LOG" "Verifies"
assert_contains "$LOG" "package: name='com.example.andlinktest' versionCode='1' versionName='1.0'"
assert_contains "$LOG" "launchable-activity: name='com.example.andlinktest.MainActivity'"

echo "-- inspect JSON --"
"$ANDLINK" apk inspect "$APK" --json > "$WORK/inspect.json"
python3 - "$WORK/inspect.json" "$APK" <<'PY'
import hashlib, json, sys
info = json.load(open(sys.argv[1]))
apk = sys.argv[2]
assert info["package_name"] == "com.example.andlinktest", info
assert info["version_code"] == 1, info
assert info["version_name"] == "1.0", info
assert info["min_sdk"] == 28, info
assert info["target_sdk"] == 37, info
assert info["launcher_activity"] == "com.example.andlinktest.MainActivity", info
assert info["native_abis"] == [], info
assert info["selected_abi"] is None, info
assert info["is_split"] is False and info["requires_splits"] is False, info
assert "v3" in info["signature_schemes"], info["signature_schemes"]
assert info["size_bytes"] == len(open(apk, "rb").read()), info
assert info["sha256"] == hashlib.sha256(open(apk, "rb").read()).hexdigest(), info
print("inspect fields OK:", info["package_name"], info["signature_schemes"], info["sha256"][:16])
PY

echo "-- check JSON --"
"$ANDLINK" apk check "$APK" --json > "$WORK/check.json"
python3 - "$WORK/check.json" <<'PY'
import json, sys
pf = json.load(open(sys.argv[1]))
assert pf["package_name"] == "com.example.andlinktest"
assert pf["launcher_activity"] == "com.example.andlinktest.MainActivity"
assert pf["selected_abi"] is None
assert "v3" in pf["signature_schemes"]
print("preflight OK:", pf["package_name"], pf["version_name"])
PY

echo "-- negative: corrupt APK --"
printf 'this is not a valid apk archive\n' > "$WORK/corrupt.apk"
if "$ANDLINK" apk inspect "$WORK/corrupt.apk" --json > "$WORK/corrupt.json" 2>"$WORK/corrupt.err"; then
  fail "corrupt APK unexpectedly inspected successfully"
fi
python3 - "$WORK/corrupt.json" <<'PY'
import json, sys
e = json.load(open(sys.argv[1]))
assert e["code"] == "InvalidZip", e
print("corrupt APK rejected:", e["code"])
PY

echo "-- negative: unsupported ABI (arm64-v8a only) --"
python3 - "$APK" "$WORK/arm-only.apk" <<'PY'
import sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(src) as zin, zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as zout:
    for item in zin.infolist():
        zout.writestr(item.filename, zin.read(item.filename))
    zout.writestr("lib/arm64-v8a/libandlinktest.so", b"\x7fELF dummy")
PY
if "$ANDLINK" apk check "$WORK/arm-only.apk" --json > "$WORK/arm-check.json" 2>"$WORK/arm-check.err"; then
  fail "arm64-only APK unexpectedly passed install preflight"
fi
python3 - "$WORK/arm-check.json" <<'PY'
import json, sys
e = json.load(open(sys.argv[1]))
assert e["code"] == "UnsupportedAbi", e
assert "x86_64" in e["message"], e
print("ARM-only APK rejected:", e["code"], "-", e["message"])
PY
"$ANDLINK" apk inspect "$WORK/arm-only.apk" --json > "$WORK/arm-inspect.json"
python3 - "$WORK/arm-inspect.json" <<'PY'
import json, sys
i = json.load(open(sys.argv[1]))
assert i["native_abis"] == ["arm64-v8a"], i
assert i["selected_abi"] is None, i
print("ARM-only inspected ABI:", i["native_abis"])
PY

echo "-- negative: unsigned APK --"
python3 - "$APK" "$WORK/unsigned.apk" <<'PY'
import sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(src) as zin, zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as zout:
    for item in zin.infolist():
        if item.filename.startswith("META-INF/"):
            continue
        zout.writestr(item.filename, zin.read(item.filename))
PY
if "$ANDLINK" apk check "$WORK/unsigned.apk" --json > "$WORK/unsigned-check.json" 2>"$WORK/unsigned-check.err"; then
  fail "unsigned APK unexpectedly passed install preflight"
fi
python3 - "$WORK/unsigned-check.json" <<'PY'
import json, sys
e = json.load(open(sys.argv[1]))
assert e["code"] == "UnsignedApk", e
print("unsigned APK rejected:", e["code"])
PY

echo "PASS: APK preflight acceptance (test APK build, metadata, signing schemes, negative cases)"
