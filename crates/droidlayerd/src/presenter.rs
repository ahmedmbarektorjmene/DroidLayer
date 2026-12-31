//! Native Wayland presenter for the Android primary display frame.
//!
//! The composer HAL publishes the composited client target as a host dma-buf
//! over a Unix socket under the runtime data directory. This helper imports the
//! dma-buf through linux-dmabuf and attaches it zero-copy to an xdg-shell
//! toplevel on the host's native Wayland compositor. If the socket is not
//! available yet it keeps the legacy header+pixels file / wl_shm path as a
//! fallback. It never uses X11/XWayland.

#[path = "clipboard_mime.rs"]
mod clipboard_mime;
#[path = "presenter_input.rs"]
mod input;
#[path = "presenter_titlebar.rs"]
mod titlebar;

use clipboard_mime::{mime_aliases, select_host_transfers};

use titlebar::{TITLEBAR_HEIGHT, TitlebarHit};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value as JsonValue, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{Ordering, fence};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_subcompositor, wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const FRAME_MAGIC: u32 = 0x414c_464d; // "ALFM"
const FRAME_VERSION: u32 = 1;
const FRAME_HEADER_SIZE: usize = 4096;
const FRAME_FORMAT_BGRA8888: u32 = 1;
const MAX_DIMENSION: u32 = 16384;
const REFERENCE_WIDTH: f64 = 1280.0;
const REFERENCE_HEIGHT: f64 = 720.0;
const REFERENCE_DPI: f64 = 160.0;
const MIN_DPI: f64 = 120.0;
const MAX_DPI: f64 = 640.0;
const RESIZE_SETTLE_DELAY: Duration = Duration::from_millis(80);

const DISPLAY_FRAME_MAGIC: u32 = 0x4644_4c41; // "ALDF"
const DISPLAY_FRAME_VERSION: u32 = 1;
const DISPLAY_FRAME_FLAG_HAS_FENCE: u32 = 1;
const DISPLAY_FRAME_SIZE: usize = 80;
const DISPLAY_ACK_MAGIC: u32 = 0x4b43_4144; // "DACK"
const DISPLAY_ACK_VERSION: u32 = 1;

fn is_back_key_command(command: &str) -> bool {
    let Some(rest) = command.strip_prefix("K ") else {
        return false;
    };
    let mut fields = rest.split_whitespace();
    let _action = fields.next();
    fields.next() == Some("4")
}

const RESIZE_MARGIN: f64 = 6.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ResizeEdges {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

impl ResizeEdges {
    fn any(self) -> bool {
        self.top || self.bottom || self.left || self.right
    }

    fn to_xdg(self) -> xdg_toplevel::ResizeEdge {
        use xdg_toplevel::ResizeEdge::*;
        match (self.top, self.bottom, self.left, self.right) {
            (true, _, true, _) => TopLeft,
            (true, _, _, true) => TopRight,
            (_, true, true, _) => BottomLeft,
            (_, true, _, true) => BottomRight,
            (true, _, _, _) => Top,
            (_, true, _, _) => Bottom,
            (_, _, true, _) => Left,
            (_, _, _, true) => Right,
            _ => None,
        }
    }

    fn cursor_shape(self) -> wp_cursor_shape_device_v1::Shape {
        use wp_cursor_shape_device_v1::Shape;
        match (self.top, self.bottom, self.left, self.right) {
            (true, _, true, _) => Shape::NwResize,
            (true, _, _, true) => Shape::NeResize,
            (_, true, true, _) => Shape::SwResize,
            (_, true, _, true) => Shape::SeResize,
            (true, _, _, _) => Shape::NResize,
            (_, true, _, _) => Shape::SResize,
            (_, _, true, _) => Shape::WResize,
            (_, _, _, true) => Shape::EResize,
            _ => Shape::Default,
        }
    }
}

fn resize_edges_at(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    is_titlebar: bool,
) -> Option<ResizeEdges> {
    if width <= 0.0 || height <= 0.0 || x < 0.0 || x >= width || y < 0.0 || y >= height {
        return None;
    }
    let mut edges = ResizeEdges::default();
    if x < RESIZE_MARGIN {
        edges.left = true;
    } else if x >= width - RESIZE_MARGIN {
        edges.right = true;
    }
    if is_titlebar {
        if y < RESIZE_MARGIN {
            edges.top = true;
        }
    } else if y >= height - RESIZE_MARGIN {
        edges.bottom = true;
    }
    if edges.any() { Some(edges) } else { None }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct DisplayAckMessage {
    seq: u64,
    magic: u32,
    version: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct DisplayFrameMessage {
    magic: u32,
    version: u32,
    seq: u64,
    buffer_id: u64,
    width: u32,
    height: u32,
    stride: u32,
    format: u32,
    drm_fourcc: u32,
    flags: u32,
    drm_modifier: u64,
    drm_offset: u64,
    size: u64,
    reserved: [u32; 2],
}

fn parse_display_frame(bytes: &[u8]) -> Option<DisplayFrameMessage> {
    if bytes.len() != DISPLAY_FRAME_SIZE {
        return None;
    }
    let mut msg = DisplayFrameMessage::default();
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            (&mut msg as *mut DisplayFrameMessage).cast::<u8>(),
            DISPLAY_FRAME_SIZE,
        );
    }
    if msg.magic != DISPLAY_FRAME_MAGIC
        || msg.version != DISPLAY_FRAME_VERSION
        || msg.seq == 0
        || msg.width == 0
        || msg.height == 0
        || msg.width > MAX_DIMENSION
        || msg.height > MAX_DIMENSION
        || msg.stride < msg.width.saturating_mul(2)
        || msg.drm_fourcc == 0
        || msg.drm_offset > u32::MAX as u64
        || msg.drm_offset + (msg.stride as u64) * (msg.height as u64) > msg.size
    {
        return None;
    }
    Some(msg)
}

struct ReceivedFrame {
    msg: DisplayFrameMessage,
    fd: OwnedFd,
    fence: Option<OwnedFd>,
}

trait FenceCheck {
    fn signaled(&mut self) -> bool;
}

impl FenceCheck for OwnedFd {
    fn signaled(&mut self) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
        rc > 0 && (pfd.revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP)) != 0
    }
}

/// Android's Fence is normally a sync_file, but SurfaceFlinger can pass back
/// an eventfd that this presenter's own release acknowledgement signals. Waiting
/// on that eventfd before presenting the next frame deadlocks against the
/// compositor's buffer release, so treat it as already ready.
fn is_eventfd(fd: RawFd) -> bool {
    std::fs::read_link(format!("/proc/self/fd/{fd}"))
        .map(|target| target.to_string_lossy().contains("eventfd"))
        .unwrap_or(false)
}

fn connect_seqpacket(path: &Path) -> std::io::Result<UnixStream> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    let addr_len = std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1;
    if bytes.len() >= 108 || addr_len > std::mem::size_of::<libc::sockaddr_un>() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "display socket path too long",
        ));
    }
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            addr.sun_path.as_mut_ptr().cast::<u8>(),
            bytes.len(),
        );
        addr.sun_path[bytes.len()] = 0;
    }
    let rc = unsafe {
        libc::connect(
            fd,
            (&addr as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
            addr_len as libc::socklen_t,
        )
    };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(err);
    }
    Ok(unsafe { UnixStream::from_raw_fd(fd) })
}

struct DisplayFrameSocket {
    path: PathBuf,
    stream: Option<UnixStream>,
    warned: bool,
    pending_acks: Vec<u64>,
}

impl DisplayFrameSocket {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            stream: None,
            warned: false,
            pending_acks: Vec::new(),
        }
    }

    fn send_ack(&mut self, seq: u64) {
        if self.stream.is_none() {
            return;
        }
        self.pending_acks.push(seq);
        self.flush_acks();
    }

    fn flush_acks(&mut self) {
        while let Some(&seq) = self.pending_acks.first() {
            let Some(stream) = self.stream.as_ref() else {
                self.pending_acks.clear();
                return;
            };
            let ack = DisplayAckMessage {
                seq,
                magic: DISPLAY_ACK_MAGIC,
                version: DISPLAY_ACK_VERSION,
            };
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    (&ack as *const DisplayAckMessage).cast::<u8>(),
                    std::mem::size_of::<DisplayAckMessage>(),
                )
            };
            let rc = unsafe {
                libc::send(
                    stream.as_raw_fd(),
                    bytes.as_ptr().cast(),
                    bytes.len(),
                    libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT,
                )
            };
            if rc == bytes.len() as isize {
                self.pending_acks.remove(0);
                continue;
            }
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    return;
                }
            }
            eprintln!("droidlayer-presenter: display socket ack error");
            self.stream = None;
            self.pending_acks.clear();
            return;
        }
    }

    fn poll_fd(&self) -> RawFd {
        self.stream.as_ref().map(|s| s.as_raw_fd()).unwrap_or(-1)
    }

    fn ensure_connected(&mut self) {
        if self.stream.is_some() {
            return;
        }
        match connect_seqpacket(&self.path) {
            Ok(stream) => {
                let _ = stream.set_nonblocking(true);
                self.stream = Some(stream);
                self.warned = false;
                eprintln!(
                    "droidlayer-presenter: display socket connected at {}",
                    self.path.display()
                );
            }
            Err(e) => {
                if !self.warned {
                    self.warned = true;
                    eprintln!(
                        "droidlayer-presenter: display socket {} not ready: {e}",
                        self.path.display()
                    );
                }
            }
        }
    }

    fn try_receive(&mut self) -> Option<ReceivedFrame> {
        self.ensure_connected();
        let stream = self.stream.as_ref()?;
        let mut data = [0u8; 256];
        let mut control = [0u8; 256];
        let mut iov = libc::iovec {
            iov_base: data.as_mut_ptr().cast(),
            iov_len: data.len(),
        };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = control.len();
        let n = unsafe {
            libc::recvmsg(
                stream.as_raw_fd(),
                &mut msg,
                libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC,
            )
        };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock
                && err.kind() != std::io::ErrorKind::Interrupted
            {
                eprintln!("droidlayer-presenter: display socket error: {err}");
                self.stream = None;
                self.pending_acks.clear();
            }
            return None;
        }
        if n == 0 {
            eprintln!("droidlayer-presenter: display socket closed");
            self.stream = None;
            self.pending_acks.clear();
            return None;
        }
        let mut raw_fds: Vec<RawFd> = Vec::new();
        unsafe {
            let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
            while !cmsg.is_null() {
                if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                    let payload = (*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                    let count = payload / std::mem::size_of::<RawFd>();
                    let ptr = libc::CMSG_DATA(cmsg).cast::<RawFd>();
                    for i in 0..count {
                        let raw = std::ptr::read_unaligned(ptr.add(i));
                        if raw >= 0 {
                            raw_fds.push(raw);
                        }
                    }
                }
                cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
            }
        }
        let Some(parsed) = parse_display_frame(&data[..n as usize]) else {
            for raw in raw_fds {
                unsafe { libc::close(raw) };
            }
            eprintln!("droidlayer-presenter: malformed display frame message");
            return None;
        };
        if raw_fds.is_empty() {
            eprintln!("droidlayer-presenter: display frame without dma-buf fd");
            return None;
        }
        let mut iter = raw_fds.into_iter();
        let fd = unsafe { OwnedFd::from_raw_fd(iter.next().unwrap()) };
        let want_fence = (parsed.flags & DISPLAY_FRAME_FLAG_HAS_FENCE) != 0;
        let fence = iter
            .map(|raw| unsafe { OwnedFd::from_raw_fd(raw) })
            .find(|_| want_fence)
            .filter(|f| !is_eventfd(f.as_raw_fd()));
        Some(ReceivedFrame {
            msg: parsed,
            fd,
            fence,
        })
    }
}

/// Pick an Android density proportional to the window's linear size relative
/// to the 1280x720 reference display at 160 dpi. Keeping the dp viewport
/// roughly constant across window sizes makes UI elements scale with the
/// desktop window instead of becoming tiny in large windows or oversized in
/// small ones.
fn density_for_size(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return REFERENCE_DPI as u32;
    }
    let area_ratio = (width as f64 * height as f64) / (REFERENCE_WIDTH * REFERENCE_HEIGHT);
    let dpi = (REFERENCE_DPI * area_ratio.sqrt())
        .clamp(MIN_DPI, MAX_DPI)
        .round() as u32;
    if dpi % 2 == 0 { dpi } else { dpi + 1 }
}

/// Map pointer coordinates from the presented surface to the current Android
/// display size, clamping outside points to the display edges.
fn map_pointer_to_display(
    surface_x: f64,
    surface_y: f64,
    target_width: u32,
    target_height: u32,
    display_width: u32,
    display_height: u32,
) -> (f32, f32) {
    let sw = target_width.max(1) as f64;
    let sh = target_height.max(1) as f64;
    let dw = if display_width > 0 {
        display_width
    } else {
        target_width.max(1)
    } as f64;
    let dh = if display_height > 0 {
        display_height
    } else {
        target_height.max(1)
    } as f64;
    let x = (surface_x.clamp(0.0, sw) / sw * dw) as f32;
    let y = (surface_y.clamp(0.0, sh) / sh * dh) as f32;
    (x, y)
}

/// Translate Linux evdev mouse button codes into Android BUTTON_* bit masks.
fn mouse_button_mask(button: u32) -> Option<i32> {
    match button {
        0x110 => Some(1),
        0x111 => Some(2),
        0x112 => Some(4),
        0x113 => Some(8),
        0x114 => Some(16),
        _ => None,
    }
}

fn write_display_control(
    path: &Path,
    width: u32,
    height: u32,
    dpi: u32,
    seq: u64,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("cfg.tmp.{}", std::process::id()));
    let body = format!(
        "version=1
seq={seq}
width={width}
height={height}
dpi={dpi}
"
    );
    fs::write(&tmp, body).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("rename {}: {e}", path.display()));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct FrameHeader {
    seq: u64,
    width: u32,
    height: u32,
    stride: u32,
    data_offset: u32,
}

struct FrameSource {
    file: File,
    ptr: *mut u8,
    len: usize,
    path: PathBuf,
}

impl FrameSource {
    fn open(path: PathBuf) -> Result<Self, String> {
        let file = File::open(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let md = file
            .metadata()
            .map_err(|e| format!("stat {}: {e}", path.display()))?;
        let len = md.len() as usize;
        if len < FRAME_HEADER_SIZE {
            return Err(format!(
                "frame file {} is too small ({len} bytes)",
                path.display()
            ));
        }
        let fd = file.as_raw_fd();
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(format!(
                "mmap {}: {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self {
            file,
            ptr: ptr.cast::<u8>(),
            len,
            path,
        })
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    fn header(&self) -> Option<FrameHeader> {
        if self.len < 40 {
            return None;
        }
        let b = &self.bytes()[..40];
        let magic = u32::from_le_bytes(b[0..4].try_into().ok()?);
        let version = u32::from_le_bytes(b[4..8].try_into().ok()?);
        let seq = u64::from_le_bytes(b[8..16].try_into().ok()?);
        let width = u32::from_le_bytes(b[16..20].try_into().ok()?);
        let height = u32::from_le_bytes(b[20..24].try_into().ok()?);
        let stride = u32::from_le_bytes(b[24..28].try_into().ok()?);
        let format = u32::from_le_bytes(b[28..32].try_into().ok()?);
        let data_offset = u32::from_le_bytes(b[32..36].try_into().ok()?);
        if magic != FRAME_MAGIC
            || version != FRAME_VERSION
            || seq == 0
            || seq & 1 != 0
            || format != FRAME_FORMAT_BGRA8888
            || width == 0
            || height == 0
            || width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || stride < width.saturating_mul(4)
        {
            return None;
        }
        let end = (data_offset as u64).checked_add((stride as u64) * (height as u64))?;
        if end > self.len as u64 {
            return None;
        }
        Some(FrameHeader {
            seq,
            width,
            height,
            stride,
            data_offset,
        })
    }

    fn remap_if_grown(&mut self) -> Result<(), String> {
        let md = self
            .file
            .metadata()
            .map_err(|e| format!("stat {}: {e}", self.path.display()))?;
        let new_len = md.len() as usize;
        if new_len <= self.len || new_len < FRAME_HEADER_SIZE {
            return Ok(());
        }
        let old = self.ptr;
        let fd = self.file.as_raw_fd();
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                new_len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(format!(
                "remap {}: {}",
                self.path.display(),
                std::io::Error::last_os_error()
            ));
        }
        unsafe {
            libc::munmap(old.cast(), self.len);
        }
        self.ptr = ptr.cast::<u8>();
        self.len = new_len;
        Ok(())
    }

    fn seq(&self) -> u64 {
        if self.len < 16 {
            return 0;
        }
        let b = &self.bytes()[8..16];
        u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))
    }

    fn copy_frame_scaled(
        &self,
        hdr: &FrameHeader,
        dst: *mut u8,
        dst_width: usize,
        dst_height: usize,
        x_map: &mut Vec<usize>,
        mapped_src_width: &mut usize,
        mapped_dst_width: &mut usize,
    ) -> bool {
        let src_width = hdr.width as usize;
        let src_height = hdr.height as usize;
        let src_stride = hdr.stride as usize;
        let base = hdr.data_offset as usize;
        let dst_stride = dst_width.saturating_mul(4);
        if dst_width == 0
            || dst_height == 0
            || src_width == 0
            || src_height == 0
            || base + src_stride.saturating_mul(src_height) > self.len
            || src_width * 4 > src_stride
        {
            return false;
        }
        if src_width == dst_width && src_height == dst_height {
            for y in 0..src_height {
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        self.ptr.add(base + y * src_stride),
                        dst.add(y * dst_stride),
                        src_width * 4,
                    );
                }
            }
        } else {
            // Scale the current Android frame to fill the whole Wayland window
            // while Android is switching to the requested size. Once the
            // composer output matches the window, the exact-copy path above
            // runs and no scaling remains.
            let draw_w = dst_width;
            let draw_h = dst_height;
            if *mapped_src_width != src_width || *mapped_dst_width != draw_w {
                x_map.clear();
                x_map.reserve(draw_w);
                let mut sx = 0usize;
                let mut error = 0usize;
                for _ in 0..draw_w {
                    x_map.push(sx);
                    error += src_width;
                    while error >= draw_w {
                        error -= draw_w;
                        sx += 1;
                    }
                }
                *mapped_src_width = src_width;
                *mapped_dst_width = draw_w;
            }
            for y in 0..draw_h {
                let sy = y * src_height / draw_h;
                let src_row = unsafe { self.ptr.add(base + sy * src_stride) };
                let dst_row = unsafe { dst.add(y * dst_width * 4) };
                for (x, &sx) in x_map.iter().enumerate() {
                    unsafe {
                        std::ptr::copy_nonoverlapping(src_row.add(sx * 4), dst_row.add(x * 4), 4);
                    }
                }
            }
        }
        fence(Ordering::SeqCst);
        self.seq() == hdr.seq
    }
}

impl Drop for FrameSource {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr.cast(), self.len);
        }
    }
}

struct ShmBuffer {
    buffer: wl_buffer::WlBuffer,
    ptr: *mut u8,
    len: usize,
    busy: bool,
}

impl Drop for ShmBuffer {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr.cast(), self.len);
        }
    }
}

struct DmabufBuffer {
    buffer: wl_buffer::WlBuffer,
    buffer_id: u64,
    width: u32,
    height: u32,
    stride: u32,
    offset: u64,
    modifier: u64,
    fourcc: u32,
    busy: bool,
    seq: u64,
    _fd: OwnedFd,
}

#[derive(Debug, Clone, Copy)]
enum BufferSlot {
    Shm(usize),
    Dmabuf(usize),
}

struct HostFetchResult {
    seq: u64,
    mime: String,
    data: Option<Vec<u8>>,
}

const MAX_CLIPBOARD_BYTES: usize = 64 * 1024 * 1024;

fn make_pipe() -> Result<(OwnedFd, OwnedFd), std::io::Error> {
    let mut fds = [0i32; 2];
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((read_fd, write_fd))
}

struct State {
    display_id: u64,
    title: String,
    app_id: String,
    control_path: PathBuf,
    input_path: PathBuf,
    back_file: Option<PathBuf>,
    icon_path: Option<PathBuf>,
    icon: Option<titlebar::IconImage>,
    back_available: bool,
    last_back_check: Instant,
    last_icon_check: Instant,
    last_button_serial: Option<u32>,
    pointer_resizing: bool,
    titlebar_dirty: bool,
    pointer_on_titlebar: bool,
    maximized: bool,
    input_client: Option<UnixStream>,
    input_pending: Vec<u8>,
    clipboard_socket: Option<PathBuf>,
    clipboard_client: Option<UnixStream>,
    clipboard_pending: Vec<u8>,
    clipboard_read_buf: Vec<u8>,
    last_input_serial: Option<u32>,
    keyboard_focused: bool,
    data_device_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    data_device: Option<wl_data_device::WlDataDevice>,
    own_source: Option<wl_data_source::WlDataSource>,
    own_source_data: HashMap<String, Vec<u8>>,
    own_source_mimes: Vec<String>,
    current_offer: Option<wl_data_offer::WlDataOffer>,
    pending_offer: Option<wl_data_offer::WlDataOffer>,
    pending_offer_mimes: Vec<String>,
    selection_seq: u64,
    pending_fetch_seq: u64,
    pending_fetch_remaining: usize,
    pending_fetch_data: HashMap<String, Vec<u8>>,
    fetch_tx: Sender<HostFetchResult>,
    fetch_rx: Receiver<HostFetchResult>,
    key_translator: input::KeyTranslator,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_shape_manager: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    cursor_shape_device: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    pointer_surface_x: f64,
    pointer_surface_y: f64,
    pointer_enter_serial: Option<u32>,
    pointer_entered: bool,
    pointer_hovering: bool,
    pointer_buttons: i32,
    pointer_axis120_seen: bool,
    pointer_axis_v120: f64,
    pointer_axis_h120: f64,
    pointer_axis_v: f64,
    pointer_axis_h: f64,
    display_width: u32,
    display_height: u32,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    dmabuf: Option<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    viewport: Option<wp_viewport::WpViewport>,
    dmabuf_buffers: Vec<DmabufBuffer>,
    last_viewport: (u32, u32, u32, u32),
    last_opaque: (u32, u32),
    dmabuf_active: bool,
    pending_release_acks: Vec<u64>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    decoration_manager: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
    subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    content_surface: Option<wl_surface::WlSurface>,
    content_subsurface: Option<wl_subsurface::WlSubsurface>,
    parent_buffer: Option<wl_buffer::WlBuffer>,
    parent_width: u32,
    parent_height: u32,
    surface: Option<wl_surface::WlSurface>,
    xdg_surface: Option<xdg_surface::XdgSurface>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    configured: bool,
    running: bool,
    pending_size: Option<(u32, u32)>,
    target_width: u32,
    target_height: u32,
    presented_width: u32,
    presented_height: u32,
    width: u32,
    height: u32,
    buffers: Vec<ShmBuffer>,
    x_map: Vec<usize>,
    mapped_src_width: usize,
    mapped_dst_width: usize,
    published_width: u32,
    published_height: u32,
    published_dpi: u32,
    publish_seq: u64,
    settle_since: Option<Instant>,
}

impl State {
    fn new(
        display_id: u64,
        title: String,
        app_id: String,
        control_path: PathBuf,
        input_path: PathBuf,
        back_file: Option<PathBuf>,
        icon_path: Option<PathBuf>,
        clipboard_socket: Option<PathBuf>,
    ) -> Self {
        let icon = icon_path
            .as_ref()
            .and_then(|path| titlebar::load_icon(path));
        let (fetch_tx, fetch_rx) = mpsc::channel();
        Self {
            display_id,
            title,
            app_id,
            control_path,
            input_path,
            back_file,
            icon_path,
            icon,
            back_available: false,
            last_back_check: Instant::now(),
            last_icon_check: Instant::now(),
            last_button_serial: None,
            pointer_resizing: false,
            titlebar_dirty: false,
            pointer_on_titlebar: false,
            maximized: false,
            input_client: None,
            input_pending: Vec::new(),
            clipboard_socket,
            clipboard_client: None,
            clipboard_pending: Vec::new(),
            clipboard_read_buf: Vec::new(),
            last_input_serial: None,
            keyboard_focused: false,
            data_device_manager: None,
            data_device: None,
            own_source: None,
            own_source_data: HashMap::new(),
            own_source_mimes: Vec::new(),
            current_offer: None,
            pending_offer: None,
            pending_offer_mimes: Vec::new(),
            selection_seq: 0,
            pending_fetch_seq: 0,
            pending_fetch_remaining: 0,
            pending_fetch_data: HashMap::new(),
            fetch_tx,
            fetch_rx,
            key_translator: input::KeyTranslator::new(),
            seat: None,
            pointer: None,
            keyboard: None,
            cursor_shape_manager: None,
            cursor_shape_device: None,
            pointer_surface_x: 0.0,
            pointer_surface_y: 0.0,
            pointer_enter_serial: None,
            pointer_entered: false,
            pointer_hovering: false,
            pointer_buttons: 0,
            pointer_axis120_seen: false,
            pointer_axis_v120: 0.0,
            pointer_axis_h120: 0.0,
            pointer_axis_v: 0.0,
            pointer_axis_h: 0.0,
            display_width: 0,
            display_height: 0,
            compositor: None,
            shm: None,
            dmabuf: None,
            viewporter: None,
            viewport: None,
            dmabuf_buffers: Vec::new(),
            last_viewport: (0, 0, 0, 0),
            last_opaque: (0, 0),
            dmabuf_active: false,
            pending_release_acks: Vec::new(),
            wm_base: None,
            decoration_manager: None,
            decoration: None,
            subcompositor: None,
            content_surface: None,
            content_subsurface: None,
            parent_buffer: None,
            parent_width: 0,
            parent_height: 0,
            surface: None,
            xdg_surface: None,
            toplevel: None,
            configured: false,
            running: true,
            pending_size: None,
            target_width: 0,
            target_height: 0,
            presented_width: 0,
            presented_height: 0,
            width: 0,
            height: 0,
            buffers: Vec::new(),
            x_map: Vec::new(),
            mapped_src_width: 0,
            mapped_dst_width: 0,
            published_width: 0,
            published_height: 0,
            published_dpi: 0,
            publish_seq: 0,
            settle_since: None,
        }
    }

    fn send_input(&mut self, command: String) {
        if !self.back_available && is_back_key_command(&command) {
            return;
        }
        if self.input_client.is_none() {
            self.try_connect_input();
        }
        if self.input_client.is_none() {
            return;
        }
        if self.input_pending.len() > 262144 {
            self.input_pending.clear();
        }
        for line in command.split_inclusive('\n') {
            self.input_pending
                .extend_from_slice(format!("{} {line}", self.display_id).as_bytes());
        }
    }

    fn try_connect_input(&mut self) {
        if self.input_client.is_some() {
            return;
        }
        if let Ok(stream) = std::os::unix::net::UnixStream::connect(&self.input_path) {
            if stream.set_nonblocking(true).is_ok() {
                self.input_client = Some(stream);
                self.input_pending.clear();
            }
        }
    }

    fn flush_input(&mut self) {
        if self.input_client.is_none() {
            self.input_pending.clear();
            return;
        }
        let mut written = 0usize;
        let mut failed = false;
        if let Some(client) = self.input_client.as_mut() {
            while written < self.input_pending.len() {
                match client.write(&self.input_pending[written..]) {
                    Ok(0) => {
                        failed = true;
                        break;
                    }
                    Ok(n) => written += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
        }
        if written > 0 {
            self.input_pending.drain(..written);
        }
        if failed {
            eprintln!("droidlayer-presenter: input bridge disconnected");
            self.input_client = None;
            self.input_pending.clear();
        }
    }

    fn handle_input_io(&mut self) {
        if self.input_client.is_none() {
            self.try_connect_input();
        }
        self.flush_input();
    }

    fn queue_clipboard_line(&mut self, line: &str) {
        if self.clipboard_pending.len() > 16 * 1024 * 1024 {
            return;
        }
        self.clipboard_pending.extend_from_slice(line.as_bytes());
        self.clipboard_pending.push(b'\n');
    }

    fn send_clipboard_json(&mut self, value: JsonValue) {
        if self.clipboard_client.is_none() {
            return;
        }
        if let Ok(line) = serde_json::to_string(&value) {
            self.queue_clipboard_line(&line);
        }
    }

    fn send_clipboard_focus(&mut self, focused: bool) {
        if self.clipboard_client.is_none() {
            return;
        }
        self.send_clipboard_json(json!({"op": "focus", "focused": focused}));
    }

    fn try_connect_clipboard(&mut self) {
        if self.clipboard_client.is_some() {
            return;
        }
        let Some(path) = self.clipboard_socket.as_ref() else {
            return;
        };
        if let Ok(stream) = UnixStream::connect(path) {
            if stream.set_nonblocking(true).is_ok() {
                self.clipboard_client = Some(stream);
                self.clipboard_pending.clear();
                self.clipboard_read_buf.clear();
                let register = json!({
                    "op": "register",
                    "role": "presenter",
                    "display_id": self.display_id,
                });
                if let Ok(line) = serde_json::to_string(&register) {
                    self.queue_clipboard_line(&line);
                }
                if self.keyboard_focused {
                    self.send_clipboard_focus(true);
                }
            }
        }
    }

    fn flush_clipboard(&mut self) {
        if self.clipboard_client.is_none() {
            self.clipboard_pending.clear();
            return;
        }
        let mut written = 0usize;
        let mut failed = false;
        if let Some(client) = self.clipboard_client.as_mut() {
            while written < self.clipboard_pending.len() {
                match client.write(&self.clipboard_pending[written..]) {
                    Ok(0) => {
                        failed = true;
                        break;
                    }
                    Ok(n) => written += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
        }
        if written > 0 {
            self.clipboard_pending.drain(..written);
        }
        if failed {
            eprintln!("droidlayer-presenter: clipboard broker disconnected");
            self.clipboard_client = None;
            self.clipboard_pending.clear();
            self.clipboard_read_buf.clear();
            if let Some(source) = self.own_source.take() {
                source.destroy();
            }
            self.own_source_data.clear();
            self.own_source_mimes.clear();
        }
    }

    fn handle_clipboard_io(&mut self, qh: &QueueHandle<Self>) {
        self.try_connect_clipboard();
        self.flush_clipboard();
        let mut disconnected = false;
        if let Some(client) = self.clipboard_client.as_mut() {
            let mut buf = [0u8; 8192];
            loop {
                match client.read(&mut buf) {
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(n) => {
                        self.clipboard_read_buf.extend_from_slice(&buf[..n]);
                        if self.clipboard_read_buf.len() > 16 * 1024 * 1024 {
                            disconnected = true;
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.clipboard_client = None;
            self.clipboard_pending.clear();
            self.clipboard_read_buf.clear();
            if let Some(source) = self.own_source.take() {
                source.destroy();
            }
            self.own_source_data.clear();
            self.own_source_mimes.clear();
        }
        let mut lines = Vec::new();
        while let Some(pos) = self.clipboard_read_buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.clipboard_read_buf.drain(..=pos).collect();
            if let Ok(text) = String::from_utf8(line) {
                let text = text.trim();
                if !text.is_empty() {
                    lines.push(text.to_string());
                }
            }
        }
        for line in lines {
            self.handle_clipboard_request(&line, qh);
        }
        self.flush_clipboard();
    }

    fn handle_clipboard_request(&mut self, line: &str, qh: &QueueHandle<Self>) {
        let Ok(req) = serde_json::from_str::<JsonValue>(line) else {
            return;
        };
        if req.get("op").and_then(|v| v.as_str()) == Some("set_selection") {
            self.handle_set_selection(&req, qh);
        }
    }

    fn handle_set_selection(&mut self, req: &JsonValue, qh: &QueueHandle<Self>) {
        let req_id = req.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        let clear = req.get("clear").and_then(|v| v.as_bool()).unwrap_or(false);
        let mut mimes = Vec::new();
        let mut data = HashMap::new();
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
                if let Some(encoded) = value.as_str() {
                    if let Ok(bytes) = BASE64.decode(encoded) {
                        data.insert(mime.clone(), bytes);
                    }
                }
            }
        }
        let Some(serial) = self
            .last_input_serial
            .or(self.last_button_serial)
            .or(self.pointer_enter_serial)
        else {
            self.send_clipboard_json(
                json!({"op": "set_selection_result", "id": req_id, "ok": false, "error": "no input serial"}),
            );
            return;
        };
        let (Some(device), Some(manager)) =
            (self.data_device.clone(), self.data_device_manager.clone())
        else {
            self.send_clipboard_json(
                json!({"op": "set_selection_result", "id": req_id, "ok": false, "error": "no data device"}),
            );
            return;
        };
        if let Some(old) = self.own_source.take() {
            old.destroy();
        }
        self.own_source_data.clear();
        self.own_source_mimes.clear();
        if clear || mimes.is_empty() || data.is_empty() {
            device.set_selection(None, serial);
            self.send_clipboard_json(
                json!({"op": "set_selection_result", "id": req_id, "ok": true}),
            );
            return;
        }
        let source = manager.create_data_source(qh, ());
        let mut offered = Vec::new();
        for (alias, key) in mime_aliases(&mimes) {
            if offered.iter().any(|m: &String| m == &alias) {
                continue;
            }
            let Some(bytes) = data.get(&key) else {
                continue;
            };
            source.offer(alias.clone());
            offered.push(alias.clone());
            self.own_source_data.insert(alias, bytes.clone());
        }
        if offered.is_empty() {
            source.destroy();
            device.set_selection(None, serial);
            self.send_clipboard_json(
                json!({"op": "set_selection_result", "id": req_id, "ok": true}),
            );
            return;
        }
        self.own_source_mimes = offered;
        self.own_source = Some(source.clone());
        device.set_selection(Some(&source), serial);
        self.send_clipboard_json(json!({"op": "set_selection_result", "id": req_id, "ok": true}));
    }

    fn start_host_fetch(&mut self, offer: &wl_data_offer::WlDataOffer, offered_mimes: &[String]) {
        self.selection_seq = self.selection_seq.saturating_add(1);
        let seq = self.selection_seq;
        self.pending_fetch_data.clear();
        self.pending_fetch_seq = seq;
        let transfers = select_host_transfers(offered_mimes);
        if transfers.is_empty() {
            self.pending_fetch_remaining = 0;
            self.send_host_clipboard();
            return;
        }
        self.pending_fetch_remaining = transfers.len();
        for (wire_mime, canonical_mime) in transfers {
            let Ok((read_fd, write_fd)) = make_pipe() else {
                self.pending_fetch_remaining = self.pending_fetch_remaining.saturating_sub(1);
                continue;
            };
            offer.receive(wire_mime, write_fd.as_fd());
            drop(write_fd);
            let tx = self.fetch_tx.clone();
            let spawned = std::thread::Builder::new()
                .name("clipboard-receive".into())
                .stack_size(256 * 1024)
                .spawn(move || {
                    let mut file = File::from(read_fd);
                    let mut bytes = Vec::new();
                    let result = std::io::Read::by_ref(&mut file)
                        .take((MAX_CLIPBOARD_BYTES + 1) as u64)
                        .read_to_end(&mut bytes)
                        .ok()
                        .filter(|_| bytes.len() <= MAX_CLIPBOARD_BYTES);
                    let _ = tx.send(HostFetchResult {
                        seq,
                        mime: canonical_mime,
                        data: result.map(|_| bytes),
                    });
                });
            if spawned.is_err() {
                self.pending_fetch_remaining = self.pending_fetch_remaining.saturating_sub(1);
            }
        }
        if self.pending_fetch_remaining == 0 {
            self.send_host_clipboard();
        }
    }

    fn poll_clipboard_fetch(&mut self) {
        let mut completed = false;
        while let Ok(result) = self.fetch_rx.try_recv() {
            if result.seq != self.pending_fetch_seq || self.pending_fetch_remaining == 0 {
                continue;
            }
            if let Some(bytes) = result.data {
                self.pending_fetch_data.insert(result.mime, bytes);
            }
            self.pending_fetch_remaining = self.pending_fetch_remaining.saturating_sub(1);
            if self.pending_fetch_remaining == 0 {
                completed = true;
            }
        }
        if completed {
            self.send_host_clipboard();
        }
    }

    fn send_host_clipboard(&mut self) {
        let mut mimes: Vec<String> = self.pending_fetch_data.keys().cloned().collect();
        mimes.sort();
        let mut data = serde_json::Map::new();
        for mime in &mimes {
            if let Some(bytes) = self.pending_fetch_data.get(mime) {
                data.insert(mime.clone(), JsonValue::String(BASE64.encode(bytes)));
            }
        }
        self.send_clipboard_json(json!({
            "op": "host_clipboard",
            "display_id": self.display_id,
            "mimes": mimes,
            "data": data,
        }));
    }

    fn try_init_data_device(&mut self, qh: &QueueHandle<Self>) {
        if self.data_device.is_some() {
            return;
        }
        let (Some(manager), Some(seat)) = (self.data_device_manager.as_ref(), self.seat.as_ref())
        else {
            return;
        };
        let device = manager.get_data_device(seat, qh, ());
        self.data_device = Some(device);
    }

    fn try_init_cursor_device(&mut self, qh: &QueueHandle<Self>) {
        if self.cursor_shape_device.is_some() {
            return;
        }
        let (Some(manager), Some(pointer)) =
            (self.cursor_shape_manager.as_ref(), self.pointer.as_ref())
        else {
            return;
        };
        let device = manager.get_pointer(pointer, qh, ());
        if let Some(serial) = self.pointer_enter_serial {
            device.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
        }
        self.cursor_shape_device = Some(device);
    }

    fn apply_cursor(&mut self, shape: wp_cursor_shape_device_v1::Shape) {
        let Some(device) = self.cursor_shape_device.as_ref() else {
            return;
        };
        let Some(serial) = self.pointer_enter_serial.or(self.last_button_serial) else {
            return;
        };
        device.set_shape(serial, shape);
    }

    fn resize_edges_at_pointer(&self) -> Option<ResizeEdges> {
        if self.pointer_on_titlebar {
            resize_edges_at(
                self.pointer_surface_x,
                self.pointer_surface_y,
                self.target_width as f64,
                TITLEBAR_HEIGHT as f64,
                true,
            )
        } else {
            resize_edges_at(
                self.pointer_surface_x,
                self.pointer_surface_y,
                self.target_width as f64,
                self.target_height as f64,
                false,
            )
        }
    }

    fn update_pointer_cursor(&mut self) {
        if let Some(edges) = self.resize_edges_at_pointer() {
            self.apply_cursor(edges.cursor_shape());
            return;
        }
        let shape = if self.pointer_on_titlebar {
            let hit = titlebar::hit_test(
                self.pointer_surface_x,
                self.pointer_surface_y,
                self.target_width as f64,
                self.back_available,
            );
            match hit {
                TitlebarHit::Back
                | TitlebarHit::Minimize
                | TitlebarHit::Maximize
                | TitlebarHit::Close => wp_cursor_shape_device_v1::Shape::Pointer,
                TitlebarHit::Drag => wp_cursor_shape_device_v1::Shape::Grab,
                TitlebarHit::None => wp_cursor_shape_device_v1::Shape::Default,
            }
        } else {
            wp_cursor_shape_device_v1::Shape::Default
        };
        self.apply_cursor(shape);
    }

    fn push_motion(
        &mut self,
        action: i32,
        action_button: i32,
        hscroll: f32,
        vscroll: f32,
        button_state: Option<i32>,
    ) {
        let content_y = self.pointer_surface_y;
        let (x, y) = map_pointer_to_display(
            self.pointer_surface_x,
            content_y,
            self.target_width,
            self.target_height,
            self.display_width,
            self.display_height,
        );
        let buttons = button_state.unwrap_or(self.pointer_buttons);
        let meta = self.key_translator.meta();
        let command = format!(
            "M {action} {x:.2} {y:.2} {meta} {buttons} {action_button} {} {hscroll:.6} {vscroll:.6}
",
            input::SOURCE_MOUSE
        );
        self.send_input(command);
    }

    fn pointer_enter(&mut self, x: f64, y: f64) {
        self.pointer_surface_x = x;
        self.pointer_surface_y = y;
        if self.pointer_on_titlebar || self.pointer_entered {
            return;
        }
        self.pointer_entered = true;
        if self.pointer_buttons == 0 {
            self.pointer_hovering = true;
            self.push_motion(input::ACTION_HOVER_ENTER, 0, 0.0, 0.0, None);
        }
    }

    fn pointer_motion(&mut self, x: f64, y: f64) {
        self.pointer_surface_x = x;
        self.pointer_surface_y = y;
        if self.pointer_resizing {
            return;
        }
        if self.pointer_on_titlebar {
            self.update_pointer_cursor();
            return;
        }
        if !self.pointer_entered {
            return;
        }
        self.update_pointer_cursor();
        if self.pointer_buttons != 0 {
            self.push_motion(input::ACTION_MOVE, 0, 0.0, 0.0, None);
        } else {
            self.pointer_hovering = true;
            self.push_motion(input::ACTION_HOVER_MOVE, 0, 0.0, 0.0, None);
        }
    }

    fn pointer_leave(&mut self) {
        if !self.pointer_entered {
            return;
        }
        if self.pointer_buttons != 0 {
            let mut mask = 1;
            while mask <= 16 {
                if self.pointer_buttons & mask != 0 {
                    let old = self.pointer_buttons;
                    let new = old & !mask;
                    self.pointer_buttons = new;
                    self.push_motion(input::ACTION_BUTTON_RELEASE, mask, 0.0, 0.0, Some(new));
                }
                mask <<= 1;
            }
            self.push_motion(input::ACTION_UP, 0, 0.0, 0.0, Some(0));
            self.pointer_hovering = true;
            self.push_motion(input::ACTION_HOVER_MOVE, 0, 0.0, 0.0, Some(0));
        }
        if self.pointer_hovering {
            self.push_motion(
                input::ACTION_HOVER_EXIT,
                0,
                0.0,
                0.0,
                Some(self.pointer_buttons),
            );
            self.pointer_hovering = false;
        }
        if self.pointer_on_titlebar {
            self.apply_cursor(wp_cursor_shape_device_v1::Shape::Default);
        }
        self.pointer_entered = false;
        self.pointer_on_titlebar = false;
        self.pointer_resizing = false;
    }

    fn titlebar_click(&mut self, serial: u32) {
        let hit = titlebar::hit_test(
            self.pointer_surface_x,
            self.pointer_surface_y,
            self.target_width as f64,
            self.back_available,
        );
        match hit {
            TitlebarHit::Back => {
                if self.back_available {
                    self.send_input(String::from("B\n"));
                }
            }
            TitlebarHit::Close => {
                self.running = false;
            }
            TitlebarHit::Minimize => {
                if let Some(toplevel) = self.toplevel.as_ref() {
                    toplevel.set_minimized();
                }
            }
            TitlebarHit::Maximize => {
                self.maximized = !self.maximized;
                if let Some(toplevel) = self.toplevel.as_ref() {
                    if self.maximized {
                        toplevel.set_maximized();
                    } else {
                        toplevel.unset_maximized();
                    }
                }
                self.titlebar_dirty = true;
            }
            TitlebarHit::Drag => {
                if let (Some(toplevel), Some(seat)) = (self.toplevel.as_ref(), self.seat.as_ref()) {
                    toplevel._move(seat, serial);
                }
            }
            TitlebarHit::None => {}
        }
    }

    fn pointer_button(&mut self, button: u32, pressed: bool, serial: u32) {
        self.last_button_serial = Some(serial);
        if self.pointer_resizing {
            if !pressed {
                self.pointer_resizing = false;
            }
            return;
        }
        if pressed && button == 0x110 {
            if let Some(edges) = self.resize_edges_at_pointer() {
                if let (Some(toplevel), Some(seat)) = (self.toplevel.as_ref(), self.seat.as_ref()) {
                    toplevel.resize(seat, serial, edges.to_xdg());
                    self.pointer_resizing = true;
                    return;
                }
            }
        }
        if self.pointer_on_titlebar {
            if pressed && button == 0x110 {
                self.titlebar_click(serial);
            }
            return;
        }
        let Some(mask) = mouse_button_mask(button) else {
            return;
        };
        if pressed {
            if self.pointer_buttons & mask != 0 {
                return;
            }
            let was_down = self.pointer_buttons != 0;
            let new_state = self.pointer_buttons | mask;
            self.pointer_buttons = new_state;
            if !was_down {
                self.pointer_hovering = false;
                self.push_motion(input::ACTION_DOWN, 0, 0.0, 0.0, Some(new_state));
            }
            self.push_motion(input::ACTION_BUTTON_PRESS, mask, 0.0, 0.0, Some(new_state));
        } else {
            if self.pointer_buttons & mask == 0 {
                return;
            }
            let old_state = self.pointer_buttons;
            let new_state = old_state & !mask;
            self.pointer_buttons = new_state;
            self.push_motion(
                input::ACTION_BUTTON_RELEASE,
                mask,
                0.0,
                0.0,
                Some(new_state),
            );
            if old_state != 0 && new_state == 0 {
                self.push_motion(input::ACTION_UP, 0, 0.0, 0.0, Some(0));
                self.pointer_hovering = true;
                self.push_motion(input::ACTION_HOVER_MOVE, 0, 0.0, 0.0, Some(0));
            }
        }
    }

    fn pointer_axis_value120(&mut self, vertical: bool, value120: i32) {
        self.pointer_axis120_seen = true;
        if vertical {
            self.pointer_axis_v120 += value120 as f64;
        } else {
            self.pointer_axis_h120 += value120 as f64;
        }
    }

    fn pointer_axis_legacy(&mut self, vertical: bool, value: f64) {
        if vertical {
            self.pointer_axis_v += value;
        } else {
            self.pointer_axis_h += value;
        }
    }

    fn pointer_frame(&mut self) {
        let (v, h) = if self.pointer_axis120_seen {
            (
                self.pointer_axis_v120 / 120.0,
                self.pointer_axis_h120 / 120.0,
            )
        } else {
            (self.pointer_axis_v / 15.0, self.pointer_axis_h / 15.0)
        };
        self.pointer_axis120_seen = false;
        self.pointer_axis_v120 = 0.0;
        self.pointer_axis_h120 = 0.0;
        self.pointer_axis_v = 0.0;
        self.pointer_axis_h = 0.0;
        if v == 0.0 && h == 0.0 {
            return;
        }
        if self.pointer_resizing || self.pointer_on_titlebar || !self.pointer_entered {
            return;
        }
        if self.pointer_buttons == 0 {
            self.pointer_hovering = true;
            self.push_motion(input::ACTION_HOVER_MOVE, 0, 0.0, 0.0, None);
        }
        self.push_motion(input::ACTION_SCROLL, 0, h as f32, (-v) as f32, None);
    }

    fn maybe_publish_display_control(&mut self) {
        let Some(since) = self.settle_since else {
            return;
        };
        if self.target_width == 0 || self.target_height == 0 {
            return;
        }
        if since.elapsed() < RESIZE_SETTLE_DELAY {
            return;
        }
        let width = self.target_width;
        let height = self.target_height;
        let dpi = density_for_size(width, height);
        if (width, height, dpi)
            == (
                self.published_width,
                self.published_height,
                self.published_dpi,
            )
        {
            self.settle_since = None;
            return;
        }
        self.publish_seq = self.publish_seq.wrapping_add(1);
        match write_display_control(&self.control_path, width, height, dpi, self.publish_seq) {
            Ok(()) => {
                self.published_width = width;
                self.published_height = height;
                self.published_dpi = dpi;
                self.settle_since = None;
                eprintln!(
                    "droidlayer-presenter: requested Android display {width}x{height} at {dpi} dpi"
                );
            }
            Err(e) => {
                self.settle_since = Some(Instant::now());
                eprintln!("droidlayer-presenter: write display control: {e}");
            }
        }
    }

    fn try_create_decoration(&mut self, qh: &QueueHandle<Self>) {
        if self.decoration.is_some() {
            return;
        }
        let (Some(manager), Some(toplevel), Some(surface)) = (
            self.decoration_manager.as_ref(),
            self.toplevel.as_ref(),
            self.surface.as_ref(),
        ) else {
            return;
        };
        let decoration = manager.get_toplevel_decoration(toplevel, qh, ());
        decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide);
        surface.commit();
        self.decoration = Some(decoration);
    }

    fn poll_back_file(&mut self) -> bool {
        if self.last_back_check.elapsed() < Duration::from_millis(100) {
            return false;
        }
        self.last_back_check = Instant::now();
        let Some(path) = self.back_file.as_ref() else {
            return false;
        };
        let next = fs::read_to_string(path)
            .map(|s| s.trim() == "1")
            .unwrap_or(self.back_available);
        if next != self.back_available {
            self.back_available = next;
            self.titlebar_dirty = true;
            true
        } else {
            false
        }
    }

    fn poll_icon(&mut self) -> bool {
        if self.icon.is_some() {
            return false;
        }
        if self.last_icon_check.elapsed() < Duration::from_millis(200) {
            return false;
        }
        self.last_icon_check = Instant::now();
        let Some(path) = self.icon_path.as_ref() else {
            return false;
        };
        if let Some(icon) = titlebar::load_icon(path) {
            self.icon = Some(icon);
            self.titlebar_dirty = true;
            true
        } else {
            false
        }
    }

    fn set_content_opaque(&self, width: u32, height: u32, qh: &QueueHandle<Self>) {
        let (Some(compositor), Some(content)) =
            (self.compositor.as_ref(), self.content_surface.as_ref())
        else {
            return;
        };
        if width == 0 || height == 0 {
            return;
        }
        let region = compositor.create_region(qh, ());
        region.add(0, 0, width as i32, height as i32);
        content.set_opaque_region(Some(&region));
        region.destroy();
    }

    fn ensure_subsurface(&mut self, qh: &QueueHandle<Self>) {
        if self.surface.is_none() {
            return;
        }
        if self.content_surface.is_none() {
            if let Some(compositor) = self.compositor.as_ref() {
                self.content_surface = Some(compositor.create_surface(qh, ()));
            }
        }
        if self.content_subsurface.is_none() {
            if let (Some(subcompositor), Some(content), Some(surface)) = (
                self.subcompositor.as_ref(),
                self.content_surface.as_ref(),
                self.surface.as_ref(),
            ) {
                let sub = subcompositor.get_subsurface(content, surface, qh, ());
                self.content_subsurface = Some(sub.clone());
                sub.set_position(0, TITLEBAR_HEIGHT as i32);
            }
        }
    }

    fn ensure_parent_buffer(
        &mut self,
        qh: &QueueHandle<Self>,
        width: u32,
        height: u32,
        force: bool,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        if !force
            && self.parent_buffer.is_some()
            && self.parent_width == width
            && self.parent_height == height
        {
            return;
        }
        let (Some(shm), Some(surface)) = (self.shm.as_ref(), self.surface.as_ref()) else {
            return;
        };
        let Some(size) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .and_then(|v| i32::try_from(v).ok())
        else {
            return;
        };
        let fd =
            unsafe { libc::memfd_create(b"droidlayer-bg\0".as_ptr().cast(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return;
        }
        if unsafe { libc::ftruncate(fd, size as libc::off_t) } != 0 {
            unsafe { libc::close(fd) };
            return;
        }
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            unsafe { libc::close(fd) };
            return;
        }
        unsafe {
            let pixels =
                std::slice::from_raw_parts_mut(ptr.cast::<u32>(), width as usize * height as usize);
            titlebar::render_titlebar(
                pixels,
                width,
                height,
                &self.title,
                self.back_available,
                self.maximized,
                self.icon.as_ref(),
            );
            libc::munmap(ptr.cast::<libc::c_void>(), size as usize);
        }
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        let pool = shm.create_pool(owned.as_fd(), size, qh, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Argb8888,
            qh,
            BufferSlot::Shm(usize::MAX),
        );
        pool.destroy();
        if let Some(old) = self.parent_buffer.take() {
            old.destroy();
        }
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, width as i32, height as i32);
        if let Some(xs) = self.xdg_surface.as_ref() {
            xs.set_window_geometry(0, 0, width as i32, height as i32);
        }
        surface.commit();
        self.parent_buffer = Some(buffer);
        self.parent_width = width;
        self.parent_height = height;
    }

    fn try_init_viewport(&mut self, qh: &QueueHandle<Self>) {
        if self.viewport.is_some() {
            return;
        }
        let (Some(manager), Some(surface)) =
            (self.viewporter.as_ref(), self.content_surface.as_ref())
        else {
            return;
        };
        let viewport = manager.get_viewport(surface, qh, ());
        self.viewport = Some(viewport);
    }

    fn try_init_window(&mut self, qh: &QueueHandle<Self>) {
        if self.surface.is_some() {
            return;
        }
        let (Some(compositor), Some(wm_base)) = (self.compositor.as_ref(), self.wm_base.as_ref())
        else {
            return;
        };
        let surface = compositor.create_surface(qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, qh, ());
        let toplevel = xdg_surface.get_toplevel(qh, ());
        toplevel.set_title(self.title.clone());
        toplevel.set_app_id(self.app_id.clone());
        surface.commit();
        self.surface = Some(surface);
        self.xdg_surface = Some(xdg_surface);
        self.toplevel = Some(toplevel);
        self.try_create_decoration(qh);
        self.ensure_subsurface(qh);
        self.try_init_viewport(qh);
    }

    fn ensure_buffers(&mut self, width: u32, height: u32, qh: &QueueHandle<Self>) -> bool {
        if width == self.width && height == self.height && !self.buffers.is_empty() {
            return true;
        }
        if let Some(buffer) = self.parent_buffer.take() {
            buffer.destroy();
        }
        for b in self.buffers.drain(..) {
            b.buffer.destroy();
        }
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        self.width = width;
        self.height = height;
        let Some(shm) = self.shm.as_ref() else {
            return false;
        };
        let stride = width * 4;
        let size = match (stride as usize).checked_mul(height as usize) {
            Some(v) if v > 0 && v <= i32::MAX as usize => v,
            _ => return false,
        };
        for index in 0..2usize {
            let fd = unsafe {
                libc::memfd_create(b"droidlayer-frame\0".as_ptr().cast(), libc::MFD_CLOEXEC)
            };
            if fd < 0 {
                eprintln!(
                    "droidlayer-presenter: memfd_create failed: {}",
                    std::io::Error::last_os_error()
                );
                return false;
            }
            if unsafe { libc::ftruncate(fd, size as libc::off_t) } != 0 {
                unsafe { libc::close(fd) };
                return false;
            }
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    size,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd,
                    0,
                )
            };
            if ptr == libc::MAP_FAILED {
                unsafe { libc::close(fd) };
                return false;
            }
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            let pool = shm.create_pool(owned.as_fd(), size as i32, qh, ());
            let buffer = pool.create_buffer(
                0,
                width as i32,
                height as i32,
                stride as i32,
                wl_shm::Format::Argb8888,
                qh,
                BufferSlot::Shm(index),
            );
            pool.destroy();
            self.buffers.push(ShmBuffer {
                buffer,
                ptr: ptr.cast::<u8>(),
                len: size,
                busy: false,
            });
        }
        true
    }

    fn present_frame(
        &mut self,
        frame: &FrameSource,
        hdr: &FrameHeader,
        qh: &QueueHandle<Self>,
    ) -> bool {
        if !self.configured {
            return false;
        }
        if self.target_width == 0 || self.target_height == 0 {
            self.target_width = hdr.width;
            self.target_height = hdr.height;
            self.settle_since = Some(Instant::now());
        }
        self.display_width = hdr.width;
        self.display_height = hdr.height;
        let target_width = self.target_width;
        let target_height = self.target_height;
        if !self.ensure_buffers(target_width, target_height, qh) {
            return false;
        }
        let Some(index) = self.buffers.iter().position(|b| !b.busy) else {
            return false;
        };
        let copied = {
            let b = &mut self.buffers[index];
            if frame.copy_frame_scaled(
                hdr,
                b.ptr,
                target_width as usize,
                target_height as usize,
                &mut self.x_map,
                &mut self.mapped_src_width,
                &mut self.mapped_dst_width,
            ) {
                b.busy = true;
                b.buffer.clone()
            } else {
                return false;
            }
        };
        if self.content_surface.is_some() {
            self.ensure_subsurface(qh);
            self.set_content_opaque(target_width, target_height, qh);
        }
        self.ensure_parent_buffer(qh, target_width, target_height + TITLEBAR_HEIGHT, false);
        if let Some(surface) = self.content_surface.as_ref().or(self.surface.as_ref()) {
            surface.attach(Some(&copied), 0, 0);
            surface.damage(0, 0, target_width as i32, target_height as i32);
            surface.commit();
            // The content surface is a synchronized subsurface; its pending
            // state becomes visible only when the parent surface commits.
            if self.content_surface.is_some() {
                if let Some(parent) = self.surface.as_ref() {
                    parent.commit();
                }
            }
            self.presented_width = target_width;
            self.presented_height = target_height;
            true
        } else {
            false
        }
    }
    fn present_dmabuf(&mut self, frame: ReceivedFrame, qh: &QueueHandle<Self>) -> bool {
        if !self.configured {
            return false;
        }
        let msg = frame.msg;
        if self.target_width == 0 || self.target_height == 0 {
            self.target_width = msg.width;
            self.target_height = msg.height;
            self.settle_since = Some(Instant::now());
        }
        self.display_width = msg.width;
        self.display_height = msg.height;
        let target_width = self.target_width;
        let target_height = self.target_height;
        if self.dmabuf.is_none() {
            return false;
        }
        let Some(dmabuf) = self.dmabuf.as_ref() else {
            return false;
        };
        // Reuse the imported wl_buffer for a buffer that was already attached to
        // the compositor. Recreating linux-dmabuf params on every frame caused a
        // large per-frame latency and fd churn during interaction.
        let cached = self.dmabuf_buffers.iter().position(|b| {
            !b.busy
                && b.buffer_id == msg.buffer_id
                && b.width == msg.width
                && b.height == msg.height
                && b.stride == msg.stride
                && b.offset == msg.drm_offset
                && b.modifier == msg.drm_modifier
                && b.fourcc == msg.drm_fourcc
        });
        let index = match cached {
            Some(index) => {
                let entry = &mut self.dmabuf_buffers[index];
                entry.busy = true;
                entry.seq = msg.seq;
                index
            }
            None => {
                let index = self.dmabuf_buffers.len();
                let params = dmabuf.create_params(qh, ());
                params.add(
                    frame.fd.as_fd(),
                    0,
                    msg.drm_offset as u32,
                    msg.stride,
                    (msg.drm_modifier >> 32) as u32,
                    (msg.drm_modifier & 0xffff_ffff) as u32,
                );
                let buffer = params.create_immed(
                    msg.width as i32,
                    msg.height as i32,
                    msg.drm_fourcc,
                    zwp_linux_buffer_params_v1::Flags::empty(),
                    qh,
                    BufferSlot::Dmabuf(index),
                );
                params.destroy();
                self.dmabuf_buffers.push(DmabufBuffer {
                    buffer,
                    buffer_id: msg.buffer_id,
                    width: msg.width,
                    height: msg.height,
                    stride: msg.stride,
                    offset: msg.drm_offset,
                    modifier: msg.drm_modifier,
                    fourcc: msg.drm_fourcc,
                    busy: true,
                    seq: msg.seq,
                    _fd: frame.fd,
                });
                index
            }
        };
        let viewport_key = (msg.width, msg.height, target_width, target_height);
        if self.last_viewport != viewport_key {
            if let Some(viewport) = self.viewport.as_ref() {
                viewport.set_source(0.0, 0.0, msg.width as f64, msg.height as f64);
                viewport.set_destination(target_width as i32, target_height as i32);
            }
            self.last_viewport = viewport_key;
        }
        if self.last_opaque != (target_width, target_height) {
            if self.content_surface.is_some() {
                self.set_content_opaque(target_width, target_height, qh);
            }
            self.last_opaque = (target_width, target_height);
        }
        self.ensure_subsurface(qh);
        self.ensure_parent_buffer(qh, target_width, target_height + TITLEBAR_HEIGHT, false);
        if let Some(xs) = self.xdg_surface.as_ref() {
            xs.set_window_geometry(
                0,
                0,
                target_width as i32,
                (target_height + TITLEBAR_HEIGHT) as i32,
            );
        }
        let Some(content) = self.content_surface.as_ref() else {
            return false;
        };
        let buffer = self.dmabuf_buffers[index].buffer.clone();
        content.attach(Some(&buffer), 0, 0);
        content.damage(0, 0, target_width as i32, target_height as i32);
        content.commit();
        // The content surface is a synchronized subsurface; commit the parent
        // so the new dmabuf attachment and viewport state become visible.
        if let Some(parent) = self.surface.as_ref() {
            parent.commit();
        }
        self.presented_width = target_width;
        self.presented_height = target_height;
        true
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.input_client = None;
        self.clipboard_client = None;
        if let Some(source) = self.own_source.take() {
            source.destroy();
        }
        if let Some(offer) = self.current_offer.take() {
            offer.destroy();
        }
        if let Some(offer) = self.pending_offer.take() {
            offer.destroy();
        }
        for b in self.buffers.drain(..) {
            b.buffer.destroy();
        }
        for b in self.dmabuf_buffers.drain(..) {
            b.buffer.destroy();
        }
        if let Some(decoration) = self.decoration.take() {
            decoration.destroy();
        }
        if let Some(top) = self.toplevel.take() {
            top.destroy();
        }
        if let Some(xdg) = self.xdg_surface.take() {
            xdg.destroy();
        }
        if let Some(surface) = self.surface.take() {
            surface.destroy();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => {
                    let compositor = registry.bind::<wl_compositor::WlCompositor, _, _>(
                        name,
                        version.min(4),
                        qh,
                        (),
                    );
                    state.compositor = Some(compositor);
                    state.try_init_window(qh);
                }
                "wl_subcompositor" => {
                    let subcompositor = registry.bind::<wl_subcompositor::WlSubcompositor, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    );
                    state.subcompositor = Some(subcompositor);
                    state.ensure_subsurface(qh);
                }
                "wl_shm" => {
                    let shm = registry.bind::<wl_shm::WlShm, _, _>(name, 1, qh, ());
                    state.shm = Some(shm);
                }
                "zwp_linux_dmabuf_v1" => {
                    let dmabuf = registry.bind::<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, _, _>(
                        name,
                        version.min(4),
                        qh,
                        (),
                    );
                    state.dmabuf = Some(dmabuf);
                }
                "wp_viewporter" => {
                    let viewporter = registry.bind::<wp_viewporter::WpViewporter, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    );
                    state.viewporter = Some(viewporter);
                    state.try_init_window(qh);
                    state.try_init_viewport(qh);
                }
                "xdg_wm_base" => {
                    let wm_base = registry.bind::<xdg_wm_base::XdgWmBase, _, _>(name, 1, qh, ());
                    state.wm_base = Some(wm_base);
                    state.try_init_window(qh);
                }
                "zxdg_decoration_manager_v1" => {
                    let manager = registry
                        .bind::<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, _, _>(
                            name,
                            version.min(1),
                            qh,
                            (),
                        );
                    state.decoration_manager = Some(manager);
                    state.try_create_decoration(qh);
                }
                "wl_seat" => {
                    let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(8), qh, ());
                    state.seat = Some(seat);
                    state.try_init_data_device(qh);
                }
                "wl_data_device_manager" => {
                    let manager = registry
                        .bind::<wl_data_device_manager::WlDataDeviceManager, _, _>(
                            name,
                            version.min(3),
                            qh,
                            (),
                        );
                    state.data_device_manager = Some(manager);
                    state.try_init_data_device(qh);
                }
                "wp_cursor_shape_manager_v1" => {
                    let manager = registry
                        .bind::<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1, _, _>(
                            name,
                            version.min(1),
                            qh,
                            (),
                        );
                    state.cursor_shape_manager = Some(manager);
                }
                _ => {}
            }
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_region::WlRegion);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(State: ignore wl_subsurface::WlSubsurface);
delegate_noop!(State: ignore wp_viewporter::WpViewporter);
delegate_noop!(State: ignore wp_viewport::WpViewport);
delegate_noop!(State: ignore zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(State: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(State: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _device: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id: offer } => {
                if let Some(old) = state.pending_offer.take() {
                    old.destroy();
                }
                state.pending_offer = Some(offer);
                state.pending_offer_mimes.clear();
            }
            wl_data_device::Event::Selection { id } => {
                let Some(offer) = id else {
                    if let Some(old) = state.current_offer.take() {
                        old.destroy();
                    }
                    if let Some(old) = state.pending_offer.take() {
                        old.destroy();
                    }
                    state.pending_offer_mimes.clear();
                    if state.own_source.is_none() {
                        state.selection_seq = state.selection_seq.saturating_add(1);
                        state.pending_fetch_seq = state.selection_seq;
                        state.pending_fetch_remaining = 0;
                        state.pending_fetch_data.clear();
                        state.send_host_clipboard();
                    }
                    return;
                };
                if state.own_source.is_some() {
                    // Echo of our own wl_data_source; ignore until the
                    // compositor cancels the source.
                    if let Some(pending) = state.pending_offer.take() {
                        if pending.id() != offer.id() {
                            pending.destroy();
                        }
                    }
                    state.pending_offer_mimes.clear();
                    offer.destroy();
                    return;
                }
                if let Some(old) = state.current_offer.take() {
                    old.destroy();
                }
                if let Some(pending) = state.pending_offer.take() {
                    if pending.id() != offer.id() {
                        pending.destroy();
                    }
                }
                let mimes = std::mem::take(&mut state.pending_offer_mimes);
                state.current_offer = Some(offer.clone());
                state.start_host_fetch(&offer, &mimes);
            }
            _ => {}
        }
    }

    fn event_created_child(
        opcode: u16,
        qhandle: &QueueHandle<Self>,
    ) -> std::sync::Arc<dyn wayland_client::backend::ObjectData> {
        match opcode {
            wl_data_device::EVT_DATA_OFFER_OPCODE => {
                qhandle.make_data::<wl_data_offer::WlDataOffer, ()>(())
            }
            _ => panic!("missing event_created_child for wl_data_device opcode {opcode}"),
        }
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        _offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            if state.pending_offer.is_some()
                && !state
                    .pending_offer_mimes
                    .iter()
                    .any(|m: &String| m == &mime_type)
            {
                state.pending_offer_mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let Some(bytes) = state.own_source_data.get(&mime_type).cloned() else {
                    return;
                };
                let spawned = std::thread::Builder::new()
                    .name("clipboard-send".into())
                    .stack_size(256 * 1024)
                    .spawn(move || {
                        let raw = fd.as_raw_fd();
                        let mut written = 0usize;
                        while written < bytes.len() {
                            let rc = unsafe {
                                libc::write(
                                    raw,
                                    bytes[written..].as_ptr() as *const libc::c_void,
                                    bytes.len() - written,
                                )
                            };
                            if rc > 0 {
                                written += rc as usize;
                            } else if rc < 0 {
                                let err = std::io::Error::last_os_error();
                                if err.kind() == std::io::ErrorKind::Interrupted {
                                    continue;
                                }
                                break;
                            } else {
                                break;
                            }
                        }
                    });
                if spawned.is_err() {
                    // Dropping fd closes the pipe so the requester sees EOF.
                }
            }
            wl_data_source::Event::Cancelled => {
                let is_ours = state
                    .own_source
                    .as_ref()
                    .is_some_and(|ours| ours.id() == source.id());
                if is_ours {
                    state.own_source = None;
                    state.own_source_data.clear();
                    state.own_source_mimes.clear();
                    source.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let caps = match capabilities {
                WEnum::Value(caps) => caps,
                WEnum::Unknown(_) => return,
            };
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
                state.pointer_entered = false;
                state.pointer_hovering = false;
                state.pointer_buttons = 0;
                state.try_init_cursor_device(qh);
            }
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                state.pointer_enter_serial = Some(serial);
                state.last_input_serial = Some(serial);
                let on_titlebar = state
                    .surface
                    .as_ref()
                    .map(|parent| parent.id() == surface.id())
                    .unwrap_or(false);
                if state.pointer_entered {
                    state.pointer_leave();
                }
                state.pointer_on_titlebar = on_titlebar;
                if !on_titlebar {
                    state.pointer_enter(surface_x, surface_y);
                } else {
                    state.pointer_surface_x = surface_x;
                    state.pointer_surface_y = surface_y;
                }
                state.update_pointer_cursor();
            }
            wl_pointer::Event::Leave { .. } => state.pointer_leave(),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer_motion(surface_x, surface_y);
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: button_state,
                ..
            } => {
                state.last_input_serial = Some(serial);
                if let WEnum::Value(button_state) = button_state {
                    state.pointer_button(
                        button,
                        button_state == wl_pointer::ButtonState::Pressed,
                        serial,
                    );
                }
            }
            wl_pointer::Event::Axis { axis, value, .. } => {
                if let WEnum::Value(axis) = axis {
                    let vertical = match axis {
                        wl_pointer::Axis::VerticalScroll => true,
                        wl_pointer::Axis::HorizontalScroll => false,
                        _ => return,
                    };
                    state.pointer_axis_legacy(vertical, value);
                }
            }
            wl_pointer::Event::AxisValue120 { axis, value120 } => {
                if let WEnum::Value(axis) = axis {
                    let vertical = match axis {
                        wl_pointer::Axis::VerticalScroll => true,
                        wl_pointer::Axis::HorizontalScroll => false,
                        _ => return,
                    };
                    state.pointer_axis_value120(vertical, value120);
                }
            }
            wl_pointer::Event::Frame => state.pointer_frame(),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                if let WEnum::Value(wl_keyboard::KeymapFormat::XkbV1) = format {
                    let size = size as usize;
                    if size > 0 {
                        let ptr = unsafe {
                            libc::mmap(
                                std::ptr::null_mut(),
                                size,
                                libc::PROT_READ,
                                libc::MAP_PRIVATE,
                                fd.as_raw_fd(),
                                0,
                            )
                        };
                        if ptr != libc::MAP_FAILED {
                            let bytes =
                                unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) };
                            let text = String::from_utf8_lossy(bytes).into_owned();
                            unsafe { libc::munmap(ptr, size) };
                            if state.key_translator.set_keymap(&text) {
                                eprintln!(
                                    "droidlayer-presenter: installed XKB keymap from compositor"
                                );
                            } else {
                                eprintln!("droidlayer-presenter: failed to compile XKB keymap");
                            }
                        }
                    }
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                state.key_translator.set_modifiers(
                    mods_depressed,
                    mods_latched,
                    mods_locked,
                    group,
                );
            }
            wl_keyboard::Event::Enter { serial, .. } => {
                state.last_input_serial = Some(serial);
                state.keyboard_focused = true;
                state.send_clipboard_focus(true);
            }
            wl_keyboard::Event::Key {
                key,
                state: key_state,
                serial,
                ..
            } => {
                state.last_input_serial = Some(serial);
                if let WEnum::Value(key_state) = key_state {
                    let command = match key_state {
                        wl_keyboard::KeyState::Pressed => {
                            state.key_translator.key_press(key, Instant::now())
                        }
                        wl_keyboard::KeyState::Released => state.key_translator.key_release(key),
                        _ => None,
                    };
                    if let Some(command) = command {
                        state.send_input(command);
                    }
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.key_translator.set_repeat_info(rate, delay);
            }
            wl_keyboard::Event::Leave { .. } => {
                state.keyboard_focused = false;
                state.send_clipboard_focus(false);
                let releases = state.key_translator.release_all();
                if !releases.is_empty() {
                    state.send_input(releases);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for State {
    fn event(
        _state: &mut Self,
        _decoration: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        _event: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, BufferSlot> for State {
    fn event(
        state: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        slot: &BufferSlot,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            match *slot {
                BufferSlot::Shm(index) => {
                    if let Some(b) = state.buffers.get_mut(index) {
                        b.busy = false;
                    }
                }
                BufferSlot::Dmabuf(index) => {
                    if let Some(b) = state.dmabuf_buffers.get_mut(index) {
                        b.busy = false;
                    }
                }
            }
        }
    }
}

impl Dispatch<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, ()> for State {
    fn event(
        _state: &mut Self,
        _: &zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        _event: zwp_linux_dmabuf_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, ()> for State {
    fn event(
        _state: &mut Self,
        _: &zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_buffer_params_v1::Event::Failed = event {
            eprintln!("droidlayer-presenter: linux-dmabuf import failed");
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial, .. } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
            if let Some((width, height)) = state.pending_size.take() {
                let content_height = height.saturating_sub(TITLEBAR_HEIGHT).max(1);
                if width > 0
                    && height > 0
                    && (width != state.target_width || content_height != state.target_height)
                {
                    state.target_width = width;
                    state.target_height = content_height;
                    state.settle_since = Some(Instant::now());
                }
            } else if state.target_width == 0 || state.target_height == 0 {
                // The compositor's initial configure leaves the size to the
                // client. Attach an initial buffer at the reference size so
                // the compositor can place and size the window; it then sends
                // the settled geometry, which we publish before Android's UI
                // comes up instead of forcing a display hotplug later.
                state.target_width = REFERENCE_WIDTH as u32;
                state.target_height = REFERENCE_HEIGHT as u32;
                state.settle_since = Some(Instant::now());
            }
            let (width, height) = (state.target_width, state.target_height);
            if width > 0 && height > 0 {
                let full_height = height + TITLEBAR_HEIGHT;
                state.ensure_parent_buffer(qh, width, full_height, false);
                if let Some(xs) = state.xdg_surface.as_ref() {
                    xs.set_window_geometry(0, 0, width as i32, full_height as i32);
                }
            }
            if let Some(surface) = state.surface.as_ref() {
                surface.commit();
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Close => state.running = false,
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                if width > 0
                    && height > 0
                    && (width as u32) <= MAX_DIMENSION
                    && (height as u32) <= MAX_DIMENSION
                {
                    state.pending_size = Some((width as u32, height as u32));
                }
                let maximized = states
                    .iter()
                    .any(|s| *s == xdg_toplevel::State::Maximized as u8);
                if maximized != state.maximized {
                    state.maximized = maximized;
                    state.titlebar_dirty = true;
                }
            }
            _ => {}
        }
    }
}

struct Args {
    frame: PathBuf,
    display_socket: PathBuf,
    display_id: u64,
    title: String,
    app_id: String,
    control: PathBuf,
    input_socket: PathBuf,
    back_file: Option<PathBuf>,
    icon_file: Option<PathBuf>,
    clipboard_socket: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut frame = None;
    let mut display_socket = None;
    let mut display_id = 1u64;
    let mut title = None;
    let mut app_id = None;
    let mut control = None;
    let mut input_socket = None;
    let mut back_file = None;
    let mut icon_file = None;
    let mut clipboard_socket = None;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let value = it
            .next()
            .ok_or_else(|| format!("missing value for {arg}"))?;
        match arg.as_str() {
            "--frame" => frame = Some(PathBuf::from(value)),
            "--display-socket" => display_socket = Some(PathBuf::from(value)),
            "--display-id" => {
                display_id = value.parse().map_err(|_| "bad --display-id".to_string())?
            }
            "--title" => title = Some(value),
            "--app-id" => app_id = Some(value),
            "--control" => control = Some(PathBuf::from(value)),
            "--input-socket" => input_socket = Some(PathBuf::from(value)),
            "--back-file" => back_file = Some(PathBuf::from(value)),
            "--icon-file" => icon_file = Some(PathBuf::from(value)),
            "--clipboard-socket" => clipboard_socket = Some(PathBuf::from(value)),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let frame = frame.ok_or("--frame is required")?;
    let display_socket = display_socket.unwrap_or_else(|| frame.with_file_name("display.sock"));
    let control = control.unwrap_or_else(|| frame.with_file_name("display.cfg"));
    let input_socket =
        input_socket.unwrap_or_else(|| PathBuf::from("/data/.droidlayer-wm/input.sock"));
    Ok(Args {
        frame,
        display_socket,
        display_id,
        title: title.unwrap_or_else(|| "Android app".into()),
        app_id: app_id.unwrap_or_else(|| "droidlayer".into()),
        control,
        input_socket,
        back_file,
        icon_file,
        clipboard_socket,
    })
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let conn = Connection::connect_to_env().map_err(|e| format!("Wayland connect: {e}"))?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let display = conn.display();
    display.get_registry(&qh, ());
    let mut state = State::new(
        args.display_id,
        args.title,
        args.app_id,
        args.control,
        args.input_socket,
        args.back_file,
        args.icon_file,
        args.clipboard_socket,
    );
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("Wayland registry roundtrip: {e}"))?;
    if state.surface.is_none() {
        return Err("Wayland compositor is missing wl_compositor or xdg_wm_base".into());
    }
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("Wayland configure roundtrip: {e}"))?;

    let mut frame_socket = DisplayFrameSocket::new(args.display_socket.clone());
    let mut pending_dmabuf: Option<ReceivedFrame> = None;
    let mut pending_since: Option<Instant> = None;
    let mut frame: Option<FrameSource> = None;
    let mut last_shm_seq: u64 = 0;
    while state.running {
        conn.flush().map_err(|e| format!("Wayland flush: {e}"))?;
        if let Some(guard) = conn.prepare_read() {
            let wayland_fd = guard.connection_fd().as_raw_fd();
            let client_fd = state
                .input_client
                .as_ref()
                .map(|client| client.as_raw_fd())
                .unwrap_or(-1);
            let client_wants_write = !state.input_pending.is_empty() && client_fd >= 0;
            let display_fd = frame_socket.poll_fd();
            let fence_fd = pending_dmabuf
                .as_ref()
                .and_then(|p| p.fence.as_ref())
                .map(|f| f.as_raw_fd())
                .unwrap_or(-1);
            let clipboard_fd = state
                .clipboard_client
                .as_ref()
                .map(|client| client.as_raw_fd())
                .unwrap_or(-1);
            let clipboard_wants_write = !state.clipboard_pending.is_empty() && clipboard_fd >= 0;
            let mut pfds = [
                libc::pollfd {
                    fd: wayland_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: client_fd,
                    events: if client_wants_write { libc::POLLOUT } else { 0 },
                    revents: 0,
                },
                libc::pollfd {
                    fd: display_fd,
                    events: if display_fd >= 0 { libc::POLLIN } else { 0 },
                    revents: 0,
                },
                libc::pollfd {
                    fd: fence_fd,
                    events: if fence_fd >= 0 { libc::POLLIN } else { 0 },
                    revents: 0,
                },
                libc::pollfd {
                    fd: clipboard_fd,
                    events: if clipboard_fd >= 0 {
                        libc::POLLIN
                            | if clipboard_wants_write {
                                libc::POLLOUT
                            } else {
                                0
                            }
                    } else {
                        0
                    },
                    revents: 0,
                },
            ];
            let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 8) };
            if rc > 0 && (pfds[0].revents & libc::POLLIN) != 0 {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("Wayland read: {e}")),
                }
            }
        }
        state.handle_input_io();
        let repeat_now = Instant::now();
        if let Some(command) = state.key_translator.repeat_due(repeat_now) {
            state.send_input(command);
            state.flush_input();
        }
        queue
            .dispatch_pending(&mut state)
            .map_err(|e| format!("Wayland dispatch: {e}"))?;
        state.handle_clipboard_io(&qh);
        state.poll_clipboard_fetch();
        state.flush_input();
        for seq in state.pending_release_acks.drain(..) {
            frame_socket.send_ack(seq);
        }
        frame_socket.flush_acks();
        if !state.running {
            break;
        }
        state.poll_back_file();
        state.poll_icon();
        if state.titlebar_dirty
            && state.configured
            && state.target_width > 0
            && state.target_height > 0
        {
            state.titlebar_dirty = false;
            state.ensure_parent_buffer(
                &qh,
                state.target_width,
                state.target_height + TITLEBAR_HEIGHT,
                true,
            );
            if let Some(xs) = state.xdg_surface.as_ref() {
                xs.set_window_geometry(
                    0,
                    0,
                    state.target_width as i32,
                    (state.target_height + TITLEBAR_HEIGHT) as i32,
                );
            }
            if let Some(surface) = state.surface.as_ref() {
                surface.commit();
            }
        }
        state.maybe_publish_display_control();

        // Drain all published frames and keep only the newest one. Superseded
        // frames are acknowledged immediately so their SurfaceFlinger buffers
        // and present fences do not stall, while the newest frame waits for
        // its GPU acquire fence before being attached to Wayland.
        while let Some(received) = frame_socket.try_receive() {
            state.dmabuf_active = true;
            // The presenter owns a duplicate of the dma-buf fd, so the guest
            // sink can release its Image as soon as the frame reaches us.
            // Waiting for wl_buffer.release would deadlock: the guest sends
            // one frame at a time and KWin releases the previous buffer only
            // when the next one is attached.
            let seq = received.msg.seq;
            if let Some(old) = pending_dmabuf.replace(received) {
                state.pending_release_acks.push(old.msg.seq);
            }
            state.pending_release_acks.push(seq);
            pending_since = Some(Instant::now());
        }
        for seq in state.pending_release_acks.drain(..) {
            frame_socket.send_ack(seq);
        }
        frame_socket.flush_acks();

        let fence_ready = match pending_dmabuf.as_mut() {
            Some(p) => match p.fence.as_mut() {
                Some(fence) => fence.signaled(),
                None => true,
            },
            None => false,
        };
        if fence_ready {
            if let Some(received) = pending_dmabuf.take() {
                pending_since = None;
                if state.dmabuf.is_some() {
                    state.present_dmabuf(received, &qh);
                }
            }
        } else if let Some(since) = pending_since {
            if since.elapsed() > Duration::from_millis(700) {
                if let Some(p) = pending_dmabuf.as_ref() {
                    eprintln!("droidlayer-presenter: fence stuck seq={}", p.msg.seq);
                }
                pending_since = Some(Instant::now());
            }
            // Keep the acquire fence pending until it signals. Polling above
            // wakes immediately when the sync_file becomes readable, so no
            // CPU blocking wait is needed.
        }
        for seq in state.pending_release_acks.drain(..) {
            frame_socket.send_ack(seq);
        }
        frame_socket.flush_acks();

        // Legacy frame.bin / wl_shm path runs only while the composer has not
        // published any dma-buf frame through the display socket.
        if !state.dmabuf_active {
            if frame.is_none() && args.frame.exists() {
                match FrameSource::open(args.frame.clone()) {
                    Ok(source) => frame = Some(source),
                    Err(e) => eprintln!("droidlayer-presenter: frame fallback unavailable: {e}"),
                }
            }
            if let Some(source) = frame.as_mut() {
                source.remap_if_grown()?;
                if let Some(hdr) = source.header() {
                    let resize = state.target_width != state.presented_width
                        || state.target_height != state.presented_height;
                    if hdr.seq != last_shm_seq || resize {
                        if state.present_frame(source, &hdr, &qh) {
                            last_shm_seq = hdr.seq;
                        }
                    }
                }
            }
        }
        conn.flush().map_err(|e| format!("Wayland flush: {e}"))?;
    }
    state.pointer_leave();
    let releases = state.key_translator.release_all();
    if !releases.is_empty() {
        state.send_input(releases);
    }
    state.flush_input();
    Ok(())
}

fn print_help() {
    println!(
        "usage: droidlayer-presenter --frame PATH --title TITLE --app-id ID [--control PATH] [--display-socket PATH] [--display-id N] [--input-socket PATH] [--back-file PATH] [--icon-file PATH] [--clipboard-socket PATH]\n\n\
         Presents the Android primary display frame published by the composer HAL\n\
         in a native Wayland xdg-shell window, requests the Android display size\n\
         to match the window, and adapts Android density to the window size.\n\
         Uses WAYLAND_DISPLAY/XDG_RUNTIME_DIR."
    );
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }
    if let Err(e) = run() {
        eprintln!("droidlayer-presenter: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_tracks_window_size() {
        assert_eq!(density_for_size(1280, 720), 160);
        assert_eq!(density_for_size(1920, 1080), 240);
        assert_eq!(density_for_size(1080, 1920), 240);
        assert_eq!(density_for_size(1912, 1152), 248);
        assert_eq!(density_for_size(640, 360), 120);
        assert_eq!(density_for_size(3840, 2160), 480);
        assert_eq!(density_for_size(0, 720), 160);
    }

    #[test]
    fn pointer_maps_surface_coordinates_to_display() {
        assert_eq!(
            map_pointer_to_display(0.0, 0.0, 1000, 500, 1000, 500),
            (0.0, 0.0)
        );
        let (x, y) = map_pointer_to_display(500.0, 250.0, 746, 1116, 946, 1116);
        assert!((x - 634.0483).abs() < 0.01);
        assert!((y - 250.0).abs() < 0.01);
        assert_eq!(
            map_pointer_to_display(1200.0, 2000.0, 746, 1116, 946, 1116),
            (946.0, 1116.0)
        );
        assert_eq!(map_pointer_to_display(-5.0, 10.0, 0, 0, 0, 0), (0.0, 1.0));
    }

    #[test]
    fn back_key_commands_are_recognized() {
        assert!(is_back_key_command("K 0 4 0 0\n"));
        assert!(is_back_key_command("K 1 4 0 0\n"));
        assert!(!is_back_key_command("K 0 66 0 0\n"));
        assert!(!is_back_key_command("T QmFjaw==\n"));
        assert!(!is_back_key_command("B\n"));
    }

    #[test]
    fn detects_window_resize_edges() {
        let w = 800.0;
        let h = 600.0;
        assert_eq!(
            resize_edges_at(2.0, 2.0, w, TITLEBAR_HEIGHT as f64, true),
            Some(ResizeEdges {
                top: true,
                bottom: false,
                left: true,
                right: false
            })
        );
        assert_eq!(
            resize_edges_at(w - 2.0, 2.0, w, TITLEBAR_HEIGHT as f64, true),
            Some(ResizeEdges {
                top: true,
                bottom: false,
                left: false,
                right: true
            })
        );
        assert_eq!(
            resize_edges_at(2.0, h - 2.0, w, h, false),
            Some(ResizeEdges {
                top: false,
                bottom: true,
                left: true,
                right: false
            })
        );
        assert_eq!(
            resize_edges_at(w - 2.0, h - 2.0, w, h, false),
            Some(ResizeEdges {
                top: false,
                bottom: true,
                left: false,
                right: true
            })
        );
        assert_eq!(resize_edges_at(400.0, 300.0, w, h, false), None);
        assert_eq!(
            resize_edges_at(
                400.0,
                TITLEBAR_HEIGHT as f64 - 1.0,
                w,
                TITLEBAR_HEIGHT as f64,
                true
            ),
            None
        );
    }

    #[test]
    fn mouse_buttons_map_to_android_masks() {
        assert_eq!(mouse_button_mask(0x110), Some(1));
        assert_eq!(mouse_button_mask(0x111), Some(2));
        assert_eq!(mouse_button_mask(0x112), Some(4));
        assert_eq!(mouse_button_mask(0x113), Some(8));
        assert_eq!(mouse_button_mask(0x114), Some(16));
        assert_eq!(mouse_button_mask(0x115), None);
        assert_eq!(mouse_button_mask(0x110 * 2), None);
    }

    #[test]
    fn writes_display_control_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "droidlayer-presenter-test-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let path = dir.join("display.cfg");
        write_display_control(&path, 1912, 1152, 248, 7).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("width=1912"));
        assert!(text.contains("height=1152"));
        assert!(text.contains("dpi=248"));
        assert!(text.contains("seq=7"));
        let _ = fs::remove_dir_all(&dir);
    }
}
