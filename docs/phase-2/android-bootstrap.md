# Android session bootstrap status (B2/B3/B4/B5/B7/B10)

Date: 2026-12-16. **Framework services are NOT yet bootstrapped through the
production runtime.** This document records the production-daemon probe that
identifies the immediate bootstrap blocker (real property service, B4) and the
still-open Binder security-context adaptation (B3).

## Production bootstrap probe (no shims)

Script: `docs/phase-2/experiments/bootstrap-probe/run.sh`; log:
`docs/phase-2/logs/bootstrap-probe.log`.

The script configures `andlinkd` with two genuine Android 17 system tasks
(`profile = "system"`, no Phase 1 `LD_PRELOAD` or shims):
- `/system/bin/servicemanager` (package `servicemanager`);
- `/system_ext/bin/hwservicemanager` (package `hwservicemanager`).

Observed through production `andlinkd`/`andlink-sandbox` in the session
with binderfs and staged `property_info`:
- both tasks start and immediately abort with SIGABRT (exit signal 6);
- servicemanager logs `Using old property service protocol
  ("ro.property_service.version" is not set)`;
- hwservicemanager logs `Failed to set "hwservicemanager.disabled" to false
  (error 2)` then aborts.

This confirms the Milestone 1 sandbox can host genuine Android service binaries
in the session, but there is no real Android property service/init yet. Phase 1
Experiment D only got past this point with `experiments/phase1/guest/framework-harness`
(a minimal permissive property service substitute) plus experiment-only Binder
and libprocessgroup shims; those are prohibited in production and remain isolated.

## Immediate implementation dependencies

### B4 - real init/property service (highest bootstrap blocker)

- Need production bootstrap with genuine Android property semantics: property
  trie area initialization from bundle `property_info`, `ro.*` seeding from
  `build.prop`, `PROP_MSG_SETPROP2` socket protocol (and
  `PROP_MSG_SETPROP` where needed), permissions/ACLs, change notifications,
  service startup ordering and readiness properties, APEX readiness properties.
- Candidate routes: (a) adapt genuine AOSP 17 `system/core/init` property
  service components (pinned source fork/patch series under `android/patches/`,
  built for Bionic) or (b) a documented production supervisor integrating the
  real AOSP property implementation. No minimal fake property server.
- After B4 is real, re-run this probe to verify servicemanager registers itself
  and hwservicemanager starts; then probe Binder ioctls/registration.

### B3 - Binder security context absence

Phase 1 required `libandlink-binder-nosecctx.so` (LD_PRELOAD interposing
`BINDER_SET_CONTEXT_MGR_EXT`, `setRequestingSid`, and HIDL stack pointer
handling) because host Rust Binder lacks LSM secctx. Production must not use
LD_PRELOAD shims. Next: verify current host kernel Rust Binder ioctl/LSM support
with a Bionic probe on binderfs; if absence remains, produce a minimal pinned
AOSP `libbinder`/`libhidlbase` source adaptation with explicit service/caller
policies preserving UID/PID attribution, and test registration/discovery/
transactions/FD passing/death notifications/negative authorization.
