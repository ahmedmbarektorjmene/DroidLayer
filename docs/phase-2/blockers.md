# Phase 2 blockers and production adaptations

Date: 2026-12-16. Status after Milestone 1 (host runtime foundation). No
blocker is closed by faking Android services or adding permissive bypasses.
B1 remains the critical technical blocker for framework boot and app windows.

## Summary table

| ID | Blocker | Severity | Phase 2 status | Milestone |
|---|---|---|---|---|
| **B1** | Host-compatible graphics stack for SurfaceFlinger/DisplayManager | **Critical** | **OPEN**; production probes reproduce EGL/ANGLE failure; no Bionic software Vulkan/GLES+allocator/composer yet | M3 (critical path) |
| **B2** | No host SELinux; AOSP property/service secctx absent | High | **OPEN**; no shim in production crates; production model not implemented | M2/M7 |
| **B3** | Rust kernel Binder lacks LSM secctx; AOSP aspect path | High | **OPEN**; binderfs/devices implemented, no secctx adaptation | M2/M7 |
| **B4** | Real init/property service not in production | High | **PARTIAL**; production property service implemented and verified with genuine getprop/setprop and hwservicemanager write; init/service lifecycle and APEX readiness remain | M2 |
| **B5** | cgroup v2/task_profiles BPF/PSI absence; libprocessgroup | High | **OPEN**; no processgroup shim used; no cgroup integration | M5/M7 |
| **B6** | Persistent Android `/data` across mapped UIDs | High | **MITIGATED/CLOSED for M1 session model**; validated persistence + ownership + isolation; lifecycle/quotas open | M1 done; follow-ups M4/M7 |
| **B7** | Missing vendor HALs/VINTF and watchdog HIDL crash | Medium-High | **OPEN**; not addressed in M1 | M2 |
| **B8** | Prebuilt payload vs pinned-source build | Medium (provenance) | **OPEN**; source lock + build pin skeleton added; no build server/artifacts | M8 (parallel) |
| **B9** | Boot image/ART GC mismatch | Medium | **OPEN**; M1 does not run ART | M8/M5 |
| **B10** | APEX activation/staging | Medium | **OPEN**; bundle apex mount only, no apexd activation | M2 |
| **B11** | Sandbox hardening gaps | Medium | **PARTIAL**; M1 baseline sandbox implemented; denylist/`/proc`/Binder ACL/threat model open | M7 (with M1 baseline) |
| **B12** | Host prerequisites and variance | Medium | **PARTIAL**; `andlink doctor` implemented; broader matrix pending | continuous |
| **B13** | End-to-end app install/launch/display/audio/network unproven | Acceptance | **OPEN / NOT TESTED**; M1 only runs Android shell/toybox tasks | M4-M6 |

## Details and production policy

### B1 - Host-compatible graphics stack for SurfaceFlinger/DisplayManager (CRITICAL, OPEN)

- **Evidence:** Phase 1 Experiment D logs: minigbm "Failed to initialize
  driver"; SurfaceFlinger "no suitable EGLConfig found, giving up" (SIGABRT);
  DisplayManagerService blocks on `SurfaceFlingerAIDL`; system_server watchdog
  then fails; PackageManager/ActivityManager boot not reached. The SDK system
  image ships emulator/ranchu graphics userspace expecting goldfish devices,
  while the host has NVIDIA DRM + KWin Wayland.
- **Production policy:** Do not fake SurfaceFlinger/DisplayManager/HWC or
  bypass the graphics path; do not claim framework boot until genuine SurfaceFlinger
  and DisplayManagerService initialize in the production runtime.
- **Phase 2 probes (2026-12-16):** Bionic x86_64 EGL probe through production
  `andlinkd` shows default EGL initializes but `eglChooseConfig` returns 0;
  direct genuine ANGLE fails `eglInitialize` with Vulkan error -3 because only
  goldfish/gfxstream `vulkan.ranchu.so` is shipped. Reproducible scripts/logs:
  `docs/phase-2/experiments/b1-egl-probe/`, `docs/phase-2/logs/b1-{egl,angle}-probe.log`,
  `docs/phase-2/graphics.md`.
- **Phase 2 SwiftShader results (2026-12-16):** locally built Bionic x86_64
  SwiftShader ICD from pinned AOSP `external/swiftshader` commit
  `612a16bff02042e51d6bb154dfd4107d43ed876f` with NDK r30. Direct ICD probe
  succeeds (instance/device/queue). With production property service
  `[session] boot_properties` setting `ro.hardware.vulkan=pastel`, genuine
  framework `libvulkan.so` enumerates `SwiftShader Device (Subzero)`. Direct
  ANGLE `eglInitialize` now blocks in `android::waitForAllocator()` ->
  `AServiceManager_isDeclared()` waiting for the graphics allocator service
  through the service manager (host gdb backtrace). Logs:
  `docs/phase-2/logs/b1-{vulkan-probe-swiftshader,swiftshader-icd-probe,angle-swiftshader-wait-allocator}.log`.
  B1 remains OPEN: no servicemanager/Binder (B2/B3), no allocator HAL (B7), no
  SurfaceFlinger/DisplayManager/frame/pixel validation, SwiftShader build not
  yet packaged under pinned patches/scripts (B8).
- **Next step (M3):** complete B2/B3 genuine Binder service manager path and
  real graphics allocator/composer HAL closure; then run genuine SurfaceFlinger
  through the production runtime. Exit criteria: SurfaceFlinger registers AIDL
  service and stays alive; DisplayManagerService/system_server get past the
  previous block; frames can be produced into a virtual display buffer and
  pixel-validated; no experiment shims.

### B2 - No host SELinux / missing AOSP security contexts (High, OPEN)

- **Evidence:** Phase 1 D/C: host has no SELinux; `fsetxattr` failed with
  EPERM; experiment used permissive libselinux shim and staged property area.
- **M1 status:** No production crate uses `selinux_shim` or any permissive
  SELinux preload. The session sandbox relies on userns, mount isolation,
  Landlock, UID separation and seccomp. AOSP services relying on SELinux calls
  are not booted yet.
- **Phase 2 update (2026-12-16):** the production property service now
  enforces a separate default-deny property-write ACL model per task (see B4),
  and genuine `hwservicemanager` successfully writes
  `hwservicemanager.disabled=false`. However both genuine `servicemanager`
  and `hwservicemanager` still abort in their SELinux/context-manager paths
  (`Failed to acquire hwservicemanager context`; servicemanager SIGABRT) with
  no SELinux filesystem present. Logs: `docs/phase-2/logs/bootstrap-probe-b4.log`,
  `docs/phase-2/logs/property-probe.log`.
- **Next step:** define and test the production non-SELinux security model:
  property service ACLs (implemented), service registration/caller allowlists,
  Binder UID/PID attribution, reduced system-task privileges. Any AOSP
  adaptation must be a small pinned-source patch, not a permissive shim;
  negative tests must show policy enforcement. Document residual divergence
  from Android SELinux.

### B3 - Rust kernel Binder lacks LSM security-context path (High, OPEN)

- **Evidence:** Phase 1 C/D required `libandlink-binder-nosecctx.so` interposing
  `BINDER_SET_CONTEXT_MGR_EXT` -> `BINDER_SET_CONTEXT_MGR` and no-op
  `setRequestingSid` / stack-pointer handling for unmodified servicemanager,
  hwservicemanager and services on host Rust Binder (no LSM secctx).
- **M1 status:** Session binderfs is mounted in the userns and genuine
  `binder`/`hwbinder`/`vndbinder` nodes are created via `BINDER_CTL_ADD`
  and visible to app tasks. No Binder service registration/transaction test has
  been run through `andlinkd` yet, and no secctx shim is linked.
- **Next step:** investigate current kernel Rust Binder LSM/secctx support and
  choose the smallest legitimate production route: (a) use upstream-supported
  secctx features if host kernel allows for our namespace, or (b) an explicit,
  minimal, pinned AOSP `libbinder`/`libhidlbase` adaptation for absence of
  LSM contexts with documented semantics. Verify registration, discovery,
  transactions, FD passing, UID/PID attribution, death notification and negative
  ACL tests through genuine service manager; no `LD_PRELOAD` production shim.

### B4 - Real init/property service (High, PARTIAL)

- **Evidence:** Phase 1 D used a minimal experimental framework harness and
  minimal `PROP_MSG_SETPROP2` property service, not full AOSP init/rc/ueventd/vold.
- **M1 status:** Sandbox stages the bundle `property_info` file at
  `/dev/__properties__/property_info`; there was no property service daemon or
  init.rc/service lifecycle yet.
- **Baseline Phase 2 probe:** genuine `servicemanager` and `hwservicemanager`
  started as system tasks via `andlinkd` (no shims) both aborted immediately
  with SIGABRT; servicemanager logged old property protocol because
  `ro.property_service.version` was unset and hwservicemanager failed to set
  `hwservicemanager.disabled`. Log: `docs/phase-2/logs/bootstrap-probe.log`.
- **Implemented (component, 2026-12-16):** `crates/andlink-sandbox/src/property.rs`
  starts a production property service in the session supervisor before tasks:
  parses the bundle serialized `property_info` trie, initializes all Bionic
  `prop_area` files and `properties_serial`, seeds partition `build.prop` files
  with AOSP ordering/derivations and `ro.property_service.version=2`, serves
  `PROP_MSG_SETPROP2` and v1 socket requests with name/value/type validation,
  `ro.*` write-once semantics, dirty-backup/serial/futex notifications, and
  explicit default-deny per-task property ACLs (`property_permissions`; app
  tasks always denied) with `SO_PEERCRED` PID/descendant attribution. Control
  properties (`ctl.*`, `sys.powerctl`, `selinux.restorecon_recursive`) are
  rejected until real control actions exist.
- **Verification:** `cargo test -p andlink-sandbox --offline` property tests;
  genuine `/system/bin/sh`, `getprop`, `setprop` through production `andlinkd`
  in `docs/phase-2/experiments/property-probe/run.sh` -> log
  `docs/phase-2/logs/property-probe.log` (seeded props, allowed write/update,
  default-deny ACL, app-profile denial, invalid bool type, `ro.*` read-only,
  control rejection, descendant PID attribution). Re-run bootstrap probe with
  explicit ACLs -> log `docs/phase-2/logs/bootstrap-probe-b4.log`: genuine
  hwservicemanager sets `hwservicemanager.disabled=false` through the property
  service and servicemanager no longer uses the old protocol, but both still
  abort on SELinux context handling (B2/B3).
- **Remaining:** no AOSP `init` rc/service ordering/lifecycle/restart actions,
  no `ctl.*` service control or `property_service_for_system`, no full
  readiness state machine, and no APEX activation/readiness (B10). Also no
  SELinux domain enforcement (documented non-SELinux ACL divergence).
- **Next step:** add production service ordering/lifecycle/readiness and APEX
  activation semantics without fake control actions or permissive shims; then
  complete B2/B3 to get genuine servicemanager/hwservicemanager staying alive.

### B5 - Cgroups/task_profiles/BPF/PSI and libprocessgroup (High, OPEN)

- **Evidence:** Phase 1 D lacked writable Android cgroup v2 layout and
  `/etc/cgroups.json`/`task_profiles.json`; `/proc/pressure` writes failed;
  `framework_shim.c` no-op'd libprocessgroup symbols.
- **M1 status:** No libprocessgroup shim is present. Host daemon uses ordinary
  process groups for session/task management (session helper starts in its own
  process group; descendants share it for forced cleanup). No Android task
  profiles, OOM adj, priority or PSI integration yet.
- **Next step:** design delegated per-session cgroup v2 subtree (or document a
  tested non-cgroup fallback for process groups/priority/OOM adj) and implement
  real support or the minimal AOSP adaptation needed by system_server/zygote;
  validate lifecycle, memory pressure behavior and cleanup without no-op shims.

### B6 - Persistent multi-UID Android /data (M1 session model validated)

- **Phase 1 issue:** host ext4 bind `/data` with multi-UID userns caused
  cross-UID permission failures; Experiment D used fresh tmpfs `/data`.
- **M1 implementation and evidence:** session binds host `data_dir` to guest
  `/data` inside the session userns. Supervisor (root in session userns) creates
  `/data/user/<uid>` and chowns it to the app's inside uid/gid, which maps to
  host subordinate IDs (`subuid_base + uid - 1`). M1 e2e test verified:
  - app uid 10000 writes `/data/user/10000/persist.txt` in run 1, host file
    owner is `109999` (host subuid base 100000 + 9999), content survives full
    daemon/session restart in run 2;
  - app uid 10001 cannot read app 10000's file;
  - Landlock additionally denies a world-readable file under `/data` outside
    the app's allowed data path;
  - no idmapped mounts needed for this session model.
- **Remaining open items:** app uninstall/reset/wipe lifecycle (requires
  mapped-root helper; plain host rm cannot remove subordinate-owned files),
  shared storage/user storage, multi-user/Android user IDs, quotas/accounting,
  file mode/SELinux label semantics, stale scratch cleanup on abrupt helper
  death. Tracked into M4/M7.
- **Status:** closed as a Milestone 1 blocker for the session persistence model;
  follow-up storage lifecycle work remains.

### B7 - Missing HALs/VINTF/watchdog HIDL crash (Medium-High, OPEN)

- **Evidence:** Phase 1 D lacked `/vendor/etc/public.libraries.txt`, power/power.stats
  HAL warnings, hwservicemanager/HIDL availability issues, watchdog
  `NoSuchElementException` crash.
- **M1 status:** not addressed; system services not booted.
- **Next step:** curate minimal required AOSP/HAL/VINTF closure; provide genuine
  minimal HALs where required or explicitly disable features; verify
  hwservicemanager/watchdog behavior under M2.

### B8 - Prebuilt payload vs pinned-source build (Medium/provenance, OPEN)

- **Evidence/status:** host cannot build full AOSP/Soong. Milestone 1 verified
  against official Android 17 SDK system image payload (build
  `CE2A.260420.051.A3`, revision 6, x86_64; archive SHA-1 recorded), while
  Phase 0/1 source contracts reference pinned tag `android-17.0.0_r2` / manifest
  commit `4d72de2fe043005a7b716283d562c4211bd9f02c`.
- **M1 additions:** `android/upstream.lock.toml` records source baseline and
  dev payload provenance; `build/toolchains.toml` records local verified Rust
  1.99.0 and SDK/NDK pins; `build/README.md` defines remote build server/cache/
  provenance contract; bundle manifest includes `provenance` and `source_tag`.
- **Next step (M8):** provision remote AOSP build server/CI, pinned source
  checkout + minimal closure, pinned toolchain image, runtime bundle staging
  with SBOM/checksums/source notices, cache and reproducibility verification.
  Release runtime bundles must not use the dev stage script.

### B9 - Boot image/ART GC mismatch (Medium, OPEN)

- **Evidence:** Phase 1 B required `-Xgc:CMC` with prebuilt boot image; Phase 1 D
  zygote logged `ValidateOatFile found read barrier state mismatch`.
- **M1 status:** no ART/zygote execution in M1; untouched.
- **Next step:** when pinned build exists (B8), generate matching boot image with
  pinned GC/read-barrier config; verify dex2oat AOT/JIT, zygote and app startup
  without experiment-only GC flags.

### B10 - APEX activation/staging (Medium, OPEN)

- **Evidence:** Phase 1 D extracted APEXes into `/apex`; apexd registered
  `apexservice` with readiness properties and warnings on untrusted data/
  OverlayConfig.
- **M1 status:** bundle `apex` is bind-mounted read-only at guest `/apex`; no
  apexd or APEX activation.
- **Next step:** define production extracted/activated APEX model without loop
  mounts in a containerless namespace (or pinned supported mechanism), validate
  apexd/ART/service interactions and metadata/SBOM per APEX.

### B11 - Sandbox hardening gaps (Medium, PARTIAL in M1)

- **M1 implemented:** distinct subordinate UIDs/GIDs per app (non-root app
  required), private per-app mount ns, fresh per-app `/tmp` tmpfs, session
  rootfs with allowlisted devices/no host root, `PR_SET_NO_NEW_PRIVS`, Landlock
  ruleset with ABI-gated device ioctl, checked `setgroups`/`setresgid`/`setresuid`,
  empty capability sets (checked capset), dumpable 0, baseline seccomp denylist
  (non-x86_64 ABI kill + 26 denied syscalls returning EPERM).
- **M1 evidence:** e2e proves cross-UID read denial, Landlock denial of a
  world-readable file in `/data` outside app data, and per-app tmpfs; unit tests
  reject app uid/gid 0 and invalid configs.
- **Open gaps:**
  - seccomp remains a denylist (final allowlist and negative syscall tests
    pending; seccomp not directly exercised by e2e yet);
  - `/proc` is allowed read-only within the session PID namespace (broad within
    session; hide/limit per-process proc access);
  - system profile tasks run unconfined within session view (no Landlock/seccomp/
    restricted UID yet); system services need tighter tailored policy;
  - no Binder ACL/UID allowlist enforcement yet (depends B2/B3);
  - data dirs created mode 0755 with files app-determined; cross-app isolation
    relies on Landlock currently, defense-in-depth ownership/mode policy pending;
  - no GPU/DRM device exposure policy (not added yet), no network namespace/
    proxy isolation, no rlimits, no core-dump policy beyond dumpable 0;
  - Landlock dependency: host without Landlock fails app launch rather than
    running unrestricted (good), but fallback posture and ABI matrix need tests;
  - userns supervisor holds root-in-userns; threat model for compromised app/
    supervisor and host same-UID data access needs documentation/tests;
  - stale `rootfs-*` scratch cleanup after abrupt helper SIGKILL and data reset
    helper lifecycle pending.
- **Next step (M7):** threat model, seccomp allowlist, Binder ACL, system task
  confinement, negative test suite/fuzzing, resource limits, storage mode policy.

### B12 - Host prerequisites and GPU/driver variance (Medium, PARTIAL)

- **M1 implemented:** `andlink doctor` checks unprivileged userns creation,
  `/etc/subuid`/`subgid` parsing and ranges, `newuidmap`/`newgidmap` presence,
  Landlock ABI (WARN < 6), seccomp actions, binderfs availability, Wayland socket
  presence (WARN if absent), X11 warning, bundle contract, runtime paths and
  graphics warning. Verified output in M1 log.
- **Open:** tested only on current CachyOS kernel 7.3.8 host with KWin Wayland
  and NVIDIA DRM; need documented matrix across AMD/Intel/NVIDIA/software
  renderer, kernel config requirements (Rust/C Binder, binderfs, userns,
  Landlock, seccomp), X11-free CI/headless Wayland, and doctor exit semantics
  for optional GUI components.

### B13 - End-to-end app install/launch/display/audio/network (NOT TESTED)

- **M1 status:** only genuine Android shell/toybox tasks were run through the
  production runtime. No APK install, ActivityManager launch, SurfaceFlinger
  virtual display, Wayland window, input event, audio or network flow has been
  verified in Phase 2 production.
- **Next step:** after B1/M3 and M2 bootstrap, execute M4-M6 end-to-end with a
  genuine x86_64 test APK (original Java/Kotlin + JNI) rendered on a virtual
  display and presented as native Wayland xdg_toplevel with input, then audio/
  network brokers and negative security tests. Do not claim "Android apps run"
  until this passes and logs/evidence are committed.

## Experiment-only shims excluded from production

| Phase 1 shim/artifact | Production status |
|---|---|
| `experiments/phase1/binder/selinux_shim.c` (permissive libselinux) | Excluded; B2 open |
| `experiments/phase1/binder/binder_nosecctx_shim.c` (libandlink-binder-nosecctx) | Excluded; B3 open |
| `experiments/phase1/binder/framework_shim.c` (libprocessgroup no-op) | Excluded; B5 open |
| `experiments/phase1/guest/framework-harness` (minimal init/property substitute) | Excluded; replaced by production property service, B4 init lifecycle still partial |
| Phase 1 `prop-exec` process-wide property helper / `LD_PRELOAD` wrappers | Excluded; no production reference |
| Prepared prebuilt SDK payload under `.phase1-work` | Used only via dev stage script for M1 verification; not a release artifact; B8 open |

Production code audit: no `crates/` source includes, links, or sets
`LD_PRELOAD` for these shims; `.gitignore` excludes Phase 1/2 work dirs.
