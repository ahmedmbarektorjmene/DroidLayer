package com.droidlayer.files;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.ParcelFileDescriptor;
import android.os.Process;

import java.io.File;
import java.io.FileNotFoundException;
import java.util.List;

/** ContentProvider exposing the current host clipboard image to Android apps. */
public final class ClipboardProvider extends ContentProvider {
    public static final String AUTHORITY = "com.droidlayer.clipboard";
    private static final String WM_DIR = "/data/.droidlayer-wm";

    private void enforce(Uri uri, int modeFlags) {
        int uid = Binder.getCallingUid();
        if (uid == Process.myUid()) return;
        int pid = Binder.getCallingPid();
        if (getContext().checkUriPermission(uri, pid, uid, modeFlags)
                != PackageManager.PERMISSION_GRANTED) {
            throw new SecurityException("no URI permission for " + uri);
        }
    }

    private static String mimeForUri(Uri uri) {
        List<String> segs = uri.getPathSegments();
        if (segs != null && segs.size() >= 3) {
            String mime = segs.get(2);
            if (mime != null && !mime.isEmpty()) return mime;
        }
        return "application/octet-stream";
    }

    private static File fileForUri(Uri uri) throws FileNotFoundException {
        List<String> segs = uri.getPathSegments();
        if (segs == null || segs.size() < 2 || !"asset".equals(segs.get(0))) {
            throw new FileNotFoundException("invalid clipboard uri");
        }
        String seq = segs.get(1);
        if (seq == null || seq.isEmpty()) {
            throw new FileNotFoundException("missing clipboard sequence");
        }
        for (int i = 0; i < seq.length(); i++) {
            char c = seq.charAt(i);
            if (c < '0' || c > '9') {
                throw new FileNotFoundException("invalid clipboard sequence");
            }
        }
        File file = new File(WM_DIR, "clipboard-asset-" + seq);
        if (!file.isFile()) {
            throw new FileNotFoundException("clipboard asset unavailable");
        }
        return file;
    }

    @Override public boolean onCreate() {
        return true;
    }

    @Override public String getType(Uri uri) {
        enforce(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        return mimeForUri(uri);
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode)
            throws FileNotFoundException {
        enforce(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (mode != null && (mode.contains("w") || mode.contains("a") || mode.contains("+"))) {
            throw new FileNotFoundException("clipboard asset is read-only");
        }
        File file = fileForUri(uri);
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public AssetFileDescriptor openAssetFile(Uri uri, String mode)
            throws FileNotFoundException {
        ParcelFileDescriptor pfd = openFile(uri, mode);
        return new AssetFileDescriptor(pfd, 0, AssetFileDescriptor.UNKNOWN_LENGTH);
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection,
            String[] selectionArgs, String sortOrder) {
        return null;
    }

    @Override public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override public int update(Uri uri, ContentValues values, String selection,
            String[] selectionArgs) {
        return 0;
    }
}
