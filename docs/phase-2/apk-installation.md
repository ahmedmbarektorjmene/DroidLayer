# APK inspection and installation status

Date: 2026-12-16. Status: **host APK preflight and project test APK implemented
and tested; genuine PackageManager/installd installation is NOT yet implemented
or tested** because the Android framework boot path is blocked (B1 graphics and
B2/B3/B4/B5 bootstrap services). No fake package records or manual /data/app
extraction exist.

## Implemented in this unit

### 1. APK preflight library (`andlink_runtime::apk`)

Source: `crates/andlink-runtime/src/apk.rs`. Host glibc Rust only.

- Validates path is a regular file, non-empty, within the configured 4 GiB
  preflight ceiling; computes SHA-256 over the APK bytes.
- Opens the APK with the Rust `zip` crate; rejects invalid ZIP/APK archives
  and archives missing `AndroidManifest.xml`.
- Parses Android binary XML (`AndroidManifest.xml`): string pool (UTF-8 and
  UTF-16), start/end element chunks and typed/raw attributes. Extracts:
  package name, versionCode, versionName, minSdkVersion, targetSdkVersion,
  `uses-permission`/`uses-permission-sdk-23` names, `application`
  `extractNativeLibs`, activities / activity-alias with exported flag and
  MAIN+LAUNCHER intent-filter detection, split/feature split attributes and the
  `com.android.vending.splits.required` metadata flag.
- Scans `lib/<abi>/*.so` entries for native ABIs and libraries. Supported ABI
  is x86_64 only; APKs with native libraries but no x86_64 are rejected with
  `UnsupportedAbi`. Pure-DEX APKs are accepted with no selected ABI.
- Reports structural signature scheme presence: v1 META-INF `.SF`+`.RSA/.DSA/.EC`
  entries and APK Signing Block scheme IDs (v2, v3, v3.1). This is structural
  presence, not cryptographic signature verification; PackageManager remains
  the trust authority. Unsigned APKs are rejected with `UnsignedApk`.
- Split/feature split APKs are rejected in install preflight with
  `UnsupportedSplitApk` until real split-session installation is implemented.
- Errors are structured JSON `{ code, message }` objects with stable codes:
  `IoError`, `NotAFile`, `EmptyApk`, `ApkTooLarge`, `InvalidZip`,
  `MissingManifest`, `MalformedManifest`, `UnsupportedSplitApk`,
  `UnsignedApk`, `UnsupportedAbi`.
- Known parser limits: resource-reference values (for example
  `versionName="@string/..."`) are not resolved through `resources.arsc` and appear as
  absent/null; versionCodeMajor is not combined; manifest AXML attribute lookup
  matches local names (namespace-qualified names currently normalized to local
  name); signing block parser handles standard non-ZIP64 EOCD offsets.

### 2. CLI commands

`andlink apk inspect <FILE.apk> [--json]` — prints parsed metadata and shows
whether install preflight would pass; exits 0 on successful parse, 1 on parse
error.

`andlink apk check <FILE.apk> [--json]` — runs install preflight; exits 0 only
if the APK is eligible for the future genuine install path; exits 1 with a
structured error otherwise.

These commands do **not** install anything. `andlink install` is intentionally
not exposed yet because the Android PackageManager/installd path is not running.

### 3. Project-owned test APK

Source: `tests/apk/andlink-test/`.

- Package `com.example.andlinktest`, versionCode 1, versionName 1.0, minSdk 28,
  targetSdk 37, launcher activity `com.example.andlinktest.MainActivity` exported.
- UI: title, status text `Ready`, button `Click me`. Clicking updates status to
  `Button clicked! Clicks: N` and logs `AndlinkTest: button click N`; lifecycle
  logs in onCreate/onStart/onResume/onDestroy. Original Java + Android resources,
  no native libs, no third-party code.
- Build script: `scripts/phase2/build-test-apk.sh` uses pinned Android SDK
  build-tools 37.0.0 (`aapt2`, `d8`, `zipalign`, `apksigner`), platform
  `android-37.0/android.jar` and host JDK (`javac`, `keytool`). Output and test
  keystore live under `.phase2-work/test-apk/` (git-ignored). The generated APK
  is not committed; the source project is committed.
- Build output: `.phase2-work/test-apk/andlink-test.apk`, signed with generated
  test-only key (SHA-256 reported in build log); apksigner verifies APK Signature
  Scheme v3; aapt2 reports package/launcher/SDK metadata consistent with the
  source. Example APK SHA-256 varies per test key generation if keystore is
  removed; the persistent keystore makes repeated builds stable.

### 4. Tests executed

`scripts/phase2/run-apk-preflight-tests.sh` (log:
`docs/phase-2/logs/apk-preflight.log`) — PASS:

- built test APK and verified `apksigner verify` (v3 scheme) and `aapt2 dump badging`;
- `andlink apk inspect --json` fields: package, versionCode 1, versionName 1.0,
  minSdk 28, targetSdk 37, launcher activity, no native ABIs, split=false,
  signature schemes include v3, size and SHA-256 match the file;
- `andlink apk check --json` returns preflight OK;
- corrupt file rejected with `InvalidZip`;
- arm64-v8a-only APK: inspect reports ABI `arm64-v8a` / selected ABI null;
  check rejects with `UnsupportedAbi` mentioning x86_64;
- unsigned APK (META-INF and signing block removed) rejected with `UnsignedApk`.

Unit tests in `crates/andlink-runtime/src/apk.rs` (4 tests): valid synthetic
manifest/parse with native libs and v1 entries, ARM-only rejection, unsigned
and split rejection, corrupt/missing-manifest rejection. Run via
`cargo test --workspace --offline` (log:
`docs/phase-2/logs/unit-tests-apk.log`).

## Not yet implemented / blocked

- Genuine installation through Android `PackageManager` and `installd`:
  not implemented because no production Android framework/services session is
  running yet. Blockers: B1 (SurfaceFlinger/DisplayManager), B4 (real
  init/property service), B2/B3 (SELinux/Binder secctx production adaptation),
  B5/B7/B10.
- `andlink install` CLI/daemon request, APK transfer into the Android domain,
  PackageManager install session, verification of package queries/signing/UID/
  data directory, update/replace, genuine uninstall, split APK install sessions,
  and data-removal behavior are all pending until framework boot.
- Previous probes with production daemon (see
  `docs/phase-2/android-bootstrap.md` and logs) show genuine servicemanager/
  hwservicemanager abort immediately without a real property service, so there
  is no honest way to run PackageManager installation yet.

## Next implementation sequence after framework boot

1. Add daemon control request `InstallApk` (versioned protocol) with
   explicit error when Android package service is not ready; CLI `andlink
   install` validates via preflight, streams staged APK to a controlled path
   visible to Android, invokes `PackageManager` install session (real
   `cmd package install` / `PackageInstaller` + `installd` flow), waits for
   result and maps errors.
2. Query installed package via genuine PackageManager (Binder service), dump
   metadata/signing/UID/data dir, reinstall/update, uninstall (which invokes
   installd/package manager cleanup).
3. Add automated acceptance script asserting all install checks from the
   Phase 2 requirements and log evidence; only then expose/claim install.
