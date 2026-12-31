package droidlayer.dev;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.PixelFormat;
import android.graphics.drawable.Drawable;
import android.hardware.HardwareBuffer;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.hardware.display.VirtualDisplayConfig;
import android.media.Image;
import android.media.ImageReader;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.ParcelFileDescriptor;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.util.Log;
import android.view.Surface;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;

/**
 * Guest-side task/window controller. Each Android task is assigned its own
 * virtual display whose ImageReader sink is exported as a dma-buf frame stream
 * to a dedicated native Wayland presenter on the host.
 */
public final class DroidLayerWindowManager {
    private static final String TAG = "DroidLayerWM";
    private static final String WM_DIR = "/data/.droidlayer-wm";
    private static final String CONTROLLER_SOCKET = WM_DIR + "/controller.sock";
    private static final int PRIMARY_DISPLAY_ID = 1;
    private static final int WIDTH = 1280;
    private static final int HEIGHT = 720;
    private static final int DPI = 160;
    // Desktop presentation is GPU-bound rather than tied to a physical panel.
    // Request an effectively open refresh rate so SurfaceFlinger schedules app
    // frames as fast as the GPU allows instead of falling back to 60 Hz. Keep
    // this in sync with kOpenRefreshRateHz in composer_service.cpp.
    private static final float OPEN_REFRESH_RATE = 1000.0f;
    private static final int MAX_SPARE = 6;
    private static final int FLAG_PUBLIC = 1;
    private static final int FLAG_OWN_CONTENT_ONLY = 8;
    private static final int FLAG_TRUSTED = 1 << 10;
    private static final int DISPLAY_FLAGS = FLAG_PUBLIC | FLAG_OWN_CONTENT_ONLY | FLAG_TRUSTED;
    private static final int READER_MAX_IMAGES = 3;

    private static final Object LOCK = new Object();
    private static volatile boolean sStarted;
    private static Handler sHandler;
    private static Context sContext;
    private static DisplayManager sDisplayManager;
    private static ClassLoader sLoader;
    private static volatile boolean sInterceptorInstalled;
    private static long sLastInterceptorAttempt;
    private static Object sAtmService;
    private static Method sStartActivityMethod;
    private static Method sGetTasksMethod;
    private static Method sRemoveTaskMethod;
    private static LocalServerSocket sServerSocket;
    private static ParcelFileDescriptor sServerPfd;
    private static LocalSocket sClient;
    private static OutputStream sClientOut;
    private static final Object OUT_LOCK = new Object();
    private static final Map<Integer, WindowState> WINDOWS = new HashMap<Integer, WindowState>();
    private static final List<WindowState> SPARES = new ArrayList<WindowState>();
    private static long sNextSeq = 1;
    private static long sLastAppSync;

    private DroidLayerWindowManager() {}

    private static final class WindowState {
        int displayId;
        VirtualDisplay display;
        ImageReader reader;
        long sink;
        String sinkPath;
        int width = WIDTH;
        int height = HEIGHT;
        int dpi = DPI;
        boolean assigned;
        String packageName = "";
        String title = "";
        String component = "";
        int taskId = 0;
        int lastCfgSeq = -1;
        long assignedAt;
        long lastSeenAt;
        boolean seenTask;
        boolean back;
        int lastReportedBack = -1;
        int lastReportedTask = -1;
        HandlerThread sinkThread;
        Handler sinkHandler;
    }

    public static void start() {
        if (sStarted) return;
        sStarted = true;
        sLoader = Thread.currentThread().getContextClassLoader();
        if (sLoader == null) sLoader = DroidLayerWindowManager.class.getClassLoader();
        Thread thread = new Thread(new Runnable() {
            @Override public void run() {
                try {
                    initAndRun();
                } catch (Throwable t) {
                    Log.e(TAG, "fatal: " + t, t);
                }
            }
        }, "DroidLayerWM-init");
        thread.setDaemon(true);
        thread.start();
    }

    private static void initAndRun() throws Exception {
        // Wait for SystemServer to finish boot before touching ActivityThread
        // services. SystemContext acquisition creates DisplayManagerGlobal and
        // races PackageManagerService initialization if done earlier.
        Class<?> props = Class.forName("android.os.SystemProperties");
        java.lang.reflect.Method getProp = props.getMethod("get", String.class, String.class);
        Object bootVal = null;
        while (!"1".equals(bootVal = getProp.invoke(null, "sys.boot_completed", "0"))) {
            Thread.sleep(50);
        }
        while (true) {
            try {
                Class<?> activityThreadClass = Class.forName("android.app.ActivityThread");
                Object activityThread = activityThreadClass.getMethod("currentActivityThread").invoke(null);
                if (activityThread != null) {
                    Context context = (Context) activityThreadClass.getMethod("getSystemContext").invoke(activityThread);
                    if (context != null) {
                        DisplayManager dm = (DisplayManager) context.getSystemService(Context.DISPLAY_SERVICE);
                        if (dm != null && resolveAtm()) {
                            sContext = context;
                            sDisplayManager = dm;
                            break;
                        }
                    }
                }
            } catch (Throwable t) {
                Log.w(TAG, "waiting for system services: " + t);
            }
            Thread.sleep(200);
        }

        HandlerThread ht = new HandlerThread("DroidLayerWM");
        ht.start();
        sHandler = new Handler(ht.getLooper());

        try {
            installInterceptor();
            sInterceptorInstalled = true;
        } catch (Throwable t) {
            Log.w(TAG, "interceptor registration pending: " + t);
        }

        final File dir = new File(WM_DIR);
        if (!dir.exists()) dir.mkdirs();

        Thread acceptThread = new Thread(new Runnable() {
            @Override public void run() {
                acceptLoop();
            }
        }, "DroidLayerWM-control");
        acceptThread.setDaemon(true);
        acceptThread.start();

        sHandler.post(new Runnable() {
            @Override public void run() {
                maintenance();
            }
        });
    }

    private static boolean resolveAtm() {
        if (sAtmService != null) return true;
        try {
            Class<?> atmClass = Class.forName("android.app.ActivityTaskManager");
            Object service = atmClass.getMethod("getService").invoke(null);
            if (service == null) return false;
            Class<?> iface = Class.forName("android.app.IActivityTaskManager");
            if (sStartActivityMethod == null) {
                for (Method m : iface.getMethods()) {
                    if (m.getName().equals("startActivity") && m.getParameterCount() == 11) {
                        sStartActivityMethod = m;
                        break;
                    }
                }
            }
            if (sRemoveTaskMethod == null) {
                for (Method m : iface.getMethods()) {
                    if (m.getName().equals("removeTask") && m.getParameterCount() == 1
                            && m.getParameterTypes()[0] == int.class) {
                        sRemoveTaskMethod = m;
                        break;
                    }
                }
            }
            sAtmService = service;
            return sStartActivityMethod != null;
        } catch (Throwable t) {
            return false;
        }
    }

    private static final class SinkListener implements ImageReader.OnImageAvailableListener {
        final long sink;
        final int displayId;
        SinkListener(long sink, int displayId) {
            this.sink = sink;
            this.displayId = displayId;
        }
        @Override public void onImageAvailable(ImageReader reader) {
            Image image = null;
            HardwareBuffer hb = null;
            try {
                image = reader.acquireLatestImage();
                if (image == null) return;
                hb = image.getHardwareBuffer();
                if (hb == null) return;
                int seq = (int) (synchronizedNextSeq() & 0x7fffffff);
                if (seq == 0) seq = (int) (synchronizedNextSeq() & 0x7fffffff);
                DroidLayerSink.sendFrame(sink, hb, seq, image.getWidth(), image.getHeight());
            } catch (Throwable t) {
                Log.w(TAG, "frame sink error: " + t);
            } finally {
                if (hb != null) {
                    try { hb.close(); } catch (Throwable ignored) {}
                }
                if (image != null) {
                    try { image.close(); } catch (Throwable ignored) {}
                }
            }
        }
    }

    private static synchronized long synchronizedNextSeq() {
        return sNextSeq++;
    }

    private static WindowState createDisplay(boolean spare) {
        try {
            int serial = (int) (sNextSeq++ & 0x7fffffff);
            String name = (spare ? "droidlayer-spare-" : "droidlayer-task-") + serial;
            VirtualDisplayConfig config = new VirtualDisplayConfig.Builder(name, WIDTH, HEIGHT, DPI)
                    .setFlags(DISPLAY_FLAGS)
                    .setRequestedRefreshRate(OPEN_REFRESH_RATE)
                    .build();
            ImageReader reader = ImageReader.newInstance(WIDTH, HEIGHT, PixelFormat.RGBA_8888, READER_MAX_IMAGES);
            VirtualDisplay vd = sDisplayManager.createVirtualDisplay(config, sHandler, null);
            if (vd == null) {
                reader.close();
                Log.w(TAG, "createVirtualDisplay returned null");
                return null;
            }
            int displayId = vd.getDisplay().getDisplayId();
            String sock = WM_DIR + "/frame-" + displayId + ".sock";
            long sink = DroidLayerSink.create(sock);
            if (sink == 0) {
                vd.release();
                reader.close();
                return null;
            }
            WindowState st = new WindowState();
            st.displayId = displayId;
            st.display = vd;
            st.reader = reader;
            st.sink = sink;
            st.sinkPath = sock;
            st.width = WIDTH;
            st.height = HEIGHT;
            st.dpi = DPI;
            st.assigned = !spare;
            st.assignedAt = System.currentTimeMillis();
            startSinkThread(st);
            reader.setOnImageAvailableListener(new SinkListener(sink, displayId), st.sinkHandler);
            Log.i(TAG, "created virtual display " + displayId + " spare=" + spare);
            return st;
        } catch (Throwable t) {
            Log.e(TAG, "createDisplay failed: " + t, t);
            return null;
        }
    }

    private static void startSinkThread(WindowState st) {
        HandlerThread ht = new HandlerThread("DroidLayerSink-" + st.displayId);
        ht.start();
        st.sinkThread = ht;
        st.sinkHandler = new Handler(ht.getLooper());
    }

    private static String lookupLabel(String packageName, String component) {
        try {
            PackageManager pm = sContext.getPackageManager();
            if (component != null && !component.isEmpty() && !component.equals("-")) {
                ComponentName cn = ComponentName.unflattenFromString(component);
                if (cn != null) {
                    try {
                        ActivityInfo ai = pm.getActivityInfo(cn, 0);
                        CharSequence cs = ai.loadLabel(pm);
                        if (cs != null && cs.length() > 0) return sanitize(cs.toString());
                    } catch (Throwable ignored) {}
                }
            }
            ApplicationInfo ai = pm.getApplicationInfo(packageName, 0);
            CharSequence cs = pm.getApplicationLabel(ai);
            if (cs != null) return sanitize(cs.toString());
        } catch (Throwable ignored) {}
        return sanitize(packageName);
    }

    private static String sanitize(String s) {
        if (s == null) return "";
        return s.replace('\t', ' ').replace('\n', ' ').replace('\r', ' ').trim();
    }

    private static void replenishSpares() {
        synchronized (LOCK) {
            while (SPARES.size() < MAX_SPARE) {
                WindowState st = createDisplay(true);
                if (st == null) break;
                SPARES.add(st);
            }
        }
    }

    private static WindowState takeSpare(String packageName, String component) {
        synchronized (LOCK) {
            if (SPARES.isEmpty()) {
                return null;
            }
            WindowState st = SPARES.remove(0);
            st.assigned = true;
            st.assignedAt = System.currentTimeMillis();
            st.packageName = packageName == null ? "" : packageName;
            st.component = component == null ? "" : component;
            st.title = lookupLabel(st.packageName, st.component);
            st.taskId = 0;
            st.lastSeenAt = 0;
            st.seenTask = false;
            st.back = false;
            st.lastReportedBack = -1;
            st.lastReportedTask = -1;
            WINDOWS.put(st.displayId, st);
            return st;
        }
    }

    private static WindowState allocateWindow(String packageName, String component) {
        WindowState st = takeSpare(packageName, component);
        if (st == null) {
            st = createDisplay(false);
            if (st == null) return null;
            st.packageName = packageName == null ? "" : packageName;
            st.component = component == null ? "" : component;
            st.title = lookupLabel(st.packageName, st.component);
            synchronized (LOCK) {
                WINDOWS.put(st.displayId, st);
            }
        }
        return st;
    }

    private static void emit(String line) {
        synchronized (OUT_LOCK) {
            if (sClientOut == null) return;
            try {
                sClientOut.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                sClientOut.flush();
            } catch (Throwable t) {
                try { sClient.close(); } catch (Throwable ignored) {}
                sClient = null;
                sClientOut = null;
            }
        }
    }

    private static void exportAppIcon(PackageManager pm, String pkg) {
        try {
            File dir = new File(WM_DIR + "/icons");
            if (!dir.exists()) {
                dir.mkdirs();
                dir.setReadable(true, false);
                dir.setWritable(true, false);
                dir.setExecutable(true, false);
            }
            File target = new File(dir, pkg + ".png");
            File raw = new File(dir, pkg + ".rgba");
            if (target.isFile() && target.length() > 0
                    && raw.isFile() && raw.length() > 0) return;
            Drawable drawable = pm.getApplicationIcon(pkg);
            if (drawable == null) return;
            final int size = 256;
            Bitmap bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
            Canvas canvas = new Canvas(bitmap);
            drawable.setBounds(0, 0, size, size);
            drawable.draw(canvas);
            File tmp = new File(dir, "." + pkg + ".png.tmp");
            FileOutputStream out = new FileOutputStream(tmp);
            try {
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out);
                out.flush();
            } finally {
                out.close();
            }
            tmp.setReadable(true, false);
            if (!tmp.renameTo(target)) {
                target.delete();
                tmp.renameTo(target);
            }
            int[] pixels = new int[size * size];
            bitmap.getPixels(pixels, 0, size, 0, 0, size, size);
            bitmap.recycle();
            ByteBuffer buffer = ByteBuffer.allocate(12 + size * size * 4)
                    .order(ByteOrder.LITTLE_ENDIAN);
            buffer.put((byte) 'D').put((byte) 'L').put((byte) 'I').put((byte) '1');
            buffer.putInt(size);
            buffer.putInt(size);
            for (int argb : pixels) {
                int a = (argb >>> 24) & 0xff;
                int r = ((argb >>> 16) & 0xff) * a / 255;
                int g = ((argb >>> 8) & 0xff) * a / 255;
                int b = (argb & 0xff) * a / 255;
                buffer.putInt((a << 24) | (r << 16) | (g << 8) | b);
            }
            File rawTmp = new File(dir, "." + pkg + ".rgba.tmp");
            FileOutputStream rawOut = new FileOutputStream(rawTmp);
            try {
                rawOut.write(buffer.array());
                rawOut.flush();
            } finally {
                rawOut.close();
            }
            rawTmp.setReadable(true, false);
            if (!rawTmp.renameTo(raw)) {
                raw.delete();
                rawTmp.renameTo(raw);
            }
        } catch (Throwable t) {
            Log.w(TAG, "export icon " + pkg + ": " + t);
        }
    }

    private static void emitInstalledApps() {
        if (sContext == null) return;
        synchronized (OUT_LOCK) {
            if (sClientOut == null) return;
            try {
                PackageManager pm = sContext.getPackageManager();
                Intent intent = new Intent(Intent.ACTION_MAIN);
                intent.addCategory(Intent.CATEGORY_LAUNCHER);
                List<ResolveInfo> resolved = pm.queryIntentActivities(intent, 0);
                Map<String, String[]> apps = new java.util.LinkedHashMap<String, String[]>();
                for (ResolveInfo ri : resolved) {
                    if (ri == null || ri.activityInfo == null) continue;
                    ActivityInfo ai = ri.activityInfo;
                    String pkg = ai.packageName;
                    if (pkg == null || pkg.isEmpty() || pkg.equals("com.droidlayer.files")) continue;
                    if (apps.containsKey(pkg)) continue;
                    String component = new ComponentName(pkg, ai.name).flattenToString();
                    CharSequence cs = null;
                    try { cs = ri.loadLabel(pm); } catch (Throwable ignored) {}
                    if (cs == null || cs.length() == 0) {
                        try { cs = ai.loadLabel(pm); } catch (Throwable ignored) {}
                    }
                    String label = sanitize(cs == null ? pkg : cs.toString());
                    int appFlags = ai.applicationInfo == null ? 0 : ai.applicationInfo.flags;
                    boolean uninstallable = (appFlags & (ApplicationInfo.FLAG_SYSTEM
                            | ApplicationInfo.FLAG_UPDATED_SYSTEM_APP)) == 0
                            && !"com.android.vending".equals(pkg)
                            && !"com.android.settings".equals(pkg);
                    apps.put(pkg, new String[] { component, label, uninstallable ? "1" : "0" });
                    exportAppIcon(pm, pkg);
                }
                emit("APPS_BEGIN\t" + apps.size());
                for (Map.Entry<String, String[]> e : apps.entrySet()) {
                    emit("APP\t" + sanitize(e.getKey()) + "\t"
                            + sanitize(e.getValue()[0]) + "\t" + sanitize(e.getValue()[1])
                            + "\t" + e.getValue()[2]);
                }
                emit("APPS_END\t" + apps.size());
                sLastAppSync = System.currentTimeMillis();
            } catch (Throwable t) {
                Log.w(TAG, "emit installed apps: " + t);
            }
        }
    }

    private static void emitWindow(String kind, WindowState st) {
        emit(kind + "\t" + st.displayId + "\t" + st.taskId + "\t" + sanitize(st.packageName)
                + "\t" + sanitize(st.title) + "\t" + (st.back ? "1" : "0"));
    }

    private static void acceptLoop() {
        while (true) {
            try {
                if (sServerSocket == null) {
                    File f = new File(CONTROLLER_SOCKET);
                    if (f.exists()) f.delete();
                    int listenFd = DroidLayerSink.bindServer(CONTROLLER_SOCKET);
                    if (listenFd < 0) throw new java.io.IOException("bind controller socket failed");
                    ParcelFileDescriptor pfd = ParcelFileDescriptor.fromFd(listenFd);
                    sServerPfd = pfd;
                    try { sServerSocket = new LocalServerSocket(pfd.getFileDescriptor()); }
                    catch (Throwable t) {
                        pfd.close();
                        sServerPfd = null;
                        throw t;
                    }
                    Log.i(TAG, "controller socket ready at " + CONTROLLER_SOCKET);
                }
                LocalSocket client = sServerSocket.accept();
                synchronized (OUT_LOCK) {
                    if (sClient != null) {
                        try { sClient.close(); } catch (Throwable ignored) {}
                    }
                    sClient = client;
                    sClientOut = client.getOutputStream();
                }
                Log.i(TAG, "controller client connected");
                emitInstalledApps();
                handleClient(client);
                synchronized (OUT_LOCK) {
                    if (sClient == client) {
                        sClient = null;
                        sClientOut = null;
                    }
                }
                try { client.close(); } catch (Throwable ignored) {}
            } catch (Throwable t) {
                Log.w(TAG, "controller accept error: " + t);
                try { Thread.sleep(200); } catch (InterruptedException ignored) {}
            }
        }
    }

    private static void handleClient(LocalSocket client) {
        try {
            InputStream in = client.getInputStream();
            byte[] buf = new byte[4096];
            StringBuilder pending = new StringBuilder();
            while (true) {
                int n = in.read(buf);
                if (n < 0) break;
                pending.append(new String(buf, 0, n, StandardCharsets.UTF_8));
                int nl;
                while ((nl = pending.indexOf("\n")) >= 0) {
                    String line = pending.substring(0, nl).trim();
                    pending.delete(0, nl + 1);
                    if (!line.isEmpty()) handleCommand(line);
                }
                if (pending.length() > 65536) pending.setLength(0);
            }
        } catch (Throwable t) {
            Log.i(TAG, "controller client disconnected: " + t);
        }
    }

    private static void handleCommand(String line) {
        String[] parts = line.split("\t", -1);
        if (parts.length == 0) return;
        if (parts[0].equals("LAUNCH")) {
            final String reqId = parts.length > 1 ? parts[1] : "";
            final String pkg = parts.length > 2 ? parts[2] : "";
            final String component = parts.length > 3 ? parts[3] : "";
            final String title = parts.length > 4 ? parts[4] : "";
            sHandler.post(new Runnable() {
                @Override public void run() {
                    doLaunch(reqId, pkg, component, title);
                }
            });
        } else if (parts[0].equals("CLOSE") && parts.length > 1) {
            final int displayId;
            try { displayId = Integer.parseInt(parts[1]); } catch (Throwable t) { return; }
            sHandler.post(new Runnable() {
                @Override public void run() { closeWindow(displayId); }
            });
        }
    }

    private static void replyLaunch(String reqId, boolean ok, int displayId, int taskId, String msg) {
        emit("LAUNCHED\t" + reqId + "\t" + (ok ? "ok" : "err") + "\t" + displayId
                + "\t" + taskId + "\t" + sanitize(msg));
    }

    private static void doLaunch(String reqId, String pkg, String component, String title) {
        WindowState st = allocateWindow(pkg, component);
        if (st == null) {
            replyLaunch(reqId, false, 0, 0, "no virtual display available");
            return;
        }
        if (!title.isEmpty()) st.title = sanitize(title);
        try {
            Intent intent = new Intent();
            if (component != null && !component.isEmpty() && !component.equals("-")) {
                ComponentName cn = ComponentName.unflattenFromString(component);
                if (cn == null) throw new IllegalArgumentException("bad component " + component);
                intent.setComponent(cn);
            } else {
                intent.setPackage(pkg);
                intent.setAction(Intent.ACTION_MAIN);
                intent.addCategory(Intent.CATEGORY_LAUNCHER);
            }
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK);
            ActivityOptions_launchOnDisplay(st.displayId);
            Bundle options = makeOptions(st.displayId);
            if (sAtmService == null || sStartActivityMethod == null) resolveAtm();
            Object result = invokeAtmStart(intent, options);
            Log.i(TAG, "startActivity " + component + " on display " + st.displayId + " => " + result);
            replenishSpares();
            emitWindow("WINDOW", st);
            replyLaunch(reqId, true, st.displayId, st.taskId, "");
        } catch (Throwable t) {
            Log.e(TAG, "launch failed: " + t, t);
            closeWindowInternal(st);
            replyLaunch(reqId, false, 0, 0, String.valueOf(t));
        }
    }

    private static void ActivityOptions_launchOnDisplay(int displayId) {
        // marker helper kept for readability; actual options built below
    }

    private static Bundle makeOptions(int displayId) {
        android.app.ActivityOptions opts = android.app.ActivityOptions.makeBasic();
        opts.setLaunchDisplayId(displayId);
        return opts.toBundle();
    }

    private static Object invokeAtmStart(Intent intent, Bundle options) throws Exception {
        Class<?> iface = Class.forName("android.app.IActivityTaskManager");
        Method start = sStartActivityMethod;
        if (start == null) {
            for (Method m : iface.getMethods()) {
                if (m.getName().equals("startActivity") && m.getParameterCount() == 11) {
                    start = m;
                    sStartActivityMethod = m;
                    break;
                }
            }
        }
        if (start == null) throw new IllegalStateException("IActivityTaskManager.startActivity not found");
        Class<?>[] pts = start.getParameterTypes();
        Object[] args = new Object[pts.length];
        for (int i = 0; i < pts.length; i++) {
            Class<?> pt = pts[i];
            if (pt == String.class) {
                if (i == 1) args[i] = "android";
            } else if (pt == Intent.class) {
                args[i] = intent;
            } else if (pt == Bundle.class) {
                args[i] = options;
            } else if (pt == int.class || pt == Integer.class) {
                if (i == 7) args[i] = 0;
                else if (i == 8) args[i] = 0;
                else args[i] = 0;
            } else if (pt == boolean.class || pt == Boolean.class) {
                args[i] = false;
            }
        }
        try {
            return start.invoke(sAtmService, args);
        } catch (IllegalAccessException e) {
            start.setAccessible(true);
            return start.invoke(sAtmService, args);
        }
    }

    private static void installInterceptor() throws Exception {
        Class<?> callbackCls = Class.forName("com.android.server.wm.ActivityInterceptorCallback", true, sLoader);
        final Class<?> resultCls = Class.forName("com.android.server.wm.ActivityInterceptorCallback$ActivityInterceptResult", true, sLoader);
        final Constructor<?> resultCtor = resultCls.getDeclaredConstructor(
                Intent.class, android.app.ActivityOptions.class, boolean.class);
        resultCtor.setAccessible(true);
        Object proxy = Proxy.newProxyInstance(callbackCls.getClassLoader(),
                new Class<?>[] { callbackCls }, new InvocationHandler() {
                    @Override public Object invoke(Object p, Method method, Object[] args) throws Throwable {
                        String name = method.getName();
                        if (name.equals("onInterceptActivityLaunch") && args != null && args.length == 1) {
                            return interceptActivityLaunch(args[0], resultCtor);
                        }
                        if (name.equals("onActivityLaunched")) return null;
                        if (name.equals("toString")) return "DroidLayerActivityInterceptor";
                        if (name.equals("hashCode")) return System.identityHashCode(p);
                        if (name.equals("equals")) return p == args[0];
                        return null;
                    }
                });
        Class<?> internalCls = Class.forName("com.android.server.wm.ActivityTaskManagerInternal", true, sLoader);
        Class<?> localServices = Class.forName("com.android.server.LocalServices", true, sLoader);
        Object internal = localServices.getMethod("getService", Class.class).invoke(null, internalCls);
        Method register = null;
        for (Method m : internalCls.getMethods()) {
            if (m.getName().equals("registerActivityStartInterceptor") && m.getParameterCount() == 2) {
                register = m;
                break;
            }
        }
        if (register == null) throw new IllegalStateException("registerActivityStartInterceptor not found");
        register.setAccessible(true);
        // The registry requires a valid ordered id; use the first unused slot.
        Throwable last = null;
        int[] ids = new int[] { 2, 5, 6, 0, 1000, 1001 };
        for (int id : ids) {
            try {
                register.invoke(internal, id, proxy);
                Log.i(TAG, "registered activity interceptor id=" + id);
                return;
            } catch (InvocationTargetException ite) {
                last = ite.getCause();
            } catch (Throwable t) {
                last = t;
                break;
            }
        }
        throw new IllegalStateException("interceptor registration failed", last);
    }

    private static boolean isDialogPackage(String pkg) {
        if (pkg == null) return true;
        return pkg.equals("android")
                || pkg.equals("com.android.permissioncontroller")
                || pkg.equals("com.google.android.permissioncontroller")
                || pkg.equals("com.android.packageinstaller")
                || pkg.equals("com.google.android.packageinstaller")
                || pkg.equals("com.android.permissioncontroller")
                || pkg.equals("com.google.android.permissioncontroller")
                || pkg.equals("com.android.intentresolver")
                || pkg.equals("com.google.android.intentresolver")
                || pkg.equals("com.android.systemui");
    }

    private static Object interceptActivityLaunch(Object info, Constructor<?> resultCtor) {
        try {
            if (info == null) return null;
            Class<?> cls = info.getClass();
            Intent intent = (Intent) cls.getMethod("getIntent").invoke(info);
            ActivityInfo ai = (ActivityInfo) cls.getMethod("getActivityInfo").invoke(info);
            android.app.ActivityOptions opts = (android.app.ActivityOptions)
                    cls.getMethod("getCheckedOptions").invoke(info);
            int sourceDisplay = -1;
            try {
                sourceDisplay = (Integer) cls.getMethod("getSourceDisplayId").invoke(info);
            } catch (Throwable ignored) {}
            if (intent == null || ai == null) return null;
            String targetPkg = ai.packageName;
            if (targetPkg == null && ai.applicationInfo != null) targetPkg = ai.applicationInfo.packageName;
            if ("com.droidlayer.files".equals(targetPkg)) {
                // The file picker is an invisible bridge to the native Linux
                // XDG dialog. Keep it off the visible task displays so it
                // never creates or replaces an app window.
                Intent newIntent = new Intent(intent);
                android.app.ActivityOptions newOpts = android.app.ActivityOptions.makeBasic();
                newOpts.setLaunchDisplayId(PRIMARY_DISPLAY_ID);
                return resultCtor.newInstance(newIntent, newOpts, false);
            }
            if (isDialogPackage(targetPkg)) return null;
            if (opts != null) {
                try {
                    int launchDisplay = opts.getLaunchDisplayId();
                    if (launchDisplay > PRIMARY_DISPLAY_ID) return null;
                } catch (Throwable ignored) {}
            }
            if (sourceDisplay <= PRIMARY_DISPLAY_ID) return null;
            WindowState source;
            synchronized (LOCK) {
                source = WINDOWS.get(sourceDisplay);
                if (source == null) return null;
                if (targetPkg == null || targetPkg.equals(source.packageName)) return null;
            }
            WindowState target = takeSpare(targetPkg, null);
            if (target == null) return null;
            Intent newIntent = new Intent(intent);
            newIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK);
            android.app.ActivityOptions newOpts = android.app.ActivityOptions.makeBasic();
            newOpts.setLaunchDisplayId(target.displayId);
            Log.i(TAG, "intercept cross-app " + source.packageName + " -> " + targetPkg
                    + " display " + target.displayId);
            // Emit window now so the host presenter is ready before first frame.
            emitWindow("WINDOW", target);
            return resultCtor.newInstance(newIntent, newOpts, false);
        } catch (Throwable t) {
            Log.w(TAG, "intercept error: " + t, t);
            return null;
        }
    }

    private static int getTaskDisplayId(Object task) {
        try {
            Field f = task.getClass().getField("displayId");
            return f.getInt(task);
        } catch (Throwable ignored) {}
        try {
            Method m = task.getClass().getMethod("getDisplayId");
            return ((Integer) m.invoke(task)).intValue();
        } catch (Throwable ignored) {}
        try {
            Class<?> c = task.getClass();
            while (c != null) {
                try {
                    Field f = c.getDeclaredField("displayId");
                    f.setAccessible(true);
                    return f.getInt(task);
                } catch (NoSuchFieldException e) {
                    c = c.getSuperclass();
                }
            }
        } catch (Throwable ignored) {}
        return -1;
    }

    private static List<?> queryTasks() {
        if (sAtmService == null) resolveAtm();
        if (sAtmService == null) return null;
        try {
            Class<?> iface = Class.forName("android.app.IActivityTaskManager");
            if (sGetTasksMethod == null || sGetTasksMethod.getParameterCount() != 4) {
                Method four = null;
                Method one = null;
                for (Method m : iface.getMethods()) {
                    if (!m.getName().equals("getTasks")) continue;
                    Class<?>[] p = m.getParameterTypes();
                    if (p.length == 4 && p[0] == int.class && p[1] == boolean.class
                            && p[2] == boolean.class && p[3] == int.class) {
                        four = m;
                    } else if (p.length == 1 && p[0] == int.class) {
                        one = m;
                    }
                }
                sGetTasksMethod = four != null ? four : one;
            }
            if (sGetTasksMethod == null) return null;
            Object r;
            if (sGetTasksMethod.getParameterCount() == 4) {
                r = sGetTasksMethod.invoke(sAtmService, 100, false, false, -1);
            } else {
                r = sGetTasksMethod.invoke(sAtmService, 100);
            }
            if (r instanceof List) return (List<?>) r;
        } catch (IllegalAccessException e) {
            try {
                if (sGetTasksMethod == null) return null;
                sGetTasksMethod.setAccessible(true);
                Object r = sGetTasksMethod.getParameterCount() == 4
                        ? sGetTasksMethod.invoke(sAtmService, 100, false, false, -1)
                        : sGetTasksMethod.invoke(sAtmService, 100);
                if (r instanceof List) return (List<?>) r;
            } catch (Throwable ignored) {}
        } catch (Throwable ignored) {}
        return null;
    }

    private static String getTaskTopPackage(Object task) {
        try {
            Field f = task.getClass().getField("topActivity");
            ComponentName top = (ComponentName) f.get(task);
            if (top != null) return top.getPackageName();
        } catch (Throwable ignored) {}
        return null;
    }

    private static int getTaskInt(Object task, String name, int fallback) {
        try {
            return task.getClass().getField(name).getInt(task);
        } catch (Throwable ignored) {}
        return fallback;
    }

    private static void pollTasks() {
        List<?> tasks = queryTasks();
        if (tasks == null) return;
        Map<Integer, Object> selected = new HashMap<Integer, Object>();
        long now = System.currentTimeMillis();
        // getTasks returns tasks topmost first. A permission or confirmation
        // dialog may be its own task on the same display; keep it on top
        // visually but preserve the owning app task's identity and history.
        for (int i = 0; i < tasks.size(); i++) {
            Object task = tasks.get(i);
            if (task == null) continue;
            int did = getTaskDisplayId(task);
            if (did <= PRIMARY_DISPLAY_ID) continue;
            boolean known;
            synchronized (LOCK) { known = WINDOWS.containsKey(did); }
            if (!known) continue;
            Object current = selected.get(did);
            if (current == null) {
                selected.put(did, task);
                continue;
            }
            if (isDialogPackage(getTaskTopPackage(current))
                    && !isDialogPackage(getTaskTopPackage(task))) {
                selected.put(did, task);
            }
        }
        Map<Integer, Boolean> seenDisplays = new HashMap<Integer, Boolean>();
        for (Map.Entry<Integer, Object> entry : selected.entrySet()) {
            int did = entry.getKey().intValue();
            Object task = entry.getValue();
            WindowState st;
            synchronized (LOCK) { st = WINDOWS.get(did); }
            if (st == null) continue;
            seenDisplays.put(did, Boolean.TRUE);
            int taskId = getTaskInt(task, "taskId", 0);
            ComponentName top = null;
            try {
                top = (ComponentName) task.getClass().getField("topActivity").get(task);
            } catch (Throwable ignored) {}
            int numActivities = getTaskInt(task, "numActivities", 1);
            String topPkg = top != null ? top.getPackageName() : st.packageName;
            boolean dialog = isDialogPackage(topPkg);
            boolean changed = false;
            if (taskId != 0 && taskId != st.taskId) { st.taskId = taskId; changed = true; }
            if (!st.seenTask) { st.seenTask = true; changed = true; }
            st.lastSeenAt = now;
            // A topmost dialog can always be dismissed with Back. For a regular
            // app task, only enable Back when there is a real activity beneath
            // the top one; otherwise Android would finish the root activity and
            // drop the display into an empty launcher/no-app state.
            boolean newBack = dialog || numActivities > 1;
            if (newBack != st.back) { st.back = newBack; changed = true; }
            if (changed || st.lastReportedTask != st.taskId
                    || st.lastReportedBack != (st.back ? 1 : 0)) {
                st.lastReportedTask = st.taskId;
                st.lastReportedBack = st.back ? 1 : 0;
                if (changed && st.taskId != 0) emitWindow("UPDATE", st);
            }
        }
        // Prune windows whose task disappeared after having been seen, or
        // assigned but never produced a task within a generous launch timeout.
        List<WindowState> dead = new ArrayList<WindowState>();
        synchronized (LOCK) {
            for (WindowState st : WINDOWS.values()) {
                if (st.seenTask && !seenDisplays.containsKey(st.displayId)
                        && st.lastSeenAt > 0 && now - st.lastSeenAt > 1200) {
                    dead.add(st);
                } else if (!st.seenTask && !seenDisplays.containsKey(st.displayId)
                        && now - st.assignedAt > 12000) {
                    dead.add(st);
                }
            }
        }
        for (WindowState st : dead) {
            emit("REMOVED\t" + st.displayId);
            closeWindowInternal(st);
        }
    }

    private static void parseCfg(File file, WindowState st) {
        try {
            if (!file.isFile()) return;
            byte[] data = java.nio.file.Files.readAllBytes(file.toPath());
            String text = new String(data, StandardCharsets.UTF_8);
            int w = 0, h = 0, dpi = st.dpi, seq = -1;
            for (String line : text.split("\n")) {
                int eq = line.indexOf('=');
                if (eq <= 0) continue;
                String k = line.substring(0, eq).trim();
                String v = line.substring(eq + 1).trim();
                if (k.equals("width")) w = Integer.parseInt(v);
                else if (k.equals("height")) h = Integer.parseInt(v);
                else if (k.equals("dpi")) dpi = Integer.parseInt(v);
                else if (k.equals("seq")) seq = Integer.parseInt(v);
            }
            if (w <= 0 || h <= 0 || w > 16384 || h > 16384) return;
            if (seq == st.lastCfgSeq) return;
            st.lastCfgSeq = seq;
            if (w == st.width && h == st.height && dpi == st.dpi) return;
            ImageReader old = st.reader;
            HandlerThread oldThread = st.sinkThread;
            ImageReader fresh = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, READER_MAX_IMAGES);
            startSinkThread(st);
            fresh.setOnImageAvailableListener(new SinkListener(st.sink, st.displayId), st.sinkHandler);
            st.display.resize(w, h, dpi);
            st.display.setSurface(fresh.getSurface());
            st.reader = fresh;
            st.width = w;
            st.height = h;
            st.dpi = dpi;
            final ImageReader toClose = old;
            final HandlerThread toQuit = oldThread;
            sHandler.postDelayed(new Runnable() {
                @Override public void run() {
                    try { toClose.close(); } catch (Throwable ignored) {}
                    if (toQuit != null) { try { toQuit.quitSafely(); } catch (Throwable ignored) {} }
                }
            }, 1000);
            Log.i(TAG, "resized display " + st.displayId + " to " + w + "x" + h + " dpi=" + dpi);
        } catch (Throwable t) {
            Log.w(TAG, "parse cfg: " + t);
        }
    }

    private static void maintenance() {
        try {
            if (System.currentTimeMillis() - sLastAppSync > 2000) {
                emitInstalledApps();
            }
            if (!sInterceptorInstalled && System.currentTimeMillis() - sLastInterceptorAttempt > 500) {
                sLastInterceptorAttempt = System.currentTimeMillis();
                try {
                    installInterceptor();
                    sInterceptorInstalled = true;
                    Log.i(TAG, "activity interceptor installed");
                } catch (Throwable ignored) {}
            }
            // Replenish spares only after the first app window exists so boot
            // and idle system_server do not allocate virtual displays.
            boolean haveWindows;
            synchronized (LOCK) { haveWindows = !WINDOWS.isEmpty(); }
            if (haveWindows) replenishSpares();
            pollTasks();
            List<WindowState> all = new ArrayList<WindowState>();
            synchronized (LOCK) { all.addAll(WINDOWS.values()); }
            for (WindowState st : all) {
                parseCfg(new File(WM_DIR + "/display-" + st.displayId + ".cfg"), st);
            }
        } catch (Throwable t) {
            Log.w(TAG, "maintenance: " + t);
        }
        if (sHandler != null) {
            sHandler.postDelayed(new Runnable() {
                @Override public void run() { maintenance(); }
            }, 100);
        }
    }

    private static void closeWindow(int displayId) {
        WindowState st;
        synchronized (LOCK) { st = WINDOWS.get(displayId); }
        if (st == null) return;
        if (st.taskId != 0 && sAtmService != null && sRemoveTaskMethod != null) {
            try { sRemoveTaskMethod.invoke(sAtmService, st.taskId); } catch (Throwable ignored) {}
        }
        emit("REMOVED\t" + displayId);
        closeWindowInternal(st);
    }

    private static void closeWindowInternal(WindowState st) {
        if (st == null) return;
        synchronized (LOCK) {
            WINDOWS.remove(st.displayId);
            SPARES.remove(st);
        }
        try { if (st.reader != null) st.reader.close(); } catch (Throwable ignored) {}
        if (st.sinkThread != null) { try { st.sinkThread.quitSafely(); } catch (Throwable ignored) {}
        }
        try { if (st.display != null) st.display.release(); } catch (Throwable ignored) {}
        try { if (st.sink != 0) DroidLayerSink.destroy(st.sink); } catch (Throwable ignored) {}
        if (st.sinkPath != null) {
            try { new File(st.sinkPath).delete(); } catch (Throwable ignored) {}
        }
        try {
            new File(WM_DIR + "/display-" + st.displayId + ".cfg").delete();
        } catch (Throwable ignored) {}
    }
}
