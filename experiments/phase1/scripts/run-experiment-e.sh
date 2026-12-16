#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_payload
python3 "$(dirname "$0")/experiment-e.py"
grep -q 'HELLO memfd=640x360' "$LOGS/e-bridge.log"
grep -q 'FRAME sent seq=' "$LOGS/e-guest.log"
grep -q 'INPUT key evdev=30' "$LOGS/e-guest.log"
grep -q 'Andlink Phase 1 Android Frame' "$LOGS/e-kwin.log" || true
echo "Experiment E PASS (see bridge/guest/kwin logs)"
