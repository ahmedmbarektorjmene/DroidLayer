#!/usr/bin/env bash
# Build Android-Linux's GPU forwarding stack (adapted Droidloom architecture):
#   - droidlinux-gpu-server (host Vulkan replay server)
#   - droidlinux-gpu-allocator (host dma-buf allocator for gralloc)
#   - vulkan.droidlinux.so (guest Android Vulkan ICD)
#
# Sources live in android/gpu/forward (GPL-3.0-or-later, see LICENSE/README).
# The guest ICD is cross-compiled with the Phase 1 NDK r30; the host pieces
# use the installed Rust toolchain and host g++ with Vulkan headers.
#
# Usage: scripts/build-gpu-forward.sh [--stage] [--install] [--prefix PREFIX]
#   --stage    Stage vulkan.droidlinux.so into the compiled overlay bundle.
#   --install  Install host server/allocator into PREFIX/bin (default $HOME/.local).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
OUT="${GPU_FORWARD_BUILD_DIR:-$W/build-gpu-forward}"
CARGO_TARGET_DIR="${GPU_FORWARD_CARGO_TARGET_DIR:-$W/gpu-forward-target}"
discover_ndk() {
  if [ -n "${ANDLINK_NDK:-}" ]; then
    printf '%s' "$ANDLINK_NDK"
    return 0
  fi
  local candidate
  for candidate in "$(command -v ndk-build 2>/dev/null || true)" "$HOME/.proto/bin/ndk-build"; do
    if [ -n "$candidate" ] && [ -e "$candidate" ]; then
      dirname "$(readlink -f "$candidate")"
      return 0
    fi
  done
  return 1
}
NDK="$(discover_ndk)" || {
  echo "build-gpu-forward: Android NDK not found; run 'proto install' (or set ANDLINK_NDK)" >&2
  exit 1
}
SYSTEM_LIBDIR="${ANDLINK_PAYLOAD_LIBDIR:-$ROOT/.phase1-work/root/system/system/lib64}"
VENDOR_LIBDIR="${ANDLINK_PAYLOAD_VENDOR_LIBDIR:-$ROOT/.phase1-work/root/vendor/lib64}"
OVERLAY="${PHASE2_OVERLAY_BUNDLE:-$W/overlay-bundle}"
PREFIX="${PREFIX:-$HOME/.local}"
WORKSPACE="$ROOT/android/gpu/forward"
HAL_DIR="$ROOT/android/graphics"
STAGE=0
INSTALL=0

usage() {
  sed -n '1,13p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --stage) STAGE=1 ;;
    --install) INSTALL=1 ;;
    --prefix) shift; PREFIX="${1:?--prefix needs a path}" ;;
    --prefix=*) PREFIX="${1#*=}" ;;
    -h|--help) usage; exit 0 ;;
    *) echo "build-gpu-forward: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

need() {
  if [ ! -e "$1" ]; then
    echo "build-gpu-forward: missing $1${2:+ ($2)}" >&2
    exit 1
  fi
}

CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android37-clang"
if [ ! -x "$CXX" ]; then
  CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android31-clang"
fi
LINKER="$CXX"
need "$CXX" "Android NDK r30"
need "$WORKSPACE/Cargo.toml" "GPU forwarding sources"
need "$HAL_DIR/host_allocator.cpp" "host GPU allocator"
need "$SYSTEM_LIBDIR/libnativewindow.so" "payload system libs"
mkdir -p "$OUT" "$CARGO_TARGET_DIR"

echo "== building droidlinux-gpu-server =="
CARGO_TARGET_DIR="$CARGO_TARGET_DIR" cargo build \
  --manifest-path "$WORKSPACE/Cargo.toml" \
  -p droidlinux-gpu-server --release --offline
cp "$CARGO_TARGET_DIR/release/droidlinux-gpu-server" "$OUT/droidlinux-gpu-server"

echo "== building vulkan.droidlinux.so (x86_64-linux-android) =="
RUSTFLAGS="-C link-arg=-Wl,-soname,vulkan.droidlinux.so -L native=$SYSTEM_LIBDIR -L native=$VENDOR_LIBDIR" \
CARGO_TARGET_DIR="$CARGO_TARGET_DIR" \
CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$LINKER" \
cargo build --manifest-path "$WORKSPACE/Cargo.toml" \
  -p droidlinux-vulkan --release --target x86_64-linux-android --offline
cp "$CARGO_TARGET_DIR/x86_64-linux-android/release/libdroidlinux_vulkan.so" "$OUT/vulkan.droidlinux.so"

echo "== building droidlinux-gpu-allocator =="
g++ -std=c++17 -O2 -Wall -Wextra -Wno-unused-parameter \
  "$HAL_DIR/host_allocator.cpp" -o "$OUT/droidlinux-gpu-allocator" -lvulkan

chmod 755 "$OUT/droidlinux-gpu-server" "$OUT/droidlinux-gpu-allocator"
chmod 644 "$OUT/vulkan.droidlinux.so"
(cd "$OUT" && sha256sum droidlinux-gpu-server droidlinux-gpu-allocator vulkan.droidlinux.so | tee SHA256SUMS)

if [ "$STAGE" = 1 ]; then
  echo "== staging guest Vulkan ICD into overlay bundle =="
  mkdir -p "$OVERLAY/vendor/lib64/hw"
  cp "$OUT/vulkan.droidlinux.so" "$OVERLAY/vendor/lib64/hw/vulkan.droidlinux.so"
  chmod 644 "$OVERLAY/vendor/lib64/hw/vulkan.droidlinux.so"
  echo "staged: $OVERLAY/vendor/lib64/hw/vulkan.droidlinux.so"
fi

if [ "$INSTALL" = 1 ]; then
  echo "== installing host GPU forwarding binaries into $PREFIX/bin =="
  mkdir -p "$PREFIX/bin"
  install -m 755 "$OUT/droidlinux-gpu-server" "$PREFIX/bin/droidlinux-gpu-server"
  install -m 755 "$OUT/droidlinux-gpu-allocator" "$PREFIX/bin/droidlinux-gpu-allocator"
  echo "installed: $PREFIX/bin/droidlinux-gpu-server"
  echo "installed: $PREFIX/bin/droidlinux-gpu-allocator"
fi
