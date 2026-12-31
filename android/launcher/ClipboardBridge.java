package droidlayer.dev;

import android.content.ClipData;
import android.content.ClipDescription;
import android.content.Context;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.net.Uri;
import android.os.Process;
import android.util.Base64;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Bridges Android's genuine ClipboardService to the host Wayland clipboard.
 *
 * ClipboardService remains the single Android clipboard implementation. The
 * bridge replaces its monitor hook with a Consumer<ClipData> that publishes
 * Android writes to the host broker, and applies host selection changes by
 * invoking ClipboardService's own internal setter so listeners, permissions
 * and URI grants stay in the framework. There is no separate Android store.
 */
public final class ClipboardBridge {
    private static final String TAG = "DroidLayerClipboard";
    private static final String WM_DIR = "/data/.droidlayer-wm";
    private static final String SOCKET = WM_DIR + "/clipboard.sock";
    private static final String PROVIDER_AUTHORITY = "com.droidlayer.clipboard";
    private static final String PROVIDER_PACKAGE = "com.droidlayer.files";
    private static final int MAX_BYTES = 64 * 1024 * 1024;

    private static volatile boolean sStarted;
    private static volatile boolean sApplyingHost;
    private static volatile Object sService;
    private static volatile Method sSetPrimaryClipInternal;
    private static volatile Context sContext;
    private static volatile int sProviderUid = -1;
    private static volatile String sCurrentAsset;
    private static final AtomicLong sGeneration = new AtomicLong();
    private static final LinkedBlockingQueue<LocalTask> LOCAL_QUEUE =
            new LinkedBlockingQueue<LocalTask>();
    private static final LinkedBlockingQueue<String> OUT_QUEUE =
            new LinkedBlockingQueue<String>();

    private ClipboardBridge() {}

    private static final class LocalTask {
        final long generation;
        final ClipData clip;

        LocalTask(long generation, ClipData clip) {
            this.generation = generation;
            this.clip = clip;
        }
    }

    public static void start() {
        if (sStarted) return;
        sStarted = true;
        Log.i(TAG, "starting clipboard bridge");
        final ClassLoader loader = Thread.currentThread().getContextClassLoader();
        Thread thread = new Thread(new Runnable() {
            @Override public void run() {
                try {
                    Log.i(TAG, "bridge thread started");
                    installBridge(loader == null
                            ? ClipboardBridge.class.getClassLoader() : loader);
                    startWorkers();
                    socketLoop();
                } catch (Throwable t) {
                    Log.e(TAG, "fatal: " + t, t);
                }
            }
        }, "DroidLayerClipboard");
        thread.setDaemon(true);
        thread.start();
    }

    private static void setInstanceField(Field field, Object target, Object value)
            throws Exception {
        field.setAccessible(true);
        try {
            field.set(target, value);
            return;
        } catch (Throwable t) {
            Log.i(TAG, "reflection field set failed, using Unsafe: " + t);
        }
        Class<?> unsafeClass = Class.forName("sun.misc.Unsafe");
        Field theUnsafe = unsafeClass.getDeclaredField("theUnsafe");
        theUnsafe.setAccessible(true);
        Object unsafe = theUnsafe.get(null);
        Method objectFieldOffset = unsafeClass.getMethod("objectFieldOffset", Field.class);
        long offset = ((Number) objectFieldOffset.invoke(unsafe, field)).longValue();
        Method putObject = unsafeClass.getMethod(
                "putObject", Object.class, long.class, Object.class);
        putObject.invoke(unsafe, target, Long.valueOf(offset), value);
    }

    private static void installBridge(ClassLoader loader) throws Exception {
        Class<?> localServices = Class.forName(
                "com.android.server.LocalServices", true, loader);
        Method getService = localServices.getMethod("getService", Class.class);
        Class<?> internalClass = Class.forName(
                "com.android.server.clipboard.ClipboardManagerInternal", true, loader);
        Object internal = null;
        int waits = 0;
        while (internal == null) {
            internal = getService.invoke(null, internalClass);
            if (internal == null) {
                if (waits % 50 == 0) {
                    Log.i(TAG, "waiting for ClipboardManagerInternal (" + waits + ")");
                }
                waits++;
                Thread.sleep(100);
            }
        }
        Class<?> serviceClass = Class.forName(
                "com.android.server.clipboard.ClipboardService", true, loader);
        Object service = null;
        for (Field field : internal.getClass().getDeclaredFields()) {
            if (field.getType() == serviceClass) {
                field.setAccessible(true);
                service = field.get(internal);
                break;
            }
        }
        if (service == null) {
            throw new IllegalStateException("ClipboardService instance not found");
        }
        Method setter = serviceClass.getMethod(
                "setPrimaryClipInternal", ClipData.class, int.class);
        sSetPrimaryClipInternal = setter;
        sService = service;
        Field monitorField = serviceClass.getDeclaredField("mClipboardMonitor");
        Class<?> consumerClass = Class.forName("java.util.function.Consumer");
        Object monitor = Proxy.newProxyInstance(loader, new Class<?>[] {consumerClass},
                new InvocationHandler() {
                    @Override public Object invoke(Object p, Method method, Object[] args) {
                        String name = method.getName();
                        if ("accept".equals(name) && args != null && args.length >= 1) {
                            onPrimaryClipChanged((ClipData) args[0]);
                            return null;
                        }
                        if ("toString".equals(name)) {
                            return "droidlayer.dev.ClipboardBridge$Monitor";
                        }
                        if ("hashCode".equals(name)) {
                            return System.identityHashCode(p);
                        }
                        if ("equals".equals(name)) {
                            return p == args[0];
                        }
                        return null;
                    }
                });
        setInstanceField(monitorField, service, monitor);
        Log.i(TAG, "installed ClipboardService monitor hook");
    }

    private static void onPrimaryClipChanged(ClipData clip) {
        if (sApplyingHost) return;
        long gen = sGeneration.incrementAndGet();
        ClipData copy = clip == null ? null : new ClipData(clip);
        LOCAL_QUEUE.offer(new LocalTask(gen, copy));
    }

    private static void startWorkers() {
        Thread local = new Thread(new Runnable() {
            @Override public void run() {
                localWorkerLoop();
            }
        }, "DroidLayerClipboard-local");
        local.setDaemon(true);
        local.start();
        Thread out = new Thread(new Runnable() {
            @Override public void run() {
                writerLoop();
            }
        }, "DroidLayerClipboard-writer");
        out.setDaemon(true);
        out.start();
    }

    private static Context systemContext() {
        Context ctx = sContext;
        if (ctx != null) return ctx;
        for (int i = 0; i < 100 && ctx == null; i++) {
            try {
                Class<?> activityThreadClass = Class.forName("android.app.ActivityThread");
                Object activityThread = activityThreadClass
                        .getMethod("currentActivityThread").invoke(null);
                if (activityThread != null) {
                    ctx = (Context) activityThreadClass
                            .getMethod("getSystemContext").invoke(activityThread);
                }
            } catch (Throwable ignored) {
            }
            if (ctx == null) {
                try { Thread.sleep(100); } catch (InterruptedException ignored) {}
            }
        }
        sContext = ctx;
        return ctx;
    }

    private static int providerUid() {
        int uid = sProviderUid;
        if (uid >= 0) return uid;
        Context ctx = systemContext();
        if (ctx == null) return Process.SYSTEM_UID;
        for (int i = 0; i < 100; i++) {
            try {
                uid = ctx.getPackageManager().getPackageUid(PROVIDER_PACKAGE, 0);
                if (uid >= 0) {
                    sProviderUid = uid;
                    return uid;
                }
            } catch (Throwable ignored) {
            }
            try { Thread.sleep(100); } catch (InterruptedException ignored) {}
        }
        return Process.SYSTEM_UID;
    }

    private static String mimeFromUri(Uri uri, ClipData clip) {
        if (clip != null && clip.getDescription() != null) {
            ClipDescription desc = clip.getDescription();
            for (int i = 0; i < desc.getMimeTypeCount(); i++) {
                String mime = desc.getMimeType(i);
                if (mime != null && mime.startsWith("image/")) return mime;
            }
        }
        Context ctx = systemContext();
        if (ctx != null) {
            try {
                String type = ctx.getContentResolver().getType(uri);
                if (type != null && !type.isEmpty()) return type;
            } catch (Throwable ignored) {
            }
        }
        String path = uri.getLastPathSegment();
        if (path != null) {
            String lower = path.toLowerCase();
            if (lower.endsWith(".png")) return "image/png";
            if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "image/jpeg";
            if (lower.endsWith(".webp")) return "image/webp";
            if (lower.endsWith(".gif")) return "image/gif";
        }
        return "image/png";
    }

    private static byte[] readUri(Uri uri) {
        Context ctx = systemContext();
        if (ctx == null) return null;
        InputStream in = null;
        try {
            in = ctx.getContentResolver().openInputStream(uri);
            if (in == null) return null;
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) >= 0) {
                out.write(buf, 0, n);
                if (out.size() > MAX_BYTES) return null;
            }
            return out.toByteArray();
        } catch (Throwable t) {
            Log.w(TAG, "unable to read clipboard URI " + uri + ": " + t);
            return null;
        } finally {
            if (in != null) {
                try { in.close(); } catch (Throwable ignored) {}
            }
        }
    }

    private static void localWorkerLoop() {
        while (true) {
            LocalTask task;
            try {
                task = LOCAL_QUEUE.take();
            } catch (InterruptedException e) {
                return;
            }
            if (task.generation != sGeneration.get()) continue;
            try {
                publishLocal(task);
            } catch (Throwable t) {
                Log.w(TAG, "publish failed: " + t);
            }
        }
    }

    private static void publishLocal(LocalTask task) throws Exception {
        ClipData clip = task.clip;
        Map<String, byte[]> data = new LinkedHashMap<String, byte[]>();
        List<String> mimes = new ArrayList<String>();
        if (clip != null && clip.getItemCount() > 0) {
            ClipData.Item item = clip.getItemAt(0);
            CharSequence text = item.getText();
            if (text != null) {
                data.put("text/plain", text.toString().getBytes(StandardCharsets.UTF_8));
                mimes.add("text/plain");
            }
            String html = item.getHtmlText();
            if (html != null && !html.isEmpty()) {
                data.put("text/html", html.getBytes(StandardCharsets.UTF_8));
                mimes.add("text/html");
            }
            Uri uri = item.getUri();
            if (uri != null) {
                String mime = mimeFromUri(uri, clip);
                if (mime != null && mime.startsWith("image/")) {
                    byte[] bytes = readUri(uri);
                    if (bytes != null && bytes.length > 0) {
                        data.put(mime, bytes);
                        if (!mimes.contains(mime)) mimes.add(mime);
                    }
                }
            }
        }
        JSONObject root = new JSONObject();
        root.put("op", "set_clipboard");
        JSONArray mimeArray = new JSONArray();
        JSONObject dataObject = new JSONObject();
        for (String mime : mimes) {
            mimeArray.put(mime);
            byte[] bytes = data.get(mime);
            if (bytes != null) {
                dataObject.put(mime, Base64.encodeToString(bytes, Base64.NO_WRAP));
            }
        }
        root.put("mimes", mimeArray);
        root.put("data", dataObject);
        OUT_QUEUE.offer(root.toString());
    }

    private static void writerLoop() {
        while (true) {
            String line;
            try {
                line = OUT_QUEUE.take();
            } catch (InterruptedException e) {
                return;
            }
            synchronized (ClipboardBridge.class) {
                LocalSocket socket = sSocket;
                if (socket == null) {
                    continue;
                }
                try {
                    OutputStream out = socket.getOutputStream();
                    out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                    out.flush();
                } catch (Throwable t) {
                    Log.w(TAG, "clipboard socket write failed: " + t);
                    closeSocketLocked();
                }
            }
        }
    }

    private static volatile LocalSocket sSocket;

    private static void closeSocketLocked() {
        LocalSocket socket = sSocket;
        sSocket = null;
        if (socket != null) {
            try { socket.close(); } catch (Throwable ignored) {}
        }
    }

    private static void socketLoop() {
        while (true) {
            LocalSocket socket = null;
            try {
                socket = new LocalSocket();
                socket.connect(new LocalSocketAddress(
                        SOCKET, LocalSocketAddress.Namespace.FILESYSTEM));
                synchronized (ClipboardBridge.class) {
                    sSocket = socket;
                }
                OutputStream out = socket.getOutputStream();
                JSONObject reg = new JSONObject();
                reg.put("op", "register");
                reg.put("role", "guest");
                out.write((reg.toString() + "\n").getBytes(StandardCharsets.UTF_8));
                out.flush();
                InputStream in = socket.getInputStream();
                long lastSeq = -1;
                ByteArrayOutputStream buf = new ByteArrayOutputStream();
                while (true) {
                    int c = in.read();
                    if (c < 0) break;
                    if (c == '\n') {
                        if (buf.size() > 0) {
                            String line = new String(buf.toByteArray(), StandardCharsets.UTF_8);
                            buf.reset();
                            try {
                                JSONObject event = new JSONObject(line);
                                if ("clipboard".equals(event.optString("event", ""))) {
                                    long seq = event.optLong("seq", 0);
                                    if (seq > lastSeq) {
                                        lastSeq = seq;
                                        applyHost(event);
                                    }
                                }
                            } catch (Throwable t) {
                                Log.w(TAG, "invalid clipboard event: " + t);
                            }
                        }
                    } else {
                        buf.write(c);
                        if (buf.size() > 128 * 1024 * 1024) break;
                    }
                }
            } catch (Throwable t) {
                Log.w(TAG, "clipboard socket unavailable: " + t);
            } finally {
                synchronized (ClipboardBridge.class) {
                    if (sSocket == socket) closeSocketLocked();
                    else if (socket != null) {
                        try { socket.close(); } catch (Throwable ignored) {}
                    }
                }
            }
            try { Thread.sleep(500); } catch (InterruptedException ignored) {}
        }
    }

    private static byte[] decodeField(JSONObject data, String mime) {
        if (data == null || !data.has(mime)) return null;
        String encoded = data.optString(mime, null);
        if (encoded == null) return null;
        try {
            return Base64.decode(encoded, Base64.DEFAULT);
        } catch (Throwable t) {
            return null;
        }
    }

    private static void applyHost(JSONObject event) {
        Object service = sService;
        Method setter = sSetPrimaryClipInternal;
        if (service == null || setter == null) return;
        JSONObject data = event.optJSONObject("data");
        byte[] textBytes = decodeField(data, "text/plain");
        byte[] htmlBytes = decodeField(data, "text/html");
        String imageMime = null;
        byte[] imageBytes = null;
        JSONArray mimes = event.optJSONArray("mimes");
        if (mimes != null) {
            for (int i = 0; i < mimes.length(); i++) {
                String mime = mimes.optString(i, "");
                if (mime.startsWith("image/")) {
                    byte[] bytes = decodeField(data, mime);
                    if (bytes != null && bytes.length > 0) {
                        imageMime = mime;
                        imageBytes = bytes;
                        break;
                    }
                }
            }
        }
        String text = textBytes == null ? null : new String(textBytes, StandardCharsets.UTF_8);
        String html = htmlBytes == null ? null : new String(htmlBytes, StandardCharsets.UTF_8);
        ClipData clip = null;
        int uid = Process.SYSTEM_UID;
        if (imageMime != null && imageBytes != null) {
            long seq = event.optLong("seq", 0);
            String name = "clipboard-asset-" + seq;
            File dir = new File(WM_DIR);
            if (!dir.exists()) dir.mkdirs();
            File asset = new File(dir, name);
            FileOutputStream out = null;
            try {
                out = new FileOutputStream(asset);
                out.write(imageBytes);
                out.flush();
            } catch (Throwable t) {
                Log.w(TAG, "unable to write clipboard asset: " + t);
                return;
            } finally {
                if (out != null) {
                    try { out.close(); } catch (Throwable ignored) {}
                }
            }
            asset.setReadable(true, false);
            String old = sCurrentAsset;
            sCurrentAsset = asset.getAbsolutePath();
            if (old != null && !old.equals(sCurrentAsset)) {
                try { new File(old).delete(); } catch (Throwable ignored) {}
            }
            Uri uri = Uri.parse("content://" + PROVIDER_AUTHORITY + "/asset/"
                    + seq + "/" + Uri.encode(imageMime));
            List<String> types = new ArrayList<String>();
            types.add(imageMime);
            if (text != null) types.add("text/plain");
            if (html != null) types.add("text/html");
            ClipDescription desc = new ClipDescription(
                    "host clipboard", types.toArray(new String[0]));
            ClipData.Item item = new ClipData.Item(text, html, null, uri);
            clip = new ClipData(desc, item);
            uid = providerUid();
        } else if (text != null && html != null) {
            clip = ClipData.newHtmlText("host clipboard", text, html);
        } else if (text != null) {
            clip = ClipData.newPlainText("host clipboard", text);
        } else if (html != null) {
            clip = ClipData.newHtmlText("host clipboard", "", html);
        }
        sGeneration.incrementAndGet();
        sApplyingHost = true;
        try {
            setter.invoke(service, clip, Integer.valueOf(uid));
        } catch (Throwable t) {
            Log.w(TAG, "applying host clipboard failed: " + t);
        } finally {
            sApplyingHost = false;
        }
    }
}
