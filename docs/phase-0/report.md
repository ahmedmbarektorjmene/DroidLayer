# Phase 0 — Android 17 Linux-hosted runtime on Wayland: research and architecture report

**Status:** Phase 0 deliverable for review. No implementation has been started.
**Date:** 2026-12-16
**Working name:** Android-Linux (CLI command `./aosp`, host daemon `andlinkd`, target-side bridge `andlink-guestd`; names are placeholders until approved).

---

## 1. Executive summary

### 1.1 What is being proposed

A Linux-hosted Android 17 application runtime for **x86_64 only**, **Wayland only**, with **no X11/XWayland**, **no VM**, **no container**, and **no bootable Android system image**. It will run genuine AOSP ART (interpreter, JIT, AOT/dex2oat, JNI, multidex, GC, threads, class loading) on original APK DEX, expose every Android app window as a **native Wayland xdg-toplevel** in the user's existing Wayland desktop session, and use Rust for all project-owned code. AOSP components keep their upstream languages.

The central architectural decision is:

> **Use an Android-target (Bionic) runtime bundle as a separate process domain, supervised and integrated by a glibc Rust host layer.**

We do **not** embed host-glibc ART in the Rust daemon and we do **not** translate DEX to JVM. We build the required AOSP pieces for the Android x86_64 target (Bionic libc, linker, ART, libcore, framework, native libraries, selected native services), package them as a **runtime bundle** rather than a system image, and execute them directly on the host Linux kernel. The Rust host daemon provides lifecycle, sandboxing, Wayland, input, packaging and update orchestration, and talks to a small Rust target-side bridge built against Bionic/AOSP Binder/AIDL.

This split solves the otherwise fatal native-code problem: real Android app `.so` files are Bionic ELF binaries linked against Android's linker/libc/liblog/libandroid/EGL/Vulkan. A glibc process cannot load them natively without a libc-translation layer. In our model they run against the real AOSP Bionic linker and libc, so native libraries work as on Android. The cost is that we must make a meaningful subset of the Android userspace boot and cooperate outside `init`/SELinux/full Android image, which is the main engineering risk and the focus of the Phase 1 gates.

### 1.2 Key decisions in this report

| Area | Decision |
|---|---|
| Execution model | Genuine AOSP ART, target x86_64 Bionic build, run as ordinary Linux processes on the host kernel. No JVM/DEX translation fallback. |
| Architecture | Two domains: **host domain** (glibc Rust daemon, CLI, Wayland client bridge, sandbox orchestration) and **Android runtime domain** (Bionic Rust bridge + AOSP native/Java services + ART/app processes). Communication over Unix sockets/FDs and, inside the Android domain, real Binder. |
| Android 17 source basis | Official AOSP `platform/manifest`, resolved from `android-latest-release` to `android17-qpr2-release` (verified 2026-12-16); lockfile pins the manifest commit and every project commit. Immutable fallback tag `android-17.0.0_r2`. Never silently move to Android 18. |
| Repository model | Main repo owns Rust workspace, lock file, patch series, divergence ledger, product config and docs. AOSP projects used by the runtime are mirrored/forked with full upstream history; only repos with divergences carry project commits on `andlink/17`; patches are exported and verified against forks. |
| Tooling | Rust CLI behind `./aosp` with `sync`, `status`, `diff`, `update`, `update --check`, `update --dry-run`, `apply-patches`, `verify` (plus `build`, `run`, `doctor`). No dependency on Python `repo` for project workflows. |
| Native ABI | x86_64 Bionic only. x86 32-bit, ARM, ARM64 are unsupported in v1. No Houdini/libndk_translation proprietary translators. |
| Binder | Real kernel Binder via binderfs. Host kernel already supports `rust_binder` and binderfs can be mounted in an unprivileged user namespace (tested). Guest bridge uses AOSP Binder NDK/AIDL; kernel-binder requirement is explicit. A userspace fallback is researched but not assumed. |
| Wayland | Host Rust Wayland **client** bridge (not a new compositor) connects to the user's existing Wayland compositor. One Android task/window maps to one virtual display and one xdg-toplevel. No X11 libraries or XWayland in runtime bundle or host crates. |
| Rendering | AOSP SurfaceFlinger retained for per-display composition. Target Bionic Mesa/minigbm for GPU + software fallback; target-side Rust bridge captures composed frames (ImageReader/private gralloc shim if needed) and passes dmabuf/shm to host Wayland bridge. |
| Services | Keep AOSP `system_server` where feasible, constrained to a PC profile, with selected native services (`servicemanager`, `surfaceflinger`, `audioserver`, `zygote`, `installd`). Replace/bridge host-hostile services (storage/vold, network/netd) with Rust brokers as needed; document every replacement. |
| PC profile | Declare `android.hardware.type.pc` and desktop features using AOSP 17's `desktop_core_hardware.xml`/PC overlay, `PRODUCT_CHARACTERISTICS := desktop`. `com.google.desktop.gms` is an optional compatibility feature string only; no Google code or GMS is bundled. |
| Sandbox | Per-session user namespace + per-app mount/PID/net namespaces, distinct mapped UIDs via subordinate ID ranges (or privileged helper where required), Landlock (host supports ABI 11), seccomp-BPF, no_new_privs, cgroup delegation; no reliance on host SELinux. |
| Licensing | AOSP mostly Apache-2.0/BSD/MIT/Unicode; **libcore contains GPLv2+Classpath-exception OpenJDK code** and requires source/notice compliance. No GPL-3.0/AGPL code in project or reused code (reject ATL/art_standalone/bionic_translation). No proprietary Google binaries, no Play Integrity promise. |

### 1.3 Hard feasibility findings from the host (2026-12-16)

The current machine is **Arch/CachyOS, kernel 7.3.8-1-cachyos-bore-lto, x86_64, 4 cores, 15 GB RAM, 61 GB free disk**:

- `CONFIG_ANDROID_BINDER_IPC` is **not set**, but `CONFIG_ANDROID_BINDER_IPC_RUST=y` and `/proc/filesystems` lists `binder`; the `rust_binder` module exposes misc device major 242 and devices `binder,hwbinder,vndbinder`.
- No `/dev/binder` exists by default. Mounting `binderfs` inside `unshare -Urm` **succeeded unprivileged** and created `binder`, `binder-control`, `hwbinder`, `vndbinder`. This validates the binderfs-in-userns approach on this host (still needs an AOSP-protocol compatibility test in Phase 1).
- Unprivileged user namespaces are enabled; seccomp filter is enabled; Landlock is enabled and reports **ABI 11**.
- Host tools: git 2.56.1, rustc 1.99.0, java, python3, clang, gcc, ninja; **no `repo`**, **no git-lfs**, **no meson**.
- The host **cannot build AOSP** (needs hundreds of GB and far more RAM/cores). It is suitable for Rust host tooling/tests and running a prebuilt runtime bundle. AOSP builds must run on a dedicated build server/CI (Section 6).

---

## 2. Scope, constraints and method

### 2.1 Requirements checklist

- Android 17 only; x86_64 only; Wayland only; no X11/XWayland at all.
- No VM, no container (no OCI/Docker/LXC runtime and no Android system image); ordinary host Linux processes with the requested kernel sandbox primitives are used.
- Genuine AOSP ART executing original DEX; no JVM and no DEX-to-JVM translation.
- AOSP forked and Git-maintained with upstream history preserved and easy sync; one main repo initializes/builds the whole tree; lock-pinned revisions; official `android-latest-release` preferred when it resolves to Android 17; never silently Android 18; quarterly/security updates easy.
- Rust for all project-owned code (daemon, CLI, orchestration, Wayland, input, packaging, build/sync tooling); AOSP components stay in their original languages.
- Integrate libcore, ICU, crypto, networking, framework, native libs/Bionic/linker, Binder/services, APK package management, security sandboxing, PC device profile.
- Document every divergence, licensing, build/caching, testing, compatibility matrix and roadmap.

### 2.2 Research method

Sources inspected directly on 2026-12-16:

- AOSP manifest repository at `https://android.googlesource.com/platform/manifest`: branches `android-latest-release`, `android17-release`, `android17-qpr2-release`, `android-17.0.0_r2`; fetched `default.xml` for `android-17.0.0_r2` and `android-latest-release`; fetched AOSP 17 files from `art`, `bionic`, `libcore`, `frameworks/native`, `build`, `build/release`.
- Reference projects cloned under `/tmp/opencode/phase0/`: `a4l`, `acl`, `atl`, `art_standalone`, `bionic_translation`, LineageOS PC device tree (`los-pc`), `vendor/pc/ui`, and API/compare metadata from the LineageOS PC fork ecosystem.
- Host kernel/tooling inspection as listed in Section 1.3.

The complete official manifest inventory (1,089 projects with path, project name, groups and manifest extras) is in **Appendix A: `docs/phase-0/aosp-17-projects.md`**.

---

## 3. Evaluation of existing projects and why they are not the base

| Project | License / stack | What it does | Why not used as the base | What we learn/reuse |
|---|---|---|---|---|
| **a4l** | Apache-2.0, C++23/Meson | Genuine host ART (glibc) in one process, Wayland xdg-toplevel, Skia/Vulkan, zero-copy dma-buf; vendored Android 13 framework subset; no Binder; one app at a time. | C++23 not Rust; Android 13/API 33 not Android 17; framework is heavily shimmed/subset, not AOSP system services; glibc host cannot natively load Bionic app `.so`; no Binder/system_server. | Strong evidence that host ART embedding via JNI Invocation works and that boot images must match the runtime bootclasspath exactly; helpful reference for Wayland presentation and boot-image tooling. Not a code base to fork. |
| **ACL** | MIT, C++/CMake | Genuine AOSP **host glibc ART** using `master-art` (`banchan com.android.art x86_64`) on unpinned main; Android 14 target; framework reimplemented in Java; ELF loader/GuestLibc; LLVM translation; no Binder/system services. | C++, unpinned `master-art`, Android 14, reimplemented framework, no real Android services/Binder; unpinned main risks Android 18 drift. | Proves host ART can be built and embedded; `banchan com.android.art x86_64` is a viable module-only build command; warnings about APEX layout and ART env vars. |
| **ATL** | GPL-3.0, C/Java/Meson, GTK4 | Desktop-style Android compatibility layer using `art_standalone` (old lineage/fork) and `bionic_translation`; `ServiceManager` returns null; no real Binder. | **GPL-3.0 copyleft** (avoid code reuse), GTK4 with X11 capability (violates Wayland-only constraint), old standalone ART not Android 17, no Binder. | Only historical lessons; no code reuse. |
| **LineageOS PC** (`device/pc/pc_x86_64`, `lineage-24.0` / Android 17) | Device tree Apache-2.0 (plus local-only proprietary Houdini/GMS components) | Complete **bootable LineageOS 24 (Android 17)** x86_64 PC product: kernel, GRUB/installer, full system image, HALs, desktop UI, Launcher3/WM Shell patches, proprietary ARM translation and optional local GMS/apps. | Bootable Android system image, needs its kernel/init/GRUB/HALs; out of scope; includes proprietary components we must not redistribute; ARM translation out of scope. | Valuable **Apache-2.0 references** for PC profile declarations (`PRODUCT_CHARACTERISTICS := desktop`, `pc_core_hardware.xml`, `com.google.desktop.gms` feature XML), `vendor/pc/ui` resource/aconfig overlays, desktop WM Shell/Launcher3 fixes, Mesa/minigbm Android-target build experience, and real-world PC app behavior. Reuse only as isolated patches/docs with provenance, never as a bootable product. |

**Conclusion:** No existing project meets the combination of Android 17, genuine AOSP framework/services, Bionic native ABI, Rust-owned code, Wayland-only and no-container constraints. We build a new architecture using AOSP upstream components and ideas from these projects, without forking their code.

---

## 4. Target architecture

### 4.1 Two-domain model

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ Host domain (glibc, Rust, project-owned)                                     │
│                                                                              │
│  ./aosp CLI ──► aosp-* crates (manifest/lock/git/patch/build/verify/update)  │
│                                                                              │
│  andlinkd (user daemon)                                                      │
│   ├── session manager: userns/subuid, mount ns, binderfs, cgroups, policy    │
│   ├── package/launch API: install APK into runtime data, start/stop app      │
│   ├── andlink-wayland: Wayland client; one xdg_toplevel per Android window   │
│   ├── host brokers: PipeWire audio, portal/clipboard, network proxy          │
│   └── control socket (Unix, SCM_RIGHTS) ◄──────────────┐                    │
└─────────────────────────────────────────────────────────┼────────────────────┘
                                                          │
┌─────────────────────────────────────────────────────────┼────────────────────┐
│ Android runtime domain (x86_64 Bionic, AOSP target build, no system image)  │
│                                                          │                    │
│  andlink-guestd (Rust, Bionic, links AOSP Binder NDK/AIDL)                   │
│   ├── Binder client of system_server / WMS / AMS / DisplayManager / PMS /    │
│   │   InputManager / AudioService                                            │
│   ├── creates per-window virtual display + Surface/ImageReader,                │
│   │   exports dma-buf or shared-memory frames to andlink-wayland             │
│   ├── injects host input events into Android input pipeline                  │
│   └── install/launch/window RPC for andlinkd                                 │
│                                                                              │
│  AOSP native services (Bionic): linker64, servicemanager, surfaceflinger,    │
│   audioserver, zygote64, installd, [netd/vold replaced or bridged as needed] │
│  AOSP Java framework on ART (system_server): ActivityManager, PackageManager,│
│   WindowManager, DisplayManager, InputManager, Power, User, Settings, ...    │
│  App processes: zygote-forked ART + app DEX + app x86_64 .so + resources     │
│                                                                              │
│  Kernel interfaces used: binderfs /dev/binder, /dev/dri/renderD*, memfd/dma-  │
│   buf, namespaces, seccomp, Landlock. No Wayland socket, no X11 socket.       │
└──────────────────────────────────────────────────────────────────────────────┘
```

Rules that preserve the architecture:

1. **No libc mixing.** Host crates are glibc; Android domain binary/libs are Bionic. They never `dlopen` each other. All cross-domain communication is framed messages + file descriptors over Unix sockets (and shared memory/dma-buf where appropriate).
2. **No Android system image.** We stage a **runtime bundle** (directory/tar) of the specific AOSP binaries, jars, APEX payloads, resources, linker config, and native libs. No kernel, bootloader, initrd, super partition, GRUB, Android `init`, or full `system.img`. The host kernel is the only kernel.
3. **No container runtime.** Each app and service is an ordinary host process configured by the Rust daemon with Linux namespaces, Landlock, seccomp and rlimits. The use of namespaces is the explicitly requested sandbox mechanism, not an OCI/LXC container and not a separate root filesystem image.
4. **Wayland is host-only.** Only the glibc Rust `andlink-wayland` process talks Wayland. Android processes never link Wayland/X11 client libraries; apps render via Android graphics APIs and receive input through Android's input pipeline.

### 4.2 Why not host-glibc ART?

Host-glibc ART (the a4l/ACL approach) is attractive for fast bring-up and was proven on older AOSP versions, but it fails three requirements here:

- **Native app ABI.** Most non-trivial Android apps ship Bionic ELF `.so` files. A glibc host cannot load them with the AOSP linker; it would need a libc-translation/loader layer (bionic_translation-style, GPL-3.0, or a new large Rust implementation) and still would not provide real AOSP Bionic/linker integration.
- **AOSP native services.** SurfaceFlinger, AudioFlinger, MediaCodec, InputFlinger and most framework JNI are built against Bionic and Android's linker namespaces; porting all of them to glibc is a rewrite, not an integration.
- **Requirement fit.** The brief explicitly requires integrating Bionic/linker, native libraries and Binder/services while keeping AOSP components in their original languages. The Bionic runtime bundle exercises the real AOSP stack instead of reimplementing its boundary.

A **host ART build may still be used as a diagnostic spike** (build target ART, run dex2oat/tests), but it is not the production runtime.

### 4.3 Runtime bundle layout and namespace mapping

The runtime bundle is mounted into each Android process's private mount namespace at the paths AOSP expects, so AOSP binaries and `linker64` stay unmodified where possible:

```
<runtime-bundle>/
  system/            -> mounted read-only at /system
    bin/linker64, servicemanager, surfaceflinger, audioserver, zygote64, ...
    lib64/           (Bionic libc/libm/libdl/liblog/libandroid/libbinder/...)
    framework/       (framework jars/resources, boot images)
    etc/             (permissions XML, keylayout, audio policy, linker config)
  apex/              -> /apex (extracted/loop-mapped APEX payloads: art, conscrypt, i18n, tzdata, ...)
  linkerconfig/      -> /linkerconfig (ld.config.txt, namespaces)
  data/              -> /data (session-owned, per-app subdirs mounted per app)
  product/           -> /product (overlays/feature XML)
  vendor/            -> /vendor (minimal Rust/AOSP AIDL HALs only; no vendor blobs)
```

Per app, the mount namespace provides only its own `/data/user/<uid>` view, read-only runtime paths, the shared binder device node, GPU render nodes, and required `/proc`/tmp views. Host `/home`, the Wayland socket, other apps' data, and system configuration are hidden and additionally denied by Landlock.

**Path strategy:** first choice is unprivileged user namespace + mount namespace bind mounts of the bundle onto `/system`, `/apex`, `/linkerconfig`, `/product`, `/vendor` (tested that unprivileged userns and mount work on the target host). No AOSP linker patch should be needed. If a future host disallows unprivileged mounts, the fallback is a small documented bionic linker patch for a relocatable runtime root (Divergence D-002) or a privileged setup helper. No Pivot root/chroot needed; Landlock closes the remaining host filesystem exposure.

### 4.4 Runtime lifecycle (target flow)

1. `andlinkd` starts as a user service (systemd user unit or direct). It verifies host prerequisites (userns, Landlock, seccomp, kernel binder/binderfs, DRM/GPU presence, Wayland socket) and reports actionable diagnostics via `./aosp doctor`.
2. It creates/enters a **session user namespace** with subordinate UID/GID range (via `newuidmap`/`newgidmap` when available; optional privileged helper otherwise), mounts a private `binderfs`, and starts the Android runtime session in a private mount/PID namespace.
3. It starts AOSP native services in dependency order (Section 10): `servicemanager` → `surfaceflinger` → `audioserver` → `installd` → `zygote64` (which starts `system_server`) → `andlink-guestd`.
4. `./aosp install app.apk` sends the APK (or staged file path) to `andlinkd`, which hands it to `andlink-guestd` → AOSP `PackageInstaller`/`PackageManagerService` + `installd`. Signatures use AOSP `apksig`/Conscrypt.
5. `./aosp run <package>/<activity>` asks `andlink-guestd` to create a **virtual display per task** and launch the activity on it. The guest bridge receives composed frames (ImageReader/ANativeWindow) and forwards them (dma-buf where possible, shm initially) to `andlink-wayland`, which creates an `xdg_toplevel` on the user's compositor.
6. Host window events (configure/resize, focus, close, keyboard/pointer) are forwarded to the guest bridge, which resizes the virtual display, updates task bounds/focus, and injects input into Android's InputFlinger/InputManager targeting that display.
7. Killing a host window finishes the task/app via ActivityTaskManager; app lifecycle and process death remain owned by AOSP ActivityManager/zygote.

### 4.5 Per-window Wayland model (core differentiator)

Instead of running Android desktop/SystemUI inside one Wayland window, we use **one Android virtual display per app window/task**:

- Android WindowManager/ActivityManager still manage tasks, activities, configuration changes and focus semantics, but each task's world is its own display bounds.
- The host Wayland compositor (KDE/GNOME/Sway/Hyprland/etc.) is the real desktop window manager: placement, stacking, workspaces, scaling, server-side decorations and host taskbar remain native.
- SurfaceFlinger composes each virtual display; the guest bridge passes the composed buffer to the host Wayland client, which attaches it to the corresponding xdg-toplevel. A single app task has no reason to see/affect other windows.
- Android's own desktop taskbar/Launcher/SystemUI shell is **not required** in v1. Apps get PC behavior from the PC device profile and framework configuration, not from Android's window manager drawing desktop chrome. SystemUI components needed for app behavior (e.g. permission dialogs handled by system_server, IME window, notification listeners) are added incrementally.
- Preferred window-to-display path avoids patching SurfaceFlinger by using public/system APIs: DisplayManager virtual display + a Surface from an NDK/Java consumer (ImageReader) created by `andlink-guestd`, with Binder calls for launch/resize/input. If private `libgui` access is unavoidable, a minimal AOSP-side C++ shim (documented divergence D-005) is permitted; the bridge itself remains Rust.
- **Rendering path:** Phase 1 uses software rendering/copy via shared memory to prove the vertical slice. Production path uses Android-target Mesa + minigbm to allocate GPU buffers, SurfaceFlinger GPU composition, and dmabuf export to Wayland `linux-dmabuf` (with shm fallback). Target Bionic Mesa is required because host glibc Mesa libraries cannot be loaded by Bionic processes; AOSP `external/mesa3d` and LineageOS PC's Mesa/minigbm Android builds show this is feasible against host DRM render nodes.

Alternative considered and rejected for v1: keeping AOSP desktop mode/SystemUI in a single nested Wayland surface and trying to split layers out of SurfaceFlinger/HWC. It creates two competing window managers, requires heavy SystemUI/Launcher dependencies, and makes per-window native Wayland integration fragile.

---

## 5. Android 17 source, fork, lock and sync strategy

### 5.1 Verified upstream facts (2026-12-16)

- Official manifest repository: `https://android.googlesource.com/platform/manifest`.
- `refs/heads/android-latest-release` = `4d72de2fe043005a7b716283d562c4211bd9f02c`; its `default.xml` has `<default revision="android17-qpr2-release" remote="aosp" sync-j="4"/>`.
- `refs/heads/android-17.0.0_r2` = `8946a827cad2f74782fc4aa96ce9196e56a40d15`; tag `android-17.0.0_r2` exists; its manifest defaults to `refs/tags/android-17.0.0_r2`.
- `android-latest-release` and `android-17.0.0_r2` manifests both contain **1,089 projects** with identical project paths/names. All projects use remote `aosp` with fetch `..` (so `platform/<name>` resolves under `https://android.googlesource.com/`).
- The r2 manifest has 1,089 project entries, 122 projects with `clone-depth`, 10 `linkfile` and 1 `copyfile` declarations, no per-project `revision` overrides, and no `remove-project`/`extend-project` in this top-level file. The one non-default child needed by the sync tool is the `linkfile`/`copyfile` support (and future manifest includes/extensions should be parsed defensively).
- Release config values: `RELEASE_PLATFORM_SDK_VERSION_FULL = "37.2"`, release config `cp4a`, SDK extension `24`, version codename `REL`. Android 17 major is 17; **guard checks must inspect the manifest/release tree, not just branch names** (see 5.4).
- AOSP 17 already ships `frameworks/native/data/etc/desktop_core_hardware.xml` (copyright 2026), declaring `android.software.freeform_window_management`, `android.hardware.type.pc`, and desktop feature set. This is the upstream PC/desktop profile foundation (Section 12).

### 5.2 Lock file design

The single source of truth is `manifests/android-17.lock.toml` (TOML, generated/updated only by `./aosp update` with review). Sketch:

```toml
schema = 1
project = "android-linux"
android_major = 17
manifest = { url = "https://android.googlesource.com/platform/manifest",
             ref = "refs/heads/android-latest-release",
             commit = "4d72de2fe043005a7b716283d562c4211bd9f02c",
             upstream_default_revision = "android17-qpr2-release",
             fallback_tag = "android-17.0.0_r2",
             locked_at = "2026-12-16" }
platform = { sdk_full = "37.2", release_config = "cp4a" }

# Projects required by this runtime (the full manifest inventory is Appendix A;
# the lock records the subset we fork/sync plus any build-only projects).
[[project]]
path = "art"
name = "platform/art"
upstream_url = "https://android.googlesource.com/platform/art"
upstream_revision = "<resolved commit sha at lock creation>"
fork_url = "https://github.com/<org>/aosp-art.git"
fork_branch = "andlink/17"            # absent if unmodified
fork_revision = "<sha on fork branch = upstream + project commits>"
groups = []
clone_depth = 0
copyfiles = []
linkfiles = []
patch_series = "patches/art"          # empty if unmodified
patch_digest = "blake3:<...>"         # empty if unmodified
```

- Every manifest project used by the build/runtime is pinned to an **exact upstream commit SHA** and, if modified, an exact **fork commit SHA**. No floating branch is ever checked out for a build.
- The lock records manifest provenance and Android major/SDK; `aosp verify` rejects a lock whose manifest revision resolves to Android 18 or whose platform major is not 17.
- Generated `manifests/default.xml` (pinned SHA revisions, fork remotes) is also emitted for `repo` interoperability and for users/auditors who prefer Google's `repo`; our Rust sync does not require `repo`.

### 5.3 Fork strategy (Git history preserved)

- **Project org forks/mirrors:** every AOSP project in the runtime/build manifest is mirrored to the project's Git hosting under a deterministic name (e.g. `aosp-<path with / -> ->` or group hierarchy). Mirrors retain full upstream history/tags; initial mirroring uses `git clone --mirror` from android.googlesource.com and push (no squashed import, no orphan history). Unmodified forks point at upstream; modified forks add project commits.
- **Branches:** upstream work stays on `aosp/17-qpr2`/`aosp/tags` refs; project commits live on `andlink/17` based on the exact pinned upstream commit. Commit messages use a `andlink:` prefix and reference a divergence ID (`D-00N`). No force-pushing shared branches; updates create new commits on top or a reviewed rebase branch.
- **Why forks plus patches?** Forks give normal Git review/history and let developers commit/rebase naturally with upstream history preserved. Patch series in `patches/<project>/` give auditability, reproducibility, and clean application to a pristine upstream checkout for verification. The lock records both; `aosp verify` checks they are equivalent (patch series applied to upstream yields the fork tree).
- **Patch hygiene:** patches are small, one concern per commit, documented in the divergence ledger; prefer product config/overlays outside AOSP repos over modifying AOSP source. For files that are purely project config (product `.mk`, `.bp`, overlays, feature XML), keep them in the main repo's `product/` overlay and inject them as a project/vendor tree or via build product config, minimizing AOSP forks.
- **Fork bootstrap cost:** mirroring all 1,089 upstream projects is unnecessary for the runtime subset and expensive. The lock defines the required set; a Rust `aosp fork`/`sync` helper can mirror lazily. To strictly meet "AOSP source is forked", the runtime manifest itself (not necessarily unused test/device projects) is fully mirrored; the full 1,089 inventory remains documented in Appendix A for traceability and optional full mirroring.

### 5.4 Commands — exact semantics

The CLI is a Rust binary built by the main repo; `./aosp` is a tiny bootstrap wrapper that builds/executes it.

| Command | Behavior |
|---|---|
| `./aosp sync [--profile runtime|full] [--jobs N] [--upstream] [--offline]` | Reads lock, verifies schema/major==17, fetches manifest at locked commit, initializes/fetches each project at locked revision (fork revision by default), checks out, materializes `copyfile`/`linkfile`, reports failures. Verifies fork contains upstream commit. Does not modify lock. Uses git CLI/plumbing in Rust; no Python `repo`. `--upstream` checks out pristine upstream revision for audit/patch application. |
| `./aosp status` | Machine/human report per project: locked vs HEAD vs upstream, dirty/untracked files, missing projects, patch drift, lock freshness. `--json` for CI. |
| `./aosp diff [--upstream] [project...]` | Shows project working-tree diffs against lock/fork, or cumulative divergence against upstream locked commit (including patch series view). |
| `./aosp apply-patches [--check] [--reset] [project...]` | Applies the exported patch series in `patches/<project>/` to a pristine upstream checkout (or verifies applicability with `--check`). Used for audit and CI equivalence; default sync uses fork branches. Refuses if working tree dirty unless `--reset` or explicit stash behavior. |
| `./aosp update --check` | Read-only CI check: fetch `android-latest-release` (and security branches), verify it still resolves to Android 17 and report whether new manifest/security updates exist vs lock; nonzero exit if update available or if upstream moved to Android 18 (policy violation). No writes. |
| `./aosp update --dry-run` | Computes the full update plan: old/new manifest commit, changed projects, release/SDK/security-patch metadata, patch rebase simulation (using temporary git worktrees/merge-tree), predicted conflicts, license/SBOM delta. Writes nothing to lock/forks. |
| `./aosp update [--to <ref>]` | Updates to latest Android-17 manifest (or explicit ref), resolves new SHAs, updates unmodified mirrors, rebases `andlink/17` branches onto new upstream, regenerates patch series and lock, prints conflicts for manual resolution. Refuses to cross to Android 18 unless a new lock/ADR is explicitly created with `--allow-major-change` and reviewed. Creates commits/PR, never force-pushes. |
| `./aosp verify` | Offline+optional online integrity gate: lock completeness/SHAs, Android major/SDK guard, fork base ancestry, patch-series equivalence and clean apply, no floating revisions, product config/feature XML validity, license allowlist/SBOM, no X11/XWayland libs/deps in runtime bundle and Rust crates, no proprietary blobs/GMS, Rust dependency policy, staged bundle checksums/attestations. |
| `./aosp build ...` | Thin Rust orchestrator around the AOSP build toolchain on a build host/CI, staged bundle assembly, and host/guest Cargo builds; see Section 6. |
| `./aosp doctor` | Checks host prerequisites (binderfs, userns, Landlock ABI, seccomp, DRM, Wayland socket/compositor protocols, disk/RAM) and suggests fixes. |

**Android 18 guard:** `update` resolves `android-latest-release`'s `default.xml`, reads `default revision`, fetches the manifest commit's build release values (or branch name pattern only as a secondary signal), and requires Android major 17 / SDK major 37. If the official channel advances to Android 18, `update` fails closed with a clear message; advancing major version requires an explicit new lock/ADR and full compatibility review. The existing Android 17 lock remains usable/offline indefinitely.

### 5.5 Core project set vs full manifest

The full manifest has 1,089 projects (Appendix A). The runtime does not ship all of them, but Soong dependency closure will pull many build-time repos. Core categories the architecture depends on:

| Area | AOSP projects (paths) |
|---|---|
| Runtime/ART | `art`, `libnativehelper`, `libcore`, `dalvik`, `frameworks/base`, `frameworks/native`, `frameworks/av`, `frameworks/libs/*` (e.g. binary_translation excluded from runtime, modules-utils, service_entitlement), `packages/modules/*` used as APEX jars, `system/core`, `system/libbase`, `system/logging`, `system/libziparchive`, `system/linkerconfig`, `system/libvintf`, `system/libhidl` (only if needed by retained HALs), `system/hwservicemanager` (only if HIDL HALs retained) |
| Bionic / linker | `bionic` (libc, libm, libdl, linker, libstdc++), `system/libbase`, `system/logging` |
| Graphics / UI | `frameworks/native` (SurfaceFlinger, libgui, libui, input), `frameworks/base` (HWUI, Skia integration), `external/skia`, `external/mesa3d`, `external/minigbm`, `external/libdrm`, `external/angle` (only if needed), `external/libjpeg-turbo`, `external/libpng`, `external/harfbuzz_ng`, `external/freetype`, `hardware/interfaces` (graphics allocator/composer AIDL subset) |
| Data / crypto / ICU | `external/icu`, `external/conscrypt`, `external/boringssl`, `external/bouncycastle`, `external/sqlite`, `external/zlib`, `external/zstd`, `external/lzma`, `external/bzip2`, `external/protobuf`, `external/okhttp` (if needed), `external/apache-xml`, `external/tzdata`/APEX payloads |
| Build/toolchain | `build/make`, `build/soong`, `build/blueprint`, `build/release`, `prebuilts/*` required by Soong/Clang/Rust/JDK/build-tools, `external/rust/*`, `toolchain/*` only as manifest directs |
| System services / apps | `frameworks/base` (system_server), `packages/modules/AdServices` etc. only as dependencies, `packages/apps` minimal (no Launcher3/SystemUI desktop shell required in v1), `system/extras` (installd helpers), `system/apex`, `system/gsid`/`system/update_engine` not needed in runtime bundle |
| CPU/device config | `device/generic/x86_64`, `device/generic/common` as reference; our own product config in main repo; **no** `device/google/*`, `device/pc/` bootable product, kernels, Trusty or vendor blobs |

Exact Soong module closure will be computed from the official manifest by the build tool in Phase 1 and frozen in the lock/build config; do not hand-maintain the full 1,089-project list.

---

## 6. Build system, feasibility and caching

### 6.1 Build reality

- AOSP 17 is built with Soong (plus Kati for product config/make). The manifest has 1,089 projects; a full tree is typically hundreds of GB of source and build output. The official build environment is Ubuntu LTS with specific packages; Arch is not an officially supported AOSP build host (though it may work with packages installed).
- The current laptop (4 cores, 15 GB RAM, 61 GB free) **cannot** sync or build AOSP. Phase 1 must provision a build server or remote CI with a realistic budget (recommend ≥32 cores, 128 GB RAM, 2 TB NVMe; 64 GB RAM minimum; sync/build can be done there). The laptop/Arch machine is the runtime target and Rust development host.
- No Android system image is built. Use module-targeted builds without image creation: `banchan com.android.art x86_64` (module-only APEX build; verified present in AOSP 17 `build/envsetup.sh`/`banchanHelp.sh`) and/or a project-specific product `andlink_x86_64` whose `PRODUCT_PACKAGES` selects only needed modules and whose build targets are module/staging targets, not `systemimage`/`bootimage`. Use a curated product config to avoid building device images, kernels, HALs, SystemUI/Launcher, telephony, etc.

### 6.2 Two build worlds

1. **AOSP build (Soong, target x86_64 Bionic):**
   - Sync pinned Android 17 tree (patches applied / fork branches).
   - Add our product config + minimal target Rust guest modules (built with AOSP's Rust toolchain/Soong `rust_binary`/`rust_library` + AIDL generated bindings) as a project-owned overlay/vendor tree.
   - Build modules into `out/target/product/...` and stage the runtime bundle using a Rust staging tool (`aosp-stage`): copy ELF binaries/libs, jars/framework resources, APEX payloads, linker config, permissions XML, overlays; strip test/debug artifacts; produce `runtime-bundle.tar.zst` + manifest/SBOM/checksums.
   - Key module families: Bionic/linker, ART (libart, dex2oat, dalvikvm, boot image/ART APEX), libcore jars/native, framework jars/resources, native services (servicemanager, surfaceflinger, audioserver, zygote/app_process64, installd), graphics (libEGL/GLES/Vulkan/Mesa/minigbm/allocator HAL), crypto/ICU/SQLite, and selected APEX jars.
   - Do not rely on `master-art` main-branch reduced manifests (unpinned, can drift to Android 18). Any standalone ART spike must be pinned to an Android 17 tag/commit; otherwise build ART as a module from the locked full tree.

2. **Host Rust build (Cargo, glibc):**
   - `cargo build --release --workspace` on Arch/CachyOS; pinned rust-toolchain.toml; clippy, fmt, deny/audit.
   - Target Rust guest crates built in the AOSP build using AOSP's Rust toolchain (x86_64-linux-android Bionic), or via Cargo with the AOSP-provided linker/sysroot when practical; Soong integration is preferred for AIDL/Binder generated code.

### 6.3 Caching and reproducibility

- **Build server:** persistent `out/` on NVMe; Soong/Ninja incremental builds; content-addressed cache key = lock digest + product config digest + patch digest + build toolchain digest. Restore/save CI cache for `out/` and Cargo `target/`; use remote build execution if available (AOSP RBE support in build tooling) later.
- **Minimize rebuilds:** all project changes are narrow patches/overlays; no AOSP-wide reformat; frequent CI builds only affected modules; clean full build on release tags.
- **Runtime distribution:** prebuilt signed runtime bundle (tar.zst + SBOM + checksums) published by CI; the Arch target can download/run it without building AOSP. `./aosp verify` validates bundle against lock.
- **Reproducibility:** pinned SHAs, pinned prebuilts/toolchains, `SOURCE_DATE_EPOCH`, deterministic tar, recorded environment; attestations/SBOM in release artifacts.
- **Local developer workflow:** host Rust unit tests/clippy on laptop; AOSP compilation on build host via `./aosp build --remote-host` or CI; integration tests run on Arch host against prebuilt bundle with nested/headless Wayland test compositor.

---

## 7. ART feasibility

### 7.1 Assessment: feasible, with integration risks

AOSP 17 ART is a first-class target module and is also marked `host_supported` in `art/runtime/Android.bp`; building ART for x86_64 target (Bionic) is the normal Android build path. Building `com.android.art` as an APEX module via `banchan com.android.art x86_64` is available in AOSP 17. Host-glibc ART has been demonstrated on older AOSP by a4l/ACL, which lowers uncertainty about the JNI Invocation API/boot-image model, but our production target is target Bionic ART inside the Android runtime domain.

Deliverables required from ART:
- `libart.so`/libartd, `dex2oat`, `dalvikvm`/ART runtime binaries, boot image(s) matching our exact bootclasspath, ART APEX layout/extraction, and runtime resources. Genuine interpreter, JIT, AOT (dex2oat speed/speed-profile), JNI, multidex, GC, threads and class loading remain AOSP code.
- Boot image built from our actual bootclasspath (core-oj, core-libart, framework-minus-apex, relevant APEX jars, conscrypt, etc.). As a4l found on Android 13, ART rejects a boot image whose components do not match the bootclasspath; build the image from the locked/patched tree and stage its exact jar paths. With no matching image, imageless interpretation/JIT is a debugging fallback, not the product.
- AOT strategy for installed apps: use genuine `dex2oat` during install/background optimization (speed-profile/speed) or let JIT/profile guide AOT; retain original DEX execution semantics. No JVM/DEX translation anywhere.

### 7.2 ART risks and mitigations

| Risk | Mitigation / gate |
|---|---|
| APEX layout and ART environment variables (`ANDROID_ART_ROOT`, bootclasspath, linker namespaces) differ on Android 17 / target vs host. | Phase 1 spike: extract ART APEX, run `dalvikvm`/ART with a hello multidex DEX under Bionic in a private mount namespace; then dex2oat compile; assert real ART version/behavior. |
| Boot image mismatch / framework modularization (APEX jars). | Generate boot image from exact runtime bootclasspath in staging pipeline; verify startup uses image; fail loudly on mismatch. |
| Target ART needs Bionic/properties/libnativehelper/etc. | Include full closure in bundle; start minimal property service/linkerconfig; test in sandbox; use AOSP gtests for smoke confidence. |
| Host-glibc vs target choice | Target Bionic is production; optional host ART spike only for diagnostic comparison, never shipped. |

**Phase 1 exit gate G1:** a real x86_64 Bionic ART process in the runtime bundle executes a multidex DEX app with JNI and a native x86_64 library, runs dex2oat AOT and JIT paths, and reports AOSP ART as the runtime.

---

## 8. Bionic, linker and native ABI architecture

### 8.1 ABI decision

- **Primary and only app ABI in v1: `x86_64` (Bionic).** `ro.product.cpu.abilist=x86_64`; no `x86` 32-bit, no `arm64-v8a`, no `armeabi-v7a`. ARM translation (LineageOS PC's proprietary Houdini / libndk_translation) is explicitly out of scope and must not be bundled.
- APKs that are DEX-only or ship x86_64 `.so` libraries are supported; ARM-only apps fail at install/launch with a clear diagnostic (and later a UI hint). This is an honest compatibility limitation.

### 8.2 Real Bionic stack

- AOSP `bionic` provides `/system/bin/linker64`, `libc.so`, `libm.so`, `libdl.so`, `libstdc++.so`, plus Android's linker namespaces (`/linkerconfig/ld.config.txt` generated by `linkerconfig`). We do not replace these with glibc or a translation shim.
- Runtime bundle includes public NDK/system libraries apps expect: `liblog`, `libandroid`, `libnativewindow`, `libnativehelper`, `libEGL`, `libGLESv2`, `libGLESv3`, `libvulkan`, `libOpenSLES`, `libmediandk`, `libcamera2ndk` (only if Camera2 NDK kept), `libjnigraphics`, `libz`, `libcrypto`/BoringSSL, ICU libs, etc., all target Bionic builds from the AOSP tree.
- `System.loadLibrary` / `dlopen` use AOSP `libnativeloader` and APK package info to find `lib/<abi>/*.so` in the app's data dir with proper linker namespaces. JNI works normally through ART.

### 8.3 Loader path and filesystem view

- AOSP binaries have interpreter `/system/bin/linker64` and expect `/system/lib64`, `/apex/*`, `/linkerconfig`, `/data`, `/product`, `/vendor`. Per-process mount namespace maps the runtime bundle at those paths; no need to patch the linker if mount namespace works (validated unprivileged userns/mount on host).
- The Android domain's filesystem is not the host's root: Landlock plus mount namespace ensure apps cannot read host home/config or other app data. GPU render nodes and binder device are explicitly exposed.

### 8.4 GPU / graphics driver implication

Host glibc Mesa/Vulkan cannot be loaded by Bionic app processes. Therefore:
- Build **Android-target (Bionic) Mesa** from AOSP `external/mesa3d` (and `external/minigbm` + graphics allocator/mapper HAL as needed) so EGL/GLES/Vulkan in apps uses host kernel DRM render nodes. LineageOS PC demonstrates Android-target Mesa + minigbm builds on x86_64 PCs; its Apache-2.0 patches can be referenced/cherry-picked with provenance if needed.
- Phase 1/2 begins with a software renderer (e.g. llvmpipe/SwiftShader or Mesa softpipe built target) to validate pipeline; hardware GPU (Intel/AMD, later NVIDIA via Mesa) is a Phase 3 compatibility workstream. No vendor proprietary GPU blobs.

---

## 9. Binder / IPC strategy

### 9.1 Kernel Binder is the primary mechanism

AOSP Java/native framework and services assume real Binder (`/dev/binder`, `servicemanager`, libbinder Binder objects/Parcels, AIDL). We will use the host kernel's Binder driver via `binderfs`:

- Host finding: C binder is disabled but **Rust Binder** (`CONFIG_ANDROID_BINDER_IPC_RUST=y`) provides binderfs and devices; mounting binderfs in an unprivileged user+mount namespace worked on this machine. On other kernels, `binder_linux` module or equivalent is required.
- Session setup: `andlinkd` mounts **one shared binderfs instance** for the Android session inside the session user namespace (mounted once, not per app), then exposes the device node to service/app process mount namespaces. Sharing one binder instance is required so all processes and `servicemanager` speak to the same Binder context manager.
- Phase 1 must test:
  1. AOSP `libbinder`/Binder NDK compatibility with the kernel's Rust Binder implementation (transaction, Parcel/fd passing, service manager registration, death notifications).
  2. UID mapping/permission semantics across session/app user namespaces (Binder must see meaningful distinct app UIDs for permission checks; we plan subordinate UID ranges via `newuidmap` or a small privileged helper). If Binder sees all apps as one host UID, service-level isolation weakens; resolve in Phase 1.
  3. Stability under unprivileged userns/binderfs; fallback to a systemd system helper that mounts binderfs if needed (still no container/VM).

### 9.2 Guest bridge and Rust Binder usage

- `andlink-guestd` is a Rust target binary (Bionic) built with AOSP's Rust toolchain, using AOSP Binder NDK / Rust Binder/AIDL bindings (AOSP 17 includes Rust Binder userspace/AIDL Rust support; Soong generates bindings). It registers as a system service/client with `servicemanager` and is permitted to call system APIs.
- It communicates with `andlinkd` over a Unix socket (length-prefixed CBOR/MessagePack or custom binary protocol via `serde`), passing file descriptors (dma-buf, memfd, eventfd) with `SCM_RIGHTS`.
- Host `andlinkd` never opens `/dev/binder` directly. This keeps host dependencies glibc-clean and lets AOSP Binder/AIDL remain the source of truth.

### 9.3 No-kernel-Binder fallback

If a host kernel lacks Binder, full AOSP framework/services cannot run unchanged. Options researched:
- AOSP has **Binder RPC** over sockets/TLS, but it is not a drop-in replacement for kernel Binder in existing Java `Binder`/`ServiceManager` paths and would require significant framework divergence. It is not assumed as a Phase 1 fallback.
- A project-owned userspace Binder router would require either replacing libbinder's `IPCThreadState`/driver path (large AOSP divergence and Parcel semantic risk) or a FUSE/CUSE emulation (not viable for performance/semantics).
- Decision: Phase 1 checks binder availability and reports a hard prerequisite failure with guidance (load/enable kernel Binder, use a kernel with `rust_binder`/`binder_linux`). A userspace fallback is a separate future R&D item, not part of the baseline architecture. This is honest about portability: Arch/CachyOS kernels generally provide Rust Binder or the `binder_linux` DKMS module.

### 9.4 Alternative IPC for host-facing control

Host↔guest control, Wayland frames, audio streams and input use Unix sockets/FDs (not Binder) because the host daemon is glibc Rust. AOSP services internally keep Binder/AIDL. Project-owned guest services (e.g., HAL bridges) may use AIDL over Binder where AOSP expects it, with Rust implementations.

---

## 10. Framework, services dependency graph and APK package management

### 10.1 Scope: keep AOSP real, minimize replacements

**Goal:** run AOSP `system_server` (Java, on ART) and core native services from the target build, rather than reimplementing the framework in Rust/Java shims. Many services assume Android's `init`, properties, SELinux, vold, netd, SurfaceFlinger etc.; our job is to provide the minimal environment and selectively bridge/replace host-hostile pieces while documenting every divergence.

Assumed v1 service set (subject to Phase 1/2 boot spike):

- **Binder context manager:** AOSP `servicemanager` if it works without SELinux enforcement; otherwise minimal documented adaptation/access-control hook. (Section 13 discusses SELinux absence.)
- **Graphics/display:** `surfaceflinger` (Bionic), graphics allocator/mapper AIDL HAL (Rust or AOSP minigbm-based), EGL/GLES/Vulkan via target Mesa/software; `andlink-guestd` display bridge.
- **Audio:** `audioserver` (AudioFlinger + AudioPolicyService), with a Rust AIDL audio HAL forwarding to host PipeWire (or null/software sink initially).
- **App runtime:** `zygote64`/app_process64 with ART, starting `system_server`.
- **Package/storage:** `installd` (AOSP) + host-provided data directories; vold/host storage volume integration likely replaced/bridged by `andlinkd` (no kernel partition/volume management). `PackageManagerService` and `ActivityManagerService` stay AOSP.
- **Input:** AOSP InputManagerService/InputFlinger inside system_server/native, fed by `andlink-guestd` injecting Wayland events.
- **Networking:** initially app sockets use host kernel networking via normal syscalls; DNS/resolver and `ConnectivityService`/netd integration via a Rust network broker or AOSP `netd` running in the session netns. No telephony. Strong per-app network isolation is a later phase.
- **Omitted / disabled on PC profile:** telephony/radio, SMS, mobile data, Wi-Fi HAL, NFC, Bluetooth (unless added via host PipeWire/BlueZ bridge later), camera (unless host camera bridge added), sensors/location (unless host portal bridge added), Android TV/auto/car services, update_engine/OTA, GMS. Feature XML must not advertise unsupported hardware/software.
- **SystemUI/Launcher:** not needed as desktop shell in v1 because host Wayland is the WM; minimal components (permission dialog UI? IME app? notification service?) are evaluated incrementally. If core framework requires a home activity, a tiny fallback home can be provided; this is not a full Launcher3/SystemUI integration.

> This is the highest-risk area of the project. Phase 2 (not Phase 1) starts with a minimal system_server bring-up and grows services only as needed, driven by a concrete app corpus. If AOSP system_server proves impractical outside Android init, the fallback is a carefully scoped **AOSP-derived minimal system service host** (still using AOSP framework classes/ART/Binder, no Rust rewrite of AOSP), but we do not assume that fallback until measured.

### 10.2 Dependency graph (conceptual)

```
host kernel: binderfs, DRM, memfd/dma-buf, namespaces
   |
   +-- servicemanager (Binder context manager; SELinux-free ACL handling)
   |
   +-- surfaceflinger ── graphics allocator/mapper HAL ── target Mesa/minigbm/software
   |        ^                         ^
   |        | virtual displays        | buffers/dma-buf
   |        |                         |
   +-- system_server (ART) ─────── andlink-guestd (Rust/Bionic, Binder client)
   |     ├── ActivityManagerService ── zygote64 ── app processes (ART + app DEX/.so)
   |     ├── PackageManagerService ── installd ── /data/app, signatures (apksig/Conscrypt)
   |     ├── WindowManagerService ── DisplayManagerService ── SurfaceFlinger
   |     ├── InputManagerService / InputFlinger ◄── andlink-guestd input injection
   |     ├── PowerManagerService / UserManagerService / SettingsProvider / AppOps / Permissions
   |     ├── AudioService ── audioserver (AudioFlinger/AudioPolicy) ── Rust audio HAL ── PipeWire
   |     ├── ConnectivityService / DNS ── netd or Rust network broker ── host kernel sockets
   |     └── StorageManagerService ── installd + Rust storage/vold bridge (no block volumes)
   |
   +-- libcore/ART closure: libnativehelper, ICU, Conscrypt/BoringSSL, SQLite, zlib, APEX jars
   +-- libandroidfw/libziparchive/AssetManager/resources
```

**Dependency notes:**
- ART depends on libnativehelper, libartbase/libbase/logging, zlib, libunwindstack, Bionic, linker; libcore additionally on ICU, Conscrypt/BoringSSL, libnativehelper, libjavacore; framework on libcore, native JNI (`libandroid_runtime`), Binder, input/graphics/audio libraries, resources/AssetManager, APEX-provided modules.
- PackageManagerService depends on installd, signing/apksig, permissions, storage paths, user manager, activity manager and settings; installation is driven through Binder by `andlink-guestd` so the Rust CLI does not reimplement package parsing/signing.
- The PC product config/overlays adjust feature declarations and config resources; they do not replace framework services.

### 10.3 APK package management flow

1. Rust CLI/`andlinkd` receives APK path, validates basic file/ABI metadata (optional preflight: x86_64 libs or no libs; rejects ARM-only early with clear error), forwards to `andlink-guestd`.
2. Guest bridge uses AOSP `PackageInstaller`/PackageManager Binder APIs (system privileges) to install/update/uninstall, with AOSP signature verification (v1/v2/v3/v4, `apksig`, Conscrypt) and AOSP permission/UID assignment (mapped to session UID range).
3. `installd` and PMS place files under the session `/data` view; app data is per-UID; host filesystem is never modified outside session data directory.
4. Launch is ActivityTaskManager/ActivityManager via guest bridge on the task's virtual display; the bridge queries task/window metadata (title, icon, package/activity) via Binder to tell the Wayland host window.
5. Split APKs: support `install-multiple` style sessions in Phase 2/3; instant apps/Play App Signing proprietary flows not supported; user-installed APKs from F-Droid/self-signed builds are the primary corpus.

---

## 11. Wayland-only display and input plan

### 11.1 Host side

- Rust crate `andlink-wayland` connects to the host compositor via `wayland-client` (or Smithay client toolkit): required core protocols `wl_compositor`, `xdg_wm_base`, `wl_seat`, `wl_output`, `wl_shm`; optional/preferred `xdg_decoration` (server-side decorations), `linux_dmabuf`, `wp_viewporter`, `wp_fractional_scale_v1`, `wp_presentation`, `zwp_primary_selection`/clipboard later.
- It opens one `xdg_toplevel` per Android task/window. Host compositor owns move/resize/stacking/workspaces/monitor placement and draws decorations (or host bridge draws client-side fallback if no `xdg_decoration`). Android's own window decorations are disabled for these tasks.
- Frame delivery: guest bridge sends buffer metadata + fd (dma-buf preferred, shm fallback) over Unix socket; host attaches `wl_buffer`, commits, handles configure/resize/focus/close and reports frame timing; protocol errors degrade gracefully.
- **X11 ban:** Cargo features for X11/Wayland libraries are disabled; CI verifies no `libX11`/`libxcb`/`libXext` in host/guest binaries/dependencies, no XWayland integration, and tests run with `DISPLAY` unset under headless Wayland. No X11 compatibility layer is provided.

### 11.2 Display bridge architecture

- For each new task, `andlink-guestd` asks Android DisplayManager/ActivityTaskManager to create a virtual display sized to the host window and launches/moves the activity there. SurfaceFlinger composes that display into a Surface provided by the guest bridge (ImageReader/NDK or minimal AIDL/private shim).
- Guest bridge receives composed frames: initial implementation locks/copies to shared memory (works with llvmpipe/software and simple apps); later uses AHardwareBuffer/gralloc native handles to export dma-buf fds and format/modifier/stride metadata to host for zero-copy Wayland import.
- Host window resize -> guest bridge resizes virtual display/task; Android config changes flow through WindowManager as on a real display. Host close -> finish/remove task; app background/foreground tied to display power/visibility and window state.
- Dialogs/popups inside an app task render in that task's virtual display. Separate activity tasks get separate toplevels. IME will eventually need a special Wayland surface/popup or host text-input protocol; physical keyboard input is Phase 2, full IME is later.

### 11.3 Input

- Wayland seat events (keyboard keymap/key events, pointer motion/button/axis, touch, later tablet/touchpad gestures) are read by `andlink-wayland`, forwarded over IPC to `andlink-guestd`.
- Guest bridge maps Wayland/xkb keymap (via xkbcommon on host or AOSP keylayout/keychar data) to Android keycodes and injects events into AOSP InputManager/InputFlinger targeted at the focused display/task (system permission). Pointer coordinates are translated into the virtual display coordinate space; window focus changes are propagated so Android focus matches host focus.
- Key character mapping, modifiers, repeat, layout switching, gamepad and IME composition are tracked as compatibility work. Input never goes through X11/XWayland.

### 11.4 Compositor compatibility matrix (planned)

- Tier 1 targets: KDE Plasma (Wayland), GNOME (Mutter), Sway/wlroots, Hyprland, labwc, Weston (testing).
- Core functionality must work with xdg-shell + wl_shm only; zero-copy and native decoration improve where xdg-decoration/linux-dmabuf are available. No compositor-private protocols required for basic operation. Fractional scaling/multi-output/HDR are phased.

---

## 12. PC device profile analysis

### 12.1 What Android 17/PC expects

- AOSP 17 `frameworks/native/data/etc/desktop_core_hardware.xml` declares (among others) `android.software.freeform_window_management`, `android.hardware.type.pc`, audio/mic/screen orientation/location basics, input methods, app widgets, backup, PiP, secondary displays, print, autofill, controls, etc. This is the upstream desktop profile file (replacing earlier device-specific `pc_core_hardware.xml` patterns).
- LineageOS PC additionally sets `PRODUCT_CHARACTERISTICS := desktop` and copies its own `pc_core_hardware.xml` (handheld-derived + PC/desktop additions) and a `pc-desktop-gms.xml` feature file declaring `com.google.desktop.gms` with a comment that Google's desktop builds of Chrome declare `uses-feature com.google.desktop.gms` so Play Store offers desktop Chrome. It also ships overlays/aconfig flags in `vendor/pc/ui` and a `pc` branch of `frameworks/base` with desktop WM Shell/SystemUI/window fixes (279 commits ahead at inspection, 300 files in the comparison) and Launcher3/Settings PC changes.

### 12.2 What our runtime should declare

- Use AOSP 17 **`desktop_core_hardware.xml`** as the base feature profile (Apache-2.0, upstream), curated to only advertise features we actually implement. Do **not** blindly declare every feature (e.g. `android.software.cts` must not be declared without CTS; camera/bluetooth/location/microphone only once backed by real runtimes; otherwise apps and Play Store may make false assumptions).
- Set `PRODUCT_CHARACTERISTICS := desktop` (and resulting product characteristics properties) in our product config.
- Declare `android.hardware.type.pc` to trigger PC behavior in framework/apps (window/desktop resource selection, pointer support, keyboard shortcuts, desktop Chrome behavior where applicable).
- `com.google.desktop.gms`: implement as an **opt-in/product-flavor feature declaration only** (pure XML string, no Google code). It may influence app resource selection for Google desktop apps, but we ship no GMS/Play Store/Chrome and cannot promise Play Store behavior or Play Integrity. Default profile excludes it unless the user/architecture explicitly enables a "Google desktop feature compatibility" flag. Document that this is a compatibility hint, not GMS.
- Add project overlays for PC behavior we need (default density, freeform/desktop config, pointer/keyboard config, task sizes). We can reference/reuse Apache-2.0 pieces of LineageOS PC `vendor/pc/ui` overlays with attribution if they apply; we do **not** take its bootable device tree, kernel, installer, HALs, proprietary Houdini/GMS, or mandatory SystemUI/Launcher desktop stack.
- PC profile in our architecture: because host Wayland is the real window manager, AOSP freeform/desktop window manager UI is not shown; PC features matter for app behavior (desktop resource qualifiers, Chrome/desktop apps, pointer/keyboard, multi-display configuration, window resize/lifecycle). Validate with apps that vary behavior on `android.hardware.type.pc` and on display metrics.

### 12.3 Divergence/limitations

- No Google Mobile Services, Play Store, Google Play services, Chrome preinstall, or Google-certified device profile. Play Integrity/Device Integrity cannot be promised and should be documented as unsupported.
- No CTS certification claim; declaring `android.software.cts` would be misleading. Compatibility is measured by our own test matrix + AOSP tests where runnable.
- Features not backed by real host bridges must be undeclared or clearly marked; the compatibility matrix (Section 17) is the source of truth.

---

## 13. Security sandboxing

Android's security model normally relies on SELinux, per-app UIDs, zygote specialization, seccomp, and kernel/init hardening. On a Linux desktop we cannot assume SELinux policy or root; we build a layered, explicitly documented Linux-native sandbox in Rust.

### 13.1 Layers

1. **Session user namespace + subordinate UIDs.**
   - Session setup in a user namespace; allocate a subordinate UID/GID range via configured `/etc/subuid`/`/etc/subgid` + `newuidmap`/`newgidmap` (unprivileged user namespaces are enabled on the host; subuid configuration is an installer prerequisite) so each app can run under a distinct mapped UID. Distinct UIDs are needed for per-app data ownership and Binder caller checks.
   - If subuid mapping is unavailable, an optional small privileged Rust helper (systemd/polkit) can allocate host UIDs and set up the session environment; core daemon still runs unprivileged. Document residual limitation in session-only mode.
2. **Per-app namespaces.**
   - Mount namespace: read-only runtime bundle at `/system`,`/apex`,`/linkerconfig`,`/product`,`/vendor`; private `/data/user/<uid>`; shared binder device node; selected `/dev/dri/renderD*`; private tmp; no host home, no Wayland socket, no host `/run` sockets except brokered channels.
   - PID namespace where feasible (apps cannot see host/system service processes via `/proc`); IPC/UTS namespaces as appropriate; network namespace/proxy in a later hardening phase (early phase may share host networking with clear warning, because unprivileged netns has no external connectivity without a userspace proxy).
   - No root, no new privileges (`no_new_privs`), dumpable cleared, rlimits/cgroup v2 limits (memory, pids, CPU, IO) via user session delegation if available.
3. **Landlock (host supports ABI 11).**
   - Per-app allowlist rules: read/execute runtime bundle, read/write only app data and designated shared-storage paths, no access to host home/config/other apps/Wayland socket/binder-control. Landlock applies even if mount namespace setup is partial.
4. **seccomp-BPF.**
   - Per-app and per-service allowlist profiles blocking `ptrace`, `mount` (for apps), `bpf`, `perf_event_open`, kernel module/kexec/reboot/keyctl where unneeded, namespace creation, etc.; `no_new_privs` set. Rust policy compiler emits filters (using a maintained Rust seccomp crate or libseccomp bindings); syscall profiles tested with escape-attempt tests. For AOSP services, profiles are permissive enough for their real needs, gradually tightened.
5. **Binder service access control.**
   - Android framework uses UID/PID/permission checks; `servicemanager` normally relies on SELinux `service_contexts`. Without host SELinux, we must ensure service registration/lookup is restricted: evaluate running AOSP `servicemanager` with a project access policy hook, or enforce service allowlists/UID checks in a Rust Binder context manager/proxy. Any change is documented (D-004). Apps cannot register system service names; only allowlisted services are reachable.
   - Binder caller UID/PID semantics under userns/subuid must be validated in Phase 1; permission enforcement depends on it.
6. **Sandbox integration point for app processes.**
   - Zygote/app_process fork path is AOSP code. Project-owned Rust target library `libandlink_sandbox` (compiled with AOSP Rust toolchain and linked via a minimal documented AOSP fork hook) applies Landlock/seccomp/rlimits/credentials in the child before app code runs. Mount/PID/net namespace setup may be done by a per-app launcher helper or the zygote child hook. If zygote-forked namespaces prove too invasive, Phase 1 fallback is per-app launch through an AOSP `app_process`-based launcher with sandbox wrapper (slower startup, no shared zygote preload); optimize later.
7. **Wayland/GPU/audio/network mediation.**
   - Apps never receive the Wayland socket; only host Rust `andlink-wayland` does. GPU render node access gives GPU memory/execution access; accept for v1, consider a GPU broker later. Audio via AOSP AudioFlinger/HAL. Network: host kernel sockets initially; later per-app netns + user-space proxy/DNS broker for isolation and permission enforcement. Clipboard/file pickers via portals/brokers with explicit user consent.
8. **Hardening services.**
   - system_server/zygote/surfaceflinger run in a system domain with Landlock/seccomp tighter than host but broader than apps; no host root. Log redaction, crash handling, core dump off. Signed runtime bundle verified before launch; no writable system files; data dir permissions.

### 13.2 SELinux and residual risks

- We do **not** claim Android's SELinux MAC guarantees. Host SELinux is typically disabled/different; AOSP services that call SELinux checks need a non-enforcing/adapted path. We compensate with namespaces, Landlock, seccomp, distinct UIDs and Binder ACLs, but this is a divergence that must be audited and documented. Residual risks: kernel attack surface via Binder/GPU drivers, side channels, host filesystem leakage if sandbox misconfigured, Binder service ACL bugs, no hardware-backed keystore/TEE (Keystore software implementation only, if any), no verified boot chain. Security testing is a first-class gate.

---

## 14. Licensing and compliance

### 14.1 Key findings

- **AOSP core:** ART is Apache-2.0; bionic is predominantly Apache-2.0/BSD; framework/native projects Apache-2.0; ICU under Unicode license; BoringSSL ISC-style; Conscrypt Apache-2.0; SQLite public domain; Skia BSD; Mesa MIT; many external libraries permissive. A per-artifact SBOM is mandatory.
- **libcore is not purely Apache-2.0.** AOSP 17 `libcore/LICENSE` is GPLv2 text, and `ojluni` sources carry Oracle copyright + GPLv2-only with **Classpath exception**; Android-specific parts are Apache-2.0; `libcore/METADATA` marks third-party licensing. Redistributing the runtime bundle must include the applicable source offer/source availability and notices; Classpath exception preserves linking with independent modules, but legal review is required and our Rust code must not copy GPL code. Document source/notice bundle generation in `aosp verify`/release.
- **Copyleft avoidance:** ATL is GPL-3.0; `art_standalone` includes GPL-licensed libcore/LICENSE and is avoided; `bionic_translation` is avoided (GPL). AOSP repositories can contain GPL/LGPL components (e.g. some external packages, tools); the build/runtime bundle must exclude GPL-3.0/AGPL and any unwanted copyleft components, and license scanning must run over staged artifacts, not just top-level repo metadata.
- **No proprietary redistribution:** No GMS/Google Play/services/Chrome/Google binaries, no Houdini/libndk_translation, no vendor firmware/GPU blobs, no LineageOS local-only `vendor/gbos-local` or proprietary apps. `com.google.desktop.gms` is only a feature-name XML entry if enabled; no Google code.
- **No certification/integrity promise:** No CTS certification or Play Integrity/Device Integrity guarantee; Android trademark/branding usage should be reviewed (avoid implying Google/Android certification; use "AOSP-derived" wording). Users installing their own GMS packages do so outside the project; we do not support/promise Play Store functionality.
- **Reference reuse:** a4l (Apache-2.0) and LineageOS PC (Apache-2.0) can inform ideas/patches with attribution/provenance; do not import GPL projects. Any reused code patch must be listed in the divergence ledger with license provenance.

### 14.2 Compliance tooling (Rust, CI)

- SPDX headers and license allowlist per project; generate CycloneDX/SPDX SBOM for runtime bundle and Cargo dependencies.
- `cargo deny`/audit for Rust (MIT/Apache-2.0/BSD/ISC/Unicode allowed; deny GPL/AGPL in project/host crates unless explicitly reviewed).
- Staged-bundle scanner: ELF/jar/file license notices, source-required component inventory (libcore/GPLv2+CE, any LGPL libs), generated `THIRD_PARTY_NOTICES` + corresponding source tarball/links for copyleft components.
- Forbidden-content check: no X11 libs, no proprietary binaries/GMS, no ARM translation blobs, no unexpected Android images/kernels.

---

## 15. Rust workspace design

### 15.1 Host workspace (glibc, built with system Cargo)

```
Cargo.toml                  # workspace
rust-toolchain.toml         # pinned stable toolchain
crates/
  aosp-cli/                 # binary behind ./aosp; command dispatch, UX, --json
  aosp-manifest/            # XML manifest parser (include/extend/remove, groups, link/copy files), Android version/SDK guard
  aosp-lock/                # lock schema, resolution, pin verification, SBOM metadata
  aosp-git/                 # git plumbing/operations, mirror/fork management, atomic checkouts, worktrees
  aosp-patch/               # patch series generation/apply/check, equivalence with fork trees, rebase helpers
  aosp-build/               # AOSP Soong/Kati orchestration, env setup, module builds, staging, caching keys
  aosp-update/              # upstream channel checks, dry-run planning, conflict simulation, Android 18 guard
  aosp-verify/              # integrity, license/X11/proprietary guards, bundle checksums, SBOM
  andlink-common/           # shared types/config/paths/protocol, error handling
  andlink-ipc/              # host<->guest framed protocol, SCM_RIGHTS fd passing, versioning
  andlink-sandbox/          # userns/subuid, mount/pid/net ns setup, Landlock, seccomp, cgroup/rlimits policies
  andlink-wayland/          # Wayland client bridge: xdg-toplevel per task, dmabuf/shm, decorations, input capture
  andlinkd/                 # binary: session supervisor, service lifecycle, package/launch API, brokers
  andlink-pkg/              # APK preflight (zip/ABI/manifest), install staging, bundle/runtime packaging helpers
  andlink-audio/            # optional host PipeWire bridge
  andlink-network/          # optional host network/DNS proxy
  andlink-cli/              # optional thin client to talk to andlinkd (or subcommands in aosp-cli)
```

All host logic/tooling is Rust; `./aosp` is only a tiny bootstrap wrapper to build/exec the Rust CLI. Declarative AOSP build files (`.mk`, `.bp`, XML overlays) are generated or checked as configuration data, not imperative project code.

### 15.2 Target/guest Rust crates (Bionic x86_64, built with AOSP toolchain/Soong)

```
guest/andlink-guestd/       # Rust binary/service: Binder/AIDL client, virtual display lifecycle,
                            # window metadata, frame export, input injection, install/launch RPC
guest/andlink-sandbox-guest/# staticlib linked into zygote/app_process fork path for Landlock/seccomp/rlimits
guest/andlink-servicemgr/   # optional Rust Binder context manager / ACL filter if AOSP servicemanager
                            # cannot be used without SELinux (pending Phase 1 spike)
guest/andlink-hal-audio/    # optional Rust AIDL audio HAL -> host PipeWire bridge
guest/andlink-hal-gfx/      # optional Rust AIDL graphics allocator/composer bridge if not using AOSP minigbm service
guest/andlink-proto/        # shared IPC protocol (no_std/std portable subset; host crate and guest crate share schema)
```

- Guest crates use AOSP's Rust toolchain and Android `x86_64` target (Bionic); Cargo may drive compilation with the AOSP sysroot/linker in Phase 1, but Soong `rust_binary`/`rust_library` + AIDL codegen is the preferred integration to get AOSP Binder/AIDL Rust bindings and link against Bionic libs. These crates are linked/installed into the runtime bundle by `aosp stage`.
- The shared `andlink-proto` crate is compiled into both host and guest (same Rust source, different targets); it must avoid libc-dependent types except via explicit fd passing.

### 15.3 Dependency choices (to validate in Phase 1)

- Host: `clap`, `serde`/`toml`/`serde_json` or CBOR, `tokio` or `async-io`/threads, `anyhow`/`thiserror`, `tracing`, `blake3`/`sha2`, `nix`/`rustix`, `wayland-client`/`wayland-protocols`, `xkbcommon`, `smithay-client-toolkit` (Wayland only), `landlock`, seccomp crate (`seccompiler` or `libseccomp`), `pipewire` bindings or Rust PipeWire API, `git2` or git CLI subprocess (prefer git CLI for full compatibility/performance with huge repos), `quick-xml` for manifest parsing. Every dependency passes license/security audit; avoid heavy async if not needed.
- Version pinning: Cargo.lock committed; `cargo deny`; SBOM; no X11 feature flags.

---

## 16. Testing plan

### 16.1 Build/tooling tests

- Manifest/lock parser fixtures: AOSP 17 manifest (1,089 projects, link/copy files, groups), includes/extensions, malformed XML, Android 18 rejection, SDK guard, floating revision rejection, checksum mismatch.
- Git sync tests against local bare repos: clone/fetch/checkout, fork ancestry checks, partial/shallow behavior, offline mode, dirty-tree protection, concurrent sync, copy/link files, rollback.
- Update tests: simulated upstream QPR/security tag; patch rebase conflict dry-run; verify no writes on `--check`/`--dry-run`; Android 18 channel move fails closed; stability of lock when no update.
- Patch equivalence: patch series applied to upstream yields same tree as fork; `verify` catches drift, missing divergence records, license violations, forbidden X11/proprietary content.

### 16.2 ART / Bionic / native tests

- AOSP ART built-in tests/gtests subset on target; hello DEX, multidex, reflection/invoke-custom/hidden API, JNI, threads/GC stress, class loading, dex2oat AOT + JIT; original obfuscated DEX (e.g. open-source R8-obfuscated app) verifies real ART behavior; assert no JVM/translator path.
- Bionic linker tests: native `.so` load via JNI; NDK API smoke tests; Bionic libc/linker namespace behavior; app native libs in read-only data dir; error reporting for ARM-only APKs; 16KB page-size considerations if relevant on x86_64 (check AOSP 17 alignment flags).
- Native graphics tests: EGL/GLES conformance smoke (software first, then target Mesa on Intel/AMD GPUs); Vulkan later.
- Runtime bundle tests: linker/PT_INTERP paths, mount namespace view, missing lib diagnostics, no host glibc dependency in Bionic ELF (readelf NEEDED scan), no X11 libs.

### 16.3 Services / integration tests

- Session boot smoke: servicemanager + SurfaceFlinger + zygote/system_server reach stable state; logcat/dumpsys equivalents via guest bridge; service dependency failures actionable.
- Binder tests: registration/lookup, transaction + fd passing, death notification, UID permission checks, cross-userns behavior.
- Package manager: install/update/uninstall, signature verification (own keys, F-Droid APKs), split APK later, data directory isolation, permission prompts/AppOps.
- Window tests: launch activity → virtual display → frame → Wayland toplevel; resize, close, focus, multiple windows/tasks, dialogs, configuration changes, app lifecycle; host compositor tests on headless Wayland (e.g. Sway headless/Weston headless) and real KDE/GNOME/Sway.
- Input tests: Wayland keyboard/pointer event injection, coordinate mapping, modifiers, focus routing, keylayout; no X11.
- Audio/network/storage tests: AudioTrack playback to null/PipeWire sink; TCP/UDP/DNS; app private/shared storage; permission enforcement.
- Wayland-only gate: test environment with no X server/XWayland and `DISPLAY` unset; static scan of runtime bundle and host crates for X11 dependencies; assert no XWayland socket usage.

### 16.4 Sandbox tests

- Escape/negative suite: app tries to read host home/config/other app data, open Wayland socket, ptrace host/service, mount, create namespaces, open binder-control, access block devices, connect to forbidden services, exceed memory/pids/fds; verify denial via Landlock/seccomp/namespaces/Binder ACL.
- Verify per-app UIDs/Binder caller identity; verify service allowlist; verify cgroup/rlimit enforcement; verify no core dumps; verify data dir permissions.
- Verify sandbox does not break legitimate app native JIT (mmap PROT_EXEC/memfd), GPU render nodes, app data access.

### 16.5 Compatibility and update tests

- App corpus across categories (Compose/Kotlin, Flutter, React Native/Hermes, games/Unity if x86_64, browsers, F-Droid utilities, native-heavy apps) run on x86_64; documented exclusions for ARM/native-binary apps, GMS/Play Integrity-dependent apps, camera/telephony-dependent apps.
- Performance smoke (cold start, window resize, frame pacing, memory); leak/crash checks.
- Update pipeline drill: lock refresh to a new Android 17 security/QPR tag, patch rebase, rebuild, full smoke; rollback to previous bundle; verify old lock reproducible/offline.

---

## 17. Compatibility matrix (planned)

Legend: ✅ planned/target; ◐ partial/later phase; ❌ unsupported by design/out of scope; TBD = spike required.

| Area | v1 target | Notes |
|---|---|---|
| Android version | ✅ Android 17 only (locked; currently `android17-qpr2-release` from `android-latest-release`) | Android 18 refused unless explicit major migration |
| Architecture/ABI | ✅ x86_64 (Bionic); ❌ x86 32-bit, arm64, arm | No ARM translation; ARM-only APKs rejected with diagnostic |
| DEX execution | ✅ ART interpreter/JIT/AOT/dex2oat/JNI/multidex/GC/threads | Genuine AOSP ART only; no JVM/DEX translation |
| Framework/services | ◐ AOSP system_server + core services; PC profile | Scope grows by app corpus; major Phase 1/2 risk |
| APK install | ✅ install/update/uninstall, v2/v3 signatures; ◐ split APK; ❌ instant apps/Play | AOSP PMS + installd + apksig/Conscrypt |
| Windows/Wayland | ✅ one xdg-toplevel per task via per-task virtual display; ✅ resize/focus/close; ◐ dialogs/IME/multi-window edge cases | Existing compositor is host WM; no Android desktop/SystemUI shell in v1 |
| Wayland compositors | ✅ KDE/GNOME/Sway/wlroots/Hyprland/labwc/Weston; ❌ X11/XWayland | No X11 libs/features; shm fallback always |
| Graphics | ◐ software → target Mesa GLES/EGL; ◐ Vulkan; ❌ vendor blobs | Target Bionic Mesa/minigbm; hardware GPU Phase 3 |
| Input | ✅ keyboard/mouse/touch basic; ◐ touchpad gestures/gamepad/IME | Wayland input injection via guest bridge |
| Audio | ◐ AudioFlinger/audioserver → PipeWire (or null sink) | MediaCodec/DRM later/limited |
| Networking | ✅ host kernel TCP/UDP/DNS initial; ◐ per-app isolation/proxy; ❌ telephony/mobile data | AOSP ConnectivityService/netd integration TBD |
| Storage | ✅ app private data + APK staging; ◐ shared storage/SAF/XDG dirs; ❌ USB volumes | Rust storage/vold bridge instead of vold volumes |
| PC profile | ✅ `android.hardware.type.pc`, desktop characteristics/overlays; optional `com.google.desktop.gms` feature | No GMS/Play Store/Play Integrity; no CTS claim |
| Bluetooth/NFC/camera/sensors/location | ❌ v1; ◐ optional host portal bridges later | Do not advertise unsupported features; PC profile curated |
| Security | ✅ namespaces/Landlock/seccomp/UID sandbox/Binder ACL; ❌ SELinux MAC; ❌ hardware keystore/TEE/verified boot | Document residual risk; no root |
| Packaging | ✅ signed runtime bundle + SBOM/notices; ✅ Arch/CachyOS native packaging target | systemd user service; prebuilt runtime for dev host |
| Updates | ✅ lock-based Android 17 security/QPR updates with dry-run/patch rebase | Fails closed on Android 18 |

---

## 18. Roadmap and gates

### Phase 0 — Research/architecture (this report)
Exit: architecture approved; scope/risks agreed.

### Phase 1 — Foundations and feasibility gates (est. 6–10 weeks, parallelizable)
1. **Repo/tooling skeleton (Rust):** main repo, Cargo workspace skeleton, manifest/lock parser, sync/status/diff/apply-patches/verify/update commands, Android 17 lock generation from official manifest, fork/mirror bootstrap, CI.
2. **Build infrastructure:** provision build server; sync pinned Android 17 tree; build minimal target module closure; stage first runtime bundle (Bionic/linker, ART, libcore, minimal native libs, test binary); verify reproducible staging/SBOM.
3. **ART/Bionic spike (G1):** run target ART on x86_64 Bionic in user/mount namespace with multidex DEX + JNI + native `.so`; run dex2oat AOT and JIT; verify ART identity.
4. **Binder spike (G2):** shared binderfs in userns, AOSP servicemanager, Binder transaction + fd passing, Binder NDK/Rust bridge, UID mapping test; test Rust Binder protocol compatibility on host kernel.
5. **Host/Wayland skeleton:** daemon session launch, Wayland client opens xdg-toplevel on headless Wayland, shm frame path, input capture prototype; no X11.
6. **Sandbox spike:** per-app userns/subuid + mount ns + Landlock + seccomp apply to a test Bionic process; escape tests pass.
Exit gates: G1 ART+Bionic native DEX/app, G2 Binder+bridge, G3 sandbox/Wayland vertical smoke. If G1/G2 fail structurally, record measured reasons and stop/replan before framework work.

### Phase 2 — Minimal Android runtime vertical slice (est. 8–14 weeks)
- Boot minimal AOSP services: servicemanager, SurfaceFlinger, audioserver, zygote64 + system_server (subset) with PC profile; resolve property/linkerconfig/APEX/SELinux-free startup issues; Rust guest bridge registers/controls services.
- Package install via PMS/installd; launch real open-source APK Activity on per-task virtual display; software rendering to host Wayland xdg-toplevel; input injection keyboard/pointer; window resize/close/focus.
- Per-app sandbox/Landlock/seccomp integrated into launch path; Binder ACL/service allowlist; app data dirs; logging/diagnostics.
- Gate G4: at least a target corpus of simple/medium open-source x86_64 APKs (Compose/Flutter/NDK etc.) install, launch, render in separate native Wayland windows, respond to input, and survive security tests.

### Phase 3 — Compatibility and hardening (est. 12–20 weeks)
- Hardware GPU: target Bionic Mesa/minigbm, dmabuf zero-copy, GLES/Vulkan; multi-window/task mapping refinements, dialogs, lifecycle/focus, multi-monitor/scale.
- Audio PipeWire bridge; network/DNS integration and per-app isolation; shared storage/portal; clipboard/drag-drop; IME; notifications/system dialogs as needed.
- Broader app corpus, AOSP tests, performance/caching, crash recovery, cgroup limits, seccomp profiles tightening, Binder/UID security audit, license/SBOM release pipeline.
- Gate G5: compatibility matrix levels met for documented tier; no X11 dependency; security review passed.

### Phase 4 — Productization on Arch/CachyOS (est. 6–10 weeks)
- Packaging (AUR/Arch package or self-contained bundle+systemd user service), installer for prerequisites (subuid, binder/kernel check, udev/DRM permissions), `./aosp doctor`, uninstall/update.
- PC profile polish, optional Google desktop feature flag (no GMS), desktop integration files (launchers/icons), documentation, diagnostics/log collection, release signing, reproducible bundle + NOTICE/source archives.
- Gate G6: installable/upgradable runtime on target distro with prebuilt bundle; release checklist/SBOM approved.

### Phase 5 — Ongoing maintenance (continuous)
- Monthly security / quarterly QPR update workflow via `aosp update --dry-run` → PR → rebase/test/release; regression corpus; performance; selective optional hardware bridges (camera, sensors, Bluetooth, location) only if prioritized; upstreaming suitable patches to AOSP where possible.

---

## 19. Risks and mitigations

| # | Risk | Severity | Likelihood | Mitigation / decision point |
|---|---|---|---|---|
| R1 | AOSP `system_server` / core services do not come up outside Android `init`/SELinux/vold/netd | Critical | High | Phase 2 vertical slice first with minimal service set; Rust host/guest bridges for host-hostile services; fallback to AOSP-derived minimal service host if measured necessary; avoid rewriting AOSP broadly. |
| R2 | AOSP build cost/time exceeds budget (incl. current host inability) | High | High | Dedicated build server/CI; module-only builds (`banchan`, product subset); prebuilt signed runtime bundle for dev/target; incremental Soong cache; no full images. |
| R3 | Host kernel Binder variant incompatible/missing; UID/permission semantics across userns | High | Medium | Phase 1 Binder spike; require binderfs; test Rust Binder + C binder; subuid/newuidmap or privileged helper; no-kernel fallback documented as future R&D, not baseline. |
| R4 | Graphics stack (target Bionic Mesa/minigbm, dmabuf Wayland, GPU diversity) | High | High | Software rendering first for vertical slice; target Mesa/minigbm in Phase 3; dmabuf with shm fallback; per-GPU testing matrix; no vendor blobs. |
| R5 | ART/Bionic runtime bundle integration (APEX layout, boot image, linker namespaces, properties) | High | Medium | Phase 1 ART gate; exact bootclasspath boot image; minimal property service/linkerconfig; AOSP tests; fail-loud diagnostics. |
| R6 | Security model weaker without SELinux; sandbox escape/kernel surface | High | Medium | Layered userns/mount/PID/Landlock/seccomp/UID/Binder ACL; security tests as gates; privilege-minimal daemon; no root; document residual risk; optional helper audited. |
| R7 | Licensing/copyleft (libcore GPLv2+CE etc.) and trademark/GMS expectations | Medium | Medium | SBOM/notice/source compliance in CI; legal review before distribution; no GMS/proprietary; no Play Integrity/CTS claims; no GPL-3.0 reuse. |
| R8 | Upstream change/QPR rebase conflicts; Android 18 drift | Medium | Medium | Pin SHAs + Android 17 guard; small patch series; `update --dry-run` conflict simulation; lock stays reproducible; explicit major migration only. |
| R9 | Wayland shell/window mapping/IME/input edge cases | Medium | Medium | One virtual display per task; start with basic pointer/keyboard; headless Wayland + real compositor tests; phased IME/decorations; no X11 fallback by design. |
| R10 | App compatibility gaps (ARM-only libs, GMS-dependent apps, hardware-dependent apps) | Medium | High | Honest compatibility matrix and diagnostics; x86_64/F-Droid corpus; document unsupported features; optional host bridges later; no false feature declarations. |
| R11 | Fork/mirror sprawl and maintenance burden | Medium | Medium | Mirror only runtime manifest set; automate with Rust tooling; patches/divergence ledger; CI sync/verify; consider self-hosted mirror if GitHub limits. |
| R12 | Performance overhead (buffer copies, per-app startup, monitoring) | Medium | Medium | Phase 1 measure; dmabuf zero-copy, zygote reuse later, targeted build caching; set performance targets per phase. |

---

## 20. Divergence ledger (initial)

Every divergence will be recorded in `docs/divergences/` (ID, project, commit/patch, rationale, upstreamability, license, owner). Initial expected items:

| ID | Project/area | Divergence | Reason / alternative |
|---|---|---|---|
| D-001 | Main repo `product/` | Project PC x86_64 product config, curated feature XML/overlays, build targets that stage a runtime bundle rather than images | Required by Linux-hosted/no-system-image architecture; AOSP build format is declarative config. |
| D-002 | `bionic` (only if needed) | Relocatable runtime root support in linker (only if unprivileged mount namespace bind-mount approach proves unavailable) | Prefer zero patches; mount namespace tested on target host. |
| D-003 | `frameworks/base`/`app_process` (minimal) | Hook to apply project Rust `libandlink_sandbox` (Landlock/seccomp/rlimits/namespaces) in app process creation | Replace Android SELinux/zygote hardening on non-SELinux host; keep hook tiny and documented. |
| D-004 | `system/core` servicemanager or service layer (only if needed) | Non-SELinux Binder service access control (hook or Rust context manager/proxy) | Host lacks Android SELinux policy; preserve service isolation. |
| D-005 | `frameworks/native` (only if needed) | Thin AOSP C++ shim exposing virtual-display surface/frame access if public APIs insufficient | Keep Rust guest bridge; avoid big SurfaceFlinger changes. |
| D-006 | Storage/network host-hostile services | Rust brokers replace/bridge `vold` volume management and `netd`/Connectivity host integration as needed | Host has no Android partitions/kernel netd setup; keep framework services where feasible. |
| D-007 | SystemUI/Launcher | Omit Android desktop shell/taskbar/Launcher in v1; host Wayland compositor is window manager | Required for native Wayland windows and minimal dependencies; revisit for app compatibility. |
| D-008 | `external/mesa3d`, `external/minigbm` (if needed) | Android-target build/config patches for host DRM GPU support (reference LineageOS PC Apache-2.0 changes) | Needed because host glibc Mesa cannot load in Bionic processes. |
| D-009 | Product features | Optional `com.google.desktop.gms` feature XML (no GMS) | App resource selection compatibility only; default off; documented no Play Integrity. |
| D-010 | Product/services | Disable telephony/radio/BT/camera/sensors/location services & features until host bridges exist | Avoid false feature declarations and unnecessary services. |
| D-011 | PC profile resources/overlays | Use/adapt AOSP 17 `desktop_core_hardware.xml` + selected PC overlays/config | PC app behavior; no full LineageOS PC desktop stack. |

---

## 21. Open questions and Phase 1 spikes

1. **AOSP system_server bootstrap:** which minimal set of native services/properties/linkerconfig/APEX modules is required; can `servicemanager` work without SELinux using a small ACL hook? (Spike in Phase 2 prep.)
2. **Rust Binder compatibility:** validate AOSP libbinder/Binder NDK transactions on the host's `rust_binder` with unprivileged userns/binderfs and distinct UIDs.
3. **Virtual-display frame bridge:** validate DisplayManager virtual display + ImageReader/Surface + NDK/AIDL path from Rust guest bridge; measure copy vs dmabuf; confirm task/window-to-display mapping and input routing.
4. **Target Mesa/minigbm:** build target Bionic Mesa for host Intel/AMD DRM in AOSP 17; verify EGL/GLES/Vulkan and dmabuf export to the host compositor.
5. **Zygote sandbox hook vs per-app launcher:** determine least invasive way to apply namespaces/Landlock/seccomp to app processes while retaining real ActivityThread/zygote behavior.
6. **Networking model:** minimal AOSP ConnectivityService/DNS integration vs Rust proxy; per-app network isolation without host root.
7. **Audio HAL:** simplest real AOSP audio path (AudioFlinger ↔ Rust AIDL HAL ↔ PipeWire) and MediaCodec scope.
8. **Build module closure:** compute exact minimal `PRODUCT_PACKAGES`/Soong target list and staging rule on build server; measure build time/space/cache behavior.
9. **License review:** confirm distribution obligations for libcore GPLv2+CE and any transitive LGPL/GPL components; approve allowlist and notice/source bundle.
10. **Fork hosting:** decide GitHub org vs self-hosted GitLab/mirror and automation API for mirroring/forking; keep main repo independent of host.

---

## 22. References (inspected 2026-12-16)

- AOSP manifest: `https://android.googlesource.com/platform/manifest`; `refs/heads/android-latest-release` (commit `4d72de2fe043005a7b716283d562c4211bd9f02c`, default revision `android17-qpr2-release`); tag/branch `android-17.0.0_r2`; `default.xml` (1,089 projects). Full inventory: `docs/phase-0/aosp-17-projects.md`.
- AOSP 17 files (tag `android-17.0.0_r2`): `frameworks/native/data/etc/desktop_core_hardware.xml`; `build/envsetup.sh` `banchan` + `build/make/banchanHelp.sh`; `build/release/flag_values/cp4a/RELEASE_PLATFORM_SDK_VERSION_FULL.textproto` (37.2); `art/runtime/Android.bp`; `art/tools/buildbot-build.sh`; `libcore/LICENSE`, `libcore/ojluni/...` headers, `libcore/METADATA`; `art/NOTICE`.
- LineageOS PC device tree: `https://github.com/mateusseiboth/android_device_pc_x86_64` branch `lineage-24.0` (README, `device.mk`, `BoardConfig.mk`, `local_manifest.xml`, `patches/`, `rootdir/pc-desktop-gms.xml`); LineageOS `frameworks/native` `pc_core_hardware.xml`; `https://github.com/mateusseiboth/android_vendor_pc_ui` (`DESIGN.md`, overlays, `pc_ui.mk`); `mateusseiboth/android_frameworks_base` `pc` branch comparison (279 commits ahead of `lineage-24.0` at inspection).
- Reference projects in `/tmp/opencode/phase0/`: `a4l` (README, ADRs, `docs/art-host-spike.md`, `docs/framework-bootstrap.md`, `PROVENANCE.md`, tooling); `acl` (README, CMake, build scripts); `atl` (README, `doc/Architecture.md`, `art_standalone`, `bionic_translation`); licenses as noted.
- Host inspection commands/facts: `uname -r` = 7.3.8-1-cachyos-bore-lto; `/proc/config.gz` (`CONFIG_ANDROID_BINDER_IPC_RUST=y`, `# CONFIG_ANDROID_BINDER_IPC is not set`, `CONFIG_USER_NS=y`, `CONFIG_SECCOMP_FILTER=y`, `CONFIG_SECURITY_LANDLOCK=y`); `/proc/filesystems` contains `binder`; unprivileged `unshare -Urm` + `mount -t binder` succeeded; Landlock ABI 11; 4 CPUs, ~15 GB RAM, ~61 GB free disk; `repo` not installed.
