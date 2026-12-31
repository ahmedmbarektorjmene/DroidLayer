#!/usr/bin/env bash
# Apply a verified LiteGapps archive into a staged Android bundle.
# Usage: install-gapps.sh STAGE --archive PATH [--apksigner PATH] [--overlay-dir DIR]
set -Eeuo pipefail
umask 022
STAGE=""
ARCHIVE=""
APKSIGNER=""
OVERLAY_DIR=""
EXPECTED_ARCHIVE_SHA256="664da494bde0ca2d11e68905137738da81b3c4b1da716784ac20e487e4823fc1"
GAPPS_GMSCORE_CERT_SHA256="${GAPPS_GMSCORE_CERT_SHA256:-5f2391277b1dbd489000467e4c2fa6af802430080457dce2f618992e9dfb5402}"
GAPPS_PLAYSTORE_CERT_SHA256="${GAPPS_PLAYSTORE_CERT_SHA256:-f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83}"
GAPPS_GSF_CERT_SHA256="${GAPPS_GSF_CERT_SHA256:-7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053}"
die() { printf 'install-gapps: ERROR: %s\n' "$*" >&2; exit 1; }
log() { printf 'install-gapps: %s\n' "$*"; }
need_value() { [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"; }
while (($#)); do
  case "$1" in
    --archive) need_value "$@"; ARCHIVE="$2"; shift 2 ;;
    --apksigner) need_value "$@"; APKSIGNER="$2"; shift 2 ;;
    --overlay-dir) need_value "$@"; OVERLAY_DIR="$2"; shift 2 ;;
    --help|-h) echo "usage: install-gapps.sh STAGE --archive PATH [--apksigner PATH] [--overlay-dir DIR]"; exit 0 ;;
    -*) die "unknown option: $1" ;;
    *) [[ -z "$STAGE" ]] || die "unexpected argument: $1"; STAGE="$1"; shift ;;
  esac
done
[[ -n "$STAGE" && -d "$STAGE" ]] || die "staged bundle directory is required"
[[ -n "$ARCHIVE" && -f "$ARCHIVE" ]] || die "GApps archive not found: $ARCHIVE"
[[ -n "$OVERLAY_DIR" && -d "$OVERLAY_DIR" ]] || die "supplementary GApps overlay not found: $OVERLAY_DIR"
if [[ -z "$APKSIGNER" ]]; then
  APKSIGNER="$(command -v apksigner || true)"
fi
if [[ -z "$APKSIGNER" ]]; then
  for candidate in "$HOME/.proto/bin/apksigner" "$HOME"/.proto/tools/android-build-tools/*/apksigner \
                   "${ANDROID_HOME:-}/build-tools/"*/apksigner \
                   "${ANDROID_SDK_ROOT:-}/build-tools/"*/apksigner \
                   /usr/lib/android-sdk/build-tools/*/apksigner /opt/android-sdk/build-tools/*/apksigner; do
    if [[ -x "$candidate" ]]; then APKSIGNER="$candidate"; fi
  done
fi
[[ -n "$APKSIGNER" && -x "$APKSIGNER" ]] || die "apksigner not found; pass --apksigner PATH or install Android build-tools"
for cmd in unzip tar python3 readlink awk grep stat sha256sum; do command -v "$cmd" >/dev/null 2>&1 || die "missing dependency: $cmd"; done

if true; then
    # Do not silently accept a different archive.
    ARCHIVE_SHA256="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
    [[ "$ARCHIVE_SHA256" == "$EXPECTED_ARCHIVE_SHA256" ]] ||
        die "unexpected LiteGapps archive SHA-256: $ARCHIVE_SHA256"

    ARCHIVE_SIZE="$(stat -Lc '%s' "$ARCHIVE")"
    (( ARCHIVE_SIZE > 0 )) || die "GApps archive is empty"

    WORK="$(mktemp -d "${TMPDIR:-/tmp}/droidlayer-gapps.XXXXXX")"

    log "verifying LiteGapps archive"

    unzip -p "$ARCHIVE" files/files.tar.xz > "$WORK/files.tar.xz" ||
        die "archive does not contain files/files.tar.xz"

    [[ -s "$WORK/files.tar.xz" ]] ||
        die "nested GApps archive is empty"

    mkdir -p "$WORK/root"

    cat > "$WORK/members" <<'MEMBERS'
x86_64/37/system/product/priv-app/GmsCore/GmsCore.apk
x86_64/37/system/product/priv-app/Phonesky/Phonesky.apk
x86_64/37/system/system_ext/priv-app/GoogleServicesFramework/GoogleServicesFramework.apk
x86_64/37/system/product/etc/permissions/com.google.android.gms.xml
x86_64/37/system/product/etc/permissions/com.android.vending.xml
x86_64/37/system/product/etc/permissions/privapp-permissions-google-p.xml
x86_64/37/system/product/etc/permissions/split-permissions-google.xml
x86_64/37/system/product/etc/sysconfig/google.xml
x86_64/37/system/product/etc/sysconfig/google_build.xml
x86_64/37/system/system_ext/etc/permissions/com.google.android.gsf.xml
x86_64/37/system/system_ext/etc/permissions/privapp-permissions-google-se.xml
MEMBERS

    # Validate the nested tar before extracting. Only the exact allowlisted
    # regular files are accepted; links and path traversal are rejected.
    python3 - "$WORK/files.tar.xz" "$WORK/members" "$WORK/root" <<'PY'
import pathlib
import sys
import tarfile

archive = pathlib.Path(sys.argv[1])
members_file = pathlib.Path(sys.argv[2])
destination = pathlib.Path(sys.argv[3])

required = {
    line.strip()
    for line in members_file.read_text().splitlines()
    if line.strip()
}

with tarfile.open(archive, "r:xz") as tar:
    entries = {}
    for member in tar.getmembers():
        name = member.name

        if name.startswith("/") or ".." in pathlib.PurePosixPath(name).parts:
            raise SystemExit(f"unsafe archive path: {name}")

        if member.isdir():
            continue

        if not member.isfile():
            raise SystemExit(f"unsupported archive entry type: {name}")

        if name in entries:
            raise SystemExit(f"duplicate archive entry: {name}")

        entries[name] = member

    missing = required - entries.keys()
    if missing:
        raise SystemExit("required archive member missing: " + ", ".join(sorted(missing)))

    for name in sorted(required):
        member = entries[name]
        relative = pathlib.PurePosixPath(name).relative_to("x86_64/37/system")
        target = destination.joinpath(*relative.parts)
        target.parent.mkdir(parents=True, exist_ok=True)

        source = tar.extractfile(member)
        if source is None:
            raise SystemExit(f"cannot read archive member: {name}")

        with source, target.open("xb") as output:
            while chunk := source.read(1024 * 1024):
                output.write(chunk)

        target.chmod(member.mode & 0o755)
PY

    # Merge supplementary project-owned Android configuration.
    # Do not overwrite a different file already supplied by the archive.
    python3 - "$OVERLAY_DIR" "$WORK/root" <<'PY'
import filecmp
import os
import pathlib
import shutil
import sys

source = pathlib.Path(sys.argv[1])
destination = pathlib.Path(sys.argv[2])

for root, dirs, files in os.walk(source, followlinks=False):
    root = pathlib.Path(root)
    relative_root = root.relative_to(source)
    target_root = destination / relative_root
    target_root.mkdir(parents=True, exist_ok=True)

    for name in list(dirs):
        src = root / name
        dst = target_root / name

        if src.is_symlink():
            raise SystemExit(f"symlink in supplementary GApps overlay: {src}")

        if dst.is_symlink() or (dst.exists() and not dst.is_dir()):
            raise SystemExit(f"GApps overlay directory collision: {dst}")

        dst.mkdir(exist_ok=True)

    for name in files:
        src = root / name
        dst = target_root / name

        if src.is_symlink() or not src.is_file():
            raise SystemExit(f"unsupported GApps overlay entry: {src}")

        if dst.is_symlink():
            raise SystemExit(f"GApps overlay file conflicts with symlink: {dst}")

        if dst.exists():
            if not dst.is_file() or not filecmp.cmp(
                src, dst, shallow=False
            ):
                raise SystemExit(f"GApps overlay file collision: {dst}")
            continue

        shutil.copy2(src, dst)

PY

    # Verify the original APK signatures against the pinned signer
    # fingerprints captured from the verified archive (packaging/gapps/README.md).
    [[ -n "$GAPPS_GMSCORE_CERT_SHA256" && -n "$GAPPS_PLAYSTORE_CERT_SHA256" && -n "$GAPPS_GSF_CERT_SHA256" ]] ||
        die "missing pinned GApps signer fingerprints"

    verify_apk() {
        local apk="$1"
        local expected="${2,,}"
        local output

        output="$("$APKSIGNER" verify --verbose --print-certs "$apk" 2>&1)" ||
            die "APK signature verification failed: $apk"

        grep -q '^Verifies$' <<< "$output" ||
            die "APK signature verification did not report Verifies: $apk"

        grep -Eiq "certificate SHA-256 digest: ${expected}" <<< "$output" ||
            die "unexpected APK signer certificate: $apk"
    }

    verify_apk "$WORK/root/product/priv-app/GmsCore/GmsCore.apk" \
        "$GAPPS_GMSCORE_CERT_SHA256"

    verify_apk "$WORK/root/product/priv-app/Phonesky/Phonesky.apk" \
        "$GAPPS_PLAYSTORE_CERT_SHA256"

    verify_apk "$WORK/root/system_ext/priv-app/GoogleServicesFramework/GoogleServicesFramework.apk" \
        "$GAPPS_GSF_CERT_SHA256"

    log "APK signatures verified"

    # Verify every bundled native library is an x86 or x86_64 ELF.
    python3 - "$WORK/root" <<'PY'
import pathlib
import struct
import sys
import zipfile

root = pathlib.Path(sys.argv[1])
apks = sorted(root.rglob("*.apk"))

if len(apks) != 3:
    raise SystemExit(f"expected exactly 3 APKs, found {len(apks)}")

for apk in apks:
    with zipfile.ZipFile(apk) as archive:
        libraries = [n for n in archive.namelist() if n.endswith(".so")]
        has_x86_64 = False

        for name in libraries:
            data = archive.read(name)

            if len(data) < 20 or data[:4] != b"\x7fELF":
                raise SystemExit(f"{apk.name}: invalid ELF library: {name}")

            elf_class, endian = data[4], data[5]
            machine = struct.unpack_from("<H", data, 18)[0]

            if name.startswith("lib/x86_64/"):
                if (elf_class, endian, machine) != (2, 1, 62):
                    raise SystemExit(f"{apk.name}: invalid x86_64 ELF: {name}")
                has_x86_64 = True

            elif name.startswith("lib/x86/"):
                if (elf_class, endian, machine) != (1, 1, 3):
                    raise SystemExit(f"{apk.name}: invalid x86 ELF: {name}")

            else:
                raise SystemExit(f"{apk.name}: unsupported native library ABI: {name}")

        if libraries and not has_x86_64:
            raise SystemExit(f"{apk.name}: no x86_64 native libraries")

        print(f"{apk.name}: {len(libraries)} native libraries verified")
PY

    # Merge the verified files into the staged Android partitions.
    # A different pre-existing file is a hard error.
    python3 - "$WORK/root" "$STAGE" <<'PY'
import filecmp
import os
import pathlib
import shutil
import sys

source = pathlib.Path(sys.argv[1])
destination = pathlib.Path(sys.argv[2])

for root, dirs, files in os.walk(source, followlinks=False):
    root = pathlib.Path(root)
    relative_root = root.relative_to(source)
    target_root = destination / relative_root
    target_root.mkdir(parents=True, exist_ok=True)

    for name in dirs:
        src = root / name
        if src.is_symlink():
            raise SystemExit(f"unexpected symlink in GApps staging: {src}")
        (target_root / name).mkdir(exist_ok=True)

    for name in files:
        src = root / name
        dst = target_root / name

        if src.is_symlink() or not src.is_file():
            raise SystemExit(f"unsupported GApps staging entry: {src}")

        if dst.exists():
            if not dst.is_file() or not filecmp.cmp(src, dst, shallow=False):
                raise SystemExit(f"GApps destination collision: {dst}")
            continue

        shutil.copy2(src, dst)
PY

    cat > "$STAGE/gapps.toml" <<EOF
schema = 1
source_archive = "$(basename "$ARCHIVE")"
source_size = $ARCHIVE_SIZE
source_sha256 = "$ARCHIVE_SHA256"

packages = [
  "com.android.vending",
  "com.google.android.gms",
  "com.google.android.gsf"
]
EOF

    rm -rf -- "$WORK"
    WORK=""
    log "GApps merged into staged product/ and system_ext/"
fi


log "GApps installation complete"
