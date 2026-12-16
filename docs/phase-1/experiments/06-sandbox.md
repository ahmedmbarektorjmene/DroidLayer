# Experiment F — App sandbox

**Verdict: PASS** for the tested isolation properties, with documented residual risk (no SELinux, Binder ACL not enforced, userns-based isolation).

## Revisions and components
- Runner: `experiments/phase1/host/andlink-nsrun`: session user namespace with multi-UID/GID maps (`0:<host>:1,1:100000:65535` via newuidmap/newgidmap), private mount namespace + private PID namespace + procfs, read-only Android runtime bundle binds, tmpfs `/dev` with allowlist (/dev/null, zero, full, random, urandom), binderfs devices via BINDER_CTL_ADD, property_info staging, app-private tmpfs `/data/user/<uid>` (`--tmpfs-data`), Landlock ABI 11 (`--landlock-app UID`), seccomp-BPF app denylist (`--seccomp-app`, 25 syscalls), UID/GID drop + capability clear + no_new_privs + non-dumpable.
- Probe: `experiments/phase1/guest/sandbox-probe` (Bionic x86_64 Rust).
- Host kernel: 7.3.8-1-cachyos-bore-lto; Landlock ABI 11; unprivileged userns/subuid ranges; host ext4 data fixture mounted at `/data` with world-readable cross-app and host-secret fixtures to test policy independent of DAC mode.

## What was tested (UIDs 10000 and 10001)
Allowed:
- write own `/data/user/<uid>/own.txt` and `/tmp/scratch.txt`;
- open `/dev/null`, `/dev/zero`;
- open `/dev/binder` and `BINDER_VERSION` ioctl returns version 8;
- read `/system/bin/toybox` and `/proc/self/status`, read private PID-1 cmdline (namespace-local self);
- read/write own data; write properties denied.

Denied:
- read other app's `/data/user/<other>/secret.txt` (mode 0644 fixture visible in mount namespace) by Landlock;
- read `/data/host-secret.txt` (mode 0644 fixture outside app subtree);
- read `/system/build.prop` (startup mode 0600; apps use property area), host paths `/etc/hostname`, `/etc/passwd`, repo docs, `/proc/1/root/etc/passwd`;
- write `/dev/__properties__`;
- `mount(tmpfs)` EPERM, `ptrace(PTRACE_TRACEME)` EPERM, `unshare(CLONE_NEWUSER)` EPERM (seccomp/capability restrictions).

## Exact build and run
```bash
experiments/phase1/scripts/prepare-payload.sh
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh
experiments/phase1/scripts/run-experiment-f.sh
```
Representative command per UID:
```bash
andlink-nsrun <payload mounts> --data .phase1-work/data-f --tmpfs-data --binderfs \
  --bind .phase1-work/guest-f:/andlink \
  --map 0:<host-uid>:1,1:100000:65535 --gid-map 0:<host-uid>:1,1:100000:65535 \
  --uid 10000 --gid 10000 --landlock-app 10000 --seccomp-app \
  -- /andlink/sandbox-probe
```
(The script creates mode-0644 fixtures `/data/user/10000/secret.txt`, `/data/user/10001/secret.txt`, `/data/host-secret.txt` under `.phase1-work/data-f` and runs both UIDs.)

## Formal results
Logs: `logs/f-sandbox-10000.log`, `logs/f-sandbox-10001.log` (both exit code 0, `RESULT=PASS`).
Excerpt:
```
andlink-nsrun: Landlock ABI 11 enabled for app uid 10000
andlink-nsrun: seccomp-BPF app denylist installed (25 syscalls)
[sandbox] pid=1 uid=10000 gid=10000
[sandbox] ALLOW write /data/user/10000/own.txt ok
[sandbox] ALLOW write /tmp/scratch.txt ok
[sandbox] ALLOW open /dev/binder fd=3 BINDER_VERSION ioctl rc=0 version=8 ...
[sandbox] ALLOW read /system/bin/toybox (611232 bytes)
[sandbox] DENY read /system/build.prop ... Permission denied
[sandbox] DENY read other app data /data/user/10001/secret.txt: Permission denied
[sandbox] DENY write other app data /data/user/10001/secret.txt: Permission denied
[sandbox] DENY read /data/host-secret.txt: Permission denied
[sandbox] DENY write /dev/__properties__: Permission denied
[sandbox] mount(tmpfs) rc=-1 errno=... PermissionDenied
[sandbox] ptrace(PTRACE_TRACEME) rc=-1 errno=... PermissionDenied
[sandbox] unshare(CLONE_NEWUSER) rc=-1 errno=... PermissionDenied
[sandbox] RESULT=PASS
```

## Performance observations
Landlock ruleset creation + seccomp install occurs before exec and completes in milliseconds; no isolation microbenchmark or app launch overhead measured. Probe itself is sub-second.

## Limitations / residual risk
- No SELinux on host; permissive libselinux shim only for AOSP helpers. Sandbox relies on userns/mount/PID/Landlock/seccomp/UID and process supervision.
- Binder per-service access control (SELinux service_manager checks) not implemented; sandbox probe can open `/dev/binder`, and Binder ACL/allowlist is Phase 2/3 work.
- `--data-f` bind + app-private tmpfs gives per-app ownership but is not persistent production Android `/data`; production needs a persistent storage design.
- Seccomp is a 25-syscall denylist, not an allowlist; future tightening required. Landlock ABI 11 availability is host/kernel-dependent; fallback behavior if unavailable must be designed.
- Userns supervisor process has mapped root capabilities inside the namespace; threat model assumes unprivileged user namespace and no host root. No GPU/DMA-BUF/network/socket/Device access tests in this spike besides Binder open/ioctl.
