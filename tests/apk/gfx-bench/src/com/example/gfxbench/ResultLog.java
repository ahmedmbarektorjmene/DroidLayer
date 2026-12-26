package com.example.gfxbench;

import android.content.Context;
import android.util.Log;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;

final class ResultLog {
    private static final String TAG = "GfxBench";
    private static FileOutputStream out;
    private static String path;

    static synchronized void init(Context context) {
        try {
            File dir = context.getFilesDir();
            File appDir = dir.getParentFile();
            if (appDir != null) {
                appDir.setReadable(true, false);
                appDir.setExecutable(true, false);
            }
            dir.setReadable(true, false);
            dir.setExecutable(true, false);
            File file = new File(dir, "gfxbench-results.txt");
            path = file.getAbsolutePath();
            out = new FileOutputStream(file, true);
            file.setReadable(true, false);
            Log.i(TAG, "RESULT_FILE " + path);
        } catch (Throwable t) {
            Log.e(TAG, "RESULT_FILE_FAIL", t);
        }
    }

    static synchronized void write(String line) {
        Log.i(TAG, line);
        if (out != null) {
            try {
                out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                out.flush();
                new File(path).setReadable(true, false);
            } catch (Throwable ignored) {
            }
        }
    }
}
