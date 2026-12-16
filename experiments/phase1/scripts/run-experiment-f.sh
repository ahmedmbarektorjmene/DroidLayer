#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_payload
mkdir -p "$LOGS"
MAP="0:$(id -u):1,1:100000:65535"
FIX="$W/data-f"
mkdir -p "$FIX/user/10000" "$FIX/user/10001"
printf 'fixture-other-secret\n' > "$FIX/user/10001/secret.txt"
printf 'fixture-other-secret\n' > "$FIX/user/10000/secret.txt"
printf 'host-secret-outside-app\n' > "$FIX/host-secret.txt"
chmod 644 "$FIX/user/10001/secret.txt" "$FIX/user/10000/secret.txt" "$FIX/host-secret.txt"
mapfile -t BASE < <(base_nsrun_args)
for uid in 10000 10001; do
  "$NSRUN" "${BASE[@]}" --data "$FIX" --tmpfs-data --binderfs \
    --bind "$W/guest-f:/andlink" --map "$MAP" --gid-map "$MAP" \
    --uid "$uid" --gid "$uid" --landlock-app "$uid" --seccomp-app \
    -- /andlink/sandbox-probe 2>&1 | tee "$LOGS/f-sandbox-$uid.log"
  grep -q '\[sandbox\] RESULT=PASS' "$LOGS/f-sandbox-$uid.log"
done
