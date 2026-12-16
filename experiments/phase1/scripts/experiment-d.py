#!/usr/bin/env python3
"""Experiment D formal bootstrap runner (see docs/phase-1/experiments/04-framework-bootstrap.md)."""
import os, subprocess, time, sys, re
SCRIPT = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(SCRIPT, "..", "..", ".."))
W = os.environ.get("PHASE1_WORK", os.path.join(ROOT, ".phase1-work"))
LOGS = os.environ.get("PHASE1_LOGS", os.path.join(ROOT, "docs/phase-1/experiments/logs"))
TIMEOUT = float(sys.argv[1]) if len(sys.argv) > 1 else 60.0
os.makedirs(LOGS, exist_ok=True)
cp = {}
for line in open(W + "/data/system/environ/classpath"):
    parts = line.strip().split()
    if len(parts) == 3 and parts[0] == "export":
        cp[parts[1]] = parts[2]
sockdir = os.path.join(W, "d-sockets")
os.makedirs(sockdir, exist_ok=True)
for n in os.listdir(sockdir):
    try: os.unlink(os.path.join(sockdir, n))
    except Exception: pass
logfile = os.path.join(LOGS, "d-logd.raw.log")
try: os.unlink(logfile)
except FileNotFoundError: pass
lp = subprocess.Popen([sys.executable, os.path.join(SCRIPT, "logd_collect.py"), sockdir, logfile],
    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
time.sleep(0.4)
maps = f"0:{os.getuid()}:1,1:100000:65535"
argv = [os.path.join(ROOT, "experiments/phase1/target/debug/andlink-nsrun"),
    "--rootfs", W+"/rootfs", "--system", W+"/root/system/system", "--system-ext", W+"/root/system_ext",
    "--product", W+"/root/product", "--vendor", W+"/root/vendor", "--apex", W+"/apexroot",
    "--linkerconfig", W+"/rootfs/linkerconfig", "--property-info", W+"/extra/property_info",
    "--binderfs", "--init-socket", "zygote", "--init-socket", "usap_pool_primary",
    "--bind", "/dev/dri:/dev/dri", "--bind", "/dev/dma_heap:/dev/dma_heap",
    "--bind", W+"/binder/guest:/andlink",
    "--bind", W+"/binder/libselinux.so:/system/lib64/libselinux.so",
    "--bind", sockdir+":/dev/socket",
    "--bind", W+"/root/system/system/etc:/etc",
    "--map", maps, "--gid-map", maps,
    "--env", "LD_PRELOAD=/system/lib64/libandlink-binder-nosecctx.so:/system/lib64/libandlink-framework-shim.so",
    "--env", "ANDROID_ROOT=/system", "--env", "ANDROID_DATA=/data",
    "--env", "ANDROID_ART_ROOT=/apex/com.android.art", "--env", "ANDROID_I18N_ROOT=/apex/com.android.i18n",
    "--env", "ANDROID_TZDATA_ROOT=/apex/com.android.tzdata", "--env", "ANDROID_STORAGE=/storage",
    "--env", "EXTERNAL_STORAGE=/sdcard", "--env", "ASEC_MOUNTPOINT=/mnt/asec", "--env", "TMPDIR=/data/local/tmp"]
for k, v in cp.items():
    argv += ["--env", f"{k}={v}"]
props = {}
for line in open(W+"/root/system/system/build.prop"):
    line = line.strip()
    if line.startswith("ro.") and "=" in line:
        k, v = line.split("=", 1); props[k] = v
props.update({"ro.property_service.version":"2","sys.use_memfd":"true","apexd.status":"ready",
  "apex.all.ready":"true","ro.zygote":"zygote64","servicemanager.ready":"true",
  "hwservicemanager.ready":"true","ro.product.model":"Android_SDK_x86_64","ro.product.brand":"Android",
  "ro.product.device":"generic_x86_64","ro.product.name":"sdk_x86_64","ro.product.manufacturer":"Google",
  "ro.serialno":"EMULATOR","ro.product.cpu.abilist":"x86_64","ro.product.cpu.abilist64":"x86_64",
  "ro.product.cpu.abilist32":""})
argv += ["--", "/andlink/framework-harness"] + [f"{k}={v}" for k, v in props.items()]
hlog = open(os.path.join(LOGS, "d-harness.log"), "w")
try:
    p = subprocess.run(argv, stdout=hlog, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, timeout=TIMEOUT)
    print("app rc=", p.returncode)
except subprocess.TimeoutExpired:
    print("app timeout (expected: system_server blocked on missing SurfaceFlinger/display stack)")
lp.terminate()
try: lp.wait(timeout=1)
except Exception: lp.kill()
hlog.close()
# Extract compact evidence from Bionic logd stream (raw log kept for forensics).
s = open(logfile, "rb").read()
runs = [m.group().decode() for m in re.finditer(rb"[ -~]{5,}", s)]
keys = ["SystemServer.Entered", "SystemServerTiming.StartActivityManager", "ActivityManagerService$Lifecycle",
        "ActivityTaskManagerService$Lifecycle", "SystemServerTiming.StartPowerManager", "PowerManagerService",
        "SystemServerTiming.StartLightsService", "lights_service_example_rust",
        "SystemServerTiming.StartDisplayManager", "DisplayManagerService",
        "Waited one second for SurfaceFlingerAIDL", "SurfaceFlinger.no suitable EGLConfig",
        "allocator-service.minigbm", "Failed to initialize driver",
        "FATAL EXCEPTION IN SYSTEM PROCESS: watchdog", "Zygote.Exit"]
seen = set(); out = []
for t in runs:
    if any(k in t for k in keys) and t not in seen:
        seen.add(t); out.append(t)
open(os.path.join(LOGS, "d-summary.log"), "w").write("\n".join(out[:120]) + "\n")
print("wrote", os.path.join(LOGS, "d-summary.log"))
