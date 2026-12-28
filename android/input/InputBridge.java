package droidlinux.input;

import android.hardware.input.InputManagerGlobal;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.HashMap;
import java.util.Map;

/**
 * Host-to-guest input bridge for Android-Linux.
 *
 * The host Wayland presenter translates native Wayland pointer and keyboard
 * events using the compositor's active XKB keymap, then sends compact text
 * commands to this persistent guest helper over a shared Unix socket. The
 * helper reconstructs genuine Android KeyEvent/MotionEvent objects and injects
 * them through InputManagerGlobal, so all input travels through the real
 * InputManager/InputDispatcher/WindowManager path.
 */
public final class InputBridge {
    // Mode 0 injects asynchronously: InputDispatcher queues the event and
    // coalesces pointer movement per display frame. Waiting for each event to
    // finish here (mode 2) applies backpressure to the socket and lets
    // high-rate mouse motion pile up behind slow app frames.
    private static final int INJECT_ASYNC = 0;
    private static final String DEFAULT_SOCKET = "/data/.droidlinux-input.sock";

    private static InputManagerGlobal sInputManager;
    private static Method sSetActionButton;

    private static final Map<Integer, Long> sKeyDownTimes = new HashMap<>();
    private static long sPointerDownTime;

    private static void log(String message) {
        System.out.println("droidlinux-input: " + message);
    }

    private static InputManagerGlobal inputManager() {
        if (sInputManager == null) {
            sInputManager = InputManagerGlobal.getInstance();
        }
        return sInputManager;
    }

    private static void inject(android.view.InputEvent event) {
        try {
            boolean ok = inputManager().injectInputEvent(event, INJECT_ASYNC);
            if (!ok) {
                log("inject returned false for " + event);
            }
        } catch (Throwable t) {
            sInputManager = null;
            log("inject failed: " + t);
        }
    }

    private static void setActionButton(MotionEvent event, int button) throws Exception {
        if (sSetActionButton == null) {
            Method method = MotionEvent.class.getDeclaredMethod("setActionButton", int.class);
            method.setAccessible(true);
            sSetActionButton = method;
        }
        sSetActionButton.invoke(event, button);
    }

    private static void handleKey(String[] parts) {
        int action = Integer.parseInt(parts[1]);
        int code = Integer.parseInt(parts[2]);
        int meta = Integer.parseInt(parts[3]);
        int repeat = Integer.parseInt(parts[4]);
        long now = SystemClock.uptimeMillis();
        Long stored = sKeyDownTimes.get(code);
        long downTime;
        if (action == KeyEvent.ACTION_DOWN) {
            if (repeat == 0 || stored == null) {
                downTime = now;
                sKeyDownTimes.put(code, now);
            } else {
                downTime = stored;
            }
        } else {
            downTime = stored != null ? stored : now;
            sKeyDownTimes.remove(code);
        }
        KeyEvent event = new KeyEvent(downTime, now, action, code, repeat, meta,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD);
        inject(event);
    }

    private static void handleText(String[] parts) {
        String text = new String(Base64.getDecoder().decode(parts[1]), StandardCharsets.UTF_8);
        if (text.isEmpty()) {
            return;
        }
        long now = SystemClock.uptimeMillis();
        KeyEvent event = new KeyEvent(now, text, KeyCharacterMap.VIRTUAL_KEYBOARD, 0);
        inject(event);
    }

    private static void handleMotion(String[] parts) {
        int action = Integer.parseInt(parts[1]);
        float x = Float.parseFloat(parts[2]);
        float y = Float.parseFloat(parts[3]);
        int meta = Integer.parseInt(parts[4]);
        int buttonState = Integer.parseInt(parts[5]);
        int actionButton = Integer.parseInt(parts[6]);
        int source = Integer.parseInt(parts[7]);
        float hscroll = Float.parseFloat(parts[8]);
        float vscroll = Float.parseFloat(parts[9]);
        long now = SystemClock.uptimeMillis();
        if (action == MotionEvent.ACTION_DOWN || sPointerDownTime == 0) {
            sPointerDownTime = now;
        }
        long downTime = sPointerDownTime;

        MotionEvent.PointerProperties[] props = new MotionEvent.PointerProperties[1];
        props[0] = new MotionEvent.PointerProperties();
        props[0].id = 0;
        props[0].toolType = MotionEvent.TOOL_TYPE_MOUSE;

        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[1];
        coords[0] = new MotionEvent.PointerCoords();
        coords[0].clear();
        coords[0].x = x;
        coords[0].y = y;
        coords[0].setAxisValue(MotionEvent.AXIS_X, x);
        coords[0].setAxisValue(MotionEvent.AXIS_Y, y);
        coords[0].setAxisValue(MotionEvent.AXIS_PRESSURE, buttonState != 0 ? 1.0f : 0.0f);
        if (hscroll != 0.0f) {
            coords[0].setAxisValue(MotionEvent.AXIS_HSCROLL, hscroll);
        }
        if (vscroll != 0.0f) {
            coords[0].setAxisValue(MotionEvent.AXIS_VSCROLL, vscroll);
        }

        MotionEvent event = MotionEvent.obtain(downTime, now, action, 1, props, coords,
                meta, buttonState, 1.0f, 1.0f, 0, 0, source, 0);
        if (actionButton != 0
                || action == MotionEvent.ACTION_BUTTON_PRESS
                || action == MotionEvent.ACTION_BUTTON_RELEASE) {
            try {
                setActionButton(event, actionButton);
            } catch (Throwable t) {
                log("setActionButton failed: " + t);
            }
        }
        inject(event);
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            sPointerDownTime = 0;
        }
    }

    private static void handleLine(String line) {
        if (line.isEmpty()) {
            return;
        }
        String[] parts = line.split(" ");
        try {
            switch (parts[0]) {
                case "K":
                    if (parts.length >= 5) {
                        handleKey(parts);
                    }
                    break;
                case "T":
                    if (parts.length >= 2) {
                        handleText(parts);
                    }
                    break;
                case "M":
                    if (parts.length >= 10) {
                        handleMotion(parts);
                    }
                    break;
                default:
                    break;
            }
        } catch (Throwable t) {
            log("bad command '" + line + "': " + t);
        }
    }

    public static void main(String[] args) throws Exception {
        String socketPath = args.length > 0 ? args[0] : DEFAULT_SOCKET;
        boolean connected = false;
        while (true) {
            LocalSocket socket = null;
            try {
                socket = new LocalSocket();
                socket.connect(new LocalSocketAddress(socketPath,
                        LocalSocketAddress.Namespace.FILESYSTEM));
                if (!connected) {
                    log("connected to " + socketPath);
                    connected = true;
                }
                BufferedReader reader = new BufferedReader(new InputStreamReader(
                        socket.getInputStream(), StandardCharsets.UTF_8));
                String line;
                while ((line = reader.readLine()) != null) {
                    handleLine(line);
                }
            } catch (Throwable t) {
                if (connected) {
                    log("disconnected: " + t);
                    connected = false;
                }
            } finally {
                if (socket != null) {
                    try {
                        socket.close();
                    } catch (Throwable ignored) {
                    }
                }
            }
            try {
                Thread.sleep(200);
            } catch (InterruptedException ignored) {
            }
        }
    }
}