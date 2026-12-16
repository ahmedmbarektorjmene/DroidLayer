#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
source "$SCRIPT_DIR/common.sh"
mkdir -p "$W/guest-a" "$W/guest-b" "$W/guest-e" "$W/guest-f" "$W/binder/guest" "$W/root/system/system/lib64" "$W/root/vendor/lib64"

# Project-owned Rust guest binaries (Bionic x86_64, API 37 NDK linker).
(cd "$ROOT/experiments/phase1/guest" && \
  CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$CLANG" \
  cargo build --release --offline --target x86_64-linux-android \
    -p bionic-smoke -p smoke-cdylib -p binder-test -p framework-harness -p frame-client -p sandbox-probe)

G="$ROOT/experiments/phase1/guest/target/x86_64-linux-android/release"
cp "$G/bionic-smoke" "$W/guest-a/bionic-smoke"
cp "$G/libsmoke_cdylib.so" "$W/guest-a/libsmoke_cdylib.so"
cp "$G/prop-exec" "$W/guest-b/prop-exec"
cp "$G/binder-client" "$G/binder-harness" "$G/binder-svc" "$G/binder-probe" "$W/binder/guest/"
cp "$G/prop-exec" "$W/binder/guest/"
cp "$G/framework-harness" "$W/binder/guest/"
cp "$G/frame-client" "$W/guest-e/frame-client"
cp "$G/sandbox-probe" "$W/guest-f/sandbox-probe"

# Experiment B: original DEX from Java source + JNI native library.
mkdir -p "$W/guest-b/classes"
javac -source 8 -target 8 -cp "$W/android-37.0/core-lambda-stubs.jar" \
  -d "$W/guest-b/classes" "$ROOT/experiments/phase1/java/com/andlink/phase1/ArtTest.java"
"$W/android-37.0/d8" --min-api 37 --output "$W/guest-b" \
  $(find "$W/guest-b/classes" -name '*.class' | sort)
"$CLANG" -shared -fPIC -O2 -I"$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/include" \
  "$ROOT/experiments/phase1/java/artjni.c" -o "$W/guest-b/libartjni.so"

# Experiment-only LD_PRELOAD shims (Bionic target).
B="$ROOT/experiments/phase1/binder"
"$CLANG" -shared -fPIC -O2 -Wl,--version-script="$B/binder_nosecctx_shim.map" \
  -Wl,-soname,libandlink-binder-nosecctx.so "$B/binder_nosecctx_shim.c" -o "$W/binder/libandlink-binder-nosecctx.so"
"$CLANG" -shared -fPIC -O2 -Wl,--version-script="$B/libselinux.map" \
  -Wl,-soname,libselinux.so "$B/selinux_shim.c" -o "$W/binder/libselinux.so"
"$CLANG" -shared -fPIC -O2 "$B/framework_shim.c" -o "$W/binder/libandlink-framework-shim.so"
claim() { mkdir -p "$(dirname "$2")"; cp "$1" "$2"; }
claim "$W/binder/libandlink-binder-nosecctx.so" "$W/binder/guest/libandlink-binder-nosecctx.so"
claim "$W/binder/libandlink-framework-shim.so" "$W/binder/guest/libandlink-framework-shim.so"
claim "$W/binder/libandlink-binder-nosecctx.so" "$W/root/system/system/lib64/libandlink-binder-nosecctx.so"
claim "$W/binder/libandlink-framework-shim.so" "$W/root/system/system/lib64/libandlink-framework-shim.so"
claim "$W/binder/libandlink-binder-nosecctx.so" "$W/root/vendor/lib64/libandlink-binder-nosecctx.so"
claim "$W/binder/libandlink-framework-shim.so" "$W/root/vendor/lib64/libandlink-framework-shim.so"
echo "build-guest: done"
