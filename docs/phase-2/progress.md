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
