# Android-Linux (working name)

A Linux desktop runtime that executes genuine Android 17 applications as native
Wayland windows, using the approved two-domain architecture: a glibc Rust host
runtime and an Android-target (Bionic/linker/ART/AOSP) runtime bundle supervised
by it.

## Current status

- **Host runtime foundation:** `crates/` implements the production host runtime
  (`droidlinux-sandbox`, `droidlinux-runtime`, `droidlinuxd`, `droidlinux`): config/doctor,
  shared session user/mount/PID namespace, binderfs, multi-UID app tasks,
  Landlock, baseline seccomp, persistent `/data`, control socket, restart
  policy, single-instance lock and graceful shutdown.
- **Demand-driven Android lifecycle:** `droidlinuxd` starts with only its
  host process and control socket when `[daemon] android_on_demand = true`
  (the default), so Linux boot/idle uses no Android or GPU-daemon memory. The
  first `launch`, `install`, `uninstall` or `applications` request starts the
  GPU daemons and Android session on demand; when the last app presenter closes
  and `idle_shutdown_ms` (default 10000 ms) elapses with no operations running,
  `droidlinuxd` gracefully stops the session and GPU daemons and returns to
  `session: state=idle`, preserving persistent `/data` and installed apps for
  the next launch. Set `android_on_demand = false` to opt into the previous
  eager-start behavior where the Android session keeps running continuously.
- **Android properties/ServiceManager:** genuine property service (Rust,
  `/dev/__properties__`, property_info, task ACLs), genuine AOSP 17
  servicemanager and hwservicemanager (pinned forks/patches under `android/`)
  are built and individually probed.
- **Graphics HAL (B1):** host-backed `IAllocator/default`, mapper
  `mapper.droidlinux.so` and `IComposer/default` (composer3 V5) live in
  `android/graphics/` and are built by `scripts/build-graphics-hal.sh`.
  The graphics HAL probe passes allocator/mapper allocation+import+lock+pixel
  checks and composer capability/client/callback/configuration/validate/
  accept/present/vsync/virtual-display checks against the development payload.
- **GPU forwarding (hardware acceleration):** Android-Linux owns a GPU
  forwarding stack adapted into `android/gpu/forward/` (GPL-3.0-or-later):
  the guest Vulkan ICD `vulkan.droidlinux.so` forwards Vulkan calls over a
  shared-memory ring to the host `droidlinux-gpu-server`, which replays them
  directly on the host NVIDIA/AMD/Intel Vulkan driver. GLES runs through ANGLE
  over that Vulkan ICD, and `droidlinux-gpu-allocator` supplies
  modifier-backed/linear DMA-BUF memory without CPU readback or per-frame
  pixel copies. Build with `scripts/build-gpu-forward.sh --install --stage`.
  The genuine Bionic x86_64 SwiftShader Vulkan ICD remains available from the
  pinned source as a fallback development artifact.
- **APK preflight, install/uninstall/launch (dev payload):** host-side `droidlinux
  apk inspect/check` validates ZIP/manifest metadata, signature scheme presence,
  x86_64 ABI policy and split rejection; signed test APK source is under
  `tests/apk/`. `droidlinux install <FILE.apk>` stages the APK inside the session
  `/data`, installs it through genuine `cmd package install` ->
  PackageManager/installd, and adds/updates an XDG host desktop shortcut.
  `droidlinux uninstall <PACKAGE>` removes it through genuine `cmd package
  uninstall` and deletes the shortcut. `droidlinux launch <PACKAGE> [ACTIVITY]`
  resolves the launcher activity through PackageManager and starts it through
  genuine `cmd activity start-activity -W` -> ActivityManager/Zygote. Verified
  on the development payload with the test APK: install/uninstall report
  `Success`, the shortcut is added/updated/removed, Zygote forks the app
  process, and `MainActivity` is created and resumed.
- **Native Wayland presentation (dev payload):** genuine SurfaceFlinger and the
  composer3 HAL publish composited frames as DMA-BUFs over a display socket,
  with DRM syncobj release fences. `droidlinuxd` launches the host glibc
  `droidlinux-presenter` helper on app launch; it imports the DMA-BUF through
  Wayland dmabuf/viewporter on a synchronized subsurface of a native xdg-shell
  window (no X11/XWayland), using the installed app label for the title and the
  managed desktop entry id for window/icon association. It requests
  server-side decorations so the host compositor draws the titlebar (close,
  maximize, minimize and resize), reports the configured window size to the
  composer HAL so Android recreates the primary display at that geometry
  (scaling the frame to fill the window until Android matches it), adapts
  Android density to the window size, and exits cleanly on the titlebar close
  request. Verified with GfxBench on KWin Wayland with hardware acceleration
  rendering non-blank content that stays fitted across resizes.
- **Native Wayland mouse and keyboard input (dev payload):** the host
  `droidlinux-presenter` also owns `/data/.droidlinux-input.sock` and translates
  native Wayland pointer and keyboard events into compact commands for the
  guest-side native `android/input/droidlinux_input_bridge.c` helper. Keyboard translation uses
  the compositor's active XKB keymap (including layout changes, modifiers, dead
  keys through compose, and host-side key repeat), maps characters through
  Android's `Virtual.kcm` reverse table, and falls back to
  `ACTION_MULTIPLE` text for characters that cannot be represented as a
  keycode. Mouse translation emits hover, button, motion, and scroll events
  with coordinates mapped from the presented window to the current Android
  display geometry. `droidlinux-input-bridge` is a native Bionic C process
  (no Java/ART/JNI runtime) that serializes genuine Android
  `KeyEvent`/`MotionEvent` Parcels and transacts directly with
  `android.hardware.input.IInputManager` over the NDK Binder API as the system
  UID, so input still travels through the real
  InputManager/InputDispatcher/WindowManager path; it never changes the host
  keyboard layout. Verified on KWin Wayland with the test APK: mouse clicks
  activate the UI button, typed text matches the active host layout for both
  configured `fr` and `us` layouts, and the host `kxkbrc` is left unchanged.
- **Desktop screensaver removal (pinned source patch):**
  `android/patches/frameworks-base/0001-disable-dreams-screensaver.patch`
  disables Android dream/screensaver policy and non-doze dream starts while
  preserving doze support. The development bundle keeps the display on and
  awake through runtime display settings (screen-off timeout,
  stay-on-while-plugged-in and wake-up).
- **Framework boot fallback-alarm fix (pinned source patch):**
  `android/patches/frameworks-base/0002-deliver-fallback-alarms-via-delivery-tracker.patch`
  makes the no-`/dev/alarm` fallback deliver triggered alarms (including
  standalone/direct-listener alarms such as the minute time tick) through
  `DeliveryTracker` instead of dereferencing a null `PendingIntent`, which
  otherwise crashed `system_server` on every boot. The ordered
  `frameworks/base` patch series is verified against the pinned r2 commit and
  recorded in `android/upstream.lock.toml` (validated by
  `scripts/phase2/validate-frameworks-base-patch.sh`); it takes effect in the
  production pinned-source bundle rebuild (B8), while the development overlay
  currently stages the equivalent patched `services.jar` dex.
- **Window-size-driven density (pinned source patch):**
  `android/patches/frameworks-base/0003-use-active-mode-dpi-for-logical-density.patch`
  derives the internal display's logical density from the active display mode
  DPI reported by the composer HAL instead of the fixed static panel density,
  so the Android UI scales when the Wayland window is resized.
- **Desktop-style full-window apps (pinned source patch):**
  `android/patches/frameworks-base/0004-hide-system-bars-for-desktop-windows.patch`
  permanently hides the status and navigation bars in
  `DisplayPolicy.updateSystemBarsLw`, so every app fills its native Wayland
  window without reserving empty system-bar space.
- **Host-backed internet networking (dev payload):** the Android session
  shares the host network namespace instead of creating a separate guest netns
  or NAT configuration, so Android sockets use the host's real interfaces, IP
  address, gateway and DNS directly. `droidlinuxd` publishes a read-only
  `/run/droidlinux-net/config.json` description of the host's current addresses,
  default routes, DNS servers and search domains; the launcher-injected
  `android/launcher/HostNetworkAgent.java` registers a genuine ConnectivityService
  `NetworkAgent` with that host configuration (no shell/guest DNS override).
  `scripts/patch-guest-network.sh` deterministically applies the host-netns
  compatibility patches to netd, DnsResolver, libnetd_updatable, DNS helper and
  ConnectivityService (skip privileged netd/BPF/iptables/SO_MARK/SELinux setup
  while keeping the genuine services and DNS/Connectivity validation). Canonical
  AOSP source deltas are recorded under `android/patches/`; the installer invokes
  the patch script on the staged bundle. Verified on the development payload:
  ConnectivityService registers network 101 (ETHERNET), NetworkMonitor validates
  `connectivitycheck.gstatic.com` and `www.google.com`, and DNS queries use the
  host resolver through the host interface.
- **Googlebook guest identity:** `scripts/install.sh` runs
  `scripts/patch-guest-googlebook.sh` on the staged bundle so Android reports an
  x86_64 Googlebook Acer 14 (`google/googlebook_acer_14/googlebook_acer_14`,
  `user/release-keys`, desktop characteristics) instead of the AOSP emulator
  image. The patch removes emulator-only build properties, `ro.kernel.qemu`,
  goldfish/ranchu SoC props, test-keys/userdebug identifiers and emulator RROs,
  and declares the PC features (`android.hardware.type.pc`, `com.google.desktop.gms`,
  Ethernet, USB host, freeform windows) for the Googlebook desktop experience. The rewrite is deterministic and idempotent.
- **Host filesystem picker integration (dev payload):** Android document
  intents (`OPEN_DOCUMENT`, `CREATE_DOCUMENT`, `OPEN_DOCUMENT_TREE`,
  `GET_CONTENT`) are handled by the invisible `com.droidlinux.files` bridge APK
  built by `scripts/build-files-app.sh`. It opens the native Linux XDG
  `FileChooser` dialog through the host `droidlinuxd` portal broker over
  `/data/.droidlinux-wm/portal.sock`; selected files are returned to apps as
  granted content URIs while a `ContentProvider` asks the host broker for file
  descriptors over `SCM_RIGHTS`. Host home and mounted media are visible at their
  matching paths inside the session (`/root` is excluded), while app tasks remain
  confined by Landlock and Android URI permissions so only user-picked documents
  are readable. `DocumentsUI` and preinstalled Files apps are removed by
  `scripts/patch-guest-desktop.sh`. Verified with the test picker app: the KDE
  native file dialog listed host Downloads, returned `/home/torchi/Downloads`,
  and the app read the selected file through the provider.
- **Desktop-only bundle pruning:** `scripts/install.sh` invokes
  `scripts/patch-guest-desktop.sh` to remove handheld-only components from the
  staged bundle: Launcher3, QuickSearchBox, Calendar and provider, Contacts and
  providers, Dialer, Camera and webcam/extension helpers, Gallery and photo
  dream, Messaging and MMS, DeskClock, Music/PhotoTable/BasicDreams, the AOSP
  soft keyboard, carrier/SIM/IMS/cell-broadcast/telephony apps and the
  emulator-only MultiDisplayProvider. Genuine Android framework jars, WebView,
  providers used by apps, and GApps stay intact. The patch is deterministic and
  idempotent.
- **Optional Google Apps:** `droidlinux init --gapps` (with
  `--gapps-archive PATH` or `LITEGAPPS_ARCHIVE`) verifies the pinned LiteGapps
  x86_64 Android 17 archive, its SHA-256, and the original APK signer
  certificates, then merges only Play Store, Google Play services, Google
  Services Framework and their required permission/sysconfig files directly
  into the staged bundle's `product/` and `system_ext/`. No other Google apps
  are included and the Google APKs are never re-signed. Without `--gapps` the
  runtime is installed without Google packages.

**Not yet achieved:** complete framework/desktop bring-up (SystemUI/Bluetooth
property permissions, SELinux gaps, DisplayManager integration), ANGLE GLES
rendering validation, Wayland touch injection, audio, Bluetooth/location/Wi-Fi,
and production r2 payload rebuild.

## Build and test (host Rust)

Prerequisites: Linux x86_64 with unprivileged user namespaces, subordinate UID/GID
ranges in `/etc/subuid` and `/etc/subgid`, `newuidmap`/`newgidmap`,
Binder/binderfs support in the kernel, seccomp-BPF, Landlock (ABI >= 6
recommended), and a network-free Cargo cache or network access.

    cargo build --workspace --offline
    cargo test --workspace --offline

## Install the host runtime

Use the system installer to build/install `droidlinux`, `droidlinuxd`,
`droidlinux-presenter` and `droidlinux-sandbox`, install the
`droidlinuxd.service` systemd unit, and
optionally initialize a per-user config:

    # Regular user install into ~/.local/bin (with user systemd unit)
    scripts/install-system.sh --bundle /path/to/runtime-bundle

    # System-wide install (run as root, /usr/local prefix)
    sudo scripts/install-system.sh

    # Stage packaging files without touching the live system
    scripts/install-system.sh --prefix /usr/local --destdir /tmp/stage --no-build

    # Remove installed binaries and unit (config, data and APKs are preserved)
    scripts/install-system.sh --uninstall

`droidlinux init` installs the Android runtime bundle (default
`/opt/droidlinux`) through `scripts/install.sh` and then writes the canonical
Android runtime task list and boot properties from
`packaging/droidlinux-config.toml.in`, so a fresh install starts a working
session. Pass `--gapps --gapps-archive PATH` to include the verified Google
Apps packages; `--apksigner PATH` overrides the auto-detected
`android-tools`/SDK `apksigner`. Use `--force-config` with the installer to
replace an existing config (for example a config created by an older build).

Installed APKs get a managed desktop entry under
`$XDG_DATA_HOME/applications/droidlinux-<package>.desktop` (default
`~/.local/share/applications`). The default config path is
`$XDG_CONFIG_HOME/droidlinux/config.toml` (normally
`~/.config/droidlinux/config.toml`), used automatically by the CLI and daemon
without `--config`; shortcuts omit `--config` when they use that default.
Installing/updating a package rewrites the
entry with its current label, launcher activity, and the APK's best raster
application icon (extracted to
`$XDG_DATA_HOME/icons/hicolor/256x256/apps/droidlinux-<package>.*`, with a
theme fallback when the APK has no raster icon); uninstalling removes both the
entry and its icon. Shortcut launches use the installed
`droidlinux launch <package>` command, so the daemon must be
running (`systemctl --user start droidlinuxd`). Launching an app also starts
`droidlinux-presenter`, which opens its native Wayland window on the host
compositor and closes when the app is uninstalled or the daemon stops.

Toolchain (pinned in `.prototools`, plugins under `tools/proto/`):

    scripts/setup-proto-tools.sh

This runs `proto install` for the JDK, Android SDK build-tools 37.0.0,
platform 37.0, NDK r30, and DEX tools into `~/.proto` (never into
`.phase1-work`, `.phase2-work`, or `/tmp`), and restores the NDK ZIP's
relative symlinks that proto's unpacker currently skips. Jar-only tools are launched via the wrappers in
`tools/bin/` (for example `tools/bin/baksmali`); build scripts prefer the
proto-managed `aidl`, `d8`, `apksigner`, `zipalign`, `ndk-build`, and
`android-platform` shims.

Development payload and graphics HAL:

    # One-time payload preparation (downloads official Android 17 SDK packages)
    scripts/prepare-payload.sh
    scripts/phase2/stage-dev-bundle.sh
    scripts/phase2/run-milestone1.sh

    # GPU forwarding: host Vulkan replay server/allocator + guest Vulkan ICD
    scripts/build-gpu-forward.sh --install --stage

    # Host-backed graphics HAL (allocator/mapper/composer) + probe
    scripts/build-graphics-hal.sh --stage

    # Guest helper jar (system_server launcher, host network agent)
    scripts/build-guest-helpers.sh
    # Native guest input bridge (Wayland presenter -> IInputManager)
    scripts/build-input-bridge.sh --stage

`scripts/install.sh` runs `scripts/patch-guest-network.sh` on the staged bundle
so the deterministic host-network compatibility patches are applied (and
verified idempotently) for both fresh installs and overlay merges.

The staged bundle is a development view of the official prebuilt Android 17
system image `CE2A.260420.051.A3` (revision 6), not a pinned-source AOSP build.
The graphics AIDL headers for dev builds are generated from the matching
Android 17 r1 interface commit because r2 added a field to `DisplayCommand`;
production builds must rebuild HAL and payload together from the r2 pin.

## Runtime domains and source rules

- Project-owned code is Rust. AOSP components stay in their native languages
  (C/C++, Java/Kotlin, Rust where AOSP uses it) and are never rewritten in the
  host runtime.
- Host domain is glibc; Android domain is Bionic x86_64. No JVM, DEX-to-JVM,
  VM/container runtime, OS/kernel boot, X11/XWayland, or ARM translation.
- Historical Phase 1 experiment shims are not part of this repository, are not
  linked or loaded, and must not be reintroduced. Genuine replacements are
  tracked by the open blockers (B1-B13).

## Documentation

- `android/README.md` — source pins, forks, patches and upstream lock rules
- `android/upstream.lock.toml` — pinned upstream/fork revisions and provenance
- `build/README.md` — remote AOSP build infrastructure contract
- `packaging/README.md` — release packaging policy
