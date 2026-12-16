# Experiment B — Genuine Android 17 ART executing original DEX

**Verdict: PASS** (with a documented GC option requirement on this payload/host).

## Revisions and artifacts
- ART: genuine Android 17 ART from the official Android 17 SDK x86_64 system image, `/apex/com.android.art/bin/dalvikvm64`, APEX `com.android.art` extracted from the system image. Not a JVM, not DEX-to-JVM, not host glibc ART.
- Source tree inspected/pinned for ART runtime behavior: AOSP `android-17.0.0_r2`; payload build `CE2A.260420.051.A3`.
- Original DEX: `experiments/phase1/java/com/andlink/phase1/ArtTest.java` compiled with `javac` + Android SDK build-tools 37.0 `d8` into `classes.dex`. JNI library: `experiments/phase1/java/artjni.c` built with NDK r30 for x86_64 API 37.
- Boot image: `/system/framework/boot.art` from the payload's system image; ART maps 33 boot-image/ART/VDEX/OAT entries under `/system/framework/boot*` and `/apex/com.android.art/javalib/`.

## What was tested
- Runtime identity: `java.vm.name=Dalvik`, `java.vm.version=2.1.0`, `java.version=0`, `os.arch=x86_64`, `runtime.maxMemory=268435456`.
- Original DEX execution, core libraries (`ArrayList`, `HashMap`, `String`, `String.format`), boot image mapping.
- JNI: `JNI_OnLoad`, `JNIEnv`, Java static callback from native, native thread attach/detach and callback.
- Java threads/synchronization (8 threads × 20,000 increments + synchronized counter = 160,000), explicit exception handling.
- GC: ~48 MiB allocation churn, `System.gc()`, weak reference cleared; heap total grew from 2 MiB to ~24 MiB and passed.
- Both default execution and interpreter-only (`-Xint`) modes.
- Required option observed: `dalvikvm64` aborts by default with a read-barrier mismatch for the prebuilt `boot.art` unless `-Xgc:CMC` is passed on this run; with `-Xgc:CMC` both default and `-Xint` pass. (The formal runs include `-Xgc:CMC`.)

## Exact build
```bash
experiments/phase1/scripts/prepare-payload.sh
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh
# builds classes.dex with javac + .phase1-work/android-37.0/d8,
# libartjni.so with NDK r30 x86_64-linux-android37-clang,
# and prop-exec with Rust.
```

## Exact run
```bash
experiments/phase1/scripts/run-experiment-b.sh
```
Representative command (inside the namespace, after property seeding):
```bash
/andlink/prop-exec <required ro.* properties> -- \
  /apex/com.android.art/bin/dalvikvm64 -Xgc:CMC \
  -Dandlink.jni=/andlink/libartjni.so -cp /andlink/classes.dex \
  com.andlink.phase1.ArtTest all
# plus a second run adding -Xint
```
The script uses `andlink-nsrun` with `--andlink .phase1-work/guest-b` and the payload rootfs binds.

## Formal results
Logs: `logs/b-art-default.log`, `logs/b-art-int.log`.
```
[art] java.vm.name=Dalvik
[art] java.vm.version=2.1.0
[art] java.version=0
[art] os.arch=x86_64
[art] runtime.maxMemory=268435456
[art] totalMaps=2282 bootImageMaps=35
[art] firstBootMap=... [anon:dalvik-/system/framework/boot.art]
[art] bootImage=PASS
[art] corelibs=PASS
[art] jni add=42 callback=java-cb:ping threadCallback=java-cb:thread last=thread
[art] jni vmInfo=JNI_OnLoad=called JNIEnv=0x...
[art] jni=PASS
[art] threads counter=160000 sync=160000 -> PASS
[art] gc totalBefore=2097152 totalAfter=25215008 free=25133056 weakCleared=true sink=1128
[art] gc=PASS
[art] exceptions=PASS msg=phase1-check
[art] OVERALL=PASS
```
Both default and `-Xint` logs report `OVERALL=PASS`.

## Performance observations
No rigorous benchmark claimed. Formal run is fast (well under a couple of seconds inside the container); GC stress allocates ~48 MiB and weak refs clear. Boot image is mapped (`bootImageMaps=35`), avoiding pure imageless interpretation only. Full dex2oat AOT/JIT verification and multidex were not part of this spike; original single-dex + boot image + interpreter/default execution was proven.

## Limitations
- Official prebuilt payload; not built locally from pinned source (host cannot run Soong/full AOSP build).
- `-Xgc:CMC` workaround needed for the prebuilt boot image on this host; production boot images must be generated consistently (pinned build/GC config) or use a matching ART/boot image.
- No dex2oat AOT, JIT profiling, app process zygote path, or APK loading tested here; zygote/system_server is Experiment D.
- Property seeding via `prop-exec` is experimental (no real init property service/SELinux).
