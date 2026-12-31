#!/usr/bin/env bash
set -Eeuo pipefail
umask 022

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd -P)"

APKSIGNER="${APKSIGNER:-}"
if [[ -z "$APKSIGNER" ]]; then
    APKSIGNER="$(command -v apksigner || true)"
fi
if [[ -z "$APKSIGNER" ]]; then
    for candidate in "$HOME/.proto/bin/apksigner" "$HOME"/.proto/tools/android-build-tools/*/apksigner \
                     "$REPO_ROOT"/tools/bin/apksigner; do
        if [[ -x "$candidate" ]]; then
            APKSIGNER="$candidate"
        fi
    done
fi
export APKSIGNER
export DROIDLAYER_KEYS_DIR="$REPO_ROOT/android/keys"

usage() {
    printf 'Usage: %s BUNDLE_DIR
' "$0" >&2
    printf 'Rewrite the staged Android bundle identity as an x86_64 Googlebook.\n' >&2
}

[[ $# -eq 1 ]] || { usage; exit 2; }
BUNDLE="$1"
[[ -d "$BUNDLE" ]] || { printf 'patch-guest-googlebook: not a directory: %s\n' "$BUNDLE" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { printf 'patch-guest-googlebook: missing python3\n' >&2; exit 1; }

python3 - "$BUNDLE" <<'PY'
import os
import pathlib
import shutil
import stat
import subprocess
import sys
import zipfile

bundle = pathlib.Path(sys.argv[1]).resolve()

PRODUCT = "googlebook_acer_14"
IDENTITY = {
    "brand": "google",
    "device": PRODUCT,
    "manufacturer": "Acer",
    "model": "Googlebook Acer 14",
    "name": PRODUCT,
    "board": PRODUCT,
}

prop_relpaths = [
    "system/build.prop",
    "system_ext/etc/build.prop",
    "product/etc/build.prop",
    "product/build.prop",
    "vendor/build.prop",
    "vendor/odm/etc/build.prop",
    "vendor/odm_dlkm/etc/build.prop",
    "vendor/vendor_dlkm/etc/build.prop",
    "vendor_dlkm/etc/build.prop",
    "odm/etc/build.prop",
    "odm_dlkm/etc/build.prop",
]
prop_files = [bundle / rel for rel in prop_relpaths if (bundle / rel).is_file()]
if not prop_files:
    raise SystemExit("patch-guest-googlebook: no build.prop files found")

values = {}
for path in prop_files:
    for raw in path.read_text(encoding="utf-8").splitlines():
        if not raw or raw.lstrip().startswith("#") or "=" not in raw:
            continue
        key, value = raw.split("=", 1)
        key = key.strip()
        value = value.strip()
        if key in ("ro.build.id", "ro.build.version.incremental", "ro.build.version.release"):
            values.setdefault(key, value)

build_id = values.get("ro.build.id", "CE2A.260420.051.A3")
incremental = values.get("ro.build.version.incremental", "16571990")
release = values.get("ro.build.version.release", "17")
fingerprint = (
    f"{IDENTITY['brand']}/{IDENTITY['name']}/{IDENTITY['device']}:"
    f"{release}/{build_id}/{incremental}:user/release-keys"
)
display_id = f"{PRODUCT}-user {release} {build_id} {incremental} release-keys"
flavor = f"{PRODUCT}-user"

REMOVE_PREFIXES = (
    "ro.kernel.qemu",
    "ro.boot.qemu",
    "ro.qemu.",
    "qemu.",
    "goldfish.",
    "ro.hardware.virtual_device",
    "ro.vendor.uwb.dev",
)
REMOVE_EXACT = {
    "ro.hardware.power",
    "ro.hardware.gralloc",
    "ro.boot.hardware.gralloc",
    "ro.kernel.android.qemud",
    "ro.kernel.qemud",
}


def partition_field(key, field):
    suffix = "." + field
    if key == "ro.product." + field:
        return True
    return key.startswith("ro.product.") and key.endswith(suffix) and key.count(".") == 3


def is_build_key(key, field):
    if key == "ro.build." + field:
        return True
    parts = key.split(".")
    return (
        len(parts) == 4
        and parts[0] == "ro"
        and parts[2] == "build"
        and parts[3] == field
    )


changed = []
for path in prop_files:
    original = path.read_text(encoding="utf-8")
    out = []
    seen_characteristics = False

    for raw in original.splitlines():
        if raw.lstrip().startswith("#"):
            if raw.strip() == "# from device/generic/goldfish/product/bluetooth.prop":
                out.append("# Bluetooth properties")
            else:
                out.append(raw)
            continue
        if not raw:
            out.append(raw)
            continue
        if "=" not in raw:
            out.append(raw)
            continue

        key, value = raw.split("=", 1)
        key = key.strip()
        value = value.strip()

        if key in REMOVE_EXACT or any(key == p or key.startswith(p + ".") for p in REMOVE_PREFIXES):
            continue
        if key in ("ro.hardware", "ro.boot.hardware"):
            out.append(f"{key}={IDENTITY['device']}")
            continue
        if key == "ro.soc.manufacturer":
            out.append(f"{key}=Intel")
            continue
        if key == "ro.soc.model":
            out.append(f"{key}=Intel Core")
            continue
        if key == "ro.product.board":
            out.append(f"{key}={IDENTITY['board']}")
            continue
        if key == "ro.build.characteristics":
            seen_characteristics = True
            out.append(f"{key}=desktop")
            continue
        if key == "ro.debuggable" or key == "ro.force.debuggable":
            out.append(f"{key}=0")
            continue
        if key == "ro.adb.secure":
            out.append(f"{key}=1")
            continue

        replaced = False
        for field in ("brand", "manufacturer", "device", "model", "name"):
            if partition_field(key, field):
                out.append(f"{key}={IDENTITY[field]}")
                replaced = True
                break
        if replaced:
            continue

        if is_build_key(key, "fingerprint"):
            out.append(f"{key}={fingerprint}")
            continue
        if is_build_key(key, "tags"):
            out.append(f"{key}=release-keys")
            continue
        if is_build_key(key, "type"):
            out.append(f"{key}=user")
            continue
        if is_build_key(key, "flavor"):
            out.append(f"{key}={flavor}")
            continue
        if is_build_key(key, "display.id"):
            out.append(f"{key}={display_id}")
            continue
        if is_build_key(key, "description"):
            out.append(f"{key}={display_id}")
            continue

        out.append(raw)

    if path == bundle / "product/etc/build.prop" and not seen_characteristics:
        out.append(f"ro.build.characteristics=desktop")
    if path == bundle / "vendor/build.prop" and not any(
        line.startswith("ro.hardware=") or line.startswith("ro.boot.hardware=")
        for line in out
    ):
        out.append(f"ro.hardware={IDENTITY['device']}")
        out.append(f"ro.boot.hardware={IDENTITY['device']}")

    updated = "\n".join(out) + "\n"
    if updated != original:
        path.write_text(updated, encoding="utf-8")
        changed.append(str(path.relative_to(bundle)))

permissions = bundle / "product/etc/permissions"
permissions.mkdir(parents=True, exist_ok=True)
for stale in (permissions / "googlebook.xml", permissions / "pc-desktop-gms.xml"):
    if stale.exists():
        stale.unlink()
feature_file = permissions / "pc-desktop-gms.xml"
feature_file.write_text(
    '<?xml version="1.0" encoding="utf-8"?>\n'
    '<permissions>\n'
    '    <feature name="android.hardware.type.pc" />\n'
    '    <feature name="com.google.desktop.gms" />\n'
    '    <feature name="android.hardware.ethernet" />\n'
    '    <feature name="android.hardware.usb.host" />\n'
    '    <feature name="android.software.freeform_window_management" />\n'
    '    <feature name="android.hardware.touchscreen.multitouch.jazzhand" />\n'
    '</permissions>\n',
    encoding="utf-8",
)

removed = []
def remove_path(path: pathlib.Path) -> None:
    if not path.exists() and not path.is_symlink():
        return
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path)
    else:
        path.unlink()
    removed.append(str(path.relative_to(bundle)))

# Rename the emulator-named fstab to the Googlebook hardware name. The storage
# patch operates on every vendor fstab.* variant, and init references below are
# rewritten to the new name.
old_fstab = bundle / "vendor/etc/fstab.ranchu"
new_fstab = bundle / "vendor/etc/fstab.googlebook_acer_14"
if old_fstab.is_file():
    if new_fstab.exists():
        old_fstab.unlink()
        removed.append(str(old_fstab.relative_to(bundle)))
    else:
        old_fstab.rename(new_fstab)
        changed.append(str(new_fstab.relative_to(bundle)))

# Remove emulator-only configuration, helper scripts, permissions and input
# description files. Binaries still referenced by runtime hardware tasks are
# left in place; their emulator-named init/configuration is gone.
for rel in (
    "product/etc/permissions/privapp-permissions-goldfish.xml",
    "product/etc/permissions/goldfish_excluded_hardware.prebuilt.xml",
    "system_ext/etc/permissions/com.android.emulator.radio.config.xml",
    "system_ext/etc/permissions/com.android.sdksetup.xml",
    "system_ext/etc/init/init.system_ext.rc",
    "system_ext/bin/init.adb-setup.ranchu.sh",
    "system_ext/bin/init.adb-start.ranchu.sh",
    "system_ext/lib64/libemulator_multidisplay_jni.so",
    "vendor/bin/init.device-state.ranchu.sh",
    "vendor/bin/init.net.ranchu.sh",
    "vendor/bin/init.setup.ranchu.sh",
    "vendor/bin/qemu-props",
    "vendor/etc/display_settings.xml",
    "vendor/etc/init/android.hardware.biometrics.fingerprint-service.ranchu.rc",
    "vendor/etc/init/android.hardware.camera.provider.ranchu.rc",
    "vendor/etc/init/android.hardware.camera.provider.ranchu_minigbm.rc",
    "vendor/etc/init/android.hardware.gnss-service.ranchu.rc",
    "vendor/etc/init/android.hardware.graphics.allocator-service.ranchu.rc",
    "vendor/etc/init/android.hardware.media.c2-service-goldfish.rc",
    "vendor/etc/init/android.hardware.radio.ranchu.rc",
):
    remove_path(bundle / rel)

for pattern in (
    "vendor/usr/idc/QEMU_Virtio_Keyboard.idc",
    "vendor/usr/idc/virtio_input_*.idc",
    "vendor/etc/vintf/manifest/*ranchu*.xml",
    "vendor/etc/vintf/manifest/*goldfish*.xml",
):
    for path in sorted(bundle.glob(pattern)):
        if path.name == "android.hardware.audio@7.1-impl.ranchu.xml":
            continue
        remove_path(path)

# AudioService blocks system_server startup when the audio HAL cannot register,
# so keep its VINTF declaration under a neutral filename without emulator
# source paths.
audio_manifest = bundle / "vendor/etc/vintf/manifest/android.hardware.audio@7.1-impl.ranchu.xml"
audio_manifest_neutral = bundle / "vendor/etc/vintf/manifest/android.hardware.audio@7.1-impl.xml"
if audio_manifest.is_file():
    audio_manifest_neutral.write_text(
        '<manifest version="9.0" type="device">\n'
        '    <hal format="hidl">\n'
        '        <name>android.hardware.audio</name>\n'
        '        <transport>hwbinder</transport>\n'
        '        <fqname>@7.1::IDevicesFactory/default</fqname>\n'
        '    </hal>\n'
        '</manifest>\n',
        encoding="utf-8",
    )
    audio_manifest.unlink()
    changed.append(str(audio_manifest_neutral.relative_to(bundle)))
    removed.append(str(audio_manifest.relative_to(bundle)))
elif not audio_manifest_neutral.is_file():
    raise SystemExit("patch-guest-googlebook: missing audio VINTF manifest")

# Android init imports /vendor/etc/init/hw/init.${ro.hardware}.rc. Build the
# Googlebook hardware init script without the emulator property triggers,
# qemu-props startup, or ranchu/goldfish service definitions.
EMULATOR_TERMS = ("qemu", "ranchu", "goldfish", "emulator", "emulation", "virtio")

def sanitize_init(text: str) -> str:
    blocks = []
    current = []
    for line in text.splitlines():
        if line.startswith(("on ", "service ")):
            if current:
                blocks.append(current)
            current = [line]
        else:
            current.append(line)
    if current:
        blocks.append(current)

    output = []
    for block in blocks:
        header = block[0]
        if any(term in header.lower() for term in EMULATOR_TERMS):
            continue
        kept = [header]
        for line in block[1:]:
            line = line.replace("fstab.ranchu", "fstab.googlebook_acer_14")
            stripped = line.strip()
            lower = stripped.lower()
            if stripped and any(term in lower for term in EMULATOR_TERMS):
                continue
            kept.append(line)
        if len([line for line in kept[1:] if line.strip() and not line.strip().startswith("#")]) == 0:
            continue
        output.extend(kept)
    return "\n".join(output).strip() + "\n"

hw_init_dir = bundle / "vendor/etc/init/hw"
hw_init_src = hw_init_dir / "init.ranchu.rc"
hw_init_dst = hw_init_dir / f"init.{PRODUCT}.rc"
if hw_init_src.is_file():
    hw_init = sanitize_init(hw_init_src.read_text(encoding="utf-8"))
    if not hw_init_dst.exists() or hw_init_dst.read_text(encoding="utf-8") != hw_init:
        hw_init_dst.write_text(hw_init, encoding="utf-8")
        changed.append(str(hw_init_dst.relative_to(bundle)))
    remove_path(hw_init_src)
elif hw_init_dst.is_file():
    original = hw_init_dst.read_text(encoding="utf-8")
    cleaned = sanitize_init(original)
    if cleaned != original:
        hw_init_dst.write_text(cleaned, encoding="utf-8")
        changed.append(str(hw_init_dst.relative_to(bundle)))

hwc_rc = bundle / "vendor/etc/init/hwc3.rc"
if hwc_rc.is_file():
    original = hwc_rc.read_text(encoding="utf-8")
    updated = original.replace(
        "android.hardware.graphics.composer3-service.ranchu",
        "android.hardware.graphics.composer3-service.droidlayer",
    )
    if updated != original:
        hwc_rc.write_text(updated, encoding="utf-8")
        changed.append(str(hwc_rc.relative_to(bundle)))

overlay_names = (
    "RanchuCommonOverlay.apk",
    "EmulatorTetheringConfigOverlay.apk",
    "goldfish_overlay_connectivity_gsi.apk",
)
for overlay_dir in (bundle / "product/overlay", bundle / "vendor/overlay"):
    if not overlay_dir.is_dir():
        continue
    for path in sorted(overlay_dir.iterdir()):
        name = path.name
        if not path.is_file() and not path.is_symlink():
            continue
        if (
            name in overlay_names
            or "__emulator__" in name
            or "__sdk_phone64_x86_64__" in name
            or name.startswith("EmulationPixel")
            or name.startswith("SystemUIEmulationPixel")
            or name.startswith("goldfish_overlay")
        ):
            remove_path(path)

# Settings carries the emulator-facing label "About emulated device" in its
# compiled string table. Replace it with a same-length Googlebook label and
# re-sign with the pinned AOSP platform key so the preinstalled package
# signature remains compatible with existing user data. The resources.arsc
# rewrite preserves every other resource and all DEX files.
settings_apk = bundle / "system_ext/priv-app/Settings/Settings.apk"
if settings_apk.is_file():
    old_label = b"About emulated device"
    new_label = b"About Googlebook Acer"
    if len(old_label) != len(new_label):
        raise SystemExit("patch-guest-googlebook: Settings label length mismatch")

    with zipfile.ZipFile(settings_apk) as source:
        infos = source.infolist()
        entries = {info.filename: source.read(info.filename) for info in infos}
    if "resources.arsc" not in entries:
        raise SystemExit("patch-guest-googlebook: Settings.apk missing resources.arsc")
    arsc = entries["resources.arsc"]
    if arsc.count(old_label) == 1 and arsc.count(new_label) == 0:
        entries["resources.arsc"] = arsc.replace(old_label, new_label, 1)
        keys_dir = pathlib.Path(os.environ.get("DROIDLAYER_KEYS_DIR", ""))
        apksigner = os.environ.get("APKSIGNER", "")
        key = keys_dir / "platform.pk8"
        cert = keys_dir / "platform.x509.pem"
        if not apksigner or not pathlib.Path(apksigner).is_file():
            raise SystemExit("patch-guest-googlebook: apksigner not found; set APKSIGNER")
        if not key.is_file() or not cert.is_file():
            raise SystemExit(f"patch-guest-googlebook: missing signing keys in {keys_dir}")
        mode = stat.S_IMODE(settings_apk.stat().st_mode)
        unsigned = settings_apk.with_name(".Settings.unsigned.apk")
        signed = settings_apk.with_name(".Settings.signed.apk")
        try:
            with zipfile.ZipFile(unsigned, "w") as target:
                for info in infos:
                    out_info = zipfile.ZipInfo(info.filename, info.date_time)
                    out_info.compress_type = info.compress_type
                    out_info.comment = info.comment
                    out_info.extra = info.extra
                    out_info.create_system = info.create_system
                    out_info.external_attr = info.external_attr
                    out_info.internal_attr = info.internal_attr
                    out_info.flag_bits = info.flag_bits
                    if info.compress_type == zipfile.ZIP_STORED:
                        align = 4096 if info.filename.endswith(".so") else 4
                        name_len = len(info.filename.encode("utf-8"))
                        pad = (-(target.fp.tell() + 30 + name_len + len(info.extra))) % align
                        out_info.extra = info.extra + b"\0" * pad
                    target.writestr(out_info, entries[info.filename])
            result = subprocess.run(
                [apksigner, "sign", "--key", str(key), "--cert", str(cert),
                 "--out", str(signed), str(unsigned)],
                text=True, capture_output=True,
            )
            if result.returncode != 0:
                raise SystemExit(
                    "patch-guest-googlebook: apksigner failed: "
                    + (result.stderr or result.stdout).strip()
                )
            signed.chmod(mode)
            os.replace(signed, settings_apk)
            changed.append(f"{settings_apk.relative_to(bundle)} (Settings label)")
        finally:
            for temp in (unsigned, signed):
                if temp.exists():
                    temp.unlink()
    elif arsc.count(new_label) == 0:
        raise SystemExit("patch-guest-googlebook: unexpected Settings about string")

print(
    "patch-guest-googlebook: identity Googlebook Acer 14 "
    f"(updated {len(changed)} files, removed {len(removed)} emulator files)"
)
PY
