#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_payload
mkdir -p "$LOGS"
mapfile -t BASE < <(base_nsrun_args)
ENVARGS=()
while read -r export_kw key val; do
  if [ "$export_kw" = "export" ] && [ -n "$key" ] && [ -n "$val" ]; then
    ENVARGS+=(--env "$key=$val")
  fi
done < "$W/data/system/environ/classpath"
PROPS=(
  ro.build.version.sdk=37 ro.build.version.release=17
  ro.product.cpu.abilist=x86_64 ro.product.cpu.abilist64=x86_64 ro.product.cpu.abilist32=
  ro.zygote=zygote64 ro.debuggable=1 ro.hardware=andlink
  ro.andlink.phase=1 persist.sys.dalvik.vm.lib.2=libart.so
)
run_mode() {
  local tag="$1" extra="$2"
  "$NSRUN" "${BASE[@]}" "${ENVARGS[@]}" --andlink "$W/guest-b" --bind "$W/guest-b:/data/local/tmp/art" \
    -- /andlink/prop-exec "${PROPS[@]}" -- \
    /apex/com.android.art/bin/dalvikvm64 -Xgc:CMC $extra \
    -Dandlink.jni=/data/local/tmp/art/libartjni.so -cp /andlink/classes.dex \
    com.andlink.phase1.ArtTest all 2>&1 | tee "$LOGS/b-art-$tag.raw.log" | grep -v 'fsetxattr failed' > "$LOGS/b-art-$tag.log"
  grep -q '\[art\] OVERALL=PASS' "$LOGS/b-art-$tag.log"
}
run_mode default ""
run_mode int "-Xint"
