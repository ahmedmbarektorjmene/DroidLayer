//! Phase 1 Experiment E host bridge: glibc Rust Wayland client.
//! Presents a guest-produced ARGB8888 shared-memory frame in a native
//! xdg-toplevel on the user's Wayland compositor and forwards pointer/keyboard
//! input back to the guest over a Unix socket. Wayland-only; no X11.

use std::ffi::CString;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const MSG_HELLO: u32 = 1;
const MSG_READY: u32 = 2;
const MSG_FRAME: u32 = 3;
const MSG_ACK: u32 = 4;
const MSG_POINTER_ENTER: u32 = 0x100;
const MSG_POINTER_MOTION: u32 = 0x101;
const MSG_POINTER_BUTTON: u32 = 0x102;
const MSG_POINTER_LEAVE: u32 = 0x103;
const MSG_KEY: u32 = 0x104;

fn send_msg(stream: &UnixStream, kind: u32, a: u32, b: u32) -> bool {
    let mut buf = [0u8; 16];
    buf[0..4].copy_from_slice(&0x414c_4b31u32.to_le_bytes()); // "ALK1"
    buf[4..8].copy_from_slice(&kind.to_le_bytes());
    buf[8..12].copy_from_slice(&a.to_le_bytes());
    buf[12..16].copy_from_slice(&b.to_le_bytes());
    let fd = stream.as_raw_fd();
    let mut off = 0usize;
    while off < buf.len() {
        let n = unsafe {
            libc::send(
                fd,
                buf[off..].as_ptr() as *const libc::c_void,
                buf.len() - off,
                libc::MSG_NOSIGNAL,
            )
        };
        if n <= 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    surface: Option<wl_surface::WlSurface>,
    xdg_surface: Option<xdg_surface::XdgSurface>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    buffers: [Option<wl_buffer::WlBuffer>; 2],
    buf_w: u32,
    buf_h: u32,
    configured: bool,
    configured_size: Option<(u32, u32)>,
    surface_w: u32,
    surface_h: u32,
    stream: Option<UnixStream>,
    peer_fd: Option<OwnedFd>,
    rx: Vec<u8>,
    rx_fds: Vec<OwnedFd>,
    pending_frame: Option<(u32, usize)>,
    committed_seq: [u32; 2],
    buf_busy: [bool; 2],
    frames_committed: u64,
    frames_released: u64,
    input_events: u64,
    close: bool,
    title: String,
}

impl State {
    fn new(title: String) -> Self {
        State {
            compositor: None, shm: None, seat: None, pointer: None, keyboard: None,
            wm_base: None, surface: None, xdg_surface: None, toplevel: None,
            buffers: [None, None], buf_w: 0, buf_h: 0, configured: false,
            configured_size: None, surface_w: 0, surface_h: 0,
            stream: None, peer_fd: None, rx: Vec::new(), rx_fds: Vec::new(),
            pending_frame: None, committed_seq: [0, 0], buf_busy: [false, false],
            frames_committed: 0, frames_released: 0, input_events: 0,
            close: false, title,
        }
    }

    fn forward_input(&mut self, kind: u32, a: u32, b: u32) {
        self.input_events += 1;
        if let Some(s) = &self.stream {
            send_msg(s, kind, a, b);
        }
    }

    fn map_pointer(&self, x: f64, y: f64) -> (u32, u32) {
        let w = if self.surface_w > 0 { self.surface_w } else { self.buf_w.max(1) };
        let h = if self.surface_h > 0 { self.surface_h } else { self.buf_h.max(1) };
        let bx = if self.buf_w == 0 { 0 } else { self.buf_w - 1 };
        let by = if self.buf_h == 0 { 0 } else { self.buf_h - 1 };
        let px = ((x.max(0.0) / w as f64) * self.buf_w as f64) as u32;
        let py = ((y.max(0.0) / h as f64) * self.buf_h as f64) as u32;
        (px.min(bx), py.min(by))
    }

    fn process_rx(&mut self, qh: &QueueHandle<Self>) {
        loop {
            if self.rx.len() < 16 {
                break;
            }
            let magic = u32::from_le_bytes(self.rx[0..4].try_into().unwrap());
            let kind = u32::from_le_bytes(self.rx[4..8].try_into().unwrap());
            let a = u32::from_le_bytes(self.rx[8..12].try_into().unwrap());
            let b = u32::from_le_bytes(self.rx[12..16].try_into().unwrap());
            if magic != 0x414c_4b31 {
                eprintln!("[bridge] protocol error: bad magic {magic:#x}; closing peer");
                self.stream = None;
                self.rx.clear();
                return;
            }
            self.rx.drain(0..16);
            match kind {
                MSG_HELLO => {
                    let Some(fd) = self.rx_fds.first().and_then(|f| f.try_clone().ok()) else {
                        eprintln!("[bridge] HELLO without fd");
                        self.stream = None;
                        return;
                    };
                    self.rx_fds.remove(0);
                    let (w, h) = (a, b);
                    let size = (w as i64) * (h as i64) * 4;
                    let total_size = size * 2;
                    let st = unsafe { libc::fstat(fd.as_raw_fd(), &mut std::mem::zeroed()) };
                    let _ = st;
                    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
                    let rc = unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) };
                    if rc != 0 || stat.st_size < total_size {
                        eprintln!("[bridge] HELLO bad memfd size={} need={size}", if rc == 0 { stat.st_size } else { -1 });
                        self.stream = None;
                        return;
                    }
                    self.peer_fd = Some(fd);
                    self.buf_w = w;
                    self.buf_h = h;
                    let Some(shm) = self.shm.clone() else {
                        eprintln!("[bridge] no wl_shm global");
                        return;
                    };
                    let f = self.peer_fd.as_ref().unwrap();
                    let pool = shm.create_pool(f.as_fd(), total_size as i32, qh, ());
                    let b0 = pool.create_buffer(
                        0, w as i32, h as i32, (w * 4) as i32,
                        wl_shm::Format::Argb8888, qh, 0u32,
                    );
                    let b1 = pool.create_buffer(
                        size as i32, w as i32, h as i32, (w * 4) as i32,
                        wl_shm::Format::Argb8888, qh, 1u32,
                    );
                    pool.destroy();
                    self.buffers = [Some(b0), Some(b1)];
                    println!("[bridge] HELLO memfd={}x{} format=ARGB8888 buffers=2 size={size} -> READY", w, h);
                    if let Some(s) = &self.stream {
                        send_msg(s, MSG_READY, w, h);
                    }
                }
                MSG_FRAME => {
                    let seq = a;
                    let idx = b as usize;
                    if idx >= 2 {
                        println!("[bridge] FRAME invalid buffer index {idx}");
                        continue;
                    }
                    if self.buf_busy[idx] {
                        println!("[bridge] FRAME seq={seq} buffer {idx} still busy; dropping");
                        continue;
                    }
                    println!("[bridge] FRAME received seq={seq} buffer={idx}");
                    if self.configured {
                        self.commit_frame(seq, idx);
                    } else {
                        self.pending_frame = Some((seq, idx));
                        println!("[bridge] FRAME deferred (awaiting xdg configure)");
                    }
                }
                other => {
                    println!("[bridge] unknown guest message kind={other:#x}");
                }
            }
        }
    }

    fn commit_frame(&mut self, seq: u32, idx: usize) {
        let Some(surface) = self.surface.clone() else {
            eprintln!("[bridge] commit without surface");
            return;
        };
        let Some(buffer) = self.buffers[idx].clone() else {
            eprintln!("[bridge] commit without buffer {idx}");
            return;
        };
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, self.buf_w as i32, self.buf_h as i32);
        surface.commit();
        self.buf_busy[idx] = true;
        self.committed_seq[idx] = seq;
        self.frames_committed += 1;
        println!(
            "[bridge] COMMIT xdg-toplevel seq={seq} buffer={idx} size={}x{}",
            self.buf_w, self.buf_h
        );
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self, proxy: &wl_registry::WlRegistry, event: wl_registry::Event,
        _data: &(), _conn: &Connection, qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" if state.compositor.is_none() => {
                    state.compositor = Some(proxy.bind(name, version.min(6), qh, ()));
                    println!("[bridge] bind wl_compositor v{}", version.min(6));
                }
                "wl_shm" if state.shm.is_none() => {
                    state.shm = Some(proxy.bind(name, version.min(2), qh, ()));
                    println!("[bridge] bind wl_shm v{}", version.min(2));
                }
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(proxy.bind(name, version.min(7), qh, ()));
                    println!("[bridge] bind wl_seat v{}", version.min(7));
                }
                "xdg_wm_base" if state.wm_base.is_none() => {
                    state.wm_base = Some(proxy.bind(name, version.min(6), qh, ()));
                    println!("[bridge] bind xdg_wm_base v{}", version.min(6));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for State {
    fn event(_: &mut Self, _: &wl_compositor::WlCompositor, _: wl_compositor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_shm::WlShm, ()> for State {
    fn event(_: &mut Self, _: &wl_shm::WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_shm_pool::WlShmPool, ()> for State {
    fn event(_: &mut Self, _: &wl_shm_pool::WlShmPool, _: wl_shm_pool::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_buffer::WlBuffer, u32> for State {
    fn event(state: &mut Self, _proxy: &wl_buffer::WlBuffer, event: wl_buffer::Event, data: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            let idx = *data as usize;
            if idx < 2 && state.buf_busy[idx] {
                let seq = state.committed_seq[idx];
                state.buf_busy[idx] = false;
                state.frames_released += 1;
                println!("[bridge] BUFFER_RELEASE buffer={idx} seq={seq} -> ACK");
                if let Some(s) = &state.stream {
                    send_msg(s, MSG_ACK, idx as u32, seq);
                }
            }
        }
    }
}
impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(_: &mut Self, _: &wl_surface::WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(state: &mut Self, proxy: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            if let WEnum::Value(caps) = capabilities {
                println!("[bridge] seat capabilities bits={:#x}", caps.bits());
                if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                    state.pointer = Some(proxy.get_pointer(qh, ()));
                    println!("[bridge] wl_pointer created");
                }
                if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                    state.keyboard = Some(proxy.get_keyboard(qh, ()));
                    println!("[bridge] wl_keyboard created");
                }
            }
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(state: &mut Self, _proxy: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => {
                let (x, y) = state.map_pointer(surface_x, surface_y);
                println!("[bridge] INPUT pointer_enter x={} y={} -> guest({x},{y})", surface_x, surface_y);
                state.forward_input(MSG_POINTER_ENTER, x, y);
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                let (x, y) = state.map_pointer(surface_x, surface_y);
                println!("[bridge] INPUT pointer_motion x={} y={} -> guest({x},{y})", surface_x, surface_y);
                state.forward_input(MSG_POINTER_MOTION, x, y);
            }
            wl_pointer::Event::Button { button, state: st, .. } => {
                let pressed = match st {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => 1u32,
                    WEnum::Value(wl_pointer::ButtonState::Released) => 0u32,
                    _ => return,
                };
                println!("[bridge] INPUT pointer_button button={button} pressed={pressed}");
                state.forward_input(MSG_POINTER_BUTTON, button, pressed);
            }
            wl_pointer::Event::Leave { .. } => {
                println!("[bridge] INPUT pointer_leave");
                state.forward_input(MSG_POINTER_LEAVE, 0, 0);
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(state: &mut Self, _proxy: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Key { key, state: st, .. } => {
                let pressed = match st {
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => 1u32,
                    WEnum::Value(wl_keyboard::KeyState::Released) => 0u32,
                    _ => return,
                };
                println!("[bridge] INPUT key evdev={key} pressed={pressed}");
                state.forward_input(MSG_KEY, key, pressed);
            }
            wl_keyboard::Event::Enter { .. } => println!("[bridge] keyboard focus enter"),
            wl_keyboard::Event::Leave { .. } => println!("[bridge] keyboard focus leave"),
            _ => {}
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(state: &mut Self, proxy: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            proxy.pong(serial);
            println!("[bridge] wm_base ping serial={serial} -> pong");
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(state: &mut Self, proxy: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            proxy.ack_configure(serial);
            state.configured = true;
            if let Some((w, h)) = state.configured_size {
                if w > 0 && h > 0 {
                    state.surface_w = w;
                    state.surface_h = h;
                }
            }
            if state.surface_w == 0 {
                state.surface_w = state.buf_w;
                state.surface_h = state.buf_h;
            }
            println!(
                "[bridge] xdg_surface configure serial={serial} ack size={}x{}",
                state.surface_w, state.surface_h
            );
            if let Some((seq, idx)) = state.pending_frame.take() {
                state.commit_frame(seq, idx);
            }
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(state: &mut Self, _proxy: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                println!("[bridge] xdg_toplevel configure width={width} height={height}");
                if width > 0 && height > 0 {
                    state.configured_size = Some((width.max(0) as u32, height.max(0) as u32));
                }
            }
            xdg_toplevel::Event::Close => {
                println!("[bridge] xdg_toplevel Close requested");
                state.close = true;
            }
            xdg_toplevel::Event::WmCapabilities { .. } => {}
            _ => {}
        }
    }
}

fn cstring(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut socket_path = String::from("/tmp/andlink-frame.sock");
    let mut title = String::from("Andlink Phase 1 Android Frame");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" if i + 1 < args.len() => { socket_path = args[i + 1].clone(); i += 2; }
            "--title" if i + 1 < args.len() => { title = args[i + 1].clone(); i += 2; }
            other => { eprintln!("[bridge] unknown arg {other}"); std::process::exit(2); }
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        println!("[bridge] note: DISPLAY is set in host environment but this binary only links wayland-client");
    }
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(e) => { eprintln!("[bridge] WAYLAND connect failed: {e}"); std::process::exit(1); }
    };
    let mut event_queue = conn.new_event_queue::<State>();
    let qh = event_queue.handle();
    let display = conn.display();
    let registry = display.get_registry(&qh, ());
    let mut state = State::new(title.clone());
    if let Err(e) = event_queue.roundtrip(&mut state) {
        eprintln!("[bridge] registry roundtrip failed: {e}");
        std::process::exit(1);
    }
    println!(
        "[bridge] globals: compositor={} shm={} seat={} xdg_wm_base={}",
        state.compositor.is_some(), state.shm.is_some(), state.seat.is_some(), state.wm_base.is_some()
    );

    let compositor = state.compositor.clone().expect("wl_compositor missing");
    let wm_base = state.wm_base.clone().expect("xdg_wm_base missing");
    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title(title.clone());
    toplevel.set_app_id("andlink-phase1-frame".into());
    toplevel.set_min_size(640, 360);
    toplevel.set_max_size(640, 360);
    surface.commit();
    state.surface = Some(surface);
    state.xdg_surface = Some(xdg_surface);
    state.toplevel = Some(toplevel);
    if let Err(e) = event_queue.roundtrip(&mut state) {
        eprintln!("[bridge] configure roundtrip failed: {e}");
        std::process::exit(1);
    }
    println!("[bridge] xdg-toplevel created title={title:?} app_id=andlink-phase1-frame");

    let _ = std::fs::remove_file(&socket_path);
    if let Some(p) = Path::new(&socket_path).parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let listener = match UnixListener::bind(&socket_path) {
        Ok(l) => l,
        Err(e) => { eprintln!("[bridge] bind {socket_path} failed: {e}"); std::process::exit(1); }
    };
    if let Err(e) = listener.set_nonblocking(true) {
        eprintln!("[bridge] listener nonblocking failed: {e}");
    }
    println!("[bridge] listening for guest on {socket_path}");

    let started = Instant::now();
    loop {
        if state.close {
            println!("[bridge] exit: window closed");
            break;
        }
        if let Err(e) = event_queue.dispatch_pending(&mut state) {
            eprintln!("[bridge] dispatch_pending: {e}");
            break;
        }
        if let Err(e) = conn.flush() {
            eprintln!("[bridge] flush: {e}");
            break;
        }
        let guard = conn.prepare_read();
        let mut fds: Vec<libc::pollfd> = Vec::new();
        let wayland_idx = if let Some(g) = &guard {
            fds.push(libc::pollfd { fd: g.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 });
            Some(fds.len() - 1)
        } else { None };
        let listener_idx = {
            fds.push(libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 });
            Some(fds.len() - 1)
        };
        let stream_idx = if let Some(s) = &state.stream {
            fds.push(libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 });
            Some(fds.len() - 1)
        } else { None };

        let timeout_ms = if state.stream.is_some() { 50 } else { 100 };
        let prc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if prc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted { continue; }
            eprintln!("[bridge] poll: {err}");
            break;
        }
        if let Some(idx) = wayland_idx {
            let rev = fds[idx].revents;
            if rev & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
                if let Some(g) = guard {
                    match g.read() {
                        Ok(_) => {}
                        Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(e) => { eprintln!("[bridge] wayland read: {e}"); break; }
                    }
                }
            }
        } else {
            drop(guard);
        }
        if let Some(idx) = listener_idx {
            if fds[idx].revents & libc::POLLIN != 0 {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        if state.stream.is_some() {
                            println!("[bridge] extra guest connection accepted; replacing previous");
                        }
                        let _ = stream.set_nonblocking(false);
                        println!("[bridge] guest connected");
                        state.stream = Some(stream);
                        state.rx.clear();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => eprintln!("[bridge] accept: {e}"),
                }
            }
        }
        if let Some(idx) = stream_idx {
            if fds[idx].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                if read_guest(&mut state) {
                    // peer closed
                    println!("[bridge] guest disconnected frames={} releases={} input={}",
                        state.frames_committed, state.frames_released, state.input_events);
                    state.stream = None;
                    state.rx.clear();
                }
            }
        }
        if state.stream.is_some() && !state.rx.is_empty() {
            state.process_rx(&qh);
        }
        if let Err(e) = event_queue.dispatch_pending(&mut state) {
            eprintln!("[bridge] dispatch_pending: {e}");
            break;
        }
        let _ = conn.flush();
        if started.elapsed() > Duration::from_secs(3600) { break; }
    }
    let _ = std::fs::remove_file(&socket_path);
    println!(
        "[bridge] summary frames_committed={} frames_released={} input_events={}",
        state.frames_committed, state.frames_released, state.input_events
    );
    let _ = std::io::stdout().flush();
}

// Returns true if the guest peer closed.
fn read_guest(state: &mut State) -> bool {
    let Some(stream) = state.stream.as_ref() else { return true; };
    let fd = stream.as_raw_fd();
    let mut buf = [0u8; 4096];
    loop {
        let mut cmsg_buf = [0u8; 128];
        let mut iov = libc::iovec { iov_base: buf.as_mut_ptr() as *mut libc::c_void, iov_len: buf.len() };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = cmsg_buf.len();
        let n = unsafe { libc::recvmsg(fd, &mut msg, libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock { break; }
            if err.raw_os_error() == Some(libc::EINTR) { continue; }
            return true;
        }
        if n == 0 {
            return true;
        }
        state.rx.extend_from_slice(&buf[..n as usize]);
        unsafe {
            let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
            while !cmsg.is_null() {
                if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                    let data = libc::CMSG_DATA(cmsg);
                    let payload = (*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                    let nfds = payload / std::mem::size_of::<RawFd>();
                    for j in 0..nfds {
                        let mut raw: RawFd = 0;
                        std::ptr::copy_nonoverlapping(
                            data.add(j * std::mem::size_of::<RawFd>()),
                            &mut raw as *mut RawFd as *mut u8,
                            std::mem::size_of::<RawFd>(),
                        );
                        if raw >= 0 {
                            state.rx_fds.push(OwnedFd::from_raw_fd(raw));
                        }
                    }
                }
                cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
            }
        }
        // Drain only what is immediately available; loop until EAGAIN.
    }
    false
}
