# Verification of LiteGapps x86_64 Android 17 archive

The optional Google Apps overlay is built only from this pinned archive:

- URL: https://sourceforge.net/projects/litegapps/files/litegapps/x86_64/37/lite/2026-12-04/LiteGapps-x86_64-17.0-20261204-official.zip/download
- File: `LiteGapps-x86_64-17.0-20261204-official.zip`
- Size: `131215152` bytes
- SHA-256: `664da494bde0ca2d11e68905137738da81b3c4b1da716784ac20e487e4823fc1`
- MD5: `34cd88ffc3ed86d41a766c8ed4135990` (matches the SourceForge published MD5;
  no authoritative SHA-256 was published, so the SHA-256 above is the computed
  digest of the verified archive)

## Exact contents

`archive-files.txt` is the exact sorted ZIP member list (39 entries) and
`tar-files.txt` is the exact sorted member list (69 entries, including
directories) of the nested `files/files.tar.xz`. `scripts/prepare-gapps-overlay.sh`
rejects any archive whose size, SHA-256, MD5, ZIP listing or nested tar listing
differs from these files.

The archive contains five APKs. Only the three in the curated set are retained:

| APK | Package | Version | Signer cert SHA-256 | Native ABIs |
| --- | --- | --- | --- | --- |
| GmsCore.apk | com.google.android.gms | 26.26.34 (260800-945364269) | 5f2391277b1dbd489000467e4c2fa6af802430080457dce2f618992e9dfb5402 | x86_64 (40 libs), x86 32-bit fallback (11 libs) |
| Phonesky.apk | com.android.vending | 52.4.41-31 [0] [PR] 953053140 | f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83 | x86_64 (9 libs) |
| GoogleServicesFramework.apk | com.google.android.gsf | 17 (37) | 7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053 | none |
| GoogleCalendarSyncAdapter.apk | com.google.android.syncadapters.calendar | 2024.14.0-622676295-release | 7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053 | none |
| GoogleContactsSyncAdapter.apk | com.google.android.syncadapters.contacts | 12 | f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83 | none |

All five APKs pass `apksigner verify` (APK Signature Scheme v3, single signer
`CN=Android, OU=Android, O=Google Inc., L=Mountain View, ST=California, C=US`).
The first two APKs with native code have x86_64 as their primary ABI; GmsCore
also carries its optional 32-bit x86 fallback. No ARM or other-architecture
native libraries are present. The runtime is x86_64-only.

## Curated overlay

`curated-files.sha256` pins the retained files (11 files):

- `product/priv-app/GmsCore/GmsCore.apk`
- `product/priv-app/Phonesky/Phonesky.apk`
- `system_ext/priv-app/GoogleServicesFramework/GoogleServicesFramework.apk`
- `product/etc/permissions/com.google.android.gms.xml`
- `product/etc/permissions/com.android.vending.xml`
- `product/etc/permissions/privapp-permissions-google-p.xml`
- `product/etc/permissions/split-permissions-google.xml`
- `product/etc/sysconfig/google.xml`
- `product/etc/sysconfig/google_build.xml`
- `system_ext/etc/permissions/com.google.android.gsf.xml`
- `system_ext/etc/permissions/privapp-permissions-google-se.xml`

Excluded are the two sync-adapter APKs, the dialer support jar/XML, all
default-permissions files, preferred-apps, Pixel experience/Gemini/Fi/XR
sysconfig files, and permission XMLs for apps that are not installed. No
user-facing Google apps other than Play Store are included.

On Android 17 the GmsCore manifest also requests
`android.permission.ACCESS_COMPANION_INFO`, a new signature|privileged
permission absent from the pinned archive's allowlists. The staging script adds
one supplementary file, `product/etc/permissions/privapp-permissions-droidlinux-gapps.xml`
from `packaging/gapps/overlay/`, that grants only that missing permission to
`com.google.android.gms`. The extracted LiteGapps files themselves remain
byte-for-byte unchanged.

Both separate permission copies of `com.google.android.gsf.xml` and
`privapp-permissions-google-se.xml` exist in the archive; the system_ext copy
is retained because GSF is installed under system_ext. The product copies are
redundant duplicates. The larger upstream permission files are kept byte-for-byte
from the archive; entries for absent packages are inert.

## Staging

    droidlinux init --gapps \
      --gapps-archive /path/to/LiteGapps-x86_64-17.0-20261204-official.zip

`droidlinux init` runs `scripts/install.sh`, which verifies the archive
SHA-256, extracts only the 11 allowlisted files, re-verifies all three APK
signers against the pinned certificate digests, checks the native library ABIs,
and merges the files into the staged bundle's `product/` and `system_ext/`.
The three pinned signer fingerprints are built into `scripts/install.sh`;
`--apksigner PATH` (or the `APKSIGNER` environment variable) overrides the
automatic lookup of `apksigner` in `PATH`, repo build-tools or Android SDK
build-tools. The supplementary Android 17 allowlist file is installed from
`packaging/gapps/overlay/` (or `/usr/share/droidlinux/gapps/overlay/` in a
package installation).

## Certification caveat

This verifies archive integrity, APK signatures, ABI compatibility and package
contents. It does not make the device Play Protect certified; Google sign-in
and Play Integrity behavior depend on device attestation outside this archive.
