# Phase 2 architecture — Android-Linux production runtime

Date: 2026-12-16. Status: approved two-domain architecture from Phase 0, now
realized for the host runtime foundation (Milestone 1). This document maps the
Phase 1 feasibility experiments to production components and specifies the
interfaces implemented so far and the interfaces still to be built.

## 1. Invariants

1. **Two domains.** A glibc Rust **host domain** owns lifecycle, Wayland, input,
   orchestration, install/launch, storage policy, logging and the control plane.
   An **Android domain** contains genuine Android 17 target binaries and
   libraries (Bionic, linker64, ART, libcore/framework, native libs, Binder
   services, HALs) built for/from AOSP. AOSP components are never rewritten in
   Rust.
2. **No system image boot, VM, OCI/container runtime, JVM, DEX-to-JVM, or ARM
   translation.** Android processes are ordinary host Linux processes placed in
   kernel namespaces by the sandbox; x86_64 only.
3. **Wayland only.** Only host glibc Rust client code will speak Wayland. Android
   processes never link X11 or Wayland client libraries; no X11/XWayland fallback
   exists.
4. **No fake Android components or permissive shims in production.** Phase 1
   experiment-only workarounds (permissive libselinux, Binder no-secctx preload,
   libprocessgroup no-op, minimal framework harness, process-global
   `prop-exec`) remain under `experiments/phase1/` and are not linked,
   loaded, or referenced by `crates/`. Replacing each with a real adaptation
   is a tracked blocker (B2, B3, B4, B5).
5. **Pinned source for release.** Source tags, forks and toolchains are pinned
   under `android/` and `build/`. The official prebuilt Android 17 SDK payload
   used locally is explicitly marked as development provenance until the remote
   build server produces pinned-source bundles (B8).

## 2. Domain and process topology

    +------------------------- host Linux / Wayland compositor -------------------------+
    |                                                                                   |
    |  andlink (CLI) --Unix socket (0600)--> andlinkd (glibc Rust host daemon)          |
    |                                         |  config, state, logs, control server    |
    |                                         |  task lifecycle, restart/backoff        |
    |                                         |                                         |
    |                                         |  stdin: SandboxSpec JSON                |
    |                                         |  socketpair fd: SessionCommand/Event    |
    |                                         v                                         |
    |                              andlink-sandbox (glibc Rust helper)                  |
    |                                         |  parent installs uid/gid maps          |
    |                                         |  child: userns -> mount ns -> pivot_root|
    |                                         |         -> pid ns -> PID 1 supervisor   |
    |                                         |                                         |
    |                       +-----------------+------------------+                      |
    |                       |                                    |                      |
    |             System tasks (M2+)                  App tasks (M1 app profile)        |
    |             Android 17 target ELF               Android 17 target ELF             |
    |             Bionic linker/ART/AOSP              genuine APK native/app_process    |
    |                                                                                   |
    |  Future host crates: andlink-wayland (wl_compositor/xdg_wm_base/wl_shm/seat),     |
    |  input mapping, PipeWire audio broker, network broker, APK preflight.             |
    +-----------------------------------------------------------------------------------+

### 2.1 Phase 1 experiment to production mapping

| Phase 1 artifact (experiments/phase1) | Phase 2 production location | Status in Milestone 1 |
|---|---|---|
| `andlink-nsrun` namespace/mount/userns runner | `crates/andlink-sandbox` (`session.rs`) | Implemented and hardened for session + app profile |
| Experiment F sandbox (user/mount/PID ns, Landlock, seccomp, UID drop) | `andlink-sandbox` app task pipeline | Implemented with checked credential/cap drops and fresh per-app mount ns/tmpfs |
| Experiment A/B launcher/bundle staging | `andlink-sandbox` bundle mount contract + `andlink-runtime::bundle` | Contract and validation implemented; dev stage script uses Phase 1 payload |
| Experiment C Binder bring-up | `andlink-sandbox` binderfs mount/device creation | binderfs + `/dev/binder*` nodes implemented; service bring-up needs B2/B3 |
| Experiment D framework bootstrap | Future Android system services milestone | Not yet run in production runtime; B1/B4/B5/B7/B9/B10 open |
| Experiment E Wayland slice | Future `andlink-wayland` + guest display/input bridge | Not yet implemented; B1/B13 open |
| Experiment-only shims | Not in production | Excluded; provenance tracked in blockers.md |

## 3. Host crates and responsibilities (Milestone 1)

### 3.1 `andlink-sandbox` (`crates/andlink-sandbox`)

Library plus binary `andlink-sandbox session --spec <file|-> --control-fd <fd>`.

- **Inputs:** `SandboxSpec` serialized JSON on stdin/file, and a Unix stream
  fd for newline-delimited JSON `SessionCommand` / `SessionEvent`.
  Paths are host-absolute and canonicalized/validated before any namespace is
  entered. UID/GID maps are validated for non-empty, non-overlapping,
  overflow-free ranges.
- **Session setup (top-level parent + child):**
  1. Parent forks. Child calls `unshare(CLONE_NEWUSER)`.
  2. Parent installs uid_map/gid_map: direct single self-mapping when the map is
     just `0:host:1`; otherwise it invokes `newuidmap` and `newgidmap`
     with the session map (validated against `/etc/subuid` and
     `/etc/subgid` by `andlink-runtime`).
  3. Child unshares the mount namespace, makes mounts private, builds a fresh
     rootfs skeleton under `run_dir/rootfs/rootfs-<pid>-<nonce>` by bind-mounting
     the bundle and persistent data, mounting private tmpfs `/tmp` and `/dev`,
     creating binderfs devices, and binding the staged `property_info` file at
     `/dev/__properties__/property_info`.
  4. Child calls `pivot_root` into the skeleton, unshares the PID namespace,
     and forks the supervisor as PID 1. PID 1 mounts procfs, detaches
     `/.oldroot`, and starts the control loop. The top-level parent stays outside
     and waits for the session process; its destructor removes the session
     rootfs and staged properties directory after clean exit.
- **Session mount layout:**

  | Guest path | Source / mode |
  |---|---|
  | `/system`, `/system_ext`, `/product`, `/vendor`, `/apex`, `/linkerconfig` | bundle directories, read-only recursive bind |
  | `/data` | persistent host `data_dir`, read-write bind inside session userns |
  | `/data/user/<uid>` | created by supervisor; chowned to mapped app uid/gid |
  | `/tmp` | session tmpfs, then replaced per app task by a fresh private tmpfs |
  | `/dev` | fresh tmpfs with allowlisted devices: null, zero, full, random, urandom |
  | `/dev/binderfs` | binderfs mount; `binder`, `hwbinder`, `vndbinder` added via `BINDER_CTL_ADD` |
  | `/dev/binder`, `/dev/hwbinder`, `/dev/vndbinder` | bind mounts of binderfs nodes |
  | `/dev/__properties__/property_info` | staged trie file; the production property service (B4 component) creates `prop_area` files beside it and serves `/dev/socket/property_service` |
  | `/proc` | procfs mounted in session PID namespace |
  | `/mnt`, `/storage`, `/sdcard`, `/etc`, `/root`, `/dev/socket` | empty skeleton dirs for later milestones |

- **Supervisor protocol** (newline-delimited JSON objects tagged by `cmd` or
  `event`):
  - Commands: `ping`, `status`, `spawn { task }`, `kill { id }`,
    `shutdown { grace_ms }`.
  - Events: `ready { landlock_abi, uid_map, gid_map }`, `pong`,
    `spawned { id, pid }`, `exited { id, code, signal }`,
    `status { tasks }`, `shutdown_complete`, `error { message }`.
  - The supervisor reaps children continuously, reports exits, sends SIGTERM to
    running tasks on shutdown, escalates to SIGKILL after the grace deadline,
    and ignores duplicate task IDs while running.
- **Task profiles:**
  - `app@: requires non-zero `uid` and `gid` inside the session maps.
    Before fork, the supervisor provisions `/data/user/<uid>` and chowns it to
    the mapped uid/gid. In the child: unshare mount namespace, mount fresh
    tmpfs `/tmp`, `PR_SET_NO_NEW_PRIVS`, apply Landlock ruleset, drop
    supplementary groups + gid/uid, clear effective/permitted/inheritable
    capabilities, set dumpable 0, install baseline seccomp-BPF filter, execve.
  - `system`: may run as session root (uid 0) or with both uid and gid
    specified in the session maps; shares the session bundle view. It does not
    get the app Landlock/seccomp profile in Milestone 1; a separate system
    profile and Binder/service privileges are future work (B2/B3/B11).
- **App Landlock rules (ABI-aware):** handled filesystem accesses include
  execute/read/write/remove/make/refer/truncate; `IOCTL_DEV` is added on
  ABI >= 6. Allowed paths:
  - read+execute under bundle roots (`/system`, `/system_ext`, `/product`,
    `/vendor`, `/apex`, `/linkerconfig`);
  - read `/dev/__properties__` and `/proc` (residual exposure inside the
    session PID namespace is tracked under B11);
  - read/write/remove/create/truncate/refer under `/data/user/<uid>` and `/tmp`;
  - read/write (plus ioctl on ABI >= 6) on `/dev/null`, `/dev/zero`,
    `/dev/full`, `/dev/random`, `/dev/urandom`, `/dev/binder`, and
    read/list/ioctl on `/dev/binderfs`.
  If Landlock is unavailable the app task fails rather than running unrestricted.
- **Baseline seccomp filter:** architecture check (kills non-x86_64 syscall
  ABI) and errno-EPERM denylist for ptrace, mount/umount/pivot_root/chroot,
  setns/unshare, bpf, perf_event_open, keyctl/add_key/request_key,
  kexec_load/reboot, swap/module syscalls, open_by_handle_at/name_to_handle_at,
  userfaultfd, process_vm_readv/writev, personality. This is explicitly a
  Milestone 1 baseline denylist, not the final allowlist (B11).
- **Cleanup caveat:** normal shutdown removes scratch rootfs and staged props.
  Abrupt SIGKILL of the helper can leave a scratch `rootfs-*` directory under
  `run_dir/rootfs`; startup GC is a lifecycle hardening task. App data under
  `data_dir` is persistent and owned by subordinate host UIDs; deleting/resetting
  it requires helper-side (mapped-root) operation, not plain host rm.

### 3.2 `andlink-runtime` (`crates/andlink-runtime`)

- `config`: strict version-1 TOML (`deny_unknown_fields`) with paths, daemon
  shutdown grace, session options, and task table. Relative paths resolve
  relative to the config file. Defaults: data `$XDG_DATA_HOME/andlink/data`,
  logs `$XDG_DATA_HOME/andlink/logs`, state `$XDG_DATA_HOME/andlink/state`,
  run `$XDG_RUNTIME_DIR/andlink` (fallback `/tmp/andlink-<uid>`), config
  `$XDG_CONFIG_HOME/andlink/config.toml` (fallback
  `~/.config/andlink/config.toml`). Validation rejects uid/gid 0 app tasks,
  duplicate/invalid task IDs, non-guest-absolute or `..` program paths,
  invalid restart backoff ranges, mismatched system uid/gid, and unknown keys.
- `bundle`: runtime bundle contract. Manifest fields:
  `schema = 1`, `android_version` (must be 17.x), `source_build`,
  `provenance`, `source_tag`. Required directories: `system`,
  `system_ext`, `product`, `vendor`, `apex`, `linkerconfig`;
  required files: `property_info`, `linkerconfig/ld.config.txt`,
  `system/bin/linker64` (validated as a symlink entry because it normally points
  to the guest-absolute `/apex/com.android.runtime/bin/linker64`), and
  `apex/com.android.runtime/bin/linker64`.
- `idmap`: parses `/etc/subuid` and `/etc/subgid` by username or numeric
  UID/GID, applies optional overrides, checks ranges stay within host
  allocations, caps count at 65,535, and composes `0 -> host uid/gid (1)` plus
  `1..count -> subuid_base.. (count)`. Validates all task uid/gids against the
  resulting maps before launch.
- `layout`: ensures data/logs/state/run dirs exist, are owned by the invoking
  euid, and sets modes 0755/0750/0750/0700 respectively; atomic `state.json`
  writing (0600); single-instance `flock` lock file.
- `control`: newline-delimited JSON control protocol over
  `$run_dir/andlinkd.sock` (0600) for ping/status/shutdown and typed status
  reports.
- `hostcheck` (`andlink doctor`): probes unprivileged user namespaces via forked
  `unshare(CLONE_NEWUSER)`, subordinate ID config, `newuidmap`/`newgidmap` presence,
  Landlock ABI (WARN below ABI 6), seccomp actions, binderfs availability in
  `/proc/filesystems`, Wayland socket presence (WARN if absent), X11 warning,
  bundle contract, runtime paths, and graphics status (WARN pending B1).

### 3.3 `andlinkd` (`crates/andlinkd`)

Foreground host daemon, one per `run_dir` (flock). Responsibilities implemented:

- Load/validate config and bundle, resolve sandbox spec and ID maps, create
  runtime layout, open daemon log and session log (0640), bind control socket
  (0600), write pid file, install SIGTERM/SIGINT handlers.
- Spawn `andlink-sandbox` in a dedicated process group with stdin carrying the
  spec, an inherited control socketpair, stdout/stderr appended to
  `logs/session.log`, and `PDEATHSIG=SIGKILL` so the session cannot outlive a
  killed daemon.
- Track tasks (`pending`/`starting`/`running`/`exited`/`failed`/`restarting`/`stopped`),
  spawn configured tasks when session reports `ready`, report exit code/signal,
  apply restart policies (`never`, `on_failure`, `always`) with exponential
  per-task backoff, and restart a lost session with exponential backoff.
- Persist a JSON state snapshot atomically to `state_dir/state.json` after state
  changes; expose `status` over the control socket; handle `shutdown` by
  asking the session supervisor to stop tasks with the configured grace period,
  force-killing the session process group if the deadline expires, then removing
  socket/pid files and exiting 0 with `clean_shutdown = true`.
- Logging in Milestone 1 is append-only timestamped lines to daemon/session log
  files. (Structured log level filtering/rotation is future work.)

### 3.4 `andlink` CLI (`crates/andlink-cli`)

Commands implemented: `init --bundle PATH [--config PATH] [--force]`,
`doctor [--config PATH]`, `status [--config PATH]`,
`shutdown [--config PATH]`, `version`, and host-side preflight
`apk inspect <apk> [--json]` / `apk check <apk> [--json]` (does not install).
Config selection uses `--config` or `$XDG_CONFIG_HOME/andlink/config.toml` /
`~/.config/andlink/config.toml`. Future commands (`install`, `launch`, `stop`,
`uninstall`, AOSP tooling) are planned in the implementation plan; they must not
be exposed until backed by real runtime components. Genuine APK installation via
PackageManager/installd is not implemented yet (B1/B2/B3 bootstrap blockers; the production property service B4 component exists but full init/service lifecycle is pending).

## 4. Persistent Android data (blocker B6)

The validated Milestone 1 design binds a host directory (`data_dir`) to guest
`/data` inside the session user namespace. The session supervisor (root in the
userns) creates `/data/user/<uid>` and chowns it to the app's inside uid/gid,
which maps to host subordinate IDs (`subuid_base + uid - 1`). App tasks can
write their own data; after the daemon and session are restarted, the same app
uid reads the persisted files. Cross-app access is denied by the app Landlock
ruleset (and the config contract keeps app tasks non-root). No idmapped mount is
required for this model. Still open: uninstall/reset lifecycle, shared storage,
multi-user directories, quotas/accounting, SELinux/label semantics, and cleanup
tooling for subordinate-owned trees.

## 5. Security model and boundaries (Milestone 1)

- Distinct subordinate UIDs/GIDs per app; root-in-session cannot be requested
  for an app task.
- Private mount namespace per app with fresh `/tmp`; session rootfs contains
  only bundle + data + allowlisted devices, no host root.
- Landlock restrict-self for app filesystem access with ABI-gated device ioctl.
- Checked credential drop (groups, gid, uid), empty capability sets,
  `PR_SET_NO_NEW_PRIVS`, dumpable 0.
- Baseline seccomp denylist (kernel attack surface / namespace escape syscalls).
- Binderfs instance per session mounted inside the user namespace; app Landlock
  allows `/dev/binderfs` and device nodes. Binder security contexts/ACLs are
  not claimed (B2/B3). Default-deny per-task property write ACLs are enforced by
  the production property service component (B4; explicit non-SELinux model).
- Host daemon runs unprivileged as the invoking user; it relies on unprivileged
  user namespaces + newuidmap/newgidmap + kernel Landlock/seccomp/binderfs.

Residual gaps (see blockers.md): no SELinux policy equivalent and no Binder
security-context enforcement yet; system tasks run unconfined within the session
view; seccomp is a denylist; `/proc` read access within the session PID namespace
is broad; Landlock/ABI and kernel dependencies are host-specific; GPU/network
isolation paths are not implemented; no verified-boot/attestation/signature
verification of the bundle yet; host user can ptrace/read app data on host (same
host UID owner of data mount) unless additional host controls are added — this
is a documented desktop threat-model boundary to revisit in B11.

## 6. Graphics, display, input and application execution (future)

Milestone 1 does not present windows and does not start Android framework
services. The interface contracts for later milestones:

- **Android system services (M2):** run real AOSP `servicemanager`, `hwservicemanager`,
  property service (B4 component exists), `installd`, `apexd`, `zygote`,
  `surfaceflinger` and `system_server` in the session with production
  adaptations for B2/B3/B4/B5/B7/B10.
- **Graphics/display (M3, B1):** host-compatible allocator/composer/EGL path so
  genuine SurfaceFlinger/DisplayManagerService initialize; one Android task/window
  maps to one virtual display and one Wayland `xdg_toplevel`.
- **Wayland bridge (M6):** host glibc Rust `andlink-wayland` owns the Wayland
  connection (wl_compositor, xdg_wm_base, wl_shm/dmabuf as validated, wl_seat,
  xdg_decoration, etc.), receives frame buffers and input from the Android domain
  over brokered Unix sockets/FDs, and forwards input as Android key/pointer events.
- **App execution (M4/M5):** APK preflight/install via PackageManager/installd,
  activity start via ActivityManager, app process sandbox applied in the
  zygote/app_process path or documented launcher fallback, persistent per-uid data
  and task lifecycle.

## 7. Source and build architecture

- `android/upstream.lock.toml` pins Android 17 baseline tag
  `android-17.0.0_r2` and manifest commit
  `4d72de2fe043005a7b716283d562c4211bd9f02c` plus the development payload
  provenance. Forks/patches are only added per proven blocker and kept as
  ordered patch series under `android/patches/`.
- `build/toolchains.toml` pins verified host Rust and Android SDK/NDK packages.
  `build/README.md` defines the remote AOSP build server contract: immutable
  cache keys (manifest + patches + toolchains + config), bundle + SBOM +
  checksums + provenance outputs, reproducibility checks, and host/target
  toolchain separation.
- Local Milestone 1 verification may symlink the Phase 1 official Android 17
  payload via `scripts/phase2/stage-dev-bundle.sh`; release builds must use
  pinned-source bundles with verified manifest/checksums (B8).
