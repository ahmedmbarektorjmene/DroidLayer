#!/usr/bin/env python3
"""Experiment E formal run: native Wayland xdg-toplevel + guest memfd frame + injected input."""
import os, subprocess, time, shutil
SCRIPT = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(SCRIPT, "..", "..", ".."))
W = os.environ.get("PHASE1_WORK", os.path.join(ROOT, ".phase1-work"))
LOGS = os.environ.get("PHASE1_LOGS", os.path.join(ROOT, "docs/phase-1/experiments/logs"))
os.makedirs(LOGS, exist_ok=True)
os.chdir(ROOT)
subprocess.run(["pkill", "-x", "andlink-wayland-bridge"], stderr=subprocess.DEVNULL)
subprocess.run(["pkill", "-x", "frame-client"], stderr=subprocess.DEVNULL)
for p in [os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/run/user/1000"), ".ydotool_socket"),
          "/tmp/opencode/.ydotool_socket"]:
    try: os.unlink(p)
    except FileNotFoundError: pass
os.makedirs(os.path.join(W, "ipc-e"), exist_ok=True)
sock = os.path.join(W, "ipc-e", "frame.sock")
try: os.unlink(sock)
except FileNotFoundError: pass
env = dict(os.environ)
runtime = env.get("XDG_RUNTIME_DIR", "/run/user/1000")
wenv = {k: v for k, v in env.items() if k != "DISPLAY"}
wenv.update({"WAYLAND_DISPLAY": env.get("WAYLAND_DISPLAY", "wayland-1"), "XDG_RUNTIME_DIR": runtime})
yd = None
if shutil.which("ydotoold"):
    yd = subprocess.Popen(["ydotoold"], stdout=open(os.path.join(LOGS, "e-ydotoold.log"), "w"),
                          stderr=subprocess.STDOUT, env={**env, "XDG_RUNTIME_DIR": runtime})
    time.sleep(0.4)
bridge = subprocess.Popen([os.path.join(ROOT, "experiments/phase1/target/debug/andlink-wayland-bridge"), "--socket", sock],
                          stdout=open(os.path.join(LOGS, "e-bridge.log"), "w"), stderr=subprocess.STDOUT, env=wenv)
time.sleep(0.6)
guest = subprocess.Popen([
    "timeout", "-k", "1", "12", os.path.join(ROOT, "experiments/phase1/target/debug/andlink-nsrun"),
    "--rootfs", W+"/rootfs", "--system", W+"/root/system/system", "--system-ext", W+"/root/system_ext",
    "--product", W+"/root/product", "--vendor", W+"/root/vendor", "--apex", W+"/apexroot",
    "--linkerconfig", W+"/rootfs/linkerconfig", "--data", W+"/data",
    "--andlink", W+"/guest-e", "--bind", W+"/ipc-e:/andlink-ipc", "--",
    "/andlink/frame-client", "/andlink-ipc/frame.sock"],
    stdout=open(os.path.join(LOGS, "e-guest.log"), "w"), stderr=subprocess.STDOUT)
time.sleep(1.0)
# Optional KWin focus/activation for input delivery; Wayland compositor may already focus new toplevel.
script = os.path.join(ROOT, "experiments/phase1/scripts/activate_andlink.js")
if shutil.which("qdbus6") and os.path.exists("/tmp/opencode/activate_andlink.js"):
    script = "/tmp/opencode/activate_andlink.js"
if shutil.which("qdbus6") and os.path.exists(script):
    subprocess.run(["qdbus6", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", script], capture_output=True)
    subprocess.run(["qdbus6", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.start"], capture_output=True)
    time.sleep(0.6)
if shutil.which("ydotool") and yd is not None:
    envd = {**env, "YDOTOOL_SOCKET": os.path.join(runtime, ".ydotool_socket")}
    for cmd in [["mousemove", "-a", "1300", "200"], ["mousemove", "40", "30"],
                ["key", "30:1", "30:0"], ["key", "31:1", "31:0"], ["click", "0xc0"]]:
        subprocess.run(["ydotool", *cmd], env=envd, capture_output=True)
        time.sleep(0.25)
time.sleep(0.5)
if shutil.which("spectacle"):
    subprocess.run(["spectacle", "-b", "-n", "-f", "-o", os.path.join(LOGS, "e-screenshot.png")],
                   env=wenv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
j = subprocess.run(["journalctl", "--user", "-n", "200", "--no-pager"], capture_output=True, text=True)
open(os.path.join(LOGS, "e-kwin.log"), "w").write("\n".join(l for l in j.stdout.splitlines() if "ANDLINKWIN" in l) + "\n")
try: guest.wait(timeout=14)
except Exception: guest.kill()
bridge.terminate()
try: bridge.wait(timeout=1)
except Exception: bridge.kill()
if yd:
    yd.terminate()
    try: yd.wait(timeout=1)
    except Exception: yd.kill()
print("Experiment E finished; logs in", LOGS)
