//! Session namespace setup and in-namespace supervisor (PID 1).

use crate::{
    IdMapEntry, SandboxSpec, SessionCommand, SessionEvent, TaskProfile, TaskRuntimeStatus,
    TaskSpec, property::PropertyService,
};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CLONE_NEWUSER: libc::c_int = 0x10000000;
const CLONE_NEWNS: libc::c_int = 0x00020000;
const CLONE_NEWPID: libc::c_int = 0x20000000;

const BINDERFS_MAX_NAME: usize = 255;
const BINDER_CTL_ADD: libc::c_ulong = 0xc108_6201;

#[repr(C)]
struct BinderfsDevice {
    name: [u8; BINDERFS_MAX_NAME + 1],
    major: u32,
    minor: u32,
}

static STOP_SIGNAL: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop_signal(_sig: libc::c_int) {
    STOP_SIGNAL.store(true, Ordering::Relaxed);
}

fn install_stop_handlers() {
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_stop_signal as *const () as usize;
        sa.sa_flags = 0;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

fn cpath(p: &Path) -> Result<CString, String> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| format!("NUL in path {}", p.display()))
}

fn do_mount(
    src: Option<&Path>,
    target: &Path,
    fstype: Option<&str>,
    flags: libc::c_ulong,
    data: Option<&str>,
) -> Result<(), String> {
    let cs = src.map(cpath).transpose()?;
    let ct = cpath(target)?;
    let cf = fstype.map(|s| CString::new(s).unwrap());
    let cd = data.map(|s| CString::new(s).unwrap());
    let r = unsafe {
        libc::mount(
            cs.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            ct.as_ptr(),
            cf.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            flags,
            cd.as_ref()
                .map_or(std::ptr::null(), |c| c.as_ptr() as *const libc::c_void),
        )
    };
    if r != 0 {
        return Err(format!(
            "mount {:?} -> {} type {:?} flags {:#x}: {}",
            src,
            target.display(),
            fstype,
            flags,
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn rootfs_target(rootfs: &Path, guest_abs: &str) -> Result<PathBuf, String> {
    let rel = guest_abs.trim_start_matches('/');
    if rel.split('/').any(|c| c == "..") {
        return Err(format!("guest path escapes root: {guest_abs}"));
    }
    Ok(rootfs.join(rel))
}

fn ensure_target(rootfs: &Path, guest_abs: &str, is_file: bool) -> Result<PathBuf, String> {
    let t = rootfs_target(rootfs, guest_abs)?;
    if is_file {
        if let Some(parent) = t.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        if !t.exists() {
            File::create(&t).map_err(|e| format!("create {}: {e}", t.display()))?;
        }
    } else {
        fs::create_dir_all(&t).map_err(|e| format!("mkdir {}: {e}", t.display()))?;
    }
    Ok(t)
}

#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

fn set_mount_readonly(target: &Path) -> Result<(), String> {
    // A read-only bind mount of a filesystem such as tmpfs can be rejected by
    // the legacy mount(MS_REMOUNT|MS_BIND|MS_RDONLY) path inside an
    // unprivileged user namespace. mount_setattr() changes the mount's
    // per-mount attribute directly and works consistently for all sources.
    const AT_FDCWD: libc::c_int = -100;
    const MOUNT_ATTR_RDONLY: u64 = 0x1;
    const SYS_MOUNT_SETATTR: libc::c_long = 442;
    let attr = MountAttr {
        attr_set: MOUNT_ATTR_RDONLY,
        attr_clr: 0,
        propagation: 0,
        userns_fd: 0,
    };
    let ct = cpath(target)?;
    let r = unsafe {
        libc::syscall(
            SYS_MOUNT_SETATTR,
            AT_FDCWD,
            ct.as_ptr(),
            0,
            &attr as *const MountAttr,
            std::mem::size_of::<MountAttr>() as libc::size_t,
        )
    };
    if r != 0 {
        return Err(format!(
            "mount_setattr({}, readonly): {}",
            target.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn bind_mount(rootfs: &Path, src: &Path, guest_abs: &str, ro: bool) -> Result<(), String> {
    let md = fs::metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    let dst = ensure_target(rootfs, guest_abs, md.is_file())?;
    do_mount(Some(src), &dst, None, libc::MS_BIND | libc::MS_REC, None)?;
    if ro {
        set_mount_readonly(&dst)?;
    }
    Ok(())
}

fn bind_device(rootfs: &Path, src: &str, guest_abs: &str, mode: u32) -> Result<(), String> {
    let dst = ensure_target(rootfs, guest_abs, true)?;
    do_mount(Some(Path::new(src)), &dst, None, libc::MS_BIND, None)?;
    let c = cpath(&dst)?;
    unsafe {
        libc::chmod(c.as_ptr(), mode);
    }
    Ok(())
}

fn binderfs_add_device(bdir: &Path, name: &str, rootfs: &Path) -> Result<(), String> {
    let node = bdir.join(name);
    if node.exists() {
        return Ok(());
    }
    let ctl = bdir.join("binder-control");
    let c = cpath(&ctl)?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!(
            "open {}: {}",
            ctl.display(),
            std::io::Error::last_os_error()
        ));
    }
    let mut dev = BinderfsDevice {
        name: [0u8; BINDERFS_MAX_NAME + 1],
        major: 0,
        minor: 0,
    };
    let nb = name.as_bytes();
    if nb.len() > BINDERFS_MAX_NAME {
        unsafe { libc::close(fd) };
        return Err(format!("binderfs device name too long: {name}"));
    }
    dev.name[..nb.len()].copy_from_slice(nb);
    let rc = unsafe { libc::ioctl(fd, BINDER_CTL_ADD as _, &mut dev as *mut BinderfsDevice) };
    let err = std::io::Error::last_os_error();
    unsafe { libc::close(fd) };
    if rc != 0 && err.raw_os_error() != Some(libc::EEXIST) {
        return Err(format!("BINDER_CTL_ADD({name}) failed: {err}"));
    }
    if !rootfs.join("dev/binderfs").join(name).exists() {
        return Err(format!(
            "binderfs node {} not visible after BINDER_CTL_ADD",
            name
        ));
    }
    Ok(())
}

fn mount_system_partition(rootfs: &Path, system_src: &Path) -> Result<(), String> {
    // Android's /system lives on its own read-only partition, separate from
    // /data. StorageManager.getPrimaryStorageSize() adds the statfs totals of
    // Environment.getDataDirectory() and Environment.getRootDirectory(); when
    // both are bind mounts of the same host filesystem, that total doubles the
    // real device capacity (e.g. 512GB on a 256GB host disk) and inflates the
    // reported system usage. Present /system as a small read-only volume and
    // expose the bundle's top-level entries through read-only bind mounts, so
    // no file content is copied and statfs reports a realistic system
    // partition size. The size stays well below the host data filesystem's
    // rounding boundary.
    let system = rootfs.join("system");
    fs::create_dir_all(&system).map_err(|e| format!("mkdir system: {e}"))?;
    do_mount(
        Some(Path::new("tmpfs")),
        &system,
        Some("tmpfs"),
        0,
        Some("mode=0755,size=3g"),
    )?;
    let mut entries: Vec<_> = fs::read_dir(system_src)
        .map_err(|e| format!("read_dir {}: {e}", system_src.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir {}: {e}", system_src.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let src = entry.path();
        let dst = system.join(&name);
        let meta =
            fs::symlink_metadata(&src).map_err(|e| format!("lstat {}: {e}", src.display()))?;
        if meta.file_type().is_symlink() {
            let target =
                fs::read_link(&src).map_err(|e| format!("readlink {}: {e}", src.display()))?;
            std::os::unix::fs::symlink(&target, &dst)
                .map_err(|e| format!("symlink {} -> {}: {e}", dst.display(), target.display()))?;
        } else {
            if meta.is_dir() {
                fs::create_dir_all(&dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
            } else {
                File::create(&dst)
                    .map_err(|e| format!("create mountpoint {}: {e}", dst.display()))?;
            }
            do_mount(Some(&src), &dst, None, libc::MS_BIND | libc::MS_REC, None)?;
            set_mount_readonly(&dst)?;
        }
    }
    set_mount_readonly(&system)?;
    Ok(())
}

fn setup_mounts(
    spec: &SandboxSpec,
    rootfs: &Path,
    props: Option<&Path>,
    cgroup_root: Option<&Path>,
) -> Result<(), String> {
    for d in [
        "system",
        "system_ext",
        "product",
        "vendor",
        "apex",
        "linkerconfig",
        "cache",
        "data",
        "dev",
        "proc",
        "tmp",
        "sys",
        "mnt",
        "storage",
        "root",
    ] {
        fs::create_dir_all(rootfs.join(d)).map_err(|e| format!("mkdir {d}: {e}"))?;
    }
    fs::create_dir_all(rootfs.join("storage/emulated"))
        .map_err(|e| format!("mkdir storage/emulated: {e}"))?;
    fs::create_dir_all(rootfs.join("storage/self"))
        .map_err(|e| format!("mkdir storage/self: {e}"))?;
    let primary = rootfs.join("storage/emulated/0");
    if primary.is_symlink() || primary.is_file() {
        fs::remove_file(&primary)
            .map_err(|e| format!("remove stale {}: {e}", primary.display()))?;
    } else if primary.is_dir() {
        fs::remove_dir(&primary).map_err(|e| format!("remove stale {}: {e}", primary.display()))?;
    }
    // MediaProvider's genuine FUSE daemon (started by vold) resolves its
    // lower filesystem through /storage/emulated/0. The raw host-home FUSE
    // mount is rooted at /data/media and exposes the host home only under its
    // virtual user directory "0", matching Android's raw emulated layout.
    for (link, target) in [
        ("storage/emulated/0", "/data/media/0"),
        ("storage/self/primary", "/storage/emulated/0"),
        ("sdcard", "/storage/self/primary"),
        ("mnt/sdcard", "/storage/self/primary"),
    ] {
        let p = rootfs.join(link);
        if !p.exists() && !p.is_symlink() {
            std::os::unix::fs::symlink(target, &p)
                .map_err(|e| format!("symlink {link} -> {target}: {e}"))?;
        }
    }
    mount_system_partition(rootfs, &spec.bundle.system)?;
    bind_mount(rootfs, &spec.bundle.system_ext, "/system_ext", true)?;
    bind_mount(rootfs, &spec.bundle.product, "/product", true)?;
    bind_mount(rootfs, &spec.bundle.vendor, "/vendor", true)?;
    bind_mount(rootfs, &spec.bundle.apex, "/apex", true)?;
    bind_mount(rootfs, &spec.bundle.linkerconfig, "/linkerconfig", true)?;

    // Expose the host user's home and mounted media at the same absolute
    // paths. Normal host permissions still apply: the guest home directory
    // inode is owned by the mapped session uid (guest uid 0), while ordinary
    // Android app UIDs cannot traverse it. File picker selections are served
    // to apps as heterogeneous content URIs / passed fds, preserving Android
    // scoped-storage enforcement.
    for share in &spec.host_paths {
        if share.guest_path == "/root" || share.guest_path.starts_with("/root/") {
            continue;
        }
        if !share.host_path.exists() {
            continue;
        }
        bind_mount(rootfs, &share.host_path, &share.guest_path, false)?;
    }

    // Android rootfs layout symlinks that init establishes before services
    // start. In particular /etc is /system/etc (cgroups.json, task profiles,
    // media configs, etc. are only present under /system/etc in the bundle).
    for (link, target) in [
        ("etc", "/system/etc"),
        ("bin", "/system/bin"),
        ("sbin", "/system/bin"),
    ] {
        let p = rootfs.join(link);
        if !p.exists() {
            std::os::unix::fs::symlink(target, &p)
                .map_err(|e| format!("symlink {link} -> {target}: {e}"))?;
        }
    }

    // Persistent Android /data. Per-app subdirectories are provisioned and
    // chowned by the in-namespace supervisor before each app is started.
    bind_mount(rootfs, &spec.data_dir, "/data", false)?;

    // Android keeps user 0 CE app data under the legacy /data/data directory
    // and exposes it through /data/user/0 (packages.list and ActivityManager
    // use the /data/user/0 path). init/vold normally set up this bind mount;
    // the sandbox has no vold storage stack, so establish it here in the
    // private mount namespace without altering the host view of /data.
    let data_data = spec.data_dir.join("data");
    fs::create_dir_all(&data_data).map_err(|e| format!("mkdir data/data: {e}"))?;
    let user_dir = rootfs.join("data/user");
    fs::create_dir_all(&user_dir).map_err(|e| format!("mkdir /data/user: {e}"))?;
    bind_mount(rootfs, &data_data, "/data/user/0", false)?;

    let tmp = ensure_target(rootfs, "/tmp", false)?;
    do_mount(
        Some(Path::new("tmpfs")),
        &tmp,
        Some("tmpfs"),
        0,
        Some("mode=1777"),
    )?;

    // Android keeps a dedicated /cache partition. DiskStatsService and the
    // framework storage diagnostics statfs this path; leaving it absent makes
    // them report an invalid path and prevents cache accounting from working.
    let cache = ensure_target(rootfs, "/cache", false)?;
    do_mount(
        Some(Path::new("tmpfs")),
        &cache,
        Some("tmpfs"),
        0,
        Some("mode=0770,size=512m"),
    )?;

    // Bind the host GPU/allocator Unix sockets into the sandbox. The host
    // keeps /dev/udmabuf, /dev/dma_heap and /dev/nvidia* outside the sandbox;
    // only these scoped socket endpoints and the single render node used for
    // DRM syncobjs are visible. A staging copy under /run/droidlayer-gfx lets
    // app tasks re-bind the sockets into their private /tmp mount namespace
    // after pivot_root.
    if !spec.graphics_sockets.is_empty() {
        ensure_target(rootfs, "/run/droidlayer-gfx", false)?;
        for sock in &spec.graphics_sockets {
            if !sock.host_path.exists() {
                eprintln!(
                    "droidlayer-sandbox: graphics socket {} is not present yet",
                    sock.host_path.display()
                );
                continue;
            }
            let host_str = sock.host_path.to_string_lossy().into_owned();
            let name = Path::new(&sock.guest_path)
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("invalid graphics socket guest path {}", sock.guest_path))?;
            bind_device(rootfs, &host_str, &sock.guest_path, 0o666)?;
            let staging = format!("/run/droidlayer-gfx/{name}");
            bind_device(rootfs, &host_str, &staging, 0o666)?;
        }
    }

    // Publish the host network description from droidlayerd read-only into the
    // sandbox. The session shares the host network namespace, so the Android
    // framework uses the host's addresses, routes and DNS directly through the
    // real host interfaces rather than a guest NAT configuration.
    if let Some(net_dir) = &spec.network_config_dir {
        fs::create_dir_all(net_dir).map_err(|e| format!("mkdir {}: {e}", net_dir.display()))?;
        bind_mount(rootfs, net_dir, "/run/droidlayer-net", true)?;
    }

    // Minimal /dev allowlist in a fresh tmpfs.
    let dev = ensure_target(rootfs, "/dev", false)?;
    do_mount(
        Some(Path::new("tmpfs")),
        &dev,
        Some("tmpfs"),
        0,
        Some("mode=0755"),
    )?;
    for (name, mode) in [
        ("/dev/null", 0o666),
        ("/dev/zero", 0o666),
        ("/dev/full", 0o666),
        ("/dev/random", 0o666),
        ("/dev/urandom", 0o666),
        ("/dev/fuse", 0o666),
    ] {
        bind_device(rootfs, name, name, mode)?;
    }
    for dev in &spec.graphics_devices {
        if !dev.host_path.exists() {
            eprintln!(
                "droidlayer-sandbox: graphics device {} is not present yet",
                dev.host_path.display()
            );
            continue;
        }
        let host_str = dev.host_path.to_string_lossy().into_owned();
        bind_device(rootfs, &host_str, &dev.guest_path, 0o666)?;
    }
    fs::create_dir_all(rootfs.join("dev/socket")).map_err(|e| format!("mkdir dev/socket: {e}"))?;
    if let Some(sock) = &spec.audio_socket {
        if !sock.host_path.exists() {
            eprintln!(
                "droidlayer-sandbox: audio socket {} is not present yet",
                sock.host_path.display()
            );
        } else {
            let host_str = sock.host_path.to_string_lossy().into_owned();
            bind_device(rootfs, &host_str, &sock.guest_path, 0o666)?;
        }
    }

    if spec.binderfs {
        let bdir = ensure_target(rootfs, "/dev/binderfs", false)?;
        do_mount(Some(Path::new("binder")), &bdir, Some("binder"), 0, None)
            .map_err(|e| format!("binderfs mount failed: {e}"))?;
        for name in ["binder", "hwbinder", "vndbinder"] {
            binderfs_add_device(&bdir, name, rootfs)?;
        }
        for (src, dst, mode) in [
            ("/dev/binderfs/binder", "/dev/binder", 0o666),
            ("/dev/binderfs/hwbinder", "/dev/hwbinder", 0o666),
            ("/dev/binderfs/vndbinder", "/dev/vndbinder", 0o666),
        ] {
            let src_path = rootfs_target(rootfs, src)?;
            if !src_path.exists() {
                return Err(format!(
                    "binderfs device missing after BINDER_CTL_ADD: {src}"
                ));
            }
            let src_str = src_path.to_string_lossy().into_owned();
            bind_device(rootfs, &src_str, dst, mode)?;
        }
    }

    let prop_dir = ensure_target(rootfs, "/dev/__properties__", false)?;
    if let Some(stage) = props {
        do_mount(Some(stage), &prop_dir, None, libc::MS_BIND, None)?;
    } else {
        let _ = fs::set_permissions(&prop_dir, fs::Permissions::from_mode(0o755));
    }

    // Bind the host-delegated cgroup v2 subtree at /sys/fs/cgroup so genuine
    // Android libprocessgroup can create per-UID/process groups in the same
    // hierarchy the session lives in.
    if let Some(cg) = cgroup_root {
        let cg_dir = ensure_target(rootfs, "/sys/fs/cgroup", false)?;
        do_mount(Some(cg), &cg_dir, None, libc::MS_BIND | libc::MS_REC, None)?;
    }
    Ok(())
}

fn pivot_into(rootfs: &Path) -> Result<(), String> {
    do_mount(
        Some(rootfs),
        rootfs,
        None,
        libc::MS_BIND | libc::MS_REC,
        None,
    )?;
    let cr = cpath(rootfs)?;
    if unsafe { libc::chdir(cr.as_ptr()) } != 0 {
        return Err(format!("chdir rootfs: {}", std::io::Error::last_os_error()));
    }
    let old = rootfs.join(".oldroot");
    let cold = cpath(&old)?;
    unsafe { libc::mkdir(cold.as_ptr(), 0o700) };
    let dot = CString::new(".").unwrap();
    let r = unsafe { libc::syscall(libc::SYS_pivot_root, dot.as_ptr(), cold.as_ptr()) };
    if r != 0 {
        return Err(format!("pivot_root: {}", std::io::Error::last_os_error()));
    }
    let slash = CString::new("/").unwrap();
    unsafe {
        libc::chdir(slash.as_ptr());
    }
    Ok(())
}

fn set_pdeathsig() {
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
    }
}

fn write_file(path: &str, data: &str) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("open {path}: {e}"))?;
    f.write_all(data.as_bytes())
        .map_err(|e| format!("write {path}: {e}"))?;
    Ok(())
}

fn map_is_single_self(m: &[IdMapEntry], host: u32) -> bool {
    m.len() == 1 && m[0].inside == 0 && m[0].outside == host && m[0].count == 1
}

fn run_helper(prog: &str, args: &[String]) -> Result<(), String> {
    let out = Command::new(prog)
        .args(args)
        .output()
        .map_err(|e| format!("exec {prog}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{prog} failed: status={} stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn install_maps(
    pid: i32,
    spec: &SandboxSpec,
    single_uid: bool,
    single_gid: bool,
) -> Result<(), String> {
    let base = format!("/proc/{pid}");
    if single_gid {
        let _ = write_file(&format!("{base}/setgroups"), "deny");
    }
    if single_uid {
        let (i, o, c) = (
            spec.uid_map[0].inside,
            spec.uid_map[0].outside,
            spec.uid_map[0].count,
        );
        write_file(&format!("{base}/uid_map"), &format!("{i} {o} {c}\n"))?;
    } else {
        let mut args = vec![pid.to_string()];
        for e in &spec.uid_map {
            args.push(e.inside.to_string());
            args.push(e.outside.to_string());
            args.push(e.count.to_string());
        }
        run_helper("newuidmap", &args)?;
    }
    if single_gid {
        let (i, o, c) = (
            spec.gid_map[0].inside,
            spec.gid_map[0].outside,
            spec.gid_map[0].count,
        );
        write_file(&format!("{base}/gid_map"), &format!("{i} {o} {c}\n"))?;
    } else {
        let mut args = vec![pid.to_string()];
        for e in &spec.gid_map {
            args.push(e.inside.to_string());
            args.push(e.outside.to_string());
            args.push(e.count.to_string());
        }
        run_helper("newgidmap", &args)?;
    }
    Ok(())
}

fn exit_code_from_status(status: i32) -> i32 {
    if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        1
    }
}

struct StageDirs {
    rootfs: PathBuf,
    props: Option<PathBuf>,
}

impl Drop for StageDirs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.rootfs);
        if let Some(p) = &self.props {
            let _ = fs::remove_dir_all(p);
        }
    }
}

/// Top-level session launcher. Returns the process exit code for the session.
pub fn run_session(spec: SandboxSpec, control_fd: RawFd) -> i32 {
    let spec = match spec.normalize() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("droidlayer-sandbox: {e}");
            return 125;
        }
    };
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let rootfs = spec
        .run_dir
        .join(format!("rootfs-{}-{nonce}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&rootfs) {
        eprintln!(
            "droidlayer-sandbox: create rootfs {}: {e}",
            rootfs.display()
        );
        return 125;
    }
    let props = match spec.bundle.property_info.as_ref() {
        Some(src) => {
            let dir = spec
                .run_dir
                .join(format!("props-{}-{nonce}", std::process::id()));
            let res = (|| -> Result<PathBuf, String> {
                fs::create_dir_all(&dir).map_err(|e| format!("create props dir: {e}"))?;
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("chmod props dir: {e}"))?;
                let dst = dir.join("property_info");
                fs::copy(src, &dst).map_err(|e| format!("copy property_info: {e}"))?;
                fs::set_permissions(&dst, fs::Permissions::from_mode(0o644))
                    .map_err(|e| format!("chmod property_info: {e}"))?;
                Ok(dir)
            })();
            match res {
                Ok(d) => Some(d),
                Err(e) => {
                    eprintln!("droidlayer-sandbox: {e}");
                    let _ = fs::remove_dir_all(&rootfs);
                    return 125;
                }
            }
        }
        None => None,
    };
    let stage = StageDirs { rootfs, props };
    let cgroup = match crate::cgroup::DelegatedCgroup::create() {
        Ok(cg) => Some(cg),
        Err(e) => {
            eprintln!("droidlayer-sandbox: warning: {e}; continuing without delegated cgroup");
            None
        }
    };
    let host_uid = unsafe { libc::getuid() };
    let host_gid = unsafe { libc::getgid() };
    let single_uid = map_is_single_self(&spec.uid_map, host_uid);
    let single_gid = map_is_single_self(&spec.gid_map, host_gid);

    let mut p2c = [0i32; 2];
    let mut c2p = [0i32; 2];
    if unsafe { libc::pipe(p2c.as_mut_ptr()) } != 0 || unsafe { libc::pipe(c2p.as_mut_ptr()) } != 0
    {
        eprintln!(
            "droidlayer-sandbox: pipe: {}",
            std::io::Error::last_os_error()
        );
        return 125;
    }
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        eprintln!(
            "droidlayer-sandbox: fork: {}",
            std::io::Error::last_os_error()
        );
        return 125;
    }
    if pid == 0 {
        unsafe {
            libc::close(p2c[1]);
            libc::close(c2p[0]);
        }
        set_pdeathsig();
        let fail = |msg: String| -> ! {
            eprintln!("droidlayer-sandbox: {msg}");
            std::process::exit(125);
        };
        if unsafe { libc::unshare(CLONE_NEWUSER) } != 0 {
            fail(format!(
                "unshare(CLONE_NEWUSER): {}",
                std::io::Error::last_os_error()
            ));
        }
        let msg = b"R";
        if unsafe { libc::write(c2p[1], msg.as_ptr() as *const _, 1) } != 1 {
            fail("signal parent after userns".into());
        }
        let mut ack = 0u8;
        let r = unsafe { libc::read(p2c[0], &mut ack as *mut _ as *mut _, 1) };
        if r != 1 || ack != b'G' {
            fail("parent failed to install uid/gid maps".into());
        }
        unsafe {
            libc::close(c2p[1]);
            libc::close(p2c[0]);
        }
        if unsafe { libc::unshare(CLONE_NEWNS) } != 0 {
            fail(format!(
                "unshare(CLONE_NEWNS): {}",
                std::io::Error::last_os_error()
            ));
        }
        if let Err(e) = do_mount(
            None,
            Path::new("/"),
            None,
            libc::MS_REC | libc::MS_PRIVATE,
            None,
        ) {
            fail(format!("make mounts private: {e}"));
        }
        if let Err(e) = setup_mounts(
            &spec,
            &stage.rootfs,
            stage.props.as_deref(),
            cgroup.as_ref().map(|c| c.root()),
        ) {
            fail(e);
        }
        if let Err(e) = pivot_into(&stage.rootfs) {
            fail(e);
        }
        // Root was made private above to isolate the sandbox from the host.
        // Give the guest a fresh shared peer group so vold's runtime FUSE and
        // /mnt/pass_through bind mounts propagate into app mount namespaces
        // (notably MediaProvider's pass-through /storage view).
        if let Err(e) = do_mount(
            None,
            Path::new("/"),
            None,
            libc::MS_SHARED | libc::MS_REC,
            None,
        ) {
            fail(format!("make sandbox mounts shared: {e}"));
        }
        if unsafe { libc::unshare(CLONE_NEWPID) } != 0 {
            fail(format!(
                "unshare(CLONE_NEWPID): {}",
                std::io::Error::last_os_error()
            ));
        }
        let gpid = unsafe { libc::fork() };
        if gpid < 0 {
            fail(format!("fork guest: {}", std::io::Error::last_os_error()));
        }
        if gpid == 0 {
            set_pdeathsig();
            let fail_b = |msg: String| -> ! {
                eprintln!("droidlayer-sandbox: {msg}");
                std::process::exit(125);
            };
            let proc_mnt = Path::new("/proc");
            if let Err(e) = do_mount(
                Some(Path::new("proc")),
                proc_mnt,
                Some("proc"),
                libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                None,
            ) {
                fail_b(format!("mount procfs: {e}"));
            }
            let c_old = CString::new("/.oldroot").unwrap();
            if unsafe { libc::umount2(c_old.as_ptr(), libc::MNT_DETACH) } != 0 {
                fail_b(format!(
                    "detach old root: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let _ = fs::remove_dir("/.oldroot");
            match run_supervisor(spec, control_fd) {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    eprintln!("droidlayer-sandbox: supervisor error: {e}");
                    std::process::exit(1);
                }
            }
        }
        unsafe {
            libc::close(control_fd);
        }
        let mut status = 0i32;
        loop {
            let r = unsafe { libc::waitpid(gpid, &mut status, 0) };
            if r == gpid {
                break;
            }
            if r < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            fail(format!(
                "waitpid guest: {}",
                std::io::Error::last_os_error()
            ));
        }
        std::process::exit(exit_code_from_status(status));
    }

    unsafe {
        libc::close(p2c[0]);
        libc::close(c2p[1]);
    }
    let mut ready = 0u8;
    let r = unsafe { libc::read(c2p[0], &mut ready as *mut _ as *mut _, 1) };
    let map_result = if r != 1 {
        Err("child did not report userns ready".to_string())
    } else {
        install_maps(pid, &spec, single_uid, single_gid)
    };
    if let Err(e) = map_result {
        eprintln!("droidlayer-sandbox: {e}");
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        return 125;
    }
    let ack = b"G";
    if unsafe { libc::write(p2c[1], ack.as_ptr() as *const _, 1) } != 1 {
        eprintln!("droidlayer-sandbox: failed to ack child");
        return 125;
    }
    unsafe {
        libc::close(p2c[1]);
        libc::close(c2p[0]);
        libc::close(control_fd);
    }
    let mut status = 0i32;
    loop {
        let r = unsafe { libc::waitpid(pid, &mut status, 0) };
        if r == pid {
            break;
        }
        if r < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        eprintln!(
            "droidlayer-sandbox: waitpid: {}",
            std::io::Error::last_os_error()
        );
        return 125;
    }
    drop(stage);
    exit_code_from_status(status)
}

fn query_landlock_abi() -> i64 {
    const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
    const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
    unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<u8>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        ) as i64
    }
}

fn base_env() -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for (k, v) in [
        (
            "PATH",
            "/system/bin:/system_ext/bin:/product/bin:/vendor/bin:/apex/com.android.runtime/bin:/apex/com.android.art/bin",
        ),
        ("ANDROID_ROOT", "/system"),
        ("ANDROID_DATA", "/data"),
        ("ANDROID_STORAGE", "/storage"),
        ("EXTERNAL_STORAGE", "/sdcard"),
        ("ANDROID_ART_ROOT", "/apex/com.android.art"),
        ("ANDROID_I18N_ROOT", "/apex/com.android.i18n"),
        ("ANDROID_TZDATA_ROOT", "/apex/com.android.tzdata"),
        ("HOME", "/storage/emulated/0"),
        ("TMPDIR", "/tmp"),
    ] {
        env.insert(k.to_string(), v.to_string());
    }
    env
}

fn send_event(fd: RawFd, event: &SessionEvent) -> Result<(), String> {
    let mut line = serde_json::to_vec(event).map_err(|e| format!("serialize event: {e}"))?;
    line.push(b'\n');
    let mut off = 0usize;
    while off < line.len() {
        let n = unsafe {
            libc::send(
                fd,
                line[off..].as_ptr() as *const libc::c_void,
                line.len() - off,
                0,
            )
        };
        if n > 0 {
            off += n as usize;
        } else {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if e.raw_os_error() == Some(libc::EAGAIN) || e.raw_os_error() == Some(libc::EWOULDBLOCK)
            {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                unsafe { libc::poll(&mut pfd, 1, 100) };
                continue;
            }
            return Err(format!("send event: {e}"));
        }
    }
    Ok(())
}

fn recv_available(fd: RawFd, buf: &mut Vec<u8>) -> Result<bool, String> {
    let mut chunk = [0u8; 4096];
    loop {
        let n = unsafe {
            libc::recv(
                fd,
                chunk.as_mut_ptr() as *mut libc::c_void,
                chunk.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if n > 0 {
            buf.extend_from_slice(&chunk[..n as usize]);
        } else if n == 0 {
            return Ok(false);
        } else {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if e.raw_os_error() == Some(libc::EAGAIN) || e.raw_os_error() == Some(libc::EWOULDBLOCK)
            {
                return Ok(true);
            }
            return Err(format!("recv command: {e}"));
        }
    }
}

struct TaskEntry {
    spec: TaskSpec,
    pid: Option<i32>,
    running: bool,
}

fn read_proc_ppid(pid: i32) -> Option<i32> {
    let text = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

/// Resolve a property client PID to the managed task that owns it, walking
/// /proc parent links so children of a managed service inherit its ACL identity.
fn resolve_peer_task<'a>(pid: u32, tasks: &'a HashMap<String, TaskEntry>) -> Option<&'a TaskSpec> {
    let mut cur = pid as i32;
    for _ in 0..32 {
        if cur <= 0 {
            break;
        }
        if let Some(t) = tasks.values().find(|t| t.running && t.pid == Some(cur)) {
            return Some(&t.spec);
        }
        if cur == 1 {
            break;
        }
        let Some(ppid) = read_proc_ppid(cur) else {
            break;
        };
        if ppid <= 0 || ppid == cur {
            break;
        }
        cur = ppid;
    }
    None
}

fn prepare_app_data(uid: u32, gid: u32) -> Result<(), String> {
    fs::create_dir_all("/data/user").map_err(|e| format!("create /data/user: {e}"))?;
    let _ = fs::set_permissions("/data/user", fs::Permissions::from_mode(0o755));
    let app_data = PathBuf::from(format!("/data/user/{uid}"));
    fs::create_dir_all(&app_data).map_err(|e| format!("create {}: {e}", app_data.display()))?;
    let c = cpath(&app_data)?;
    if unsafe { libc::chown(c.as_ptr(), uid, gid) } != 0 {
        return Err(format!(
            "chown {} to {uid}:{gid}: {}",
            app_data.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn uid_in_map(map: &[IdMapEntry], id: u32) -> bool {
    map.iter()
        .any(|e| id >= e.inside && id < e.inside.saturating_add(e.count))
}

fn drop_credentials(uid: u32, gid: u32, capabilities: &[u32]) -> Result<(), String> {
    if !capabilities.is_empty() && unsafe { libc::prctl(libc::PR_SET_KEEPCAPS, 1, 0, 0, 0) } != 0 {
        return Err(format!(
            "PR_SET_KEEPCAPS: {}",
            std::io::Error::last_os_error()
        ));
    }
    unsafe {
        if libc::setgroups(0, std::ptr::null()) != 0 {
            return Err(format!("setgroups(0): {}", std::io::Error::last_os_error()));
        }
        if libc::setresgid(gid, gid, gid) != 0 {
            return Err(format!(
                "setresgid({gid}): {}",
                std::io::Error::last_os_error()
            ));
        }
        if libc::setresuid(uid, uid, uid) != 0 {
            return Err(format!(
                "setresuid({uid}): {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    #[repr(C)]
    struct CapHeader {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CapData {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let hdr = CapHeader {
        version: 0x20080522,
        pid: 0,
    };
    let mut data = [CapData {
        effective: 0,
        permitted: 0,
        inheritable: 0,
    }; 2];
    for &cap in capabilities {
        if cap >= 64 {
            return Err(format!("capability {cap} out of range"));
        }
        let bit = 1u32 << (cap % 32);
        let word = &mut data[(cap / 32) as usize];
        word.effective |= bit;
        word.permitted |= bit;
        word.inheritable |= bit;
    }
    unsafe {
        if libc::syscall(libc::SYS_capset, &hdr as *const _, data.as_ptr()) != 0 {
            return Err(format!(
                "capset({} capabilities): {}",
                capabilities.len(),
                std::io::Error::last_os_error()
            ));
        }
        for &cap in capabilities {
            if libc::prctl(
                libc::PR_CAP_AMBIENT,
                libc::PR_CAP_AMBIENT_RAISE,
                cap as libc::c_ulong,
                0,
                0,
            ) != 0
            {
                return Err(format!(
                    "PR_CAP_AMBIENT_RAISE({cap}): {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
        if !capabilities.is_empty() && libc::prctl(libc::PR_SET_KEEPCAPS, 0, 0, 0, 0) != 0 {
            return Err(format!(
                "clear PR_SET_KEEPCAPS: {}",
                std::io::Error::last_os_error()
            ));
        }
        if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
            return Err(format!(
                "PR_SET_DUMPABLE: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
const SYS_LANDLOCK_ADD_RULE: libc::c_long = 445;
const SYS_LANDLOCK_RESTRICT_SELF: libc::c_long = 446;
const LANDLOCK_RULE_PATH_BENEATH: u32 = 1;

const LL_EXECUTE: u64 = 1 << 0;
const LL_WRITE_FILE: u64 = 1 << 1;
const LL_READ_FILE: u64 = 1 << 2;
const LL_READ_DIR: u64 = 1 << 3;
const LL_REMOVE_DIR: u64 = 1 << 4;
const LL_REMOVE_FILE: u64 = 1 << 5;
const LL_MAKE_CHAR: u64 = 1 << 6;
const LL_MAKE_DIR: u64 = 1 << 7;
const LL_MAKE_REG: u64 = 1 << 8;
const LL_MAKE_SOCK: u64 = 1 << 9;
const LL_MAKE_FIFO: u64 = 1 << 10;
const LL_MAKE_BLOCK: u64 = 1 << 11;
const LL_MAKE_SYM: u64 = 1 << 12;
const LL_REFER: u64 = 1 << 13;
const LL_TRUNCATE: u64 = 1 << 14;
const LL_IOCTL_DEV: u64 = 1 << 15;

#[repr(C)]
struct LandlockRulesetAttr {
    handled_access_fs: u64,
}

#[repr(C)]
struct LandlockPathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

fn ll_add_rule(ruleset: i32, path: &Path, access: u64) -> Result<(), String> {
    let c = cpath(path)?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!(
            "landlock open {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let attr = LandlockPathBeneathAttr {
        allowed_access: access,
        parent_fd: fd,
    };
    let rc = unsafe {
        libc::syscall(
            SYS_LANDLOCK_ADD_RULE,
            ruleset,
            LANDLOCK_RULE_PATH_BENEATH,
            &attr as *const _,
            0,
        )
    };
    let err = std::io::Error::last_os_error();
    unsafe { libc::close(fd) };
    if rc != 0 {
        return Err(format!(
            "landlock add rule {} access={access:#x}: {err}",
            path.display()
        ));
    }
    Ok(())
}

fn apply_landlock_app(spec: &SandboxSpec, uid: u32) -> Result<(), String> {
    let abi = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<u8>(),
            0usize,
            1u32,
        )
    };
    if abi < 0 {
        return Err(format!(
            "landlock unavailable: {}",
            std::io::Error::last_os_error()
        ));
    }
    let abi = abi as i64;
    let mut handled = LL_EXECUTE
        | LL_WRITE_FILE
        | LL_READ_FILE
        | LL_READ_DIR
        | LL_REMOVE_DIR
        | LL_REMOVE_FILE
        | LL_MAKE_CHAR
        | LL_MAKE_DIR
        | LL_MAKE_REG
        | LL_MAKE_SOCK
        | LL_MAKE_FIFO
        | LL_MAKE_BLOCK
        | LL_MAKE_SYM
        | LL_REFER
        | LL_TRUNCATE;
    if abi >= 6 {
        handled |= LL_IOCTL_DEV;
    }
    let attr = LandlockRulesetAttr {
        handled_access_fs: handled,
    };
    let ruleset = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            &attr as *const LandlockRulesetAttr,
            std::mem::size_of::<LandlockRulesetAttr>(),
            0,
        )
    };
    if ruleset < 0 {
        return Err(format!(
            "landlock_create_ruleset: {}",
            std::io::Error::last_os_error()
        ));
    }
    let ruleset = ruleset as i32;
    let ro_dir = LL_READ_FILE | LL_READ_DIR | LL_EXECUTE;
    for p in [
        "/system",
        "/system_ext",
        "/product",
        "/vendor",
        "/apex",
        "/linkerconfig",
    ] {
        if Path::new(p).exists() {
            ll_add_rule(ruleset, Path::new(p), ro_dir)?;
        }
    }
    if Path::new("/dev/__properties__").exists() {
        ll_add_rule(
            ruleset,
            Path::new("/dev/__properties__"),
            LL_READ_FILE | LL_READ_DIR,
        )?;
    }
    if Path::new("/proc").exists() {
        ll_add_rule(ruleset, Path::new("/proc"), LL_READ_FILE | LL_READ_DIR)?;
    }
    let app_data = PathBuf::from(format!("/data/user/{uid}"));
    let rw_dir = ro_dir
        | LL_WRITE_FILE
        | LL_REMOVE_DIR
        | LL_REMOVE_FILE
        | LL_MAKE_DIR
        | LL_MAKE_REG
        | LL_MAKE_SOCK
        | LL_MAKE_FIFO
        | LL_MAKE_SYM
        | LL_TRUNCATE
        | LL_REFER;
    ll_add_rule(ruleset, &app_data, rw_dir)?;
    if Path::new("/tmp").exists() {
        ll_add_rule(ruleset, Path::new("/tmp"), rw_dir)?;
    }
    if Path::new("/storage/emulated/0").exists() {
        ll_add_rule(ruleset, Path::new("/storage/emulated/0"), rw_dir)?;
    }
    let mut dev_file = LL_READ_FILE | LL_WRITE_FILE;
    if abi >= 6 {
        dev_file |= LL_IOCTL_DEV;
    }
    for p in [
        "/dev/null",
        "/dev/zero",
        "/dev/full",
        "/dev/random",
        "/dev/urandom",
        "/dev/binder",
    ] {
        if Path::new(p).exists() {
            ll_add_rule(ruleset, Path::new(p), dev_file)?;
        }
    }
    for dev in &spec.graphics_devices {
        if Path::new(&dev.guest_path).exists() {
            ll_add_rule(ruleset, Path::new(&dev.guest_path), dev_file)?;
        }
    }
    if Path::new("/dev/binderfs").exists() {
        let mut access = LL_READ_FILE | LL_READ_DIR;
        if abi >= 6 {
            access |= LL_IOCTL_DEV;
        }
        ll_add_rule(ruleset, Path::new("/dev/binderfs"), access)?;
    }
    let rc = unsafe { libc::syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset, 0) };
    let err = std::io::Error::last_os_error();
    unsafe { libc::close(ruleset) };
    if rc != 0 {
        return Err(format!("landlock_restrict_self: {err}"));
    }
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JMP_JEQ_K: u16 = 0x15;
const BPF_JMP_JGE_K: u16 = 0x35;
const BPF_RET_K: u16 = 0x06;
const SECCOMP_RET_ALLOW: u32 = 0x7fff0000;
const SECCOMP_RET_ERRNO_SUCCESS: u32 = 0x00050000;
const SECCOMP_RET_ERRNO_EPERM: u32 = 0x00050000 | 1;
const SECCOMP_RET_KILL_PROCESS: u32 = 0x80000000;

/// Mirror Android init's `setrlimit nice 40 40` for guest processes. On hosts
/// whose hard RLIMIT_NICE is lower (for example the common -11 ceiling from a
/// desktop audio group), negative thread priorities requested by Android apps
/// and media libraries would fail with EACCES. When the limit cannot be raised,
/// let those out-of-range setpriority calls succeed as no-ops so apps that
/// expect Android's init rlimit do not crash on a host policy difference.
fn apply_nice_compat() -> Result<(), String> {
    let mut rl = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NICE, &mut rl) } != 0 {
        return Err(format!(
            "getrlimit(RLIMIT_NICE): {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut cur = rl.rlim_cur;
    if cur < 40 && rl.rlim_max > cur {
        let target = rl.rlim_max.min(40);
        let next = libc::rlimit {
            rlim_cur: target,
            rlim_max: rl.rlim_max,
        };
        if unsafe { libc::setrlimit(libc::RLIMIT_NICE, &next) } == 0 {
            cur = target;
        }
    }
    if cur < 40 && rl.rlim_max < 40 {
        let wanted = libc::rlimit {
            rlim_cur: 40,
            rlim_max: 40,
        };
        if unsafe { libc::setrlimit(libc::RLIMIT_NICE, &wanted) } == 0 {
            cur = 40;
        }
    }
    if cur >= 40 {
        return Ok(());
    }

    let min_nice = 20i32.saturating_sub(cur.min(39) as i32);
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(format!(
            "PR_SET_NO_NEW_PRIVS: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut f = Vec::new();
    f.push(SockFilter {
        code: BPF_LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 4,
    });
    f.push(SockFilter {
        code: BPF_JMP_JEQ_K,
        jt: 1,
        jf: 0,
        k: 0xc000003e,
    });
    f.push(SockFilter {
        code: BPF_RET_K,
        jt: 0,
        jf: 0,
        k: SECCOMP_RET_KILL_PROCESS,
    });
    f.push(SockFilter {
        code: BPF_LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 0,
    });
    if min_nice >= 0 {
        // Negative priorities are all outside the allowed range.
        f.push(SockFilter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 5,
            k: libc::SYS_setpriority as u32,
        });
        f.push(SockFilter {
            code: BPF_LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 16,
        });
        f.push(SockFilter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 3,
            k: 0,
        });
        f.push(SockFilter {
            code: BPF_LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 32,
        });
        f.push(SockFilter {
            code: BPF_JMP_JGE_K,
            jt: 0,
            jf: 1,
            k: 0x80000000,
        });
        f.push(SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ERRNO_SUCCESS,
        });
        f.push(SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ALLOW,
        });
    } else {
        // Intercept negative priorities below min_nice (all negative values
        // are greater as unsigned integers; test the sign bit first).
        let threshold = min_nice as u32;
        f.push(SockFilter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 6,
            k: libc::SYS_setpriority as u32,
        });
        f.push(SockFilter {
            code: BPF_LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 16,
        });
        f.push(SockFilter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 4,
            k: 0,
        });
        f.push(SockFilter {
            code: BPF_LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 32,
        });
        f.push(SockFilter {
            code: BPF_JMP_JGE_K,
            jt: 0,
            jf: 2,
            k: 0x80000000,
        });
        f.push(SockFilter {
            code: BPF_JMP_JGE_K,
            jt: 1,
            jf: 0,
            k: threshold,
        });
        f.push(SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ERRNO_SUCCESS,
        });
        f.push(SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ALLOW,
        });
    }
    let prog = SockFprog {
        len: f.len() as u16,
        filter: f.as_ptr(),
    };
    let rc = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &prog as *const SockFprog,
            0,
            0,
        )
    };
    if rc != 0 {
        return Err(format!(
            "PR_SET_SECCOMP(nice): {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn apply_seccomp_app() -> Result<(), String> {
    // Baseline app denylist (Milestone 1). Hardening to a tested allowlist is
    // tracked in android/README.md (B11) and must not be treated as a
    // complete sandbox policy.
    let denied: &[i64] = &[
        libc::SYS_ptrace,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_pivot_root,
        libc::SYS_chroot,
        libc::SYS_setns,
        libc::SYS_unshare,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_kexec_load,
        libc::SYS_reboot,
        libc::SYS_swapon,
        libc::SYS_swapoff,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_open_by_handle_at,
        libc::SYS_name_to_handle_at,
        libc::SYS_userfaultfd,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_personality,
    ];
    let mut f = Vec::new();
    f.push(SockFilter {
        code: BPF_LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 4,
    });
    f.push(SockFilter {
        code: BPF_JMP_JEQ_K,
        jt: 1,
        jf: 0,
        k: 0xc000003e,
    });
    f.push(SockFilter {
        code: BPF_RET_K,
        jt: 0,
        jf: 0,
        k: SECCOMP_RET_KILL_PROCESS,
    });
    f.push(SockFilter {
        code: BPF_LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 0,
    });
    for &nr in denied {
        f.push(SockFilter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 1,
            k: nr as u32,
        });
        f.push(SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ERRNO_EPERM,
        });
    }
    f.push(SockFilter {
        code: BPF_RET_K,
        jt: 0,
        jf: 0,
        k: SECCOMP_RET_ALLOW,
    });
    let prog = SockFprog {
        len: f.len() as u16,
        filter: f.as_ptr(),
    };
    let rc = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &prog as *const SockFprog,
            0,
            0,
        )
    };
    if rc != 0 {
        return Err(format!(
            "PR_SET_SECCOMP: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn create_service_socket(sock: &crate::ServiceSocketSpec) -> Result<RawFd, String> {
    let socket_type = match sock.socket_type {
        crate::ServiceSocketType::Stream => libc::SOCK_STREAM,
        crate::ServiceSocketType::Seqpacket | crate::ServiceSocketType::SeqpacketPasscred => {
            libc::SOCK_SEQPACKET
        }
        crate::ServiceSocketType::Dgram | crate::ServiceSocketType::DgramPasscred => {
            libc::SOCK_DGRAM
        }
    };
    let fd = unsafe { libc::socket(libc::AF_UNIX, socket_type | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(format!(
            "socket {}: {}",
            sock.name,
            std::io::Error::last_os_error()
        ));
    }
    if matches!(
        sock.socket_type,
        crate::ServiceSocketType::DgramPasscred | crate::ServiceSocketType::SeqpacketPasscred
    ) {
        let on: libc::c_int = 1;
        if unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PASSCRED,
                &on as *const libc::c_int as *const libc::c_void,
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        } != 0
        {
            let e = std::io::Error::last_os_error();
            unsafe { libc::close(fd) };
            return Err(format!("setsockopt SO_PASSCRED {}: {e}", sock.name));
        }
    }
    let path = format!("/dev/socket/{}", sock.name);
    let cpath = match cpath(Path::new(&path)) {
        Ok(p) => p,
        Err(e) => {
            unsafe { libc::close(fd) };
            return Err(e);
        }
    };
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let bytes = path.as_bytes();
    if bytes.len() >= addr.sun_path.len() {
        unsafe { libc::close(fd) };
        return Err(format!("socket path too long: {path}"));
    }
    for (i, b) in bytes.iter().enumerate() {
        addr.sun_path[i] = *b as libc::c_char;
    }
    unsafe {
        libc::unlink(cpath.as_ptr());
    }
    let addr_len =
        (std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t;
    let bind_rc = unsafe {
        libc::bind(
            fd,
            &addr as *const libc::sockaddr_un as *const libc::sockaddr,
            addr_len,
        )
    };
    if bind_rc != 0 {
        let e = std::io::Error::last_os_error();
        unsafe {
            libc::close(fd);
        }
        return Err(format!("bind {path}: {e}"));
    }
    if unsafe { libc::chmod(cpath.as_ptr(), sock.mode as libc::mode_t) } != 0 {
        let e = std::io::Error::last_os_error();
        unsafe {
            libc::close(fd);
            libc::unlink(cpath.as_ptr());
        }
        return Err(format!("chmod {path}: {e}"));
    }
    if let (Some(uid), Some(gid)) = (sock.uid, sock.gid) {
        if unsafe { libc::chown(cpath.as_ptr(), uid, gid) } != 0 {
            let e = std::io::Error::last_os_error();
            unsafe {
                libc::close(fd);
                libc::unlink(cpath.as_ptr());
            }
            return Err(format!("chown {path}: {e}"));
        }
    }
    if socket_type != libc::SOCK_DGRAM {
        if unsafe { libc::listen(fd, 16) } != 0 {
            let e = std::io::Error::last_os_error();
            unsafe {
                libc::close(fd);
                libc::unlink(cpath.as_ptr());
            }
            return Err(format!("listen {path}: {e}"));
        }
    }
    Ok(fd)
}

fn provision_boot_data() -> Result<(), String> {
    // Directories normally created by Android init before zygote/system_server
    // start. They are session-private under the sandboxed /data bind mount.
    // (path, mode, uid, gid); uid/gid None keeps the invoking owner.
    for (path, mode, uid, gid) in [
        ("/data/dalvik-cache", 0o771, None, None),
        ("/data/dalvik-cache/x86_64", 0o771, None, None),
        ("/data/misc", 0o1771, Some(1000), Some(9997)),
        ("/data/misc/installd", 0o700, None, None),
        ("/data/misc/keystore", 0o700, Some(0), Some(0)),
        ("/data/misc/net", 0o750, Some(0), Some(2000)),
        ("/data/misc/adb", 0o770, Some(0), Some(2000)),
        (
            "/data/misc/network_watchlist",
            0o774,
            Some(1000),
            Some(1000),
        ),
        ("/data/media", 0o771, Some(1023), Some(1023)),
        ("/data/media/0", 0o770, Some(1023), Some(1023)),
        ("/data/misc/user", 0o771, None, None),
        ("/data/misc/user/0", 0o750, Some(1000), Some(9997)),
        ("/data/misc_ce", 0o551, Some(1000), Some(9997)),
        ("/data/misc_ce/0", 0o771, Some(1000), Some(1000)),
        ("/data/misc_ce/0/apexdata", 0o771, Some(1000), Some(1000)),
        (
            "/data/misc_ce/0/apexdata/com.android.permission",
            0o700,
            Some(1000),
            Some(1000),
        ),
        ("/data/misc_de", 0o551, Some(1000), Some(9997)),
        ("/data/misc_de/0", 0o771, Some(1000), Some(1000)),
        ("/data/misc_de/0/apexdata", 0o771, Some(1000), Some(1000)),
        (
            "/data/misc_de/0/apexdata/com.android.permission",
            0o700,
            Some(1000),
            Some(1000),
        ),
        ("/data/misc/profman", 0o770, Some(1000), Some(2000)),
        ("/data/misc/profiles", 0o771, Some(1000), Some(1000)),
        ("/data/misc/profiles/cur", 0o771, Some(1000), Some(1000)),
        ("/data/misc/profiles/cur/0", 0o771, Some(1000), Some(1000)),
        ("/data/misc/profiles/ref", 0o771, Some(1000), Some(1000)),
        ("/data/misc/profiles/ref/0", 0o771, Some(1000), Some(1000)),
        ("/data/resource-cache", 0o771, Some(1000), Some(1000)),
        ("/data/system", 0o771, Some(1000), Some(1000)),
        ("/data/system_ce", 0o771, Some(1000), Some(1000)),
        ("/data/system_de", 0o550, Some(1000), Some(1000)),
        ("/data/system_de/0", 0o771, Some(1000), Some(1000)),
        ("/data/vendor_ce", 0o771, Some(1000), Some(1000)),
        ("/data/vendor_de", 0o771, Some(1000), Some(1000)),
        ("/data/system/environ", 0o700, Some(1000), Some(1000)),
        ("/data/system/users", 0o775, Some(1000), Some(1000)),
        ("/data/tombstones", 0o775, Some(1000), Some(1000)),
        ("/data/anr", 0o775, Some(1000), Some(1000)),
        ("/data/local", 0o751, None, None),
        ("/data/local/tmp", 0o771, Some(2000), Some(2000)),
        ("/data/user", 0o755, None, None),
        ("/data/user/0", 0o771, Some(1000), Some(1000)),
        ("/data/user_de", 0o755, None, None),
        ("/data/user_de/0", 0o771, Some(1000), Some(1000)),
        ("/data/data", 0o771, Some(1000), Some(1000)),
        ("/data/app", 0o771, Some(1000), Some(1000)),
        ("/data/apex", 0o755, None, None),
        ("/data/apex/active", 0o755, None, None),
        ("/data/apex/backup", 0o700, None, None),
        ("/data/apex/decompressed", 0o755, None, None),
        ("/data/apex/images", 0o755, None, None),
        ("/data/apex/ota_reserved", 0o700, None, None),
        ("/mnt/user", 0o755, None, None),
        ("/mnt/user/0", 0o710, Some(2000), Some(9997)),
        ("/mnt/user_de", 0o755, None, None),
        ("/mnt/user_de/0", 0o710, Some(2000), Some(9997)),
        ("/mnt/pass_through", 0o755, None, None),
        ("/mnt/pass_through/0", 0o710, Some(0), Some(1016)),
        // Storage view mount points normally created by init.rc before vold
        // mounts the emulated volume. vold's first fs_prepare_dir requires the
        // parent view directory to exist.
        ("/mnt/runtime", 0o700, None, None),
        ("/mnt/runtime/default", 0o755, None, None),
        ("/mnt/runtime/default/self", 0o755, None, None),
        ("/mnt/runtime/read", 0o755, None, None),
        ("/mnt/runtime/read/self", 0o755, None, None),
        ("/mnt/runtime/write", 0o755, None, None),
        ("/mnt/runtime/write/self", 0o755, None, None),
        ("/mnt/runtime/full", 0o755, None, None),
        ("/mnt/runtime/full/self", 0o755, None, None),
        ("/mnt/installer", 0o755, None, None),
        ("/mnt/installer/0", 0o755, None, None),
        ("/mnt/androidwritable", 0o755, None, None),
        ("/mnt/androidwritable/0", 0o710, Some(0), Some(1016)),
        ("/mnt/expand", 0o755, None, None),
        ("/metadata", 0o755, None, None),
        ("/metadata/aconfig", 0o775, Some(0), Some(1000)),
        ("/metadata/aconfig/flags", 0o770, Some(0), Some(1000)),
        ("/metadata/aconfig/maps", 0o775, Some(0), Some(1000)),
        ("/metadata/aconfig/boot", 0o775, Some(0), Some(1000)),
    ] {
        fs::create_dir_all(path).map_err(|e| format!("create {path}: {e}"))?;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|e| format!("chmod {path}: {e}"))?;
        if let (Some(u), Some(g)) = (uid, gid) {
            let c = cpath(Path::new(path))?;
            if unsafe { libc::chown(c.as_ptr(), u, g) } != 0 {
                return Err(format!("chown {path}: {}", std::io::Error::last_os_error()));
            }
        }
    }
    for (link, target) in [
        ("/mnt/user/0/primary", "/storage/emulated/0"),
        ("/mnt/user/0/self/primary", "/storage/emulated/0"),
        ("/mnt/sdcard", "/storage/self/primary"),
    ] {
        let p = Path::new(link);
        if !p.exists() && !p.is_symlink() {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
            }
            std::os::unix::fs::symlink(target, p)
                .map_err(|e| format!("symlink {link} -> {target}: {e}"))?;
        }
    }
    // File-backed persistent data block used by GSI-style sessions where
    // ro.frp.pst points at a regular file instead of a dedicated partition.
    let pdb = "/data/gsi_persistent_data";
    if !Path::new(pdb).exists() {
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(pdb)
            .map_err(|e| format!("create {pdb}: {e}"))?;
    }
    fs::set_permissions(pdb, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("chmod {pdb}: {e}"))?;
    let c = cpath(Path::new(pdb))?;
    if unsafe { libc::chown(c.as_ptr(), 1000, 1000) } != 0 {
        return Err(format!("chown {pdb}: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

fn spawn_task(
    task: &TaskSpec,
    tasks: &mut HashMap<String, TaskEntry>,
    spec: &SandboxSpec,
    base: &BTreeMap<String, String>,
    ctrl_fd: RawFd,
) -> Result<(), String> {
    if task.id.is_empty()
        || task
            .id
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-'))
    {
        return Err(format!("invalid task id: {}", task.id));
    }
    if tasks.get(&task.id).map(|t| t.running).unwrap_or(false) {
        return Err(format!("task {} is already running", task.id));
    }
    if !task.program.starts_with('/') || task.program.contains('\0') {
        return Err(format!(
            "task {} program must be a guest absolute path",
            task.id
        ));
    }
    let uid = task.uid;
    let gid = task.gid;
    match task.profile {
        TaskProfile::App => {
            let u = uid.ok_or_else(|| format!("app task {} requires uid", task.id))?;
            let g = gid.ok_or_else(|| format!("app task {} requires gid", task.id))?;
            if u == 0 || g == 0 {
                return Err(format!("app task {} must not run as uid/gid 0", task.id));
            }
            if !task.property_permissions.is_empty() {
                return Err(format!(
                    "app task {} must not declare property permissions",
                    task.id
                ));
            }
            if !task.capabilities.is_empty() {
                return Err(format!(
                    "app task {} must not declare capabilities",
                    task.id
                ));
            }
            if !uid_in_map(&spec.uid_map, u) || !uid_in_map(&spec.gid_map, g) {
                return Err(format!(
                    "app task {} uid/gid {}:{} not in session id maps",
                    task.id, u, g
                ));
            }
            prepare_app_data(u, g)?;
        }
        TaskProfile::System => {
            if uid.is_some() != gid.is_some() {
                return Err(format!(
                    "system task {} must specify both uid and gid or neither",
                    task.id
                ));
            }
            for pattern in &task.property_permissions {
                if !crate::property::is_valid_permission_pattern(pattern) {
                    return Err(format!(
                        "system task {} has invalid property permission {pattern:?}",
                        task.id
                    ));
                }
            }
            if let (Some(u), Some(g)) = (uid, gid) {
                if !uid_in_map(&spec.uid_map, u) || !uid_in_map(&spec.gid_map, g) {
                    return Err(format!(
                        "system task {} uid/gid {}:{} not in session id maps",
                        task.id, u, g
                    ));
                }
            }
        }
    }

    let mut capability_bits = Vec::with_capacity(task.capabilities.len());
    for name in &task.capabilities {
        let cap = crate::parse_capability(name)
            .ok_or_else(|| format!("task {} has invalid capability {name:?}", task.id))?;
        capability_bits.push(cap);
    }
    capability_bits.sort_unstable();
    capability_bits.dedup();

    let c_prog = CString::new(task.program.as_str()).map_err(|_| "program contains NUL")?;
    let mut argv_c: Vec<CString> = Vec::with_capacity(task.args.len() + 1);
    argv_c.push(c_prog.clone());
    for a in &task.args {
        argv_c.push(CString::new(a.as_str()).map_err(|_| "argument contains NUL")?);
    }
    let mut argv_ptrs: Vec<*const libc::c_char> = argv_c.iter().map(|s| s.as_ptr()).collect();
    argv_ptrs.push(std::ptr::null());

    let mut env = base.clone();
    for (k, v) in &spec.env {
        env.insert(k.clone(), v.clone());
    }
    for (k, v) in &task.env {
        env.insert(k.clone(), v.clone());
    }
    let mut socket_fds: Vec<RawFd> = Vec::new();
    for sock in &task.sockets {
        match create_service_socket(sock) {
            Ok(fd) => {
                socket_fds.push(fd);
                env.insert(format!("ANDROID_SOCKET_{}", sock.name), fd.to_string());
            }
            Err(e) => {
                for fd in socket_fds.drain(..) {
                    unsafe { libc::close(fd) };
                }
                return Err(e);
            }
        }
    }
    let mut env_c: Vec<CString> = Vec::with_capacity(env.len());
    for (k, v) in &env {
        env_c.push(CString::new(format!("{k}={v}")).map_err(|_| "environment contains NUL")?);
    }
    let mut env_ptrs: Vec<*const libc::c_char> = env_c.iter().map(|s| s.as_ptr()).collect();
    env_ptrs.push(std::ptr::null());

    let profile = task.profile;
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        for fd in socket_fds.drain(..) {
            unsafe { libc::close(fd) };
        }
        return Err(format!(
            "fork task {}: {}",
            task.id,
            std::io::Error::last_os_error()
        ));
    }
    if pid == 0 {
        set_pdeathsig();
        let fail_child = |msg: &str| -> ! {
            eprintln!("droidlayer-sandbox: task {}: {msg}", task.id);
            unsafe { libc::_exit(125) };
        };
        if let Err(e) = apply_nice_compat() {
            fail_child(&format!("nice compatibility: {e}"));
        }
        if profile == TaskProfile::App {
            if unsafe { libc::unshare(CLONE_NEWNS) } != 0 {
                fail_child("unshare(CLONE_NEWNS) failed");
            }
            let tmp = Path::new("/tmp");
            if let Err(e) = do_mount(
                Some(Path::new("tmpfs")),
                tmp,
                Some("tmpfs"),
                libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                Some("mode=1777"),
            ) {
                fail_child(&format!("private /tmp mount failed: {e}"));
            }
            for sock in &spec.graphics_sockets {
                let Some(name) = Path::new(&sock.guest_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                else {
                    continue;
                };
                let src = format!("/run/droidlayer-gfx/{name}");
                let dst = format!("/tmp/{name}");
                if !Path::new(&src).exists() {
                    continue;
                }
                if let Ok(cfile) = CString::new(dst.as_str()) {
                    let fd = unsafe {
                        libc::open(
                            cfile.as_ptr(),
                            libc::O_CREAT | libc::O_WRONLY | libc::O_CLOEXEC,
                            0o666,
                        )
                    };
                    if fd >= 0 {
                        unsafe { libc::close(fd) };
                    }
                }
                if let Err(e) = do_mount(
                    Some(Path::new(&src)),
                    Path::new(&dst),
                    None,
                    libc::MS_BIND,
                    None,
                ) {
                    fail_child(&format!("graphics socket bind {name} failed: {e}"));
                }
                if let Ok(cfile) = CString::new(dst.as_str()) {
                    unsafe { libc::chmod(cfile.as_ptr(), 0o666) };
                }
            }
            if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
                fail_child("PR_SET_NO_NEW_PRIVS failed");
            }
            let u = uid.unwrap();
            let g = gid.unwrap();
            if let Err(e) = apply_landlock_app(spec, u) {
                fail_child(&format!("landlock failed: {e}"));
            }
            if let Err(e) = drop_credentials(u, g, &[]) {
                fail_child(&format!("drop credentials failed: {e}"));
            }
            if let Err(e) = apply_seccomp_app() {
                fail_child(&format!("seccomp failed: {e}"));
            }
        } else if let (Some(u), Some(g)) = (uid, gid) {
            if let Err(e) = drop_credentials(u, g, &capability_bits) {
                fail_child(&format!("drop credentials failed: {e}"));
            }
        }
        // Match init's service stdio and descriptor hygiene: stdin is
        // /dev/null, optional null stdio detaches stdout/stderr, only the
        // declared service sockets survive past 2, and those sockets are
        // inherited without CLOEXEC.
        if let Ok(devnull) = CString::new("/dev/null") {
            let fd = unsafe { libc::open(devnull.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
            if fd >= 0 {
                unsafe {
                    libc::dup2(fd, 0);
                    if task.stdio == crate::StdioMode::Null {
                        libc::dup2(fd, 1);
                        libc::dup2(fd, 2);
                    }
                    if fd != 0 {
                        libc::close(fd);
                    }
                }
            }
        }
        let mut keep_fds = socket_fds.clone();
        keep_fds.sort_unstable();
        keep_fds.dedup();
        let mut next_to_close = 3i32;
        for &keep in &keep_fds {
            if keep > next_to_close {
                let rc = unsafe {
                    libc::syscall(
                        libc::SYS_close_range,
                        next_to_close as libc::c_uint,
                        (keep - 1) as libc::c_uint,
                        0 as libc::c_uint,
                    )
                };
                if rc != 0 {
                    for fd in next_to_close..keep {
                        unsafe { libc::close(fd) };
                    }
                }
            }
            next_to_close = keep + 1;
        }
        if unsafe {
            libc::syscall(
                libc::SYS_close_range,
                next_to_close as libc::c_uint,
                u32::MAX as libc::c_uint,
                0 as libc::c_uint,
            )
        } != 0
        {
            for fd in next_to_close..4096 {
                unsafe { libc::close(fd) };
            }
        }
        for &fd in &socket_fds {
            unsafe { libc::fcntl(fd, libc::F_SETFD, 0) };
        }
        unsafe {
            libc::execve(c_prog.as_ptr(), argv_ptrs.as_ptr(), env_ptrs.as_ptr());
        }
        let err = std::io::Error::last_os_error();
        eprintln!("droidlayer-sandbox: task {} exec failed: {err}", task.id);
        unsafe { libc::_exit(127) };
    }
    for fd in socket_fds.drain(..) {
        unsafe { libc::close(fd) };
    }
    tasks.insert(
        task.id.clone(),
        TaskEntry {
            spec: task.clone(),
            pid: Some(pid),
            running: true,
        },
    );
    send_event(
        ctrl_fd,
        &SessionEvent::Spawned {
            id: task.id.clone(),
            pid,
        },
    )?;
    Ok(())
}

fn wait_status_parts(status: i32) -> (Option<i32>, Option<i32>) {
    if libc::WIFEXITED(status) {
        (Some(libc::WEXITSTATUS(status)), None)
    } else if libc::WIFSIGNALED(status) {
        (None, Some(libc::WTERMSIG(status)))
    } else {
        (None, None)
    }
}

/// Execute an authorized init control property against session-managed tasks.
/// Mirrors init's minimal ctl.start/ctl.stop semantics for services declared in
/// this session (e.g. idmap2d started on demand by OverlayManagerService).
fn handle_control_request(
    control: &str,
    service: &str,
    tasks: &mut HashMap<String, TaskEntry>,
    spec: &SandboxSpec,
    base: &BTreeMap<String, String>,
    control_fd: RawFd,
) {
    let interface_control = matches!(
        control,
        "ctl.interface_start" | "ctl.interface_stop" | "ctl.interface_restart"
    );
    let target = if interface_control {
        if service.is_empty()
            || service.len() > 128
            || service.chars().any(|c| {
                !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@'))
            })
        {
            eprintln!("[droidlayer-sandbox] {control}: invalid interface name {service:?}");
            return;
        }
        match tasks
            .values()
            .find(|entry| entry.spec.interfaces.iter().any(|i| i == service))
        {
            Some(entry) => entry.spec.id.clone(),
            None => {
                eprintln!("[droidlayer-sandbox] {control}: unknown interface {service}");
                return;
            }
        }
    } else {
        if service.is_empty()
            || service
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-'))
        {
            eprintln!("[droidlayer-sandbox] {control}: invalid service name {service:?}");
            return;
        }
        if !tasks.contains_key(service) {
            eprintln!("[droidlayer-sandbox] {control}: unknown service {service}");
            return;
        }
        service.to_string()
    };
    if matches!(control, "ctl.stop" | "ctl.interface_stop") {
        if let Some(entry) = tasks.get(&target) {
            if entry.running {
                if let Some(pid) = entry.pid {
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                    eprintln!("[droidlayer-sandbox] {control}: stopping service {target}");
                }
            }
        }
        return;
    }
    let restart = matches!(control, "ctl.restart" | "ctl.interface_restart");
    let running = tasks.get(&target).map(|e| e.running).unwrap_or(false);
    if restart {
        if running {
            if let Some(pid) = tasks.get(&target).and_then(|e| e.pid) {
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
            return;
        }
    } else if running {
        return;
    }
    let Some(task) = tasks.get(&target).map(|e| e.spec.clone()) else {
        return;
    };
    match spawn_task(&task, tasks, spec, base, control_fd) {
        Ok(()) => eprintln!("[droidlayer-sandbox] {control}: started service {target}"),
        Err(e) => eprintln!("[droidlayer-sandbox] {control} {target}: {e}"),
    }
}

fn setup_storage_views() -> Result<(), String> {
    // Mirror Android init's mount namespace setup for scoped storage. init
    // bind-mounts /mnt/user onto /mnt/installer and /mnt/androidwritable as
    // slave views, then exposes the per-user view at /storage in the root
    // namespace. Without these mounts, Zygote's MOUNT_EXTERNAL_INSTALLER view
    // (used by apps holding INSTALL_PACKAGES, including Play Store) bind-mounts
    // an empty /mnt/installer/<user> onto /storage, hiding external storage from
    // the process and making Environment.getExternalStorageState() report
    // MEDIA_UNKNOWN.
    for target in ["/mnt/installer", "/mnt/androidwritable"] {
        let dst = Path::new(target);
        do_mount(
            Some(Path::new("/mnt/user")),
            dst,
            None,
            libc::MS_BIND | libc::MS_REC,
            None,
        )?;
        do_mount(None, dst, None, libc::MS_SLAVE, None)?;
        do_mount(None, dst, None, libc::MS_SHARED, None)?;
    }
    do_mount(
        Some(Path::new("/mnt/user/0")),
        Path::new("/storage"),
        None,
        libc::MS_BIND | libc::MS_REC,
        None,
    )?;
    do_mount(
        None,
        Path::new("/storage"),
        None,
        libc::MS_SLAVE | libc::MS_REC,
        None,
    )?;
    Ok(())
}

fn run_supervisor(spec: SandboxSpec, control_fd: RawFd) -> Result<(), String> {
    if control_fd < 0 {
        return Err("invalid control fd".into());
    }
    let flags = unsafe { libc::fcntl(control_fd, libc::F_GETFD) };
    if flags >= 0 {
        unsafe { libc::fcntl(control_fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
    }
    install_stop_handlers();
    let abi = query_landlock_abi();
    provision_boot_data()?;
    setup_storage_views()?;
    if let Some(home) = &spec.shared_home {
        crate::fuse::mount_host_home(home, "/data/media")?;
    }
    let mut property = PropertyService::start(&spec.boot_properties)?;
    send_event(
        control_fd,
        &SessionEvent::Ready {
            landlock_abi: abi,
            uid_map: spec.uid_map.clone(),
            gid_map: spec.gid_map.clone(),
        },
    )?;
    let base = base_env();
    let mut tasks: HashMap<String, TaskEntry> = HashMap::new();
    let mut read_buf: Vec<u8> = Vec::new();
    let mut shutting = false;
    let mut shutdown_deadline: Option<Instant> = None;
    let mut killed = false;

    loop {
        if !shutting && STOP_SIGNAL.load(Ordering::Relaxed) {
            shutting = true;
            shutdown_deadline = Some(Instant::now() + Duration::from_millis(2000));
            for t in tasks.values() {
                if let Some(pid) = t.pid {
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                }
            }
        }
        // Reap exited children.
        loop {
            let mut status = 0i32;
            let r = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
            if r > 0 {
                let (code, signal) = wait_status_parts(status);
                let mut exited_id: Option<String> = None;
                for (id, t) in tasks.iter_mut() {
                    if t.running && t.pid == Some(r) {
                        t.running = false;
                        t.pid = None;
                        exited_id = Some(id.clone());
                        break;
                    }
                }
                if let Some(id) = exited_id {
                    send_event(control_fd, &SessionEvent::Exited { id, code, signal })?;
                }
            } else if r == 0 {
                break;
            } else {
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                if e.raw_os_error() == Some(libc::ECHILD) {
                    break;
                }
                return Err(format!("waitpid: {e}"));
            }
        }
        // Drive shutdown.
        if shutting {
            let running: Vec<i32> = tasks
                .values()
                .filter(|t| t.running)
                .filter_map(|t| t.pid)
                .collect();
            if running.is_empty() {
                send_event(control_fd, &SessionEvent::ShutdownComplete)?;
                return Ok(());
            }
            if let Some(dl) = shutdown_deadline {
                if Instant::now() >= dl && !killed {
                    killed = true;
                    for pid in running {
                        unsafe { libc::kill(pid, libc::SIGKILL) };
                    }
                }
            }
        }
        // Poll control socket and property listener briefly so exits and
        // property requests are handled promptly.
        let mut pfds = [
            libc::pollfd {
                fd: control_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: property.as_ref().map(|p| p.listener_fd()).unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let nfds = if property.is_some() { 2 } else { 1 };
        let timeout = if shutting { 25 } else { 100 };
        let pr = unsafe { libc::poll(pfds.as_mut_ptr(), nfds, timeout) };
        if pr > 0
            && property.is_some()
            && (pfds[1].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP)) != 0
        {
            if let Some(svc) = property.as_mut() {
                svc.accept_pending(|pid| resolve_peer_task(pid, &tasks));
            }
            let control_requests = property
                .as_mut()
                .map(|svc| svc.take_control_requests())
                .unwrap_or_default();
            for (control, service) in control_requests {
                handle_control_request(&control, &service, &mut tasks, &spec, &base, control_fd);
            }
        }
        if pr > 0 && (pfds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
            let alive = match recv_available(control_fd, &mut read_buf) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            if !alive {
                if !shutting {
                    shutting = true;
                    shutdown_deadline = Some(Instant::now() + Duration::from_millis(1000));
                    for t in tasks.values() {
                        if let Some(pid) = t.pid {
                            unsafe { libc::kill(pid, libc::SIGTERM) };
                        }
                    }
                }
            }
            loop {
                let Some(pos) = read_buf.iter().position(|&b| b == b'\n') else {
                    break;
                };
                let line: Vec<u8> = read_buf.drain(..=pos).collect();
                let line = &line[..line.len() - 1];
                if line.is_empty() {
                    continue;
                }
                let cmd: SessionCommand = match serde_json::from_slice(line) {
                    Ok(c) => c,
                    Err(e) => {
                        send_event(
                            control_fd,
                            &SessionEvent::Error {
                                message: format!("bad command: {e}"),
                            },
                        )?;
                        continue;
                    }
                };
                match cmd {
                    SessionCommand::Ping => send_event(control_fd, &SessionEvent::Pong)?,
                    SessionCommand::Status => {
                        let list = tasks
                            .values()
                            .map(|t| TaskRuntimeStatus {
                                id: t.spec.id.clone(),
                                running: t.running,
                                pid: t.pid,
                            })
                            .collect();
                        send_event(control_fd, &SessionEvent::Status { tasks: list })?;
                    }
                    SessionCommand::Spawn { task } => {
                        if shutting {
                            send_event(
                                control_fd,
                                &SessionEvent::Error {
                                    message: "session is shutting down".into(),
                                },
                            )?;
                        } else if let Err(e) =
                            spawn_task(&task, &mut tasks, &spec, &base, control_fd)
                        {
                            send_event(control_fd, &SessionEvent::Error { message: e })?;
                        }
                    }
                    SessionCommand::Kill { id } => {
                        if let Some(t) = tasks.get_mut(&id) {
                            if t.running {
                                if let Some(pid) = t.pid {
                                    unsafe { libc::kill(pid, libc::SIGTERM) };
                                }
                            } else {
                                send_event(
                                    control_fd,
                                    &SessionEvent::Error {
                                        message: format!("task {id} is not running"),
                                    },
                                )?;
                            }
                        } else {
                            send_event(
                                control_fd,
                                &SessionEvent::Error {
                                    message: format!("unknown task {id}"),
                                },
                            )?;
                        }
                    }
                    SessionCommand::Shutdown { grace_ms } => {
                        if !shutting {
                            shutting = true;
                            killed = false;
                            shutdown_deadline =
                                Some(Instant::now() + Duration::from_millis(grace_ms.max(50)));
                            for t in tasks.values() {
                                if let Some(pid) = t.pid {
                                    unsafe { libc::kill(pid, libc::SIGTERM) };
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// Silence unused-import warnings for traits kept for future protocol work.
#[allow(dead_code)]
fn _assert_io(_: &dyn Read, _: &dyn Write, _: &CStr) {}
