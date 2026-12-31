//! Host-side XDG desktop portal file chooser and file-descriptor broker.
//!
//! The guest picker app never receives direct access to arbitrary host paths.
//! It asks this broker to show the native Linux file dialog and receives only
//! the selected paths plus read/write file descriptors passed over SCM_RIGHTS.
//! Android scoped storage therefore remains enforced while the picker is the
//! native desktop dialog.

use droidlinux_sandbox::storage;
use serde_json::{Value as JsonValue, json};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn start(dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join("portal.sock");
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    let listener =
        UnixListener::bind(&path).map_err(|e| format!("bind {}: {e}", path.display()))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o666));
    let thread_path = path.clone();
    std::thread::Builder::new()
        .name("portal-bridge".into())
        .stack_size(256 * 1024)
        .spawn(move || accept_loop(listener, thread_path))
        .map_err(|e| format!("spawn portal bridge: {e}"))?;
    Ok(path)
}

fn accept_loop(listener: UnixListener, _path: PathBuf) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        if !peer_allowed(&stream) {
            continue;
        }
        std::thread::Builder::new()
            .name("portal-client".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                if let Err(e) = handle_client(stream) {
                    // Best effort: the client may already have disconnected.
                    let _ = e;
                }
            })
            .ok();
    }
}

/// Restrict the broker to the picker app process (and the host daemon's own
/// process for unit tests). The socket lives on a shared /data directory, so
/// filesystem mode alone is not an authorization boundary between Android
/// apps; peer credentials plus the process command line are.
fn peer_allowed(stream: &UnixStream) -> bool {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    if rc != 0 {
        return false;
    }
    if cred.pid as u32 == std::process::id() {
        return true;
    }
    let Ok(raw) = fs::read(format!("/proc/{}/cmdline", cred.pid)) else {
        return false;
    };
    let first = raw.split(|b| *b == 0).next().unwrap_or(&[]);
    let name = String::from_utf8_lossy(first);
    name == "com.droidlinux.files"
        || name.starts_with("com.droidlinux.files:")
        || name == "com.droidlinux.fstest"
}

fn handle_client(mut stream: UnixStream) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(30)));
    let mut line = String::new();
    {
        let mut reader = BufReader::new(&stream);
        reader
            .read_line(&mut line)
            .map_err(|e| format!("read request: {e}"))?;
    }
    let req: JsonValue =
        serde_json::from_str(line.trim()).map_err(|e| format!("invalid request: {e}"))?;
    let op = req.get("op").and_then(|v| v.as_str()).unwrap_or("");
    match op {
        "pick" => {
            let mode = req.get("mode").and_then(|v| v.as_str()).unwrap_or("open");
            let title = req
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Open File");
            let multiple = req
                .get("multiple")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let suggested = req.get("suggested_name").and_then(|v| v.as_str());
            match pick_file(mode, title, multiple, suggested) {
                Ok(PickResult::Selected(paths)) => {
                    let mut docs = Vec::new();
                    for p in &paths {
                        if mode == "save" {
                            if let Ok(f) = OpenOptions::new().write(true).create(true).open(p) {
                                drop(f);
                            }
                        }
                        if let Ok(obj) = doc_json(p) {
                            docs.push(obj);
                        }
                    }
                    let path_strings: Vec<String> = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    write_json(
                        &mut stream,
                        &json!({"ok": true, "paths": path_strings, "documents": docs}),
                    )
                }
                Ok(PickResult::Cancelled) => {
                    write_json(&mut stream, &json!({"ok": false, "cancelled": true}))
                }
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        "open" => {
            let raw = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let mode = req.get("mode").and_then(|v| v.as_str()).unwrap_or("r");
            match open_request(raw, mode) {
                Ok(file) => {
                    let fd = file.as_raw_fd();
                    let body = format!("{}\n", json!({"ok": true}));
                    let r = send_response(&stream, body.as_bytes(), Some(fd));
                    drop(file);
                    r
                }
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        "stat" => {
            let raw = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
            match safe_path(raw) {
                Ok(path) => match doc_json(&path) {
                    Ok(doc) => write_json(&mut stream, &json!({"ok": true, "doc": doc})),
                    Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
                },
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        "list" => {
            let raw = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
            match list_request(raw) {
                Ok(docs) => write_json(&mut stream, &json!({"ok": true, "documents": docs})),
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        "create" => {
            let raw = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let name = req.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let mime = req.get("mime").and_then(|v| v.as_str()).unwrap_or("");
            match create_request(raw, name, mime) {
                Ok(doc) => write_json(&mut stream, &json!({"ok": true, "doc": doc})),
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        "delete" => {
            let raw = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
            match delete_request(raw) {
                Ok(()) => write_json(&mut stream, &json!({"ok": true})),
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        "rename" => {
            let raw = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let name = req.get("name").and_then(|v| v.as_str()).unwrap_or("");
            match rename_request(raw, name) {
                Ok(doc) => write_json(&mut stream, &json!({"ok": true, "doc": doc})),
                Err(e) => write_json(&mut stream, &json!({"ok": false, "error": e})),
            }
        }
        _ => write_json(
            &mut stream,
            &json!({"ok": false, "error": "unknown operation"}),
        ),
    }
}

fn write_json(stream: &mut UnixStream, value: &JsonValue) -> Result<(), String> {
    let mut body = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    body.push(b'\n');
    stream
        .write_all(&body)
        .map_err(|e| format!("write response: {e}"))
}

fn unsafe_path_component(path: &Path) -> bool {
    path == Path::new("/root") || path.starts_with("/root")
}

fn host_home() -> Option<PathBuf> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    HOME.get_or_init(|| {
        let raw = std::env::var_os("HOME")?;
        let path = fs::canonicalize(&raw).unwrap_or_else(|_| PathBuf::from(raw));
        if unsafe_path_component(&path) {
            return None;
        }
        Some(path)
    })
    .clone()
}

fn primary_id_for(path: &Path) -> Option<String> {
    let home = host_home()?;
    if path == home {
        return Some("primary:".into());
    }
    let rel = path.strip_prefix(&home).ok()?;
    let mut host_rel = String::new();
    for component in rel.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        if !host_rel.is_empty() {
            host_rel.push('/');
        }
        host_rel.push_str(&part.to_string_lossy());
    }
    let guest_rel = storage::host_to_guest_rel(&host_rel);
    Some(format!("primary:{guest_rel}"))
}

fn guest_storage_logical(raw: &str) -> Result<Option<String>, String> {
    if raw == "/storage/emulated/0" || raw == "/storage/emulated/0/" {
        return Ok(Some(String::new()));
    }
    let Some(rest) = raw.strip_prefix("/storage/emulated/0/") else {
        return Ok(None);
    };
    let mut logical = String::new();
    for component in Path::new(rest).components() {
        match component {
            Component::Normal(part) => {
                if !logical.is_empty() {
                    logical.push('/');
                }
                logical.push_str(&part.to_string_lossy());
            }
            _ => return Err("invalid storage path".into()),
        }
    }
    Ok(Some(logical))
}

/// Resolve a client-supplied path, rejecting relative paths and anything under
/// /root. Existing paths are canonicalized so symlinks cannot escape to /root;
/// non-existing save targets are checked through their canonical parent.
/// Guest document paths under /storage/emulated/0 map to the host home and are
/// confined to it.
fn safe_path(raw: &str) -> Result<PathBuf, String> {
    let (p, under_home) = if let Some(home) = host_home() {
        if let Some(logical) = guest_storage_logical(raw)? {
            let rel = storage::guest_to_host_rel(&logical)
                .ok_or_else(|| "invalid storage path".to_string())?;
            let mapped = home.join(rel);
            (mapped, true)
        } else {
            (PathBuf::from(raw), false)
        }
    } else {
        (PathBuf::from(raw), false)
    };
    if !p.is_absolute() {
        return Err("path must be absolute".into());
    }
    if unsafe_path_component(&p) {
        return Err("access to /root is not allowed".into());
    }
    if let Ok(real) = fs::canonicalize(&p) {
        if unsafe_path_component(&real) {
            return Err("access to /root is not allowed".into());
        }
        if under_home {
            let home = host_home().ok_or_else(|| "host home unavailable".to_string())?;
            if !real.starts_with(&home) {
                return Err("path escapes shared storage".into());
            }
        }
        return Ok(p);
    }
    let Some(parent) = p.parent() else {
        return Err("path has no parent".into());
    };
    let real_parent = fs::canonicalize(parent).map_err(|e| format!("resolve parent: {e}"))?;
    if unsafe_path_component(&real_parent) {
        return Err("access to /root is not allowed".into());
    }
    if under_home {
        let home = host_home().ok_or_else(|| "host home unavailable".to_string())?;
        if !real_parent.starts_with(&home) {
            return Err("path escapes shared storage".into());
        }
    }
    p.file_name()
        .ok_or_else(|| "path has no file name".to_string())?;
    Ok(p)
}

fn open_request(raw: &str, mode: &str) -> Result<std::fs::File, String> {
    let path = safe_path(raw)?;
    let mut opts = OpenOptions::new();
    let wants_w = mode.contains('w') || mode.contains('a');
    let wants_rw = mode.contains('+');
    if wants_w || wants_rw {
        opts.write(true);
    } else {
        opts.read(true);
    }
    if wants_rw {
        opts.read(true);
    }
    if mode.contains('w') || mode.contains('a') {
        opts.create(true);
    }
    if mode.contains('w') {
        opts.truncate(true);
    }
    if mode.contains('a') {
        opts.append(true);
    }
    opts.open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))
}

fn mime_for(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "vnd.android.document/directory".into();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "txt" | "log" | "md" | "rst" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "application/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "gz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "apk" => "application/vnd.android.package-archive",
        "epub" => "application/epub+zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

fn doc_json(path: &Path) -> Result<JsonValue, String> {
    let md = fs::metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
    let primary_id = primary_id_for(path);
    let guest_name = primary_id
        .as_deref()
        .and_then(|id| id.strip_prefix("primary:"))
        .and_then(|rel| rel.rsplit('/').next())
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let name = guest_name.unwrap_or_else(|| {
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string()
    });
    let mtime_ms = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(json!({
        "path": path.to_string_lossy(),
        "primary_id": primary_id,
        "name": name,
        "is_dir": md.is_dir(),
        "size": md.len(),
        "mtime_ms": mtime_ms,
        "mime": mime_for(path, md.is_dir()),
    }))
}

fn list_request(raw: &str) -> Result<Vec<JsonValue>, String> {
    let path = safe_path(raw)?;
    let home = host_home();
    let is_home_root = home.as_ref().is_some_and(|home| {
        path == *home
            || fs::canonicalize(&path)
                .ok()
                .is_some_and(|real| real == *home)
    });
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    if is_home_root {
        let home = home.as_ref().unwrap();
        let read = fs::read_dir(home).map_err(|e| format!("read_dir {}: {e}", home.display()))?;
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if storage::hidden_host_root_name(&name) {
                continue;
            }
            entries.push((name, entry.path()));
        }
        for alias in storage::ALIASES {
            let target = home.join(alias.host);
            if target.exists() {
                entries.push((alias.guest.to_string(), target));
            }
        }
    } else {
        let read = fs::read_dir(&path).map_err(|e| format!("read_dir {}: {e}", path.display()))?;
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            entries.push((name, entry.path()));
        }
    }
    entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    let mut out = Vec::new();
    for (name, p) in entries {
        if let Ok(mut doc) = doc_json(&p) {
            doc["name"] = json!(name);
            out.push(doc);
        }
    }
    Ok(out)
}

fn safe_child_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err("invalid file name".into());
    }
    Ok(())
}

fn guest_child_path(parent_logical: &str, name: &str) -> Result<PathBuf, String> {
    let child_logical = if parent_logical.is_empty() {
        name.to_string()
    } else {
        format!("{parent_logical}/{name}")
    };
    let rel = storage::guest_to_host_rel(&child_logical)
        .ok_or_else(|| "invalid storage path".to_string())?;
    let home = host_home().ok_or_else(|| "host home unavailable".to_string())?;
    Ok(home.join(rel))
}

fn create_request(raw_parent: &str, name: &str, mime: &str) -> Result<JsonValue, String> {
    safe_child_name(name)?;
    let parent = safe_path(raw_parent)?;
    let child = if let Some(parent_logical) = guest_storage_logical(raw_parent)? {
        guest_child_path(&parent_logical, name)?
    } else {
        parent.join(name)
    };
    let child = safe_path(&child.to_string_lossy())?;
    if mime == "vnd.android.document/directory" {
        fs::create_dir(&child).map_err(|e| format!("create directory: {e}"))?;
    } else {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&child)
            .map_err(|e| format!("create file: {e}"))?;
    }
    doc_json(&child)
}

fn delete_request(raw: &str) -> Result<(), String> {
    let path = safe_path(raw)?;
    let md = fs::symlink_metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
    if md.is_dir() {
        fs::remove_dir_all(&path).map_err(|e| format!("remove directory: {e}"))
    } else {
        fs::remove_file(&path).map_err(|e| format!("remove file: {e}"))
    }
}

fn rename_request(raw: &str, new_name: &str) -> Result<JsonValue, String> {
    safe_child_name(new_name)?;
    let path = safe_path(raw)?;
    let dest = if let Some(logical) = guest_storage_logical(raw)? {
        if logical.is_empty() {
            return Err("cannot rename storage root".into());
        }
        let parent_logical = match logical.rsplit_once('/') {
            Some((parent, _)) => parent,
            None => "",
        };
        guest_child_path(parent_logical, new_name)?
    } else {
        let parent = path
            .parent()
            .ok_or_else(|| "path has no parent".to_string())?;
        parent.join(new_name)
    };
    let dest = safe_path(&dest.to_string_lossy())?;
    fs::rename(&path, &dest).map_err(|e| format!("rename: {e}"))?;
    doc_json(&dest)
}

enum PickResult {
    Selected(Vec<PathBuf>),
    Cancelled,
}

fn pick_file(
    mode: &str,
    title: &str,
    multiple: bool,
    suggested_name: Option<&str>,
) -> Result<PickResult, String> {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    let conn = Connection::session().map_err(|e| format!("connect session bus: {e}"))?;
    let proxy = Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )
    .map_err(|e| format!("portal FileChooser proxy: {e}"))?;

    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let token = format!("droidlinux{}_{}", std::process::id(), seq);
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("modal", Value::from(true));
    if mode == "directory" {
        options.insert("directory", Value::from(true));
    } else if mode != "save" && multiple {
        options.insert("multiple", Value::from(true));
    }
    if let Some(name) = suggested_name {
        if !name.is_empty() {
            options.insert("current_name", Value::from(name));
        }
    }
    let method = if mode == "save" {
        "SaveFile"
    } else {
        "OpenFile"
    };
    let handle: OwnedObjectPath = proxy
        .call(method, &("", title, options))
        .map_err(|e| format!("FileChooser.{method}: {e}"))?;
    let request = Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        handle.as_str(),
        "org.freedesktop.portal.Request",
    )
    .map_err(|e| format!("portal Request proxy: {e}"))?;
    let mut signals = request
        .receive_signal("Response")
        .map_err(|e| format!("listen portal Response: {e}"))?;
    let msg = signals
        .next()
        .ok_or_else(|| "portal request closed without response".to_string())?;
    let body = msg.body();
    let (code, results): (u32, HashMap<String, OwnedValue>) = body
        .deserialize()
        .map_err(|e| format!("decode portal Response: {e}"))?;
    if code != 0 {
        return Ok(PickResult::Cancelled);
    }
    let mut paths = Vec::new();
    if let Some(uris) = results.get("uris") {
        if let Value::Array(arr) = &**uris {
            for item in arr.iter() {
                let Value::Str(uri) = item else {
                    continue;
                };
                let path = file_uri_to_path(uri)?;
                let checked = safe_path(&path.to_string_lossy())?;
                paths.push(checked);
            }
        }
    }
    if paths.is_empty() {
        return Ok(PickResult::Cancelled);
    }
    Ok(PickResult::Selected(paths))
}

fn file_uri_to_path(uri: &str) -> Result<PathBuf, String> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or_else(|| format!("unsupported portal URI: {uri}"))?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let raw = &rest[..end];
    let mut bytes = Vec::with_capacity(raw.len());
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                bytes.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    if !bytes.starts_with(b"/") {
        return Err(format!("portal URI is not absolute: {uri}"));
    }
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

fn send_response(stream: &UnixStream, body: &[u8], fd: Option<RawFd>) -> Result<(), String> {
    let mut iov = libc::iovec {
        iov_base: body.as_ptr() as *mut libc::c_void,
        iov_len: body.len(),
    };
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    let mut cmsg_buf: Vec<u8> = Vec::new();
    if let Some(fd) = fd {
        let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
        cmsg_buf.resize(space, 0);
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = space as _;
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            if cmsg.is_null() {
                return Err("CMSG_FIRSTHDR failed".into());
            }
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
            std::ptr::copy_nonoverlapping(
                &fd as *const RawFd as *const u8,
                libc::CMSG_DATA(cmsg),
                std::mem::size_of::<RawFd>(),
            );
        }
    }
    let r = unsafe { libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) };
    if r < 0 {
        return Err(format!("sendmsg: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_uris_including_percent_escapes() {
        assert_eq!(
            file_uri_to_path("file:///home/user/My%20File.txt").unwrap(),
            PathBuf::from("/home/user/My File.txt")
        );
        assert_eq!(
            file_uri_to_path("file://localhost/tmp/a%23b").unwrap(),
            PathBuf::from("/tmp/a#b")
        );
        assert!(file_uri_to_path("https://example.com/x").is_err());
    }

    #[test]
    fn rejects_root_paths_and_relative_paths() {
        assert!(safe_path("/root/secret").is_err());
        assert!(safe_path("relative/file").is_err());
        assert!(safe_path("/tmp").is_ok());
    }

    #[test]
    fn parses_guest_storage_paths() {
        assert_eq!(
            guest_storage_logical("/storage/emulated/0").unwrap(),
            Some(String::new())
        );
        assert_eq!(
            guest_storage_logical("/storage/emulated/0/Download/a.txt").unwrap(),
            Some("Download/a.txt".into())
        );
        assert!(guest_storage_logical("/storage/emulated/0/../root").is_err());
        assert!(guest_storage_logical("/home/user/file").unwrap().is_none());
    }

    #[test]
    fn maps_common_mime_types() {
        assert_eq!(mime_for(Path::new("/x/a.pdf"), false), "application/pdf");
        assert_eq!(
            mime_for(Path::new("/x/dir"), true),
            "vnd.android.document/directory"
        );
    }

    #[test]
    fn bridge_serves_stat_list_and_fd() {
        let dir =
            std::env::temp_dir().join(format!("droidlinux-portal-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("hello.txt");
        fs::write(&file, b"hello portal").unwrap();
        let sock = start(&dir).unwrap();
        let mut stream = UnixStream::connect(&sock).unwrap();
        let req = json!({"op": "open", "path": file.to_string_lossy(), "mode": "r"});
        stream.write_all(format!("{}\n", req).as_bytes()).unwrap();
        let mut buf = [0u8; 512];
        let mut iov = libc::iovec {
            iov_base: buf.as_mut_ptr() as *mut libc::c_void,
            iov_len: buf.len(),
        };
        let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
        let mut cmsg_buf = vec![0u8; space];
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = space as _;
        let n = unsafe { libc::recvmsg(stream.as_raw_fd(), &mut msg, 0) };
        assert!(n > 0, "recvmsg failed: {}", std::io::Error::last_os_error());
        let text = String::from_utf8_lossy(&buf[..n as usize]);
        assert!(text.contains("\"ok\":true"), "{text}");
        let mut got_fd: RawFd = -1;
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            if !cmsg.is_null() && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                std::ptr::copy_nonoverlapping(
                    libc::CMSG_DATA(cmsg),
                    &mut got_fd as *mut RawFd as *mut u8,
                    std::mem::size_of::<RawFd>(),
                );
            }
        }
        assert!(got_fd >= 0, "no fd received");
        let mut content = [0u8; 12];
        let r = unsafe { libc::read(got_fd, content.as_mut_ptr() as *mut _, content.len()) };
        unsafe { libc::close(got_fd) };
        assert_eq!(r, 12);
        assert_eq!(&content, b"hello portal");
        let _ = fs::remove_dir_all(&dir);
    }
}
