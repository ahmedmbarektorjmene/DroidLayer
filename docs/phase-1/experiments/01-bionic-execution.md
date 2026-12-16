# Experiment A — Bionic execution on host kernel

**Verdict: PASS.**

## Revisions and provenance
- Host kernel: Linux x86_64 7.3.8-1-cachyos-bore-lto (4 cores, ~15 GB RAM), no host SELinux, LSM list capability,landlock,lockdown,yama,bpf.
- Android binary payload: official Google Android 17 SDK system image `system-images;android-37.0;default;x86_64`, revision 6, build `CE2A.260420.051.A3`, API 37.0, userdebug test-keys. Extracted from `x86_64-37.0_r06.zip` (SHA-1 of archive in Google repository metadata: `8842a57a6b146423debb46c1496a9c0986aa1b9e`).
- AOSP source inspected for interfaces/contracts: tag `android-17.0.0_r2` (manifest branch `android-latest-release` → `android17-qpr2-release`, manifest commit `4d72de2fe043005a7b716283d562c4211bd9f02c`). The executable payload itself is the official prebuilt image, not a locally built AOSP tree; see the provenance note in `../report.md`.
- Project code: `experiments/phase1/guest/bionic-smoke`, `experiments/phase1/guest/smoke-cdylib`, `experiments/phase1/host/andlink-nsrun`. Built with Rust 1.99.0 and NDK r30 `x86_64-linux-android37-clang`.

## What was tested
`bionic-smoke` is a Bionic x86_64 executable run as PID 1 in a private user/mount/PID namespace with `andlink-nsrun`:
- Confirms execution as Bionic (maps `/apex/com.android.runtime/lib64/bionic/libc.so` and `/apex/com.android.runtime/bin/linker64`).
- Confirms static Android properties using the staged `property_info` area: `__system_property_area_init`, `__system_property_add`, `__system_property_get`, and `/dev/__properties__` population.
- Confirms `dlopen` of a project-built Bionic shared library with constructors, TLS across the main and worker threads, and `dlclose`.
- Creates 4 threads and checks they run/join under Bionic libc.
- All properties/dlopen/threads PASS; `OVERALL=PASS`.

## Exact build
```bash
experiments/phase1/scripts/prepare-payload.sh   # official SDK payload + Android 17 system image
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh       # builds bionic-smoke + libsmoke_cdylib.so for x86_64-linux-android37
```

## Exact run
```bash
experiments/phase1/scripts/run-experiment-a.sh
```
The script invokes `andlink-nsrun` with the Phase 1 rootfs bind mounts (`--rootfs`, `--system`, `--system-ext`, `--product`, `--vendor`, `--apex`, `--linkerconfig`, `--property-info`) and `--andlink .phase1-work/guest-a -- /andlink/bionic-smoke`.

## Results and log excerpts
Formal log: `logs/a-bionic-smoke.log` (raw with property xattr warnings: `logs/a-bionic-smoke.raw.log`).
```
[smoke] pid=1 uid=0 gid=0
[smoke] map: ... /apex/com.android.runtime/lib64/bionic/libc.so
[smoke] map: ... /apex/com.android.runtime/bin/linker64
[props] add ro.build.version.sdk=37 rc=0 ...
[props] get ro.build.version.sdk -> len=2 val=37
[dlopen] smoke_value(10)=37 (expect 37)
[dlopen] init_array constructor ran=1 init_value=0x5a170001
[dlopen] main thread tls=1,2
[dlopen] worker thread tls=1,2
[dlopen] dlclose rc=0 result=PASS
[threads] joined 4 threads ... result=PASS
[smoke] OVERALL=PASS
```

## Performance observations
Thread test does 4×200,000 integer iterations; no contention. The run completes in sub-second wall time (not benchmarked rigorously). Property staging emits expected `fsetxattr failed to set context ... Operation not permitted` warnings because SELinux xattrs do not exist on the host; they are non-fatal.

## Limitations
- Single x86_64 ABI only; no ARM translation (by scope).
- Property area relies on a staged `property_info` trie and host-created staging directory mapped to UID 0 in the userns; no real init property service/SELinux contexts.
- The binary payload is the official Google Android 17 prebuilt system image, not a locally built pinned-source closure.
- No persistence, networking, or security-boundary claims here; those are Experiments F and D.
