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

print(
    "patch-guest-desktop: removed "
    f"{len(removed)} handheld package directories "
    f"({len(missing)} already absent)"
)
PY
