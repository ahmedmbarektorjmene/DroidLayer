package com.droidlayer.files;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;

/** Invisible bridge activity that turns Android document intents into the native XDG dialog. */
public final class PickerActivity extends Activity {
    private static final String TAG = "DroidLayerFiles";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        final Intent intent = getIntent();
        final String action = intent == null ? null : intent.getAction();
        final String mode;
        final String title;
        if (Intent.ACTION_CREATE_DOCUMENT.equals(action)) {
            mode = "save";
            title = "Save File";
        } else if (Intent.ACTION_OPEN_DOCUMENT_TREE.equals(action)) {
            mode = "directory";
            title = "Select Folder";
        } else {
            mode = "open";
            title = "Open File";
        }
        final boolean multiple = mode.equals("open")
                && intent != null
                && intent.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false);
        final String suggested = intent == null ? null
                : intent.getStringExtra(Intent.EXTRA_TITLE);
        final String requestedMime = intent == null ? null : intent.getType();
        final int callerUid = resolveCallerUid();
        Thread worker = new Thread(new Runnable() {
            @Override public void run() {
                Intent result = null;
                try {
                    JSONObject resp = PortalClient.pick(mode, title, multiple, suggested);
                    if (resp.optBoolean("ok", false)) {
                        result = buildResult(resp, mode, requestedMime, callerUid);
                    }
                } catch (Throwable t) {
                    Log.w(TAG, "picker request failed", t);
                }
                final Intent finalResult = result;
                runOnUiThread(new Runnable() {
                    @Override public void run() {
                        if (finalResult != null) {
                            setResult(RESULT_OK, finalResult);
                        } else {
                            setResult(RESULT_CANCELED);
                        }
                        finish();
                    }
                });
            }
        }, "droidlayer-picker");
        worker.setDaemon(true);
        worker.start();
    }

    private int resolveCallerUid() {
        try {
            int uid = getLaunchedFromUid();
            if (uid >= 10000) return uid;
            String pkg = getLaunchedFromPackage();
            if (pkg != null && !pkg.isEmpty()) {
                ApplicationInfo ai = getPackageManager().getApplicationInfo(pkg, 0);
                if (ai.uid >= 10000) return ai.uid;
            }
        } catch (Throwable t) {
            Log.w(TAG, "cannot resolve picker caller uid", t);
        }
        return -1;
    }

    /** Record the selected host path so the FUSE shared-storage policy lets the
     *  calling app open the exact granted file or tree path directly. */
    private static void recordGrant(int uid, JSONObject doc, boolean prefix) {
        if (uid < 10000) return;
        String path = doc.optString("path", "");
        if (path.isEmpty()) return;
        File file = new File("/data/.droidlayer-wm/fs-grants");
        synchronized (PickerActivity.class) {
            try {
                JSONObject grant = new JSONObject();
                grant.put("uid", uid);
                grant.put("path", path);
                grant.put("prefix", prefix);
                grant.put("write", true);
                FileOutputStream out = new FileOutputStream(file, true);
                try {
                    out.write((grant.toString() + "\n").getBytes(StandardCharsets.UTF_8));
                    out.flush();
                } finally {
                    out.close();
                }
            } catch (Throwable t) {
                Log.w(TAG, "failed to record storage grant", t);
            }
        }
    }

    private Intent buildResult(JSONObject resp, String mode, String requestedMime, int callerUid)
            throws Exception {
        JSONArray docs = resp.optJSONArray("documents");
        if (docs == null || docs.length() == 0) return null;
        Intent result = new Intent();
        int grant = Intent.FLAG_GRANT_READ_URI_PERMISSION
                | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION;
        if ("directory".equals(mode)) {
            JSONObject doc = docs.getJSONObject(0);
            String path = doc.optString("path");
            if (path.isEmpty()) return null;
            Uri uri = FilesProvider.treeUriForDoc(doc);
            recordGrant(callerUid, doc, true);
            result.setDataAndType(uri, "vnd.android.document/directory");
            result.addFlags(grant | Intent.FLAG_GRANT_PREFIX_URI_PERMISSION);
            return result;
        }
        ArrayList<Uri> uris = new ArrayList<Uri>();
        ArrayList<String> types = new ArrayList<String>();
        for (int i = 0; i < docs.length(); i++) {
            JSONObject doc = docs.getJSONObject(i);
            String path = doc.optString("path");
            if (path.isEmpty()) continue;
            String mime = doc.optString("mime", "application/octet-stream");
            if (requestedMime != null && requestedMime.equals("image/*")
                    && mime.startsWith("image/")) {
                // keep concrete MIME from host metadata
            }
            recordGrant(callerUid, doc, false);
            uris.add(FilesProvider.documentUriForDoc(doc));
            types.add(mime);
        }
        if (uris.isEmpty()) return null;
        if (uris.size() == 1) {
            result.setDataAndType(uris.get(0), types.get(0));
        } else {
            ClipData clip = ClipData.newUri(getContentResolver(), "files", uris.get(0));
            for (int i = 1; i < uris.size(); i++) {
                clip.addItem(new ClipData.Item(uris.get(i)));
            }
            result.setClipData(clip);
            result.setDataAndType(uris.get(0), types.get(0));
        }
        result.addFlags(grant);
        return result;
    }
}
