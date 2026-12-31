#!/usr/bin/env bash
set -Eeuo pipefail
umask 022

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"

# Repo checkouts keep the GApps assets under packaging/gapps; installed
# packages place the same directory under /usr/share/droidlayer/gapps.
if [[ -d "$REPO_ROOT/packaging/gapps" ]]; then
    DEFAULT_DATA_DIR="$REPO_ROOT/packaging/gapps"
else
    DEFAULT_DATA_DIR="$REPO_ROOT/gapps"
fi
DATA_DIR="${DROIDLAYER_DATA_DIR:-${DROIDLAYER_DATA_DIR:-$DEFAULT_DATA_DIR}}"

SOURCE_BUNDLE="${DROIDLAYER_SOURCE_BUNDLE:-${DROIDLAYER_SOURCE_BUNDLE:-$REPO_ROOT/.phase2-work/bundle}}"
SOURCE_OVERLAY="${DROIDLAYER_OVERLAY_BUNDLE:-${PHASE2_OVERLAY_BUNDLE:-$REPO_ROOT/.phase2-work/overlay-bundle}}"
DESTINATION="${PHASE2_BUNDLE:-${DROIDLAYER_INSTALL_DIR:-/opt/droidlayer}}"

ARCHIVE="${LITEGAPPS_ARCHIVE:-}"
APKSIGNER="${APKSIGNER:-}"
INSTALL_GAPPS=0

# This is the SHA-256 of the LiteGapps archive used for the verified staging.
EXPECTED_ARCHIVE_SHA256="664da494bde0ca2d11e68905137738da81b3c4b1da716784ac20e487e4823fc1"

# Signer certificates of the three curated APKs in the pinned LiteGapps
# archive. They are pinned here so droidlayer init can verify the archive
# without requiring the caller to supply trusted fingerprints manually.
GAPPS_GMSCORE_CERT_SHA256="${GAPPS_GMSCORE_CERT_SHA256:-5f2391277b1dbd489000467e4c2fa6af802430080457dce2f618992e9dfb5402}"
GAPPS_PLAYSTORE_CERT_SHA256="${GAPPS_PLAYSTORE_CERT_SHA256:-f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83}"
GAPPS_GSF_CERT_SHA256="${GAPPS_GSF_CERT_SHA256:-7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053}"

die() {
    printf 'install: ERROR: %s\n' "$*" >&2
    exit 1
}

log() {
    printf 'install: %s\n' "$*"
}

usage() {
    cat <<'EOF'
Usage:
  assemble-bundle.sh [options]

Options:
  --source DIR         Source Android bundle (default: .phase2-work/bundle).
  --overlay DIR        Optional compiled guest overlay bundle.
  --destination DIR    Destination bundle (default: /opt/droidlayer).
  --gapps              Install the verified LiteGapps packages.
  --archive PATH       LiteGapps archive.
  --apksigner PATH     Android SDK apksigner executable.
  --help               Show this help.

Environment:
  DROIDLAYER_SOURCE_BUNDLE Source Android bundle (DROIDLAYER_SOURCE_BUNDLE accepted).
  DROIDLAYER_OVERLAY_BUNDLE Optional compiled development overlay
                           (PHASE2_OVERLAY_BUNDLE accepted).
  PHASE2_BUNDLE            Destination bundle (default: /opt/droidlayer).
  DROIDLAYER_INSTALL_DIR   Destination bundle when PHASE2_BUNDLE is unset.
  LITEGAPPS_ARCHIVE        LiteGapps archive.
  APKSIGNER                Android SDK apksigner executable.
  DROIDLAYER_DATA_DIR      Directory containing the GApps supplementary overlay.

The installer applies the deterministic Googlebook guest identity and
host-network compatibility patches (android/patches/patch-guest-googlebook.sh,
android/patches/patch-guest-desktop.sh, android/patches/patch-guest-storage.sh and
android/patches/patch-guest-network.sh) to the staged
bundle after merging any compiled development overlay. It does not prepare Android payloads, compile AOSP
components, or run tests. Those are development/build tasks.
EOF
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"
}

while (($#)); do
    case "$1" in
        --source)
            need_value "$@"
            SOURCE_BUNDLE="$2"
            shift 2
            ;;
        --overlay)
            need_value "$@"
            SOURCE_OVERLAY="$2"
            shift 2
            ;;
        --destination)
            need_value "$@"
            DESTINATION="$2"
            shift 2
            ;;
        --gapps)
            INSTALL_GAPPS=1
            shift
            ;;
        --archive)
            need_value "$@"
            ARCHIVE="$2"
            INSTALL_GAPPS=1
            shift 2
            ;;
        --apksigner)
            need_value "$@"
            APKSIGNER="$2"
            shift 2
            ;;
        --help|-h)
            usage
            exit 0
            ;;
        *)
            die "unknown option: $1 (use --help)"
            ;;
    esac
done

for cmd in cp mv rm mkdir mktemp chmod cmp find sort sha256sum stat \
           unzip tar python3 readlink awk grep date; do
    command -v "$cmd" >/dev/null 2>&1 || die "missing dependency: $cmd"
done

[[ -d "$SOURCE_BUNDLE" ]] ||
    die "source bundle not found: $SOURCE_BUNDLE"

[[ -d "$SOURCE_BUNDLE/system" ]] ||
    die "source bundle is missing system/"

[[ -d "$SOURCE_BUNDLE/system_ext" ]] ||
    die "source bundle is missing system_ext/"

[[ -d "$SOURCE_BUNDLE/product" ]] ||
    die "source bundle is missing product/"

[[ -d "$SOURCE_BUNDLE/vendor" ]] ||
    die "source bundle is missing vendor/"

[[ -d "$SOURCE_BUNDLE/apex" ]] ||
    die "source bundle is missing apex/"

[[ -d "$SOURCE_BUNDLE/linkerconfig" ]] ||
    die "source bundle is missing linkerconfig/"

[[ -e "$SOURCE_BUNDLE/property_info" ]] ||
    die "source bundle is missing property_info"

[[ -f "$SOURCE_BUNDLE/manifest.toml" ]] ||
    die "source bundle is missing manifest.toml"

DESTINATION="$(mkdir -p "$(dirname "$DESTINATION")" &&
               cd "$(dirname "$DESTINATION")" && pwd -P)/$(basename "$DESTINATION")"

DEST_PARENT="$(dirname "$DESTINATION")"
STAGE=""
BACKUP=""
WORK=""
COMMITTED=0

cleanup() {
    local status=$?

    trap - EXIT

    if [[ "$COMMITTED" != 1 && -n "$BACKUP" && -e "$BACKUP" ]]; then
        if [[ -e "$DESTINATION" ]]; then
            rm -rf -- "$DESTINATION"
        fi

        mv -- "$BACKUP" "$DESTINATION" || {
            printf 'install: CRITICAL: could not restore previous installation\n' >&2
            status=1
        }
    fi

    [[ -z "$WORK" || ! -e "$WORK" ]] || rm -rf -- "$WORK"
    [[ -z "$STAGE" || ! -e "$STAGE" ]] || rm -rf -- "$STAGE"

    if [[ "$COMMITTED" == 1 && -n "$BACKUP" && -e "$BACKUP" ]]; then
        rm -rf -- "$BACKUP"
    fi

    exit "$status"
}
trap cleanup EXIT

# Stage on the destination filesystem so final renames are atomic.
STAGE="$(mktemp -d "$DEST_PARENT/.droidlayer-install.XXXXXX")"

log "materializing Android bundle into staging directory"

# Resolve only the bundle's top-level symlinks. A development bundle points
# these at the prepared payload tree, while a packaged bundle contains real
# directories. Android's internal symlinks (including absolute Android paths)
# are preserved by the copy.
for name in system system_ext product vendor apex linkerconfig property_info; do
    source="$SOURCE_BUNDLE/$name"

    [[ -e "$source" || -L "$source" ]] ||
        die "missing bundle entry: $name"

    resolved="$(readlink -f -- "$source")" ||
        die "cannot resolve bundle entry: $name"

    [[ -e "$resolved" ]] ||
        die "bundle entry is dangling: $name -> $source"

    cp -a -- "$resolved" "$STAGE/$name" ||
        die "failed to copy bundle entry: $name"
done

cp -a -- "$SOURCE_BUNDLE/manifest.toml" "$STAGE/manifest.toml" ||
    die "failed to copy manifest.toml"

# Merge a compiled development overlay, if one exists.
# Identical files are accepted; conflicting files are rejected.
if [[ -d "$SOURCE_OVERLAY" ]]; then
    log "merging compiled development overlay"

    python3 - "$SOURCE_OVERLAY" "$STAGE" <<'PY'
import filecmp
import os
import pathlib
import shutil
import sys

source = pathlib.Path(sys.argv[1])
destination = pathlib.Path(sys.argv[2])

# These development-only references are already supplied by
# the primary bundle. Do not merge their source symlinks.
redundant_top_level = {"linkerconfig", "property_info"}

for root, dirs, files in os.walk(source, followlinks=False):
    root = pathlib.Path(root)
    relative_root = root.relative_to(source)

    if relative_root == pathlib.Path("."):
        dirs[:] = [
            name for name in dirs
            if name not in redundant_top_level
        ]
        files[:] = [
            name for name in files
            if name not in redundant_top_level
        ]

    target_root = destination / relative_root
    target_root.mkdir(parents=True, exist_ok=True)

    for name in list(dirs):
        src = root / name
        dst = target_root / name

        if src.is_symlink():
            target = os.readlink(src)

            if dst.is_symlink():
                if os.readlink(dst) != target:
                    raise SystemExit(
                        f"conflicting overlay symlink: {src} -> {target}"
                    )
            elif dst.exists():
                raise SystemExit(
                    f"overlay symlink conflicts with existing entry: {dst}"
                )
            else:
                os.symlink(target, dst)

            dirs.remove(name)
            continue

        if dst.is_symlink() or (dst.exists() and not dst.is_dir()):
            raise SystemExit(f"overlay directory collision: {dst}")

        dst.mkdir(exist_ok=True)

    for name in files:
        src = root / name
        dst = target_root / name

        if src.is_symlink():
            target = os.readlink(src)

            if dst.is_symlink() and os.readlink(dst) == target:
                continue
            if dst.exists() or dst.is_symlink():
                if dst.is_dir() and not dst.is_symlink():
                    raise SystemExit(
                        f"overlay symlink conflicts with directory: {dst}"
                    )
                dst.unlink()
            os.symlink(target, dst)
            continue

        if not src.is_file():
            raise SystemExit(f"unsupported overlay entry: {src}")

        if dst.exists() or dst.is_symlink():
            if dst.is_dir() and not dst.is_symlink():
                raise SystemExit(f"overlay file conflicts with directory: {dst}")
            # The compiled development overlay is authoritative: it carries
            # rebuilt components (servicemanager, frameworks, netd, HALs, ...)
            # that intentionally replace files from the prepared payload.
            if dst.is_symlink():
                dst.unlink()
            elif dst.is_file() and filecmp.cmp(src, dst, shallow=False):
                continue

        shutil.copy2(src, dst)

PY
fi

# The input bridge moved from a Java helper jar to a native guest binary.
# Drop any stale jar carried over from an older payload/overlay and require
# the native helper staged by scripts/build-input-bridge.sh --stage.
rm -f -- "$STAGE/system/framework/droidlayer-input-bridge.jar"
if [[ ! -f "$STAGE/system/bin/droidlayer-input-bridge" ]]; then
    die "staged bundle is missing system/bin/droidlayer-input-bridge; run scripts/build-input-bridge.sh --stage"
fi
if [[ ! -f "$STAGE/system/lib64/libdroidlayer_sink.so" ]]; then
    die "staged bundle is missing system/lib64/libdroidlayer_sink.so; run scripts/build-sink.sh --stage"
fi
if [[ ! -f "$STAGE/system/priv-app/DroidLayerFiles/DroidLayerFiles.apk" ]]; then
    die "staged bundle is missing system/priv-app/DroidLayerFiles/DroidLayerFiles.apk; run scripts/build-files-app.sh --stage"
fi
python3 - "$STAGE/system/priv-app/DroidLayerFiles/DroidLayerFiles.apk" <<'PY'
import sys, zipfile
path = sys.argv[1]
try:
    with zipfile.ZipFile(path) as apk:
        names = set(apk.namelist())
        bad = apk.testzip()
except Exception as exc:
    raise SystemExit(f"install: ERROR: invalid DroidLayerFiles.apk: {exc}")
if bad is not None:
    raise SystemExit(f"install: ERROR: corrupt entry in DroidLayerFiles.apk: {bad}")
for required in ("AndroidManifest.xml", "classes.dex"):
    if required not in names:
        raise SystemExit(f"install: ERROR: DroidLayerFiles.apk is missing {required}")
PY

# Present the guest as an x86_64 Googlebook laptop instead of the AOSP x86_64
# emulator image. This rewrites only the staged copy and is idempotent.
GOOGLEBOOK_PATCH="$REPO_ROOT/android/patches/patch-guest-googlebook.sh"
[[ -f "$GOOGLEBOOK_PATCH" ]] || die "missing android/patches/patch-guest-googlebook.sh"
log "applying Googlebook guest identity"
"$GOOGLEBOOK_PATCH" "$STAGE" ||
    die "failed to apply Googlebook guest identity in staged bundle"

# Remove handheld-only launcher, phone/SIM, contacts, calendar, camera,
# gallery, messaging, clock, search and media apps from the staged bundle.
DESKTOP_PATCH="$REPO_ROOT/android/patches/patch-guest-desktop.sh"
[[ -f "$DESKTOP_PATCH" ]] || die "missing android/patches/patch-guest-desktop.sh"
log "pruning handheld applications from guest bundle"
"$DESKTOP_PATCH" "$STAGE" ||
    die "failed to prune handheld applications in staged bundle"

# Remove the mobile SystemUI stack (status bar, shade, Quick Settings,
# navigation bar, recents, volume, screenshot, keyguard and power UI) and skip
# the absent-wallpaper boot wait in services.jar. Permission and confirmation
# dialogs remain in PermissionController and the framework.
SYSTEMUI_PATCH="$REPO_ROOT/android/patches/patch-guest-systemui.sh"
[[ -f "$SYSTEMUI_PATCH" ]] || die "missing android/patches/patch-guest-systemui.sh"
log "removing mobile SystemUI and patching absent-wallpaper boot wait"
"$SYSTEMUI_PATCH" "$STAGE" ||
    die "failed to remove mobile SystemUI in staged bundle"

# Skip missing app-op permission definitions in AppOpsService after optional
# permission-declaring apps (such as Health Connect) are pruned from mobile
# scope. This is idempotent and keeps shared services.jar alignment intact.
PERMISSIONS_PATCH="$REPO_ROOT/android/patches/patch-guest-permissions.sh"
[[ -f "$PERMISSIONS_PATCH" ]] || die "missing android/patches/patch-guest-permissions.sh"
log "patching app-op permission mapping for pruned optional apps"
"$PERMISSIONS_PATCH" "$STAGE" ||
    die "failed to patch app-op permission mapping in staged bundle"

# Apply deterministic boot-path compatibility patches (disabled-SELinux
# installd restorecon semantics). This is idempotent just like the network
# compatibility patches below.
BOOT_PATCH="$REPO_ROOT/android/patches/patch-guest-boot.sh"
[[ -f "$BOOT_PATCH" ]] || die "missing android/patches/patch-guest-boot.sh"
log "patching guest boot compatibility"
"$BOOT_PATCH" "$STAGE" ||
    die "failed to patch guest boot compatibility in staged bundle"

# Remove dynamic-partition flags from the guest fstab so vold can start
# without device-mapper. This is deterministic and idempotent.
STORAGE_PATCH="$REPO_ROOT/android/patches/patch-guest-storage.sh"
[[ -f "$STORAGE_PATCH" ]] || die "missing android/patches/patch-guest-storage.sh"
log "patching guest storage fstab for the sandbox"
"$STORAGE_PATCH" "$STAGE" ||
    die "failed to patch guest storage fstab in staged bundle"

# Drop the Goldfish Codec2 VINTF manifest; the sandbox runs the genuine
# software Codec2 service instead of the unsupported Goldfish hardware store.
MEDIA_PATCH="$REPO_ROOT/android/patches/patch-guest-media.sh"
[[ -f "$MEDIA_PATCH" ]] || die "missing android/patches/patch-guest-media.sh"
log "patching guest media codec service configuration"
"$MEDIA_PATCH" "$STAGE" ||
    die "failed to patch guest media codec service configuration in staged bundle"

# Apply the deterministic host-network compatibility patches. This is
# idempotent: bundles that already carry the patched bytes are accepted
# unchanged, while unexpected bytes abort the installation before publication.
NETWORK_PATCH="$REPO_ROOT/android/patches/patch-guest-network.sh"
[[ -f "$NETWORK_PATCH" ]] || die "missing android/patches/patch-guest-network.sh"
log "patching guest network compatibility"
"$NETWORK_PATCH" "$STAGE" ||
    die "failed to patch guest network compatibility in staged bundle"

# Validate the materialized bundle's required directories.
for partition in system system_ext product vendor apex linkerconfig; do
    [[ -d "$STAGE/$partition" ]] ||
        die "materialized bundle is missing $partition/"
done
[[ -e "$STAGE/property_info" ]] ||
    die "materialized bundle is missing property_info"

# ---------------------------------------------------------------------------
# GApps
# ---------------------------------------------------------------------------

if [[ "$INSTALL_GAPPS" == 1 ]]; then
    [[ -n "$ARCHIVE" ]] || die "--gapps requires --archive or LITEGAPPS_ARCHIVE"
    [[ -f "$ARCHIVE" ]] || die "GApps archive not found: $ARCHIVE"

    OVERLAY_DIR="$DATA_DIR/overlay"
    [[ -d "$OVERLAY_DIR" ]] ||
        die "supplementary GApps overlay not found: $OVERLAY_DIR"

    if [[ -z "$APKSIGNER" ]]; then
        APKSIGNER="$(command -v apksigner || true)"
    fi
    if [[ -z "$APKSIGNER" ]]; then
        for candidate in             "$HOME/.proto/bin/apksigner"             "${ANDROID_HOME:-}/build-tools/"*/apksigner             "${ANDROID_SDK_ROOT:-}/build-tools/"*/apksigner             /usr/lib/android-sdk/build-tools/*/apksigner             /opt/android-sdk/build-tools/*/apksigner; do
            if [[ -x "$candidate" ]]; then
                APKSIGNER="$candidate"
            fi
        done
    fi
    [[ -n "$APKSIGNER" && -x "$APKSIGNER" ]] ||
        die "apksigner not found; pass --apksigner PATH or install Android build-tools"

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

# The installer may be run with sudo to populate /opt/droidlayer while the
# daemon runs as the desktop user. mktemp creates the staging directory as
# 0700, and the payload may contain non-world-readable entries, so normalize
# read/traverse permissions before publication.
chmod -R a+rX "$STAGE" ||
    die "failed to make staged bundle readable"

# Final checks before publication.
[[ -f "$STAGE/manifest.toml" ]] ||
    die "staged bundle is missing manifest.toml"

[[ -d "$STAGE/product" && -d "$STAGE/system_ext" ]] ||
    die "staged Android partitions are incomplete"

# Validate Android symlinks without resolving Android absolute paths
# against the Linux host filesystem.
python3 - "$STAGE" "$REPO_ROOT" <<'PY'
import os
import pathlib
import sys

stage = pathlib.Path(sys.argv[1]).resolve()
repo = pathlib.Path(sys.argv[2]).resolve()
repo_str = str(repo)

for root, dirs, files in os.walk(stage, followlinks=False):
    for name in dirs + files:
        path = pathlib.Path(root) / name

        if not path.is_symlink():
            continue

        target = os.readlink(path)

        if os.path.isabs(target):
            normalized = os.path.normpath(target)

            if normalized == repo_str or normalized.startswith(repo_str + os.sep):
                raise SystemExit(
                    f"development-tree symlink: {path} -> {target}"
                )

            # Absolute paths are interpreted in Android's filesystem namespace.
            continue

        relative_path = path.relative_to(stage)
        resolved = os.path.normpath(
            os.path.join(str(relative_path.parent), target)
        )

        if resolved == ".." or resolved.startswith(".." + os.sep):
            raise SystemExit(
                f"relative symlink escapes installed bundle: {path} -> {target}"
            )

print("Android symlink validation passed")
PY

# Publish only after all preparation and validation have succeeded.
# Keep the previous installation until the new one is ready.
if [[ -e "$DESTINATION" ]]; then
    BACKUP="$DEST_PARENT/.droidlayer-backup.$(date +%s).$$"
    mv -- "$DESTINATION" "$BACKUP"
fi

if ! mv -- "$STAGE" "$DESTINATION"; then
    die "could not publish staged bundle to $DESTINATION"
fi

STAGE=""
COMMITTED=1

log "installed Android bundle at $DESTINATION"
if [[ "$INSTALL_GAPPS" == 1 ]]; then
    log "Google packages are included directly in product/ and system_ext/"
fi
