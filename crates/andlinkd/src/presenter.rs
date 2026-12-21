//! Native Wayland presenter for the Android primary display frame.
//!
//! The composer HAL publishes the composited client target into a shared
//! header+pixels file under the runtime data directory. This helper maps that
//! file, mirrors each new frame into wl_shm buffers, and presents it in an
//! xdg-shell toplevel on the host's native Wayland compositor. It never uses
//! X11/XWayland.

use std::fs::{self, File};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{fence, Ordering};
use std::time::{Duration, Instant};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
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
    if dpi % 2 == 0 {
        dpi
    } else {
        dpi + 1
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

struct State {
    title: String,
    app_id: String,
    control_path: PathBuf,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    decoration_manager: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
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
    fn new(title: String, app_id: String, control_path: PathBuf) -> Self {
        Self {
            title,
            app_id,
            control_path,
            compositor: None,
            shm: None,
            wm_base: None,
            decoration_manager: None,
            decoration: None,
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
                    "andlink-presenter: requested Android display {width}x{height} at {dpi} dpi"
                );
            }
            Err(e) => {
                self.settle_since = Some(Instant::now());
                eprintln!("andlink-presenter: write display control: {e}");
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
        decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        surface.commit();
        self.decoration = Some(decoration);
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
    }

    fn ensure_buffers(&mut self, width: u32, height: u32, qh: &QueueHandle<Self>) -> bool {
        if width == self.width && height == self.height && !self.buffers.is_empty() {
            return true;
        }
        for b in self.buffers.drain(..) {
            b.buffer.destroy();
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
                libc::memfd_create(b"andlink-frame\0".as_ptr().cast(), libc::MFD_CLOEXEC)
            };
            if fd < 0 {
                eprintln!(
                    "andlink-presenter: memfd_create failed: {}",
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
                index,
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
        if let Some(surface) = self.surface.as_ref() {
            surface.attach(Some(&copied), 0, 0);
            surface.damage(0, 0, target_width as i32, target_height as i32);
            surface.commit();
            self.presented_width = target_width;
            self.presented_height = target_height;
            true
        } else {
            false
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        for b in self.buffers.drain(..) {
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
                "wl_shm" => {
                    let shm = registry.bind::<wl_shm::WlShm, _, _>(name, 1, qh, ());
                    state.shm = Some(shm);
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
                _ => {}
            }
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);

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

impl Dispatch<wl_buffer::WlBuffer, usize> for State {
    fn event(
        state: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            if let Some(b) = state.buffers.get_mut(*index) {
                b.busy = false;
            }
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
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial, .. } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
            if let Some((width, height)) = state.pending_size.take() {
                if width > 0
                    && height > 0
                    && (width != state.target_width || height != state.target_height)
                {
                    state.target_width = width;
                    state.target_height = height;
                    state.settle_since = Some(Instant::now());
                }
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
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if width > 0
                    && height > 0
                    && (width as u32) <= MAX_DIMENSION
                    && (height as u32) <= MAX_DIMENSION
                {
                    state.pending_size = Some((width as u32, height as u32));
                }
            }
            _ => {}
        }
    }
}

struct Args {
    frame: PathBuf,
    title: String,
    app_id: String,
    control: PathBuf,
}

fn parse_args() -> Result<Args, String> {
    let mut frame = None;
    let mut title = None;
    let mut app_id = None;
    let mut control = None;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let value = it
            .next()
            .ok_or_else(|| format!("missing value for {arg}"))?;
        match arg.as_str() {
            "--frame" => frame = Some(PathBuf::from(value)),
            "--title" => title = Some(value),
            "--app-id" => app_id = Some(value),
            "--control" => control = Some(PathBuf::from(value)),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let frame = frame.ok_or("--frame is required")?;
    let control = control.unwrap_or_else(|| frame.with_file_name("display.cfg"));
    Ok(Args {
        frame,
        title: title.unwrap_or_else(|| "Android app".into()),
        app_id: app_id.unwrap_or_else(|| "andlink".into()),
        control,
    })
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut frame = loop {
        match FrameSource::open(args.frame.clone()) {
            Ok(frame) => break frame,
            Err(e) => {
                if Instant::now() >= deadline {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    loop {
        if let Some(hdr) = frame.header() {
            if hdr.seq != 0 && hdr.seq & 1 == 0 {
                break;
            }
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for a display frame".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let conn = Connection::connect_to_env().map_err(|e| format!("Wayland connect: {e}"))?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let display = conn.display();
    display.get_registry(&qh, ());
    let mut state = State::new(args.title, args.app_id, args.control);
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("Wayland registry roundtrip: {e}"))?;
    if state.surface.is_none() {
        return Err("Wayland compositor is missing wl_compositor or xdg_wm_base".into());
    }
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("Wayland configure roundtrip: {e}"))?;

    let mut last_seq: u64 = 0;
    while state.running {
        conn.flush().map_err(|e| format!("Wayland flush: {e}"))?;
        if let Some(guard) = conn.prepare_read() {
            let fd = guard.connection_fd().as_raw_fd();
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, 8) };
            if rc > 0 && (pfd.revents & libc::POLLIN) != 0 {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("Wayland read: {e}")),
                }
            }
        }
        queue
            .dispatch_pending(&mut state)
            .map_err(|e| format!("Wayland dispatch: {e}"))?;
        if !state.running {
            break;
        }
        state.maybe_publish_display_control();
        frame.remap_if_grown()?;
        if let Some(hdr) = frame.header() {
            let needs_resize = state.target_width != state.presented_width
                || state.target_height != state.presented_height;
            if hdr.seq != last_seq || needs_resize {
                if state.present_frame(&frame, &hdr, &qh) {
                    last_seq = hdr.seq;
                    conn.flush().map_err(|e| format!("Wayland flush: {e}"))?;
                }
            }
        }
    }
    Ok(())
}

fn print_help() {
    println!(
        "usage: andlink-presenter --frame PATH --title TITLE --app-id ID [--control PATH]\n\n\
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
        eprintln!("andlink-presenter: {e}");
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
    fn writes_display_control_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "andlink-presenter-test-{}-{}",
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
