# Droidloom optimization gap audit for DroidLayer

**Reference repository:** `/home/torchi/Projects/droidloom`, commit `e5746b5` ("Package release 73")
**Target repository:** `/home/torchi/Projects/DroidLayer`, commit `1ffde44` (current target tree, including its desktop-pruning, SystemUI, and network compatibility scripts at audit time)
**Audit date:** 2026-12-28
**Deliverable:** this report only; no target source files, scripts, packages, or tests were modified.

## Scope and method

This audit compares Droidloom's runtime optimizations with the current DroidLayer (`droidlayer`) tree, with priority on:

1. cold-start/boot time to a usable Android session,
2. idle memory, process count, and background CPU,
3. filesystem/footprint reduction without breaking genuine Android 17 x86_64 runtime compatibility, and
4. host/guest integration that can be tested with `scripts/perf-baseline.py`.

The audit is read-only. It did not run a build, boot, or benchmark. Runtime benefits are therefore labelled **verified from source**, **claimed by Droidloom documentation**, or **hypothesis for this target**. Droidloom's own `docs/latency-opportunities.md` explicitly separates confirmed items from hypotheses and notes that it has no device numbers; its product README claims about approximately 1 s desktop boot, 5 s mobile boot, and 1.5 s Snapdragon boot are vendor/hardware claims and are **not verified on this target's GTX 1650/KWin environment**.

The target baseline in `docs/performance-baseline.md` records an earlier tree state. It is still useful for scale: **11.501 s** to `sys.boot_completed=1`; all 33 configured tasks requested within about 130 ms; 93 processes and **1884.5 MB PSS** / 1381.1 MB USS settled idle; 2014.6 MB PSS at +5 s; 48 zygote children; 7-8 GPU server children at 347.7 MB PSS; the input-bridge JVM at 49.2 MB PSS; `system_server` at about 220.3 MB PSS; `BOOT_COMPLETED` broadcast 24 s after the boot milestone; and warm F-Droid launch at 985 ms `TotalTime`, 1.093 s CLI request time, and 1.338 s presenter time (`docs/performance-baseline.md:42-113`). Recent target commits have already changed parts of that state, so each item below records current-tree evidence separately from the baseline.

### Genuine-Android constraint and exclusions

Every recommendation assumes a genuine Android 17 x86_64 Bionic/linker, ART, PackageManager, ActivityManager, zygote, SystemUI/framework services as appropriate, and real InputManager/SurfaceFlinger paths where those features are used. The audit does **not** recommend Droidloom's crate/daemon code, its GPU-forwarding code beyond the already-adapted `android/gpu/forward`, VM/QEMU/container boot, ARM translation/Teto, JVM/DEX translation, a fake Android framework, permissive SELinux shims, production LD_PRELOAD, a no-op harness, X11/XWayland, or host `sudo`/package installation. Explicit exclusions and near-misses are listed in the final section.

## Ranked summary for DroidLayer in 2026

Ranking is by expected impact on the target's stated goals, weighted by implementation risk. "Impact" is an engineering estimate (hypothesis) until measured on the target.

| Rank | Optimization | Area | Target status | Expected impact | Confidence / effort |
|---:|---|---|---|---|---|
| 1 | Genuine Android init second stage with service readiness/dependency ordering | Boot | Absent | High for cold-start structure and reliability | Medium confidence; high effort |
| 2 | Remove/defer remaining boot persistent processes and boot receivers (phone/Bluetooth/Vending, optional GMS) | Process/memory | Partial | High for idle process count, PSS, and boot interference | Medium-high confidence; medium effort |
| 3 | Dexopt speed defaults plus post-boot catch-up without reset | Boot/app startup | Absent | High for installs/updates and post-boot foreground contention | Medium confidence; low-medium effort |
| 4 | EGL multi-file cache, Mesa/ANGLE shader-cache patches, HWUI hint sessions and power policy | GPU/launch | Absent | Medium-high for game/app warm launch and frame pacing | Property parts high confidence; source patches unverified |
| 5 | Replace APEX LD_PRELOAD with bind-mount/classpath projection | APEX/filesystem | Absent (preload present) | Medium-high for compatibility and maintainability; modest boot effect | Medium confidence; medium effort |
| 6 | SurfaceFlinger direct/idle/frame-stat/release-fence tuning (selective subset) | GPU/presenter | Absent/partial | Medium for GPU idle memory, launch, and frame latency | Low-medium confidence; high effort |
| 7 | Native input timestamps, coalescing/frame batching, receiver priority, and removing the JVM input bridge | Presenter/input | Partial (JVM bridge replaced by native helper) | Medium for touch/interaction latency; JVM bridge PSS removed | Medium confidence; high effort |
| 9 | Systemd/user-unit socket activation, delegation, and OOM policy | Lifecycle/daemon | Absent/partial | Medium for host idle memory and containment; reliability | Medium confidence; low-medium effort |
| 10 | CPU placement, background scheduling, and wake-alarm/health/connectivity cleanup | Memory/CPU/power | Absent/partial | Low-medium for idle CPU and frame consistency | Medium confidence; medium effort |
| 11 | LMKD protocol compatibility endpoint | Process/memory | Absent (stock lmkd present) | Low-medium; primarily architectural/compatibility | Low confidence on benefit; low-medium risk |
| 12 | On-demand session and idle shutdown | Lifecycle | **Present** | Already a major memory win; tune rather than reimplement | Verified in source |
| 13 | Presenter-before-activity, shm prewarm, launcher cache, no blind sleeps, netd iptables skip, mobile SystemUI/wallpaper fix, desktop app pruning | Multiple | **Present** | Already realized or partially realized | Verified in current tree |

## 1. High-impact cold-start and boot

### 1.1 Genuine Android init second stage with readiness and dependency ordering

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/device/droidloom_x86_64/droidloom_x86_64.mk:37-69` ships `droidloom-framework-init`; `android/framework/droidloom-window-policy/droidloom-framework.rc:1-100` defines early-init/post-fs-data/triggers/services; `android/framework/DroidloomFrameworkStartup.java` implements WindowManager/ActivityTaskManager readiness handshake; `android/init-compat/0001-droidloom-cell-namespace.patch:1-220` adapts Android's second-stage init to the cell-relative `/system/bin/init` path and avoids redundant APEX namespace cloning. |
| Mechanism | Instead of a Rust daemon spawning 33 configured programs directly, Android's real init executes rc triggers, service classes, and dependency ordering; framework readiness is signalled through properties/sockets before dependants proceed. The init patch preserves the already assembled namespace and re-execs the guest init path rather than rewriting host-global ASLR sysctls. |
| Claimed benefit | Droidloom documents faster order-controlled bring-up and early service completion as part of its cell boot path; exact boot improvement is not quantified in `docs/latency-opportunities.md`. **Unverified on target.** |
| DroidLayer status | **Absent.** Target `crates/droidlayerd/src/main.rs` spawns tasks from `packaging/droidlayer-config.toml.in`; the baseline records all 33 tasks requested within about 130 ms (`docs/performance-baseline.md:44`). There is no Android init second-stage service graph in the target tree; `android/launcher/SystemServerLauncher.java` is a launch helper, not an init replacement. |
| Concrete adaptation | Run genuine Android init inside the private cell mount namespace using a minimal generated rc (or the existing task list translated to services), with real Android property/service semantics. Add explicit readiness gates for binder, servicemanager, SurfaceFlinger, system_server, and package manager instead of relying on fixed task order. Keep `droidlayerd` as supervisor/lifecycle owner. Do not copy `libdroidloom_selinux_compat` as a permissive shortcut: resolve real SELinux policy/context requirements or keep the target's existing genuine policy scope. Validate namespace/reexec behavior against the target kernel and mount layout before replacing the current direct-spawn path. |
| Caveats | This is the largest structural refactor in the report and could regress startup if every rc service becomes synchronous. Land it behind a config switch and compare task-completion timestamps and `sys.boot_completed=1` with `scripts/perf-baseline.py`. |

### 1.2 Quiet early-init logging

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/framework/droidloom-window-policy/droidloom-framework.rc:4-5`: `on early-init` sets `loglevel 4`. |
| Mechanism | Suppresses Android init/early service informational logging that otherwise floods the host journal; warnings/errors remain. |
| Claimed benefit | Droidloom's rc comment says service/cgroup bookkeeping otherwise runs to thousands of lines per boot. **Verified as intent; time/memory benefit unverified.** |
| DroidLayer status | **Absent** as an Android init setting; target does not run init. `droidlayerd` has its own logging. |
| Concrete adaptation | Apply only when Android init from 1.1 is adopted; also set an appropriate log level for early generated rc services. Keep a verbose mode for diagnostics. |
| Caveats | Primarily avoids journal/IO noise; do not expect a large boot-time delta. |

### 1.3 Speed dexopt on install/bulk and post-boot catch-up compilation

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/framework/droidloom-window-policy/droidloom-framework.rc:11-21` sets `pm.dexopt.install`, `install-fast`, `install-bulk`, downgraded variants, and `pm.dexopt.bg-dexopt` to `speed`; lines 72-82 define the oneshot service `droidloom-app-optimize` running `/system/bin/cmd package compile -m speed -p PRIORITY_BACKGROUND --primary-dex -a` from `sys.boot_completed=1` (lines 94-97). `android/device/droidloom_x86_64/droidloom_x86_64.mk:84-85,113` enables `dex2oat64` / `ro.zygote=zygote64`. `docs/BUILDING.md:765-792` documents speed filter for installs/updates/bulk restores and explicit catch-up after boot. |
| Mechanism | Forces full AOT (`speed`) for installs/bulk operations and reconciles preloaded/existing apps after boot without `-f` or `--reset`, so valid artifacts are reused. Avoids the usual background job waiting for phone-style screen idle. |
| Claimed benefit | Droidloom documentation describes improved app startup and avoidance of the idle-gated optimization gap; it warns of tradeoffs in install time, storage, and CPU. **Unverified on target; no local dexopt timing exists.** |
| DroidLayer status | **Absent.** Target `packaging/droidlayer-config.toml.in` has basic `[session] boot_properties` at line 16, but a tree search for dexopt-related settings outside classpath definitions found no `pm.dexopt.*`, `dex2oat64`, or catch-up compile service. |
| Concrete adaptation | First set the six `pm.dexopt.*` properties plus `ro.zygote=zygote64` party only where the target's ART/system image expects 64-bit-only zygote; verify `dex2oat64` exists in the target bundle. Add a delayed, low-priority post-`sys.boot_completed` oneshot that runs the same non-reset compile command through a genuine `cmd package`/package-manager path, never concurrently with first app launch. Gate it on charger/CPU-idle policy for battery or thermal sensitivity. |
| Caveats | Full speed compilation can increase install time, disk use, and post-boot CPU/IO. Do not run it synchronously before `sys.boot_completed=1` without measuring; the target baseline already has 24 s of post-boot broadcast activity. Reproducible build should pin the exact filter and verify with `getprop pm.dexopt.install` and ART dump tooling. |

### 1.4 Framework boot side-effect and wake-alarm patches

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/framework/0008-droidloom-skip-absent-virtualization.patch`, `0011-droidloom-no-boot-brightness-override.patch`, `0012-droidloom-host-wake-alarms.patch`, `0013-droidloom-host-owns-low-battery.patch`, `0014-droidloom-non-wakeup-widget-alarms.patch`, `0017-droidloom-client-windowing-mode.patch`; also `android/aosp-patches/0003-connectivity-offline-rcu.patch` and `0039-health-loop-no-wake-alarm.patch`. |
| Mechanism | Avoids probing/launching absent virtualization (AVF), skips phone-style boot brightness changes and battery-state ownership, makes host wake-alarm handling respect alarm-clock semantics, treats widget alarms as non-wakeup where appropriate, and stops health/connectivity loops from arming wake alarms in an offline host-network namespace. |
| Claimed benefit | Fewer boot-time retries, denied service starts, and wakeups; exact impact is **not quantified and unverified**. |
| DroidLayer status | **Partial.** Target has its own framework patches in `android/patches/frameworks-base/` including `0002-deliver-fallback-alarms-via-delivery-tracker.patch`, `0004-hide-system-bars-for-desktop-windows.patch`, and `0005-do-not-wait-for-absent-systemui-wallpaper-at-boot.patch`; it does not have a tree-level equivalent of the Droidloom AVF/brightness/battery/wake-alarm patches. Target's current `android/patches/patch-guest-network.sh` already skips netd iptables/BPF privileged paths in the host network namespace, so parts of Droidloom's connectivity compatibility are already covered differently. |
| Concrete adaptation | If target owns/rebuilds framework classes, port only the side-effect patches that match target hardware semantics: skip absent AVF probing, avoid boot brightness override, and make alarm/battery ownership match the host. For health/connectivity, first verify whether the target's example health HAL and offline network path arm alarms. Keep changes as narrow AOSP patches with tests, not broad framework replacement. |
| Caveats | Several of these are Droidloom product policy choices, not universal optimizations. Do not copy phone-specific behavior blindly; genuine Android apps may expect real alarm/battery broadcasts. Measure wakeup counts and boot timeline before/after. |

## 2. Process, service, and memory

### 2.1 Remove or defer remaining persistent boot processes and receivers

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/device/droidloom_x86_64/droidloom_x86_64.mk` product package set avoids shipping the full handheld app mix; `android/framework/droidloom-window-policy/droidloom-framework.rc:94-97` gates optional setup/optimization after boot; `android/framework/SystemUIService.java` is a minimal system UI service replacement in Droidloom's framework layer. |
| Mechanism | Reduce always-on processes and boot broadcasts so an idle desktop session does not run phone/Bluetooth/launcher/store background services. |
| Claimed benefit | Droidloom's desktop profile is designed around a minimal UI surface and fewer resident services; its public docs claim low-resource desktop boot. **No per-process PSS comparison is documented; unverified for target.** |
| DroidLayer status | **Partial.** Target `android/patches/patch-guest-desktop.sh:33-85` already removes Launcher3QuickStep, MultiDisplayProvider, QuickSearchBox, Calendar, Camera2, DeskClock, Gallery2, Music, PhotoTable, messaging, LatinIME, BasicDreams, Contacts/Dialer/providers, Telephony/SIM/IMS/cellbroadcast apps, and handheld apps; `android/patches/patch-guest-systemui.sh:58-67` removes mobile SystemUI and its overlays. However `docs/performance-baseline.md:48-60` still reports `com.android.phone` and `com.android.bluetooth` persistent restart loops, `BOOT_COMPLETED` broadcast at 24 s, and extra Vending processes; raw package removal did not eliminate all framework-driven persistence. |
| Concrete adaptation | Identify the remaining services/receivers with `dumpsys activity processes`, `dumpsys package`, and boot event logs. For a desktop-only profile, disable nonessential components/packages through genuine PackageManager/overlay mechanisms (for example removing optional Bluetooth/telephony/store packaging only where framework dependencies stay satisfied, or disabling only their persistent components and boot receivers). Defer optional store/account/GMS work until first use rather than deleting classes required by other apps. Keep genuine `system_server`, zygote, binder, SurfaceFlinger, PackageManager, ActivityManager, and input paths intact. |
| Caveats | Telephony/Bluetooth removal can break apps that expect those features; make this a profile choice and document it. Removing a package's APK while leaving framework services bound to it can create the same restart loop seen in the baseline. Do not remove bootclasspath jars or framework providers required by genuine Android. |

### 2.2 LMKD compatibility endpoint instead of a full LMKD? (conditional)

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/lmkd-compat/droidloom-lmkd-compat.rs:1-107`: accepts bounded fixed-width LMKD control packets, handles `LMK_GETKILLCNT=4`, `LMK_UPDATE_PROPS=7`, `LMK_BOOT_COMPLETED=10` (lines 20-39), inherits the init-created socket (lines 56-78), returns zero-valued success replies, and never sends a signal; line 75-77 notes `SOCK_SEQPACKET` support via an inherited descriptor. |
| Mechanism | Gives ActivityManager a live LMKD control socket while delegating actual memory policy to the enclosing runtime/host. |
| Claimed benefit | Droidloom presents it as a development-only, non-killing compatibility endpoint (module doc lines 1-7). Its performance benefit is **unproven**; it may avoid stock LMKD wakeups/state, or simply reduce memory-policy compatibility. |
| DroidLayer status | **Absent; stock lmkd is used.** `packaging/droidlayer-config.toml.in` configures stock `/system/bin/lmkd` around lines 81-87. |
| Concrete adaptation | Not a first-choice optimization for genuine Android memory behavior. If evaluated, first confirm whether stock LMKD is actually costly in target traces; only replace it if the target runtime supplies host cgroup/OOM killing and lifecycle policy that preserves real memory-pressure behavior. Reuse the protocol framing concept but verify the target bundle's stock LMKD protocol version and socket ownership. |
| Caveats | Droidloom's endpoint deliberately never kills processes. Copying that behavior into production can turn Android low-memory reclaim into host OOM kills or app failures. Keep `lmkd` unless measured benefit and memory policy are both proven. |

### 2.3 CPU placement, background scheduling, and systemd containment

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/surfaceflinger/0009-droidloom-cpu-placement.patch` and `0014-droidloom-task-work-gate.patch`; `android/aosp-patches/0014-mesa-background-cpu-placement.patch` (Mesa queue uses `SCHED_BATCH`/minimum priority, environment `MESA_BACKGROUND_CPUS`/`MESA_BACKGROUND_CPUSET`); `docs/architecture.md:930-977` documents CPU placement and notes that app-process transitions can override cpuset; `docs/architecture.md:979-1039` documents HWUI hint-session floors. |
| Mechanism | Place compositor/background GPU queues on suitable host CPUs, lower background scheduling class, and translate UI hint sessions into CPU utilization floors so interactive frames get timely CPU without running all Android processes at full priority. |
| Claimed benefit | Better frame pacing and reduced background CPU contention; Droidloom docs describe it as an energy/performance balance. **Unverified on target; exact CPU/memory numbers absent.** |
| DroidLayer status | **Partial/absent.** Target `crates/droidlayer-sandbox/src/cgroup.rs` creates and delegates a cgroup v2 hierarchy for process placement but does not configure CPU controller weights, cpuset placement, or scheduling hints. Target has no `MESA_BACKGROUND_CPUS` usage and no Droidloom power HAL hint-session implementation. |
| Concrete adaptation | Start with low-risk host-level scheduling for the GPU forwarder and background helper processes (batch/nice plus cpuset avoid-efficiency-core policy if the host topology warrants it), while leaving Android processes on default CFS. Then test per-queue Mesa patches only if target controls Mesa source/binaries. If implementing hint sessions, use the genuine Android power HAL AIDL contract and validate against ART/UI thread utilization; do not fake the framework side. |
| Caveats | Droidloom docs themselves note cpuset overrides by app lifecycle. Over-constraining x86_64 apps to a small CPU set can hurt single-thread performance. Measure with `pidstat`, `perf`, and frame timelines before widening. |

## 3. Filesystem, APEX, and app pruning

### 3.1 APEX bind-mount and classpath projection instead of LD_PRELOAD

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/runtime/droidloom-classpath-wrapper/src/main.rs:13-171`: `DERIVE_CLASSPATH` calls the real `/apex/com.android.sdkext/bin/derive_classpath` after validating a root below `/droidloom`, creating/binding `/apex/<module>` and versioned aliases (lines 139-146), applying bounded `--file-override` binds (lines 148-151), and touching `/apex/apex-info-list.xml` mtime to invalidate libvintf's cached manifest (lines 152-162); `bind()` is at lines 173-190. `android/apex-compat/README.md` documents the read-only projection of `com.android.virt`, patched `netbpfload`/`libservice-connectivity` overrides, and delegation of classpath generation to Android's own binary. |
| Mechanism | Projects minimal compatibility APEX content with read-only, nosuid, nodev bind mounts inside the cell namespace and lets stock `derive_classpath` consume it, avoiding missing-APEX/HAL retries and avoiding an LD_PRELOAD hook in each Android process. |
| Claimed benefit | Droidloom documentation claims fewer lazy HAL retries, compatibility with a partial APEX set without building images, and a cleaner boot path; **runtime benefit is unverified on target.** |
| DroidLayer status | **Absent as a bind-mount design; development preload exists.** Target `packaging/droidlayer-config.toml.in` invokes `libdroidlayer_apex_mounts_preload.so` for `apexd` (around lines 156-165, as shown by the config dump: `env = { LD_PRELOAD = ... }`), and previous investigation found keystore/vold preload usage in config/scripts. `crates/droidlayer-sandbox/src/session.rs` already performs mount-namespace bind mounts for `/system`, `system_ext`, `product`, `vendor`, `/apex`, `/linkerconfig`, and `/data`, so the namespace primitives exist. |
| Concrete adaptation | Move APEX projection into the sandbox setup before zygote/apexd start: assemble the minimal read-only projection under a target-owned path, bind it and its versioned aliases onto `/apex`, apply bounded file overrides only for explicitly named files, enforce `MS_RDONLY | MS_NOSUID | MS_NODEV`, and touch `apex-info-list.xml` after projection. Then continue to use stock `apexd`, stock `derive_classpath`, and package manager verification. Remove the APEX preload only after boot, `apex-info-list`, classpath, and app install tests pass. |
| Caveats | APEX metadata consistency and SELinux labels/mount propagation are sensitive. APEX changes need a boot test matrix, and target's preload should not be extended as the long-term fix. This is also a compatibility/maintainability win more than a proven boot-time win. |

### 3.2 Further pruning of APK/asset footprint

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/device/droidloom_x86_64/droidloom_x86_64.mk:13-33` builds only the vendor image and disables system/system_ext/product/userdata/ramdisk/boot images; lines 37-69 select a minimal vendor package set; `android/framework/SystemUIService.java` and minimal desktop UI replace phone UI. |
| Mechanism | Avoid shipping full Android phone/desktop app payloads and unnecessary image copies; keep a smaller vendored product surface and smaller active app set. |
| Claimed benefit | Droidloom's product is explicitly vendor-only paired with pinned official x86_64 partitions, reducing its own build payload and active surface. **Disk/scan savings are unverified for target.** |
| DroidLayer status | **Partial.** Target `android/patches/patch-guest-desktop.sh:33-85` and `android/patches/patch-guest-systemui.sh:58-67` already remove the handheld app set and mobile SystemUI; `scripts/install-system.sh` and packaging stage a prebuilt bundle. Target stages a prebuilt system image `CE2A.260420.051.A3` (revision 6). |
| Concrete adaptation | Measure bundle size and package scan/boot cost by directory; remove only files proven unreferenced by package manager/framework (for example unused overlays, sample apps, discretionary media, non-default locale/theme resources if the packaging pipeline supports it). Keep bootclasspath jars, permission XML, VINTF manifests, APEX metadata, and any APK referenced by a service. Keep pruning limited to files proven unreferenced by Android's package manager and framework. |
| Caveats | Deleting APKs can leave orphaned components that trigger repeated starts; deleting resources can break apps at runtime. Always verify with package scan, boot logs, and representative app installs/launches. |

## 4. GPU, presenter, and input

### 4.1 EGL multi-file shader cache and ANGLE/Mesa shader-cache fixes

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/device/droidloom_x86_64/droidloom_x86_64.mk:94-108,111,117`: `ro.egl.blobcache.multifile=true`, `multifile_limit=1073741824`, `multifile_entry_limit=65536`; comment explains Mesa single-file cache is 2 MB and multi-file keeps up to 1 GiB per app; also `android/aosp-patches/0023-egl-multifile-cache-value-size.patch`, `0028-mesa-android-app-shader-cache.patch`, and `0029-angle-save-program-without-waiting.patch`. |
| Mechanism | Keeps compiled shader/program caches across app launches with larger value/entry limits and avoids blocking program saves. |
| Claimed benefit | Droidloom comments describe avoiding full shader recompilation on every game start. **Strong code rationale, but no measured target data.** |
| DroidLayer status | **Absent.** Search of the target tree for `blobcache`, `use_hint_manager`, and `egl.*cache` found no equivalent boot properties; `packaging/droidlayer-config.toml.in` line 16 boot properties and current config include graphics settings such as `ro.hardware.egl=angle` but no EGL blob-cache limits. Target does not ship Mesa/ANGLE source patches under its `android/patches/` tree (only a SwiftShader build patch is present). |
| Concrete adaptation | Test the property-only EGL blob-cache settings with the target's existing EGL stack before changing binaries: verify which EGL implementation is actually active and whether the property names are honored. If the target bundles its own ANGLE/Mesa source, port the non-blocking save and cache-management fixes selectively. Clear the cache on driver upgrades and bound per-app disk usage. |
| Caveats | A 1 GiB per-app limit can bloat `/data`; choose a smaller limit for the target and monitor. Wrong cache keys across driver upgrades can serve stale shaders; the Mesa revision/identity patch (`0024-mesa-ir3-cache-source-identity.patch`) is relevant if that stack is adopted. Unverified property names on target's graphics stack. |

### 4.2 HWUI hint sessions, power HAL utilization floors, and background GPU scheduling

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `droidloom_x86_64.mk:108`: `debug.hwui.use_hint_manager=true` with comment that HWUI reports frame work to hint sessions and Droidloom's power service converts them to UI/RenderThread utilization floors; `droidloom_x86_64.mk:44`: `android.hardware.power-service.droidloom`; `docs/architecture.md:979-1039` hint floor table; `android/aosp-patches/0014-mesa-background-cpu-placement.patch`. |
| Mechanism | Use Android's genuine HWUI hint-session protocol to raise CPU capacity for active UI/RenderThread work, while background Mesa queues are batch/low priority. |
| Claimed benefit | Smoother frame pacing and less background CPU interference; **unverified and hardware-dependent.** |
| DroidLayer status | **Absent.** Target config has no `debug.hwui.use_hint_manager`; target uses an example power HAL service (`packaging/droidlayer-config.toml.in:147-154`); no hint-session implementation or Mesa background-placement env was found in `crates/` or `android/`. |
| Concrete adaptation | First measure whether target FrameTimeline/UI jank exists and whether CPU is the bottleneck. Property-only `debug.hwui.use_hint_manager=true` can be trialled safely if the target power HAL accepts hint sessions; otherwise implement a real AIDL power hint-session endpoint in a target-owned HAL, backed by host cgroup/CPU controls. Apply background scheduling only to background GPU queues, not foreground rendering. |
| Caveats | Hint floors are not a substitute for fixing lock contention; over-eager floors raise idle power. Droidloom's architecture notes that Android process transitions can override cpuset state, so verify on target's Android 17 behavior. |

### 4.3 SurfaceFlinger frame/idle/release-lane tuning (selective subset)

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/surfaceflinger/0008-droidloom-release-fences.patch`, `0009` CPU placement, `0011` async layer commits, `0012` async imports, `0013` lazy render targets, `0014` task work gate, `0016` frame timing, `0017` bufferless bootstrap, `0022` early durations follow late, `0023` read switches once, `0031` layer damage, `0032` frame lanes, `0033` BLAST frame lanes, `0041-droidloom-render-engine-on-demand.patch`, `0042-droidloom-idle-composition-targets.patch`, `0043-droidloom-frame-statistics-off.patch`, `0047-droidloom-lane-vsync.patch`, `0048-droidloom-lane-present-times.patch`, `0049-droidloom-widget-frame-lanes.patch`. `docs/architecture.md` describes direct scanout, explicit fences, frame timelines, and idle behavior. |
| Mechanism | Reduces SF-side work and late fences by reading persistent switches once, stopping frame statistics when not needed, creating RenderEngine only on first draw and stopping after ten seconds, idling composition targets when nothing changes, retaining/importing buffers efficiently, and using per-app release lanes/frame timelines to avoid head-of-line blocking. |
| Claimed benefit | Droidloom documentation claims lower compositor overhead, better frame latency, and lower idle GPU memory. **No device numbers in `docs/latency-opportunities.md`; unverified on target.** |
| DroidLayer status | **Absent/partial.** Target's presenter is a native Wayland integration around the genuine SurfaceFlinger/composer HAL (`crates/droidlayerd/src/presenter.rs`, `android/graphics/composer_service.cpp`); baseline already demonstrates presenter-before-activity, shm prewarm, and launcher cache in recent target commits `f611030`/`54874ab`, but tree search found no SF frame-statistics-off, render-engine-on-demand, idle-composition-target, or per-app release-lane implementation. Target's composer uses fixed 60 Hz composition (`android/graphics/composer_service.cpp:170`, `kVsyncPeriodNs=16666667`) rather than host-refresh lane timing. The target currently uses the SurfaceFlinger binaries supplied by its system image. |
| Concrete adaptation | Prioritize a small subset with measurable, low-risk effects: (a) verify whether SF frame statistics can be disabled by a supported property/config and measure idle CPU; (b) if target owns SurfaceFlinger build, port on-demand RenderEngine and idle composition targets; (c) evaluate release-fence/frame-lane changes only after render path correctness and explicit-sync tests are in place; (d) consider host-refresh-aware frame scheduling in the presenter/composer path separately from deep SF changes. Avoid binary-patching SurfaceFlinger; prioritize supported configuration and target-owned presenter/composer changes. |
| Caveats | Droidloom's SF stack is deeply coupled to its direct scanout/Wayland protocol and native bridge, not a drop-in for target's presenter. Large risk of regressions in sync, buffer lifetime, and multi-window behavior. Effort high; benefit unverified on target. |

### 4.4 Native input path: hardware timestamps, frame batching, receiver priority, and removing the JVM bridge

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `docs/latency-opportunities.md` (touch hardware timestamps and receiver-thread priority are listed; clipboard selection gate can hold input up to 10 s; `wl_touch.frame` handling and one presenter loop are discussed); `android/surfaceflinger/0002-droidloom-task-input-token.patch`; `android/framework/0002-droidloom-routed-touch-configuration.patch`; Droidloom's native bridge/input architecture described in `docs/architecture.md` and `docs/gpu-forwarding.md` context. |
| Mechanism | Deliver Linux input timestamps end-to-end instead of "now", use Wayland touch frame boundaries/coalescing and a high-priority receiver thread, and avoid a JVM helper process on the hot input path. |
| Claimed benefit | Lower perceived touch/input latency and less pointer jitter; **Droidloom explicitly notes that some latency ideas remain hypotheses and lacks device numbers.** |
| DroidLayer status | **Partial; JVM input bridge replaced.** Target has native Wayland mouse/keyboard input, and the guest-side `android/input/InputBridge.java` Java/ART helper was replaced by the native Bionic C binary `android/input/droidlayer_input_bridge.c` (`system/bin/droidlayer-input-bridge`). It serializes genuine Android KeyEvent/MotionEvent Parcels and transacts directly with `IInputManager` over the NDK Binder API with no Java/ART/JNI runtime; its measured host RSS is about 4.5 MB instead of the old Java helper's 49.2 MB PSS. Wayland touch injection remains incomplete (README line 162), event timestamps are still captured at bridge handling time, and composer VSync is fixed at 60 Hz. |
| Concrete adaptation | Preserve `input_event` timestamps and Wayland touch frame markers in the presenter/native helper, inject through the genuine InputManager/InputDispatcher path with source metadata, raise receiver scheduling priority with measured bounds, batch/coalesce motion events per Wayland frame rather than per event, and handle clipboard selection transfer asynchronously so it cannot stall input. The JVM-removal portion is now implemented; remaining items are timestamps, touch parity, coalescing, receiver priority, and clipboard. |
| Caveats | Android input timing units, downTime consistency, secure/input-filter policies, and multi-display focus are easy to get wrong. Do not synthesize fake input at the framework layer; preserve InputManager's genuine dispatch/security pipeline. Removing the JVM bridge is a larger refactor than changing timestamps, so stage timestamp/coalescing fixes first. |

### 4.5 Already-present GPU/presenter integrations (do not copy Droidloom forwarding code)

| Field | Evidence and assessment |
|---|---|
| Droidloom source | Droidloom's GPU service is socket-activated and forks per Vulkan client (`packaging/systemd/user/droidloom-gpu.service` and `.socket`); `docs/gpu-forwarding.md`. |
| DroidLayer status | **Present in adapted form.** Target already has `android/gpu/forward/` for GPU forwarding, `android/graphics/` for graphics HALs, native Wayland presentation, and presenter-before-activity/shm prewarm in current `crates/droidlayerd/src/main.rs` and commits `f611030`/`54874ab`. Baseline shows 7-8 GPU server children at 347.7 MB PSS; that is a target performance question, not an invitation to copy Droidloom's forwarding code. |
| Concrete adaptation | Keep the adapted target implementation. If idle GPU child count is revisited later, do it as target-specific measurement and lifecycle work (for example avoiding unnecessary GPU server child forks while a session is active), not by importing Droidloom code. The user constraint explicitly prohibits copying GPU-forwarding code beyond the already-adapted `android/gpu/forward`. |
| Caveats | Any GPU child reduction must preserve real Vulkan/EGL semantics and sync-fence behavior. Record before/after PSS and GfxBench/app rendering tests. |

## 5. Lifecycle, daemon, and power behavior

### 5.1 Systemd socket activation, delegation, and OOM policy for auxiliary services

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `packaging/systemd/system/droidloomd.service:12-25`: `OOMPolicy=continue`, `Delegate=memory pids`, `DelegateSubgroup=supervisor`, `RuntimeDirectory=droidloom`. User units: `packaging/systemd/user/droidloom.service` is `Type=notify`, requires audio/GPU/device sockets, uses `ExecStartPre`/`ExecStartPost`/`ExecStopPost`, and has a non-X11 condition; `droidloom-audio.socket`, `droidloom-devices.socket`, and `droidloom-gpu.socket` activate services on demand; GPU service starts on first Android Vulkan client, forks per client, and prepares devices. |
| Mechanism | Defer helper/HAL services until a guest client connects, keep service processes in delegated cgroups under supervisor accounting, and let the unit survive child OOM kills rather than tearing down the whole Android cell. |
| Claimed benefit | Lower idle host process count/memory and more predictable recovery. **No measured target numbers.** |
| DroidLayer status | **Absent/partial.** Target `packaging/droidlayerd.service.in` is a simple `Type=simple` user/daemon unit with `Restart=on-failure`, `KillMode=mixed`, and no `OOMPolicy`, `Delegate`, runtime directory, or socket units. Target `crates/droidlayer-sandbox/src/cgroup.rs` already creates a delegated cgroup v2 hierarchy for the session, but `droidlayerd` itself launches GPU/audio/device helpers directly with the session rather than via per-service activation. |
| Concrete adaptation | Add socket activation for target helper services that can be deferred until first guest client (GPU forwarder, audio bridge, device/input helpers where feasible), using systemd user units or an internal supervisor readiness mechanism if the target must remain a single unit. Add `Delegate=memory pids` and an appropriate subgroup layout matching the existing cgroup code, and evaluate `OOMPolicy=` so an auxiliary helper OOM does not stop the entire Android session. Keep genuine Android HAL/service processes inside the cell managed by Android init/zygote once 1.1 exists. |
| Caveats | Socket-activated service startup can move cost to first use and must not block system_server/zygote readiness. `OOMPolicy=continue` can hide failures; pair with restart limits and health checks. Verify systemd version and user-session semantics on target packaging (no host package installation). |

### 5.2 On-demand session and idle shutdown (already present; tune only)

| Field | Evidence and assessment |
|---|---|
| Droidloom source | Droidloom's user units are socket-activated and its architecture keeps the runtime host as supervisor; Droidloom's documented desktop flow is focused on fast cell start and host-managed services rather than an explicit 10 s full-session shutdown policy in the inspected files. |
| DroidLayer status | **Present.** `crates/droidlayer-runtime/src/config.rs:37-56` defines `android_on_demand=true` and `idle_shutdown_ms=10_000` by default, with tests around lines 519-572; `crates/droidlayerd/src/main.rs` implements idle scheduling/grace/termination (`schedule_idle_shutdown` at line 897, `begin_idle_stop` at 923, `maybe_idle_shutdown` at 965, with timeout enforcement around 975-985). |
| Claimed benefit | Stopping the full Android session when no app window/operation remains releases the majority of idle memory; baseline settled idle memory of about 1.9 GB PSS is therefore not the steady state once on-demand is enabled. |
| Concrete adaptation | Do not reimplement this as a new gap. Instead measure the tradeoff: a 10 s idle timeout after the last window means a user returning after a short break may pay a fresh cold start (currently about 11.5 s baseline before further optimization). Consider an adaptive idle timeout based on measured boot cost, app window churn, and host memory pressure; expose it in config and log why the session stopped. |
| Caveats | A longer idle window consumes ~1-2 GB PSS while idle; a shorter one increases repeated-launch latency. Define success metrics for both "first cold boot" and "reopen after N seconds". |

### 5.3 Health/connectivity wake-alarm and offline RCU cleanup

| Field | Evidence and assessment |
|---|---|
| Droidloom source | `android/aosp-patches/0039-health-loop-no-wake-alarm.patch` (health loop uses `CLOCK_BOOTTIME` rather than `ALARM`, removes `EPOLLWAKEUP`/`WAKE_ALARM` capabilities); `0003-connectivity-offline-rcu.patch` (offline AF_KEY EAFNOSUPPORT handling, JNI/BPF paths). |
| Mechanism | Prevent health/connectivity loops from keeping the host awake or repeatedly retrying offline network paths in a host-network-namespace cell. |
| Claimed benefit | Fewer wakeups and log/CPU noise while idle. **Unverified on target.** |
| DroidLayer status | **Partial/absent.** Target has its own netd host-network patches (`android/patches/system-netd/0001-host-network-namespace.patch`, `0002-skip-iptables-restore-in-host-network-namespace.patch`, plus the target's `android/patches/patch-guest-network.sh` at audit time), which cover part of Droidloom's offline-network compatibility. Target does not have the Droidloom health wake-alarm or offline RCU patch equivalents in its patch tree. Target `packaging/droidlayer-config.toml.in` still grants `WAKE_ALARM` to `audioserver` and `BLOCK_SUSPEND`/`SYS_NICE` capabilities to audio services (lines 128-137), so capability tightening should be audited separately. |
| Concrete adaptation | If target builds the health HAL and connectivity stack from source, adapt the narrow wake-alarm/offline-connectivity fixes and test with suspend/wakeup counters. First inspect target's example health HAL wake behavior and current network-skip patches so work is not duplicated. |
| Caveats | Removing wake capabilities from services that genuinely need them can break audio/health functionality. Keep this behind measurements of wakeup count and idle CPU. |

### 5.4 Already-present target optimizations (confirmed, not gaps)

These target changes overlap Droidloom ideas or already solve baseline problems; they should be preserved and measured rather than re-proposed as missing work.

| Optimization | Target source evidence | Status and next step |
|---|---|---|
| Presenter-before-activity, shm prewarm, and launcher cache | Recent target commits `f611030` and `54874ab`; `crates/droidlayerd/src/main.rs` session/presenter lifecycle | **Present.** Keep; tune only if fresh baseline shows presenter or first-frame delay. |
| Removed keystore2/SurfaceFlinger blind sleeps | Target commit `a7a5347` | **Present.** Verify no new fixed sleeps are added in init/presenter work. |
| Mobile SystemUI removal and skipping absent-wallpaper boot wait | `android/patches/patch-guest-systemui.sh:58-67` removes SystemUI/overlays; lines 107-191 patch WindowManager's absent-wallpaper boot wait; target commit `0f01f41`; framework patch `android/patches/frameworks-base/0005-do-not-wait-for-absent-systemui-wallpaper-at-boot.patch` | **Present.** Re-measure boot after further pruning; do not duplicate the patch. |
| netd iptables/BPF host-network-namespace skip | `android/patches/system-netd/0001-host-network-namespace.patch`, `0002-skip-iptables-restore-in-host-network-namespace.patch`; `android/patches/patch-guest-network.sh` lines 63-97; target commit `a96a4f3` | **Present.** Covers part of Droidloom's offline-network compatibility; only add Droidloom's offline-RCU/health wake fixes if target still shows noise. |
| Desktop/handheld app and telephony bundle pruning | `android/patches/patch-guest-desktop.sh:33-85`; `android/patches/patch-guest-systemui.sh:58-67`; target commit `41d9c15` | **Present, partial coverage.** Remaining phone/Bluetooth/Vending boot persistence still needs component-level work (item 2.1). |
| Adapted GPU forwarding and graphics HALs | `android/gpu/forward/`, `android/graphics/` | **Present.** Do not copy Droidloom forwarding code; optimize only through target-specific measurements (item 4.5). |
| Delegated cgroup v2 session hierarchy | `crates/droidlayer-sandbox/src/cgroup.rs` | **Present/partial.** Process delegation exists; add CPU/OOM policy only where measured (items 2.3 and 5.1). |
| On-demand lifecycle and idle shutdown | `crates/droidlayer-runtime/src/config.rs:37-56`; `crates/droidlayerd/src/main.rs:897-985` | **Present.** Already a major idle-memory feature; tune timeout tradeoff (item 5.2). |

## 6. Rejected and non-applicable ideas

| Idea | Decision and reason |
|---|---|
| Vendoring Droidloom crates, `droidloomd`, native bridge, or its runtime Rust code | **Rejected.** Target has its own architecture (`droidlayerd`, sandbox/runtime crates, `android/gpu/forward`); import only design patterns and documented behavior, never copy crates/code. |
| Copying Droidloom GPU-forwarding code beyond `android/gpu/forward` | **Rejected by requirement.** Target's adapted GPU forwarding stays as-is; future changes are target-specific tests/fixes, not Droidloom code import. |
| VM/QEMU/container-based Android boot | **Rejected.** Target is a native host-integrated cell with genuine Android user-space, not a virtualized Android boot. Droidloom also describes a native cell rather than a VM; VM boot would violate latency/memory goals. |
| ARM translation / Teto | **Rejected.** Target is x86_64 Android 17; ARM translation changes compatibility semantics and is outside the genuine x86_64 runtime requirement. |
| JVM/DEX translation or non-ART execution | **Rejected.** Genuine Android 17 ART/package manager is required; Droidloom's speed dexopt uses real ART, not JVM translation. |
| Fake Android framework or no-op framework service replacement | **Rejected by requirement.** Droidloom's framework changes are patches on real AOSP classes/services; target must keep genuine framework behavior. |
| Permissive SELinux shim | **Rejected by requirement.** Do not copy Droidloom's `libdroidloom_selinux_compat` or broaden target's existing skip patches. Genuine SELinux policy/contexts or the existing scoped compatibility must be reviewed as part of Android init work. |
| Production LD_PRELOAD hooks | **Rejected by requirement.** Target's development APEX-mount preload and any keystore/vold preloads must not become production strategy; replace APEX preload with bind-mount/classpath projection (3.1) and keep remaining preloads development-only with a removal plan. |
| No-op harness or fake app launch stubs | **Rejected.** Performance must be measured with real Android apps/F-Droid, genuine init/zygote/system_server, and real rendering/input paths. |
| X11/XWayland or host display shim | **Rejected.** Target already uses native Wayland presentation; do not add X11/XWayland compatibility layers. |
| Host `sudo` or package installation requirements | **Rejected.** Recommendations must work with user-level packaging/install flows and existing dependencies; do not require host package changes. |
| Droidloom hardware-specific ARM/Qualcomm/MediaTek/Adreno/panfrost patches | **Not applicable.** Examples include `0016-mesa-turnip-hwui-queues.patch`, `0019-mesa-turnip-a722-no-bv.patch`, `0030-angle-qcom-motion-estimation.patch`, `0033-angle-qcom-framebuffer-fetch-noncoherent.patch`, `0035-angle-motion-vector-scale.patch`, and `0042-mesa-panfrost-g78-g710.patch`. Target is x86_64 on an NVIDIA GTX 1650/KWin host; revisit only if target ships matching hardware. |
| Droidloom's non-killing LMKD endpoint as an unconditional replacement | **Conditional/rejected as a default.** It is useful as design evidence for an LMKD-compatible socket, but disabling Android memory kills without a complete host OOM policy risks genuine app/runtime failures. Evaluate only with measured need and memory-policy equivalence. |
| Droidloom's vendor-only product layout as a direct copy | **Not directly applicable.** Target uses its own Android system/APEX bundle and packaging model. Reuse the selective-pruning principle, not the vendor product files. |
| Droidloom's claimed 1 s / 5 s / 1.5 s boots as target expectations | **Unverified vendor/hardware claims.** Do not use them as acceptance targets for this GTX 1650/KWin target. Compare against the target's own baseline and re-measure after each change. |

## 7. Suggested adoption order and measurement plan

1. **Baseline and instrumentation first.** Re-run `scripts/perf-baseline.py` on the current tree and record: time to `sys.boot_completed=1`, each task/service start timestamp, `BOOT_COMPLETED` broadcast time, process list/PSS/USS at settled idle and +5 s, GPU child count, input-bridge process presence, warm F-Droid launch via `cmd activity start-activity -W`, and bundle/disk sizes. Keep both cold-start and reopen-after-idle metrics because on-demand shutdown is already present.
2. **Low-risk quick wins (days).** Trial EGL blob-cache properties only if supported; audit `pm.dexopt.*` settings and add a delayed post-boot compile oneshot in a guarded test; inspect remaining phone/Bluetooth/Vending boot receivers and disable only clearly optional desktop-profile components; tighten systemd unit delegation/OOM policy and add socket activation for deferrable helpers; remove any unused bundle assets proven unreferenced.
3. **Medium-effort structural items (weeks).** Implement APEX bind projection and remove APEX preload; finish native input timestamp/touch/coalescing parity now that the JVM bridge has been replaced by the native helper; add background CPU placement and, if target owns code, the selective health/connectivity/framework side-effect patches.
4. **High-effort architectural items (longer term).** Move cell bring-up to genuine Android init with readiness ordering. Evaluate SurfaceFlinger changes only where they can be applied safely to the target's actual runtime. Use init work as the foundation for Android-supported service management, not as a wrapper around fake services.

### Verification checklist for every proposed optimization

- Measure with the real target runtime, not a harness or stubbed framework; record target revision and any local uncommitted changes at measurement time.
- Report cold-boot delta separately from app/install/warm-launch deltas; include variance across at least three runs before claiming a win.
- Check for regressions in genuine Android compatibility: app install/launch, binder service stability, zygote restarts, audio/input/render smoke tests, and package-manager consistency.
- Confirm no new LD_PRELOAD, no permissive SELinux relaxation, no fake framework service, and no host package/sudo dependency.
- Label any Droidloom-documented claim as unverified until target measurements exist.

## 8. Open questions and unverified claims

- **Droidloom startup claims:** the approximately 1 s desktop, 5 s mobile, and 1.5 s Snapdragon numbers are product/hardware claims, not reproduced here; `docs/latency-opportunities.md` itself has no device numbers. Treat all Droidloom timing expectations as directional only.
- **Target baseline currency:** `docs/performance-baseline.md` predates recent target commits such as `54874ab` (on-demand/idle lifecycle), `41d9c15` (app/telephony pruning), `f611030` (presenter/shm/launcher/netd patches), and the target's network/SystemUI compatibility scripts at audit time. A fresh baseline is required before ranking low-level items by measured milliseconds or megabytes.
- **Actual graphics stack on target:** target config lists `ro.hardware.egl=angle` and uses an adapted host GPU path, but this audit did not verify which ANGLE/Mesa/EGL binaries honor Droidloom's blob-cache properties or whether source patches are buildable in the target pipeline.
- **Android init feasibility:** target's current direct-spawn design avoids Android init. Feasibility of a full genuine init second stage depends on namespace/SELinux/property-service work and must be prototyped before committing to it; Droidloom's init patch and its SELinux compatibility layer are not drop-in for target.
- **Remaining persistent processes:** the baseline shows phone/Bluetooth restart loops, but the exact package/component cause after current pruning has not been re-dumped; identify component ownership before disabling or removing packages.
- **LMKD behavior:** the target's stock LMKD memory-pressure behavior under its cgroup limits has not been measured against Droidloom's non-killing endpoint; keep stock LMKD unless a concrete memory-policy design is validated.
