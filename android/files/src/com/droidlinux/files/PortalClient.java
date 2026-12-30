package com.droidlinux.files;

import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.ParcelFileDescriptor;
import android.system.Os;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.FileDescriptor;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/** Client for the host XDG portal file chooser and file descriptor broker. */
final class PortalClient {
    static final String SOCKET = "/data/.droidlinux-wm/portal.sock";
    private static final int RESPONSE_LIMIT = 8 * 1024 * 1024;

    private PortalClient() {}

    private static LocalSocket connect() throws IOException {
        LocalSocket socket = new LocalSocket();
        socket.connect(new LocalSocketAddress(SOCKET, LocalSocketAddress.Namespace.FILESYSTEM));
        socket.setSoTimeout(300000);
        return socket;
    }

    private static void send(LocalSocket socket, JSONObject request) throws IOException {
        OutputStream out = socket.getOutputStream();
        out.write((request.toString() + "\n").getBytes(StandardCharsets.UTF_8));
        out.flush();
    }

    private static JSONObject readResponse(InputStream in) throws IOException {
        ByteArrayOutputStream buf = new ByteArrayOutputStream();
        int c;
        while ((c = in.read()) >= 0) {
            if (c == '\n') break;
            buf.write(c);
            if (buf.size() > RESPONSE_LIMIT) throw new IOException("portal response too large");
        }
        if (buf.size() == 0) throw new IOException("empty portal response");
        try {
            return new JSONObject(new String(buf.toByteArray(), StandardCharsets.UTF_8));
        } catch (Exception e) {
            throw new IOException("invalid portal response", e);
        }
    }

    static JSONObject request(JSONObject request) throws IOException {
        LocalSocket socket = connect();
        try {
            send(socket, request);
            return readResponse(socket.getInputStream());
        } finally {
            try { socket.close(); } catch (Throwable ignored) {}
        }
    }

    static JSONObject pick(String mode, String title, boolean multiple, String suggested)
            throws IOException {
        try {
            JSONObject req = new JSONObject();
            req.put("op", "pick");
            req.put("mode", mode);
            req.put("title", title == null ? "Open File" : title);
            req.put("multiple", multiple);
            if (suggested != null && !suggested.isEmpty()) {
                req.put("suggested_name", suggested);
            }
            JSONObject resp = request(req);
            if (!resp.optBoolean("ok", false) && !resp.optBoolean("cancelled", false)) {
                throw new IOException(resp.optString("error", "picker failed"));
            }
            return resp;
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
    }

    static JSONObject stat(String path) throws IOException {
        try {
            JSONObject req = new JSONObject();
            req.put("op", "stat");
            req.put("path", path);
            return request(req);
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
    }

    static JSONObject list(String path) throws IOException {
        try {
            JSONObject req = new JSONObject();
            req.put("op", "list");
            req.put("path", path);
            return request(req);
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
    }

    static JSONObject create(String parent, String name, String mime) throws IOException {
        try {
            JSONObject req = new JSONObject();
            req.put("op", "create");
            req.put("path", parent);
            req.put("name", name);
            req.put("mime", mime == null ? "" : mime);
            return request(req);
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
    }

    static JSONObject delete(String path) throws IOException {
        try {
            JSONObject req = new JSONObject();
            req.put("op", "delete");
            req.put("path", path);
            return request(req);
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
    }

    static JSONObject rename(String path, String name) throws IOException {
        try {
            JSONObject req = new JSONObject();
            req.put("op", "rename");
            req.put("path", path);
            req.put("name", name);
            return request(req);
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
    }

    static ParcelFileDescriptor openFd(String path, String mode) throws IOException {
        LocalSocket socket = connect();
        try {
            JSONObject req = new JSONObject();
            req.put("op", "open");
            req.put("path", path);
            req.put("mode", mode == null ? "r" : mode);
            send(socket, req);
            JSONObject resp = readResponse(socket.getInputStream());
            if (!resp.optBoolean("ok", false)) {
                throw new IOException(resp.optString("error", "open failed"));
            }
            FileDescriptor[] fds = socket.getAncillaryFileDescriptors();
            if (fds == null || fds.length == 0) {
                throw new IOException("portal did not return a file descriptor");
            }
            ParcelFileDescriptor pfd = ParcelFileDescriptor.dup(fds[0]);
            for (FileDescriptor fd : fds) {
                try { Os.close(fd); } catch (Throwable ignored) {}
            }
            return pfd;
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        } finally {
            try { socket.close(); } catch (Throwable ignored) {}
        }
    }
}
