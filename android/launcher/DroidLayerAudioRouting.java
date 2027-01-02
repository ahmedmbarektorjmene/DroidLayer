package droidlayer.dev;

import android.app.ActivityManager;
import android.app.ActivityManager.RunningAppProcessInfo;
import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.media.AudioFormat;
import android.util.Log;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Registers a pair of persistent AudioPolicy loopback dynamic mixes per running
 * third-party application: a player mix (application audio -> host PipeWire
 * output) and an injector mix (host PipeWire microphone -> application audio
 * capture). The mix addresses carry the owning UID and the application label,
 * e.g. "u7u8.F-Droid" for playback and "r7u8.F-Droid" for capture, so the
 * DroidLayer HAL can publish individually controllable host PipeWire streams
 * named with only the application label. Mixes are removed when the app
 * process exits, which closes the HAL streams and destroys the PipeWire nodes.
 */
public final class DroidLayerAudioRouting {
    private static final String TAG = "DroidLayerAudio";
    private static final int RULE_MATCH_UID = 0x1 << 2;
    private static final int ROUTE_FLAG_LOOP_BACK = 0x1 << 1;
    private static final int MIX_TYPE_PLAYERS = 0;
    private static final int MIX_TYPE_RECORDERS = 1;
    private static final int DEVICE_OUT_REMOTE_SUBMIX = 0x8000;
    private static final int DEVICE_IN_REMOTE_SUBMIX = 0x80000100;
    private static final int MAX_APPS = 32;
    private static final int MAX_ADDRESS_LEN = 31;
    private static final long RETRY_MS = 1500;
    private static final long SCAN_MS = 400;

    private static volatile boolean sStarted;

    private static final class MixSpec {
        final String key;
        final int kind;
        final int uid;
        final String address;
        final String pkg;
        final String label;

        MixSpec(String key, int kind, int uid, String address,
                String pkg, String label) {
            this.key = key;
            this.kind = kind;
            this.uid = uid;
            this.address = address;
            this.pkg = pkg;
            this.label = label;
        }
    }

    private static final class Registration {
        Object mix;
        String address;
    }

    private static final class Desired {
        final int uid;
        final String pkg;
        final String label;
        final int importance;

        Desired(int uid, String pkg, String label, int importance) {
            this.uid = uid;
            this.pkg = pkg;
            this.label = label;
            this.importance = importance;
        }
    }

    private DroidLayerAudioRouting() {}

    public static void start() {
        if (sStarted) return;
        sStarted = true;
        Thread thread = new Thread(new Runnable() {
            @Override public void run() {
                while (true) {
                    try {
                        runLoop();
                        return;
                    } catch (Throwable t) {
                        Log.e(TAG, "audio routing failed: " + t, t);
                        try {
                            Thread.sleep(5000);
                        } catch (InterruptedException ie) {
                            return;
                        }
                    }
                }
            }
        }, "DroidLayerAudio");
        thread.setDaemon(true);
        thread.start();
    }

    private static void runLoop() throws Exception {
        Class<?> props = Class.forName("android.os.SystemProperties");
        Method getProp = props.getMethod("get", String.class, String.class);
        while (!"1".equals(getProp.invoke(null, "sys.boot_completed", "0"))) {
            Thread.sleep(100);
        }
        Class<?> activityThreadClass = Class.forName("android.app.ActivityThread");
        Context context = null;
        while (context == null) {
            try {
                Object activityThread = activityThreadClass.getMethod("currentActivityThread").invoke(null);
                if (activityThread != null) {
                    context = (Context) activityThreadClass.getMethod("getSystemContext").invoke(activityThread);
                }
            } catch (Throwable t) {
                Log.w(TAG, "waiting for system context: " + t);
            }
            if (context == null) Thread.sleep(200);
        }
        ActivityManager am = (ActivityManager) context.getSystemService(Context.ACTIVITY_SERVICE);
        PackageManager pm = context.getPackageManager();
        if (am == null || pm == null) {
            Log.e(TAG, "ActivityManager or PackageManager unavailable");
            return;
        }

        Class<?> amrClass = Class.forName("android.media.audiopolicy.AudioMixingRule");
        Class<?> amrBuilderClass = Class.forName("android.media.audiopolicy.AudioMixingRule$Builder");
        Class<?> mixClass = Class.forName("android.media.audiopolicy.AudioMix");
        Class<?> mixBuilderClass = Class.forName("android.media.audiopolicy.AudioMix$Builder");
        Constructor<?> amrBuilderCtor = amrBuilderClass.getDeclaredConstructor();
        amrBuilderCtor.setAccessible(true);
        Method addMixRule = amrBuilderClass.getMethod("addMixRule", int.class, Object.class);
        addMixRule.setAccessible(true);
        Method amrBuild = amrBuilderClass.getMethod("build");
        amrBuild.setAccessible(true);
        Constructor<?> amrCtor = null;
        for (Constructor<?> candidate : amrClass.getDeclaredConstructors()) {
            Class<?>[] params = candidate.getParameterTypes();
            if (params.length >= 4 &&
                    params[0] == int.class &&
                    params[1] == Collection.class &&
                    params[2] == boolean.class &&
                    params[3] == boolean.class) {
                boolean restBool = true;
                for (int i = 4; i < params.length; i++) {
                    if (params[i] != boolean.class) restBool = false;
                }
                if (restBool && (amrCtor == null ||
                        candidate.getParameterCount() < amrCtor.getParameterCount())) {
                    amrCtor = candidate;
                }
            }
        }
        if (amrCtor == null) {
            throw new NoSuchMethodException("AudioMixingRule hidden constructor not found");
        }
        amrCtor.setAccessible(true);
        Class<?> criterionClass = Class.forName(
                "android.media.audiopolicy.AudioMixingRule$AudioMixMatchCriterion");
        Constructor<?> criterionCtor = criterionClass.getConstructor(Integer.class, int.class);
        criterionCtor.setAccessible(true);
        Constructor<?> mixBuilderCtor = mixBuilderClass.getDeclaredConstructor(amrClass);
        mixBuilderCtor.setAccessible(true);
        Method setFormat = mixBuilderClass.getMethod("setFormat", AudioFormat.class);
        setFormat.setAccessible(true);
        Method setRouteFlags = mixBuilderClass.getMethod("setRouteFlags", int.class);
        setRouteFlags.setAccessible(true);
        Method setDevice = mixBuilderClass.getDeclaredMethod(
                "setDevice", int.class, String.class);
        setDevice.setAccessible(true);
        Method setPersistent = mixBuilderClass.getMethod("setPersistent", boolean.class);
        setPersistent.setAccessible(true);
        Method mixBuild = mixBuilderClass.getMethod("build");
        mixBuild.setAccessible(true);

        Class<?> audioSystemClass = Class.forName("android.media.AudioSystem");
        Method registerPolicyMixes = audioSystemClass.getDeclaredMethod(
                "registerPolicyMixes", ArrayList.class, boolean.class);
        registerPolicyMixes.setAccessible(true);

        AudioFormat format = new AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(48000)
                .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                .build();

        final Map<String, Registration> registered = new LinkedHashMap<String, Registration>();
        final Map<String, Long> retryAt = new HashMap<String, Long>();
        boolean loggedReady = false;
        while (true) {
            try {
                Map<String, MixSpec> desired = desiredMixes(am, pm);
                long now = System.currentTimeMillis();

                // Remove mixes for apps that exited or whose label/address changed.
                Iterator<Map.Entry<String, Registration>> it =
                        registered.entrySet().iterator();
                while (it.hasNext()) {
                    Map.Entry<String, Registration> entry = it.next();
                    String key = entry.getKey();
                    Registration reg = entry.getValue();
                    MixSpec want = desired.get(key);
                    if (want != null && want.address.equals(reg.address)) continue;
                    Long until = retryAt.get(key);
                    if (until != null && now < until) continue;
                    int res;
                    try {
                        res = unregister(registerPolicyMixes, mixClass, reg.mix);
                    } catch (Throwable t) {
                        res = -1;
                        Log.w(TAG, "unregister " + key + " failed: " + t);
                    }
                    if (res == 0) {
                        it.remove();
                        retryAt.remove(key);
                        Log.i(TAG, "unregistered audio mix " + key
                                + " address=" + reg.address);
                    } else {
                        retryAt.put(key, now + RETRY_MS);
                    }
                }

                // Register missing mixes.
                for (MixSpec want : desired.values()) {
                    Registration reg = registered.get(want.key);
                    if (reg != null) {
                        // Either current, or a stale address is still being removed.
                        continue;
                    }
                    Long until = retryAt.get(want.key);
                    if (until != null && now < until) continue;
                    Object mix;
                    try {
                        if (want.kind == 0) {
                            mix = buildOutputMix(amrBuilderCtor, addMixRule, amrBuild,
                                    mixBuilderCtor, setFormat, setRouteFlags, setDevice,
                                    setPersistent, mixBuild, format, want.uid, want.address);
                        } else {
                            mix = buildInputMix(amrCtor, criterionCtor, mixBuilderCtor,
                                    setFormat, setRouteFlags, setDevice, setPersistent,
                                    mixBuild, format, want.uid, want.address);
                        }
                    } catch (Throwable t) {
                        Log.w(TAG, "build " + want.key + " failed: " + t);
                        retryAt.put(want.key, now + RETRY_MS);
                        continue;
                    }
                    int res;
                    try {
                        res = register(registerPolicyMixes, mixClass, mix);
                    } catch (Throwable t) {
                        res = -1;
                        Log.w(TAG, "register " + want.key + " failed: " + t);
                    }
                    if (res == 0) {
                        Registration nr = new Registration();
                        nr.mix = mix;
                        nr.address = want.address;
                        registered.put(want.key, nr);
                        retryAt.remove(want.key);
                        if (!loggedReady) {
                            loggedReady = true;
                            Log.i(TAG, "audio policy mixing ready");
                        }
                        Log.i(TAG, "registered " + (want.kind == 0 ? "output" : "input")
                                + " audio mix uid=" + want.uid + " address="
                                + want.address + " label=" + want.label
                                + " pkg=" + want.pkg);
                    } else {
                        retryAt.put(want.key, now + RETRY_MS);
                    }
                }
            } catch (Throwable t) {
                Log.w(TAG, "audio mix scan error: " + t);
            }
            Thread.sleep(SCAN_MS);
        }
    }

    private static Object buildOutputMix(Constructor<?> amrBuilderCtor, Method addMixRule,
            Method amrBuild, Constructor<?> mixBuilderCtor, Method setFormat,
            Method setRouteFlags, Method setDevice, Method setPersistent,
            Method mixBuild, AudioFormat format, int uid, String address) throws Exception {
        Object ruleBuilder = amrBuilderCtor.newInstance();
        addMixRule.invoke(ruleBuilder, RULE_MATCH_UID, Integer.valueOf(uid));
        Object rule = amrBuild.invoke(ruleBuilder);
        Object mixBuilder = mixBuilderCtor.newInstance(rule);
        setFormat.invoke(mixBuilder, format);
        setRouteFlags.invoke(mixBuilder, ROUTE_FLAG_LOOP_BACK);
        setDevice.invoke(mixBuilder, DEVICE_OUT_REMOTE_SUBMIX, address);
        // Persistent loopback mixes connect both remote submix ports at
        // registration so players route into the mix without a capture client.
        setPersistent.invoke(mixBuilder, Boolean.TRUE);
        return mixBuild.invoke(mixBuilder);
    }

    private static Object buildInputMix(Constructor<?> amrCtor, Constructor<?> criterionCtor,
            Constructor<?> mixBuilderCtor, Method setFormat, Method setRouteFlags,
            Method setDevice, Method setPersistent, Method mixBuild,
            AudioFormat format, int uid, String address) throws Exception {
        // The public AudioMixingRule builder forbids combining a UID rule with
        // MIX_TYPE_RECORDERS. The hidden constructor accepts the parsed criteria
        // directly; Android's AudioPolicyMixCollection matches both UID and
        // capture preset dimensions, so the UID-only rule matches every source
        // recorded by this application and only this application.
        Object criterion = criterionCtor.newInstance(Integer.valueOf(uid),
                Integer.valueOf(RULE_MATCH_UID));
        ArrayList<Object> criteria = new ArrayList<Object>();
        criteria.add(criterion);
        Object[] ctorArgs;
        if (amrCtor.getParameterCount() >= 5) {
            ctorArgs = new Object[] { Integer.valueOf(MIX_TYPE_RECORDERS), criteria,
                    Boolean.FALSE, Boolean.FALSE, Boolean.FALSE };
        } else {
            ctorArgs = new Object[] { Integer.valueOf(MIX_TYPE_RECORDERS), criteria,
                    Boolean.FALSE, Boolean.FALSE };
        }
        Object rule = amrCtor.newInstance(ctorArgs);
        Object mixBuilder = mixBuilderCtor.newInstance(rule);
        setFormat.invoke(mixBuilder, format);
        setRouteFlags.invoke(mixBuilder, ROUTE_FLAG_LOOP_BACK);
        setDevice.invoke(mixBuilder, DEVICE_IN_REMOTE_SUBMIX, address);
        setPersistent.invoke(mixBuilder, Boolean.TRUE);
        return mixBuild.invoke(mixBuilder);
    }

    private static int register(Method method, Class<?> mixClass, Object mix) throws Exception {
        ArrayList<Object> list = new ArrayList<Object>();
        list.add(mix);
        Object result = method.invoke(null, list, Boolean.TRUE);
        return result instanceof Number ? ((Number) result).intValue() : -1;
    }

    private static int unregister(Method method, Class<?> mixClass, Object mix) throws Exception {
        ArrayList<Object> list = new ArrayList<Object>();
        list.add(mix);
        Object result = method.invoke(null, list, Boolean.FALSE);
        return result instanceof Number ? ((Number) result).intValue() : -1;
    }

    private static Map<String, MixSpec> desiredMixes(ActivityManager am, PackageManager pm) {
        List<RunningAppProcessInfo> procs;
        try {
            procs = am.getRunningAppProcesses();
        } catch (Throwable t) {
            return Collections.emptyMap();
        }
        if (procs == null) return Collections.emptyMap();
        final Map<Integer, Desired> candidates = new HashMap<Integer, Desired>();
        for (RunningAppProcessInfo proc : procs) {
            if (proc == null) continue;
            int uid = proc.uid;
            if (uid < 10000) continue;
            String pkg = choosePackage(proc, pm);
            if (pkg == null || pkg.isEmpty()) continue;
            String label = resolveLabel(pm, pkg);
            Desired existing = candidates.get(uid);
            if (existing == null || proc.importance < existing.importance) {
                candidates.put(uid, new Desired(uid, pkg, label, proc.importance));
            }
        }
        List<Desired> ordered = new ArrayList<Desired>(candidates.values());
        Collections.sort(ordered, new Comparator<Desired>() {
            @Override public int compare(Desired a, Desired b) {
                if (a.importance != b.importance) return a.importance - b.importance;
                return Integer.compare(a.uid, b.uid);
            }
        });
        Map<String, MixSpec> out = new LinkedHashMap<String, MixSpec>();
        int apps = 0;
        for (Desired d : ordered) {
            if (apps >= MAX_APPS) break;
            String outAddress = buildAddress('u', d.uid, d.label);
            String inAddress = buildAddress('r', d.uid, d.label);
            if (outAddress == null || inAddress == null) continue;
            out.put("o:" + d.uid, new MixSpec("o:" + d.uid, 0, d.uid,
                    outAddress, d.pkg, d.label));
            out.put("i:" + d.uid, new MixSpec("i:" + d.uid, 1, d.uid,
                    inAddress, d.pkg, d.label));
            apps++;
        }
        return out;
    }

    private static String resolveLabel(PackageManager pm, String pkg) {
        try {
            ApplicationInfo info = pm.getApplicationInfo(pkg, 0);
            CharSequence cs = pm.getApplicationLabel(info);
            if (cs != null) {
                String label = sanitizeLabel(cs.toString());
                if (!label.isEmpty()) return label;
            }
        } catch (Throwable ignored) {}
        String label = sanitizeLabel(pkg);
        return label.isEmpty() ? pkg : label;
    }

    private static String sanitizeLabel(String raw) {
        if (raw == null) return "";
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            if (c == '\n' || c == '\r' || c == '\t' || c < 0x20) {
                sb.append(' ');
            } else {
                sb.append(c);
            }
        }
        return sb.toString().trim();
    }

    private static String truncateUtf8(String s, int maxBytes) {
        StringBuilder sb = new StringBuilder();
        int bytes = 0;
        for (int i = 0; i < s.length();) {
            int cp = s.codePointAt(i);
            int chars = Character.charCount(cp);
            int n;
            if (cp <= 0x7f) n = 1;
            else if (cp <= 0x7ff) n = 2;
            else if (cp <= 0xffff) n = 3;
            else n = 4;
            if (bytes + n > maxBytes) break;
            sb.appendCodePoint(cp);
            bytes += n;
            i += chars;
        }
        return sb.toString();
    }

    private static String buildAddress(char prefix, int uid, String label) {
        // Legacy audio_device_t addresses are limited to 31 UTF-8 bytes
        // (AUDIO_DEVICE_MAX_ADDRESS_LEN includes the terminator). Base36 uid
        // saves digits; the remaining bytes carry the application label.
        String head = prefix + Integer.toString(uid, 36) + ".";
        int room = MAX_ADDRESS_LEN - head.length();
        if (room < 1) return null;
        String tail = truncateUtf8(label, room);
        if (tail.isEmpty()) tail = "app";
        return head + tail;
    }

    private static String choosePackage(RunningAppProcessInfo proc, PackageManager pm) {
        String processName = proc.processName;
        String fallback = null;
        if (proc.pkgList != null) {
            for (String pkg : proc.pkgList) {
                if (pkg == null || pkg.isEmpty()) continue;
                if (fallback == null) fallback = pkg;
                if (processName != null &&
                        (processName.equals(pkg) || processName.startsWith(pkg + ":"))) {
                    return pkg;
                }
            }
        }
        if (fallback != null) return fallback;
        if (processName != null && processName.indexOf(':') > 0) {
            return processName.substring(0, processName.indexOf(':'));
        }
        try {
            String[] pkgs = pm.getPackagesForUid(proc.uid);
            if (pkgs != null && pkgs.length > 0) return pkgs[0];
        } catch (Throwable ignored) {}
        return processName;
    }
}
