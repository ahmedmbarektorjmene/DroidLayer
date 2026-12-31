package droidlayer.dev;

import android.hardware.HardwareBuffer;

/** JNI bridge to the native dma-buf frame sink. */
public final class DroidLayerSink {
    static {
        System.loadLibrary("droidlayer_sink");
    }
    private DroidLayerSink() {}
    public static native long create(String socketPath);
    public static native int sendFrame(long handle, HardwareBuffer buffer, int seq, int width, int height);
    public static native void destroy(long handle);
    public static native void chmod(String path, int mode);
    public static native int bindServer(String path);
}
