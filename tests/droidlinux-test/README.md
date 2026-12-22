# Andlink test APK

Project-owned minimal Android application used for Phase 2 APK preflight,
installation, launch and Wayland interaction acceptance tests.

- Package: `com.example.andlinktest`
- Launcher activity: `com.example.andlinktest.MainActivity`
- UI: title, status text (`Ready`), text field (`Type here`) that updates the
  status text to `Text: ...` and logs `AndlinkTest: Text: ...`, and button
  (`Click me`) that updates the status text to `Button clicked! Clicks: N` and
  logs `AndlinkTest: button click N`. Used to verify mouse clicks and keyboard
  layout/character translation through the native Wayland input pipeline.
- Pure Java + Android framework resources; no native libraries, so it is
  x86_64-compatible without an ABI-specific native library.

## Build

The APK binary is a generated artifact and is not committed. Build it with the
pinned SDK tools from `build/toolchains.toml`:

    scripts/phase2/build-test-apk.sh

Output: `.phase2-work/test-apk/andlink-test.apk` (plus unsigned/aligned
intermediates, signing certificate report and build log). The script uses a
test-only signing key stored under `.phase2-work/test-apk/test.keystore`
(git-ignored); set `ANDLINK_TEST_KEYSTORE` to reuse another test key. Never use
this key for release artifacts.
