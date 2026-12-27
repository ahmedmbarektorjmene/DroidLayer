#!/usr/bin/env bash
set -Eeuo pipefail
umask 022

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
import pathlib
import sys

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

# Android init imports /vendor/etc/init/hw/init.${ro.hardware}.rc. Keep the
# hardware init script reachable under the Googlebook hardware name. Its existing
# fstab.ranchu reference remains valid because the sandbox does not provide the
# device-mapper nodes required by a full logical-partition fstab.
hw_init_src = bundle / "vendor/etc/init/hw/init.ranchu.rc"
hw_init_name = f"init.{PRODUCT}.rc"
if hw_init_src.is_file():
    hw_init = hw_init_src.read_text(encoding="utf-8").replace(
        "swapon_all /vendor/etc/fstab.${ro.hardware}",
        f"swapon_all /vendor/etc/fstab.ranchu",
    )
    hw_init_dst = hw_init_src.with_name(hw_init_name)
    if not hw_init_dst.exists() or hw_init_dst.read_text(encoding="utf-8") != hw_init:
        hw_init_dst.write_text(hw_init, encoding="utf-8")
        changed.append(str(hw_init_dst.relative_to(bundle)))

removed = []
goldfish_excluded = bundle / "vendor/etc/permissions/goldfish_excluded_hardware.prebuilt.xml"
if goldfish_excluded.exists():
    goldfish_excluded.unlink()
    removed.append(str(goldfish_excluded.relative_to(bundle)))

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
            path.unlink()
            removed.append(str(path.relative_to(bundle)))

print(
    "patch-guest-googlebook: identity Googlebook Acer 14 "
    f"(updated {len(changed)} property files, removed {len(removed)} emulator files)"
)
PY
