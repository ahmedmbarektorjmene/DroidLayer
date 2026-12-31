package com.droidlayer.files;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.StatFs;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;
import android.provider.DocumentsContract;
import android.provider.MediaStore;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/**
 * Automated filesystem/storage compatibility test driver for the DroidLayer
 * shared storage, native XDG picker bridge, Godot-style document/media access,
 * and WhatsApp-style internal-storage checks. It writes a plain text report to
 * /data/.droidlayer-wm/fs-test.log (host: runtime data .droidlayer-wm) so it
 * can be verified without launching WhatsApp or Godot.
 */
public final class FsTestActivity extends Activity {
    private static final String TAG = "DroidLayerFsTest";
    private static final String LOG_PATH = "/data/.droidlayer-wm/fs-test.log";
    private static final String MEDIA_PKG = "com.droidlayer.fstest";
    private static final String MEDIA_ROOT = "/storage/emulated/0/Android/media/" + MEDIA_PKG;
    private static final String TEST_AUTHORITY = "com.droidlayer.fstest.documents";

    private final Object logLock = new Object();
    private int passCount;
    private int failCount;
    private long stamp;

    private interface TestBody {
        void run() throws Exception;
    }

    private void writeLog(String line) {
        Log.i(TAG, line);
        synchronized (logLock) {
            try {
                FileOutputStream out = new FileOutputStream(LOG_PATH, true);
                try {
                    out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                    out.flush();
                } finally {
                    out.close();
                }
            } catch (Throwable t) {
                Log.e(TAG, "cannot write test log", t);
            }
        }
    }

    private void info(String name, String detail) {
        writeLog("INFO " + name + ": " + detail);
    }

    private void pass(String name, String detail) {
        passCount++;
        writeLog("PASS " + name + ": " + detail);
    }

    private void fail(String name, Throwable t) {
        failCount++;
        Log.e(TAG, "FAIL " + name, t);
        writeLog("FAIL " + name + ": " + t);
    }

    private void check(String name, boolean ok, String detail) {
        if (ok) pass(name, detail);
        else fail(name, new AssertionError(detail));
    }

    private void runTest(String name, TestBody body) {
        try {
            body.run();
            writeLog("DONE " + name);
        } catch (Throwable t) {
            fail(name, t);
        }
    }

    private static String stack(Throwable t) {
        return t.getClass().getSimpleName() + ": " + t.getMessage();
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        FilesProvider.authority = TEST_AUTHORITY;
        stamp = System.currentTimeMillis();
        synchronized (logLock) {
            try {
                FileOutputStream out = new FileOutputStream(LOG_PATH, false);
                out.close();
            } catch (Throwable t) {
                Log.e(TAG, "cannot truncate test log", t);
            }
        }
        writeLog("BEGIN droidlayer fs test uid=" + Process.myUid()
                + " pkg=" + getPackageName() + " stamp=" + stamp);
        Thread worker = new Thread(new Runnable() {
            @Override public void run() {
                runAll();
            }
        }, "droidlayer-fs-test");
        worker.setDaemon(true);
        worker.start();
    }

    private void runAll() {
        runTest("environment", new TestBody() {
            @Override public void run() throws Exception { testEnvironment(); }
        });
        runTest("media_store", new TestBody() {
            @Override public void run() throws Exception { testMediaStore(); }
        });
        runTest("fuse_storage", new TestBody() {
            @Override public void run() throws Exception { testFuseStorage(); }
        });
        runTest("portal_broker", new TestBody() {
            @Override public void run() throws Exception { testPortalBroker(); }
        });
        runTest("provider_godot_flow", new TestBody() {
            @Override public void run() throws Exception { testProviderGodotFlow(); }
        });
        runTest("uri_grant_direct_path", new TestBody() {
            @Override public void run() throws Exception { testUriGrantDirectPath(); }
        });
        writeLog("SUMMARY pass=" + passCount + " fail=" + failCount);
        try {
            File marker = new File(LOG_PATH + ".done");
            FileOutputStream out = new FileOutputStream(marker, false);
            out.write(("pass=" + passCount + " fail=" + failCount + "\n").getBytes(StandardCharsets.UTF_8));
            out.close();
        } catch (Throwable ignored) {}
        runOnUiThread(new Runnable() {
            @Override public void run() {
                try { finish(); } catch (Throwable ignored) {}
            }
        });
    }

    private void testEnvironment() throws Exception {
        String state = Environment.getExternalStorageState();
        info("env.state", state);
        check("env.state_mounted", Environment.MEDIA_MOUNTED.equals(state), "state=" + state);

        File ext = Environment.getExternalStorageDirectory();
        info("env.external_dir", ext.getAbsolutePath() + " exists=" + ext.exists()
                + " isDir=" + ext.isDirectory() + " canRead=" + ext.canRead()
                + " canWrite=" + ext.canWrite());
        check("env.external_dir_path",
                "/storage/emulated/0".equals(ext.getAbsolutePath()),
                "path=" + ext.getAbsolutePath());
        check("env.external_dir_ok", ext.exists() && ext.isDirectory() && ext.canRead(),
                "exists=" + ext.exists() + " canRead=" + ext.canRead());

        File filesDir = getExternalFilesDir(null);
        info("env.external_files_dir", String.valueOf(filesDir));
        check("env.external_files_dir_nonnull", filesDir != null, "value=" + filesDir);
        if (filesDir != null) {
            boolean made = filesDir.exists() || filesDir.mkdirs();
            File probe = new File(filesDir, "files-probe-" + stamp + ".txt");
            try {
                writeFile(probe, "external-files-ok");
                String got = readFile(probe);
                check("env.external_files_write", "external-files-ok".equals(got) && made,
                        "file=" + probe + " got=" + got);
            } finally {
                probe.delete();
            }
        }

        File cacheDir = getExternalCacheDir();
        info("env.external_cache_dir", String.valueOf(cacheDir));
        File[] mediaDirs = getExternalMediaDirs();
        if (mediaDirs != null) {
            for (File d : mediaDirs) info("env.external_media_dir", String.valueOf(d));
        }
        check("env.external_media_dir_nonnull", mediaDirs != null && mediaDirs.length > 0,
                "dirs=" + (mediaDirs == null ? "null" : mediaDirs.length));
        if (mediaDirs != null && mediaDirs.length > 0 && mediaDirs[0] != null) {
            File mediaRoot = mediaDirs[0];
            boolean made = mediaRoot.exists() || mediaRoot.mkdirs();
            File probe = new File(mediaRoot, "media-probe-" + stamp + ".txt");
            try {
                writeFile(probe, "external-media-ok");
                String got = readFile(probe);
                check("env.external_media_dir_write", made && "external-media-ok".equals(got),
                        "dir=" + mediaRoot + " file=" + probe + " got=" + got);
            } finally {
                probe.delete();
            }
        }

        StatFs extStats = new StatFs(ext.getAbsolutePath());
        long avail = extStats.getAvailableBytes();
        long total = extStats.getTotalBytes();
        info("env.external_statfs", "avail=" + avail + " total=" + total);
        // A 4 MiB tmpfs fallback means Android is reporting /dev/null instead
        // of the mounted shared-storage volume, which breaks app media storage.
        check("env.external_storage_not_full", total > 1024L * 1024L * 1024L,
                "avail=" + avail + " total=" + total);
        info("env.is_external_storage_manager", String.valueOf(Environment.isExternalStorageManager()));

        StorageManager sm = (StorageManager) getSystemService(Context.STORAGE_SERVICE);
        if (sm == null) {
            fail("env.storage_manager", new AssertionError("StorageManager null"));
        } else {
            List<StorageVolume> vols = sm.getStorageVolumes();
            info("env.storage_volumes_count", String.valueOf(vols == null ? -1 : vols.size()));
            if (vols != null) {
                for (StorageVolume sv : vols) {
                    String line;
                    try {
                        line = "desc=" + sv.getDescription(this)
                                + " state=" + sv.getState()
                                + " primary=" + sv.isPrimary()
                                + " emulated=" + sv.isEmulated()
                                + " removable=" + sv.isRemovable()
                                + " uuid=" + sv.getUuid()
                                + " mediaName=" + sv.getMediaStoreVolumeName();
                    } catch (Throwable t) {
                        line = "err=" + stack(t);
                    }
                    info("env.storage_volume", line);
                }
            }
            StorageVolume primary = sm.getPrimaryStorageVolume();
            info("env.primary_volume", primary == null ? "null"
                    : ("state=" + primary.getState() + " mediaName="
                        + safeMediaName(primary)));
        }

        try {
            Set<String> names = MediaStore.getExternalVolumeNames(this);
            info("env.media_volume_names", String.valueOf(names));
        } catch (Throwable t) {
            fail("env.media_volume_names", t);
        }
    }

    private static String safeMediaName(StorageVolume sv) {
        try { return sv.getMediaStoreVolumeName(); } catch (Throwable t) { return "err:" + t; }
    }

    private Uri mediaCollection() {
        return MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
    }

    private void testMediaStore() throws Exception {
        final ContentResolver cr = getContentResolver();
        try {
            Cursor c = cr.query(mediaCollection(), new String[] {"_id", "_display_name"},
                    null, null, null);
            int count = -1;
            if (c != null) {
                count = c.getCount();
                c.close();
            }
            info("media.query_count", String.valueOf(count));
            check("media.query_external_primary", c != null, "cursor=" + c + " count=" + count);
        } catch (Throwable t) {
            fail("media.query_external_primary", t);
        }

        // Mirror Godot MediaStoreData.addFile/queryByPath/openFileDescriptor.
        String rel = "Android/media/" + MEDIA_PKG + "/";
        String name = "mediastore-test-" + stamp + ".bin";
        ContentValues cv = new ContentValues();
        cv.put("_id", 0);
        cv.put("_display_name", name);
        cv.put("relative_path", rel);
        Uri inserted = null;
        try {
            inserted = cr.insert(mediaCollection(), cv);
            info("media.insert_uri", String.valueOf(inserted));
            check("media.insert", inserted != null, "uri=" + inserted);
            if (inserted != null) {
                Cursor q = null;
                try {
                    q = cr.query(mediaCollection(),
                            new String[] {"_id", "_display_name", "relative_path", "_size",
                                    "date_modified", "media_type"},
                            "_display_name = ?  AND relative_path = ?",
                            new String[] {name, rel}, null);
                    if (q == null) {
                        fail("media.query_by_path", new AssertionError("null cursor"));
                    } else {
                        boolean moved = q.moveToFirst();
                        info("media.query_by_path_count", q.getCount() + " first=" + moved);
                        check("media.query_by_path", moved, "count=" + q.getCount());
                        q.close();
                        q = null;
                    }
                } finally {
                    if (q != null) q.close();
                }
                ParcelFileDescriptor pfd = cr.openFileDescriptor(inserted, "rw");
                check("media.open_fd", pfd != null, "pfd=" + pfd);
                if (pfd != null) {
                    try {
                        FileOutputStream out = new FileOutputStream(pfd.getFileDescriptor());
                        out.write("godot-mediastore".getBytes(StandardCharsets.UTF_8));
                        out.flush();
                        FileInputStream in = new FileInputStream(pfd.getFileDescriptor());
                        ByteArrayOutputStream buf = new ByteArrayOutputStream();
                        byte[] chunk = new byte[64];
                        in.getChannel().position(0);
                        int n;
                        while ((n = in.read(chunk)) > 0) buf.write(chunk, 0, n);
                        String got = new String(buf.toByteArray(), StandardCharsets.UTF_8);
                        check("media.read_write", "godot-mediastore".equals(got), "got=" + got);
                    } finally {
                        pfd.close();
                    }
                }
            }
        } catch (Throwable t) {
            fail("media.insert_flow", t);
        } finally {
            if (inserted != null) {
                try {
                    int deleted = cr.delete(inserted, null, null);
                    info("media.delete", "rows=" + deleted);
                } catch (Throwable t) {
                    fail("media.delete", t);
                }
            }
        }
    }

    private File ensureMediaRoot() {
        File root = new File(MEDIA_ROOT);
        boolean ok = root.exists() || root.mkdirs();
        info("fuse.media_root", root.getAbsolutePath() + " exists=" + root.exists()
                + " dir=" + root.isDirectory() + " mkdirs=" + ok);
        return root;
    }

    private void testFuseStorage() throws Exception {
        final int uid = Process.myUid();
        File root = ensureMediaRoot();
        check("fuse.own_media_root", root.exists() && root.isDirectory(),
                "root=" + root);

        File f = new File(root, "fuse-test-" + stamp + ".txt");
        try {
            try {
                writeFile(f, "fuse-direct-" + uid);
                info("fuse.direct_write_done", "file=" + f);
            } catch (Throwable t) {
                info("fuse.direct_write_error", stack(t));
                throw t;
            }
            String got;
            try {
                got = readFile(f);
                info("fuse.direct_read_done", "got=" + got);
            } catch (Throwable t) {
                info("fuse.direct_read_error", stack(t));
                throw t;
            }
            check("fuse.own_direct_rw", ("fuse-direct-" + uid).equals(got),
                    "file=" + f + " got=" + got);
        } finally {
            f.delete();
        }

        File ext = Environment.getExternalStorageDirectory();
        File[] rootList = ext.listFiles();
        StringBuilder names = new StringBuilder();
        boolean sawAndroid = false;
        if (rootList != null) {
            for (File c : rootList) {
                if (names.length() > 0) names.append(',');
                names.append(c.getName());
                if ("Android".equals(c.getName())) sawAndroid = true;
            }
        }
        info("fuse.root_listing", "list=" + names + " raw=" + (rootList == null ? "null" : rootList.length));
        check("fuse.root_has_android", sawAndroid, "names=" + names);
        check("fuse.root_no_host_root", !new File(ext, "root").exists(),
                "host /root must never be exposed");

        // A file created outside Android's MediaStore database must not be
        // readable through the direct storage path before the app is granted
        // access via the native picker/filesystem bridge.
        String projectsDir = "/storage/emulated/0/Projects";
        String denyName = "fstest-deny-" + stamp + ".txt";
        JSONObject denyResp = PortalClient.create(projectsDir, denyName, "text/plain");
        JSONObject denyDoc = docFor(denyResp);
        String denyHost = denyDoc.optString("path", "");
        File denyGuest = new File(projectsDir, denyName);
        boolean projectsReadDenied = false;
        try {
            readFile(denyGuest);
        } catch (Throwable t) {
            projectsReadDenied = true;
            info("fuse.projects_read_error", stack(t));
        }
        check("fuse.projects_file_read_denied", projectsReadDenied,
                "host-only file must be denied: " + denyGuest);
        PortalClient.delete(denyHost);

        File outside = new File(ext, "outside-" + stamp + ".txt");
        boolean writeDenied = false;
        try {
            writeFile(outside, "must-not-write");
        } catch (Throwable t) {
            writeDenied = true;
            info("fuse.outside_write_error", stack(t));
        }
        check("fuse.outside_root_write_denied", writeDenied, "file=" + outside);
        if (outside.exists()) outside.delete();
    }

    private String guestDir(String hostOwnPath) throws Exception {
        // hostOwnPath is a host path under the user's home. Map it to the
        // Android shared-storage view for portal/provider operations.
        String home = "/home/torchi/";
        if (hostOwnPath.startsWith(home)) {
            return "/storage/emulated/0/" + hostOwnPath.substring(home.length());
        }
        return hostOwnPath;
    }

    private void testPortalBroker() throws Exception {
        ensureMediaRoot();
        String guestDir = MEDIA_ROOT + "/portal-" + stamp;
        File dir = new File(guestDir);
        check("portal.mkdir", dir.mkdirs() || dir.isDirectory(), "dir=" + guestDir);
        JSONObject created = PortalClient.create(guestDir, "hello.txt", "text/plain");
        check("portal.create_ok", created.optBoolean("ok"), created.toString());
        JSONObject doc = created.optJSONObject("doc");
        check("portal.create_doc", doc != null, String.valueOf(doc));
        String path = doc == null ? "" : doc.optString("path", "");
        String primaryId = doc == null ? "" : doc.optString("primary_id", "");
        info("portal.created", "path=" + path + " primary_id=" + primaryId);
        check("portal.primary_id", primaryId.startsWith("primary:Android/media/" + MEDIA_PKG + "/"),
                "primary_id=" + primaryId);

        ParcelFileDescriptor wfd = PortalClient.openFd(path, "w");
        FileOutputStream out = new FileOutputStream(wfd.getFileDescriptor());
        out.write("portal-fd-ok".getBytes(StandardCharsets.UTF_8));
        out.flush();
        out.close();
        wfd.close();

        ParcelFileDescriptor rfd = PortalClient.openFd(path, "r");
        byte[] data = readAll(new FileInputStream(rfd.getFileDescriptor()));
        rfd.close();
        String got = new String(data, StandardCharsets.UTF_8);
        check("portal.fd_roundtrip", "portal-fd-ok".equals(got), "got=" + got);

        JSONObject stat = PortalClient.stat(path);
        check("portal.stat", stat.optBoolean("ok") && stat.optJSONObject("doc") != null
                && stat.optJSONObject("doc").optLong("size", -1) == "portal-fd-ok".length(),
                stat.toString());
        JSONObject listed = PortalClient.list(guestDir);
        boolean found = false;
        JSONArray docs = listed.optJSONArray("documents");
        if (docs != null) {
            for (int i = 0; i < docs.length(); i++) {
                if ("hello.txt".equals(docs.optJSONObject(i).optString("name"))) found = true;
            }
        }
        check("portal.list", listed.optBoolean("ok") && found, listed.toString());

        JSONObject renamed = PortalClient.rename(path, "renamed.txt");
        JSONObject rdoc = renamed.optJSONObject("doc");
        String rpath = rdoc == null ? "" : rdoc.optString("path", "");
        check("portal.rename", renamed.optBoolean("ok") && rpath.endsWith("/renamed.txt"),
                renamed.toString());
        JSONObject deleted = PortalClient.delete(rpath);
        check("portal.delete", deleted.optBoolean("ok"), deleted.toString());
        check("portal.delete_gone", !new File(guestDir + "/renamed.txt").exists(),
                "renamed file should be gone");
        dir.delete();

        JSONObject bad = PortalClient.stat("/root");
        check("portal.root_denied", !bad.optBoolean("ok", false), bad.toString());
    }

    private JSONObject docFor(JSONObject resp) throws Exception {
        JSONObject doc = resp.optJSONObject("doc");
        if (doc == null) throw new AssertionError("missing doc: " + resp);
        return doc;
    }

    private void testProviderGodotFlow() throws Exception {
        ensureMediaRoot();
        String guestDir = MEDIA_ROOT + "/provider-" + stamp;
        File dir = new File(guestDir);
        check("provider.mkdir", dir.mkdirs() || dir.isDirectory(), "dir=" + guestDir);
        JSONObject dirDoc = docFor(PortalClient.stat(guestDir));
        String treeId = FilesProvider.documentIdForDoc(dirDoc);
        Uri treeUri = FilesProvider.treeUriForDoc(dirDoc);
        info("provider.tree", "id=" + treeId + " uri=" + treeUri);
        check("provider.standard_authority",
                "com.android.externalstorage.documents".equals(FilesProvider.AUTHORITY)
                        && TEST_AUTHORITY.equals(treeUri.getAuthority()),
                "production=" + FilesProvider.AUTHORITY + " test=" + treeUri.getAuthority());
        check("provider.primary_tree_id", treeId.startsWith("primary:"), "id=" + treeId);
        check("provider.tree_id_matches_path",
                ("/storage/emulated/0/" + treeId.substring("primary:".length())).equals(guestDir),
                "id=" + treeId + " guestDir=" + guestDir);

        ContentResolver cr = getContentResolver();
        Cursor q = cr.query(treeUri, null, null, null, null);
        check("provider.query_doc", q != null && q.moveToFirst()
                && treeId.equals(q.getString(q.getColumnIndexOrThrow(
                        DocumentsContract.Document.COLUMN_DOCUMENT_ID))),
                "cursor=" + q);
        if (q != null) q.close();

        // Godot SAFData uses DocumentsContract.createDocument / query / openFileDescriptor.
        Uri parentDocUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, treeId);
        Uri childUri = DocumentsContract.createDocument(cr, parentDocUri, "text/plain", "godot.txt");
        info("provider.createDocument", String.valueOf(childUri));
        check("provider.create_document", childUri != null, "uri=" + childUri);
        if (childUri != null) {
            String childId = DocumentsContract.getDocumentId(childUri);
            check("provider.child_standard_id", childId.startsWith("primary:"), "id=" + childId);

            OutputStream out = cr.openOutputStream(childUri, "w");
            out.write("provider-godot-data".getBytes(StandardCharsets.UTF_8));
            out.close();

            InputStream in = cr.openInputStream(childUri);
            String got = new String(readAll(in), StandardCharsets.UTF_8);
            in.close();
            check("provider.open_read", "provider-godot-data".equals(got), "got=" + got);

            String type = cr.getType(childUri);
            check("provider.get_type", "text/plain".equals(type), "type=" + type);

            // Query children of the tree folder as DocumentFile.findFile would.
            Uri childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, treeId);
            Cursor c = cr.query(childrenUri,
                    new String[] {DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                            DocumentsContract.Document.COLUMN_DISPLAY_NAME},
                    null, null, null);
            boolean found = false;
            if (c != null) {
                while (c.moveToNext()) {
                    if ("godot.txt".equals(c.getString(1))) found = true;
                }
                c.close();
            }
            check("provider.children_list", found, "children of " + treeId);

            // Godot SAFData uses a tree URI with a fragment path; it resolves
            // via findFile/createFile. Test nested directory + file creation.
            Uri subUri = DocumentsContract.createDocument(cr, parentDocUri,
                    DocumentsContract.Document.MIME_TYPE_DIR, "subdir");
            check("provider.create_directory", subUri != null, "uri=" + subUri);
            if (subUri != null) {
                Uri nested = DocumentsContract.createDocument(cr,
                        DocumentsContract.buildDocumentUriUsingTree(treeUri,
                                DocumentsContract.getDocumentId(subUri)),
                        "text/plain", "nested.txt");
                check("provider.create_nested", nested != null, "uri=" + nested);
                if (nested != null) {
                    boolean delNested = DocumentsContract.deleteDocument(cr, nested);
                    check("provider.delete_nested", delNested, "deleted=" + delNested);
                }
                boolean delSub = DocumentsContract.deleteDocument(cr, subUri);
                check("provider.delete_directory", delSub, "deleted=" + delSub);
            }

            Uri renamed = DocumentsContract.renameDocument(cr, childUri, "godot-renamed.txt");
            boolean renameOk = renamed != null
                    && ("godot-renamed.txt".equals(DocumentsContract.getDocumentId(renamed).replaceFirst("^.*/", "")));
            // The document ID is primary:<relative path>; accept either URI form and verify path.
            if (renamed != null) {
                String rid = DocumentsContract.getDocumentId(renamed);
                renameOk = rid.endsWith("/godot-renamed.txt");
            }
            check("provider.rename", renameOk, "renamed=" + renamed);

            boolean deleted = DocumentsContract.deleteDocument(cr,
                    renamed != null ? renamed : childUri);
            check("provider.delete", deleted, "deleted=" + deleted);
            check("provider.delete_gone",
                    !new File(guestDir + "/godot-renamed.txt").exists()
                            && !new File(guestDir + "/godot.txt").exists(),
                    "file should be gone");
        }

        // Path traversal must be rejected by the primary: document mapper.
        Uri bad = FilesProvider.documentUri("primary:../../etc/passwd");
        Cursor bc = cr.query(bad, null, null, null, null);
        check("provider.traversal_empty", bc == null || bc.getCount() == 0,
                "cursor=" + bc);
        if (bc != null) bc.close();
        dir.delete();
    }

    private void testUriGrantDirectPath() throws Exception {
        final int uid = Process.myUid();
        String guestRoot = "/storage/emulated/0";
        String name = "fstest-grant-" + stamp + ".txt";
        JSONObject resp = PortalClient.create(guestRoot, name, "text/plain");
        JSONObject doc = docFor(resp);
        String hostPath = doc.optString("path", "");
        String primaryId = doc.optString("primary_id", "");
        info("grant.created", "path=" + hostPath + " primary_id=" + primaryId);
        check("grant.primary_id_root", ("primary:" + name).equals(primaryId),
                "primary_id=" + primaryId);
        File guestFile = new File(guestRoot, name);
        boolean beforeReadDenied = false;
        try {
            readFile(guestFile);
        } catch (Throwable t) {
            beforeReadDenied = true;
            info("grant.before_read_error", stack(t));
        }
        check("grant.before_grant_denied", beforeReadDenied,
                "file content unexpectedly readable before grant: " + guestFile);

        // A raw filesystem grant must never bypass MediaProvider scoped storage
        // for a normal app; access goes through the picker/provider URI instead.
        boolean stillDenied = false;
        try {
            readFile(guestFile);
        } catch (Throwable t) {
            stillDenied = true;
            info("grant.after_grant_direct_error", stack(t));
        }
        check("grant.direct_path_still_scoped", stillDenied,
                "direct path must stay denied: " + guestFile);

        // Fill the host file through the broker so the provider read is non-trivial.
        ParcelFileDescriptor pfd = PortalClient.openFd(hostPath, "w");
        FileOutputStream out = new FileOutputStream(pfd.getFileDescriptor());
        out.write("grant-provider-ok".getBytes(StandardCharsets.UTF_8));
        out.flush();
        out.close();
        pfd.close();

        Uri providerUri = FilesProvider.documentUri(primaryId);
        boolean providerOk = false;
        try {
            InputStream in = getContentResolver().openInputStream(providerUri);
            String got = new String(readAll(in), StandardCharsets.UTF_8);
            in.close();
            providerOk = "grant-provider-ok".equals(got);
        } catch (Throwable t) {
            info("grant.provider_error", stack(t));
        }
        check("grant.provider_root_open", providerOk, "uri=" + providerUri);

        try {
            PortalClient.delete(hostPath);
        } catch (Throwable t) {
            info("grant.cleanup_error", stack(t));
        }

    }

    private static void writeFile(File file, String text) throws Exception {
        FileOutputStream out = new FileOutputStream(file);
        try {
            out.write(text.getBytes(StandardCharsets.UTF_8));
            out.flush();
        } finally {
            out.close();
        }
    }

    private static String readFile(File file) throws Exception {
        FileInputStream in = new FileInputStream(file);
        try {
            return new String(readAll(in), StandardCharsets.UTF_8);
        } finally {
            in.close();
        }
    }

    private static byte[] readAll(InputStream in) throws Exception {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        byte[] chunk = new byte[4096];
        int n;
        while ((n = in.read(chunk)) > 0) buf.write(chunk, 0, n);
        return buf.toByteArray();
    }
}
