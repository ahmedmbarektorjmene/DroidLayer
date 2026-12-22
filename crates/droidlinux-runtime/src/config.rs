use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    version: u32,
    paths: PathsFile,
    #[serde(default)]
    daemon: DaemonConfig,
    #[serde(default)]
    session: SessionConfig,
    #[serde(default)]
    graphics: GraphicsConfig,
    #[serde(default)]
    tasks: Vec<TaskConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PathsFile {
    bundle: PathBuf,
    #[serde(default)]
    gapps_overlay: Option<PathBuf>,
    #[serde(default)]
    data_dir: Option<PathBuf>,
    #[serde(default)]
    logs_dir: Option<PathBuf>,
    #[serde(default)]
    state_dir: Option<PathBuf>,
    #[serde(default)]
    run_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DaemonConfig {
    pub shutdown_grace_ms: u64,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            shutdown_grace_ms: 3000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SessionConfig {
    pub binderfs: bool,
    pub subuid_base: Option<u32>,
    pub subgid_base: Option<u32>,
    pub id_count: Option<u32>,
    /// Trusted boot/early-init property assignments for the session property
    /// service (for example device graphics configuration until the AOSP init
    /// rc engine is integrated).
    #[serde(default)]
    pub boot_properties: BTreeMap<String, String>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            binderfs: true,
            subuid_base: None,
            subgid_base: None,
            id_count: None,
            boot_properties: BTreeMap::new(),
        }
    }
}

/// Host GPU daemon and guest graphics socket configuration.
///
/// The daemon launches the pinned gfxstream backend through the kumquat host
/// transport and binds the GPU/allocator Unix sockets into the Android
/// sandbox. The guest only ever receives dma-buf file descriptors; DRM and
/// accelerator device nodes stay outside the sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphicsConfig {
    pub enabled: bool,
    pub gpu_daemon: Option<PathBuf>,
    /// Directory containing libgfxstream_backend.so used by the GPU daemon.
    pub gpu_library_dir: Option<PathBuf>,
    pub gpu_socket_path: PathBuf,
    pub allocator_socket_path: PathBuf,
    pub renderer_features: String,
    /// Optional DRM format modifier override (for example 0 for linear).
    pub drm_modifier: Option<String>,
    /// Optional Vulkan physical device selector passed to the host renderer.
    pub gpu_selector: Option<String>,
}

impl Default for GraphicsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            gpu_daemon: None,
            gpu_library_dir: None,
            gpu_socket_path: PathBuf::from("/tmp/kumquat-gpu-0"),
            allocator_socket_path: PathBuf::from("/tmp/kumquat-alloc-0"),
            renderer_features: "VulkanAllocateHostVisibleAsUdmabuf:disabled".into(),
            drm_modifier: None,
            gpu_selector: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    System,
    #[default]
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RestartPolicy {
    #[default]
    Never,
    OnFailure,
    Always,
}

fn default_restart_backoff_ms() -> u64 {
    500
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskConfig {
    pub id: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub profile: Profile,
    #[serde(default)]
    pub uid: Option<u32>,
    #[serde(default)]
    pub gid: Option<u32>,
    #[serde(default)]
    pub property_permissions: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub interfaces: Vec<String>,
    #[serde(default)]
    pub sockets: Vec<droidlinux_sandbox::ServiceSocketSpec>,
    #[serde(default)]
    pub stdio: droidlinux_sandbox::StdioMode,
    #[serde(default)]
    pub restart: RestartPolicy,
    #[serde(default = "default_restart_backoff_ms")]
    pub restart_backoff_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ResolvedConfig {
    pub config_path: PathBuf,
    pub version: u32,
    pub bundle_dir: PathBuf,
    /// Optional Google Apps overlay root with product/ and system_ext/ trees.
    pub gapps_overlay: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub state_dir: PathBuf,
    pub run_dir: PathBuf,
    pub daemon: DaemonConfig,
    pub session: SessionConfig,
    pub graphics: GraphicsConfig,
    pub tasks: Vec<TaskConfig>,
}

impl ResolvedConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| format!("cwd: {e}"))?
                .join(path)
        };
        let text =
            fs::read_to_string(&abs).map_err(|e| format!("read config {}: {e}", abs.display()))?;
        let parsed: ConfigFile =
            toml::from_str(&text).map_err(|e| format!("parse config {}: {e}", abs.display()))?;
        if parsed.version != 1 {
            return Err(format!(
                "unsupported config version {} (expected 1)",
                parsed.version
            ));
        }
        let config_path =
            fs::canonicalize(&abs).map_err(|e| format!("resolve config {}: {e}", abs.display()))?;
        let base = config_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        let resolve_rel = |p: PathBuf| -> PathBuf {
            if p.is_absolute() {
                p
            } else {
                base.join(p)
            }
        };
        let bundle_dir = resolve_rel(parsed.paths.bundle);
        let gapps_overlay = match parsed.paths.gapps_overlay {
            Some(path) => {
                let root = resolve_rel(path);
                validate_gapps_overlay(&root)?;
                Some(root)
            }
            None => discover_gapps_overlay(),
        };
        let data_home = xdg_dir("XDG_DATA_HOME", ".local/share").join("droidlinux");
        let data_dir = resolve_rel(
            parsed
                .paths
                .data_dir
                .unwrap_or_else(|| data_home.join("data")),
        );
        let logs_dir = resolve_rel(
            parsed
                .paths
                .logs_dir
                .unwrap_or_else(|| data_home.join("logs")),
        );
        let state_dir = resolve_rel(
            parsed
                .paths
                .state_dir
                .unwrap_or_else(|| data_home.join("state")),
        );
        let uid = unsafe { libc::getuid() };
        let default_run = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(v) if !v.is_empty() => PathBuf::from(v).join("droidlinux"),
            _ => PathBuf::from(format!("/tmp/droidlinux-{uid}")),
        };
        let run_dir = resolve_rel(parsed.paths.run_dir.unwrap_or(default_run));
        let resolved = Self {
            config_path,
            version: parsed.version,
            bundle_dir,
            gapps_overlay,
            data_dir,
            logs_dir,
            state_dir,
            run_dir,
            daemon: parsed.daemon,
            session: parsed.session,
            graphics: parsed.graphics,
            tasks: parsed.tasks,
        };
        resolved.validate()?;
        Ok(resolved)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.daemon.shutdown_grace_ms < 100 || self.daemon.shutdown_grace_ms > 60_000 {
            return Err("daemon.shutdown_grace_ms must be between 100 and 60000".into());
        }
        if let Some(n) = self.session.id_count {
            if n == 0 || n > 65_535 {
                return Err("session.id_count must be between 1 and 65535".into());
            }
        }
        for (name, value) in &self.session.boot_properties {
            droidlinux_sandbox::property::validate_configured_boot_property(name, value)
                .map_err(|e| format!("session.boot_properties: {e}"))?;
        }
        if self.graphics.enabled {
            if self.graphics.gpu_socket_path.as_os_str().is_empty()
                || self.graphics.allocator_socket_path.as_os_str().is_empty()
            {
                return Err("graphics socket paths must not be empty".into());
            }
            if self.graphics.gpu_socket_path == self.graphics.allocator_socket_path {
                return Err("graphics.gpu_socket_path and graphics.allocator_socket_path must differ".into());
            }
            if self.graphics.renderer_features.len() > 4096 {
                return Err("graphics.renderer_features is too long".into());
            }
            if let Some(m) = &self.graphics.drm_modifier {
                let parsed = if let Some(hex) = m.strip_prefix("0x").or_else(|| m.strip_prefix("0X")) {
                    u64::from_str_radix(hex, 16)
                } else {
                    m.parse::<u64>()
                };
                if parsed.is_err() {
                    return Err("graphics.drm_modifier must be an unsigned integer".into());
                }
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for t in &self.tasks {
            if t.id.is_empty()
                || t.id.len() > 64
                || !t
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
            {
                return Err(format!("invalid task id {:?}", t.id));
            }
            if !seen.insert(t.id.clone()) {
                return Err(format!("duplicate task id {}", t.id));
            }
            if !t.program.starts_with('/') || t.program.split('/').any(|c| c == "..") {
                return Err(format!(
                    "task {} program must be a guest absolute path without ..",
                    t.id
                ));
            }
            if t.restart_backoff_ms < 50 || t.restart_backoff_ms > 60_000 {
                return Err(format!(
                    "task {} restart_backoff_ms must be between 50 and 60000",
                    t.id
                ));
            }
            for pattern in &t.property_permissions {
                if !droidlinux_sandbox::property::is_valid_permission_pattern(pattern) {
                    return Err(format!(
                        "task {} has invalid property_permissions pattern {pattern:?}",
                        t.id
                    ));
                }
            }
            for capability in &t.capabilities {
                if droidlinux_sandbox::parse_capability(capability).is_none() {
                    return Err(format!(
                        "task {} has invalid capability {capability:?}",
                        t.id
                    ));
                }
            }
            for interface in &t.interfaces {
                if interface.is_empty()
                    || interface.len() > 128
                    || !interface.chars().all(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@')
                    })
                {
                    return Err(format!(
                        "task {} has invalid interface name {interface:?}",
                        t.id
                    ));
                }
            }
            if t.sockets.len() > 32 {
                return Err(format!("task {} declares too many sockets", t.id));
            }
            let mut socket_names = std::collections::BTreeSet::new();
            for sock in &t.sockets {
                if sock.name.is_empty()
                    || sock.name.len() > 64
                    || !sock
                        .name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
                {
                    return Err(format!(
                        "task {} has invalid socket name {:?}",
                        t.id, sock.name
                    ));
                }
                if !socket_names.insert(sock.name.clone()) {
                    return Err(format!(
                        "task {} has duplicate socket name {:?}",
                        t.id, sock.name
                    ));
                }
                if sock.mode > 0o777 {
                    return Err(format!(
                        "task {} socket {} mode must be within 0777",
                        t.id, sock.name
                    ));
                }
                if sock.uid.is_some() != sock.gid.is_some() {
                    return Err(format!(
                        "task {} socket {} must set both uid and gid or neither",
                        t.id, sock.name
                    ));
                }
            }
            match t.profile {
                Profile::App => {
                    let u = t
                        .uid
                        .ok_or_else(|| format!("app task {} requires uid", t.id))?;
                    let g = t
                        .gid
                        .ok_or_else(|| format!("app task {} requires gid", t.id))?;
                    if u == 0 || g == 0 {
                        return Err(format!(
                            "app task {} must not use uid/gid 0 (got {}:{})",
                            t.id, u, g
                        ));
                    }
                    if !t.property_permissions.is_empty() {
                        return Err(format!(
                            "app task {} must not declare property_permissions",
                            t.id
                        ));
                    }
                    if !t.capabilities.is_empty() {
                        return Err(format!("app task {} must not declare capabilities", t.id));
                    }
                    if !t.interfaces.is_empty() {
                        return Err(format!("app task {} must not declare interfaces", t.id));
                    }
                }
                Profile::System => {
                    if t.uid.is_some() != t.gid.is_some() {
                        return Err(format!(
                            "system task {} must set both uid and gid or neither",
                            t.id
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Validate a Google Apps overlay root. Both partition directories must be
/// present; the overlay is layered above the base bundle at session setup.
pub fn validate_gapps_overlay(root: &Path) -> Result<(), String> {
    let md = fs::metadata(root).map_err(|e| format!("gapps_overlay {}: {e}", root.display()))?;
    if !md.is_dir() {
        return Err(format!(
            "gapps_overlay {} is not a directory",
            root.display()
        ));
    }
    for part in ["product", "system_ext"] {
        let p = root.join(part);
        let md =
            fs::metadata(&p).map_err(|e| format!("gapps_overlay {part} {}: {e}", p.display()))?;
        if !md.is_dir() {
            return Err(format!(
                "gapps_overlay {part} {} is not a directory",
                p.display()
            ));
        }
    }
    Ok(())
}

fn gapps_overlay_is_valid(root: &Path) -> bool {
    validate_gapps_overlay(root).is_ok()
}

fn discover_gapps_overlay_with(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .find(|root| gapps_overlay_is_valid(root))
}

/// Discover a packaged GApps overlay when config does not name one. Per-user
/// staging locations take precedence over system-wide package locations.
fn discover_gapps_overlay() -> Option<PathBuf> {
    let data_home = xdg_dir("XDG_DATA_HOME", ".local/share");
    discover_gapps_overlay_with([
        data_home.join("droidlinux").join("gapps"),
        data_home.join("droidlinux").join("gapps"),
        PathBuf::from("/usr/local/share/droidlinux/gapps"),
        // Package-installed overlay from droidlinux-gapps
        PathBuf::from("/opt/droidlinux/gapps"),
    ])
}

fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            home.join(fallback)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "droidlinux-config-test-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_relative_paths_and_validates_tasks() {
        let dir = tmp_dir("ok");
        let cfg_path = dir.join("config.toml");
        fs::write(
            &cfg_path,
            r#"version = 1

[paths]
bundle = "bundle"
data_dir = "data"
logs_dir = "logs"
state_dir = "state"
run_dir = "run"

[daemon]
shutdown_grace_ms = 1200

[session]
binderfs = false
subuid_base = 110000
subgid_base = 210000
id_count = 1000

[[tasks]]
id = "app.one"
program = "/system/bin/sh"
args = ["-c", "echo ok"]
env = { FOO = "bar" }
profile = "app"
uid = 10000
gid = 10000
restart = "on_failure"
restart_backoff_ms = 200
"#,
        )
        .unwrap();
        let cfg = ResolvedConfig::load(&cfg_path).unwrap();
        let base = fs::canonicalize(&dir).unwrap();
        assert_eq!(cfg.config_path, base.join("config.toml"));
        assert_eq!(cfg.bundle_dir, base.join("bundle"));
        assert_eq!(cfg.data_dir, base.join("data"));
        assert_eq!(cfg.run_dir, base.join("run"));
        assert!(!cfg.session.binderfs);
        assert_eq!(cfg.daemon.shutdown_grace_ms, 1200);
        assert_eq!(cfg.tasks.len(), 1);
        assert_eq!(cfg.tasks[0].uid, Some(10000));
        assert_eq!(cfg.tasks[0].restart, RestartPolicy::OnFailure);
        assert_eq!(cfg.tasks[0].env.get("FOO").map(String::as_str), Some("bar"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_unsafe_or_invalid_configs() {
        let dir = tmp_dir("bad");
        let cases = [
            // app as root
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 0\ngid = 0\n", "must not use uid/gid 0"),
            // duplicate task id
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\n", "duplicate task id"),
            // relative program
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"system/bin/sh\"\nprofile = \"system\"\n", "guest absolute path"),
            // path escape in program
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/../etc/passwd\"\nprofile = \"system\"\n", "without .."),
            // unknown key
            ("version = 1\nunknown_key = true\n[paths]\nbundle = \"b\"\n", "unknown field"),
            // unsupported version
            ("version = 2\n[paths]\nbundle = \"b\"\n", "unsupported config version"),
            // system task with only uid
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\nuid = 2000\n", "both uid and gid"),
            // bad restart backoff
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\nrestart_backoff_ms = 1\n", "restart_backoff_ms"),
            // wildcard-only property ACL pattern
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\nproperty_permissions = [\"*\"]\n", "invalid property_permissions"),
            // app tasks may not request property writes
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 10001\ngid = 10001\nproperty_permissions = [\"test.*\"]\n", "must not declare property_permissions"),
            // app tasks may not request capabilities
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 10001\ngid = 10001\ncapabilities = [\"SYS_NICE\"]\n", "must not declare capabilities"),
            // unknown capability name
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\ncapabilities = [\"NOT_A_CAP\"]\n", "invalid capability"),
            // invalid lazy interface name
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\ninterfaces = [\"aidl/bad name\"]\n", "invalid interface name"),
            // app tasks may not declare lazy interfaces
            ("version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 10001\ngid = 10001\ninterfaces = [\"aidl/x\"]\n", "must not declare interfaces"),
        ];
        for (idx, (text, needle)) in cases.iter().enumerate() {
            let p = dir.join(format!("bad-{idx}.toml"));
            fs::write(&p, text).unwrap();
            let err = ResolvedConfig::load(&p).unwrap_err();
            assert!(
                err.contains(needle),
                "case {idx}: expected error containing {needle:?}, got {err:?}"
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn initial_config_renders_and_reloads_with_system_tasks() {
        let dir = tmp_dir("init");
        let bundle = dir.join("bundle");
        let tasks = vec![TaskConfig {
            id: "shell".into(),
            program: "/system/bin/sh".into(),
            args: vec!["-c".into(), "echo hi".into()],
            env: BTreeMap::new(),
            profile: Profile::System,
            uid: None,
            gid: None,
            property_permissions: vec!["test.*".into(), "ro.test.value".into()],
            capabilities: vec!["SYS_NICE".into()],
            interfaces: vec!["aidl/test.IFoo/default".into()],
            sockets: Vec::new(),
            stdio: droidlinux_sandbox::StdioMode::Inherit,
            restart: RestartPolicy::Never,
            restart_backoff_ms: 500,
        }];
        let text = render_initial_config(&bundle, &tasks);
        let cfg_path = dir.join("config.toml");
        fs::write(&cfg_path, text).unwrap();
        let cfg = ResolvedConfig::load(&cfg_path).unwrap();
        assert_eq!(cfg.bundle_dir, bundle);
        assert_eq!(cfg.tasks.len(), 1);
        assert_eq!(cfg.tasks[0].profile, Profile::System);
        assert_eq!(
            cfg.tasks[0].args,
            vec!["-c".to_string(), "echo hi".to_string()]
        );
        assert_eq!(
            cfg.tasks[0].property_permissions,
            vec!["test.*".to_string(), "ro.test.value".to_string()]
        );
        assert_eq!(cfg.tasks[0].capabilities, vec!["SYS_NICE".to_string()]);
        assert_eq!(
            cfg.tasks[0].interfaces,
            vec!["aidl/test.IFoo/default".to_string()]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn loads_explicit_gapps_overlay_and_rejects_incomplete_trees() {
        let dir = tmp_dir("gapps");
        let overlay = dir.join("gapps");
        fs::create_dir_all(overlay.join("product")).unwrap();
        fs::create_dir_all(overlay.join("system_ext")).unwrap();
        let cfg_path = dir.join("config.toml");
        fs::write(
            &cfg_path,
            "version = 1\n[paths]\nbundle = \"bundle\"\ngapps_overlay = \"gapps\"\n",
        )
        .unwrap();
        let cfg = ResolvedConfig::load(&cfg_path).unwrap();
        assert_eq!(cfg.gapps_overlay, Some(dir.join("gapps")));

        let partial = dir.join("partial");
        fs::create_dir_all(partial.join("product")).unwrap();
        fs::write(
            &cfg_path,
            "version = 1\n[paths]\nbundle = \"bundle\"\ngapps_overlay = \"partial\"\n",
        )
        .unwrap();
        let err = ResolvedConfig::load(&cfg_path).unwrap_err();
        assert!(
            err.contains("gapps_overlay system_ext"),
            "unexpected error: {err}"
        );

        fs::write(
            &cfg_path,
            "version = 1\n[paths]\nbundle = \"bundle\"\ngapps_overlay = \"missing\"\n",
        )
        .unwrap();
        let err = ResolvedConfig::load(&cfg_path).unwrap_err();
        assert!(err.contains("gapps_overlay"), "unexpected error: {err}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn discovers_first_valid_gapps_overlay_candidate() {
        let dir = tmp_dir("gapps-discovery");
        let first = dir.join("missing");
        let second = dir.join("valid");
        fs::create_dir_all(second.join("product")).unwrap();
        fs::create_dir_all(second.join("system_ext")).unwrap();
        let found = discover_gapps_overlay_with([first, second.clone()]);
        assert_eq!(found, Some(second));
        assert_eq!(discover_gapps_overlay_with([dir.join("none")]), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn default_config_contains_android_system_tasks_and_boot_properties() {
        let dir = tmp_dir("default-template");
        let bundle = dir.join("bundle");
        let cfg_path = dir.join("config.toml");
        fs::write(&cfg_path, render_default_config(&bundle)).unwrap();
        let cfg = ResolvedConfig::load(&cfg_path).unwrap();
        assert_eq!(cfg.bundle_dir, bundle);
        for id in [
            "servicemanager",
            "installd",
            "surfaceflinger",
            "zygote",
            "system_server",
        ] {
            assert!(
                cfg.tasks.iter().any(|t| t.id == id),
                "default config is missing task {id}"
            );
        }
        assert_eq!(
            cfg.session
                .boot_properties
                .get("ro.hardware.vulkan")
                .map(String::as_str),
            Some("ranchu")
        );
        assert!(cfg.tasks.iter().all(|t| t.id != "logstream"));
        let _ = fs::remove_dir_all(dir);
    }
}

/// Config path used when --config is not supplied.
pub fn default_config_path() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
        .join("droidlinux")
        .join("config.toml")
}

/// Canonical Android runtime task configuration shipped with the host.
const DEFAULT_CONFIG_TEMPLATE: &str = include_str!("../../../packaging/droidlinux-config.toml.in");

/// Render the default working Android runtime configuration for a bundle.
pub fn render_default_config(bundle: &Path) -> String {
    let bundle = serde_json::to_string(&bundle.to_string_lossy())
        .unwrap_or_else(|_| format!("{:?}", bundle.to_string_lossy()));
    DEFAULT_CONFIG_TEMPLATE.replace("@BUNDLE@", &bundle)
}

/// Render a minimal version-1 config file.
pub fn render_initial_config(bundle: &Path, tasks: &[TaskConfig]) -> String {
    let mut out = String::new();
    out.push_str("version = 1\n\n[paths]\n");
    out.push_str(&format!("bundle = {:?}\n", bundle.to_string_lossy()));
    out.push_str("\n[daemon]\nshutdown_grace_ms = 3000\n");
    out.push_str("\n[session]\nbinderfs = true\n");
    for t in tasks {
        out.push_str("\n[[tasks]]\n");
        out.push_str(&format!("id = {:?}\n", t.id));
        out.push_str(&format!("program = {:?}\n", t.program));
        out.push_str(&format!(
            "args = [{}]\n",
            t.args
                .iter()
                .map(|a| format!("{:?}", a))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let profile = match t.profile {
            Profile::App => "app",
            Profile::System => "system",
        };
        out.push_str(&format!("profile = {:?}\n", profile));
        if let Some(u) = t.uid {
            out.push_str(&format!("uid = {u}\n"));
        }
        if let Some(g) = t.gid {
            out.push_str(&format!("gid = {g}\n"));
        }
        if !t.property_permissions.is_empty() {
            let perms = t
                .property_permissions
                .iter()
                .map(|p| format!("{p:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("property_permissions = [{perms}]\n"));
        }
        if !t.capabilities.is_empty() {
            let caps = t
                .capabilities
                .iter()
                .map(|c| format!("{c:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("capabilities = [{caps}]\n"));
        }
        if !t.interfaces.is_empty() {
            let interfaces = t
                .interfaces
                .iter()
                .map(|i| format!("{i:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("interfaces = [{interfaces}]\n"));
        }
        let restart = match t.restart {
            RestartPolicy::Never => "never",
            RestartPolicy::OnFailure => "on_failure",
            RestartPolicy::Always => "always",
        };
        out.push_str(&format!("restart = {:?}\n", restart));
    }
    out
}
