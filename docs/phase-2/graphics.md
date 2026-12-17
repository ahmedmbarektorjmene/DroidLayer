# Graphics / B1 status (Android 17 SurfaceFlinger and display)

Date: 2026-12-16. **B1 remains OPEN and critical.** No fake SurfaceFlinger,
DisplayManager, composer or allocator exists in production. This document
records reproducible production-runtime probes added in Phase 2 and the concrete
next implementation path.

## Baseline failure carried from Phase 1

Phase 1 Experiment D (docs/phase-1/experiments/04-framework-bootstrap.md) showed
genuine Android 17 system_server reached ActivityManagerService,
PowerManagerService and LightsService, then blocked in DisplayManagerService
waiting for `SurfaceFlingerAIDL` because:
- graphics allocator (`android.hardware.graphics.allocator-service.minigbm`)
  logged "Failed to initialize driver" / "Failed to initialize Minigbm AIDL
  allocator" on the host NVIDIA DRM;
- SurfaceFlinger aborted in `SkiaGLRenderEngine::chooseEglConfig` with "no
  suitable EGLConfig found, giving up";
- watchdog later killed system_server on the SurfaceFlinger wait.

## Phase 2 production-runtime probes (no Phase 1 shims)

Scripts/source: `docs/phase-2/experiments/b1-egl-probe/`. Both probes are
Bionic x86_64 binaries compiled with the pinned NDK r30 clang and executed as
system tasks through the production `andlinkd` / `andlink-sandbox` session
(no LD_PRELOAD, no experiment harness).

### Probe 1: default Android EGL loader (`run.sh`, log `docs/phase-2/logs/b1-egl-probe.log`)

Calls `eglGetDisplay` / `eglInitialize` / `eglQueryString` / `eglChooseConfig` (ES2
RGBA8 pbuffer config) using the payload's `/system/lib64/libEGL.so`.

Observed:
- `eglInitialize` succeeds; vendor "Android", version "1.4 Android META-EGL",
  extension list matches the Phase 1 SurfaceFlinger failure.
- `eglChooseConfig` returns 0 configs, error `0x3001` — reproduces the Phase 1
  "no suitable EGLConfig" failure with production runtime alone.

### Probe 2: direct genuine ANGLE (`run-angle.sh`, log `docs/phase-2/logs/b1-angle-probe.log`)

Dlopens the payload's genuine `/system/lib64/libEGL_angle.so` inside the Bionic
process and calls `eglInitialize`.

Observed:
- ANGLE is present and loads, but `eglInitialize` fails with `EGL_NOT_INITIALIZED`
  and ANGLE logs:
  `Internal Vulkan error (-3) ... external/angle/src/libANGLE/renderer/vulkan/vk_renderer.cpp`.
- The payload's only Vulkan HAL is `/vendor/lib64/hw/vulkan.ranchu.so`; symbols
  show it is gfxstream/goldfish (`GoldfishAddressSpaceBlock`,
  `gfxstream::vk::VkEncoder`), which requires emulator/goldfish kernel devices
  absent on the native host. No software Vulkan ICD is present in the payload.

### Why host Mesa/NVIDIA libraries cannot simply be reused

The host provides glibc EGL/Mesa/NVIDIA libraries and host SwiftShader copies
(glibc). Android 17 processes are Bionic x86_64; ELF interpreter, libc, C++
runtime and symbol/ABI expectations differ. Loading host glibc graphics libraries
into Bionic processes is not a supported route and violates the target-domain
boundary. A Bionic-target renderer/ICD must be built for the Android closure
(from pinned source or AOSP/Soong build), not borrowed from host /usr/lib.

## Phase 2 update: SwiftShader built and selected by framework libvulkan

The Bionic x86_64 SwiftShader ICD (`vulkan.pastel.so`, AOSP
`external/swiftshader` `android-17.0.0_r2`: annotated tag object
`612a16bff02042e51d6bb154dfd4107d43ed876f`, peeled source commit
`f9352b434124feae657abb9bd59ff81223ece1ef`) is built by
`scripts/phase2/build-swiftshader.sh [--stage]` from the locked commit and the
ordered patch `android/patches/external-swiftshader/0001-cmake-android-bionic-build.patch`.
The script verifies the patched Git tree
`a0c3de6c386f7f0401b0090354f22cb4b9fdfe20`, patch-series and patched-diff
SHA-256 `54862dec6ef3d7913e052d55e09bd3669370646e65b741bfdcc6e2a364c58f92`,
builds with NDK r30/CMake/ninja, links against the pinned payload
`libnativewindow`/`libsync` for platform-internal symbols, and writes
provenance/SHA-256 into `.phase2-work/build-swiftshader/`. Two clean runs
(run3/run4) produced byte-identical output, SHA-256
`297b7c1efb2569e655f8a2cfc1e5f7924faab0044933991a902903a755ebb412`
(122,492,752 bytes, BuildID `e3bfedfbf0f2f04a29297f7809de682b452eb964`),
staged in the dev overlay under `/system/lib64/hw/` and `/vendor/lib64/hw/`.
An earlier manual build artifact (SHA-256
`6e8b544fe88b1c0d8b782e79a49b7826cba345e165bab1cd9f98a39ac59579e8`,
BuildID `d1896b1e4cbec7fc87a15aae1d9b7ce1f36c96d4`, 880 bytes larger) had the
same SONAME, NEEDED libraries and required exported/versioned-undefined
symbols; the cause of the byte difference was not fully identified and the
script-built artifact is the reproducible one. Build log:
`docs/phase-2/logs/swiftshader-build.log`. This is a dev-only NDK build
(blocker B8), not the release AOSP/Soong build.

Two production-runtime probes now pass/record the next gate:

- **Framework loader probe:** with the production property service's new
  configured boot property `ro.hardware.vulkan=pastel`, genuine
  `/system/lib64/libvulkan.so` enumerates one physical device:
  `SwiftShader Device (Subzero)` type 4, API 1.3.0, vendor `0x1ae0`, device
  `0xc0de`. Log: `docs/phase-2/logs/b1-vulkan-probe-swiftshader.log`.
- **Direct ICD probe:** bypassing the loader, direct
  `vk_icdGetInstanceProcAddr` -> `vkCreateInstance` -> `vkCreateDevice` and
  queue creation succeed in production `andlinkd`. Log:
  `docs/phase-2/logs/b1-swiftshader-icd-probe.log`.
- **ANGLE after SwiftShader:** direct `libEGL_angle.so` `eglInitialize` no
  longer fails with Vulkan error -3, but blocks inside `android::waitForAllocator()`
  -> `AServiceManager_isDeclared()` -> `defaultServiceManager()` waiting for
  the graphics allocator service through the service manager. A host gdb
  backtrace confirms the main thread is in `WaitForProperty`/Binder service
  manager initialization while SwiftShader worker threads are idle. Log:
  `docs/phase-2/logs/b1-angle-swiftshader-wait-allocator.log`. With the
  production servicemanager + hwservicemanager now running, a later retest
  gets past `waitForAllocator` (servicemanager resolves
  `android.hardware.graphics.allocator.IAllocator/default` and
  `android.hardware.graphics.composer3.IComposer/default` in the device VINTF
  manifest) and then aborts in `GoldfishAddressSpaceHostMemoryAllocator`
  trying to open the absent `/dev/goldfish_address_space` used by the payload
  emulator mapper `mapper.ranchu.so` (log:
  `docs/phase-2/logs/b1-angle-services-allocator.log`). This confirms the next
  concrete dependency chain for SF/DisplayManager graphics: genuine
  servicemanager/hwservicemanager (running) -> host-compatible graphics
  allocator/mapper/composer HAL -> ANGLE/SF.

Configured `[session] boot_properties` (validated name/value/type, trusted
seed before tasks, control properties rejected) is the production mechanism
for device boot/early-init properties until the AOSP init rc engine exists.
No fake SurfaceFlinger/DisplayManager/composer/allocator is used.

## Viable implementation route (next B1 work)

1. **Bionic software Vulkan/GLES renderer:** build a Bionic x86_64 Vulkan ICD
   from pinned source (candidate A: SwiftShader with Reactor Subzero/LLVM;
   candidate B: Mesa lavapipe/llvmpipe/softpipe + EGL/GLES for Android) using
   the NDK/AOSP toolchain, and install it under the appropriate
   `/vendor/lib64/hw/vulkan.<tag>.so` / EGL driver path. ANGLE or Mesa EGL then
   gives SurfaceFlinger/RenderEngine a valid EGLConfig and GLES context.
   SwiftShader is built reproducibly from the pinned patch series (see update
   above); the host-compatible allocator/mapper/composer HAL is still pending
   (B1/B7).
2. **Real allocator/composer HAL for the host:** replace the emulator
   minigbm/ranchu composer dependency with a genuine Android HAL implementation
   for our runtime: AIDL `IAllocator` + gralloc4 mapper backed by memfd/shared
   memory graphic buffers, and AIDL `IComposer` implementing display
   create/validate/present/VSync with buffers transferred over the planned
   brokered IPC/FD path to the host Wayland client. This is a real HAL (not a
   fake SurfaceFlinger/DisplayManager), written in an upstream-compatible
   language (C++/Rust for Bionic), built from pinned source.
3. Only after 1+2: run genuine SurfaceFlinger through `andlinkd`, verify
   `SurfaceFlingerAIDL` registration, DisplayManagerService completion,
   virtual display creation, frame production and pixel validation; then wire
   Wayland `xdg_toplevel` presentation.

## Acceptance not yet met

None of the B1 acceptance criteria are met yet: SurfaceFlinger does not start in
production runtime, no AIDL registration, no DisplayManagerService
initialization, no virtual display/frame transfer/pixel validation, no Wayland
window. B1 stays OPEN until those genuine tests pass.
