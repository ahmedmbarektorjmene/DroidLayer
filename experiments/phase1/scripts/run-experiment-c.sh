#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_payload
mkdir -p "$LOGS"
MAP="0:$(id -u):1,1:100000:65535"
mapfile -t BASE < <(base_nsrun_args)
"$NSRUN" "${BASE[@]}" --binderfs --andlink "$W/binder/guest" \
  --bind "$W/binder/libselinux.so:/system/lib64/libselinux.so" \
  --map "$MAP" --gid-map "$MAP" \
  --env LD_PRELOAD=/system/lib64/libandlink-binder-nosecctx.so \
  -- /andlink/prop-exec servicemanager.ready=true -- /andlink/binder-harness 2>&1 | tee "$LOGS/c-binder.raw.log" | \
  grep -a -v -E 'fsetxattr failed|option\[' > "$LOGS/c-binder.log"
grep -q '\[harness\] HARNESS=PASS' "$LOGS/c-binder.log"
