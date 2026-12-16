package com.andlink.phase1;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.concurrent.atomic.AtomicInteger;

public class ArtTest {
    static String lastCallback = "(none)";

    static native int nativeAdd(int a, int b);
    static native String nativeCallBack(String input);
    static native String nativeStartThreadAndCallBack(String input);
    static native String nativeVmInfo();

    public static String onNativeCallback(String s) {
        lastCallback = s;
        return "java-cb:" + s;
    }

    public static void main(String[] args) {
        String mode = args.length > 0 ? args[0] : "all";
        System.out.println("[art] mode=" + mode);
        System.out.println("[art] java.vm.name=" + System.getProperty("java.vm.name"));
        System.out.println("[art] java.vm.version=" + System.getProperty("java.vm.version"));
        System.out.println("[art] java.version=" + System.getProperty("java.version"));
        System.out.println("[art] os.arch=" + System.getProperty("os.arch"));
        System.out.println("[art] runtime.maxMemory=" + Runtime.getRuntime().maxMemory());
        int bootMaps = 0;
        String firstBootMap = "";
        int totalMaps = 0;
        try {
            java.io.BufferedReader br = new java.io.BufferedReader(new java.io.FileReader("/proc/self/maps"));
            String line;
            while ((line = br.readLine()) != null) {
                totalMaps++;
                if (line.contains("/system/framework/boot") || line.contains("/apex/com.android.art/javalib/")) {
                    if (line.contains(".art") || line.contains(".oat") || line.contains(".vdex")) {
                        bootMaps++;
                        if (firstBootMap.isEmpty()) firstBootMap = line.trim();
                    }
                }
            }
            br.close();
        } catch (Exception e) {
            System.out.println("[art] mapsError=" + e);
        }
        System.out.println("[art] totalMaps=" + totalMaps + " bootImageMaps=" + bootMaps);
        System.out.println("[art] firstBootMap=" + firstBootMap);
        boolean bootImageMapped = bootMaps > 0;
        System.out.println("[art] bootImage=" + (bootImageMapped ? "PASS" : "FAIL(imageless)"));
        boolean ok = true;

        // Core libraries + boot image classes.
        ArrayList<String> list = new ArrayList<>();
        HashMap<String, Integer> map = new HashMap<>();
        for (int i = 0; i < 1000; i++) {
            String s = "item-" + i;
            list.add(s);
            map.put(s, i * i);
        }
        boolean libsOk = list.size() == 1000 && map.get("item-999") == 999 * 999
                && String.join(",", new String[]{"a", "b"}).equals("a,b")
                && "Hello".toLowerCase().equals("hello")
                && String.format("%04d", 37).equals("0037");
        System.out.println("[art] corelibs=" + (libsOk ? "PASS" : "FAIL"));
        ok &= libsOk;

        // JNI.
        System.load(System.getProperty("andlink.jni", "/data/local/tmp/art/libartjni.so"));
        int add = nativeAdd(19, 23);
        String cb = nativeCallBack("ping");
        String th = nativeStartThreadAndCallBack("thread");
        String vm = nativeVmInfo();
        boolean jniOk = add == 42 && "java-cb:ping".equals(cb) && "java-cb:thread".equals(th) && th.equals("java-cb:thread");
        System.out.println("[art] jni add=" + add + " callback=" + cb + " threadCallback=" + th + " last=" + lastCallback);
        System.out.println("[art] jni vmInfo=" + vm);
        System.out.println("[art] jni=" + (jniOk ? "PASS" : "FAIL"));
        ok &= jniOk;

        // Java threads and synchronization.
        AtomicInteger counter = new AtomicInteger();
        final Object lock = new Object();
        final int[] syncCount = {0};
        Thread[] threads = new Thread[8];
        for (int t = 0; t < threads.length; t++) {
            final int tid = t;
            threads[t] = new Thread(() -> {
                for (int i = 0; i < 20000; i++) {
                    counter.incrementAndGet();
                    synchronized (lock) { syncCount[0]++; }
                }
            }, "worker-" + tid);
            threads[t].start();
        }
        for (Thread t : threads) {
            try { t.join(); } catch (InterruptedException e) { ok = false; }
        }
        boolean threadsOk = counter.get() == 160000 && syncCount[0] == 160000;
        System.out.println("[art] threads counter=" + counter.get() + " sync=" + syncCount[0] + " -> " + (threadsOk ? "PASS" : "FAIL"));
        ok &= threadsOk;

        // GC and heap stress: allocate ~48 MiB in churn, verify weak refs are cleared.
        Runtime rt = Runtime.getRuntime();
        long beforeTotal = rt.totalMemory();
        Object weakTarget = new byte[1024 * 1024];
        WeakReference<Object> weak = new WeakReference<>(weakTarget);
        weakTarget = null;
        long sink = 0;
        for (int round = 0; round < 48; round++) {
            byte[] b = new byte[1024 * 1024];
            b[0] = (byte) round;
            b[b.length - 1] = (byte) (round + 1);
            sink += b[0];
            if (round % 8 == 0) { byte[][] extra = new byte[8][]; for (int k = 0; k < 8; k++) extra[k] = new byte[128 * 1024]; sink += extra[7][0]; }
        }
        for (int i = 0; i < 3; i++) { System.gc(); try { Thread.sleep(50); } catch (InterruptedException e) {} }
        long afterTotal = rt.totalMemory();
        boolean weakCleared = weak.get() == null;
        boolean gcOk = weakCleared && afterTotal > 0 && sink < 1_000_000;
        System.out.println("[art] gc totalBefore=" + beforeTotal + " totalAfter=" + afterTotal
                + " free=" + rt.freeMemory() + " weakCleared=" + weakCleared + " sink=" + sink);
        System.out.println("[art] gc=" + (gcOk ? "PASS" : "FAIL"));
        ok &= gcOk;

        // Exception handling.
        String exMsg = "none";
        try { throw new IllegalStateException("phase1-check"); }
        catch (IllegalStateException e) { exMsg = e.getMessage(); }
        boolean exOk = "phase1-check".equals(exMsg);
        System.out.println("[art] exceptions=" + (exOk ? "PASS" : "FAIL") + " msg=" + exMsg);
        ok &= exOk;

        System.out.println("[art] OVERALL=" + (ok ? "PASS" : "FAIL"));
        if (!ok) System.exit(1);
    }
}
