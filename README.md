# Android-Linux (working name)

A Linux desktop runtime that executes genuine Android 17 applications as native
Wayland windows, using the approved two-domain architecture: a glibc Rust host
runtime and an unmodified Android-target (Bionic/linker/ART/AOSP) runtime bundle
supervised by it.

See [docs/phase-0/report.md](docs/phase-0/report.md) for the architecture and
[docs/phase-2/architecture.md](docs/phase-2/architecture.md) for the Phase 2
production design.

## Current status (2026-12-16)

- **Phase 0:** architecture and AOSP 17 project survey complete.
- **Phase 1:** feasibility experiments A, B, C, E, F passed; **D (framework boot)
  did not pass** because SurfaceFlinger cannot initialize its graphics stack on
  the host (blocker B1). Experiment logs and shims are isolated under
  `experiments/phase1/` and `docs/phase-1/`.
- **Phase 2 Milestone 1:** production host runtime foundation implemented and
  tested: `andlink-sandbox`, `andlink-runtime`, `andlinkd` and
  `andlink`, covering config/doctor, shared session user/mount/PID namespace,
  binderfs, multi-UID app tasks, Landlock, baseline seccomp, persistent `/data`,
  control socket, restart policy, single-instance lock and graceful shutdown.
- **Phase 2 APK preflight (partial M4):** host-side `andlink apk inspect/check`
  validates ZIP/manifest metadata, signature scheme presence, x86_64 ABI policy
  and split rejection; project-owned signed test APK source and reproducible
  build script are included. Genuine PackageManager/installd installation is
  **not** implemented yet and `andlink install` is not exposed.

**Not yet achieved:** full Android framework boot, SurfaceFlinger/DisplayManager
(B1), APK install, app launch, Wayland window presentation, input, audio/network.
The runtime does **not** yet run Android applications end to end. See
[docs/phase-2/progress.md](docs/phase-2/progress.md) and
[docs/phase-2/blockers.md](docs/phase-2/blockers.md).

## Repository layout

    crates/                 Rust host runtime (glibc)
      andlink-sandbox/      session namespace sandbox + in-session supervisor
      andlink-runtime/      config, layout, bundle contract, ID maps, doctor, IPC
      andlinkd/             host daemon: supervision, restarts, state, control
      andlink-cli/          `andlink` CLI (init, doctor, status, shutdown, apk)
    android/                pinned upstream source lock, forks and patches (policy)
    build/                  remote AOSP build server, toolchain pins, provenance
    packaging/              future distribution packaging (not release-ready)
    scripts/phase2/         reproduction/acceptance scripts for Phase 2
    docs/phase-0/           approved architecture and project survey
    docs/phase-1/           feasibility report, matrix, blockers, logs
    docs/phase-2/           Phase 2 architecture, plan, progress, blockers, testing
    experiments/phase1/     historical Phase 1 experiments (shims only here)

## Build and test (host Rust)

Prerequisites: Linux x86_64 with unprivileged user namespaces, subordinate UID/GID
ranges in `/etc/subuid` and `/etc/subgid`, `newuidmap`/`newgidmap`,
Binder/binderfs support in the kernel, seccomp-BPF, Landlock (ABI >= 6
recommended), and a network-free Cargo cache or network access.

    cargo build --workspace --offline
    cargo test --workspace --offline

To run the Milestone 1 end-to-end acceptance test, stage the development bundle
view from an already prepared Phase 1 Android 17 payload (not checked into git):

    # One-time payload preparation (downloads official Android 17 SDK packages)
    experiments/phase1/scripts/prepare-payload.sh
    scripts/phase2/stage-dev-bundle.sh
    scripts/phase2/run-milestone1.sh

The script writes its work directory and logs under `.phase2-work/` (ignored by
git). The staged bundle is a development view of the official prebuilt Android 17
system image `CE2A.260420.051.A3` (revision 6), not a pinned-source AOSP build;
see blocker B8.

## Runtime domains and source rules

- Project-owned code is Rust. AOSP components stay in their native languages
  (C/C++, Java/Kotlin, Rust where AOSP uses it) and are never rewritten in the
  host runtime.
- Host domain is glibc; Android domain is Bionic x86_64. No JVM, DEX-to-JVM,
  VM/container runtime, Android system image boot, X11/XWayland, or ARM
  translation.
- Phase 1 experiment-only shims (permissive SELinux, Binder no-secctx,
  libprocessgroup no-op, framework harness, process-global `prop-exec`) are
  **not** linked, loaded, or referenced by the Phase 2 runtime. Replacing them
  with real production adaptations is tracked in [docs/phase-2/blockers.md](docs/phase-2/blockers.md).

## Documentation

- [docs/phase-2/architecture.md](docs/phase-2/architecture.md)
- [docs/phase-2/implementation-plan.md](docs/phase-2/implementation-plan.md)
- [docs/phase-2/progress.md](docs/phase-2/progress.md)
- [docs/phase-2/blockers.md](docs/phase-2/blockers.md)
- [docs/phase-2/testing.md](docs/phase-2/testing.md)
- [docs/phase-2/android-bootstrap.md](docs/phase-2/android-bootstrap.md)
- [docs/phase-2/graphics.md](docs/phase-2/graphics.md)
- [docs/phase-2/apk-installation.md](docs/phase-2/apk-installation.md)
