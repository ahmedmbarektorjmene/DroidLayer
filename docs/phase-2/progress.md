# Phase 2 progress log

## 2026-12-16 - Phase 2 entry and Milestone 1 completion

Phase 2 implementation started immediately after the Phase 0/1 review, without
waiting for a separate planning-only stop. Work focused on **Milestone 1:
production runtime foundation (work package A)** so later Android bootstrap,
graphics and app work builds on real supervised runtime infrastructure rather
than experiment scripts.

### Implemented

| Area | Files / crates | Notes |
|---|---|---|
| Workspace and host crates | `Cargo.toml`, `Cargo.lock`, `crates/andlink-{sandbox,runtime,d,cli}` | Rust 2021, glibc host; offline build verified |
| Session sandbox | `crates/andlink-sandbox/src/{lib.rs,session.rs,bin/andlink-sandbox.rs}` | userns ID maps via newuidmap/newgidmap, mount+pivot_root, bundle binds, persistent `/data`, binderfs, property_info stage, PID ns supervisor, task control protocol |
| App task isolation | same crate | Per-app mount ns, fresh tmpfs `/tmp`, `PR_SET_NO_NEW_PRIVS`, Landlock ABI-aware ruleset, checked group/gid/uid drop, empty caps, dumpable 0, baseline seccomp denylist, app data provisioning/chown |
| Runtime foundation | `crates/andlink-runtime/src/{config,layout,bundle,idmap,control,hostcheck}.rs` | Strict version-1 TOML, XDG paths, atomic state, lockfile, bundle manifest/contract validation, subordinate ID parsing/composition/validation, doctor probes, control protocol |
| Host daemon | `crates/andlinkd/src/main.rs` | Single-instance flock, Unix control socket, task state machine, session/task restart backoff, state snapshots, logs, graceful shutdown + forced process-group kill fallback |
| CLI | `crates/andlink-cli/src/main.rs` | `andlink init/doctor/status/shutdown/version` |
| Reproduction and staging | `scripts/phase2/{stage-dev-bundle.sh,run-milestone1.sh}` | Dev bundle symlink view of prepared Phase 1 payload; end-to-end M1 acceptance script |
| Repository/source/build skeleton | `README.md`, `android/`, `build/`, `packaging/`, `docs/phase-2/` | Pins, fork/patch policy, remote build contract, separation of host/target, no fake claims |
| Tests | crate unit tests + acceptance script | 16 unit tests pass; M1 acceptance passes with formal logs |

### Verification evidence

- **Unit tests:** `cargo test --workspace --offline` -> 16 passed, 0 failed
  (11 `andlink-runtime`, 5 `andlink-sandbox`). Log:
  `docs/phase-2/logs/milestone1-unit-tests.log`.
- **Milestone 1 end-to-end:** `scripts/phase2/run-milestone1.sh` -> PASS, log:
  `docs/phase-2/logs/milestone1-acceptance.log`.
  Verified in that run against genuine Android 17 x86_64 `/system/bin/sh` and
  `/system/bin/toybox` from the prepared official Android 17 payload:
  - `andlink init` default config creation, overwrite refusal without `--force`,
    and `--force` overwrite; `andlink doctor` returns OK with observed
    user namespace, subordinate IDs, newuidmap/newgidmap, Landlock ABI 11,
    seccomp, binderfs and live Wayland socket; X11/graphics emit WARN only.
  - Daemon/session start (Landlock ABI 11), persisted write to
    `/data/user/10000/persist.txt` in run 1, host ownership
    `109999` (subuid base + uid - 1) and content verified.
  - Second daemon instance refuses to start due to held lock.
  - Graceful `andlink shutdown` -> daemon exit 0, `state.json`
    `clean_shutdown: true`, socket and pid files removed.
  - Daemon/session restart (run 2, fresh session rootfs): app uid 10000 reads the
    persisted token; app uid 10001 is denied reading it (Landlock); app uid 10000
    is denied reading a world-readable host file under `/data`
    (`/data/landlock-probe.txt` mode 0644) outside its allowed app data;
    `/dev/binder` and `/dev/binderfs/binder` are present in the app view;
    per-app `/tmp` files work; failing task with `restart = "on_failure"`
    restarts (observed `restarts=1`); second graceful shutdown clean.
  - Note: run 2 creates `restart-probe` exiting 3 repeatedly with backoff before
    shutdown; status in log shows restarting with restarts=1. Test waits for at
    least one restart, not a stable long-lived process.

### Known limitations and honest gaps

- **Not implemented yet:** real Android init/property service, service manager/
  Binder services, SELinux/Binder secctx production adaptation, cgroup/task
  profiles, HAL/VINTF, APEX activation, SurfaceFlinger/DisplayManager/graphics,
  Wayland window integration, input injection, APK install/preflight, Activity
  launch, audio/network brokers. These are M2-M8 and blockers B1-B5, B7-B13.
- **No framework/app claim.** Phase 2 acceptance (running genuine Android apps
  as native Wayland windows) has not been reached; **B1 remains critical**.
- **No full GPG/security claim.** Seccomp is a baseline denylist and not yet
  negative-tested in the e2e script; Landlock/`/proc` exposure, DAC data dirs
  (0755), system profile confinement, Binder ACLs and no-SELinux semantics remain
  open under B11/B2/B3.
- **Dev payload provenance.** Local acceptance uses the official Android 17 SDK
  prebuilt payload staged from the Phase 1 preparation; pinned-source build
  server/CI is not provisioned (B8). No release artifact or packaging exists.
- **Cleanup/lifecycle:** normal session exit removes scratch rootfs/props;
  abrupt helper SIGKILL may leave stale `rootfs-*` scratch dirs (startup GC
  pending). Resetting subordinate-owned app data needs a mapped-namespace helper
  (the test script does this via `unshare` map flags).
- **Experiment shims:** not referenced by any production crate; Phase 1 files
  remain isolated under `experiments/phase1` for historical reproduction.

### Next steps (ordered)

1. **B1 critical graphics spike/M3** (highest risk; gates framework/app window
   path): establish a genuine host-compatible graphics/composer/EGL route for
   SurfaceFlinger and verify DisplayManagerService/system_server startup.
2. **M2 Android session bootstrap:** property service/init adaptation (B4),
   servicemanager/hwservicemanager with production secctx adaptation (B2/B3),
   APEX/installd/minimal HALs (B7/B10); use production `andlinkd` tasks, no
   shims.
3. **M8 build infrastructure in parallel:** provision remote AOSP build server/CI
   from pinned lock, produce pinned runtime bundle + SBOM/provenance (B8), then
   boot image/GC config (B9).
4. **M4/M5/M6** app install, app execution, and Wayland/input vertical slice.
5. **M7** security hardening/threat model and negative test suite before any
   release claim.

## 2026-12-16 - APK preflight, B1/B4 production-runtime diagnostics

Work continued on solvable host-side pieces while B1 remains the critical
framework gate.

### Implemented and verified

- **Host APK inspection/preflight (partial M4):** new
  `crates/andlink-runtime/src/apk.rs` (ZIP validation, binary AXML manifest
  parser, metadata/permissions/activities/launcher, native ABI scan with
  x86_64-only policy, v1/v2/v3 structural signature scheme detection, split
  rejection, SHA-256) and CLI `andlink apk inspect|check <apk> [--json]`.
  `andlink install` is deliberately not exposed because no genuine
  PackageManager/installd path exists yet.
- **Project test APK:** `tests/apk/andlink-test/` (Java Activity with status text
  and clickable button) and `scripts/phase2/build-test-apk.sh` using pinned SDK
  build-tools 37.0.0 + platform android-37.0 + host JDK; generates
  `.phase2-work/test-apk/andlink-test.apk` signed with a test-only key. Binary
  and keystore stay git-ignored.
- **Tests:** `cargo test --workspace --offline` -> 20 passed (15 runtime, 5
  sandbox), log `docs/phase-2/logs/unit-tests-apk.log`;
  `scripts/phase2/run-apk-preflight-tests.sh` -> PASS, log
  `docs/phase-2/logs/apk-preflight.log` (apksigner v3 + aapt2 verification,
  inspect/check JSON fields, corrupt -> InvalidZip, arm64-v8a-only ->
  UnsupportedAbi, unsigned -> UnsignedApk).
- **B1 production probes (no Phase 1 shims):**
  `docs/phase-2/experiments/b1-egl-probe/` runs a Bionic x86_64 EGL/GLES2 probe
  and a direct ANGLE probe as system tasks through `andlinkd`. Logs
  `docs/phase-2/logs/b1-egl-probe.log` and `b1-angle-probe.log`: default EGL
  initializes but `eglChooseConfig` returns 0 configs; genuine ANGLE fails
  `eglInitialize` with Vulkan error -3 because the payload only ships the
  goldfish/gfxstream `vulkan.ranchu.so` ICD. B1 remains OPEN.
- **B4 production probe:** `docs/phase-2/experiments/bootstrap-probe/run.sh`
  starts genuine `servicemanager` and `hwservicemanager` as system tasks with no
  shims; both immediately SIGABRT because no real property service sets
  `ro.property_service.version` / accepts property writes. Log
  `docs/phase-2/logs/bootstrap-probe.log`. B4/B3 remain OPEN.
- Added docs `docs/phase-2/apk-installation.md`, `graphics.md`,
  `android-bootstrap.md`.

### Still not achieved

No genuine Android framework/services boot, no PackageManager/installd install,
no app launch, no SurfaceFlinger/DisplayManager, no Wayland window. B1 critical;
B2/B3/B4/B5/B7/B8/B9/B10/B11/B12/B13 still open/partial as documented in
`blockers.md`.

## 2026-12-16 - Production property service (B4 component) and B1 SwiftShader ICD probe

### Implemented and verified

- **Production property service (B4 component, partial):** new
  `crates/andlink-sandbox/src/property.rs` started by the session supervisor
  before `SessionEvent::Ready`. It parses the bundle serialized `property_info`
  trie, initializes Bionic `prop_area` files for all contexts plus
  `properties_serial`, seeds partition build props in AOSP order with boot
  derivations (`ro.product.*`, `ro.build.fingerprint`, abilist, vendor API
  level) and `ro.property_service.version=2`, and serves
  `PROP_MSG_SETPROP2`/legacy v1 on `/dev/socket/property_service` with property
  name/value/type validation, `ro.*` write-once, dirty backup/serial/futex
  notification, and explicit control-property rejection (`ctl.*`,
  `sys.powerctl`, `selinux.restorecon_recursive`).
- **Non-SELinux property ACL model:** writes are default-deny per task via
  config `property_permissions` (exact name or trailing `*`) for system-profile
  tasks only; app-profile declarations are rejected at config validation.
  `SO_PEERCRED` PIDs are mapped to managed tasks by `/proc/<pid>/status` PPid
  walking so shell/helper descendants inherit task identity. This is an
  explicit, documented divergence from Android SELinux domains (B2/B3 remain
  open).
- **Tests:** `cargo test --workspace --offline` -> 26 passed (15
  `andlink-runtime`, 11 `andlink-sandbox`), including new property service unit
  tests for serialized trie parsing, prop area add/update/serial/long values,
  v1/v2 protocol, ACL/app denial, type validation, read-only, malformed
  names/control properties, and boot seeding/derivation.
- **Production-runtime property probe:**
  `docs/phase-2/experiments/property-probe/run.sh` -> log
  `docs/phase-2/logs/property-probe.log`. Genuine Android 17 `/system/bin/sh`,
  `getprop`, `setprop` through `andlinkd` read seeded props, wrote
  `test.andlink.value` with explicit ACL, were denied without grant and from
  app profile (`PROP_ERROR_PERMISSION_DENIED`), rejected invalid bool
  (`PROP_ERROR_INVALID_VALUE`), rejected `ro.build.version.sdk` overwrite
  (`PROP_ERROR_READ_ONLY_PROPERTY`), and rejected `ctl.start`
  (`PROP_ERROR_HANDLE_CONTROL_MESSAGE`).
- **Bootstrap probe after property service:** log
  `docs/phase-2/logs/bootstrap-probe-b4.log`: genuine `hwservicemanager`
  successfully wrote `hwservicemanager.disabled=false` via v2 property protocol;
  `servicemanager` no longer logged the old-protocol warning; both still abort
  with SIGABRT on SELinux context handling (B2/B3).
- **B1 direct SwiftShader probe (local, not yet packaged reproducibly):**
  Bionic x86_64 `vulkan.pastel.so` built locally from pinned AOSP SwiftShader
  (`612a16bff02042e51d6bb154dfd4107d43ed876f`) with NDK r30. Probe
  `docs/phase-2/experiments/b1-vulkan-probe/` log
  `docs/phase-2/logs/b1-swiftshader-icd-probe.log`: direct
  `vk_icdGetInstanceProcAddr` -> `vkCreateInstance` -> SwiftShader physical
  device/queue OK inside production `andlinkd`. Framework loader integration
  (property selection/ANGLE) and SF/DisplayManager/pixels remain OPEN.

### Still not achieved

No genuine Android framework/services boot, no Binder service registration,
no APEX/init full lifecycle, no PackageManager/installd install, no app launch,
no SurfaceFlinger/DisplayManager frames, no Wayland window. B1 critical;
B2/B3/B4(init lifecycle)/B5/B7/B8/B9/B10/B11/B12/B13 remain open/partial as
recorded in `blockers.md`.

## 2026-12-16 - Boot property configuration and framework Vulkan SwiftShader selection

- Added production config `[session] boot_properties` (validated property
  name/value/type/conflict, trusted seed before task spawns; control properties
  rejected) wired config -> daemon -> sandbox spec -> property service.
  Unit tests: `cargo test --workspace --offline` -> 27 passed (15 runtime, 12
  sandbox).
- Genuine framework `/system/lib64/libvulkan.so` in production `andlinkd` now
  selects the locally built pinned-source SwiftShader ICD with
  `ro.hardware.vulkan=pastel` and enumerates `SwiftShader Device (Subzero)`
  (log `docs/phase-2/logs/b1-vulkan-probe-swiftshader.log`).
- ANGLE `eglInitialize` now blocks in `android::waitForAllocator()` waiting
  for the graphics allocator service via Binder/service manager (host gdb
  backtrace in `docs/phase-2/logs/b1-angle-swiftshader-wait-allocator.log`),
  confirming B2/B3 and B7 allocator closure as the next critical path. B1
  remains OPEN.

## 2026-12-17 - Genuine servicemanager bootstrap with real Binder probes (B2/B3 servicemanager component, partial)

### Implemented and verified

- **SELinux root cause probe:** `docs/phase-2/experiments/b2-selinux-probe/`
  log `docs/phase-2/logs/b2-selinux-probe.log` shows genuine Android 17
  `libselinux` reports no SELinux (`is_selinux_enabled()=0`,
  `selinux_status_open` errno 2, `getcon/getpidcon` errno 22,
  `security_getenforce` errno 2).
- **Pinned `frameworks/native` fork (local, dev-only):** three ordered patches
  under `android/patches/frameworks-native/`:
  1. optional perfetto/vintf build guards (dev payload libs),
  2. non-SELinux Binder-attested UID access policy (add/list restricted to
     UIDs 0/1000, find allowed for all, denials return `EX_SECURITY`; SELinux
     path retained unchanged),
  3. non-SELinux legacy `BINDER_SET_CONTEXT_MGR` ioctl path + stderr logging
     fallback (SELinux `becomeContextManager()`/`setRequestingSid` path
     unchanged). Verified patched Git tree
     `3a49c5a76a6bf13308b33861fee3c061aaa035c9`;
     `android/upstream.lock.toml` records commits, patch list, tree and
     SHA-256 values; fork URL/revision remain unpublished (B8, no remote).
- **Build automation:** `scripts/phase2/build-servicemanager.sh [--stage]`
  shallow-fetches the locked upstream commits, applies/verifies the patch
  series, generates AIDL headers (SDK build-tools 37 aidl, dev-only) and
  compiles/links genuine `servicemanager` and the B2/B3 probe binaries with
  NDK r30 against dev payload system libs (dev-only, B8); writes
  `provenance.txt` + `SHA256SUMS`; stages into the hardlink overlay bundle
  without modifying the Phase 1 payload. `scripts/phase2/prepare-overlay-bundle.sh`
  creates the overlay bundle.
- **B2/B3 behavioral probe:** `scripts/phase2/run-b2-binder-probe.sh`, log
  `docs/phase-2/logs/b2-binder-probe.log` (`B2_B3_PROBE=PASS`). Through
  production `andlinkd` with genuine `servicemanager` and genuine libbinder
  probe tasks verified: registration, discovery/list, PING/echo/WHO
  transactions, FD passing (memfd), kernel-attested caller UID/PID attribution
  for UIDs 0/1000/10000, death notifications (~3 s), 8-thread/200-transaction
  concurrency with zero failures, and app UID 10000/10001 denial for add/list
  (`EX_SECURITY`) with lookup/transactions allowed.
- **Tests:** `cargo test --workspace --offline` -> 27 passed (15 runtime, 12
  sandbox); `cargo fmt --check`; `git diff --check`.

### Still not achieved

Genuine `hwservicemanager`/`/dev/hwbinder` HIDL bootstrap is not yet adapted
or tested; SELinux domain semantics are absent (coarse UID fallback only);
init-style service ordering/readiness and APEX activation remain open; no
graphics allocator/composer HAL; no SurfaceFlinger/DisplayManager; no
PackageManager/installd install; no app launch; no Wayland window. B1 critical;
B2/B3/B4(init lifecycle)/B5/B7/B8/B9/B10/B11/B12/B13 remain open/partial.

## 2026-12-17 - Genuine hwservicemanager bootstrap and HIDL probe (B2/B3 hwservicemanager component, partial)

### Implemented and verified

- **Pinned `system/hwservicemanager` fork (local, dev-only):**
  `android/patches/system-hwservicemanager/0001-uid-policy-and-legacy-context-manager-without-selinux.patch`
  adds a Binder-attested UID policy when `is_selinux_enabled()==0`
  (add/list restricted to UIDs 0/1000, get allowed for all, SELinux path
  unchanged), skips `setRequestingSid` and becomes context manager with the
  legacy `BINDER_SET_CONTEXT_MGR` ioctl on libhwbinder `ProcessState`'s
  existing `/dev/hwbinder` fd before polling. Verified patched Git tree
  `e856b63d79ab9980c9fb5045e8ae72664e8277b9`; patch-series and patched-diff
  SHA-256 `f91d8f0d19c318a78d95e179ae3fa07e3dbddbc875ac3fcf8b1b483d819470ba`.
  `android/upstream.lock.toml` records the upstream commit
  `dd53fa353f1c66f5e5b091e40bb2dc2fb6827635` and pinned helper sources
  (`system/libhidl`, `system/libhwbinder`, `system/libfmq`,
  `system/tools/hidl`, etc.); remote fork publication remains B8.
- **Build automation:** `scripts/phase2/build-hwservicemanager.sh [--stage]`
  shallow-fetches the locked commits, applies/verifies the patch, builds the
  pinned host `hidl-gen` with host clang++/bison/flex/OpenSSL/jsoncpp
  (dev-only), generates HIDL headers and the test interface `EchoAll.cpp`,
  compiles genuine hwservicemanager + `hidl_probe` with NDK r30 against dev
  payload libs (dev-only, B8) and payload-ABI libc++ config, writes
  provenance/SHA256SUMS and stages into the overlay after unlinking targets.
  Log `docs/phase-2/logs/hwservicemanager-build.log`; binary SHA-256
  `hwservicemanager` `ac40b6da33ccdf710835852bbfb49122ab97d62b6012fd68a8577567656c2954`,
  `hidl_probe` `f6366c92ff81ee22de963c0c54ad8dacd90e3148afeb1e8261b4e72e3a7282aa`.
- **B3 behavioral probe:** `scripts/phase2/run-b3-hwservicemanager-probe.sh`,
  log `docs/phase-2/logs/b3-hwservicemanager-probe.log`
  (`B3_HWSERVICEMANAGER_PROBE=PASS`). Through production `andlinkd` verified
  hwservicemanager property writes/readiness, HIDL service registration,
  discovery/list/find, VINTF `getTransport=HWBINDER`, PING/echo/FD passing
  with UID/PID attribution, preexisting/new service notifications +
  unregister, `ITokenManager`, death notification (~3 s), 8-thread/200
  concurrent transactions with zero failures, non-system UID 10000/10001
  add/list denial with find/transaction allowed and forged service rejected,
  and app-profile `/dev/hwbinder` Landlock denial.

### Still not achieved

SELinux domains/contexts absent; UID policy is coarse with no per-service/
per-caller enforcement; secctx-requesting Binder services still fail on Rust
Binder and need a documented policy; init-style ordering/readiness and APEX
activation remain open; no allocator/composer HAL; no
SurfaceFlinger/DisplayManager frames; no PackageManager/installd install; no
app launch; no Wayland window. B1 critical; B2/B3/B4(init lifecycle)/B5/B7/B8/
B9/B10/B11/B12/B13 remain open/partial.
