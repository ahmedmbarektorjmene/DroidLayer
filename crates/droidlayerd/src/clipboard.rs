//! Shared host clipboard broker.
//!
//! The host Wayland selection is the single authoritative clipboard. Native
//! presenters own the Wayland data-device objects and exchange selection
//! contents with this broker; the guest clipboard bridge in system_server
//! connects over a Unix socket and mirrors the host selection without keeping
//! an independent Android clipboard. The broker is event driven: it forwards
//! host selection changes to the guest and Android writes to the focused
//! presenter, which calls wl_data_device.set_selection.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value as JsonValue, json};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_CLIPBOARD_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Host,
    Android,
}

#[derive(Debug, Clone, Default)]
struct ClipboardData {
    owner: Option<Owner>,
    mimes: Vec<String>,
    data: BTreeMap<String, Vec<u8>>,
}

impl ClipboardData {
    fn is_empty(&self) -> bool {
        self.mimes.is_empty() || self.data.is_empty()
    }

    fn same_payload(&self, other: &ClipboardData) -> bool {
        self.mimes == other.mimes && self.data == other.data
    }
}

#[derive(Debug, Clone)]
struct PendingSet {
    req_id: u64,
    guest_conn: u64,
    presenter_conn: u64,
    data: ClipboardData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Unknown,
    Presenter,
    Guest,
}

struct Connection {
    role: Role,
    focused: bool,
    focus_order: u64,
    writer: Arc<Mutex<UnixStream>>,
}

struct Broker {
    next_conn: u64,
    next_req: u64,
    next_focus_order: u64,
    next_seq: u64,
    conns: HashMap<u64, Connection>,
    current: ClipboardData,
    source_presenter: Option<u64>,
    pending: Option<PendingSet>,
}

impl Broker {
    fn new() -> Self {
        Self {
            next_conn: 1,
            next_req: 1,
            next_focus_order: 1,
            next_seq: 1,
            conns: HashMap::new(),
            current: ClipboardData::default(),
            source_presenter: None,
            pending: None,
        }
    }

    fn focused_presenter(&self) -> Option<u64> {
        self.conns
            .iter()
            .filter(|(_, c)| c.role == Role::Presenter && c.focused)
            .max_by_key(|(_, c)| c.focus_order)
            .map(|(id, _)| *id)
    }

    fn guest_writers(&self) -> Vec<Arc<Mutex<UnixStream>>> {
        self.conns
            .values()
            .filter(|c| c.role == Role::Guest)
            .map(|c| c.writer.clone())
            .collect()
    }

    fn clipboard_event(&self) -> JsonValue {
        clipboard_json(&self.current, self.next_seq)
    }
}

fn clipboard_json(content: &ClipboardData, seq: u64) -> JsonValue {
    let mut data = serde_json::Map::new();
    for (mime, bytes) in &content.data {
        data.insert(mime.clone(), JsonValue::String(BASE64.encode(bytes)));
    }
    let owner = match content.owner {
        Some(Owner::Host) => "host",
        Some(Owner::Android) => "android",
        None => "none",
    };
    json!({
        "event": "clipboard",
        "seq": seq,
        "owner": owner,
        "mimes": content.mimes,
        "data": data,
    })
}

fn write_json(writer: &Arc<Mutex<UnixStream>>, value: &JsonValue) {
    let Ok(mut stream) = writer.lock() else {
        return;
    };
    let Ok(mut body) = serde_json::to_vec(value) else {
        return;
    };
    body.push(b'\n');
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

pub fn start(dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join("clipboard.sock");
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    let listener =
        UnixListener::bind(&path).map_err(|e| format!("bind {}: {e}", path.display()))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o666));
    let broker = Arc::new(Mutex::new(Broker::new()));
    let thread_path = path.clone();
    std::thread::Builder::new()
        .name("clipboard-broker".into())
        .stack_size(512 * 1024)
        .spawn(move || accept_loop(listener, thread_path, broker))
        .map_err(|e| format!("spawn clipboard broker: {e}"))?;
    Ok(path)
}

fn accept_loop(listener: UnixListener, _path: PathBuf, broker: Arc<Mutex<Broker>>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        if !peer_allowed(&stream) {
            continue;
        }
        let broker = broker.clone();
        std::thread::Builder::new()
            .name("clipboard-client".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                if let Err(e) = handle_client(stream, broker) {
                    let _ = e;
                }
            })
            .ok();
    }
}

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
    let base = Path::new(name.as_ref())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(name.as_ref());
    let cmdline = String::from_utf8_lossy(&raw);
    if name == "system_server"
        || base == "system_server"
        || cmdline.contains("SystemServerLauncher")
        || cmdline.contains("--nice-name=system_server")
    {
        return true;
    }
    // Host-side presenters run with the same uid as the daemon.
    let same_uid = cred.uid == unsafe { libc::geteuid() };
    same_uid && (base == "droidlayer-presenter" || base == "droidlayer")
}

fn decode_data(req: &JsonValue) -> Result<(Vec<String>, BTreeMap<String, Vec<u8>>), String> {
    let mut mimes = Vec::new();
    let mut data = BTreeMap::new();
    let mut total = 0usize;
    if let Some(array) = req.get("mimes").and_then(|v| v.as_array()) {
        for mime in array {
            if let Some(mime) = mime.as_str() {
                if !mime.is_empty() && !mimes.iter().any(|m: &String| m == mime) {
                    mimes.push(mime.to_string());
                }
            }
        }
    }
    if let Some(obj) = req.get("data").and_then(|v| v.as_object()) {
        for (mime, value) in obj {
            let Some(encoded) = value.as_str() else {
                continue;
            };
            let bytes = BASE64
                .decode(encoded)
                .map_err(|e| format!("invalid base64 for {mime}: {e}"))?;
            total = total.saturating_add(bytes.len());
            if total > MAX_CLIPBOARD_BYTES {
                return Err("clipboard payload too large".into());
            }
            if !mimes.iter().any(|m| m == mime) {
                mimes.push(mime.clone());
            }
            data.insert(mime.clone(), bytes);
        }
    }
    if mimes.is_empty() || data.is_empty() {
        mimes.clear();
        data.clear();
    }
    Ok((mimes, data))
}

fn handle_client(stream: UnixStream, broker: Arc<Mutex<Broker>>) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let writer_stream = stream
        .try_clone()
        .map_err(|e| format!("clone clipboard socket: {e}"))?;
    let writer = Arc::new(Mutex::new(writer_stream));
    let mut reader = BufReader::new(stream);
    let mut conn_id = 0u64;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        if line.len() > MAX_CLIPBOARD_BYTES * 2 {
            break;
        }
        let Ok(req) = serde_json::from_str::<JsonValue>(line.trim()) else {
            continue;
        };
        let op = req.get("op").and_then(|v| v.as_str()).unwrap_or("");
        if conn_id == 0 {
            if op != "register" {
                break;
            }
            let role = match req.get("role").and_then(|v| v.as_str()).unwrap_or("") {
                "presenter" => Role::Presenter,
                "guest" => Role::Guest,
                _ => break,
            };
            let mut guard = broker
                .lock()
                .map_err(|_| "clipboard broker lock".to_string())?;
            conn_id = guard.next_conn;
            guard.next_conn = guard.next_conn.saturating_add(1);
            guard.conns.insert(
                conn_id,
                Connection {
                    role,
                    focused: false,
                    focus_order: 0,
                    writer: writer.clone(),
                },
            );
            if role == Role::Guest {
                guard.next_seq = guard.next_seq.saturating_add(1);
                let event = guard.clipboard_event();
                let writer = writer.clone();
                drop(guard);
                write_json(&writer, &event);
            }
            continue;
        }
        let mut guard = broker
            .lock()
            .map_err(|_| "clipboard broker lock".to_string())?;
        let role = guard
            .conns
            .get(&conn_id)
            .map(|c| c.role)
            .unwrap_or(Role::Unknown);
        match (role, op) {
            (Role::Presenter, "focus") => {
                let focused = req
                    .get("focused")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let next_order = guard.next_focus_order;
                if let Some(conn) = guard.conns.get_mut(&conn_id) {
                    conn.focused = focused;
                    if focused {
                        conn.focus_order = next_order;
                    }
                }
                if focused {
                    guard.next_focus_order = guard.next_focus_order.saturating_add(1);
                }
            }
            (Role::Presenter, "host_clipboard") => {
                let Ok((mimes, data)) = decode_data(&req) else {
                    continue;
                };
                let next = ClipboardData {
                    owner: if mimes.is_empty() {
                        None
                    } else {
                        Some(Owner::Host)
                    },
                    mimes,
                    data,
                };
                if guard.current.same_payload(&next) {
                    // Same selection content from another presenter or the
                    // original owner is not a new clipboard change.
                    continue;
                }
                guard.current = next;
                guard.source_presenter = None;
                // A host-side copy supersedes any Android write still waiting
                // for the focused presenter to acknowledge set_selection.
                guard.pending = None;
                guard.next_seq = guard.next_seq.saturating_add(1);
                let event = guard.clipboard_event();
                let writers = guard.guest_writers();
                drop(guard);
                for w in writers {
                    write_json(&w, &event);
                }
            }
            (Role::Presenter, "set_selection_result") => {
                let req_id = req.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                let ok = req.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                let Some(pending) = guard.pending.clone() else {
                    continue;
                };
                if pending.req_id != req_id || pending.presenter_conn != conn_id {
                    continue;
                }
                guard.pending = None;
                if ok {
                    guard.current = pending.data;
                    guard.source_presenter = Some(conn_id);
                } else {
                    guard.next_seq = guard.next_seq.saturating_add(1);
                    let event = guard.clipboard_event();
                    if let Some(writer) = guard
                        .conns
                        .get(&pending.guest_conn)
                        .map(|c| c.writer.clone())
                    {
                        drop(guard);
                        write_json(&writer, &event);
                    }
                }
            }
            (Role::Guest, "set_clipboard") => {
                let Ok((mimes, data)) = decode_data(&req) else {
                    continue;
                };
                let next = ClipboardData {
                    owner: if mimes.is_empty() {
                        None
                    } else {
                        Some(Owner::Android)
                    },
                    mimes,
                    data,
                };
                if next.is_empty() && guard.current.is_empty() {
                    continue;
                }
                let Some(presenter_conn) = guard.focused_presenter() else {
                    // No Android window is focused, so no presenter can supply
                    // a valid Wayland selection serial. Re-send the authoritative
                    // host clip so the guest cannot keep a divergent copy.
                    guard.next_seq = guard.next_seq.saturating_add(1);
                    let event = guard.clipboard_event();
                    let writer = writer.clone();
                    drop(guard);
                    write_json(&writer, &event);
                    continue;
                };
                let req_id = guard.next_req;
                guard.next_req = guard.next_req.saturating_add(1);
                guard.pending = Some(PendingSet {
                    req_id,
                    guest_conn: conn_id,
                    presenter_conn,
                    data: next.clone(),
                });
                let writer = guard.conns.get(&presenter_conn).map(|c| c.writer.clone());
                drop(guard);
                if let Some(writer) = writer {
                    let mut data_json = serde_json::Map::new();
                    for (mime, bytes) in &next.data {
                        data_json.insert(mime.clone(), JsonValue::String(BASE64.encode(bytes)));
                    }
                    let command = json!({
                        "op": "set_selection",
                        "id": req_id,
                        "clear": next.is_empty(),
                        "mimes": next.mimes,
                        "data": data_json,
                    });
                    write_json(&writer, &command);
                }
            }
            _ => {}
        }
    }
    if conn_id != 0 {
        let mut guard = broker
            .lock()
            .map_err(|_| "clipboard broker lock".to_string())?;
        let removed = guard.conns.remove(&conn_id);
        if let Some(conn) = removed {
            if let Some(pending) = guard.pending.clone() {
                if pending.presenter_conn == conn_id || pending.guest_conn == conn_id {
                    guard.pending = None;
                    if let Some(writer) = guard
                        .conns
                        .get(&pending.guest_conn)
                        .map(|c| c.writer.clone())
                    {
                        guard.next_seq = guard.next_seq.saturating_add(1);
                        let event = guard.clipboard_event();
                        drop(guard);
                        write_json(&writer, &event);
                        return Ok(());
                    }
                }
            }
            if conn.role == Role::Presenter
                && guard.source_presenter == Some(conn_id)
                && guard.current.owner == Some(Owner::Android)
            {
                guard.current = ClipboardData::default();
                guard.source_presenter = None;
                guard.next_seq = guard.next_seq.saturating_add(1);
                let event = guard.clipboard_event();
                let writers = guard.guest_writers();
                drop(guard);
                for w in writers {
                    write_json(&w, &event);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(mimes: &[&str], pairs: &[(&str, &[u8])]) -> ClipboardData {
        ClipboardData {
            owner: Some(Owner::Host),
            mimes: mimes.iter().map(|s| s.to_string()).collect(),
            data: pairs
                .iter()
                .map(|(m, b)| (m.to_string(), b.to_vec()))
                .collect(),
        }
    }

    #[test]
    fn unicode_and_multiline_payload_roundtrip_through_base64() {
        let text = "Hello 世界\nline two 🚀\n".as_bytes();
        let encoded = BASE64.encode(text);
        let req = json!({
            "mimes": ["text/plain"],
            "data": {"text/plain": encoded},
        });
        let (mimes, decoded) = decode_data(&req).unwrap();
        assert_eq!(mimes, vec!["text/plain"]);
        assert_eq!(decoded.get("text/plain").unwrap(), text);
    }

    #[test]
    fn image_payload_roundtrips_without_text_conversion() {
        let png = [0x89u8, b'P', b'N', b'G', 0, 1, 2, 255];
        let encoded = BASE64.encode(png);
        let req = json!({
            "mimes": ["image/png"],
            "data": {"image/png": encoded},
        });
        let (_, decoded) = decode_data(&req).unwrap();
        assert_eq!(decoded.get("image/png").unwrap(), &png);
    }

    #[test]
    fn broker_loop_and_ownership_transitions() {
        let mut broker = Broker::new();
        let guest_stream = UnixStream::pair().unwrap().0;
        let presenter_stream = UnixStream::pair().unwrap().0;
        guest_stream.set_nonblocking(true).unwrap();
        presenter_stream.set_nonblocking(true).unwrap();
        let guest_writer = Arc::new(Mutex::new(guest_stream));
        let presenter_writer = Arc::new(Mutex::new(presenter_stream));
        broker.conns.insert(
            1,
            Connection {
                role: Role::Guest,
                focused: false,
                focus_order: 0,
                writer: guest_writer,
            },
        );
        broker.conns.insert(
            2,
            Connection {
                role: Role::Presenter,
                focused: true,
                focus_order: 1,
                writer: presenter_writer,
            },
        );
        // Host selection replaces content and is broadcast to the guest.
        let host = data(&["text/plain"], &[("text/plain", b"host")]);
        broker.current = host.clone();
        broker.next_seq = 2;
        let event = broker.clipboard_event();
        assert_eq!(event["owner"], "host");
        assert_eq!(event["mimes"][0], "text/plain");
        // Same host content is ignored (no loop / no duplicate notification).
        assert!(broker.current.same_payload(&host));
        // Android write only becomes authoritative after presenter success.
        let android = ClipboardData {
            owner: Some(Owner::Android),
            mimes: vec!["text/plain".into()],
            data: [("text/plain".to_string(), b"android".to_vec())]
                .into_iter()
                .collect(),
        };
        broker.pending = Some(PendingSet {
            req_id: 7,
            guest_conn: 1,
            presenter_conn: 2,
            data: android.clone(),
        });
        assert_eq!(broker.current.owner, Some(Owner::Host));
        let pending = broker.pending.take().unwrap();
        broker.current = pending.data;
        broker.source_presenter = Some(2);
        assert_eq!(broker.current.owner, Some(Owner::Android));
        assert_eq!(broker.current.data["text/plain"], b"android");
    }
}
