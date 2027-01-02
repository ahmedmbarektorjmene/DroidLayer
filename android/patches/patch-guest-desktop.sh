#!/usr/bin/env bash
# Remove handheld-only applications and telephone/SIM components from a staged
# Android bundle so it behaves as a desktop Android runtime. The genuine
# framework, application runtime, WebView, providers needed by apps, and GApps
# packages are left intact. The patch is idempotent.
set -Eeuo pipefail
umask 022

usage() {
    cat >&2 <<'EOF'
Usage: patch-guest-desktop.sh BUNDLE_DIR

Remove handheld launcher, phone/SIM, contacts, calendar, camera, gallery,
messaging, clock, search and music/dream applications from the Android bundle.
EOF
}

[[ $# -eq 1 ]] || { usage; exit 2; }
BUNDLE="$1"
[[ -d "$BUNDLE" ]] || { printf 'patch-guest-desktop: not a directory: %s\n' "$BUNDLE" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { printf 'patch-guest-desktop: missing python3\n' >&2; exit 1; }

python3 - "$BUNDLE" <<'PY'
import shutil
import sys
from pathlib import Path

bundle = Path(sys.argv[1]).resolve()

# Each entry is a package directory under a standard Android partition. Keep
# this list explicit so removals are auditable and cannot accidentally match a
# user-installed application or a core framework provider.
REMOVE_DIRS = (
    # Home launcher, search, handheld media and screensaver applications.
    "system_ext/priv-app/Launcher3QuickStep",
    "system_ext/priv-app/MultiDisplayProvider",
    "product/app/QuickSearchBox",
    "product/app/Calendar",
    "product/app/Camera2",
    "product/app/DeskClock",
    "product/app/Gallery2",
    "product/app/Music",
    "product/app/PhotoTable",
    "product/app/messaging",
    "product/app/LatinIME",
    "system/app/BasicDreams",
    "system/app/CameraExtensionsProxy",
    "system/app/BluetoothMidiService",
    "system/app/BookmarkProvider",
    "system/app/PartnerBookmarksProvider",
    "system/app/EasterEgg",
    "system/priv-app/MusicFX",
    # Contacts and dialer, including their providers and helpers.
    "product/priv-app/Contacts",
    "product/priv-app/Dialer",
    "system/priv-app/ContactsProvider",
    "system/priv-app/ContactsPicker",
    "system/priv-app/E2eeContactKeysProvider",
    "system/priv-app/BlockedNumberProvider",
    # Calendar provider is only needed by the removed Calendar app.
    "system/priv-app/CalendarProvider",
    # Telephony, SIM, IMS, carrier, SMS, cell broadcast and emergency apps.
    "product/priv-app/ImsServiceEntitlement",
    "system/priv-app/TeleService",
    "system/priv-app/TelecomShim",
    "system/priv-app/TelephonyProvider",
    "system/priv-app/MmsService",
    "system/priv-app/ONS",
    "system/priv-app/CallLogBackup",
    "system/priv-app/CellBroadcastLegacyApp",
    "system/app/CarrierDefaultApp",
    "system/app/SimAppDialog",
    "system/app/Stk",
    "system_ext/priv-app/CarrierConfig",
    "system_ext/priv-app/EmergencyInfo",
    "system_ext/priv-app/EmulatorRadioConfig",
    # Telephony/cell-broadcast APK contents; the exploded APEX framework jars
    # stay because they are on the genuine Android boot classpath.
    "apex/com.android.telephonycore/priv-app/TelecomUi@*",
    "apex/com.android.telephonycore/priv-app/TelecomServiceResources@*",
    "apex/com.android.cellbroadcast/priv-app/CellBroadcastApp@*",
    "apex/com.android.cellbroadcast/priv-app/CellBroadcastServiceModule@*",
    # USB webcam mode is a handheld-only camera feature.
    "system/priv-app/DeviceAsWebcam",
    # Developer/telemetry, printing, backup and enterprise-only helpers that
    # auto-start background processes on a desktop session without being needed
    # for apps, permissions, or the core Android runtime.
    "system/app/Traceur",
    "system/priv-app/DeviceDiagnostics",
    "system/app/PrintSpooler",
    "system/priv-app/BuiltInPrintService",
    "system/app/PrintRecommendationService",
    "system/priv-app/DynamicSystemInstallationService",
    "system/priv-app/ManagedProvisioning",
    "system/priv-app/LocalTransport",
    "product/priv-app/StatementService",
    # Optional mobile/ads/health/remote-provisioning APK payloads inside APEX
    # containers. The APEX framework jars remain on the boot classpath.
    "apex/com.android.healthfitness/priv-app/HealthConnectController@*",
    "apex/com.android.healthfitness/app/HealthConnectBackupRestore@*",
    "apex/com.android.adservices/priv-app/AdServicesApk@*",
    "apex/com.android.ondevicepersonalization/priv-app/OnDevicePersonalization@*",
    "apex/com.android.ondevicepersonalization/app/FederatedCompute@*",
    "apex/com.android.rkpd/priv-app/rkpdapp@*",
    # Bluetooth, NFC, UWB, tethering and cellular radios are outside the
    # desktop runtime scope. Remove their optional APK payloads; the exploded
    # APEX framework jars remain for boot-classpath compatibility. Keep the
    # Wi-Fi resources package because SystemServer registers the genuine
    # WifiManager service when android.hardware.wifi is advertised, and apps
    # expect that service to exist even without a Wi-Fi radio.
    "apex/com.android.bt/app/Bluetooth@*",
    "apex/com.android.wifi/app/OsuLogin@*",
    "apex/com.android.wifi/app/WifiDialog@*",
    "apex/com.android.tethering/priv-app/TetheringNext@*",
    "apex/com.android.nfcservices/priv-app/NfcNciApex@*",
    "apex/com.android.uwb/priv-app/ServiceUwbResources@*",
    "apex/com.android.virt/app/android.system.virtualmachine.res@*",
    "apex/com.android.devicelock/priv-app/DeviceLockController@*",
    # CTS shims, SDK setup, browser shell and miscellaneous optional helpers.
    "apex/com.android.apex.cts.shim/app/CtsShim@MAIN",
    "apex/com.android.apex.cts.shim/priv-app/CtsShimPriv@MAIN",
    "system_ext/priv-app/SdkSetup",
    "product/app/Browser2",
    "system/priv-app/BackupRestoreConfirmation",
    "system/priv-app/Tag",
    "system_ext/priv-app/AvatarPicker",
    "system/priv-app/EyeDropper",
    "system/priv-app/SoundPicker",
    "system/app/AppSearchAiSealConfig",
    # Wallpaper, live-wallpaper, theme and device-emulation components are not
    # used by the desktop runtime (SystemUI/launcher/screensaver are absent).
    "system_ext/priv-app/ThemePicker",
    "system/app/WallpaperBackup",
    "system_ext/priv-app/WallpaperCropper",
    "system/priv-app/LiveWallpapersPicker",
    "product/overlay/DisplayCutoutEmulationCorner",
    "product/overlay/DisplayCutoutEmulationDouble",
    "product/overlay/DisplayCutoutEmulationEmu01",
    "product/overlay/DisplayCutoutEmulationHole",
    "product/overlay/DisplayCutoutEmulationTall",
    "product/overlay/DisplayCutoutEmulationWaterfall",
    "product/overlay/EmulationPixel2XL",
    "product/overlay/EmulationPixel3",
    "product/overlay/EmulationPixel3a",
    "product/overlay/EmulationPixel3aXL",
    "product/overlay/EmulationPixel3XL",
    "product/overlay/EmulationPixel4",
    "product/overlay/EmulationPixel4a",
    "product/overlay/EmulationPixel4XL",
    "product/overlay/EmulationPixel5",
    "product/overlay/EmulationPixel6",
    "product/overlay/EmulationPixel6a",
    "product/overlay/EmulationPixel6Pro",
    "product/overlay/EmulationPixel7",
    "product/overlay/EmulationPixel7a",
    "product/overlay/EmulationPixel7Pro",
    "product/overlay/EmulationPixel8",
    "product/overlay/EmulationPixel8a",
    "product/overlay/EmulationPixel8Pro",
    "product/overlay/EmulationPixelFold",
    "product/overlay/FontNotoSerifSource",
    "product/overlay/NotesRoleEnabled",
    # Captive portal and MTP use-case apps.
    "system/app/CaptivePortalLogin",
    "system/priv-app/MtpService",
    # Android's document/file pickers are replaced by the native XDG portal
    # bridge APK; keep framework content providers but remove the old UI.
    "system/priv-app/DocumentsUI",
    "system/priv-app/Files",
    "system_ext/priv-app/Files",
    "product/app/Files",
    "system/app/Files",
    # ExternalStorageProvider is replaced by the host-backed provider in the
    # DroidLayerFiles APK, which uses the standard externalstorage authority.
    "system/priv-app/ExternalStorageProvider",
)

# Individual files (not package directories) to remove: overlays and hardware
# feature declarations for radios that are intentionally not part of scope.
# Keep android.hardware.wifi.xml: advertising the Wi-Fi feature makes the
# genuine SystemServer register WifiManager, which apps query unconditionally
# even when no radio is present.
REMOVE_FILES = (
    "product/overlay/UwbOverlay.apk",
    "vendor/etc/permissions/android.hardware.bluetooth.xml",
    "vendor/etc/permissions/android.hardware.bluetooth_le.xml",
    "vendor/etc/permissions/android.hardware.wifi.direct.xml",
    "vendor/etc/permissions/android.hardware.wifi.passpoint.xml",
    "vendor/etc/permissions/android.hardware.uwb.xml",
    "apex/com.android.devicelock/etc/permissions/com.android.devicelockcontroller.xml",
    "apex/com.android.devicelock/etc/sysconfig/preinstalled-packages-com.android.devicelockcontroller.xml",
    "system/etc/permissions/com.android.documentsui.xml",
    "system/etc/compatconfig/documents-ui-compat-config.xml",
)

removed = []
missing = []
for rel in REMOVE_DIRS:
    matches = sorted(bundle.glob(rel)) if "*" in rel else [bundle / rel]
    matches = [p for p in matches if p.exists() or p.is_symlink()]
    if not matches:
        missing.append(rel)
        continue
    for path in matches:
        if path.is_symlink() or not path.is_dir():
            raise SystemExit(
                f"patch-guest-desktop: refusing to remove unexpected entry: {path.relative_to(bundle)}"
            )
        shutil.rmtree(path)
        removed.append(str(path.relative_to(bundle)))

for rel in REMOVE_FILES:
    path = bundle / rel
    if not path.exists() and not path.is_symlink():
        missing.append(rel)
        continue
    if path.is_symlink() or path.is_dir():
        raise SystemExit(
            f"patch-guest-desktop: refusing to remove unexpected entry: {rel}"
        )
    path.unlink()
    removed.append(rel)

# BluetoothService validates that FEATURE_BLUETOOTH has an adapter app when the
# feature is advertised. Remove the handheld feature declaration as well as the
# separate feature XMLs so the genuinely absent Bluetooth stack is consistent.
feature_xml = bundle / "vendor/etc/permissions/handheld_core_hardware.xml"
if feature_xml.is_file():
    text = feature_xml.read_text()
    needle = '    <feature name="android.hardware.bluetooth" />' + "\n"
    if needle in text:
        feature_xml.write_text(text.replace(needle, "", 1))
        removed.append("vendor/etc/permissions/handheld_core_hardware.xml#bluetooth")
    else:
        missing.append("vendor/etc/permissions/handheld_core_hardware.xml#bluetooth")

print(
    "patch-guest-desktop: removed "
    f"{len(removed)} out-of-scope package/config entries "
    f"({len(missing)} already absent)"
)
PY
