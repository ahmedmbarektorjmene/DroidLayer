//! andlink-nsrun: project-owned unprivileged namespace runner for Phase 1 spikes.
//! Ubuntu-style quick harness was used only during exploration; this binary is the
//! reproducible experiment runner. It creates a session user namespace (with subuid
//! and subgid mappings via newuidmap/newgidmap when more than one UID is needed),
//! a private mount namespace, a private rootfs view built from bind mounts, an
//! optional binderfs, a private PID namespace with procfs, and optional per-app
//! Landlock + seccomp confinement before exec.

use std::ffi::{CString, OsString};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const CLONE_NEWUSER: libc::c_int = 0x10000000;
const CLONE_NEWNS: libc::c_int = 0x00020000;
const CLONE_NEWPID: libc::c_int = 0x20000000;

#[derive(Clone, Debug)]
struct Opts {
    rootfs: PathBuf,
    system: Option<PathBuf>,
    system_ext: Option<PathBuf>,
    product: Option<PathBuf>,
    vendor: Option<PathBuf>,
    apex: Option<PathBuf>,
    linkerconfig: Option<PathBuf>,
    andlink: Option<PathBuf>,
    property_info: Option<PathBuf>,
    data: Option<PathBuf>,
    tmpfs_data: bool,
    binderfs: bool,
    host_proc: bool,
    host_sysfs: bool,
    extra_binds: Vec<(PathBuf, PathBuf)>,
    env: Vec<(String, String)>,
    uid_map: Vec<(u32, u32, u32)>,
    gid_map: Vec<(u32, u32, u32)>,
    run_uid: Option<u32>,
    run_gid: Option<u32>,
    landlock_app_data_uid: Option<u32>,
    seccomp_app: bool,
    keep_host_fds: bool,
    init_sockets: Vec<String>,
    program: OsString,
    args: Vec<OsString>,
}

fn usage() -> ! {
    eprintln!("usage: andlink-nsrun --rootfs DIR [options] -- PROGRAM [ARGS...]");
    eprintln!("  --system DIR --system-ext DIR --product DIR --vendor DIR --apex DIR");
    eprintln!("  --linkerconfig DIR --andlink DIR --data DIR --tmpfs-data");
    eprintln!("  --property-info FILE   seed /dev/__properties__/property_info");
    eprintln!("  --binderfs             mount binderfs at /dev/binderfs and bind /dev/binder*");
    eprintln!("  --host-proc            bind host /proc read-only (unsafe; diagnostic only)");
    eprintln!("  --host-sysfs           bind host /sys read-only (diagnostic only)");
    eprintln!("  --bind SRC:DST         extra bind mount (DST absolute inside guest)");
    eprintln!("  --env KEY=VALUE        add guest environment variable");
    eprintln!("  --map I:O:N[,I:O:N]    user namespace UID map (default 0:$UID:1)");
    eprintln!("  --gid-map I:O:N[,...]  user namespace GID map (default follows --map)");
    eprintln!("  --uid N --gid N        drop to namespace UID/GID before exec");
    eprintln!("  --landlock-app UID     apply app Landlock policy (data owned by UID)");
    eprintln!("  --seccomp-app          apply app seccomp denylist");
    eprintln!("  --init-socket NAME     create /dev/socket/NAME listener, export ANDROID_SOCKET_NAME");
    std::process::exit(2);
}

fn parse_map(s: &str, what: &str) -> Result<Vec<(u32, u32, u32)>, String> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let f: Vec<&str> = part.split(':').collect();
        if f.len() != 3 {
            return Err(format!("bad {what} spec: {part}"));
        }
        let a = f[0].parse::<u32>().map_err(|e| e.to_string())?;
        let b = f[1].parse::<u32>().map_err(|e| e.to_string())?;
        let c = f[2].parse::<u32>().map_err(|e| e.to_string())?;
        if c == 0 || a.checked_add(c).is_none() || b.checked_add(c).is_none() {
            return Err(format!("invalid {what} range: {part}"));
        }
        out.push((a, b, c));
    }
    Ok(out)
}

fn parse_args() -> Result<Opts, String> {
    let mut a: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut opts = Opts {
        rootfs: PathBuf::new(),
        system: None,
        system_ext: None,
        product: None,
        vendor: None,
        apex: None,
        linkerconfig: None,
        andlink: None,
        property_info: None,
        data: None,
        tmpfs_data: false,
        binderfs: false,
        host_proc: false,
        host_sysfs: false,
        extra_binds: Vec::new(),
        env: Vec::new(),
        uid_map: Vec::new(),
        gid_map: Vec::new(),
        run_uid: None,
        run_gid: None,
        landlock_app_data_uid: None,
        seccomp_app: false,
        keep_host_fds: false,
        init_sockets: Vec::new(),
        program: OsString::new(),
        args: Vec::new(),
    };
    let host_uid = unsafe { libc::getuid() };
    let host_gid = unsafe { libc::getgid() };
    let mut uid_map_s = format!("0:{}:1", host_uid);
    let mut gid_map_s = format!("0:{}:1", host_gid);
    let mut i = 0usize;
    while i < a.len() {
        let s = a[i].to_string_lossy().into_owned();
        if s == "--" {
            i += 1;
            break;
        }
        let mut need = |name: &str| -> Result<String, String> {
            i += 1;
            if i >= a.len() {
                Err(format!("missing argument for {name}"))
            } else {
                Ok(a[i].to_string_lossy().into_owned())
            }
        };
        match s.as_str() {
            "--rootfs" => opts.rootfs = PathBuf::from(need("--rootfs")?),
            "--system" => opts.system = Some(PathBuf::from(need("--system")?)),
            "--system-ext" => opts.system_ext = Some(PathBuf::from(need("--system-ext")?)),
            "--product" => opts.product = Some(PathBuf::from(need("--product")?)),
            "--vendor" => opts.vendor = Some(PathBuf::from(need("--vendor")?)),
            "--apex" => opts.apex = Some(PathBuf::from(need("--apex")?)),
            "--linkerconfig" => opts.linkerconfig = Some(PathBuf::from(need("--linkerconfig")?)),
            "--andlink" => opts.andlink = Some(PathBuf::from(need("--andlink")?)),
            "--property-info" => opts.property_info = Some(PathBuf::from(need("--property-info")?)),
            "--data" => opts.data = Some(PathBuf::from(need("--data")?)),
            "--tmpfs-data" => opts.tmpfs_data = true,
            "--binderfs" => opts.binderfs = true,
            "--host-proc" => opts.host_proc = true,
            "--host-sysfs" => opts.host_sysfs = true,
            "--bind" => {
                let v = need("--bind")?;
                let (src, dst) = v.split_once(':').ok_or("--bind needs SRC:DST")?;
                opts.extra_binds.push((PathBuf::from(src), PathBuf::from(dst)));
            }
            "--env" => {
                let v = need("--env")?;
                let (k, val) = v.split_once('=').ok_or("--env needs KEY=VALUE")?;
                opts.env.push((k.to_string(), val.to_string()));
            }
            "--map" => uid_map_s = need("--map")?,
            "--gid-map" => gid_map_s = need("--gid-map")?,
            "--uid" => {
                opts.run_uid = Some(need("--uid")?.parse().map_err(|_| "bad --uid")?)
            }
            "--gid" => {
                opts.run_gid = Some(need("--gid")?.parse().map_err(|_| "bad --gid")?)
            }
            "--landlock-app" => {
                opts.landlock_app_data_uid =
                    Some(need("--landlock-app")?.parse().map_err(|_| "bad uid")?)
            }
            "--seccomp-app" => opts.seccomp_app = true,
            "--init-socket" => opts.init_sockets.push(need("--init-socket")?),
            "--keep-host-fds" => opts.keep_host_fds = true,
            "-h" | "--help" => usage(),
            _ => return Err(format!("unknown option: {s}")),
        }
        i += 1;
    }
    if i >= a.len() {
        return Err("missing program after --".to_string());
    }
    opts.program = a[i].clone();
    opts.args = a[i + 1..].to_vec();
    if opts.rootfs.as_os_str().is_empty() {
        return Err("--rootfs is required".to_string());
    }
    opts.uid_map = parse_map(&uid_map_s, "uid map")?;
    opts.gid_map = parse_map(&gid_map_s, "gid map")?;
    // Canonicalize host sources while we are still in the host mount namespace.
    let abs = |p: &Path| -> Result<PathBuf, String> {
        fs::canonicalize(p).map_err(|e| format!("cannot resolve {}: {e}", p.display()))
    };
    opts.rootfs = abs(&opts.rootfs)?;
    for p in [
        &mut opts.system,
        &mut opts.system_ext,
        &mut opts.product,
        &mut opts.vendor,
        &mut opts.apex,
        &mut opts.linkerconfig,
        &mut opts.andlink,
        &mut opts.property_info,
        &mut opts.data,
    ] {
        if let Some(v) = p.as_ref() {
            *p = Some(abs(v)?);
        }
    }
    for b in &mut opts.extra_binds {
        b.0 = abs(&b.0)?;
    }
    Ok(opts)
}

#[derive(Clone)]
struct PropsStage {
    dir: PathBuf,
}

impl PropsStage {
    fn create(src: Option<&Path>) -> Result<Option<PropsStage>, String> {
        let Some(src) = src else { return Ok(None) };
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("andlink-props-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| format!("props stage mkdir: {e}"))?;
        // 0755 directory and 0644 file, owned by invoking host uid -> appears uid 0 in userns.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("props stage chmod: {e}"))?;
        let dst = dir.join("property_info");
        fs::copy(src, &dst).map_err(|e| format!("props stage copy: {e}"))?;
        fs::set_permissions(&dst, fs::Permissions::from_mode(0o644))
            .map_err(|e| format!("props file chmod: {e}"))?;
        Ok(Some(PropsStage { dir }))
    }
}

impl Drop for PropsStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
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
            cd.as_ref().map_or(std::ptr::null(), |c| c.as_ptr() as *const libc::c_void),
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
            fs::File::create(&t).map_err(|e| format!("create {}: {e}", t.display()))?;
        }
    } else {
        fs::create_dir_all(&t).map_err(|e| format!("mkdir {}: {e}", t.display()))?;
    }
    Ok(t)
}

fn bind_mount(rootfs: &Path, src: &Path, guest_abs: &str, ro: bool) -> Result<(), String> {
    let is_file = fs::metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?.is_file();
    let dst = ensure_target(rootfs, guest_abs, is_file)?;
    do_mount(Some(src), &dst, None, libc::MS_BIND | libc::MS_REC, None)?;
    if ro {
        do_mount(
            None,
            &dst,
            None,
            libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY,
            None,
        )?;
    }
    Ok(())
}

fn bind_device(rootfs: &Path, src: &str, guest_abs: &str, mode: u32) -> Result<(), String> {
    let dst = ensure_target(rootfs, guest_abs, true)?;
    do_mount(Some(Path::new(src)), &dst, None, libc::MS_BIND, None)?;
    let c = cpath(&dst)?;
    unsafe { libc::chmod(c.as_ptr(), mode) };
    Ok(())
}

fn setup_mounts(opts: &Opts, props: Option<&PropsStage>) -> Result<(), String> {
    let r = &opts.rootfs;
    for d in ["system", "system_ext", "product", "vendor", "apex", "linkerconfig", "data", "andlink", "dev", "proc", "tmp", "sys", "mnt", "storage", "sdcard", "etc", "root"] {
        let t = r.join(d);
        fs::create_dir_all(&t).map_err(|e| format!("mkdir {}: {e}", t.display()))?;
    }
    // Read-only Android runtime bundle.
    let ro_binds: Vec<(&Option<PathBuf>, &str)> = vec![
        (&opts.system, "/system"),
        (&opts.system_ext, "/system_ext"),
        (&opts.product, "/product"),
        (&opts.vendor, "/vendor"),
        (&opts.apex, "/apex"),
    ];
    for (src, dst) in ro_binds {
        if let Some(s) = src {
            bind_mount(r, s, dst, true)?;
        }
    }
    if let Some(s) = &opts.linkerconfig {
        bind_mount(r, s, "/linkerconfig", true)?;
    }
    if let Some(s) = &opts.andlink {
        bind_mount(r, s, "/andlink", true)?;
    }
    if opts.host_sysfs {
        let t = ensure_target(r, "/sys", false)?;
        do_mount(Some(Path::new("/sys")), &t, None, libc::MS_BIND | libc::MS_REC, None)?;
        do_mount(None, &t, None, libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY, None)?;
    }
    // /data
    if let Some(d) = &opts.data {
        fs::create_dir_all(d).map_err(|e| format!("create data dir: {e}"))?;
        bind_mount(r, d, "/data", false)?;
    } else {
        let t = ensure_target(r, "/data", false)?;
        do_mount(Some(Path::new("tmpfs")), &t, Some("tmpfs"), 0, Some("mode=0755"))?;
    }
    // /tmp
    let t = ensure_target(r, "/tmp", false)?;
    do_mount(Some(Path::new("tmpfs")), &t, Some("tmpfs"), 0, Some("mode=1777"))?;

    // /dev as a fresh tmpfs with only allowlisted devices.
    let dev = ensure_target(r, "/dev", false)?;
    do_mount(Some(Path::new("tmpfs")), &dev, Some("tmpfs"), 0, Some("mode=0755"))?;
    for (name, mode) in [
        ("/dev/null", 0o666),
        ("/dev/zero", 0o666),
        ("/dev/full", 0o666),
        ("/dev/random", 0o666),
        ("/dev/urandom", 0o666),
    ] {
        bind_device(r, name, name, mode)?;
    }
    if opts.binderfs {
        let bdir = ensure_target(r, "/dev/binderfs", false)?;
        do_mount(Some(Path::new("binder")), &bdir, Some("binder"), 0, None)
            .map_err(|e| format!("binderfs mount failed: {e}"))?;
        // Fresh binderfs mounts start with only binder-control; create the
        // standard AOSP binder devices through BINDER_CTL_ADD, exercising the
        // kernel Binder driver's allocation path rather than relying on a
        // pre-populated /dev.
        for name in ["binder", "hwbinder", "vndbinder"] {
            binderfs_add_device(&bdir, name, r)?;
        }
        for (src, dst, mode) in [
            ("/dev/binderfs/binder", "/dev/binder", 0o666),
            ("/dev/binderfs/hwbinder", "/dev/hwbinder", 0o666),
            ("/dev/binderfs/vndbinder", "/dev/vndbinder", 0o666),
        ] {
            let src_path = rootfs_target(r, src)?;
            if src_path.exists() {
                let c = cpath(&src_path)?;
                unsafe { libc::chmod(c.as_ptr(), mode) };
                let src_str = src_path.to_string_lossy().into_owned();
                bind_device(r, &src_str, dst, mode)?;
            } else {
                return Err(format!("binderfs device missing after BINDER_CTL_ADD: {src}"));
            }
        }
    }
    // Property area: a host-created staging dir whose files appear uid/gid 0 in the userns.
    let prop_dir = ensure_target(r, "/dev/__properties__", false)?;
    if let Some(st) = props {
        do_mount(Some(&st.dir), &prop_dir, None, libc::MS_BIND, None)?;
    } else {
        let _ = fs::set_permissions(&prop_dir, std::os::unix::fs::PermissionsExt::from_mode(0o755));
    }
    // Extra binds (diagnostic / test fixtures).
    for (src, dst) in &opts.extra_binds {
        let g = dst.to_string_lossy().into_owned();
        bind_mount(r, src, &g, false)?;
    }
    if opts.host_proc {
        let t = ensure_target(r, "/proc", false)?;
        do_mount(Some(Path::new("/proc")), &t, None, libc::MS_BIND | libc::MS_REC, None)?;
        do_mount(None, &t, None, libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY, None)?;
    }
    Ok(())
}

const BINDERFS_MAX_NAME: usize = 255;
const BINDER_CTL_ADD: libc::c_ulong = 0xc108_6201; // _IOWR('b', 1, struct binderfs_device)

#[repr(C)]
struct BinderfsDevice {
    name: [u8; BINDERFS_MAX_NAME + 1],
    major: u32,
    minor: u32,
}

fn binderfs_add_device(bdir: &Path, name: &str, rootfs: &Path) -> Result<(), String> {
    let node = bdir.join(name);
    // The same binderfs may already have a node (not on a fresh mount, but be tolerant).
    if node.exists() {
        return Ok(());
    }
    let ctl = bdir.join("binder-control");
    let c = cpath(&ctl)?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!("open {}: {}", ctl.display(), std::io::Error::last_os_error()));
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
    if rc != 0 {
        // EEXIST is fine if another process created it concurrently.
        if err.raw_os_error() != Some(libc::EEXIST) {
            return Err(format!("BINDER_CTL_ADD({name}) failed: {err}"));
        }
    }
    // Confirm the newly created node is visible in the guest view.
    let guest_node = rootfs.join("dev/binderfs").join(name);
    if !guest_node.exists() {
        return Err(format!("binderfs node {} not visible after ioctl", guest_node.display()));
    }
    Ok(())
}

fn pivot_into(rootfs: &Path) -> Result<(), String> {
    do_mount(Some(rootfs), rootfs, None, libc::MS_BIND | libc::MS_REC, None)?;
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
    unsafe { libc::chdir(slash.as_ptr()) };
    // NOTE: The old root is detached later in the guest PID 1, after mounting
    // procfs. On the tested kernel (7.3.8-cachyos), detaching the old root
    // immediately after pivot_root makes a subsequent procfs mount in the
    // session user namespace fail with EPERM, while keeping the old root
    // attached until after procfs is mounted works. Detaching before exec
    // still removes the host view from the guest.
    Ok(())
}

fn set_pdeathsig() {
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) };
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

fn map_is_single_self(m: &[(u32, u32, u32)], host: u32) -> bool {
    m.len() == 1 && m[0] == (0, host, 1)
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

fn apply_drop_and_landlock(opts: &Opts) -> Result<(), String> {
    // All paths in policies are guest paths after pivot_root and after /proc mount.
    let no_new_privs = || -> Result<(), String> {
        if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
            return Err(format!("PR_SET_NO_NEW_PRIVS: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    };
    if let Some(app_uid) = opts.landlock_app_data_uid {
        apply_landlock_app(app_uid, opts.tmpfs_data, opts.run_gid.unwrap_or(app_uid))?;
    }
    if opts.landlock_app_data_uid.is_some() || opts.seccomp_app {
        no_new_privs()?;
    }
    // Clear supplementary groups inherited from the host (succeeds when
    // setgroups is allowed; harmless EPERM when the kernel forced deny).
    unsafe {
        libc::setgroups(0, std::ptr::null());
    }
    if let Some(uid) = opts.run_uid {
        let gid = opts.run_gid.unwrap_or(uid);
        unsafe {
            if libc::setresgid(gid, gid, gid) != 0 {
                return Err(format!("setresgid({gid}): {}", std::io::Error::last_os_error()));
            }
            if libc::setresuid(uid, uid, uid) != 0 {
                return Err(format!("setresuid({uid}): {}", std::io::Error::last_os_error()));
            }
            // Drop all capabilities explicitly (setuid from 0 normally does this too).
            #[repr(C)]
            struct CapHeader { version: u32, pid: i32 }
            #[repr(C)]
            #[derive(Clone, Copy)]
            struct CapData { effective: u32, permitted: u32, inheritable: u32 }
            let hdr = CapHeader { version: 0x20080522, pid: 0 };
            let data = [CapData { effective: 0, permitted: 0, inheritable: 0 }; 2];
            libc::syscall(libc::SYS_capset, &hdr as *const _, data.as_ptr());
            libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        }
    }
    if opts.seccomp_app {
        apply_seccomp_app()?;
    }
    Ok(())
}

const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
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
struct LandlockRulesetAttr { handled_access_fs: u64 }

#[repr(C)]
struct LandlockPathBeneathAttr { allowed_access: u64, parent_fd: i32 }

fn ll_open_path(path: &Path, need_dir: bool) -> Result<i32, String> {
    let c = cpath(path)?;
    let flags = if need_dir { libc::O_PATH | libc::O_CLOEXEC } else { libc::O_PATH | libc::O_CLOEXEC };
    let fd = unsafe { libc::open(c.as_ptr(), flags) };
    if fd < 0 {
        return Err(format!("landlock open {}: {}", path.display(), std::io::Error::last_os_error()));
    }
    Ok(fd)
}

fn ll_add_rule(ruleset: i32, path: &Path, access: u64) -> Result<(), String> {
    let fd = ll_open_path(path, false)?;
    let attr = LandlockPathBeneathAttr { allowed_access: access, parent_fd: fd };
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
        return Err(format!("landlock add rule {} access={access:#x}: {err}", path.display()));
    }
    Ok(())
}

fn apply_landlock_app(app_uid: u32, private_tmpfs: bool, app_gid: u32) -> Result<(), String> {
    // Query ABI; we handle filesystem rights supported by ABI >= 6 (IOCTL_DEV).
    let abi = unsafe { libc::syscall(SYS_LANDLOCK_CREATE_RULESET, std::ptr::null::<u8>(), 0usize, LANDLOCK_CREATE_RULESET_VERSION) };
    if abi < 0 {
        return Err(format!("landlock unavailable: {}", std::io::Error::last_os_error()));
    }
    eprintln!("andlink-nsrun: Landlock ABI {} enabled for app uid {}", abi, app_uid);
    let mut handled = LL_EXECUTE | LL_WRITE_FILE | LL_READ_FILE | LL_READ_DIR
        | LL_REMOVE_DIR | LL_REMOVE_FILE | LL_MAKE_CHAR | LL_MAKE_DIR | LL_MAKE_REG
        | LL_MAKE_SOCK | LL_MAKE_FIFO | LL_MAKE_BLOCK | LL_MAKE_SYM | LL_REFER
        | LL_TRUNCATE;
    if abi >= 6 {
        handled |= LL_IOCTL_DEV;
    }
    let attr = LandlockRulesetAttr { handled_access_fs: handled };
    let ruleset = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            &attr as *const LandlockRulesetAttr,
            std::mem::size_of::<LandlockRulesetAttr>(),
            0,
        )
    };
    if ruleset < 0 {
        return Err(format!("landlock_create_ruleset: {}", std::io::Error::last_os_error()));
    }
    let ruleset = ruleset as i32;
    let ro_dir = LL_READ_FILE | LL_READ_DIR | LL_EXECUTE;
    for p in ["/system", "/system_ext", "/product", "/vendor", "/apex", "/linkerconfig", "/andlink"] {
        if Path::new(p).exists() {
            ll_add_rule(ruleset, Path::new(p), ro_dir)?;
        }
    }
    // Apps may read property shared memory, but not create or modify property area files.
    if Path::new("/dev/__properties__").exists() {
        ll_add_rule(ruleset, Path::new("/dev/__properties__"), LL_READ_FILE | LL_READ_DIR)?;
    }
    // Namespace-local procfs (private PID namespace): read-only for the app.
    if Path::new("/proc").exists() {
        ll_add_rule(ruleset, Path::new("/proc"), LL_READ_FILE | LL_READ_DIR)?;
    }
    // App-private data only. With --tmpfs-data the spike provides a fresh
    // tmpfs owned by the session user namespace so the runner can establish
    // real per-app uid ownership; without it the directory must already be
    // provisioned for the app uid (production uses persistent Android /data).
    let app_data = PathBuf::from(format!("/data/user/{app_uid}"));
    fs::create_dir_all(&app_data).map_err(|e| format!("create {}: {e}", app_data.display()))?;
    if private_tmpfs {
        let t = ensure_target(Path::new("/"), &format!("/data/user/{app_uid}"), false)?;
        do_mount(
            Some(Path::new("tmpfs")),
            &t,
            Some("tmpfs"),
            libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
            Some("mode=0700"),
        )?;
    }
    let c = cpath(&app_data)?;
    let rc_chown = unsafe { libc::chown(c.as_ptr(), app_uid, app_gid) };
    if rc_chown != 0 && !private_tmpfs {
        return Err(format!(
            "chown {} to {app_uid}:{app_gid}: {}",
            app_data.display(),
            std::io::Error::last_os_error()
        ));
    } else if rc_chown != 0 {
        return Err(format!(
            "chown tmpfs {} to {app_uid}:{app_gid}: {}",
            app_data.display(),
            std::io::Error::last_os_error()
        ));
    }
    let rw_dir = ro_dir | LL_WRITE_FILE | LL_REMOVE_DIR | LL_REMOVE_FILE
        | LL_MAKE_DIR | LL_MAKE_REG | LL_MAKE_SOCK | LL_MAKE_FIFO | LL_MAKE_SYM
        | LL_TRUNCATE | LL_REFER;
    ll_add_rule(ruleset, &app_data, rw_dir)?;
    // Fresh tmpfs /tmp is writable scratch for the app.
    if Path::new("/tmp").exists() {
        ll_add_rule(ruleset, Path::new("/tmp"), rw_dir)?;
    }
    // Required device nodes (Landlock >= 6 also gates ioctl on device files).
    let dev_file = LL_READ_FILE | LL_WRITE_FILE | LL_IOCTL_DEV;
    for p in ["/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom", "/dev/binder"] {
        if Path::new(p).exists() {
            ll_add_rule(ruleset, Path::new(p), dev_file)?;
        }
    }
    // Binderfs control/node directory access (existing open() paths).
    if Path::new("/dev/binderfs").exists() {
        ll_add_rule(ruleset, Path::new("/dev/binderfs"), LL_READ_FILE | LL_READ_DIR | LL_IOCTL_DEV)?;
    }
    let rc = unsafe { libc::syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset, 0) };
    let err = std::io::Error::last_os_error();
    unsafe { libc::close(ruleset) };
    if rc != 0 {
        return Err(format!("landlock_restrict_self: {err}"));
    }
    Ok(())
}

// Minimal seccomp-BPF denylist for app processes.
#[repr(C)]
#[derive(Clone, Copy)]
struct SockFilter { code: u16, jt: u8, jf: u8, k: u32 }
#[repr(C)]
struct SockFprog { len: u16, filter: *const SockFilter }

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JMP_JEQ_K: u16 = 0x15;
const BPF_RET_K: u16 = 0x06;
const SECCOMP_RET_ALLOW: u32 = 0x7fff0000;
const SECCOMP_RET_ERRNO_EPERM: u32 = 0x00050000 | 1;
const SECCOMP_RET_KILL_PROCESS: u32 = 0x80000000;

fn apply_seccomp_app() -> Result<(), String> {
    // Denylist of syscalls not needed by ordinary apps. Each entry: (arch-specific syscall number).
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
    // Load arch, reject non-x86_64 ABI with KILL (defense in depth).
    f.push(SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: 4 });
    f.push(SockFilter { code: BPF_JMP_JEQ_K, jt: 1, jf: 0, k: 0xc000003e });
    f.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_KILL_PROCESS });
    f.push(SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: 0 });
    for &nr in denied {
        f.push(SockFilter { code: BPF_JMP_JEQ_K, jt: 0, jf: 1, k: nr as u32 });
        f.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO_EPERM });
    }
    f.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW });
    let prog = SockFprog { len: f.len() as u16, filter: f.as_ptr() };
    let rc = unsafe {
        libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog as *const SockFprog, 0, 0)
    };
    if rc != 0 {
        return Err(format!("PR_SET_SECCOMP: {}", std::io::Error::last_os_error()));
    }
    eprintln!("andlink-nsrun: seccomp-BPF app denylist installed ({} syscalls)", denied.len());
    Ok(())
}

fn exec_guest(opts: &Opts) -> ! {
    let mut env: Vec<(String, String)> = vec![
        ("PATH".into(), "/system/bin:/system_ext/bin:/product/bin:/vendor/bin:/apex/com.android.runtime/bin:/apex/com.android.art/bin:/andlink".into()),
        ("ANDROID_ROOT".into(), "/system".into()),
        ("ANDROID_DATA".into(), "/data".into()),
        ("ANDROID_STORAGE".into(), "/storage".into()),
        ("EXTERNAL_STORAGE".into(), "/sdcard".into()),
        ("ANDROID_ART_ROOT".into(), "/apex/com.android.art".into()),
        ("ANDROID_I18N_ROOT".into(), "/apex/com.android.i18n".into()),
        ("ANDROID_TZDATA_ROOT".into(), "/apex/com.android.tzdata".into()),
        ("HOME".into(), "/data".into()),
        ("TMPDIR".into(), "/tmp".into()),
    ];
    for name in &opts.init_sockets {
        if name.contains('/') || name.is_empty() {
            eprintln!("andlink-nsrun: invalid init socket name {name}");
            std::process::exit(125);
        }
        let path = format!("/dev/socket/{name}");
        let _ = fs::create_dir_all("/dev/socket");
        let _ = fs::remove_file(&path);
        let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
        if fd < 0 {
            eprintln!("andlink-nsrun: socket({name}): {}", std::io::Error::last_os_error());
            std::process::exit(125);
        }
        let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        addr.sun_family = libc::AF_UNIX as u16;
        let bytes = path.as_bytes();
        if bytes.len() >= addr.sun_path.len() {
            eprintln!("andlink-nsrun: socket path too long: {path}");
            std::process::exit(125);
        }
        for (i, b) in bytes.iter().enumerate() {
            addr.sun_path[i] = *b as libc::c_char;
        }
        let rc = unsafe {
            libc::bind(
                fd,
                &addr as *const libc::sockaddr_un as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t,
            )
        };
        if rc != 0 {
            eprintln!("andlink-nsrun: bind {path}: {}", std::io::Error::last_os_error());
            std::process::exit(125);
        }
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o666));
        if unsafe { libc::listen(fd, 8) } != 0 {
            eprintln!("andlink-nsrun: listen {path}: {}", std::io::Error::last_os_error());
            std::process::exit(125);
        }
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags >= 0 {
            unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) };
        }
        env.push((format!("ANDROID_SOCKET_{name}"), fd.to_string()));
        eprintln!("andlink-nsrun: init socket /dev/socket/{name} fd={fd}");
    }
    env.extend(opts.env.iter().cloned());
    let err = Command::new(&opts.program)
        .args(&opts.args)
        .env_clear()
        .envs(env)
        .exec();
    eprintln!("andlink-nsrun: exec {:?} failed: {err}", opts.program);
    std::process::exit(127);
}

fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("andlink-nsrun: {e}");
            std::process::exit(2);
        }
    };
    let props = match PropsStage::create(opts.property_info.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("andlink-nsrun: {e}");
            std::process::exit(2);
        }
    };
    let host_uid = unsafe { libc::getuid() };
    let host_gid = unsafe { libc::getgid() };
    let single_uid = map_is_single_self(&opts.uid_map, host_uid);
    let single_gid = map_is_single_self(&opts.gid_map, host_gid);

    // Two pipes: child -> parent "userns ready", parent -> child "maps installed".
    let mut p2c = [0i32; 2];
    let mut c2p = [0i32; 2];
    if unsafe { libc::pipe(p2c.as_mut_ptr()) } != 0 || unsafe { libc::pipe(c2p.as_mut_ptr()) } != 0 {
        eprintln!("andlink-nsrun: pipe: {}", std::io::Error::last_os_error());
        std::process::exit(2);
    }
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        eprintln!("andlink-nsrun: fork: {}", std::io::Error::last_os_error());
        std::process::exit(2);
    }
    if pid == 0 {
        // Child A: creates session userns, waits for mappings, sets up mounts,
        // creates PID namespace, forks guest PID 1 (child B), waits for it.
        unsafe {
            libc::close(p2c[1]);
            libc::close(c2p[0]);
        }
        set_pdeathsig();
        let fail = |msg: String| -> ! {
            eprintln!("andlink-nsrun: {msg}");
            std::process::exit(125);
        };
        if unsafe { libc::unshare(CLONE_NEWUSER) } != 0 {
            fail(format!("unshare(CLONE_NEWUSER): {}", std::io::Error::last_os_error()));
        }
        let msg = b"R";
        let r = unsafe { libc::write(c2p[1], msg.as_ptr() as *const _, 1) };
        if r != 1 {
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
            fail(format!("unshare(CLONE_NEWNS): {}", std::io::Error::last_os_error()));
        }
        if let Err(e) = do_mount(None, Path::new("/"), None, libc::MS_REC | libc::MS_PRIVATE, None) {
            fail(format!("make mounts private: {e}"));
        }
        if let Err(e) = setup_mounts(&opts, props.as_ref()) {
            fail(e);
        }
        if let Err(e) = pivot_into(&opts.rootfs) {
            fail(e);
        }
        if unsafe { libc::unshare(CLONE_NEWPID) } != 0 {
            fail(format!("unshare(CLONE_NEWPID): {}", std::io::Error::last_os_error()));
        }
        let gpid = unsafe { libc::fork() };
        if gpid < 0 {
            fail(format!("fork guest: {}", std::io::Error::last_os_error()));
        }
        if gpid == 0 {
            // Child B = PID 1 in the private PID namespace. Mount procfs here.
            set_pdeathsig();
            let fail_b = |msg: String| -> ! {
                eprintln!("andlink-nsrun: {msg}");
                std::process::exit(125);
            };
            if !opts.host_proc {
                let proc_mnt = Path::new("/proc");
                if let Err(e) = do_mount(
                    Some(Path::new("proc")),
                    proc_mnt,
                    Some("proc"),
                    libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                    None,
                ) {
                    // If proc is already covered/empty, fail loudly: Bionic and ART require /proc.
                    fail_b(format!("mount procfs: {e}"));
                }
            }
            let c_old = CString::new("/.oldroot").unwrap();
            if unsafe { libc::umount2(c_old.as_ptr(), libc::MNT_DETACH) } != 0 {
                fail_b(format!(
                    "detach old root: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let _ = fs::remove_dir("/.oldroot");
            if let Err(e) = apply_drop_and_landlock(&opts) {
                fail_b(e);
            }
            exec_guest(&opts);
        }
        // Child A: reap guest PID 1 and propagate status.
        let mut status = 0i32;
        loop {
            let r = unsafe { libc::waitpid(gpid, &mut status, 0) };
            if r == gpid {
                break;
            }
            if r < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            fail(format!("waitpid guest: {}", std::io::Error::last_os_error()));
        }
        if libc::WIFEXITED(status) {
            std::process::exit(libc::WEXITSTATUS(status));
        } else if libc::WIFSIGNALED(status) {
            std::process::exit(128 + libc::WTERMSIG(status));
        }
        std::process::exit(1);
    }

    // Parent: install uid/gid mappings on child A.
    unsafe {
        libc::close(p2c[0]);
        libc::close(c2p[1]);
    }
    let mut ready = 0u8;
    let r = unsafe { libc::read(c2p[0], &mut ready as *mut _ as *mut _, 1) };
    let map_result = if r != 1 {
        Err("child did not report userns ready".to_string())
    } else {
        install_maps(pid, &opts, single_uid, single_gid)
    };
    if let Err(e) = map_result {
        eprintln!("andlink-nsrun: {e}");
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        std::process::exit(125);
    }
    let ack = b"G";
    if unsafe { libc::write(p2c[1], ack.as_ptr() as *const _, 1) } != 1 {
        eprintln!("andlink-nsrun: failed to ack child");
        std::process::exit(125);
    }
    unsafe {
        libc::close(p2c[1]);
        libc::close(c2p[0]);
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
        eprintln!("andlink-nsrun: waitpid: {}", std::io::Error::last_os_error());
        std::process::exit(125);
    }
    drop(props);
    if libc::WIFEXITED(status) {
        std::process::exit(libc::WEXITSTATUS(status));
    } else if libc::WIFSIGNALED(status) {
        std::process::exit(128 + libc::WTERMSIG(status));
    }
    std::process::exit(1);
}

fn install_maps(
    pid: i32,
    opts: &Opts,
    single_uid: bool,
    single_gid: bool,
) -> Result<(), String> {
    let base = format!("/proc/{pid}");
    // Direct unprivileged writes to gid_map require setgroups=deny. When the
    // setuid newgidmap/newuidmap helpers install multi-ID maps, the kernel does
    // not require this and keeping setgroups allowed lets the child clear
    // inherited supplementary groups after the maps are installed.
    if single_gid {
        let _ = write_file(&format!("{base}/setgroups"), "deny");
    }
    if single_uid {
        let (i, o, c) = opts.uid_map[0];
        write_file(&format!("{base}/uid_map"), &format!("{i} {o} {c}
"))?;
    } else {
        let mut args = vec![pid.to_string()];
        for (i, o, c) in &opts.uid_map {
            args.push(i.to_string());
            args.push(o.to_string());
            args.push(c.to_string());
        }
        run_helper("newuidmap", &args)?;
    }
    if single_gid {
        let (i, o, c) = opts.gid_map[0];
        write_file(&format!("{base}/gid_map"), &format!("{i} {o} {c}
"))?;
    } else {
        let mut args = vec![pid.to_string()];
        for (i, o, c) in &opts.gid_map {
            args.push(i.to_string());
            args.push(o.to_string());
            args.push(c.to_string());
        }
        run_helper("newgidmap", &args)?;
    }
    Ok(())
}
