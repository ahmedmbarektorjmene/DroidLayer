package com.example.gfxbench;

import android.animation.ValueAnimator;
import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.animation.LinearInterpolator;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;

public class MainActivity extends Activity {
    private static final String TAG = "GfxBench";
    private static final long TEST_MS = 3000L;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final Map<String, FrameAgg> frameAggs = new TreeMap<>();
    private final AtomicBoolean busy = new AtomicBoolean(false);
    private volatile String currentLabel = "startup";
    private volatile boolean firstFrameLogged;
    private long lastMetricNs;
    private long metricCount;
    private BenchView benchView;
    private GlBenchView glBench;
    private TextView status;
    private TextView relayoutView;
    private FrameLayout content;

    private static final class FrameAgg {
        final Stats total = new Stats();
        final Stats draw = new Stats();
        final Stats layout = new Stats();
        final Stats sync = new Stats();
        final Stats swap = new Stats();
        final Stats gpu = new Stats();
        final Stats callbackDt = new Stats();
        final AtomicLong drops = new AtomicLong();
    }

    private static String ms(long ns) {
        if (ns < 0) return "n/a";
        return String.format(Locale.US, "%.3f", ns / 1e6);
    }

    private void log(String msg) {
        Log.i(TAG, msg);
        ResultLog.write(msg);
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        ResultLog.init(this);
        log("ACTIVITY_ONCREATE elapsed_ms=" + SystemClock.uptimeMillis()
                + " densityDpi=" + getResources().getDisplayMetrics().densityDpi);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Color.rgb(8, 12, 20));

        LinearLayout buttons = new LinearLayout(this);
        buttons.setOrientation(LinearLayout.HORIZONTAL);
        String[] labels = {"Run All", "HWUI", "GL", "Anim", "Relayout"};
        Runnable[] actions = {
                () -> startBackground(this::runAllSequence),
                () -> startBackground(() -> runNamed("manual-hwui", () -> runHwui("manual-hwui", 200, TEST_MS))),
                () -> startBackground(() -> runNamed("manual-gl", () -> {
                    try {
                        runGl("manual-gl-fill", 0, 1, TEST_MS);
                        runGl("manual-gl-calls", 2, 200, TEST_MS);
                        runGl("manual-gl-batch", 1, 2000, TEST_MS);
                    } catch (Exception e) {
                        log("ERROR " + e);
                    }
                })),
                () -> startBackground(() -> runNamed("manual-anim", () -> runAnimator("manual-anim", TEST_MS))),
                () -> startBackground(() -> runNamed("manual-relayout", () -> runRelayout("manual-relayout", TEST_MS)))
        };
        for (int i = 0; i < labels.length; i++) {
            Button b = new Button(this);
            b.setText(labels[i]);
            final Runnable action = actions[i];
            b.setOnClickListener(v -> action.run());
            buttons.addView(b, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        }
        root.addView(buttons, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        status = new TextView(this);
        status.setTextColor(Color.WHITE);
        status.setTextSize(14f);
        status.setPadding(16, 8, 16, 8);
        status.setText("GfxBench starting...");
        root.addView(status, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        content = new FrameLayout(this);
        benchView = new BenchView(this);
        benchView.setVisibility(View.VISIBLE);
        content.addView(benchView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        glBench = new GlBenchView(this);
        glBench.setVisibility(View.GONE);
        content.addView(glBench, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        relayoutView = new TextView(this);
        relayoutView.setTextColor(Color.BLACK);
        relayoutView.setBackgroundColor(Color.rgb(240, 220, 120));
        relayoutView.setTextSize(20f);
        relayoutView.setGravity(Gravity.CENTER);
        relayoutView.setVisibility(View.GONE);
        FrameLayout.LayoutParams rlp = new FrameLayout.LayoutParams(240, 120, Gravity.CENTER);
        content.addView(relayoutView, rlp);

        root.addView(content, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        setContentView(root);

        Window window = getWindow();
        window.addOnFrameMetricsAvailableListener((w, metrics, dropCount) -> {
            String label = currentLabel;
            FrameAgg agg;
            synchronized (frameAggs) {
                agg = frameAggs.get(label);
                if (agg == null) {
                    agg = new FrameAgg();
                    frameAggs.put(label, agg);
                }
            }
            long total = metrics.getMetric(android.view.FrameMetrics.TOTAL_DURATION);
            long draw = metrics.getMetric(android.view.FrameMetrics.DRAW_DURATION);
            long layout = metrics.getMetric(android.view.FrameMetrics.LAYOUT_MEASURE_DURATION);
            long sync = metrics.getMetric(android.view.FrameMetrics.SYNC_DURATION);
            long swap = metrics.getMetric(android.view.FrameMetrics.SWAP_BUFFERS_DURATION);
            long gpu = metrics.getMetric(android.view.FrameMetrics.GPU_DURATION);
            long now = System.nanoTime();
            if (lastMetricNs != 0) agg.callbackDt.add(now - lastMetricNs);
            lastMetricNs = now;
            if (total >= 0) agg.total.add(total);
            if (draw >= 0) agg.draw.add(draw);
            if (layout >= 0) agg.layout.add(layout);
            if (sync >= 0) agg.sync.add(sync);
            if (swap >= 0) agg.swap.add(swap);
            if (gpu >= 0) agg.gpu.add(gpu);
            agg.drops.addAndGet(dropCount);
            if (!firstFrameLogged) {
                firstFrameLogged = true;
                log("FIRST_FRAME total_ms=" + ms(total) + " draw_ms=" + ms(draw)
                        + " layout_ms=" + ms(layout) + " sync_ms=" + ms(sync)
                        + " swap_ms=" + ms(swap) + " gpu_ms=" + ms(gpu)
                        + " drops=" + dropCount);
            }
            if (metricCount < 5 || metricCount % 30 == 0) {
                Log.i(TAG, String.format(Locale.US,
                        "FRAME test=%s kind=framemetrics i=%d total_ms=%s draw_ms=%s layout_ms=%s sync_ms=%s swap_ms=%s gpu_ms=%s drops=%d",
                        label, metricCount, ms(total), ms(draw), ms(layout), ms(sync),
                        ms(swap), ms(gpu), dropCount));
            }
            metricCount++;
        }, mainHandler);

        startBackground(this::runAllSequence);
    }

    private void startBackground(Runnable r) {
        Thread t = new Thread(r, "gfxbench-seq");
        t.setDaemon(true);
        t.start();
    }

    private interface ThrowingRunnable {
        void run() throws Exception;
    }

    private void runNamed(String name, ThrowingRunnable action) {
        if (!busy.compareAndSet(false, true)) {
            log("BUSY skip " + name);
            return;
        }
        try {
            action.run();
        } catch (Throwable t) {
            log("ERROR " + name + " " + t);
            Log.e(TAG, "RUN_FAIL " + name, t);
        } finally {
            busy.set(false);
        }
    }

    private void uiAndWait(Runnable r) throws Exception {
        CountDownLatch latch = new CountDownLatch(1);
        Throwable[] error = new Throwable[1];
        mainHandler.post(() -> {
            try {
                r.run();
            } catch (Throwable t) {
                error[0] = t;
            } finally {
                latch.countDown();
            }
        });
        if (!latch.await(10, TimeUnit.SECONDS)) {
            throw new RuntimeException("uiAndWait timeout");
        }
        if (error[0] != null) {
            throw new RuntimeException(error[0]);
        }
    }

    private void runAllSequence() {
        if (!busy.compareAndSet(false, true)) {
            log("BUSY skip auto sequence");
            return;
        }
        try {
            long deadline = System.nanoTime() + 8_000_000_000L;
            while (!firstFrameLogged && System.nanoTime() < deadline) {
                Thread.sleep(50);
            }
            log("SEQUENCE_START first_frame_logged=" + firstFrameLogged);

            runHwui("hwui-simple", 10, TEST_MS);
            runHwui("hwui-heavy", 400, TEST_MS);
            runAnimator("animator", TEST_MS);
            runRelayout("relayout", TEST_MS);
            runGl("gl-fill", 0, 1, TEST_MS);
            runGl("gl-calls", 2, 200, TEST_MS);
            runGl("gl-batch", 1, 2000, TEST_MS);

            Thread.sleep(300);
            dumpFrameMetrics();
            log("SEQUENCE_COMPLETE");
        } catch (Throwable t) {
            log("SEQUENCE_FAIL " + t);
            Log.e(TAG, "SEQUENCE_FAIL", t);
        } finally {
            busy.set(false);
        }
    }

    private void setTestUi(String label, int visibleView) throws Exception {
        uiAndWait(() -> {
            currentLabel = label;
            status.setText(label);
            benchView.setVisibility(visibleView == 0 ? View.VISIBLE : View.GONE);
            glBench.setVisibility(visibleView == 1 ? View.VISIBLE : View.GONE);
            relayoutView.setVisibility(visibleView == 2 ? View.VISIBLE : View.GONE);
        });
    }

    private void runHwui(String label, int primitives, long durationMs) throws Exception {
        log("TEST_START test=" + label + " kind=hwui primitives=" + primitives);
        setTestUi(label, 0);
        uiAndWait(() -> benchView.start(label, primitives, true));
        Thread.sleep(durationMs);
        long[] result = new long[3];
        String[] summary = new String[2];
        uiAndWait(() -> {
            benchView.stop();
            result[0] = benchView.frameIndex;
            summary[0] = benchView.draw.summary("ms");
            summary[1] = benchView.interval.summary("ms");
            benchView.setVisibility(View.GONE);
        });
        log("SUMMARY test=" + label + " kind=hwui primitives=" + primitives
                + " frames=" + result[0] + " draw=" + summary[0]
                + " interval=" + summary[1]);
    }

    private void runAnimator(String label, long durationMs) throws Exception {
        log("TEST_START test=" + label + " kind=animator");
        setTestUi(label, 0);
        final Stats animInterval = new Stats();
        final long[] last = new long[1];
        final ValueAnimator[] holder = new ValueAnimator[1];
        uiAndWait(() -> {
            benchView.start(label, 40, true);
            ValueAnimator anim = ValueAnimator.ofFloat(0f, 1f);
            anim.setDuration(durationMs);
            anim.setInterpolator(new LinearInterpolator());
            anim.addUpdateListener(a -> {
                long now = System.nanoTime();
                if (last[0] != 0) animInterval.add(now - last[0]);
                last[0] = now;
                float f = a.getAnimatedFraction();
                benchView.setTranslationY((float) Math.sin(f * 20f) * 40f);
                benchView.setRotation(f * 15f);
            });
            holder[0] = anim;
            anim.start();
        });
        Thread.sleep(durationMs + 200);
        String[] summary = new String[3];
        uiAndWait(() -> {
            if (holder[0] != null) holder[0].cancel();
            benchView.setTranslationY(0f);
            benchView.setRotation(0f);
            benchView.stop();
            summary[0] = animInterval.summary("ms");
            summary[1] = benchView.draw.summary("ms");
            summary[2] = benchView.interval.summary("ms");
            benchView.setVisibility(View.GONE);
        });
        log("SUMMARY test=" + label + " kind=animator updates=" + animInterval.count()
                + " anim_interval=" + summary[0] + " draw=" + summary[1]
                + " interval=" + summary[2]);
    }

    private void runRelayout(String label, long durationMs) throws Exception {
        log("TEST_START test=" + label + " kind=relayout");
        setTestUi(label, 2);
        final Stats interval = new Stats();
        final Stats setter = new Stats();
        final long[] last = new long[1];
        final CountDownLatch done = new CountDownLatch(1);
        mainHandler.post(() -> {
            final long start = System.nanoTime();
            final long end = start + durationMs * 1_000_000L;
            final int[] idx = new int[1];
            final Runnable[] step = new Runnable[1];
            step[0] = () -> {
                long t0 = System.nanoTime();
                if (last[0] != 0) interval.add(t0 - last[0]);
                last[0] = t0;
                long elapsed = t0 - start;
                int width = 180 + (int) (Math.abs(Math.sin(elapsed / 1.5e8)) * 360);
                ViewGroup.LayoutParams lp = relayoutView.getLayoutParams();
                lp.width = width;
                lp.height = 90 + (width / 2);
                relayoutView.setLayoutParams(lp);
                relayoutView.setText("relayout n=" + idx[0] + " w=" + width + " t=" + (elapsed / 1_000_000) + "ms");
                idx[0]++;
                setter.add(System.nanoTime() - t0);
                if (System.nanoTime() < end) {
                    mainHandler.postDelayed(step[0], 16);
                } else {
                    done.countDown();
                }
            };
            mainHandler.post(step[0]);
        });
        if (!done.await(durationMs + 10_000L, TimeUnit.MILLISECONDS)) {
            throw new RuntimeException("relayout timeout");
        }
        String[] summary = new String[2];
        uiAndWait(() -> {
            summary[0] = interval.summary("ms");
            summary[1] = setter.summary("ms");
            relayoutView.setVisibility(View.GONE);
        });
        log("SUMMARY test=" + label + " kind=relayout interval=" + summary[0]
                + " setter=" + summary[1]);
    }

    private void runGl(String label, int mode, int param, long durationMs) throws Exception {
        log("TEST_START test=" + label + " kind=gl mode=" + mode + " param=" + param);
        setTestUi(label, 1);
        glBench.startRun(label, mode, param);
        Thread.sleep(durationMs);
        glBench.stopRun();
        // Give the surface a moment to settle before switching tests.
        Thread.sleep(100);
    }

    private void dumpFrameMetrics() {
        synchronized (frameAggs) {
            for (Map.Entry<String, FrameAgg> e : frameAggs.entrySet()) {
                FrameAgg a = e.getValue();
                log("FRAMEMETRICS_SUMMARY test=" + e.getKey()
                        + " frames=" + a.total.count()
                        + " total=[" + a.total.summary("ms") + "]"
                        + " draw=[" + a.draw.summary("ms") + "]"
                        + " layout=[" + a.layout.summary("ms") + "]"
                        + " sync=[" + a.sync.summary("ms") + "]"
                        + " swap=[" + a.swap.summary("ms") + "]"
                        + " gpu=[" + a.gpu.summary("ms") + "]"
                        + " callback_interval=[" + a.callbackDt.summary("ms") + "]"
                        + " drops=" + a.drops.get());
            }
        }
    }

    @Override
    public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        log("CONFIG_CHANGE screen=" + config.screenWidthDp + "x" + config.screenHeightDp
                + " densityDpi=" + config.densityDpi + " orientation=" + config.orientation
                + " test=" + currentLabel);
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_UP) {
            log(String.format(Locale.US, "INPUT_TOUCH action=%d x=%.1f y=%.1f age_ms=%.3f test=%s",
                    action, ev.getX(), ev.getY(),
                    (SystemClock.uptimeMillis() - ev.getEventTime()) / 1000.0,
                    currentLabel));
        }
        return super.dispatchTouchEvent(ev);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent ev) {
        int action = ev.getAction();
        if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) {
            log(String.format(Locale.US, "INPUT_KEY action=%d keyCode=%d age_ms=%.3f test=%s",
                    action, ev.getKeyCode(),
                    (SystemClock.uptimeMillis() - ev.getEventTime()) / 1000.0,
                    currentLabel));
        }
        return super.dispatchKeyEvent(ev);
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        log("ACTIVITY_ONDESTROY");
    }
}
