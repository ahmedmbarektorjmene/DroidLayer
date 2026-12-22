use crate::bundle::Bundle;
use crate::config::ResolvedConfig;
use crate::idmap;
use crate::layout::RuntimeLayout;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckStatus::Pass => "PASS",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub checks: Vec<Check>,
}

impl DoctorReport {
    pub fn ok(&self) -> bool {
        self.checks.iter().all(|c| c.status != CheckStatus::Fail)
    }
    pub fn print(&self) {
        for c in &self.checks {
            println!("[{:<4}] {:<18} {}", c.status.as_str(), c.name, c.detail);
        }
        println!(
            "doctor: {}",
            if self.ok() {
                "OK"
            } else {
                "FAILED (required prerequisites missing)"
            }
        );
    }
}

fn add(
    checks: &mut Vec<Check>,
    name: &'static str,
    status: CheckStatus,
    detail: impl Into<String>,
) {
    checks.push(Check {
        name,
        status,
        detail: detail.into(),
    });
}

fn probe_userns() -> Result<(), String> {
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(format!("fork: {}", std::io::Error::last_os_error()));
    }
    if pid == 0 {
        let rc = unsafe { libc::unshare(0x10000000) }; // CLONE_NEWUSER
        unsafe { libc::_exit(if rc == 0 { 0 } else { 1 }) };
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
        return Err(format!("waitpid: {}", std::io::Error::last_os_error()));
    }
    if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 {
        Ok(())
    } else {
        Err("unshare(CLONE_NEWUSER) failed in probe child".into())
    }
}

fn find_executable(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if let Ok(md) = fs::metadata(&p) {
            if md.is_file() && md.permissions().mode() & 0o111 != 0 {
                return Some(p);
            }
        }
    }
    None
}

fn landlock_abi() -> i64 {
    const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
    unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<u8>(),
            0usize,
            1u32,
        ) as i64
    }
}

pub fn run(cfg: &ResolvedConfig) -> DoctorReport {
    let mut checks = Vec::new();

    match probe_userns() {
        Ok(()) => add(
            &mut checks,
            "user_namespace",
            CheckStatus::Pass,
            "unprivileged user namespace creation works",
        ),
        Err(e) => add(&mut checks, "user_namespace", CheckStatus::Fail, e),
    }

    match idmap::build_session_id_maps(&cfg.session) {
        Ok((u, g)) => add(
            &mut checks,
            "subordinate_ids",
            CheckStatus::Pass,
            format!(
                "uid map 0->1 plus 1..{} -> {}..; gid map 1..{} -> {}..",
                u[1].inside + u[1].count - 1,
                u[1].outside,
                g[1].inside + g[1].count - 1,
                g[1].outside
            ),
        ),
        Err(e) => add(&mut checks, "subordinate_ids", CheckStatus::Fail, e),
    }
    for helper in ["newuidmap", "newgidmap"] {
        match find_executable(helper) {
            Some(p) => add(
                &mut checks,
                helper,
                CheckStatus::Pass,
                format!("found at {}", p.display()),
            ),
            None => add(
                &mut checks,
                helper,
                CheckStatus::Fail,
                "not found in PATH (install uidmap package; required for multi-UID mappings)",
            ),
        }
    }

    let abi = landlock_abi();
    if abi < 1 {
        add(
            &mut checks,
            "landlock",
            CheckStatus::Fail,
            format!("unavailable: {}", std::io::Error::last_os_error()),
        );
    } else if abi >= 6 {
        add(
            &mut checks,
            "landlock",
            CheckStatus::Pass,
            format!("ABI {abi} (IOCTL_DEV gated)"),
        );
    } else {
        add(
            &mut checks,
            "landlock",
            CheckStatus::Warn,
            format!("ABI {abi} (device ioctl not gated by Landlock; kernel >= ABI 6 recommended)"),
        );
    }

    match fs::read_to_string("/proc/sys/kernel/seccomp/actions_avail") {
        Ok(actions) if actions.split_whitespace().any(|a| a == "errno") => add(
            &mut checks,
            "seccomp",
            CheckStatus::Pass,
            format!("available actions: {}", actions.trim()),
        ),
        Ok(actions) => add(
            &mut checks,
            "seccomp",
            CheckStatus::Fail,
            format!("unexpected actions: {}", actions.trim()),
        ),
        Err(e) => add(
            &mut checks,
            "seccomp",
            CheckStatus::Fail,
            format!("cannot read seccomp availability: {e}"),
        ),
    }

    match fs::read_to_string("/proc/filesystems") {
        Ok(fslist) if fslist.lines().any(|l| l.split_whitespace().last() == Some("binder")) => add(
            &mut checks,
            "binderfs",
            CheckStatus::Pass,
            "binder filesystem available (mounted per session inside user namespace)",
        ),
        Ok(_) => add(
            &mut checks,
            "binderfs",
            CheckStatus::Fail,
            "kernel Binder/binderfs not listed in /proc/filesystems (CONFIG_ANDROID_BINDER_IPC or CONFIG_ANDROID_BINDER_IPC_RUST required)",
        ),
        Err(e) => add(&mut checks, "binderfs", CheckStatus::Fail, format!("read /proc/filesystems: {e}")),
    }

    match std::env::var("WAYLAND_DISPLAY") {
        Ok(display) if !display.is_empty() => {
            let p = if display.starts_with('/') {
                std::path::PathBuf::from(&display)
            } else {
                let rt = std::env::var_os("XDG_RUNTIME_DIR")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| std::path::PathBuf::from("/run/user/1000"));
                rt.join(&display)
            };
            if p.exists() {
                add(&mut checks, "wayland", CheckStatus::Pass, format!("socket {} present", p.display()));
            } else {
                add(
                    &mut checks,
                    "wayland",
                    CheckStatus::Warn,
                    format!("WAYLAND_DISPLAY={display} but socket {} does not exist; GUI stages require a live Wayland session", p.display()),
                );
            }
        }
        _ => add(
            &mut checks,
            "wayland",
            CheckStatus::Warn,
            "WAYLAND_DISPLAY not set; daemon foundation can start, but GUI stages require a live Wayland session",
        ),
    }
    if std::env::var_os("DISPLAY").is_some() {
        add(
            &mut checks,
            "x11",
            CheckStatus::Warn,
            "DISPLAY is set; the runtime does not use or support X11/XWayland",
        );
    }

    match Bundle::load(&cfg.bundle_dir) {
        Ok(b) => add(
            &mut checks,
            "bundle",
            CheckStatus::Pass,
            format!(
                "Android {} payload {} ({})",
                b.manifest.android_version, b.manifest.source_build, b.manifest.provenance
            ),
        ),
        Err(e) => add(&mut checks, "bundle", CheckStatus::Fail, e),
    }

    if let Some(root) = &cfg.gapps_overlay {
        match crate::config::validate_gapps_overlay(root) {
            Ok(()) => add(
                &mut checks,
                "gapps_overlay",
                CheckStatus::Pass,
                format!(
                    "Google Apps overlay at {} (Play Store, Google Play services, Google Services Framework)",
                    root.display()
                ),
            ),
            Err(e) => add(&mut checks, "gapps_overlay", CheckStatus::Fail, e),
        }
    }

    let layout = RuntimeLayout::from_config(cfg);
    match layout.ensure() {
        Ok(()) => add(
            &mut checks,
            "runtime_paths",
            CheckStatus::Pass,
            format!(
                "data={} logs={} run={}",
                layout.data_dir.display(),
                layout.logs_dir.display(),
                layout.run_dir.display()
            ),
        ),
        Err(e) => add(&mut checks, "runtime_paths", CheckStatus::Fail, e),
    }

    if Path::new("/dev/dri").exists() {
        add(
            &mut checks,
            "graphics",
            CheckStatus::Warn,
            "host DRM nodes present; Android SurfaceFlinger/composer integration is pending blocker B1",
        );
    } else {
        add(
            &mut checks,
            "graphics",
            CheckStatus::Warn,
            "no /dev/dri; Android graphics will need the software renderer/composer path (B1)",
        );
    }

    DoctorReport { checks }
}

// Keep OsStrExt import used if we extend checks; avoids warning noise on some toolchains.
#[allow(dead_code)]
fn _os_bytes(p: &Path) -> &[u8] {
    p.as_os_str().as_bytes()
}
