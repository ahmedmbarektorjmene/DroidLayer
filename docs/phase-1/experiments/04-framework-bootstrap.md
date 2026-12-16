# Experiment D — Framework bootstrap (primary gate)

**Verdict: NOT PASSED / PARTIAL (gate blocked).** Genuine Android 17 `system_server`/ART started and reached essential bootstrap services, but cannot complete DisplayManager initialization because the payload's emulator graphics HAL/renderer cannot initialize on this host. PackageManager and ActivityManager full boot completion were therefore not reached. A viable route is plausible but requires concrete Phase 2 adaptation; do not treat this experiment as a green light for the full Phase 2 scope without a follow-up graphics/composer spike.

## Revisions and provenance
- Payload: official Google Android 17 SDK x86_64 system image, rev 6, build `CE2A.260420.051.A3`, API 37.0 (userdebug, test-keys). Unmodified AOSP binaries: `servicemanager`, `hwservicemanager`, `installd`, `android.system.suspend-service`, `android.hardware.lights-service.example`, `apexd`, zygote `app_process64`, `system_server` code from `/system/framework/framework.jar`/ART, `surfaceflinger`, graphics allocator/composer (emulator/ranchu/minigbm). Source inspected at tag `android-17.0.0_r2`.
- Project code: `experiments/phase1/guest/framework-harness` (Bionic Rust minimal init/property-service substitute; starts the AOSP services), `andlink-nsrun`, experiment-only shims `binder_nosecctx_shim.c` (incl. libhidlbase `getServingStackPointer`) and `framework_shim.c` (no-op libprocessgroup), permissive `selinux_shim.c`.

## Bootstrap sequence implemented by framework-harness
1. Seeds 77 `ro.*` properties from `/system/build.prop` plus control properties (`ro.property_service.version=2`, `sys.use_memfd=true`, `apexd.status=ready`, `apex.all.ready=true`, `ro.zygote=zygote64`, `servicemanager.ready=true`, `hwservicemanager.ready=true`, product/ABI props) into the staged `/dev/__properties__` area in the same process that later serves property updates.
2. Starts a minimal permissive property service supporting `PROP_MSG_SETPROP2`.
3. Starts unmodified `/system/bin/servicemanager`, `/system_ext/bin/hwservicemanager`, graphics allocator `android.hardware.graphics.allocator-service.minigbm`, composer3 `android.hardware.graphics.composer3-service.ranchu`, `system/bin/surfaceflinger`, `/vendor/bin/hw/android.hardware.lights-service.example` (vendor namespace preload shim), `installd`, `/system/bin/hw/android.system.suspend-service`, `apexd` daemon (no bootstrap, registers `apexservice`), then zygote `/system/bin/app_process64 -Xzygote /system/bin --zygote --start-system-server --socket-name=zygote`.
4. `andlink-nsrun` creates `/dev/socket/zygote` and `usap_pool_primary` init sockets, full UID/GID maps `0:<host>:1,1:100000:65535`, binderfs, staged `property_info`, tmpfs `/data` (no host bind), binds `/dev/dri` and `/dev/dma_heap`, `/etc`, and experiment shims into allowed linker namespace paths (`/system/lib64`, `/vendor/lib64`, runtime copies under `/data/local/tmp`). Zygote stdio is redirected to `/dev/null` to satisfy FileDescriptorTable allowlist.

## What succeeded (formal run)
Logs: `logs/d-harness.log`, `logs/d-summary.log`, raw Bionic logd stream `logs/d-logd.raw.log`. Run command: `experiments/phase1/scripts/run-experiment-d.sh 60` (timeout wrapper; on the formal run system_server's watchdog killed system_server after the DisplayManager stall, zygote exited, and the harness ended with rc=1).
Observed genuine Android 17 progress:
- `servicemanager`, `hwservicemanager`, `installd`, suspend AIDL service, lights HAL, apexd AIDL `apexservice`, zygote and ART started.
- `system_server` enters `StartServices` / `startBootstrapServices`.
- Services initialized include: `FileIntegrityService`, `Installer`, `DeviceIdentifiersPolicyService`, `FeatureFlagsService`, `UriGrantsManagerService`, `PowerStatsService` (gracefully notes missing HAL), `AccessCheckingService`, **ActivityTaskManagerService**, **ActivityManagerService** (`ActivityManager.Memory class: 16`, passes `StartActivityManager` in 29 ms), `DataLoaderManagerService`, `IncrementalService`, **PowerManagerService** (passes, missing power HAL warning), `ThermalManagerService`, `RecoverySystemService`, **LightsService** (lights HAL reports supported lights; `StartLightsService` 1 ms), then **DisplayManagerService** starts.
- **DisplayManagerService blocks waiting for `SurfaceFlingerAIDL`**.

## Where it stopped and why
SurfaceFlinger does not register `SurfaceFlingerAIDL`; it aborts during render-engine initialization:
```
android.hardware.graphics.allocator-service.minigbm: Minigbm AIDL allocator starting up...
android.hardware.graphics.allocator-service.minigbm: Failed to initialize driver..
android.hardware.graphics.allocator-service.minigbm: Failed to initialize Minigbm AIDL allocator..
SurfaceFlinger: no suitable EGLConfig found, trying a simpler query.
SurfaceFlinger: no suitable EGLConfig found, giving up (format: 1, vendor: Android, version: 1.4 Android META-EGL ...)
libc: Fatal signal 6 (SIGABRT) ... surfaceflinger ... SkiaGLRenderEngine::chooseEglConfig
...
libbinder.ServiceManagerCppClient: Waited one second for SurfaceFlingerAIDL ...
FATAL EXCEPTION IN SYSTEM PROCESS: watchdog
  java.util.NoSuchElementException at android.hidl.manager.V1_0.IServiceManager.getService
Zygote.Exit zygote because system server (pid 41) has terminated.
```
Cause: the SDK system image ships emulator/ranchu graphics userspace (minigbm/ranchu composer/EGL emulation) expecting goldfish/emulator kernel devices and a renderer configuration not present on the host NVIDIA DRM/NVIDIA proprietary driver in this namespace. The host exposes `/dev/dri/card1`/`renderD128` (NVIDIA) and `/dev/dma_heap`; minigbm fails to initialize its driver and SurfaceFlinger's EGL config query fails, so the composer/allocator/SurfaceFlinger chain cannot come up. Without SurfaceFlinger, DisplayManager waits; the Android watchdog later fires (secondary failure: its HIDL service-manager query throws `NoSuchElementException`, plus `hwservicemanager` queries for absent vendor HIDL HALs). PackageManagerService full startup and ActivityManager launch path were not reached in this run.

## Missing dependencies / required adaptations observed (experiment-only vs production)
- **Graphics composer/allocator/renderer** (blocking): need a host-compatible Wayland/DRM composer/allocator HAL and Bionic GLES/Vulkan/software renderer (AOSP Mesa/minigbm or custom Wayland allocator/composer) instead of emulator ranchu/minigbm. This is the primary Phase 2 dependency and should be a dedicated spike before full framework work. (No fake display/WindowManager service was introduced.)
- **SELinux**: host has none; permissive `libselinux` shim and property xattr failures (`fsetxattr failed ... Operation not permitted`). Production needs real SELinux policy/support in userns or an explicit documented adaptation (e.g. permissive property/security model scoped to app sandbox).
- **Binder security context**: Rust Binder lacks LSM secctx; `BINDER_SET_CONTEXT_MGR_EXT` mapped to legacy ioctl and `setRequestingSid`/`getServingStackPointer` shims for libbinder/libhidlbase. Production needs kernel LSM hooks or an AOSP/patched libbinder path.
- **Init/property service**: experiment harness substitutes minimal property service; production should adapt real AOSP init/property_service or implement equivalent with proper properties, sockets, and service lifecycle.
- **cgroup v2 / task profiles / BPF**: no writable Android cgroup layout, `/sys/fs/cgroup` stats, `/etc/cgroups.json`, `/etc/task_profiles.json`; `/sys/fs/bpf/memevents` missing; `/proc/pressure` PSI write errno=22; `libprocessgroup` calls no-op'ed by experiment shim. Production requires a non-cgroup/libprocessgroup adaptation or host cgroup integration.
- **Vendor HALs/VINTF**: missing `/vendor/etc/public.libraries.txt` and numerous vendor AIDL/HIDL HALs (power, power.stats, etc.) produce warnings; required HALs such as suspend and lights were supplied from image binaries. Production needs a curated minimal HAL/service set and honest feature configuration.
- **Data partition**: host ext4 bind `/data` with multi-UID userns mapping breaks cross-UID access (installd root/guest 0 can't access files mapped to app UIDs); experiment uses fresh tmpfs `/data` owned by userns with prepared dirs, losing persistent Android `/data` semantics. Production needs persistent per-app data storage design honoring UID mapping/ownership.
- **APEX**: apexd daemon registers `apexservice` with `apexd.status=ready` / `apex.all.ready=true` (no loop-mount boot activation); staging APEX payloads directly in `/apex` is experimental. `OverlayConfig` warns about apex-info-list; some APEX data untrusted warnings.
- **Linker namespaces**: shims must be placed in paths permitted by the executable's linker namespace (`/system/lib64`, `/vendor/lib64`); `/andlink` is not permitted for system/vendor binaries.
- **Watchdog/HIDL**: watchdog thread dumps call HIDL `IServiceManager` and throw when unavailable, causing a secondary crash path; may need hwservicemanager/HIDL availability or a host-side diagnostic adaptation.
- **Zygote**: prebuilt `boot.art` logs read-barrier mismatch; standalone ART requires `-Xgc:CMC`; zygote itself reached `Accepting command socket connections`.

## Exact build and run
```bash
experiments/phase1/scripts/prepare-payload.sh
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh
experiments/phase1/scripts/run-experiment-d.sh 60
```
Formal output saved under `logs/d-*.log`. The harness binary is `experiments/phase1/guest/framework-harness`; the Python runner encodes the full namespace/env/property invocation.

## Performance observations
From the logd stream: system_server start through ActivityManagerService in tens of milliseconds (e.g. `StartActivityManager took to complete: 29ms`, `StartPowerManager` 4ms, `StartLightsService` 1ms) after zygote fork. Zygote preloading and ART startup dominate wall time; full boot was not achieved so no boot-time figure is claimed.

## Gate assessment
Exit criterion: "viable route to essential framework services exists; document missing dependencies and smallest AOSP adaptations." Evidence shows genuine Android 17 zygote/ART/system_server and core services including AMS/ATM, PowerManager, LightsService initialize under the namespace/Binder host-kernel model. However the required display stack does not initialize with the shipped emulator graphics binaries, so DisplayManagerService (and thus a full framework boot/PackageManager path) is not proven. **Verdict: partial / gate not passed; stop before Phase 2 full build until a focused graphics/composer + SELinux/cgroup adaptation spike proves the remaining route.**
