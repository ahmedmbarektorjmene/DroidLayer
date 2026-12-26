package com.example.gfxbench;

import android.content.Context;
import android.opengl.EGL14;
import android.opengl.EGLConfig;
import android.opengl.EGLContext;
import android.opengl.EGLDisplay;
import android.opengl.EGLSurface;
import android.opengl.GLES20;
import android.util.Log;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.util.Locale;

final class GlBenchView extends SurfaceView implements SurfaceHolder.Callback {
    private static final String TAG = "GfxBench";
    private final Object lock = new Object();
    private Thread renderThread;
    private volatile boolean destroyed;
    private volatile boolean running;
    private volatile boolean idle = true;
    private boolean glReady;
    private String curLabel = "gl";
    private int curMode = 0;
    private int curParam = 1;
    private int width;
    private int height;

    private EGLDisplay eglDisplay = EGL14.EGL_NO_DISPLAY;
    private EGLContext eglContext = EGL14.EGL_NO_CONTEXT;
    private EGLSurface eglSurface = EGL14.EGL_NO_SURFACE;
    private int program;
    private int aPos;
    private int aColor;
    private int uOffset;
    private FloatBuffer fullscreen;
    private FloatBuffer smallQuad;
    private FloatBuffer batch;
    private int batchQuads;

    GlBenchView(Context context) {
        super(context);
        getHolder().addCallback(this);
        setZOrderOnTop(false);
    }

    void startRun(String label, int mode, int param) {
        synchronized (lock) {
            curLabel = label;
            curMode = mode;
            curParam = param;
            idle = false;
            running = true;
            lock.notifyAll();
        }
    }

    void stopRun() {
        synchronized (lock) {
            running = false;
            lock.notifyAll();
            long deadline = System.nanoTime() + 5_000_000_000L;
            while (!idle && System.nanoTime() < deadline) {
                try {
                    lock.wait(100);
                } catch (InterruptedException e) {
                    break;
                }
            }
        }
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        synchronized (lock) {
            destroyed = false;
            if (renderThread == null || !renderThread.isAlive()) {
                renderThread = new Thread(this::renderThreadMain, "glbench-render");
                renderThread.start();
            }
            lock.notifyAll();
        }
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int w, int h) {
        width = w;
        height = h;
        synchronized (lock) {
            lock.notifyAll();
        }
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        Thread t;
        synchronized (lock) {
            destroyed = true;
            running = false;
            lock.notifyAll();
            t = renderThread;
        }
        if (t != null) {
            try {
                t.join(3000);
            } catch (InterruptedException ignored) {
            }
        }
        synchronized (lock) {
            renderThread = null;
            idle = true;
            glReady = false;
        }
    }

    private int compileShader(int type, String source) {
        int shader = GLES20.glCreateShader(type);
        GLES20.glShaderSource(shader, source);
        GLES20.glCompileShader(shader);
        int[] ok = new int[1];
        GLES20.glGetShaderiv(shader, GLES20.GL_COMPILE_STATUS, ok, 0);
        if (ok[0] == 0) {
            String log = GLES20.glGetShaderInfoLog(shader);
            GLES20.glDeleteShader(shader);
            throw new RuntimeException("shader compile failed: " + log);
        }
        return shader;
    }

    private void setupGl() {
        String vs = "uniform vec2 uOffset;\n"
                + "attribute vec2 aPos;\n"
                + "attribute vec3 aColor;\n"
                + "varying vec3 vColor;\n"
                + "void main() { vColor = aColor; gl_Position = vec4(aPos + uOffset, 0.0, 1.0); }\n";
        String fs = "precision mediump float;\n"
                + "varying vec3 vColor;\n"
                + "void main() { gl_FragColor = vec4(vColor, 1.0); }\n";
        int v = compileShader(GLES20.GL_VERTEX_SHADER, vs);
        int f = compileShader(GLES20.GL_FRAGMENT_SHADER, fs);
        program = GLES20.glCreateProgram();
        GLES20.glAttachShader(program, v);
        GLES20.glAttachShader(program, f);
        GLES20.glLinkProgram(program);
        int[] ok = new int[1];
        GLES20.glGetProgramiv(program, GLES20.GL_LINK_STATUS, ok, 0);
        GLES20.glDeleteShader(v);
        GLES20.glDeleteShader(f);
        if (ok[0] == 0) {
            throw new RuntimeException("program link failed: " + GLES20.glGetProgramInfoLog(program));
        }
        aPos = GLES20.glGetAttribLocation(program, "aPos");
        aColor = GLES20.glGetAttribLocation(program, "aColor");
        uOffset = GLES20.glGetUniformLocation(program, "uOffset");

        fullscreen = floatBuffer(new float[]{
                -1f, -1f, 1f, 0.2f, 0.2f,
                 1f, -1f, 0.2f, 1f, 0.2f,
                -1f,  1f, 0.2f, 0.2f, 1f,
                -1f,  1f, 0.2f, 0.2f, 1f,
                 1f, -1f, 0.2f, 1f, 0.2f,
                 1f,  1f, 1f, 1f, 0.2f
        });
        smallQuad = floatBuffer(new float[]{
                -0.05f, -0.05f, 1f, 0.3f, 0.3f,
                 0.05f, -0.05f, 0.3f, 1f, 0.3f,
                -0.05f,  0.05f, 0.3f, 0.3f, 1f,
                -0.05f,  0.05f, 0.3f, 0.3f, 1f,
                 0.05f, -0.05f, 0.3f, 1f, 0.3f,
                 0.05f,  0.05f, 1f, 1f, 0.3f
        });
        Log.i(TAG, "GL_INIT program=" + program + " aPos=" + aPos + " aColor=" + aColor);
    }

    private static FloatBuffer floatBuffer(float[] data) {
        FloatBuffer b = ByteBuffer.allocateDirect(data.length * 4)
                .order(ByteOrder.nativeOrder()).asFloatBuffer();
        b.put(data);
        b.position(0);
        return b;
    }

    private void ensureBatch(int quads) {
        if (batch != null && batchQuads == quads) return;
        float[] data = new float[quads * 6 * 5];
        int p = 0;
        for (int i = 0; i < quads; i++) {
            float cx = (((i * 37) % 200) - 100) / 105f;
            float cy = (((i * 61) % 200) - 100) / 105f;
            float s = 0.01f + (i % 7) * 0.003f;
            float r = ((i * 53) % 255) / 255f;
            float g = ((i * 97) % 255) / 255f;
            float b = ((i * 31) % 255) / 255f;
            float[] xs = {cx - s, cx + s, cx - s, cx - s, cx + s, cx + s};
            float[] ys = {cy - s, cy - s, cy + s, cy + s, cy - s, cy + s};
            for (int j = 0; j < 6; j++) {
                data[p++] = xs[j];
                data[p++] = ys[j];
                data[p++] = r;
                data[p++] = g;
                data[p++] = b;
            }
        }
        batch = floatBuffer(data);
        batchQuads = quads;
    }

    private void bindBuffer(FloatBuffer buf) {
        buf.position(0);
        GLES20.glVertexAttribPointer(aPos, 2, GLES20.GL_FLOAT, false, 20, buf);
        buf.position(2);
        GLES20.glVertexAttribPointer(aColor, 3, GLES20.GL_FLOAT, false, 20, buf);
        buf.position(0);
    }

    private void drawFrame(int mode, int param, long frame) {
        int w = Math.max(1, getWidth());
        int h = Math.max(1, getHeight());
        GLES20.glViewport(0, 0, w, h);
        GLES20.glDisable(GLES20.GL_DEPTH_TEST);
        GLES20.glDisable(GLES20.GL_BLEND);
        GLES20.glClearColor((frame % 60) / 60f, 0.05f, 0.1f, 1f);
        GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT);
        GLES20.glUseProgram(program);
        GLES20.glEnableVertexAttribArray(aPos);
        GLES20.glEnableVertexAttribArray(aColor);
        if (mode == 0) {
            bindBuffer(fullscreen);
            GLES20.glUniform2f(uOffset, (float) Math.sin(frame * 0.1) * 0.1f, 0f);
            GLES20.glDrawArrays(GLES20.GL_TRIANGLES, 0, 6);
        } else if (mode == 1) {
            ensureBatch(param);
            bindBuffer(batch);
            GLES20.glUniform2f(uOffset, 0f, 0f);
            GLES20.glDrawArrays(GLES20.GL_TRIANGLES, 0, param * 6);
        } else {
            bindBuffer(smallQuad);
            for (int i = 0; i < param; i++) {
                float ox = (((i * 17) % 200) - 100) / 105f;
                float oy = (((i * 29 + (int) (frame % 7)) % 200) - 100) / 105f;
                GLES20.glUniform2f(uOffset, ox, oy);
                GLES20.glDrawArrays(GLES20.GL_TRIANGLES, 0, 6);
            }
        }
        GLES20.glDisableVertexAttribArray(aPos);
        GLES20.glDisableVertexAttribArray(aColor);
    }

    private void renderThreadMain() {
        EGLDisplay display = EGL14.EGL_NO_DISPLAY;
        EGLContext context = EGL14.EGL_NO_CONTEXT;
        EGLSurface surface = EGL14.EGL_NO_SURFACE;
        try {
            display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY);
            int[] version = new int[2];
            if (!EGL14.eglInitialize(display, version, 0, version, 1)) {
                throw new RuntimeException("eglInitialize failed");
            }
            eglDisplay = display;
            int[] configAttribs = {
                    EGL14.EGL_RED_SIZE, 8,
                    EGL14.EGL_GREEN_SIZE, 8,
                    EGL14.EGL_BLUE_SIZE, 8,
                    EGL14.EGL_ALPHA_SIZE, 8,
                    EGL14.EGL_DEPTH_SIZE, 0,
                    EGL14.EGL_STENCIL_SIZE, 0,
                    EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
                    EGL14.EGL_NONE
            };
            EGLConfig[] configs = new EGLConfig[1];
            int[] num = new int[1];
            if (!EGL14.eglChooseConfig(display, configAttribs, 0, configs, 0, 1, num, 0) || num[0] < 1) {
                throw new RuntimeException("eglChooseConfig failed");
            }
            int[] ctxAttribs = {EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE};
            context = EGL14.eglCreateContext(display, configs[0], EGL14.EGL_NO_CONTEXT, ctxAttribs, 0);
            if (context == EGL14.EGL_NO_CONTEXT) {
                throw new RuntimeException("eglCreateContext failed err=" + EGL14.eglGetError());
            }
            eglContext = context;
            surface = EGL14.eglCreateWindowSurface(display, configs[0], getHolder().getSurface(),
                    new int[]{EGL14.EGL_NONE}, 0);
            if (surface == EGL14.EGL_NO_SURFACE) {
                throw new RuntimeException("eglCreateWindowSurface failed err=" + EGL14.eglGetError());
            }
            eglSurface = surface;
            if (!EGL14.eglMakeCurrent(display, surface, surface, context)) {
                throw new RuntimeException("eglMakeCurrent failed err=" + EGL14.eglGetError());
            }
            setupGl();
            synchronized (lock) {
                glReady = true;
                lock.notifyAll();
            }
            Log.i(TAG, "GL_READY");

            while (true) {
                String label;
                int mode;
                int param;
                synchronized (lock) {
                    while (!running && !destroyed) {
                        lock.wait();
                    }
                    if (destroyed) break;
                    label = curLabel;
                    mode = curMode;
                    param = curParam;
                    idle = false;
                }
                Stats interval = new Stats();
                Stats draw = new Stats();
                Stats swap = new Stats();
                Stats total = new Stats();
                long last = 0;
                long i = 0;
                while (running && !destroyed) {
                    long t0 = System.nanoTime();
                    long dt = last == 0 ? 0 : t0 - last;
                    if (dt > 0) interval.add(dt);
                    last = t0;
                    drawFrame(mode, param, i);
                    long t1 = System.nanoTime();
                    draw.add(t1 - t0);
                    boolean ok = EGL14.eglSwapBuffers(display, surface);
                    long t2 = System.nanoTime();
                    swap.add(t2 - t1);
                    total.add(t2 - t0);
                    if (i < 3 || i % 30 == 0) {
                        Log.i(TAG, String.format(Locale.US,
                                "FRAME test=%s kind=gl mode=%d param=%d i=%d draw_ms=%.3f swap_ms=%.3f total_ms=%.3f interval_ms=%.3f ok=%b",
                                label, mode, param, i, (t1 - t0) / 1e6, (t2 - t1) / 1e6,
                                (t2 - t0) / 1e6, dt / 1e6, ok));
                    }
                    i++;
                }
                ResultLog.write(String.format(Locale.US,
                        "SUMMARY test=%s kind=gl mode=%d param=%d frames=%d draw=%s swap=%s total=%s interval=%s",
                        label, mode, param, i, draw.summary("ms"), swap.summary("ms"),
                        total.summary("ms"), interval.summary("ms")));
                synchronized (lock) {
                    idle = true;
                    lock.notifyAll();
                }
            }
        } catch (Throwable t) {
            Log.e(TAG, "GL_THREAD_FAIL", t);
        } finally {
            synchronized (lock) {
                idle = true;
                glReady = false;
                lock.notifyAll();
            }
            try {
                if (display != EGL14.EGL_NO_DISPLAY) {
                    EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE,
                            EGL14.EGL_NO_CONTEXT);
                    if (surface != EGL14.EGL_NO_SURFACE) {
                        EGL14.eglDestroySurface(display, surface);
                    }
                    if (context != EGL14.EGL_NO_CONTEXT) {
                        EGL14.eglDestroyContext(display, context);
                    }
                    EGL14.eglReleaseThread();
                    EGL14.eglTerminate(display);
                }
            } catch (Throwable ignored) {
            }
            eglDisplay = EGL14.EGL_NO_DISPLAY;
            eglContext = EGL14.EGL_NO_CONTEXT;
            eglSurface = EGL14.EGL_NO_SURFACE;
        }
    }
}
