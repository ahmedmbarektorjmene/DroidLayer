# Phase 1 compatibility matrix

Host under test: Linux x86_64 7.3.8-1-cachyos-bore-lto, 4 cores, ~15 GB RAM; host kernel Rust Binder (`CONFIG_ANDROID_BINDER_IPC_RUST=y`, protocol 8), userns, seccomp, Landlock ABI 11; no host SELinux; live KWin Wayland (`wayland-1`). Payload: official Google Android 17 SDK x86_64 system image, rev 6, build `CE2A.260420.051.A3`, API 37.0.

Status legend: **GREEN** = proven in formal Phase 1 run; **AMBER** = works only with experimental shim/workaround or partial scope; **RED** = not working / blocking; **N/A** = out of Phase 1 scope.

| Area / component | Status | Evidence | Notes / gap |
|---|---|---|---|
| Bionic x86_64 ELF on host kernel | GREEN | Exp A, `logs/a-bionic-smoke.log` | genuine `linker64`/`libc.so` from Android 17 APEX; properties, dlopen/TLS, threads pass |
| Static Android properties (staged area) | AMBER | Exp A/B/D | property_info staging works; SELinux xattrs fail (`fsetxattr`); minimal property service substitute in D |
| Android 17 ART (genuine) on original DEX | GREEN | Exp B, `logs/b-art-default.log`, `logs/b-art-int.log` | `dalvikvm64` v2.1.0, boot image mapped, core libs, JNI, threads, GC, exceptions pass; requires `-Xgc:CMC` with prebuilt boot image |
| dex2oat AOT / JIT / multidex / APK launch | N/A (not proven) | — | not exercised in Phase 1; target for Phase 2 after gate D |
| Open AOSP servicemanager on binderfs | GREEN | Exp C, `logs/c-binder.log` | unmodified Android 17 servicemanager; service add/check/transactions pass |
| Binder transactions, FD passing, calling UID/PID | GREEN | Exp C | PING/ECHO_STRING/FD_ECHO/WHO; UID 10000/10001 and PID verified |
| Binder concurrency + death notification | GREEN | Exp C | 4 concurrent mixed-UID clients pass; death callback observed ~20 ms |
| Binder security context (SELinux/secctx) | RED (shim only) | Exp C/D | host Rust Binder has no LSM secctx; experiment-only `BINDER_SET_CONTEXT_MGR` mapping and `getServingStackPointer` shims |
| binderfs `BINDER_CTL_ADD` device creation | GREEN | `andlink-nsrun`, Exp C/F | binder/hwbinder/vndbinder created from fresh binderfs; `BINDER_VERSION` = 8 |
| AOSP framework bootstrap / zygote / ART in system_server | AMBER | Exp D | zygote starts system_server; AMS/ATM, PowerManager, LightsService, FeatureFlags, etc. initialize |
| DisplayManagerService | RED | Exp D | blocks waiting for `SurfaceFlingerAIDL`; SurfaceFlinger aborts ("no suitable EGLConfig") |
| SurfaceFlinger + graphics allocator/composer on host GPU | RED | Exp D | emulator minigbm/ranchu binaries fail on host NVIDIA DRM; needs host-compatible Wayland/DRM + software renderer route |
| PackageManagerService full boot | RED (unreached) | Exp D | not reached past DisplayManager wait; path requires display stack |
| System server HALs: suspend, lights | GREEN | Exp D | `android.system.suspend-service` and lights HAL run/register; LightsService passes |
| Other vendor HALs (power, power.stats, etc.) | RED/absent | Exp D logs | missing VINTF entries/HALs; warnings only for some; Watchdog HIDL query crashes when HIDL manager service unavailable |
| SELinux | RED (absent) | Exp C/D/F | permissive libselinux shim; property xattrs unsupported; production security model needs explicit adaptation |
| libprocessgroup / cgroup v2 / PSI / memevents | RED (no-op shim) | Exp D | no Android cgroup layout, no writable `/sys/fs/cgroup`, no `/sys/fs/bpf/memevents`, PSI write errno 22; `framework_shim.c` no-ops libprocessgroup |
| Persistent Android `/data` with multi-UID userns | RED | Exp D | host ext4 bind breaks cross-UID ownership; tmpfs `/data` experiment workaround only |
| APEX handling | AMBER | Exp D | payload APEXes extracted into `/apex`; apexd daemon registers `apexservice` with ready props; no loop-mount boot activation |
| Native Wayland xdg-toplevel window | GREEN | Exp E, `logs/e-bridge.log`, `logs/e-kwin.log`, `logs/e-screenshot.png` | title "Andlink Phase 1 Android Frame", app_id `andlink-phase1-frame`, 640x360, KWin sees active toplevel |
| Shared-memory double-buffer frame path + ACK | GREEN | Exp E, `logs/e-guest.log` | memfd via SCM_RIGHTS, 2 buffers, commit/release/ACK; ARGB8888 software rendering |
| Pointer/keyboard input forwarding + keycode mapping | GREEN | Exp E | Wayland pointer enter/motion/leave/button, evdev→Android keycode (30→29, 31→47); synthetic injection via ydotool |
| dmabuf zero-copy / GPU rendering | N/A | — | wl_shm copy path only; Phase 3 target |
| App sandbox: userns/mount/PID ns + tmpfs data | GREEN | Exp F, both UID logs | own data writable; other app/host fixtures denied; private PID 1; /system RO |
| Landlock ABI 11 app policy | GREEN | Exp F | denies other app data/host secret/property writes; allows required devices/system/lib/proc read |
| seccomp-BPF app denylist | GREEN | Exp F | 25 syscalls denied with EPERM/KILL arch check; mount/ptrace/unshare blocked |
| Binder usable inside app sandbox | GREEN (open/ioctl only) | Exp F | `/dev/binder` accessible, Binder version=8; Binder service ACL not enforced yet |
| SELinux/Binder ACL enforcement for apps | RED (not implemented) | Exp F/blockers | production hardening required; no CTS/Play Integrity/GMS claims |
| X11/XWayland | N/A (excluded) | — | no X11 or XWayland used or required |
