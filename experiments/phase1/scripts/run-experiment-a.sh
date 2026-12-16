#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_payload
mkdir -p "$LOGS"
mapfile -t BASE < <(base_nsrun_args)
"$NSRUN" "${BASE[@]}" --andlink "$W/guest-a" -- /andlink/bionic-smoke \
  2>&1 | tee "$LOGS/a-bionic-smoke.raw.log" | grep -v 'fsetxattr failed' | tee "$LOGS/a-bionic-smoke.log"
grep -q '\[smoke\] OVERALL=PASS' "$LOGS/a-bionic-smoke.log"
