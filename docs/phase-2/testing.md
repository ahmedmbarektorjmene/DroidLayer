# Phase 2 testing strategy and Milestone 1 verification

Date: 2026-12-16. Testing policy: real code, real Android 17 target binaries and
real kernel isolation primitives only. No mock Android services, no permissive
shims, and no pass claims from experiment-only harnesses.

## 1. Test layers

| Layer | What | Command / location | Current status |
|---|---|---|---|
| L1 Host unit tests | Config validation, path resolution, bundle contract, subuid parsing/map composition, control protocol serialization, sandbox map validation/protocol, APK AXML/preflight, property service parser/protocol/ACL | `cargo test --workspace --offline` | **27 passed** (15 runtime, 12 sandbox) |
| L2 Host runtime acceptance | Real daemon/CLI/sandbox lifecycle and security negative tests against genuine Android 17 binaries | `scripts/phase2/run-milestone1.sh` | **PASS** (Milestone 1) |
| L3 Android service bootstrap tests | Real property service/init, service managers, apexd, zygote, system_server, HALs; no shims in maps | `docs/phase-2/experiments/property-probe/run.sh`, `scripts/phase2/run-b2-binder-probe.sh`, `scripts/phase2/run-b3-hwservicemanager-probe.sh` + planned M2 | Property service component **PASS**; genuine `servicemanager` + Binder probe **PASS**; genuine `hwservicemanager` + HIDL probe **PASS**; full bootstrap not implemented (init lifecycle/B2/B3 residual policy) |
| L4 Graphics/virtual display tests | SurfaceFlinger/DisplayManager bring-up, frame buffer correctness, stress | Planned M3 | Blocked B1 |
| L5 APK/app lifecycle tests | Host APK preflight; real PackageManager install, launch under sandbox, data persist, crash/restart, JIT/AOT | `scripts/phase2/run-apk-preflight-tests.sh` + planned M4/M5 | Preflight **PASS**; PackageManager install/app launch not implemented (blocked) |
| L6 Wayland/input/audio/network tests | xdg_toplevel presentation, frame commit/release, keyboard/pointer injection, brokers | Planned M6 | Not yet implemented |
| L7 Security hardening tests | Negative suite/fuzzing for sandbox, Binder ACL, seccomp, host isolation | Planned M7 | Partial baseline in L2 |
| L8 Reproducibility/provenance tests | Pinned source build, checksum/SBOM, clean rebuild comparison, bundle verifier | Planned M8 | Not yet implemented |

## 2. Milestone 1 unit tests (L1)

Command:

    cargo test --workspace --offline

Formal log: `docs/phase-2/logs/milestone1-unit-tests.log` (16 passed, 0 failed).

Coverage:

- `andlink-sandbox` (5 tests): ID map accepts standard layout; rejects empty/
  zero-count/overflow/overlapping inside or outside ranges; `SessionCommand::Spawn`
  JSON roundtrip; `SessionEvent::Ready` tagged encoding reports Landlock ABI.
- `andlink-runtime` (11 tests):
  - config: relative path resolution, task/restart/session options parse; rejects
    app uid/gid 0, duplicate task id, relative program, `..` program escape,
    unknown field, unsupported version, system task with only uid/gid, invalid
    restart backoff; initial config renders and reloads with system task.
  - bundle: valid contract loads; rejects Android version not 17, schema != 1,
    missing guest-absolute linker64 symlink, missing property_info.
  - idmap: parses username and numeric UID entries, comments/blank lines, numeric
    fallback, zero count/missing/bad number errors; composes default 0->host + 1..65535
    maps; applies overrides and rejects out-of-range/zero id_count.
  - control: stable tagged request encodings (ping/status/shutdown, rejects bad
    command); response omits absent fields and round-trips status report.
- Binary crates currently have no unit tests; their behavior is covered by L2
  and doctor/init checks.

## 2b. APK preflight tests (L1/L5 partial, M4)

Command: `scripts/phase2/run-apk-preflight-tests.sh` (builds workspace offline,
builds the test APK via `scripts/phase2/build-test-apk.sh`, runs preflight
assertions). Formal log: `docs/phase-2/logs/apk-preflight.log` (PASS). Unit log:
`docs/phase-2/logs/unit-tests-apk.log` (20 passed). Assertions:

- test APK `com.example.andlinktest` builds, `apksigner verify` passes with APK
  Signature Scheme v3, `aapt2 dump badging` reports versionCode 1, versionName
  1.0, targetSdk 37, launchable activity `com.example.andlinktest.MainActivity`;
- `andlink apk inspect --json` fields and SHA-256/size match file;
- `andlink apk check --json` returns preflight OK;
- corrupt file rejected (`InvalidZip`); arm64-v8a-only APK rejected
  (`UnsupportedAbi`) while inspect reports its ABI; unsigned APK rejected
  (`UnsignedApk`).

This is host preflight only; it does not install or launch the APK and makes no
PackageManager claim. See `docs/phase-2/apk-installation.md`.

## 2c. Production property service tests (L1/L3 partial, B4)

Unit tests (`cargo test -p andlink-sandbox --offline`, 11 sandbox tests incl. 6
property tests) cover serialized `property_info` trie parsing, `prop_area`
add/update/serial/long values, v1 and v2 socket protocols, per-task ACL and
app-profile denial, property type validation, `ro.*` write-once semantics,
malformed names/control-property rejection, and build.prop seeding/derivation.

Production-runtime probe: `docs/phase-2/experiments/property-probe/run.sh`,
log `docs/phase-2/logs/property-probe.log`. Genuine Android 17 `/system/bin/sh`,
`getprop`, `setprop` through `andlinkd` assert:
- seeded values `ro.property_service.version=2`, `ro.build.version.sdk=37`,
  derived fingerprint/model/abilist and `ro.vendor.api_level`;
- explicit `property_permissions` grant allows add/update and read-back;
- missing grant and app-profile task are denied (`PROP_ERROR_PERMISSION_DENIED`);
- invalid bool value rejected (`PROP_ERROR_INVALID_VALUE`) leaving old value;
- `ro.*` update rejected (`PROP_ERROR_READ_ONLY_PROPERTY`);
- `ctl.start` rejected (`PROP_ERROR_HANDLE_CONTROL_MESSAGE`).

Bootstrap probe log `docs/phase-2/logs/bootstrap-probe-b4.log` additionally
shows genuine `hwservicemanager` writing `hwservicemanager.disabled=false`
through the property service; both service managers still abort on SELinux
context handling (B2/B3 open). This is not full init/service lifecycle or
SELinux domain enforcement.


## 2d. B2/B3 servicemanager and Binder probe tests (L3 partial)

Commands (build + probe; probe invokes the build script with `--stage`):

    scripts/phase2/build-servicemanager.sh --stage
    scripts/phase2/run-b2-binder-probe.sh 2>&1 | tee docs/phase-2/logs/b2-binder-probe.log

Formal log: `docs/phase-2/logs/b2-binder-probe.log` (`B2_B3_PROBE=PASS`).
Sources: `docs/phase-2/experiments/b2-binder-probe/{binder_probe.h,binder_service.cpp,binder_client.cpp}`.

What the build verifies:
- `git fetch --depth 1` of pinned `android-17.0.0_r2` commits from
  `android.googlesource.com` (40-hex commit checked);
- ordered application of `android/patches/frameworks-native/000{1,2,3}-*.patch`
  with `git apply --check` and exact patched tree hash
  `3a49c5a76a6bf13308b33861fee3c061aaa035c9`;
- generated AIDL headers from pinned AIDL files with dev-only SDK build-tools
  37 aidl; NDK r30 compile; dev payload link (B8 caveat); SHA-256 provenance
  written to `.phase2-work/build-servicemanager/{provenance.txt,SHA256SUMS}`.

What the probe verifies through production `andlinkd` + genuine
`servicemanager` (no LD_PRELOAD):
- service manager becomes context manager, stays alive, sets
  `servicemanager.ready=true` via explicit property ACL and logs
  `SELinux unavailable; using UID-based service manager access policy`;
- real libbinder service/clients: add/list/find of `andlink.test.Echo` and
  `andlink.test.Die`; transactions return correct result and kernel-attested
  caller UID/PID for UIDs 0, 1000, 10000; server identity UID 1000;
- FD passing through Binder (memfd content echoed with caller UID);
- death recipient notified when service task exits (~3 s);
- concurrency: 8 threads x 25 iterations = 200 interleaved transactions and
  service-manager lookups, zero failures;
- authorization negative tests: app UID 10000/10001 `listServices` and
  `addService` rejected with `EX_SECURITY`, forged service absent, app
  lookup/transaction allowed;
- all probe tasks exit 0 (long-lived servicemanager/service tasks shut down
  cleanly by daemon).

Not covered / dev-only limitations:
- genuine `hwservicemanager`/HIDL on `/dev/hwbinder` not tested yet;
- SELinux labels/domains absent; UID fallback is coarse and not SELinux
  equivalent; no per-service/per-caller policy yet (B11);
- binaries link against dev payload `/system/lib64` with SDK aidl/NDK and
  unpublished local fork (B8);
- no init style ordering: clients poll/wait for service manager readiness.

## 2e. B2/B3 hwservicemanager and HIDL probe tests (L3 partial)

Commands (build + probe; probe invokes build script with `--stage`):

    scripts/phase2/build-hwservicemanager.sh --stage
    scripts/phase2/run-b3-hwservicemanager-probe.sh 2>&1 | tee docs/phase-2/logs/b3-hwservicemanager-probe.log

Formal log: `docs/phase-2/logs/b3-hwservicemanager-probe.log`
(`B3_HWSERVICEMANAGER_PROBE=PASS`); build log:
`docs/phase-2/logs/hwservicemanager-build.log`.
Source: `docs/phase-2/experiments/b3-hwservicemanager-probe/{hidl_probe.cpp,interface/1.0/IEcho.hal}`.

What the build verifies:
- shallow fetch of pinned `android-17.0.0_r2` commits (40-hex verified) for
  `system/hwservicemanager` and pinned helper sources listed in
  `android/upstream.lock.toml`;
- `git apply --check` and exact patched tree hash
  `e856b63d79ab9980c9fb5045e8ae72664e8277b9`, patch/diff SHA-256
  `f91d8f0d19c318a78d95e179ae3fa07e3dbddbc875ac3fcf8b1b483d819470ba`;
- host `hidl-gen` built from pinned `system/tools/hidl` (dev-only host
  toolchain), HIDL headers for `android.hidl.{base,manager,token}` and
  `andlink.test@1.0::IEcho` generated, NDK r30 compile, dev payload link
  (B8 caveat), SHA-256 provenance in
  `.phase2-work/build-hwservicemanager/{provenance.txt,SHA256SUMS}`.

What the probe verifies through production `andlinkd` + genuine patched
`hwservicemanager` (no LD_PRELOAD):
- genuine hwservicemanager starts, writes `hwservicemanager.disabled=false`
  and `hwservicemanager.ready=true` via explicit property ACLs, logs the
  non-SELinux UID policy fallback and stays alive;
- HIDL manager `manager@1.2/defaultServiceManager1_2` resolves; custom
  `andlink.test@1.0::IEcho/default` registers, is discoverable/found/listed;
  VINTF `getTransport` returns `HWBINDER`;
- PING/echo/FD-passing HIDL transactions with kernel-attested caller UID/PID
  attribution; preexisting and new service notifications plus unregister;
  `ITokenManager` create/get/unregister; death notification (~3 s); 8
  threads x 25 = 200 concurrent transactions with zero failures;
- non-system UID 10000/10001 tasks (system profile, so `/dev/hwbinder` is
  reachable) are denied HIDL `add`/`list` while lookup/transactions are
  allowed and a forged app service is not registered;
- app-profile task (uid 10000) cannot open `/dev/hwbinder` (Landlock denial).

Not covered / dev-only limitations:
- SELinux labels/domains absent; UID fallback is coarse and not SELinux
  equivalent; no per-service/per-caller policy yet (B11);
- Binder secctx-requesting nodes/services remain unsupported on this kernel's
  Rust Binder;
- binaries link against dev payload `/system/lib64`, use SDK NDK r30 and a
  host-built `hidl-gen` with unpublished local fork (B8);
- no init-style service ordering: tasks wait for hwservicemanager/readiness
  via probe behavior/properties.

## 2f. B1 SwiftShader ICD build verification (L3 partial)

Commands:

    scripts/phase2/build-swiftshader.sh --stage
    { scripts/phase2/build-swiftshader.sh --stage; echo EXIT=$?; } > docs/phase-2/logs/swiftshader-build.log 2>&1

Formal log: `docs/phase-2/logs/swiftshader-build.log`.
Patch: `android/patches/external-swiftshader/0001-cmake-android-bionic-build.patch`.
Script: `scripts/phase2/build-swiftshader.sh`.

What the build verifies:
- shallow fetch of locked `android-17.0.0_r2` source commit
  `f9352b434124feae657abb9bd59ff81223ece1ef` (tag object `612a16b...`) and
  pinned helper commits (`frameworks/native`, `system/core`,
  `hardware/libhardware`) listed in `android/upstream.lock.toml`;
- `git apply --check` and exact patched tree
  `a0c3de6c386f7f0401b0090354f22cb4b9fdfe20`, patch-series and patched-diff
  SHA-256 `54862dec6ef3d7913e052d55e09bd3669370646e65b741bfdcc6e2a364c58f92`;
- NDK r30 cross-compile of `vulkan.pastel.so`; links payload
  `libnativewindow`/`libsync` for platform-internal symbols;
- output SHA-256
  `297b7c1efb2569e655f8a2cfc1e5f7924faab0044933991a902903a755ebb412`
  reproduced identically by clean runs run3/run4; provenance in
  `.phase2-work/build-swiftshader/{provenance.txt,SHA256SUMS}`;
  staged into overlay system/vendor `lib64/hw/`.

Not covered / dev-only limitations:
- dev-only NDK build against dev payload libs and host cmake/ninja; unpublished
  local patch series (B8);
- the earlier manual artifact's byte difference is documented, not resolved;
- this only verifies ICD packaging/ABI and existing probes; no graphics
  allocator/mapper/composer HAL or SurfaceFlinger/DisplayManager acceptance yet
  (B1).

## 3. Milestone 1 end-to-end acceptance (L2)

### Preconditions

- Linux x86_64 host with unprivileged user namespaces enabled.
- `/etc/subuid` and `/etc/subgid` allocate a range (current verified host:
  user `torchi`, base `100000`, count `65536`), and `newuidmap`/`newgidmap` are
  installed.
- Kernel binderfs support (current host: Rust Binder, protocol 8), seccomp-BPF,
  Landlock (current host ABI 11, expected ABI >= 6 for IOCTL_DEV gating).
- Official Android 17 x86_64 SDK system image payload prepared via
  `experiments/phase1/scripts/prepare-payload.sh` (requires network/SDK tools;
  produces `.phase1-work`, git-ignored) and development bundle view staged via
  `scripts/phase2/stage-dev-bundle.sh`. The stage script creates
  `.phase2-work/bundle` with symlinks to the extracted payload and a manifest
  declaring provenance `official-android-17-sdk-system-image-dev-stage` and
  `source_build = "CE2A.260420.051.A3"`.
- `XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY` pointing to a live Wayland socket
  for the doctor Wayland PASS check; if absent, doctor emits WARN and still
  exits OK, while GUI milestones will require live Wayland.
- `unshare` utility (util-linux) only for test cleanup of subordinate-owned
  app data directories between repeated local runs.

### Commands

    cargo build --workspace --offline
    scripts/phase2/stage-dev-bundle.sh
    scripts/phase2/run-milestone1.sh

Optional clean evidence capture:

    scripts/phase2/run-milestone1.sh 2>&1 | tee /tmp/opencode/m1.log

Formal log: `docs/phase-2/logs/milestone1-acceptance.log` (PASS, script exit 0).

### What the script exercises and asserts

1. **CLI init:** with isolated `XDG_CONFIG_HOME`, `andlink init --bundle`
   writes default version-1 config; second init without `--force` fails; init
   `--force` succeeds.
2. **Doctor:** `andlink doctor` exits 0 and reports `doctor: OK`; log shows
   PASS for user namespace, subordinate IDs, newuidmap/newgidmap, Landlock ABI 11,
   seccomp, binderfs, Wayland socket, bundle contract, runtime paths; WARN for
   X11 display env (not supported) and graphics pending B1.
3. **Run 1 - session + persistence write + lock + shutdown:**
   - Start `andlinkd` with a task `persist-write` (profile app uid/gid
     10000/10000) running genuine `/system/bin/sh -c` to write
     `m1-persistence-token` to `/data/user/10000/persist.txt`.
   - Poll `andlink status` until task state is `exited`; assert task output in
     `logs/session.log`.
   - Start second `andlinkd` with same config: must exit non-zero and report
     `another andlinkd instance holds` lock conflict.
   - Assert host file content and host owner equals `subuid_base + 10000 - 1`
     (`109999` on verified host); this checks session-userns chown mapping.
   - `andlink shutdown` -> daemon exits 0; `state.json` contains
     `clean_shutdown: true`; socket and pid files removed.
4. **Run 2 - persistence read, isolation negative tests, binderfs, tmpfs, restart:**
   - Host creates world-readable `/data/landlock-probe.txt` (mode 0644) to test
     Landlock separately from DAC.
   - Start daemon with fresh session rootfs and tasks:
     - `persist-check` (uid 10000): `cat /data/user/10000/persist.txt` must
       print token written in run 1.
     - `cross-uid` (uid 10001): tries to read app 10000's file; must fail
       permission check and print `CROSS_UID_DENIED`, exiting 0; script fails if
       `CROSS_UID_READ_SUCCEEDED` appears.
     - `landlock-probe` (uid 10000): tries `cat /data/landlock-probe.txt`; file is
       world-readable and reachable via `/data` bind mount, so denial proves
       Landlock restricts access outside app data; must print
       `LANDLOCK_DENIED`.
     - `binder-check` (uid 10000): `ls -l /dev/binder /dev/binderfs/binder`;
       output must contain `/dev/binderfs/binder`. (Presence only in M1; no
       Binder service/ioctl transaction test yet.)
     - `tmpfs-check` (uid 10000): writes/reads `/tmp/m1-tmpfile`, proving
       writable per-app tmpfs.
     - `restart-probe` (uid 10002, `restart = "on_failure"`, backoff 100 ms):
       exits 3; status must show restarts >= 1 in running/restarting/starting state.
   - Assert app 10001 data directory host owner equals `subuid_base + 10001 - 1`.
   - `andlink shutdown` -> clean exit 0; state `clean_shutdown: true`; control
     socket removed; copy logs to `run1-session.log`/`run2-session.log`.
5. **PASS line** printed only after all assertions and clean shutdown.

### Work directory and cleanup

- Output/evidence: `.phase2-work/m1-e2e/` (config.toml, daemon1.out, daemon2.out,
  run1-session.log, run2-session.log, state/state.json, data/user/{10000,10001}).
  Git-ignored; does not ship.
- Persistent app data is owned by subordinate host UIDs, so plain host `rm -rf`
  may fail on files created by apps. The script's `clean_workdir` helper runs an
  `unshare` user namespace with the same `0->host(1) + 1->subuid/subgid(65535)`
  mapping only to `chown -R 0:0` the test directory back to the invoking user
  before removal. This is a test-harness cleanup tool, not part of production
  runtime.

### Explicitly untested in L2

- System profile behavior beyond config validation; session user namespace
  supervisor robustness under crash/signal stress (normal graceful shutdown and
  lock path tested; forced kill timeout path not exercised).
- Seccomp denial behavior (filter installation is required for app tasks, but no
  test yet asserts a denied syscall result); Binder open/ioctl/transaction;
  concurrency/multi-session stress; GPU/DRM; network; audio; Wayland UI.
- ARTs/zygote/system services, SurfaceFlinger, APK install/launch, Wayland window
  presentation. Those belong to L3-L6 and M2-M6, gated by B1-B5/B7-B10/B13.

## 4. Future milestone acceptance tests

The following are required before claiming Phase 2 complete (not merely planned
test names; each must produce reproducible logs/evidence):

- **M2 (L3):** production daemon starts genuine AOSP servicemanager/hwservicemanager,
  property service, installd, apexd, zygote and minimal system_server tasks; assert
  service registration/discovery/transactions, property ACL negative tests,
  zygote readiness, no experiment shim libraries in process maps/LD_PRELOAD;
  system_server does not crash from watchdog/HAL gaps before M3.
- **M3 (L4):** SurfaceFlinger registers `SurfaceFlingerAIDL` and stays alive;
  DisplayManagerService completes; system_server boot proceeds; virtual display
  test frames match expected pixels/checksum; no EGLConfig/minigbm errors; stress
  start/stop cycles.
- **M4 (L5):** APK preflight accepts valid x86_64 test APK, rejects ARM-only and
  corrupt APKs; install/reinstall/uninstall via PackageManager/installd; state and
  data persist across restart; ownership/UID mapping verified.
- **M5 (L5):** genuine test app (original Java/Kotlin compiled to DEX plus JNI
  x86_64 native lib) launches via ActivityManager/zygote under app sandbox;
  persistent data; cross-app denied; crash/restart; no host glibc deps in Android
  process; JIT/AOT/boot image consistency verified when pinned build exists.
- **M6 (L6):** real app window appears as native Wayland xdg_toplevel on live
  KWin (and automated headless compositor in CI); frame commit/release flow;
  keyboard/pointer focus and mapping; screenshot evidence; verify no X11 or
  Wayland client linking in Android domain processes.
- **M7 (L7):** negative security suite: host filesystem/home, Wayland socket,
  binder-control, namespaces/mounts, bpf/ptrace/keyctl, privilege changes,
  cross-app data, Binder ACL/UID checks, GPU/network policy; seccomp allowlist
  tests; control protocol fuzz/invalid input; no shims audit; residual risks
  reviewed and documented.
- **M8 (L8):** pinned-source remote build produces bundle + checksums/SBOM/source
  notices; clean rebuild matches; bundle verifier rejects unpinned revisions,
  checksum mismatch, disallowed components (X11, ARM, prohibited licenses) and
  experiment shims; host acceptance M1-M6 passes against pinned-source bundle
  instead of prebuilt payload; packaging install/update test.

## 5. CI and environment matrix (planned)

- Host runtime CI job: offline Cargo cache or locked fetch, `cargo test --workspace`,
  e2e M1 script on a runner with `userns`/`subuid`/`subgid`, `newuidmap`/`newgidmap`,
  binderfs, seccomp and Landlock. Skip/flag UI tests only where a live Wayland
  compositor is unavailable; security/lifecycle tests must not silently skip.
- Remote build job (build server): pinned toolchain image digest, source lock +
  patches, build minimal closure, stage bundle, SBOM/checksum/provenance, cache
  publish, reproducible rebuild verification.
- Graphics matrix (M3+): at least software renderer (llvmpipe/SwiftShader), one
  Intel/AMD GPU if available, and current NVIDIA DRM host; document results in
  blockers/testing.
- Wayland test harness: headless/surfaceless Wayland compositor for automated
  window tests plus a live KWin session for manual/formal screenshot evidence.
- No test may substitute permissive shims or fake Android components to pass;
  tests must fail if Phase 1 harness/shim libraries appear in production process
  maps or bundle artifacts.

## 6. Current verification verdict

- **Milestone 1 host runtime foundation: PASS** on the local host (27 unit
  tests currently; original 16 in the M1 log, e2e acceptance script, logs
  referenced above).
- **B4 production property service component: PASS** with genuine
  getprop/setprop and hwservicemanager write; full init/service lifecycle,
  APEX readiness and SELinux domain semantics remain open.
- **B2/B3 genuine servicemanager + hwservicemanager components: PASS** with
  real libbinder and libhidlbase/libhwbinder probes (registration/discovery/
  transactions/FD/UID-PID attribution/death/service notifications/concurrency/
  UID denial/app device denial) through production `andlinkd`; SELinux
  domains, secctx-requesting Binder services and finer per-service Binder/HIDL
  ACLs remain open, so B2/B3 are PARTIAL.
- **B1 SwiftShader ICD packaging: PASS (dev-only build/probe partial)** with
  reproducible pinned-source `vulkan.pastel.so` (identical clean runs);
  framework `libvulkan` selection and direct ICD creation pass. B1 remains
  OPEN: with real service managers ANGLE aborts on emulator mapper's absent
  `/dev/goldfish_address_space`; no host allocator/mapper/composer HAL,
  SurfaceFlinger/DisplayManager, frames or pixel validation.
- **Phase 2 complete / Android apps run as native Wayland windows: NOT YET.**
  Blockers B1-B5, B7-B13 remain open/partial as documented in
  [blockers.md](blockers.md); M2-M8 are not implemented.
