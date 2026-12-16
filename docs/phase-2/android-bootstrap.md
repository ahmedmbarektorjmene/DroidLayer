# Android session bootstrap status (B2/B3/B4/B5/B7/B10)

Date: 2026-12-16. **Framework services are NOT yet bootstrapped through the
production runtime.** The production property service component (B4) is now
implemented in the Rust session supervisor and verified with genuine Android 17
`getprop`/`setprop` binaries, but full init/service ordering, APEX readiness,
and the SELinux/Binder security-context route (B2/B3) remain open.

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
- No SELinux labels/domains; B2/B3 still block genuine `servicemanager` and
  `hwservicemanager` startup.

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

### B2/B3 - SELinux/Binder security context (highest remaining bootstrap blocker)

Host has no SELinux; AOSP servicemanager/hwservicemanager require SELinux
context handles (`selinux_status_open`, `getcon`, service context lookup)
and Binder security contexts. Production must not use Phase 1
`LD_PRELOAD` shims. Next: evaluate kernel Binder LSM/secctx support with a
Bionic probe and, if absent, produce a minimal pinned AOSP
`libbinder`/`libhidlbase` adaptation plus explicit service/caller policy with
negative authorization tests. The property ACL model above is a separate
default-deny enforcement layer for property writes, not a SELinux substitute.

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
