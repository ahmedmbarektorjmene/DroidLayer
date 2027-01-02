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
    audio: AudioConfig,
    #[serde(default)]
    tasks: Vec<TaskConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PathsFile {
    bundle: PathBuf,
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
    /// Start the Android session and GPU daemons only when a control request
    /// needs them instead of at daemon startup. When true, the session is also
    /// stopped after the last app window closes and `idle_shutdown_ms` elapses.
    pub android_on_demand: bool,
    /// Grace period with no presenter window and no running operation before
    /// an on-demand Android session is stopped and its memory released.
    /// Set to 0 to stop immediately; ignored when `android_on_demand` is false.
    pub idle_shutdown_ms: u64,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            shutdown_grace_ms: 3000,
            android_on_demand: true,
            idle_shutdown_ms: 10_000,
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

/// Host GPU forwarding and guest graphics socket configuration.
///
/// The daemon launches the GPU forwarding droidlayer-gpu-server and the host dma-buf
/// allocator, then binds their Unix sockets into the Android sandbox.
/// Android's Vulkan HAL forwards each call over the socket and receives only
/// dma-buf file descriptors; the guest render node is exposed for DRM syncobj
/// timeline fences only. Accelerator devices, dma-heap, and udmabuf stay
/// outside the sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphicsConfig {
    pub enabled: bool,
    /// Host droidlayer-gpu-server executable.
    pub gpu_daemon: Option<PathBuf>,
    /// Host droidlayer-gpu-allocator executable.
    pub allocator_daemon: Option<PathBuf>,
    pub gpu_socket_path: PathBuf,
    pub allocator_socket_path: PathBuf,
    /// Host DRM render node forwarded to the guest for syncobj fences. When
    /// unset, the first /dev/dri/renderD* node is used.
    pub render_node: Option<PathBuf>,
    /// Optional DRM format modifier for GPU-only buffers (empty/0 = linear).
    pub drm_modifier: Option<String>,
    /// Optional host GPU PCI address (for example 0000:10:00.0).
    pub gpu_selector: Option<String>,
}

impl GraphicsConfig {
    /// Host DRM render node used by the forwarding server and bound into the
    /// sandbox for syncobj fences.
    pub fn resolved_render_node(&self) -> Option<PathBuf> {
        if let Some(node) = &self.render_node {
            return Some(node.clone());
        }
        let mut nodes: Vec<PathBuf> = fs::read_dir("/dev/dri")
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("renderD"))
            })
            .collect();
        nodes.sort();
        nodes.into_iter().next()
    }
}

impl Default for GraphicsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            gpu_daemon: None,
            allocator_daemon: None,
            gpu_socket_path: PathBuf::from("/tmp/droidlayer-gpu.sock"),
            allocator_socket_path: PathBuf::from("/tmp/droidlayer-alloc.sock"),
            render_node: None,
            drm_modifier: None,
            gpu_selector: None,
        }
    }
}

/// Host PipeWire audio bridge configuration.
///
/// The host bridge publishes each Android audio stream as an individually
/// controllable PipeWire node and exchanges PCM with the guest HAL through a
/// shared-memory ring passed over the control socket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    pub enabled: bool,
    /// Host droidlayer-audio-bridge executable.
    pub bridge_daemon: Option<PathBuf>,
    pub bridge_socket_path: PathBuf,
    /// Guest socket path bind-mounted from the host bridge socket.
    pub guest_socket_path: String,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bridge_daemon: None,
            bridge_socket_path: PathBuf::from("/tmp/droidlayer-audio.sock"),
            guest_socket_path: "/dev/socket/droidlayer_audio".into(),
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
    /// Property-write ACL patterns for specific named child processes spawned
    /// by this system task (for example privileged apps started from zygote).
    /// Keyed by the child's process name; this keeps app-profile descendants
    /// default-deny rather than granting the whole child tree.
    #[serde(default)]
    pub child_property_permissions: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub interfaces: Vec<String>,
    #[serde(default)]
    pub sockets: Vec<droidlayer_sandbox::ServiceSocketSpec>,
    #[serde(default)]
    pub stdio: droidlayer_sandbox::StdioMode,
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
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub state_dir: PathBuf,
    pub run_dir: PathBuf,
    pub daemon: DaemonConfig,
    pub session: SessionConfig,
    pub graphics: GraphicsConfig,
    pub audio: AudioConfig,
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
        let resolve_rel =
            |p: PathBuf| -> PathBuf { if p.is_absolute() { p } else { base.join(p) } };
        let bundle_dir = resolve_rel(parsed.paths.bundle);
        let data_home = xdg_dir("XDG_DATA_HOME", ".local/share").join("droidlayer");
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
            Some(v) if !v.is_empty() => PathBuf::from(v).join("droidlayer"),
            _ => PathBuf::from(format!("/tmp/droidlayer-{uid}")),
        };
        let run_dir = resolve_rel(parsed.paths.run_dir.unwrap_or(default_run));
        let resolved = Self {
            config_path,
            version: parsed.version,
            bundle_dir,
            data_dir,
            logs_dir,
            state_dir,
            run_dir,
            daemon: parsed.daemon,
            session: parsed.session,
            graphics: parsed.graphics,
            audio: parsed.audio,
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
            droidlayer_sandbox::property::validate_configured_boot_property(name, value)
                .map_err(|e| format!("session.boot_properties: {e}"))?;
        }
        if self.graphics.enabled {
            if self.graphics.gpu_socket_path.as_os_str().is_empty()
                || self.graphics.allocator_socket_path.as_os_str().is_empty()
            {
                return Err("graphics socket paths must not be empty".into());
            }
            if self.graphics.gpu_socket_path == self.graphics.allocator_socket_path {
                return Err(
                    "graphics.gpu_socket_path and graphics.allocator_socket_path must differ"
                        .into(),
                );
            }
            if let Some(node) = &self.graphics.render_node {
                if !node.is_absolute() {
                    return Err("graphics.render_node must be an absolute path".into());
                }
            }
            if let Some(m) = &self.graphics.drm_modifier {
                let parsed =
                    if let Some(hex) = m.strip_prefix("0x").or_else(|| m.strip_prefix("0X")) {
                        u64::from_str_radix(hex, 16)
                    } else {
                        m.parse::<u64>()
                    };
                if parsed.is_err() {
                    return Err("graphics.drm_modifier must be an unsigned integer".into());
                }
            }
        }
        if self.audio.enabled {
            if self.audio.bridge_socket_path.as_os_str().is_empty() {
                return Err("audio.bridge_socket_path must not be empty".into());
            }
            let guest = self.audio.guest_socket_path.as_str();
            if !guest.starts_with('/')
                || guest == "/"
                || guest.split('/').any(|c| c == "..")
                || guest.ends_with('/')
            {
                return Err(
                    "audio.guest_socket_path must be an absolute file path without ..".into(),
                );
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
                if !droidlayer_sandbox::property::is_valid_permission_pattern(pattern) {
                    return Err(format!(
                        "task {} has invalid property_permissions pattern {pattern:?}",
                        t.id
                    ));
                }
            }
            for (process, patterns) in &t.child_property_permissions {
                if process.is_empty()
                    || process.len() > 128
                    || process.bytes().any(|b| b == 0 || b.is_ascii_whitespace())
                {
                    return Err(format!(
                        "task {} has invalid child_property_permissions process {process:?}",
                        t.id
                    ));
                }
                for pattern in patterns {
                    if !droidlayer_sandbox::property::is_valid_permission_pattern(pattern) {
                        return Err(format!(
                            "task {} child process {process} has invalid property_permissions pattern {pattern:?}",
                            t.id
                        ));
                    }
                }
            }
            for capability in &t.capabilities {
                if droidlayer_sandbox::parse_capability(capability).is_none() {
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
            "droidlayer-config-test-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn daemon_lifecycle_defaults_are_demand_driven() {
        let cfg = DaemonConfig::default();
        assert!(cfg.android_on_demand);
        assert_eq!(cfg.idle_shutdown_ms, 10_000);
        assert_eq!(cfg.shutdown_grace_ms, 3000);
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
android_on_demand = false
idle_shutdown_ms = 2500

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
        assert!(!cfg.daemon.android_on_demand);
        assert_eq!(cfg.daemon.idle_shutdown_ms, 2500);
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
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 0\ngid = 0\n",
                "must not use uid/gid 0",
            ),
            // duplicate task id
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\n",
                "duplicate task id",
            ),
            // relative program
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"system/bin/sh\"\nprofile = \"system\"\n",
                "guest absolute path",
            ),
            // path escape in program
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/../etc/passwd\"\nprofile = \"system\"\n",
                "without ..",
            ),
            // unknown key
            (
                "version = 1\nunknown_key = true\n[paths]\nbundle = \"b\"\n",
                "unknown field",
            ),
            // unsupported version
            (
                "version = 2\n[paths]\nbundle = \"b\"\n",
                "unsupported config version",
            ),
            // system task with only uid
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\nuid = 2000\n",
                "both uid and gid",
            ),
            // bad restart backoff
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\nrestart_backoff_ms = 1\n",
                "restart_backoff_ms",
            ),
            // wildcard-only property ACL pattern
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\nproperty_permissions = [\"*\"]\n",
                "invalid property_permissions",
            ),
            // app tasks may not request property writes
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 10001\ngid = 10001\nproperty_permissions = [\"test.*\"]\n",
                "must not declare property_permissions",
            ),
            // app tasks may not request capabilities
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 10001\ngid = 10001\ncapabilities = [\"SYS_NICE\"]\n",
                "must not declare capabilities",
            ),
            // unknown capability name
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\ncapabilities = [\"NOT_A_CAP\"]\n",
                "invalid capability",
            ),
            // invalid lazy interface name
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"system\"\ninterfaces = [\"aidl/bad name\"]\n",
                "invalid interface name",
            ),
            // app tasks may not declare lazy interfaces
            (
                "version = 1\n[paths]\nbundle = \"b\"\n[[tasks]]\nid = \"a\"\nprogram = \"/system/bin/sh\"\nprofile = \"app\"\nuid = 10001\ngid = 10001\ninterfaces = [\"aidl/x\"]\n",
                "must not declare interfaces",
            ),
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
            child_property_permissions: BTreeMap::new(),
            capabilities: vec!["SYS_NICE".into()],
            interfaces: vec!["aidl/test.IFoo/default".into()],
            sockets: Vec::new(),
            stdio: droidlayer_sandbox::StdioMode::Inherit,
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
            Some("droidlayer")
        );
        assert!(cfg.tasks.iter().all(|t| t.id != "logstream"));
        let _ = fs::remove_dir_all(dir);
    }
}

/// Config path used when --config is not supplied.
pub fn default_config_path() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
        .join("droidlayer")
        .join("config.toml")
}

/// Canonical Android runtime task configuration shipped with the host.
const DEFAULT_CONFIG_TEMPLATE: &str = include_str!("../../../packaging/droidlayer-config.toml.in");

/// Render the default working Android runtime configuration for a bundle.
pub fn render_default_config(bundle: &Path) -> String {
    let bundle = serde_json::to_string(&bundle.to_string_lossy())
        .unwrap_or_else(|_| format!("{:?}", bundle.to_string_lossy()));
    DEFAULT_CONFIG_TEMPLATE.replace("@BUNDLE@", &bundle)
}

/// Render the default configuration with the selected rendering hardware.
/// Software rendering disables host GPU forwarding; a GPU selection sets the
/// optional DRM PCI selector used by the GPU forwarding daemons.
pub fn render_default_config_with_graphics(
    bundle: &Path,
    graphics_enabled: bool,
    gpu_selector: Option<&str>,
) -> String {
    let mut text = render_default_config(bundle);
    if !graphics_enabled {
        text = text.replacen("enabled = true", "enabled = false", 1);
    }
    if let Some(selector) = gpu_selector.filter(|s| !s.is_empty()) {
        let escaped = serde_json::to_string(selector).unwrap_or_else(|_| format!("{:?}", selector));
        if let Some(pos) = text.find("[graphics]\n") {
            let insert = pos + "[graphics]\n".len();
            text.insert_str(insert, &format!("gpu_selector = {escaped}\n"));
        }
    }
    text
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
