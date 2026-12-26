package android.hardware.input;

import android.view.InputEvent;

/**
 * Compile-only declaration of the hidden framework InputManagerGlobal used by
 * InputBridge. This class is on javac's classpath but is not packaged into the
 * DEX jar; the guest resolves the genuine framework implementation at runtime.
 */
public final class InputManagerGlobal {
    public static InputManagerGlobal getInstance() {
        return null;
    }

    public boolean injectInputEvent(InputEvent event, int mode) {
        return false;
    }
}
