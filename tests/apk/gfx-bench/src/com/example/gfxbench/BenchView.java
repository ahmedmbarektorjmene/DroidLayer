package com.example.gfxbench;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.util.Log;
import android.view.View;
import java.util.Locale;

final class BenchView extends View {
    private static final String TAG = "GfxBench";
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    volatile int primitives = 10;
    volatile boolean running;
    private String label = "hwui";
    long frameIndex;
    private long lastFrameNs;
    final Stats interval = new Stats();
    final Stats draw = new Stats();

    BenchView(Context context) {
        super(context);
        textPaint.setColor(Color.WHITE);
        textPaint.setTextSize(26f);
        textPaint.setFakeBoldText(true);
    }

    void start(String label, int primitives, boolean clearStats) {
        this.label = label;
        this.primitives = primitives;
        if (clearStats) {
            frameIndex = 0;
            lastFrameNs = 0;
            interval.reset();
            draw.reset();
        }
        running = true;
        postInvalidateOnAnimation();
    }

    void stop() {
        running = false;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        long t0 = System.nanoTime();
        long dt = lastFrameNs == 0 ? 0 : t0 - lastFrameNs;
        if (dt > 0) interval.add(dt);
        lastFrameNs = t0;

        int w = getWidth();
        int h = getHeight();
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(Color.rgb(16, 32, 48));
        canvas.drawRect(0, 0, w, h, paint);

        int n = primitives;
        for (int i = 0; i < n; i++) {
            float fx = ((i * 37) % 100) / 100f;
            float fy = ((i * 61) % 100) / 100f;
            int r = 64 + (i * 53) % 160;
            int g = 64 + (i * 97) % 160;
            int b = 64 + (i * 31) % 160;
            paint.setColor(Color.rgb(r, g, b));
            float x = fx * w + (float) Math.sin((frameIndex + i) * 0.05) * 10f;
            float y = fy * h;
            if ((i & 1) == 0) {
                canvas.drawRect(x, y, x + 60, y + 40, paint);
            } else {
                canvas.drawCircle(x, y, 24, paint);
            }
        }
        textPaint.setColor(Color.WHITE);
        canvas.drawText("GfxBench " + label + " n=" + n + " frame=" + frameIndex, 16, 48, textPaint);

        long t1 = System.nanoTime();
        draw.add(t1 - t0);
        if (frameIndex < 3 || frameIndex % 30 == 0) {
            Log.i(TAG, String.format(Locale.US,
                    "FRAME test=%s kind=hwui i=%d draw_ms=%.3f interval_ms=%.3f",
                    label, frameIndex, (t1 - t0) / 1e6, dt / 1e6));
        }
        frameIndex++;
        if (running) {
            postInvalidateOnAnimation();
        }
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        Log.i(TAG, String.format(Locale.US,
                "SIZE_CHANGE kind=hwui %dx%d -> %dx%d densityDpi=%d test=%s",
                oldw, oldh, w, h, getResources().getDisplayMetrics().densityDpi, label));
    }
}
