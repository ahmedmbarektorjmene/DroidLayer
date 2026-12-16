//! Phase 1 Experiment E guest frame producer (Bionic x86_64 Rust).
//! Renders an ARGB8888 software frame into a memfd shared with the host
//! Wayland bridge over a Unix socket, and reacts to Wayland input forwarded
//! back by the bridge.
use std::ffi::c_void;
use std::os::fd::{AsRawFd, RawFd};
use std::time::{Duration, Instant};

const WIDTH: usize = 640;
const HEIGHT: usize = 360;
const STRIDE: usize = WIDTH * 4;
const SIZE: usize = STRIDE * HEIGHT;
const TOTAL_SIZE: usize = SIZE * 2;

const MAGIC: u32 = 0x414c_4b31;
const MSG_HELLO: u32 = 1;
const MSG_READY: u32 = 2;
const MSG_FRAME: u32 = 3;
const MSG_ACK: u32 = 4;
const MSG_POINTER_ENTER: u32 = 0x100;
const MSG_POINTER_MOTION: u32 = 0x101;
const MSG_POINTER_BUTTON: u32 = 0x102;
const MSG_POINTER_LEAVE: u32 = 0x103;
const MSG_KEY: u32 = 0x104;

struct Shared {
    ptr: *mut u8,
    fd: RawFd,
}

impl Shared {
    fn create() -> Result<Shared, String> {
        let name = b"andlink-frame\0";
        let fd = unsafe { libc::syscall(libc::SYS_memfd_create, name.as_ptr() as *const i8, 0) };
        if fd < 0 {
            return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
        }
        let fd = fd as RawFd;
        let rc = unsafe { libc::ftruncate(fd, TOTAL_SIZE as libc::off_t) };
        if rc != 0 {
            return Err(format!("ftruncate: {}", std::io::Error::last_os_error()));
        }
        let p = unsafe {
            libc::mmap(std::ptr::null_mut(), TOTAL_SIZE, libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED, fd, 0)
        };
        if p == libc::MAP_FAILED {
            return Err(format!("mmap: {}", std::io::Error::last_os_error()));
        }
        Ok(Shared { ptr: p as *mut u8, fd })
    }
    fn slice(&mut self, idx: usize) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(idx * SIZE), SIZE) }
    }
}

fn send_plain(fd: RawFd, kind: u32, a: u32, b: u32) -> bool {
    let mut buf = [0u8; 16];
    buf[0..4].copy_from_slice(&MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&kind.to_le_bytes());
    buf[8..12].copy_from_slice(&a.to_le_bytes());
    buf[12..16].copy_from_slice(&b.to_le_bytes());
    let n = unsafe { libc::send(fd, buf.as_ptr() as *const c_void, 16, libc::MSG_NOSIGNAL) };
    n == 16
}

fn send_with_fd(fd: RawFd, kind: u32, a: u32, b: u32, pass_fd: RawFd) -> bool {
    let mut buf = [0u8; 16];
    buf[0..4].copy_from_slice(&MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&kind.to_le_bytes());
    buf[8..12].copy_from_slice(&a.to_le_bytes());
    buf[12..16].copy_from_slice(&b.to_le_bytes());
    let mut cmsg_buf = [0u8; 32];
    let mut iov = libc::iovec { iov_base: buf.as_mut_ptr() as *mut c_void, iov_len: buf.len() };
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    unsafe {
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut c_void;
        msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as usize;
        let data = libc::CMSG_DATA(cmsg);
        std::ptr::copy_nonoverlapping(
            &pass_fd as *const RawFd as *const u8,
            data,
            std::mem::size_of::<RawFd>(),
        );
    }
    let n = unsafe { libc::sendmsg(fd, &msg, libc::MSG_NOSIGNAL) };
    n == 16
}

fn poll_fd(fd: RawFd, timeout_ms: i32) -> bool {
    let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    rc > 0 && (pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0
}

// Returns Some(msg) or None on timeout/EOF. Blocks until 16 bytes are available.
fn recv_msg(fd: RawFd, timeout_ms: i32) -> Option<(u32, u32, u32)> {
    if !poll_fd(fd, timeout_ms) {
        return None;
    }
    let mut buf = [0u8; 16];
    let mut got = 0usize;
    while got < 16 {
        let n = unsafe { libc::recv(fd, buf[got..].as_mut_ptr() as *mut c_void, 16 - got, 0) };
        if n <= 0 {
            return None;
        }
        got += n as usize;
    }
    let magic = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    if magic != MAGIC {
        eprintln!("[frame-client] bad magic {magic:#x}");
        return None;
    }
    let kind = u32::from_le_bytes(buf[4..8].try_into().unwrap());
    let a = u32::from_le_bytes(buf[8..12].try_into().unwrap());
    let b = u32::from_le_bytes(buf[12..16].try_into().unwrap());
    Some((kind, a, b))
}

fn put_px(buf: &mut [u8], x: usize, y: usize, argb: u32) {
    if x >= WIDTH || y >= HEIGHT { return; }
    let off = y * STRIDE + x * 4;
    buf[off] = (argb & 0xff) as u8;          // B
    buf[off + 1] = ((argb >> 8) & 0xff) as u8; // G
    buf[off + 2] = ((argb >> 16) & 0xff) as u8; // R
    buf[off + 3] = ((argb >> 24) & 0xff) as u8; // A
}

fn fill_rect(buf: &mut [u8], x0: usize, y0: usize, w: usize, h: usize, argb: u32) {
    for y in y0..(y0 + h).min(HEIGHT) {
        for x in x0..(x0 + w).min(WIDTH) {
            put_px(buf, x, y, argb);
        }
    }
}

fn draw_circle(buf: &mut [u8], cx: i32, cy: i32, r: i32, argb: u32) {
    let r2 = r * r;
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r2 {
                let x = cx + dx;
                let y = cy + dy;
                if x >= 0 && y >= 0 && (x as usize) < WIDTH && (y as usize) < HEIGHT {
                    put_px(buf, x as usize, y as usize, argb);
                }
            }
        }
    }
}

struct ViewState {
    ptr_x: u32,
    ptr_y: u32,
    ptr_down: bool,
    keys_down: u32,
    keys_pressed: u32,
    last_key_evdev: u32,
    last_android_key: i32,
    frames_sent: u32,
    input_seq: u32,
}

fn render(s: &mut Shared, st: &ViewState, idx: usize) {
    let buf = s.slice(idx);
    // Gradient background (dark blue -> teal) and border.
    for y in 0..HEIGHT {
        let g = (y * 120 / HEIGHT) as u32;
        for x in 0..WIDTH {
            let r = (x * 30 / WIDTH) as u32;
            let col = 0xff00_0000 | (r << 16) | (g << 8) | 0x50;
            put_px(buf, x, y, col);
        }
    }
    // Android-green header and magenta footer bars.
    fill_rect(buf, 0, 0, WIDTH, 28, 0xff3ddc84);
    fill_rect(buf, 0, HEIGHT - 24, WIDTH, 24, 0xffff4081);
    // Grid pattern (proves full-frame software composition).
    for y in (40..HEIGHT - 32).step_by(40) {
        for x in 0..WIDTH {
            put_px(buf, x, y, 0x8033ccff);
        }
    }
    for x in (0..WIDTH).step_by(40) {
        for y in 40..HEIGHT - 24 {
            put_px(buf, x, y, 0x8033ccff);
        }
    }
    // Top-left state blocks: button state, key down indicator, frame counter.
    fill_rect(buf, 12, 40, 40, 40, if st.ptr_down { 0xffff2020 } else { 0xff505050 });
    fill_rect(buf, 60, 40, 40, 40, if st.keys_down > 0 { 0xffffff00 } else { 0xff303030 });
    let frames = st.frames_sent.min(16) as usize;
    for i in 0..frames {
        fill_rect(buf, 110 + i * 14, 40, 10, 40, 0xffff9800);
    }
    // Input sequence as white ticks growing right.
    let ticks = st.input_seq.min(20) as usize;
    for i in 0..ticks {
        fill_rect(buf, 12 + i * 10, 92, 6, 16, 0xffffffff);
    }
    // Last Android keycode indicator bar.
    if st.last_android_key >= 0 {
        let len = ((st.last_android_key as usize) % 60) * 8 + 8;
        fill_rect(buf, 12, 120, len.min(WIDTH - 24), 18, 0xff00e5ff);
    }
    // Pointer crosshair.
    let cx = st.ptr_x as i32;
    let cy = st.ptr_y as i32;
    draw_circle(buf, cx, cy, 10, 0xffffffff);
    fill_rect(buf, (cx - 18).max(0) as usize, cy.max(0) as usize, 37, 2, 0xffffffff);
    fill_rect(buf, cx.max(0) as usize, (cy - 18).max(0) as usize, 2, 37, 0xffffffff);
    // Key-press burst marker: grows with key press count.
    let burst = (st.keys_pressed % 20) as usize;
    fill_rect(buf, 12, 150, (burst + 1) * 12, 14, 0xff00ff66);
}

fn map_evdev_to_android(code: u32) -> i32 {
    match code {
        1 => 111,  // ESC -> KEYCODE_ESCAPE
        28 => 66,  // ENTER
        57 => 62,  // SPACE
        30 => 29, 48 => 30, 46 => 31, 32 => 32, 18 => 33, 33 => 34, 34 => 35,
        35 => 36, 23 => 37, 36 => 38, 37 => 39, 38 => 40, 50 => 41, 49 => 42,
        24 => 43, 25 => 44, 16 => 45, 19 => 46, 31 => 47, 20 => 48, 22 => 49,
        47 => 50, 17 => 51, 45 => 52, 21 => 53, 44 => 54,
        2 => 8, 3 => 9, 4 => 10, 5 => 11, 6 => 12, 7 => 13, 8 => 14, 9 => 15, 10 => 16, 11 => 17,
        _ => -1,
    }
}

fn main() {
    let sock_path = std::env::args().nth(1).unwrap_or_else(|| "/andlink-ipc/frame.sock".into());
    let pid = std::process::id();
    let uid = unsafe { libc::getuid() };
    eprintln!("[frame-client] start pid={pid} uid={uid} bionic x86_64 width={WIDTH} height={HEIGHT}");
    let sock_file = std::path::Path::new(&sock_path);
    let _ = std::fs::create_dir_all(sock_file.parent().unwrap_or(std::path::Path::new("/")));
    let mut stream = None;
    for attempt in 0..100 {
        match std::os::unix::net::UnixStream::connect(&sock_path) {
            Ok(s) => { stream = Some(s); break; }
            Err(e) => {
                if attempt == 0 { eprintln!("[frame-client] waiting for host bridge at {sock_path}: {e}"); }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let Some(stream) = stream else {
        eprintln!("[frame-client] FAIL could not connect to host bridge");
        std::process::exit(1);
    };
    let sfd = stream.as_raw_fd();
    eprintln!("[frame-client] connected to host bridge");

    let mut shared = match Shared::create() {
        Ok(s) => s,
        Err(e) => { eprintln!("[frame-client] FAIL shared buffer: {e}"); std::process::exit(1); }
    };
    if !send_with_fd(sfd, MSG_HELLO, WIDTH as u32, HEIGHT as u32, shared.fd) {
        eprintln!("[frame-client] FAIL send HELLO");
        std::process::exit(1);
    }
    let Some((kind, w, h)) = recv_msg(sfd, 5000) else {
        eprintln!("[frame-client] FAIL no READY");
        std::process::exit(1);
    };
    if kind != MSG_READY || w as usize != WIDTH || h as usize != HEIGHT {
        eprintln!("[frame-client] FAIL unexpected READY kind={kind} {w}x{h}");
        std::process::exit(1);
    }
    eprintln!("[frame-client] READY {w}x{h} memfd sent via SCM_RIGHTS");

    let mut st = ViewState {
        ptr_x: WIDTH as u32 / 2,
        ptr_y: HEIGHT as u32 / 2,
        ptr_down: false, keys_down: 0, keys_pressed: 0,
        last_key_evdev: 0, last_android_key: -1,
        frames_sent: 0, input_seq: 0,
    };
    let mut buf_free = [true, true];
    let mut dirty = true;
    let mut seq: u32 = 1;
    let start = Instant::now();
    loop {
        if dirty {
            if let Some(idx) = (0..2).find(|&i| buf_free[i]) {
                render(&mut shared, &st, idx);
                st.frames_sent += 1;
                if !send_plain(sfd, MSG_FRAME, seq, idx as u32) {
                    eprintln!("[frame-client] FAIL send FRAME seq={seq}");
                    break;
                }
                println!("[frame-client] FRAME sent seq={seq} buffer={idx} ptr=({},{}) btn={} key_evdev={} android_key={} keys_pressed={}",
                    st.ptr_x, st.ptr_y, st.ptr_down as u8, st.last_key_evdev, st.last_android_key, st.keys_pressed);
                buf_free[idx] = false;
                seq += 1;
                dirty = false;
            }
        }
        let timeout = if dirty { 20 } else { 100 };
        match recv_msg(sfd, timeout) {
            None => {
                let mut p = libc::pollfd { fd: sfd, events: libc::POLLIN, revents: 0 };
                let rc = unsafe { libc::poll(&mut p, 1, 0) };
                if rc > 0 && (p.revents & libc::POLLHUP) != 0 && (p.revents & libc::POLLIN) == 0 {
                    eprintln!("[frame-client] host disconnected");
                    break;
                }
                if start.elapsed() > Duration::from_secs(3600) { break; }
                continue;
            }
            Some((kind, a, b)) => match kind {
                MSG_ACK => {
                    let idx = a as usize;
                    if idx < 2 { buf_free[idx] = true; }
                    println!("[frame-client] ACK buffer={} seq={}", a, b);
                }
                MSG_POINTER_ENTER | MSG_POINTER_MOTION => {
                    st.ptr_x = a.min((WIDTH - 1) as u32);
                    st.ptr_y = b.min((HEIGHT - 1) as u32);
                    st.input_seq += 1;
                    dirty = true;
                    println!("[frame-client] INPUT pointer kind={:#x} x={} y={}", kind, st.ptr_x, st.ptr_y);
                }
                MSG_POINTER_BUTTON => {
                    st.ptr_down = b != 0;
                    st.input_seq += 1;
                    dirty = true;
                    println!("[frame-client] INPUT pointer_button button={a} pressed={b} ptr=({},{})", st.ptr_x, st.ptr_y);
                }
                MSG_POINTER_LEAVE => {
                    st.input_seq += 1;
                    dirty = true;
                    println!("[frame-client] INPUT pointer_leave");
                }
                MSG_KEY => {
                    if b != 0 {
                        st.keys_down += 1;
                        st.keys_pressed += 1;
                    } else if st.keys_down > 0 {
                        st.keys_down -= 1;
                    }
                    st.last_key_evdev = a;
                    st.last_android_key = map_evdev_to_android(a);
                    st.input_seq += 1;
                    dirty = true;
                    println!("[frame-client] INPUT key evdev={a} state={b} android_keycode={}", st.last_android_key);
                }
                other => println!("[frame-client] unknown msg kind={other:#x}"),
            },
        }
    }
    println!("[frame-client] summary frames_sent={} input_seq={} ptr=({},{}) ptr_down={} last_key_evdev={} last_android_key={}",
        st.frames_sent, st.input_seq, st.ptr_x, st.ptr_y, st.ptr_down as u8, st.last_key_evdev, st.last_android_key);
    let _ = stream;
    let _ = std::process::exit(0);
}
