# Phase 1 feasibility report — Android 17 on Linux host (x86_64, Wayland)

Date: 2026-12-16. Scope: complete Phase 1 feasibility spikes for the approved two-domain architecture in `docs/phase-0/report.md`, honestly assess gates, and stop before Phase 2.

## 1. Executive summary

The approved architecture remains **glibc Rust host domain + Android-target Bionic runtime bundle supervised by the host**; no host-glibc ART is used in production. Five of six experiments demonstrate their required feasibility on this host:
- **A PASS** — genuine Android 17 Bionic executable runs on the host kernel with the project namespace runner; properties, dlopen/TLS, threads pass.
- **B PASS** — genuine Android 17 ART (`dalvikvm64`) executes original DEX compiled from project Java, with boot image mapping, core libs, JNI, native threads, GC, exceptions; both default and `-Xint`; requires `-Xgc:CMC` with the prebuilt boot image.
- **C PASS** — unmodified Android 17 `servicemanager` and `libbinder_ndk` work over host kernel Rust Binder through binderfs `BINDER_CTL_ADD`: registration, discovery, int/string/FD transactions, calling UID/PID, 4 concurrent mixed-UID clients, death notification (~20 ms), with experiment-only security-context shims.
- **D PARTIAL / GATE NOT PASSED** — genuine Android 17 zygote/ART/`system_server` and core services start (ActivityManager/TaskManager, PowerManager, LightsService, etc.), but **DisplayManagerService blocks on `SurfaceFlingerAIDL`** because the SDK image's emulator graphics stack (minigbm/ranchu composer/EGL) fails to initialize on the host GPU/kernel. PackageManager/ActivityManager full boot was not reached. This is the primary unresolved gate.
- **E PASS** — Android Bionic guest produces software frames into a double-buffered memfd passed over Unix socket; glibc Rust host bridge presents a native Wayland xdg-toplevel on live KWin, with commit/release/ACK flow and pointer/keyboard forwarding (evdev→Android keycodes). Screenshot and KWin evidence captured.
- **F PASS** — per-app user/mount/PID namespace + Landlock ABI 11 + seccomp-BPF (25 syscalls) sandbox isolates app data, host files, properties, and privileged syscalls while preserving Binder device access (version 8) and app storage. Residual risks documented.

**Gate decision:** Phase 1 proves the fundamental runtime stack (Bionic, ART, AOSP Binder, Wayland frame/input path, sandbox) is viable. However the primary framework gate **D is not green** because of graphics stack/blocks and missing AOSP environment pieces. Do **not** begin the full Phase 2 runtime build blindly; first run a focused Phase 1.5/Phase 2-entry spike for **B1 (host-compatible graphics composer/allocator + software renderer for SurfaceFlinger)**, alongside design decisions for SELinux/Binder secctx (B2/B3), init/property service (B4), cgroups (B5), and persistent `/data` (B6). The architecture itself does not need to change; the missing pieces are host-adaptation work already anticipated by Phase 0 risks R1/R4/R6.

## 2. Provenance and environment

- **Host:** Linux x86_64 7.3.8-1-cachyos-bore-lto, 4 CPUs, ~15 GB RAM, ~61 GB free; kernel `CONFIG_ANDROID_BINDER_IPC_RUST=y`, C Binder disabled, Binder protocol 8; `CONFIG_USER_NS=y`, `CONFIG_SECCOMP_FILTER=y`, `CONFIG_SECURITY_LANDLOCK=y`, Landlock ABI 11; userns/subuid ranges present; no host SELinux; live KWin Wayland (`wayland-1`, `XDG_RUNTIME_DIR=/run/user/1000`), no X11 used.
- **Android binary payload (runtime experiments):** official Google Android 17 SDK system image `system-images;android-37.0;default;x86_64`, revision 6, API 37.0, build `CE2A.260420.051.A3`, userdebug test-keys, from `x86_64-37.0_r06.zip` (907,680,404 bytes; SHA-1 `8842a57a6b146423debb46c1496a9c0986aa1b9e` per Google repository metadata). NDK r30 + SDK build-tools 37.0 used to build project Rust/Java/JNI code.
- **AOSP source pin (for inspection/contracts):** manifest commit `4d72de2fe043005a7b716283d562c4211bd9f02c` (branch `android-latest-release` → `android17-qpr2-release`), pinned tag `android-17.0.0_r2`. **Provenance mismatch:** the host cannot run the full AOSP/Soong build; experiments execute official Android 17 prebuilt binaries, while source-level claims reference the pinned tag. This is documented in [blockers.md](blockers.md) B8 and must be replaced by a pinned-source minimal build closure on a build server for production/SBOM/reproducibility.
- **Architecture constraints honored:** x86_64 only; Wayland only (no X11/XWayland); no VM, OCI/container runtime, Android system image boot, JVM, DEX-to-JVM, or ARM translation; no fake Android services (experiment-only permissive shims and minimal init substitute are explicit, removable, isolated under `experiments/phase1` and documented as such).

## 3. Experiment verdicts

| Exp | Scope | Verdict | Key evidence |
|---|---|---|---|
| A | Bionic execution | **PASS** | `experiments/01-bionic-execution.md`; `logs/a-bionic-smoke.log` (`OVERALL=PASS`) |
| B | Genuine Android 17 ART + original DEX | **PASS** | `experiments/02-art.md`; `logs/b-art-default.log`, `logs/b-art-int.log` (`OVERALL=PASS`, bootImageMaps=35) |
| C | AOSP Binder over kernel Rust Binder | **PASS** | `experiments/03-binder.md`; `logs/c-binder.log` (`HARNESS=PASS`; FD/UID/concurrency/death 20 ms) |
| D | Framework bootstrap (primary gate) | **PARTIAL / NOT PASSED** | `experiments/04-framework-bootstrap.md`; `logs/d-summary.log`, `logs/d-harness.log`, `logs/d-logd.raw.log`: AMS/ATM/Power/Lights start; DisplayManager blocks on SurfaceFlingerAIDL after minigbm/EGL abort |
| E | Wayland vertical slice | **PASS** | `experiments/05-wayland-vertical-slice.md`; `logs/e-bridge.log`, `logs/e-guest.log`, `logs/e-kwin.log`, `logs/e-screenshot.png` |
| F | Sandbox | **PASS** | `experiments/06-sandbox.md`; `logs/f-sandbox-10000.log`, `logs/f-sandbox-10001.log` (both `RESULT=PASS`) |

Detailed compatibility status per component is in [compatibility-matrix.md](compatibility-matrix.md). Missing dependencies and smallest adaptations are in [blockers.md](blockers.md).

## 4. What Experiment D proved (and did not)

**Proved:** unmodified Android 17 `servicemanager`, `hwservicemanager`, `installd`, suspend AIDL service, lights HAL, `apexd` AIDL service, zygote and `system_server` ART start in one namespace with binderfs and a minimal Bionic init/property-service substitute. `system_server` reaches `StartServices` / `startBootstrapServices`, initializes ActivityTaskManagerService and ActivityManagerService (29 ms), PowerManagerService, LightsService (lights HAL reports lights), and starts DisplayManagerService. Zygote preloads framework classes and accepts command-socket connections.

**Not proved / stopped:** DisplayManagerService blocks waiting for `SurfaceFlingerAIDL`. SurfaceFlinger's render engine cannot choose an EGL config ("no suitable EGLConfig found, giving up") and aborts; the emulator `minigbm` allocator reports "Failed to initialize driver" on this host's NVIDIA DRM. The resulting watchdog exception in system_server (HIDL `IServiceManager.getService` `NoSuchElementException`) kills system_server; zygote exits. PackageManagerService/ActivityManager launch flow and app window/display mapping were not reached.

**Why not fake it:** creating a dummy SurfaceFlinger/DisplayManager service would violate the no-fake-Android-services rule and would not prove the real framework route. The honest next step is to prove a real host-compatible composer/allocator/renderer path (B1) and remove shim dependence.

## 5. Experiment-only workarounds (isolated under `experiments/phase1`)

- `binder/selinux_shim.c` — permissive libselinux bound over the image's `libselinux.so` (host lacks SELinux).
- `binder/binder_nosecctx_shim.c` — LD_PRELOAD for libbinder/libhidlbase: `BINDER_SET_CONTEXT_MGR_EXT`→`BINDER_SET_CONTEXT_MGR`, no-op `setRequestingSid`, `getServingStackPointer` handling; lets unmodified AOSP servicemanager/hwservicemanager/system services work on host Rust Binder absence of LSM secctx.
- `binder/framework_shim.c` — no-op libprocessgroup symbols for Experiment D, since the host has no Android cgroup v2 layout/task profiles.
- `guest/framework-harness` — minimal Bionic init/property-service substitute starting AOSP daemons/zygote and staging properties/apex readiness; temporary, to be replaced by documented production adaptation.
- Fresh tmpfs `/data` in Experiment D to avoid host ext4 multi-UID userns permission failures.
- The project namespace runner `andlink-nsrun` (Rust) is intended as Phase 1 tooling that can evolve into the production sandbox runner (not a throwaway shim).

None of these shims are in the Phase 0 production architecture; each has a mitigation entry in [blockers.md](blockers.md).

## 6. Performance measurements and observations

Only measurements directly observed in formal logs are reported; no synthetic benchmark suite was run.
- Binder (Exp C): service registration and int/string/FD transactions complete in milliseconds; death notification measured `elapsed_ms=20`; 4 concurrent mixed-UID clients pass; kernel Binder version 8.
- ART (Exp B): 8 Java threads × 20,000 increments + synchronized counter = 160,000; ~48 MiB GC churn; weak ref cleared; heap total 2 MiB→~24 MiB; `maxMemory=256 MiB`; bootImageMaps=35 of 2236 maps. Run completes in a couple of seconds or less; not a benchmark.
- Framework D: `StartActivityManager` 29 ms, `StartPowerManager` 4 ms, `StartLightsService` 1 ms after service start; full boot not achieved so no startup-time figure is claimed.
- Wayland E: 640×360 ARGB8888, two 921,600-byte buffers in one memfd; 29 frames committed in formal run with ACK flow control; wl_shm copy path (no dmabuf).
- Sandbox F: Landlock ABI 11 + seccomp 25-syscall denylist set up before exec; probe runs sub-second. No app-launch overhead benchmark yet.

## 7. Deviations/limitations relative to Phase 0 plan

- Full pinned-source AOSP build was not possible on this host; official SDK prebuilt system image used, with explicit provenance note and source pin for inspection/contracts (B8).
- Phase 0 Phase 1 roadmap included repo/tooling skeleton and build infrastructure; this Phase 1 feasibility pass focused on the required experiments A–F and reproduction scripts, not the full product CLI/tooling repo or build server.
- Wayland vertical slice validated the guest frame-producer ↔ host bridge ↔ native xdg-toplevel path; full SurfaceFlinger virtual-display integration is blocked by B1 and belongs to the next spike/Phase 2.
- Binder/AOSP security context and SELinux are not production-ready; only protocol/functional viability proven.

## 8. Honest gate assessment and next steps

| Phase 0 Phase 1 gate | Status |
|---|---|
| Genuine Android 17 ART runs original DEX | **PASS** (with `-Xgc:CMC` caveat on prebuilt boot image) |
| Bionic executables run on host kernel | **PASS** |
| AOSP Binder works over selected kernel Binder | **PASS** (with experiment-only secctx/SELinux shims documented) |
| Viable route to essential framework services exists | **PARTIAL / NOT PASSED** — zygote/ART/system_server and AMS/Power/Lights proven; DisplayManager/PackageManager blocked by graphics stack B1; adaptations required |
| Android frames become native Wayland windows | **PASS** for frame-producer ↔ Wayland toplevel vertical slice; SurfaceFlinger integration pending B1 |
| Sandbox isolates apps without breaking required functionality | **PASS** for tested properties; residual Binder ACL/SELinux hardening pending |

**Stop point:** Per instructions, do not begin Phase 2 implementation yet. Immediate next step (suggested 3–5 day focused spike, not full Phase 2): **B1 graphics feasibility**: prove a real Bionic x86_64 host-compatible display stack on this host — either (a) build/port AOSP Mesa/minigbm with host DRM/Vulkan/software renderer for Bionic, or (b) implement a minimal real AIDL composer/allocator HAL backed by Wayland/DRM and a software GLES/Vulkan renderer, letting genuine SurfaceFlinger register `SurfaceFlingerAIDL` and unblock DisplayManagerService → PackageManager/ActivityManager in Experiment D. In parallel, decide/document B2/B3 (SELinux/secctx model), B4 (real init/property service adaptation), B5 (cgroup/processgroup fallback), B6 (persistent multi-UID `/data`) and provision a pinned-source AOSP build server (B8/B9). Only after the graphics spike passes D should Phase 2 vertical-slice work start.

## 9. Reproduction

```bash
cd /home/torchi/Projects/Android-Linux
experiments/phase1/scripts/prepare-payload.sh
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh
experiments/phase1/scripts/run-experiment-a.sh
experiments/phase1/scripts/run-experiment-b.sh
experiments/phase1/scripts/run-experiment-c.sh
experiments/phase1/scripts/run-experiment-d.sh 60   # partial/expected block
experiments/phase1/scripts/run-experiment-e.sh      # requires live Wayland session + ydotool/spectacle for full capture
experiments/phase1/scripts/run-experiment-f.sh
```
All formal logs/screenshots are stored in `docs/phase-1/experiments/logs/`. Scripts default to `.phase1-work` as work tree; override with `PHASE1_WORK=/path` and `PHASE1_LOGS=/path`. See `experiments/README.md`, `compatibility-matrix.md`, and `blockers.md`.
