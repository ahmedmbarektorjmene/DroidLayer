# Android session bootstrap status (B2/B3/B4/B5/B7/B10)

Date: 2026-12-17. **Framework services are NOT yet fully bootstrapped through
the production runtime.** The production property service component (B4) is
implemented in the Rust session supervisor and verified with genuine Android 17
`getprop`/`setprop` binaries. The genuine AOSP 17 `servicemanager` and `hwservicemanager` components
(B2/B3) are now adapted from pinned source, built locally and verified with real
Binder/HIDL registration, discovery, transactions, FD passing, death and service
notifications, concurrency and UID-policy probes through production
`andlinkd`; full init/service ordering, APEX readiness, finer ACLs and
higher-level framework services remain open.

## Production property service (B4 component implemented)

Implementation: `crates/andlink-sandbox/src/property.rs`, started by the
session supervisor (PID 1) before `SessionEvent::Ready`. It is a production
replacement for Android `init`'s single-writer property service, not the
Phase 1 permissive property shim.

Implemented behavior:
- Parses the pinned serialized `property_info` trie from the bundle
  (`/dev/__properties__/property_info`): contexts, types, trie children,
  prefixes, and exact matches.
- Creates the Bionic shared-memory layout: one 128 KiB `prop_area` per
  `property_info` context plus `properties_serial`, with Bionic magic/version,
  root trie node, dirty backup area, `prop_info` records, long `ro.*` values,
  and `0444` file permissions.
- Seeds boot properties before tasks start from the partition build prop files
  in AOSP order (`/system/build.prop`, `/system_ext/etc/build.prop`,
  `/system_dlkm/etc/build.prop`, `/vendor/default.prop`,
  `/vendor/build.prop`, `/vendor_dlkm/etc/build.prop`,
  `/odm_dlkm/etc/build.prop`, `/odm/etc/build.prop`,
  `/product/etc/build.prop`), last file wins, skipping control properties.
  Applies AOSP boot derivations for `ro.product.{brand,device,manufacturer,model,name}`,
  `ro.build.product`, `ro.build.fingerprint`, `ro.product.cpu.abilist*`,
  `ro.vendor.api_level`, and `ro.boot.hardware.cpu.pagesize`, and sets
  `ro.property_service.version=2`.
- Serves `/dev/socket/property_service` (mode `0666`) with the Bionic
  `PROP_MSG_SETPROP2` protocol and the legacy v1 `PROP_MSG_SETPROP` protocol.
  Successful updates set the dirty bit, preserve the old value in the dirty
  backup area, update the `prop_info` serial, increment the global serial area,
  and issue futex wakeups for waiters.
- Validates Android property names, UTF-8/NUL-free values, length limits
  (`< 92` unless `ro.*`), `property_info` type rules (`string`, `bool`,
  `int`, `uint`, `double`, `size`, `enum`), and `ro.*` write-once
  semantics. `ctl.*`, `sys.powerctl`, and
  `selinux.restorecon_recursive` are rejected because control-message
  handling is not implemented yet.
- **Configured boot properties:** optional `[session] boot_properties` table in
  the daemon config supplies trusted boot/early-init property assignments
  (validated names, values, non-control, `property_info` type and conflict
  checks) seeded after build props before tasks start. Used for device graphics
  selection (`ro.hardware.vulkan=pastel`) until the AOSP init rc engine exists.
- **Non-SELinux ACL model:** property writes are default-deny. A system-profile
  task may write only properties matching an explicit
  `property_permissions` pattern (exact name or trailing `*`) in its task
  config. App-profile tasks are always denied and config validation rejects
  `property_permissions` on app tasks. The receiving supervisor maps the
  connection's `SO_PEERCRED` PID to the managed task (walking
  `/proc/<pid>/status` `PPid` so shell/helper descendants inherit the task's
  identity). This is a documented divergence from Android SELinux domain
  enforcement, not a claim of SELinux equivalence.

Residual B4 gaps:
- No genuine AOSP `init` rc parser/service lifecycle, ordering, restart
  actions, `ctl.start/stop/restart`, ueventd, vold, or
  `property_service_for_system` socket.
- No APEX activation/readiness properties (B10) and no service readiness/state
  reporting beyond task start/exit events.
- No SELinux labels/domains; the non-SELinux `servicemanager` and
  `hwservicemanager` paths are implemented (below), but they remain coarse
  UID policies, not SELinux domain enforcement.

## Production bootstrap probes (no shims)

### Baseline before property service (historical)

Script: `docs/phase-2/experiments/bootstrap-probe/run.sh`; log:
`docs/phase-2/logs/bootstrap-probe.log` (pre-property-service baseline).

Genuine Android 17 `servicemanager` and `hwservicemanager` configured as
system tasks through `andlinkd` both aborted with SIGABRT:
- servicemanager logged `Using old property service protocol
  ("ro.property_service.version" is not set)`;
- hwservicemanager logged `Failed to set "hwservicemanager.disabled" to false
  (error 2)` then aborted.

### After production property service

The bootstrap probe now grants explicit ACLs
(`servicemanager.ready` for servicemanager,
`hwservicemanager.*` for hwservicemanager). Log:
`docs/phase-2/logs/bootstrap-probe-b4.log`.

Observed:
- property service starts with 382 contexts and 279 seeded values;
- hwservicemanager's request succeeds:
  `task=hwservicemanager ... set hwservicemanager.disabled=false`
  (context `u:object_r:hwservicemanager_prop:s0`);
- servicemanager no longer logs the old property protocol warning;
- both processes still abort with SIGABRT after property startup:
  hwservicemanager logs `Failed to acquire hwservicemanager context.`, and
  servicemanager aborts inside its SELinux/context-manager path.

This confirms property service integration works for genuine AOSP clients,
while B2/B3 (host SELinux/Binder security context) is the next bootstrap block.

## B2/B3 - genuine servicemanager bootstrap (servicemanager component implemented and verified; general B2/B3 remains PARTIAL)

### Diagnosed root cause

- Kernel/LSM probe (`docs/phase-2/experiments/b2-selinux-probe/`, log
  `docs/phase-2/logs/b2-selinux-probe.log`): genuine Android 17 `libselinux`
  in a Bionic process reports `is_selinux_enabled() -> 0`,
  `selinux_status_open(1) -> -1 errno=2`, `getcon/getpidcon -> -1 errno=22`
  and `security_getenforce() -> -1 errno=2`. Host has no SELinux LSM/labels.
- Host Rust Binder (`CONFIG_ANDROID_BINDER_IPC_RUST`) has no active LSM
  security-context provider. A context-manager node or Binder node created with
  `FLAT_BINDER_FLAG_TXN_SECURITY_CTX` (`BINDER_SET_CONTEXT_MGR_EXT` /
  `ProcessState::becomeContextManager()` / `setRequestingSid(true)`) makes
  transactions fail with `BR_FAILED_REPLY` (userspace `transact` returns
  `FAILED_TRANSACTION` / AIDL `Status::EX_TRANSACTION_FAILED`). This was
  diagnosed by transaction probes and matches the Phase 1 note in
  `experiments/phase1/binder/binder_nosecctx_shim.c`; no preload shim is used.

### Minimal pinned-source fork: `frameworks/native`

Lock: `android/upstream.lock.toml` (`upstream_commit`
`593e3052380a5890d9c5fcefcda1e7275f6a2c01`, tag `android-17.0.0_r2`).
Ordered patches under `android/patches/frameworks-native/`:

1. `0001-guard-optional-perfetto-and-vintf.patch` — compile-time guards
   (`ANDLINK_NO_PERFETTO`, `ANDLINK_NO_VINTF_AIDL_ACCESSOR`) so the component
   can build against the dev payload's libraries which lack perfetto pzc
   headers and the newer `VintfObject::GetAidlAccessorName` API. These macros
   are not set on a pinned-source AOSP/Soong build; upstream behavior is
   unchanged there.
2. `0002-uid-access-policy-without-selinux.patch` — only when
   `is_selinux_enabled() == 0`, the genuine servicemanager uses an explicit
   Binder-attested UID policy instead of SELinux service labels:
   caller identity comes from the kernel binder driver
   (`IPCThreadState::getCallingUid()` / `sender_euid`), service registration
   (`add`) and enumeration (`list`) are restricted to session system UIDs
   `0` and `AID_SYSTEM` (1000), while lookup (`find`) is allowed for all
   UIDs so apps can resolve framework services. Denials are logged and return
   `EX_SECURITY`. The SELinux path is retained unchanged when SELinux is
   available; `~Access` avoids `freecon(nullptr)`.
3. `0003-legacy-context-manager-without-selinux.patch` — only when SELinux is
   unavailable, skip `setRequestingSid(true)` and become the Binder context
   manager using the legacy `BINDER_SET_CONTEXT_MGR` ioctl on the fd from
   `IPCThreadState::setupPolling` (avoiding the security-context-requesting
   node flag that Rust Binder cannot serve). `BinderCallback::setupTo` accepts
   that already-polling fd. Logging falls back to `StderrLogger` when
   `/dev/kmsg` is not writable so diagnostics are observable in the session
   log. With SELinux enabled, the upstream `becomeContextManager()` path and
   `setRequestingSid(true)` are used.

This is a documented divergence from Android SELinux service-manager domains,
not SELinux equivalence. It remains coarse (no per-service label policy or
per-caller service allowlists yet; part of B11).

### Reproducible local build and provenance (dev-only toolchain, B8)

Script: `scripts/phase2/build-servicemanager.sh [--stage]`; build log:
`docs/phase-2/logs/b2-binder-probe.log` (includes patch/build/stage output).

- Fetches the locked upstream commits from `android.googlesource.com` (shallow
  fetch, verifies 40-hex commit) for `frameworks/native` and the header-only
  dependencies (`system/libbase`, `system/libvintf`, `system/core`,
  `system/logging`, `external/selinux`, `system/tools/aidl`,
  `system/tools/hidl`, `external/fmtlib`).
- Applies the three patches in order and verifies the resulting Git tree hash is
  exactly `3a49c5a76a6bf13308b33861fee3c061aaa035c9`; records patch-series
  SHA-256 `33ba335459fcbdd2647734a42adaf585c2aa52fd6f72b9f644b6be872f2652ce`
  and patched-diff SHA-256
  `2a629058328994ee600016e7810b8541009dbbbba6941f88d22bf6a1abb685fc`.
- Generates AIDL C++ headers from the pinned `frameworks/native/libs/binder/aidl`
  sources using the Phase 1 SDK build-tools 37 `aidl` (dev-only), with the
  generated descriptor token type mapped `android::StaticString16` ->
  `android::String16` to match the dev payload libbinder headers.
- Compiles with Phase 1 NDK r30 clang++ against a generated payload-ABI libc++
  config site (`_LIBCPP_ABI_NAMESPACE __1`, not NDK `__ndk1`) and links
  against the dev payload's `system/lib64` libraries (dev-only; not the
  release AOSP/Soong build with matching target libraries, B8).
- Produces `servicemanager`, `binder_service`, `binder_client` under
  `.phase2-work/build-servicemanager/`, writes `provenance.txt` and
  `SHA256SUMS`, and stages into the hardlink overlay bundle by unlinking
  destinations first (never modifying the Phase 1 payload).
- Local source pin remains unpublished (no remote Git configured); publishing a
  remote fork URL and 40-hex fork revision is required under B8.

### B2/B3 behavioral probe (all checks PASS)

Script: `scripts/phase2/run-b2-binder-probe.sh`; log:
`docs/phase-2/logs/b2-binder-probe.log`. Runs genuine `servicemanager` and
genuine libbinder probe services/clients as production `andlinkd` tasks in one
session with per-task UIDs. Verified:

- servicemanager becomes context manager, stays running, sets
  `servicemanager.ready=true` through the property ACL, and logs the non-SELinux
  UID policy fallback;
- service registration: system task (uid 1000) registers `andlink.test.Echo`
  and `andlink.test.Die`; `listServices` returns `manager` and the service;
- discovery: system UIDs 0 and 1000 and app UIDs 10000/10001 resolve services;
- transactions: PING, string echo, WHO return correct caller UID/PID and server
  UID 1000 for caller UIDs 0, 1000 and 10000;
- FD passing: a `memfd_create` descriptor containing per-UID payload is
  transferred through Binder, read by the server and echoed back with caller
  UID;
- death notifications: client links to death of `andlink.test.Die`, which exits
  after 3 s; notification arrives (~3 s elapsed);
- concurrency: 8 client threads perform 200 interleaved direct transactions and
  service-manager lookups with zero failures;
- authorization denial: app-profile tasks (uid 10000, 10001) get
  `EX_SECURITY` for `listServices` and `addService`, a forged app service is
  not registered, while app service lookup (`find`) and transactions are
  allowed.

### Minimal pinned-source fork: `system/hwservicemanager`

Lock: `android/upstream.lock.toml` (`upstream_commit`
`dd53fa353f1c66f5e5b091e40bb2dc2fb6827635`, tag `android-17.0.0_r2`).
One ordered patch under `android/patches/system-hwservicemanager/`:

1. `0001-uid-policy-and-legacy-context-manager-without-selinux.patch` — only
   when `is_selinux_enabled() == 0`, access control falls back to a
   Binder-attested UID policy: caller UID comes from
   `IPCThreadState::getCallingUid()`; HIDL service registration (`add`) and
   enumeration (`list`) are restricted to session system UIDs `0` and
   `AID_SYSTEM` (1000), while lookup (`get`) is allowed for all UIDs so apps
   can resolve HIDL services. Denials log the caller PID and UID. A missing
   Binder security context is not treated as a fatal SELinux lookup; the
   upstream SELinux `selabel`/`getpidcon` path is retained unchanged when
   SELinux is available. To register on Rust Binder, which lacks an LSM
   security-context provider, the non-SELinux path skips
   `setRequestingSid(manager, true)` and becomes context manager with the
   legacy `BINDER_SET_CONTEXT_MGR` ioctl on libhwbinder `ProcessState`'s
   existing `/dev/hwbinder` fd (located through `/proc/self/fd`) before
   `setupTransportPolling()`/`setupPolling()`. This ordering is required
   because `ProcessState::setThreadPoolConfiguration()` calls
   `isHwbinderSupportedBlocking()`, which waits for
   `hwservicemanager.ready=true`, and because a node flagged
   `FLAT_BINDER_FLAG_TXN_SECURITY_CTX` (`BINDER_SET_CONTEXT_MGR_EXT`)
   cannot serve transactions on this kernel. With SELinux enabled, upstream
   `becomeContextManager()`/`setRequestingSid(true)` behavior is unchanged.

This is likewise a documented non-SELinux divergence, not SELinux
equivalence; the policy is coarse and has no per-service/per-caller
authorization yet (B11).

### Reproducible local hwservicemanager build and provenance (dev-only toolchain, B8)

Script: `scripts/phase2/build-hwservicemanager.sh [--stage]`; build log:
`docs/phase-2/logs/hwservicemanager-build.log`.

- Fetches locked upstream commits (shallow fetch, verifies 40-hex commit) for
  `system/hwservicemanager` plus pinned helper sources
  `system/libhidl`, `system/libhwbinder`, `system/libfmq`,
  `system/libbase`, `system/libvintf`, `system/core`, `system/logging`,
  `external/selinux`, `system/tools/aidl`, `system/tools/hidl` and
  `external/fmtlib` (listed in `[helper_sources]` of the lock file).
- Applies the patch, checks the resulting Git tree hash is exactly
  `e856b63d79ab9980c9fb5045e8ae72664e8277b9`, and records patch-series and
  patched-diff SHA-256
  `f91d8f0d19c318a78d95e179ae3fa07e3dbddbc875ac3fcf8b1b483d819470ba`.
- Builds the pinned `system/tools/hidl` `hidl-gen` for the host with host
  clang++, bison 3.8.2, flex 2.7.20, OpenSSL and jsoncpp headers (dev-only,
  not a pinned AOSP host toolchain), then generates HIDL C++ headers for
  `android.hidl.{base@1.0,manager@1.0/1.1/1.2,token@1.0}` and the B3 test
  interface `andlink.test@1.0::IEcho` plus its `EchoAll.cpp` transport
  source.
- Compiles hwservicemanager and the HIDL probe with NDK r30 clang++ against
  a generated payload-ABI libc++ config site (`_LIBCPP_ABI_NAMESPACE __1`)
  and links against the dev payload `system/lib64` libraries (dev-only; B8).
- Produces `hwservicemanager` (SHA-256
  `ac40b6da33ccdf710835852bbfb49122ab97d62b6012fd68a8577567656c2954`)
  and `hidl_probe` (SHA-256
  `f6366c92ff81ee22de963c0c54ad8dacd90e3148afeb1e8261b4e72e3a7282aa`),
  writes `provenance.txt`/`SHA256SUMS`, and stages into the hardlink overlay
  bundle (`system_ext/bin/hwservicemanager`, `system/bin/hidl_probe`) after
  unlinking destinations first.

### B3 HIDL/hwservicemanager behavioral probe (all checks PASS)

Script: `scripts/phase2/run-b3-hwservicemanager-probe.sh`; log:
`docs/phase-2/logs/b3-hwservicemanager-probe.log`
(`B3_HWSERVICEMANAGER_PROBE=PASS`). Through production `andlinkd` with the
genuine patched hwservicemanager task (property ACLs
`hwservicemanager.disabled`, `hwservicemanager.ready`) and genuine
libhidlbase/libhwbinder probe tasks:

- hwservicemanager starts, sets `hwservicemanager.disabled=false` and
  `hwservicemanager.ready=true` through the property service, and stays alive;
- `android.hidl.manager@1.2::IServiceManager/defaultServiceManager1_2`
  resolves; a custom HIDL service `andlink.test@1.0::IEcho/default`
  registers and is discovered/found/listed by clients, including via the
  manager list; VINTF `getTransport` for the manager/IEcho returns
  `HWBINDER`;
- HIDL PING, echo and FD passing transactions succeed with kernel-attested
  caller UID/PID attribution;
- service notifications fire for preexisting and newly registered services and
  unregister succeeds; `ITokenManager/default` create/get/unregister works;
- death notification arrives when a service exits (~3 s); concurrency probe
  runs 200 transactions across 8 threads with zero failures;
- authorization: non-system UIDs 10000/10001 (in system profile so they can
  open `/dev/hwbinder`) are denied `list`/`add` while service lookup and
  transactions are allowed, and a forged app service is not registered;
- confinement: an app-profile task (uid 10000) cannot open `/dev/hwbinder`
  (app Landlock allowlist intentionally leaves it out).

Residual B2/B3 gaps:
- SELinux domains/contexts are absent; the fallback UID policies in
  servicemanager/hwservicemanager are coarse and do not enforce
  per-service/per-caller Android SELinux permissions;
- secctx-requesting Binder nodes/services still fail on this kernel's Rust
  Binder and need a documented policy before framework services that call
  `setRequestingSid` run;
- service manager task ordering/readiness is still test-script driven rather
  than AOSP init-style;
- builds use dev-payload libraries/toolchain and locally built host
  `hidl-gen` (B8), and the pinned patch series remain unpublished local forks.

## Property service verification probe

Script: `docs/phase-2/experiments/property-probe/run.sh`; log:
`docs/phase-2/logs/property-probe.log`.

Uses genuine Android 17 `/system/bin/sh`, `getprop`, and `setprop` in
production `andlinkd` tasks:
- reads seeded values: `ro.property_service.version=2`,
  `ro.build.version.sdk=37`, derived fingerprint/model/abilist/vendor API
  level;
- allowed system task with explicit ACL writes `test.andlink.value` and reads
  back `hello` then `world`; child shell processes are attributed to the
  owning task;
- a system task without a matching grant and an app-profile task
  (`uid=10001`) are denied with `PROP_ERROR_PERMISSION_DENIED`;
- invalid bool value for `servicemanager.ready` returns
  `PROP_ERROR_INVALID_VALUE` and leaves the old value intact;
- updating `ro.build.version.sdk` returns
  `PROP_ERROR_READ_ONLY_PROPERTY` and keeps `37`;
- `ctl.start` returns `PROP_ERROR_HANDLE_CONTROL_MESSAGE`.

Unit tests in `property.rs` also cover serialized `property_info` parsing,
prop area add/update/serial/long values, v1/v2 protocol, ACL/app denial, type
validation, read-only behavior, control/name errors, and boot prop seeding.

## Immediate implementation dependencies

### B2/B3 remaining - hwservicemanager, HIDL/Binder policy

Genuine `servicemanager` and `hwservicemanager` now run through production
`andlinkd` via the pinned patch series and the B2/B3 behavioral probes pass
(above). Remaining: tighten per-service/caller authorization beyond the coarse
UID policy (B11), document and test how secctx-requesting Binder services are
handled before framework boot, wire init-style boot ordering/readiness, and
proceed to higher-level framework services. No Phase 1 `LD_PRELOAD` shim is
used.

### B4 remaining - init/service lifecycle and APEX readiness

Add production service ordering/lifecycle/readiness and APEX activation
semantics (B10) on top of the property service, preferably through a documented
minimal AOSP init/service adaptation or a supervisor model that preserves the
required ordering, restart, and readiness semantics. Do not expose
`ctl.*`/control properties until their actions are real and tested.

### B1 - graphics (critical path for framework boot)

Still requires a genuine host-compatible graphics stack (SwiftShader/ANGLE
Vulkan path plus real allocator/composer HAL) and validation through
SurfaceFlinger/DisplayManagerService. See `graphics.md` and `blockers.md`.
