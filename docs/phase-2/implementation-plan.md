# Phase 2 implementation plan

Date: 2026-12-16. This plan turns the approved Phase 0 architecture and Phase 1
findings into independently testable production milestones. Milestone 1 is
implemented and verified; later milestones remain planned and are gated by real
technical blockers (notably B1 graphics).

## 1. Work packages A-G

| WP | Scope | Primary components | Status (2026-12-16) |
|---|---|---|---|
| **A** | Production runtime foundation | `andlink-sandbox`, `andlink-runtime`, `andlinkd`, `andlink-cli`, config/layout/bundle/doctor/control, tests | **Milestone 1 implemented and verified** (host runtime foundation; no Android framework/app launch yet) |
| **B** | Android session bootstrap | Real init/property service, servicemanager/hwservicemanager, installd, apexd, zygote, system_server minimal services; production B2/B3/B4/B5/B7/B10 adaptations | In progress (M2 partial): property service + genuine servicemanager/hwservicemanager verified; init lifecycle/APEX/installd/zygote/system_server remain; depends on B1 for full framework gate |
| **C** | Graphics, display, frame transport | Host-compatible graphics stack for SurfaceFlinger/DisplayManager (B1); virtual display per task; frame buffers via brokered sockets/memfd/dmabuf; future Wayland frame path | Planned (M3/M6); **blocked by critical B1** |
| **D** | APK management | Preflight (zip/manifest/ABI x86_64/no ARM), PackageManager/installd install flow, split APK sessions, failure reporting, verification/provenance | **Partial M4:** host preflight + CLI inspect/check + project test APK implemented/tested; PackageManager/installd install flow blocked on framework boot |
| **E** | Application execution and lifecycle | ActivityManager/zygote/app_process launch, per-app sandbox application in zygote hook or documented launcher fallback, persistent data per UID, process groups/cgroups (B5), restart/crash lifecycle | Planned (M5); M1 provides sandbox + task runtime substrate |
| **F** | Wayland integration and input | Host glibc Rust Wayland client (one xdg_toplevel per Android task/window), decorations, frame presentation/synchronization, seat input capture + keycode/coordinate mapping into Android InputManager | Planned (M6) |
| **G** | Production security, isolation, reproducibility and release | SELinux-less security model/ACLs (B2/B3), seccomp allowlist and Binder ACLs (B11), threat model, pinned-source build server/CI (B8/B9), SBOM/licenses/source offer, packaging | In progress: M1 baseline sandbox + doctor + source/build pin skeleton; full hardening and build server planned (M7/M8) |

## 2. Milestones, tests and acceptance criteria

Each milestone must include implementation, automated tests, a reproduction
script under `scripts/phase2/`, updated Phase 2 docs, and a focused git commit.
A milestone is not complete if it relies on Phase 1 permissive shims or fake
Android components.

### M1 - Production runtime foundation (completed 2026-12-16)

**Implementation**

- Rust workspace: `andlink-sandbox`, `andlink-runtime`, `andlinkd`,
  `andlink-cli`.
- Strict config, XDG layout, bundle manifest contract, `/etc/subuid`/`subgid`
  parsing/range validation, doctor checks, control protocol.
- Session sandbox: shared userns with subordinate ID maps, private mount ns +
  pivot_root, read-only bundle binds, persistent `/data`, fresh tmpfs `/tmp` and
  `/dev` allowlist, binderfs + `/dev/binder*` nodes, property_info staging,
  PID namespace with in-namespace supervisor.
- Per-app task profile: per-task mount ns + fresh `/tmp`, `PR_SET_NO_NEW_PRIVS`,
  Landlock ABI-aware ruleset, checked setgroups/gid/uid drop, capset clear,
  dumpable 0, baseline seccomp denylist.
- Host daemon: single-instance lock, control socket, state snapshots, logs,
  session supervision/restart, task restart policies with backoff, graceful
  shutdown with grace escalation, process-group kill fallback.
- CLI: `init`, `doctor`, `status`, `shutdown`, `version`.
- Development bundle stage script and Milestone 1 end-to-end script.

**Tests / reproduction**

- `cargo test --workspace --offline`: 16 unit tests (5 sandbox, 11 runtime) pass.
- `scripts/phase2/run-milestone1.sh`: PASS against genuine Android 17 x86_64
  `/system/bin/sh`/`/system/bin/toybox` from the prepared Phase 1 payload, using
  the production binaries only. Covers CLI init/doctor, session readiness
  (Landlock ABI 11), persistent `/data` across daemon restart, host subordinate
  UID ownership, cross-UID read denial, Landlock denial of a world-readable file
  under `/data`, binder device presence, per-app tmpfs, task restart policy,
  single-instance lock, control socket status, graceful shutdown and cleanup of
  socket/pid/state flag.
- Formal log: `docs/phase-2/logs/milestone1-acceptance.log`.

**Explicit non-claims**

- Does not boot system_server/framework services, SurfaceFlinger, zygote, ART,
  Binder service registration, Wayland windows, APK install or app launch.
- Does not resolve B1-B5, B7-B13; does not claim SELinux or Binder secctx
  equivalence.
- Development verification uses official prebuilt Android 17 payload provenance,
  not a pinned-source build.

### M2 - Android session bootstrap (next, parallelizable parts)

**Scope:** production bootstrap of genuine Android 17 services in the session:
real property service/init semantics (B4), servicemanager/hwservicemanager with
production B2/B3 adaptation (no permissive shims), installd, apexd/APEX
activation model (B10), zygote + system_server minimal bring-up, minimal required
HAL/VINTF services and watchdog handling (B7). Independent parts that do not
need SurfaceFlinger should be validated with genuine binaries; full framework
completion remains gated by M3/B1.

**Tests/acceptance:** system tasks started through `andlinkd` (not only ad-hoc
namespaces); service manager registration/discovery/transactions for real AOSP
services; property service set/get/ACL negative tests; zygote starts; system_server
reaches package/activity initialization without a SurfaceFlinger dependency
crash; no Phase 1 shim libraries loaded (verify linked maps/LD_PRELOAD absent);
session restart and task restart tests; all artifacts from pinned source when
available (B8).

### M3 - Host-compatible graphics stack and virtual display (critical path)

**Scope:** resolve **B1**. Provide a real host-compatible graphics route for
genuine SurfaceFlinger/DisplayManagerService on x86_64 Linux: analyzer spike to
select between AOSP/upstream graphics components (e.g. Bionic-built Mesa/llvmpipe
or SwiftShader EGL/GLES + suitable allocator/composer HAL) and a documented,
minimal AOSP fork if required. No fake SurfaceFlinger/DisplayManager services.
Virtual display lifecycle per Android task/window and frame buffer production.

**Tests/acceptance:** unmodified/genuine SurfaceFlinger registers
`SurfaceFlingerAIDL` and stays alive; DisplayManagerService completes startup;
system_server starts ActivityManager/PackageManager without watchdog crash in the
production runtime; test pattern frames produced into a virtual display buffer
and validated (pixel/checksum); no EGLConfig/minigbm failure; reproducibility on
supported GPU/software-render matrix documented. This gates M5/M6 full
acceptance.

### M4 - APK management (partial: host preflight implemented 2026-12-16)

**Implemented:** `andlink_runtime::apk` ZIP/binary-AXML parser, metadata and
ABI/split/signature-scheme preflight, `andlink apk inspect/check`, project-owned
test APK source/build script and preflight acceptance tests. Logs:
`docs/phase-2/logs/apk-preflight.log`, `docs/phase-2/logs/unit-tests-apk.log`.

**Still pending:** genuine PackageManager/installd install flow, daemon/CLI
`install`, split APK sessions, install/uninstall/query acceptance; blocked by
framework boot (B1/B2/B3/B4/B5/B7/B10).

**Scope:** Rust preflight (valid zip/APK, AndroidManifest metadata needs,
x86_64 ABI policy rejecting ARM-only apps early), package install orchestration
through real PackageManager/installd, split APK sessions, clear diagnostics,
installed package ownership/storage under `/data`. No Rust reimplementation of
APK signing/package parsing beyond preflight metadata.

**Tests/acceptance:** install self-signed/F-Droid-style x86_64 APK via daemon
control/CLI; permissions/storage ownership correct; reinstall/update/uninstall
lifecycle; ARM-only rejection; corrupted APK rejection; package manager state
persists across session/daemon restart.

### M5 - Application execution and lifecycle

**Scope:** launch installed app activity via real ActivityManager/zygote,
apply the app sandbox (Landlock/seccomp/UID/drop) through an AOSP-integrated
hook or documented launcher fallback; manage process lifecycle, restart, crash,
task-to-window identity, per-UID persistent data; process groups/cgroup or
documented non-cgroup delegation for B5.

**Tests/acceptance:** genuine test APK (original Java/Kotlin compiled to DEX,
including JNI native library from NDK/AOSP toolchain) installs and launches to an
activity; app process runs under expected subordinate UID and sandbox; data
persists across restart; cross-app data denied; crash/restart policy; no host
glibc dependencies in app/Bionic process; ART JIT/AOT path verified per B9 when
pinned boot image exists.

### M6 - Wayland integration, input, audio/network boundaries

**Scope:** `andlink-wayland` host glibc Rust client using Wayland core
protocols (wl_compositor, xdg_wm_base, wl_shm, wl_seat, wl_output; optional
dmabuf/xdg_decoration/viewporter as needed), one xdg_toplevel per Android task
window, frame presentation/commit/release flow, input capture and mapping to
Android keycodes/coordinates and focus routing, no X11/XWayland. Host brokers for
audio (PipeWire) and network policy documented/implemented as required by runtime
scope; clipboard/file pickers via portals with consent.

**Tests/acceptance:** real Android app task appears as a native Wayland
xdg_toplevel in KWin/live compositor; frames update with commit/release/ACK;
pointer/keyboard events reach focused Android view; window close/focus/resize
lifecycles behave; screenshot evidence logged; automated headless Wayland test
compositor for CI; process maps confirm Android apps/daemon never link Wayland
client libraries in Android domain and no host X11 libs are used.

### M7 - Security hardening and threat model

**Scope:** production non-SELinux security adaptation (B2), Binder secctx/service
ACL solution (B3), system task confinement, final seccomp allowlist instead of
denylist, tighter `/proc` exposure, Binder allowlists/UID checks, network and
GPU access policy, crash/core handling, log redaction, resource limits, data
directory protection, sandbox tests for negative cases and residual risk
documented; remove any experiment-only fallbacks.

**Tests/acceptance:** exhaustive negative tests (host fs/home/other-app data,
Wayland socket, binder-control, namespaces/mounts/bpf/ptrace/keyctl, setuid/exec
privilege changes, network/GPU policy as designed); fuzz/stress protocol parser
control plane and sandbox inputs; verify no shims present in binaries/process
maps; security architecture review sign-off.

### M8 - Pinned-source build server, reproducibility and release

**Scope:** provision remote AOSP build server/CI (B8), pinned toolchain image and
AOSP source lock, minimal required project closure, documented forks/patches only,
build pinned boot image matching ART GC config (B9), stage runtime bundle with
manifest/SBOM/checksums/source offer, artifact cache with immutable keys,
reproducible rebuild verification, release packaging and installation/update
flow.

**Tests/acceptance:** clean CI rebuild from lock produces matching verified
artifact/provenance; runtime host runs M1-M6 acceptance against pinned-source
bundle (development prebuilt provenance eliminated from release path);
`verify`-style checks reject unpinned/floating revisions, checksum mismatches,
X11/ARM/unallowed license components and experiment shims; SBOM/license notices
complete; release archive installs and runs end-to-end app acceptance.

## 3. Source management design (Android 17)

- Baseline is pinned in `android/upstream.lock.toml`: source tag
  `android-17.0.0_r2`, manifest commit
  `4d72de2fe043005a7b716283d562c4211bd9f02c`. Android major stays 17; no silent
  upgrade to another Android version.
- The minimal runtime closure is selected from the Phase 0 survey and actual
  dependency closure of the built services/apps. Import/sync only those required
  projects, not all 1,089 manifest projects.
- Forks exist only when a documented blocker requires source change. Each fork
  keeps an explicit upstream remote and locked upstream commit; delta is an
  ordered patch series under `android/patches/<project>/`; sync tooling applies
  cleanly to upstream and verifies fork revision equals upstream + patches.
- Fork decisions likely needed: B1 graphics adaptation if upstream components
  cannot directly satisfy host compositor/allocator; B3 Binder secctx handling
  (prefer kernel/upstream support if available, otherwise minimal AOSP fork);
  B4 init/property service adaptation; B5 process group/cgroup fallback; B11
  sandbox hook in zygote/app_process if required. None are created preemptively.
- Repository separation: `android/` holds lock, fork manifests/patch series;
  `build/` holds build server contract/toolchains/staging scripts and CI;
  `crates/` holds host glibc Rust; Android-domain Rust code lives in a separate
  guest tree built with AOSP/Bionic toolchains and is never compiled into host
  crates.

## 4. Remote build infrastructure design

1. **Host/workstation** builds/tests host Rust and runs runtime acceptance with
   downloaded verified bundles. It never builds AOSP.
2. **Build server/CI** checks out pinned source + patch series, uses a pinned
   container/disposable build image on the build server (build environment only,
   not an Android runtime container), builds minimal AOSP/Soong modules and
   stages a runtime bundle.
3. **Pinned toolchains and configs** live in `build/toolchains.toml` and build
   config files; OS image digest and all tool versions are recorded.
4. **Artifact cache/provenance:** immutable content-addressed cache keyed by
   manifest commit + patch series + toolchain pins + build config + staging
   script hash. Each entry holds bundle archive, per-file checksums/manifest,
   SBOM, notices/source-offer pointers, build logs and attestation/provenance.
5. **Host/target separation:** host crates compile with glibc Rust; Android guest
   crates and runtime binaries compile against Bionic using AOSP Soong/NDK pins.
   Verification checks ELF interpreter/dependency closure and rejects host glibc
   or X11 deps in the bundle and Bionic deps in host tools.
6. **CI gating:** unit tests + M1 e2e on a runner with userns/subuid/binderfs/
   Landlock; build jobs on build server; artifact verification before publish;
   reproducibility rebuild job.

Current status: skeleton pin files and documentation exist; remote build server,
CI, staging tool and verification tool are not yet implemented (M8/B8).

## 5. Target repository layout

    crates/                    host glibc Rust workspace (implemented M1 subset)
      andlink-sandbox/         production sandbox + session supervisor
      andlink-runtime/         config, bundle, idmap, layout, doctor, control
      andlinkd/                host daemon
      andlink-cli/             andlink CLI
      (future) andlink-wayland/, andlink-input/, andlink-pkg/ ...
    android/                   upstream lock, forks manifest, patch series
    build/                     remote build configs, pins, CI/staging tooling
    packaging/                 release packaging (systemd unit, distro packages)
    scripts/phase2/            reproduction/acceptance scripts
    config/                    example runtime configs (planned)
    tests/                     cross-cutting integration tests beyond crate tests
    docs/phase-0, phase-1, phase-2
    experiments/phase1/        historical experiments only; no production deps

## 6. Risks and gating rules

| Risk / blocker | Impact | Mitigation in plan |
|---|---|---|
| B1 surfaceflinger/graphics stack | Blocks framework boot (Phase 1 D) and app windows | M3 dedicated spike before claiming framework/app milestones; no fake services |
| B2/B3 SELinux/Binder secctx | AOSP services reject/misbehave or security semantics diverge | M2/M7 production adaptation; small documented AOSP fork if needed; no permissive shims |
| B4 init/property service | Services/APEX/ART bring-up incomplete | M2 real AOSP-based bootstrap; production property ACL model |
| B5 cgroups/task profiles | libprocessgroup calls fail; lifecycle issues | M5/M7 host cgroup delegation or documented non-cgroup fallback; no no-op production shim |
| B8/B9 prebuilt vs pinned source/boot image | Provenance/licensing/ART GC mismatch | M8 build server/CI; lock and SBOM; pinned boot image/GC |
| Sandbox gaps (B11) | Host/data exposure or escape surface | M7 hardening, negative tests, threat model sign-off |

**Phase 2 completion definition:** genuine Android 17 framework services boot and
run under the production runtime, a genuine x86_64 APK installs and launches,
its window renders and accepts input through Wayland, data is isolated and
persistent, security negative tests pass, and the bundle builds reproducibly
from pinned source with verified provenance. Milestone 1 alone does not satisfy
this definition.
