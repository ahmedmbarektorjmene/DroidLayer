# Experiment C — AOSP Binder over host kernel Rust Binder

**Verdict: PASS** for the AOSP Binder protocol/service workflow on the kernel's Rust Binder driver, with documented experiment-only security-context shims.

## Revisions and components
- Host kernel: 7.3.8-1-cachyos-bore-lto with `CONFIG_ANDROID_BINDER_IPC_RUST=y` and C Binder disabled; `/proc/filesystems` contains `binder`; Binder protocol version ioctl returns **8**. `CONFIG_USER_NS=y`, Landlock ABI 11.
- User-space Binder: unmodified Android 17 AOSP `/system/bin/servicemanager`, `libbinder.so`, `libbinder_ndk.so` from the official Android 17 SDK image (build `CE2A.260420.051.A3`); source inspected at `android-17.0.0_r2`.
- `andlink-nsrun` mounts a fresh `binderfs` inside the session user/mount namespace and creates `binder`, `hwbinder`, `vndbinder` via `BINDER_CTL_ADD` ioctl; binds them to `/dev/binder`, `/dev/hwbinder`, `/dev/vndbinder`. Mounting binderfs alone was not treated as proof: all transactions below go through the real AOSP servicemanager and libbinder_ndk.
- Project code: `experiments/phase1/guest/binder-test` (Rust Bionic crate using `libbinder_ndk.so` via FFI; bins `binder-harness`, `binder-svc`, `binder-client`, `binder-probe`).
- Experiment-only shims in `experiments/phase1/binder/`:
  - `selinux_shim.c` (permissive libselinux bound over `/system/lib64/libselinux.so`, replacing missing host SELinux);
  - `binder_nosecctx_shim.c` (LD_PRELOAD for libbinder/libhidlbase: maps `BINDER_SET_CONTEXT_MGR_EXT` to `BINDER_SET_CONTEXT_MGR`, no-ops `BBinder::setRequestingSid`, handles `getServingStackPointer` for libbinder/libhidlbase when the Rust Binder/LSM secctx path returns unsupported).
  These shims are not production architecture; see `../blockers.md`.

## What was tested
- Unmodified AOSP `servicemanager` starts as UID 0 on the namespace's binderfs context manager.
- A test AIDL-style service registers as `andlink.test.ITest` via `libbinder_ndk` (`AServiceManager_addService`) from UID 1000.
- Clients as app UIDs 10000 and 10001 discover the service via `AServiceManager_checkService` (including `isDeclared=false`), then execute transactions:
  - `PING` (int reply, reply includes `AIBinder_getCallingUid/Pid`; verifies UID semantics: 10000/10001 and PID);
  - `ECHO_STRING`;
  - `FD_ECHO` (passes a file descriptor as a Binder parcel file descriptor; server reads it and replies with content + calling UID);
  - `WHO` (calling UID/PID).
- Four concurrent mixed-UID clients (10000/10001) all PASS.
- Service death notification: client registers `linkToDeath`, service is killed, callback arrives with `elapsed_ms=20` (one observed run).
- Final formal run: `[harness] HARNESS=PASS`, exit code 0.

## Exact build
```bash
experiments/phase1/scripts/prepare-payload.sh
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh   # builds binder-test + shims for x86_64-linux-android37
```

## Exact run
```bash
experiments/phase1/scripts/run-experiment-c.sh
```
The script runs:
```bash
andlink-nsrun <payload mounts> --binderfs --andlink .phase1-work/binder/guest \
  --bind .phase1-work/binder/libselinux.so:/system/lib64/libselinux.so \
  --map 0:<host-uid>:1,1:100000:65535 --gid-map 0:<host-uid>:1,1:100000:65535 \
  --env LD_PRELOAD=/system/lib64/libandlink-binder-nosecctx.so \
  -- /andlink/prop-exec servicemanager.ready=true -- /andlink/binder-harness
```
`prop-exec` seeds the static property `servicemanager.ready=true` before exec (Android 17 `defaultServiceManager()` waits for it; the static property area is staged by the namespace runner). Inside, `binder-harness` starts `/system/bin/servicemanager`, UID-1000 service, and UID-10000/10001 clients.

## Formal results
Logs: `logs/c-binder.log` (filtered; raw with property xattr warnings in `logs/c-binder.raw.log`).
```
[harness] starting servicemanager (uid 0)
[svc] pid=4 uid=1000 name=andlink.test.ITest addService_rc=0
[client] pid=5 uid=10000 found service andlink.test.ITest isDeclared=false
[client] PING reply=42 expected=42 server_saw_uid=10000 client_uid=10000 server_saw_pid=5 -> PASS
[client] ECHO_STRING reply="echo:hello-binder" -> PASS
[client] FD_ECHO reply="fd:fd-payload-uid-10000" uid=10000 -> PASS
[client] WHO uid=10000 pid=5 -> PASS
[client] CLIENT=PASS
...
[harness] concurrent[0] PASS ... [harness] concurrent[3] PASS
[client-death] linkToDeath status=0
[client] onBinderDied callback
[client-death] DEATH_NOTIFIED elapsed_ms=20
[harness] death notification PASS
[harness] HARNESS=PASS
```

## Performance observations
Service registration/transactions complete in milliseconds; one death notification measured at 20 ms. Not a Binder throughput benchmark; 4 concurrent clients mixed UIDs passed. Kernel Binder protocol version = 8 confirmed.

## Limitations
- Host kernel Rust Binder lacks an LSM security-context provider; AOSP 17 `BINDER_SET_CONTEXT_MGR_EXT` / secctx path returns unsupported, and `BR_TRANSACTION_SEC_CTX` is not available. Experiment-only preload shims bypass this. Production needs real SELinux/secctx semantics or a documented AOSP/kernel adaptation (see `../blockers.md`).
- Per-service Binder ACL/SELinux access checks are not enforced in this experiment; UID/PID propagation works.
- Requires unprivileged user namespaces + subuid/subgid maps; no no-kernel-Binder fallback is assumed.
- Payload is official prebuilt, not locally built pinned source.
