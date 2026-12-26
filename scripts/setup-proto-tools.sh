#!/usr/bin/env bash
# Install the pinned toolchain declared in .prototools via proto.
# Proto's zip unpacker currently skips archive symlinks; the NDK r30 zip ships
# 39 relative symlinks (clang, clang++, ld, libc++.so, ...), so restore any
# missing ones from the archive cached by proto.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

command -v proto >/dev/null 2>&1 || {
  echo "setup-proto-tools: proto not found; install https://moonrepo.dev/proto" >&2
  exit 1
}

proto install "$@"

PROTO_HOME_DIR="${PROTO_HOME:-$HOME/.proto}"
export PROTO_HOME_DIR

python3 - "$PROTO_HOME_DIR" <<'PY'
import glob
import os
import pathlib
import sys
import zipfile

proto_home = pathlib.Path(sys.argv[1])
ndk_base = proto_home / "tools" / "android-ndk"
roots = []
if ndk_base.is_dir():
    for entry in ndk_base.iterdir():
        if entry.is_dir() and (entry / "source.properties").is_file():
            roots.append(entry)
if not roots:
    sys.exit(0)

cache_dir = proto_home / "cache" / "requests-v2" / "content-v2" / "sha256"
archives = []
for path in glob.glob(str(cache_dir / "*" / "*" / "*")):
    try:
        size = os.stat(path).st_size
    except OSError:
        continue
    if size < 100_000_000:
        continue
    try:
        with zipfile.ZipFile(path) as zf:
            names = zf.namelist()
            if any(name.startswith("android-ndk-") and "/toolchains/" in name for name in names):
                for info in zf.infolist():
                    if ((info.external_attr >> 16) & 0o170000) != 0o120000:
                        continue
                    prefix, _, rel = info.filename.partition("/")
                    if not rel:
                        continue
                    for ndk_root in roots:
                        dest = ndk_root / rel
                        if dest.exists() or dest.is_symlink():
                            continue
                        dest.parent.mkdir(parents=True, exist_ok=True)
                        os.symlink(zf.read(info).decode("utf-8"), dest)
                archives.append(path)
    except (OSError, zipfile.BadZipFile):
        continue
PY

for tool in aapt2 aidl apksigner d8 dexdump zipalign ndk-build; do
  if [ ! -x "$PROTO_HOME_DIR/bin/$tool" ]; then
    echo "setup-proto-tools: missing proto tool shim: $tool" >&2
    exit 1
  fi
done
if [ ! -e "$PROTO_HOME_DIR/bin/android-platform" ]; then
  echo "setup-proto-tools: missing proto android-platform shim" >&2
  exit 1
fi
echo "setup-proto-tools: proto toolchain ready in $PROTO_HOME_DIR"
