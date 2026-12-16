# Experiment E — Wayland vertical slice

**Verdict: PASS.**

## Revisions and components
- Host bridge: `experiments/phase1/host/andlink-wayland-bridge` (glibc Rust, `wayland-client 0.31.15`, `wayland-protocols 0.32.13`), native Wayland client: `wl_compositor`, `wl_shm`, `wl_seat`, `xdg_wm_base`, xdg-toplevel, double-buffered ARGB8888 memfd.
- Guest producer: `experiments/phase1/guest/frame-client` (Bionic x86_64 Rust, API 37 NDK linker), connected over a Unix socket with `SCM_RIGHTS` memfd passing. Protocol: 16-byte `"ALK1"` messages (HELLO/READY/FRAME/ACK + pointer/keyboard events).
- Live Wayland compositor: KWin Wayland session, `WAYLAND_DISPLAY=wayland-1`, `XDG_RUNTIME_DIR=/run/user/1000`, xdg_wm_base v6, wl_seat v11; `ydotoold`/`ydotool 1.0.4` for real input injection; `spectacle` for screenshot; KWin scripting (org.kde.kwin.Scripting) used only to focus/query the toplevel during the test.
- No X11/XWayland used; environment for bridge/guest excludes `DISPLAY`.

## What was tested
- Bridge creates a native xdg-toplevel with title `Andlink Phase 1 Android Frame`, app_id `andlink-phase1-frame`, size 640x360.
- Guest renders software frames into a double-buffer memfd and sends HELLO with the fd via SCM_RIGHTS; bridge creates two `wl_buffer`s and commits frames; compositor returns buffer release; bridge sends ACK to guest (flow control).
- Input: pointer enter/motion/button and keyboard events delivered by the compositor are forwarded to the guest, mapped into guest surface coordinates (surface→buffer scaling), and evdev keycodes are mapped to Android keycodes (e.g. evdev 30 → Android 29, evdev 31 → Android 47).
- Guest logs input and sends updated frames reflecting state; KWin log confirms the native window exists and was active.
- Screenshot captured by `spectacle` (`logs/e-screenshot.png`, 1920x1200 desktop showing the Andlink frame).

## Exact build
```bash
experiments/phase1/scripts/prepare-payload.sh
experiments/phase1/scripts/build-host.sh
experiments/phase1/scripts/build-guest.sh
```

## Exact run
```bash
WAYLAND_DISPLAY=wayland-1 XDG_RUNTIME_DIR=/run/user/1000 \
  experiments/phase1/scripts/run-experiment-e.sh
```
Runner starts `ydotoold` if available, starts the bridge on a Unix socket, launches `andlink-nsrun` with `--andlink .phase1-work/guest-e --bind .phase1-work/ipc-e:/andlink-ipc -- /andlink/frame-client /andlink-ipc/frame.sock`, injects mouse/keyboard via `ydotool`, takes a screenshot via `spectacle`, logs KWin windows, and terminates cleanly.

## Formal results
Logs: `logs/e-bridge.log`, `logs/e-guest.log`, `logs/e-kwin.log`, screenshot `logs/e-screenshot.png`.
Key bridge lines:
```
[bridge] bind wl_compositor v6
[bridge] bind wl_shm v2
[bridge] bind wl_seat v7
[bridge] bind xdg_wm_base v6
[bridge] xdg-toplevel created title="Andlink Phase 1 Android Frame" app_id=andlink-phase1-frame
[bridge] HELLO memfd=640x360 format=ARGB8888 buffers=2 size=921600 -> READY
[bridge] FRAME received seq=1 buffer=0
[bridge] COMMIT xdg-toplevel seq=1 buffer=0 size=640x360
[bridge] BUFFER_RELEASE buffer=0 seq=1 -> ACK
[bridge] INPUT pointer_enter ... -> guest(...)
[bridge] INPUT key evdev=30 pressed=1 ...
...
```
Key guest lines:
```
[frame-client] start pid=1 uid=0 bionic x86_64 width=640 height=360
[frame-client] connected to host bridge
[frame-client] READY 640x360 memfd sent via SCM_RIGHTS
[frame-client] FRAME sent seq=1 buffer=0 ptr=(320,180) ...
[frame-client] INPUT pointer kind=0x100 ...
[frame-client] INPUT key evdev=30 state=1 android_keycode=29
[frame-client] INPUT key evdev=31 state=1 android_keycode=47
```
KWin journal excerpt:
```
ANDLINKWIN Andlink Phase 1 Android Frame andlink-phase1-frame KWin::RectF(...) true
```

## Performance observations
Frame delivery is shared-memory copy via wl_shm (no dmabuf zero-copy in this spike). 29 frames were produced/committed during the final formal run with ACK backpressure; no frame-time benchmark or GPU rendering claim. 640x360 ARGB8888 buffer is 921,600 bytes per buffer (2 buffers = 1,843,200 bytes memfd).

## Limitations
- Software rendering only; no Android SurfaceFlinger/virtual display integration yet (the boundary validated here is Android-side frame producer ↔ host Wayland xdg-toplevel over memfd+Unix socket).
- No dmabuf/zero-copy path, no multi-window/task lifecycle, IME, clipboard, drag/drop, scaling beyond basic surface→buffer mapping, or input method protocols.
- Input test uses synthetic evdev injection via ydotool/KWin; X11 not used.
- KWin focus query used a test script; production will not rely on compositor-specific KWin scripting.
