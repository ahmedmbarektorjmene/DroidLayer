package com.droidlayer.files;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.FileNotFoundException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** ContentProvider backed by host file descriptors selected through the XDG portal. */
public final class FilesProvider extends ContentProvider {
    /** Standard external-storage authority so apps such as Godot can map URIs to paths. */
    public static final String AUTHORITY = "com.android.externalstorage.documents";
    public static final String LEGACY_AUTHORITY = "com.droidlayer.files.documents";
    /** Authority used when building URIs; the test APK overrides this to its temp authority. */
    public static volatile String authority = AUTHORITY;
    private static final String STORAGE_PREFIX = "/storage/emulated/0";
    private static final String[] DEFAULT_PROJECTION = new String[] {
        Document.COLUMN_DOCUMENT_ID,
        Document.COLUMN_MIME_TYPE,
        Document.COLUMN_DISPLAY_NAME,
        Document.COLUMN_LAST_MODIFIED,
        Document.COLUMN_FLAGS,
        Document.COLUMN_SIZE,
    };

    public static String encodePath(String path) {
        return Base64.encodeToString(path.getBytes(StandardCharsets.UTF_8),
                Base64.URL_SAFE | Base64.NO_WRAP | Base64.NO_PADDING);
    }

    public static String decodePath(String id) {
        byte[] bytes = Base64.decode(id, Base64.URL_SAFE | Base64.NO_WRAP | Base64.NO_PADDING);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    public static String documentIdForDoc(JSONObject doc) {
        if (doc != null && doc.has("primary_id") && !doc.isNull("primary_id")) {
            String primary = doc.optString("primary_id", "");
            if (!primary.isEmpty()) return primary;
        }
        return encodePath(doc == null ? "" : doc.optString("path", ""));
    }

    public static Uri documentUri(String documentId) {
        return DocumentsContract.buildDocumentUri(authority, documentId);
    }

    public static Uri treeUri(String documentId) {
        return DocumentsContract.buildTreeDocumentUri(authority, documentId);
    }

    public static Uri documentUriForDoc(JSONObject doc) {
        return documentUri(documentIdForDoc(doc));
    }

    public static Uri treeUriForDoc(JSONObject doc) {
        return treeUri(documentIdForDoc(doc));
    }

    public static Uri documentUriForParent(Uri parent, JSONObject doc) {
        String id = documentIdForDoc(doc);
        List<String> segs = parent.getPathSegments();
        if (segs != null && !segs.isEmpty() && "tree".equals(segs.get(0))) {
            return DocumentsContract.buildDocumentUriUsingTree(parent, id);
        }
        return DocumentsContract.buildDocumentUri(authority, id);
    }

    private static String documentIdFromUri(Uri uri) throws FileNotFoundException {
        List<String> segs = uri.getPathSegments();
        if (segs == null || segs.isEmpty()) throw new FileNotFoundException("missing document id");
        String last = segs.get(segs.size() - 1);
        if ("children".equals(last) || "search".equals(last)) {
            if (segs.size() < 2) throw new FileNotFoundException("missing parent id");
            return segs.get(segs.size() - 2);
        } else if ("document".equals(last) || "tree".equals(last)) {
            throw new FileNotFoundException("missing document id");
        }
        return last;
    }

    private static String pathForDocumentId(String id) throws FileNotFoundException {
        if (id.startsWith("primary:")) {
            String rel = id.substring("primary:".length());
            if (rel.startsWith("/") || rel.indexOf('\0') >= 0) {
                throw new FileNotFoundException("invalid storage document id");
            }
            if (rel.isEmpty()) return STORAGE_PREFIX;
            String[] parts = rel.split("/", -1);
            for (String part : parts) {
                if (part.isEmpty() || ".".equals(part) || "..".equals(part)) {
                    throw new FileNotFoundException("invalid storage document id");
                }
            }
            return STORAGE_PREFIX + "/" + rel;
        }
        try {
            return decodePath(id);
        } catch (Throwable t) {
            throw new FileNotFoundException("invalid document id");
        }
    }

    private static String docPathFromUri(Uri uri) throws FileNotFoundException {
        return pathForDocumentId(documentIdFromUri(uri));
    }

    private static boolean isChildrenUri(Uri uri) {
        List<String> segs = uri.getPathSegments();
        return segs != null && !segs.isEmpty()
                && "children".equals(segs.get(segs.size() - 1));
    }

    private static boolean isTreeUri(Uri uri) {
        List<String> segs = uri.getPathSegments();
        return segs != null && !segs.isEmpty() && "tree".equals(segs.get(0));
    }

    /** Enforce Android URI grants; direct host broker access is also peer-checked. */
    private void enforce(Uri uri, int modeFlags) {
        int uid = Binder.getCallingUid();
        if (uid == Process.myUid()) return;
        int pid = Binder.getCallingPid();
        if (getContext().checkUriPermission(uri, pid, uid, modeFlags)
                != PackageManager.PERMISSION_GRANTED) {
            throw new SecurityException("no URI permission for " + uri);
        }
    }

    private static JSONObject checked(JSONObject resp) throws FileNotFoundException {
        if (resp == null || !resp.optBoolean("ok", false)) {
            throw new FileNotFoundException(resp == null ? "broker error"
                    : resp.optString("error", "broker error"));
        }
        return resp;
    }

    private static void addDocRow(MatrixCursor cursor, JSONObject doc, String[] cols) {
        String id = documentIdForDoc(doc);
        boolean dir = doc.optBoolean("is_dir", false);
        String mime = doc.optString("mime",
                dir ? Document.MIME_TYPE_DIR : "application/octet-stream");
        int flags = dir ? Document.FLAG_DIR_SUPPORTS_CREATE
                : (Document.FLAG_SUPPORTS_WRITE | Document.FLAG_SUPPORTS_DELETE
                        | Document.FLAG_SUPPORTS_RENAME);
        Object[] row = new Object[cols.length];
        for (int i = 0; i < cols.length; i++) {
            String c = cols[i];
            if (Document.COLUMN_DOCUMENT_ID.equals(c)) row[i] = id;
            else if (Document.COLUMN_DISPLAY_NAME.equals(c)) row[i] = doc.optString("name", "");
            else if (Document.COLUMN_MIME_TYPE.equals(c)) row[i] = mime;
            else if (Document.COLUMN_SIZE.equals(c)) row[i] = doc.optLong("size", 0);
            else if (Document.COLUMN_LAST_MODIFIED.equals(c)) row[i] = doc.optLong("mtime_ms", 0);
            else if (Document.COLUMN_FLAGS.equals(c)) row[i] = flags;
            else row[i] = null;
        }
        cursor.addRow(row);
    }

    @Override public boolean onCreate() {
        return true;
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs,
            String sortOrder) {
        enforce(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        String[] cols = projection == null ? DEFAULT_PROJECTION : projection;
        MatrixCursor cursor = new MatrixCursor(cols);
        try {
            String path = docPathFromUri(uri);
            if (isChildrenUri(uri)) {
                JSONObject resp = checked(PortalClient.list(path));
                JSONArray docs = resp.optJSONArray("documents");
                if (docs != null) {
                    for (int i = 0; i < docs.length(); i++) {
                        JSONObject d = docs.optJSONObject(i);
                        if (d != null) addDocRow(cursor, d, cols);
                    }
                }
            } else {
                JSONObject resp = checked(PortalClient.stat(path));
                JSONObject doc = resp.optJSONObject("doc");
                if (doc != null) addDocRow(cursor, doc, cols);
            }
        } catch (Throwable t) {
            // Return an empty cursor for missing/unreadable entries, matching
            // the DocumentsProvider contract.
        }
        return cursor;
    }

    @Override
    public String getType(Uri uri) {
        try {
            enforce(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            if (isChildrenUri(uri)) return Document.MIME_TYPE_DIR;
            String path = docPathFromUri(uri);
            JSONObject resp = checked(PortalClient.stat(path));
            JSONObject doc = resp.optJSONObject("doc");
            if (doc != null) return doc.optString("mime", "application/octet-stream");
        } catch (Throwable ignored) {}
        return "application/octet-stream";
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        try {
            boolean write = mode != null && (mode.contains("w") || mode.contains("a") || mode.contains("+"));
            boolean read = mode == null || mode.contains("r") || mode.contains("+");
            if (write) enforce(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            if (read) enforce(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            String path = docPathFromUri(uri);
            return PortalClient.openFd(path, mode);
        } catch (FileNotFoundException e) {
            throw e;
        } catch (Throwable t) {
            throw new FileNotFoundException(String.valueOf(t));
        }
    }

    @Override
    public AssetFileDescriptor openAssetFile(Uri uri, String mode) throws FileNotFoundException {
        ParcelFileDescriptor pfd = openFile(uri, mode);
        return new AssetFileDescriptor(pfd, 0, AssetFileDescriptor.UNKNOWN_LENGTH);
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        try {
            enforce(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            String path = docPathFromUri(uri);
            PortalClient.delete(path);
            return 1;
        } catch (Throwable t) {
            return 0;
        }
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public Bundle call(String method, String arg, Bundle extras) {
        Bundle out = new Bundle();
        try {
            Uri uri = extras == null ? null : (Uri) extras.getParcelable("uri");
            if ("android:createDocument".equals(method)
                    || "android:deleteDocument".equals(method)
                    || "android:renameDocument".equals(method)) {
                if (uri != null) enforce(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            } else if ("android:isChildDocument".equals(method) && uri != null) {
                enforce(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            }
            if ("android:createDocument".equals(method)) {
                if (uri == null) return out;
                String parent = docPathFromUri(uri);
                String name = extras.getString("_display_name", arg == null ? "" : arg);
                String mime = extras.getString("mime_type", "");
                JSONObject resp = checked(PortalClient.create(parent, name, mime));
                JSONObject doc = resp.optJSONObject("doc");
                if (doc != null) {
                    out.putParcelable("uri", documentUriForParent(uri, doc));
                }
                return out;
            }
            if ("android:deleteDocument".equals(method)) {
                if (uri != null) PortalClient.delete(docPathFromUri(uri));
                return out;
            }
            if ("android:renameDocument".equals(method)) {
                if (uri == null) return out;
                String name = extras.getString("_display_name", arg == null ? "" : arg);
                JSONObject resp = checked(PortalClient.rename(docPathFromUri(uri), name));
                JSONObject doc = resp.optJSONObject("doc");
                if (doc != null) {
                    out.putParcelable("uri", documentUriForParent(uri, doc));
                }
                return out;
            }
            if ("android:isChildDocument".equals(method)) {
                Uri parent = uri;
                Uri child = extras == null ? null
                        : (Uri) extras.getParcelable("android.content.extra.TARGET_URI");
                boolean result = false;
                if (parent != null && child != null) {
                    String pp = docPathFromUri(parent);
                    String cp = docPathFromUri(child);
                    result = cp.startsWith(pp.endsWith("/") ? pp : pp + "/");
                }
                out.putBoolean("result", result);
                return out;
            }
        } catch (Throwable ignored) {}
        return super.call(method, arg, extras);
    }
}
