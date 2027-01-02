//! Production session sandbox for the Android runtime domain.
//!
//! The sandbox implements one shared Android session: a session user namespace
//! with subordinate UID/GID mappings, a private mount namespace with a read-only
//! Android runtime bundle, one binderfs instance, a private PID namespace and a
//! supervisor (PID 1) that spawns system services and apps on request from the
//! host daemon. Per-app mount namespaces add Landlock and seccomp confinement.
//!
//! Phase 1 experiment-only shims (permissive libselinux, Binder no-secctx,
//! libprocessgroup no-op, minimal init/property service) are intentionally not
//! part of this crate.

pub mod cgroup;
pub mod fuse;
pub mod property;
pub mod session;
pub mod storage;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdMapEntry {
    pub inside: u32,
    pub outside: u32,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleDirs {
    pub system: PathBuf,
    pub system_ext: PathBuf,
    pub product: PathBuf,
    pub vendor: PathBuf,
    pub apex: PathBuf,
    pub linkerconfig: PathBuf,
    pub property_info: Option<PathBuf>,
}

/// Host Unix socket that must be visible inside the guest /tmp so guest
/// graphics clients can reach the host GPU and allocator daemons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphicSocketBind {
    pub host_path: PathBuf,
    pub guest_path: String,
}

/// Host device node forwarded into the sandbox for the graphics stack. Only
/// the DRM render node used for syncobj timeline fences is exposed this way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphicDeviceBind {
    pub host_path: PathBuf,
    pub guest_path: String,
}

/// Host directory exposed inside the guest at the same absolute path. Used for
/// the host user's home and mounted removable media so Android system and the
/// host file-picker broker can address host files without a second filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPathBind {
    pub host_path: PathBuf,
    pub guest_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxSpec {
    pub bundle: BundleDirs,
    /// Host directory containing persistent Android /data for this session.
    pub data_dir: PathBuf,
    /// Host scratch directory for per-session rootfs staging.
    pub run_dir: PathBuf,
    pub uid_map: Vec<IdMapEntry>,
    pub gid_map: Vec<IdMapEntry>,
    #[serde(default = "default_true")]
    pub binderfs: bool,
    /// Host GPU/allocator Unix sockets bind-mounted into the sandbox. No
    /// dma-heap, udmabuf, display, or full GPU device nodes are exposed; only
    /// the render node in graphics_devices (DRM syncobjs) is visible.
    #[serde(default)]
    pub graphics_sockets: Vec<GraphicSocketBind>,
    #[serde(default)]
    pub graphics_devices: Vec<GraphicDeviceBind>,
    /// Host audio bridge Unix socket bind-mounted into the guest (for example
    /// /dev/socket/droidlayer_audio) for the audio HAL modules.
    #[serde(default)]
    pub audio_socket: Option<GraphicSocketBind>,
    /// Host home and host-mounted media exposed read-write at matching guest
    /// paths. `/root` is never included. Android apps still reach these files
    /// only through granted content URIs returned by the host picker broker;
    /// only the guest file broker (uid 0) and system services can traverse the
    /// host home directory inode because of its normal 0710 permissions.
    #[serde(default)]
    pub host_paths: Vec<HostPathBind>,
    /// Host user's home directory, mounted inside the guest as Android shared
    /// internal storage at /storage/emulated/0 through the raw FUSE server.
    #[serde(default)]
    pub shared_home: Option<PathBuf>,
    /// Host directory containing the host network description (config.json),
    /// bind-mounted read-only at /run/droidlayer-net in the sandbox.
    #[serde(default)]
    pub network_config_dir: Option<PathBuf>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Trusted boot/early-init property assignments from the host device
    /// configuration, seeded by the property service before tasks start.
    #[serde(default)]
    pub boot_properties: BTreeMap<String, String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskProfile {
    /// Android system service: full runtime bundle view, no app Landlock/seccomp.
    System,
    /// Android app process: per-app mount namespace, app data, Landlock, seccomp.
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StdioMode {
    /// Inherit the supervisor's session log descriptors (development default).
    #[default]
    Inherit,
    /// Bind stdout/stderr to /dev/null, matching init services without a
    /// console. Required for zygote, whose descriptor table allowlist rejects
    /// arbitrary regular files.
    Null,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ServiceSocketType {
    #[default]
    Stream,
    Seqpacket,
    Dgram,
    /// SOCK_DGRAM with SO_PASSCRED enabled, matching init's
    /// "dgram+passcred" socket type (e.g. logd's /dev/socket/logdw).
    #[serde(rename = "dgram+passcred")]
    DgramPasscred,
    /// SOCK_SEQPACKET with SO_PASSCRED enabled, matching init's
    /// "seqpacket+passcred" socket type (e.g. lmkd's /dev/socket/lmkd).
    #[serde(rename = "seqpacket+passcred")]
    SeqpacketPasscred,
}

fn default_socket_mode() -> u32 {
    0o660
}

/// An Android init-style service socket: the session supervisor binds the
/// Unix socket under /dev/socket and passes the listening fd to the service in
/// ANDROID_SOCKET_<name>, matching AOSP android_get_control_socket().
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceSocketSpec {
    pub name: String,
    #[serde(rename = "type", default)]
    pub socket_type: ServiceSocketType,
    #[serde(default = "default_socket_mode")]
    pub mode: u32,
    #[serde(default)]
    pub uid: Option<u32>,
    #[serde(default)]
    pub gid: Option<u32>,
}

/// Map an Android init-style capability name (for example `BLOCK_SUSPEND`)
/// to its Linux capability number. An optional `CAP_` prefix is accepted.
pub fn parse_capability(name: &str) -> Option<u32> {
    let name = name.strip_prefix("CAP_").unwrap_or(name);
    Some(match name {
        "CHOWN" => 0,
        "DAC_OVERRIDE" => 1,
        "DAC_READ_SEARCH" => 2,
        "FOWNER" => 3,
        "FSETID" => 4,
        "KILL" => 5,
        "SETGID" => 6,
        "SETUID" => 7,
        "SETPCAP" => 8,
        "LINUX_IMMUTABLE" => 9,
        "NET_BIND_SERVICE" => 10,
        "NET_BROADCAST" => 11,
        "NET_ADMIN" => 12,
        "NET_RAW" => 13,
        "IPC_LOCK" => 14,
        "IPC_OWNER" => 15,
        "SYS_MODULE" => 16,
        "SYS_RAWIO" => 17,
        "SYS_CHROOT" => 18,
        "SYS_PTRACE" => 19,
        "SYS_PACCT" => 20,
        "SYS_ADMIN" => 21,
        "SYS_BOOT" => 22,
        "SYS_NICE" => 23,
        "SYS_RESOURCE" => 24,
        "SYS_TIME" => 25,
        "SYS_TTY_CONFIG" => 26,
        "MKNOD" => 27,
        "LEASE" => 28,
        "AUDIT_WRITE" => 29,
        "AUDIT_CONTROL" => 30,
        "SETFCAP" => 31,
        "MAC_OVERRIDE" => 32,
        "MAC_ADMIN" => 33,
        "SYSLOG" => 34,
        "WAKE_ALARM" => 35,
        "BLOCK_SUSPEND" => 36,
        "AUDIT_READ" => 37,
        "PERFMON" => 38,
        "BPF" => 39,
        "CHECKPOINT_RESTORE" => 40,
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    pub id: String,
    /// Guest-absolute path inside the runtime bundle.
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub profile: TaskProfile,
    #[serde(default)]
    pub uid: Option<u32>,
    #[serde(default)]
    pub gid: Option<u32>,
    /// Explicit property-write ACL patterns for system tasks (exact names or
    /// trailing '*'). Empty means deny all writes. Ignored/denied for apps.
    #[serde(default)]
    pub property_permissions: Vec<String>,
    /// Extra property-write ACL patterns keyed by named child process started
    /// by this system task (for example privileged zygote apps).
    #[serde(default)]
    pub child_property_permissions: BTreeMap<String, Vec<String>>,
    /// Init-style Linux capabilities retained across exec for system tasks
    /// (for example `BLOCK_SUSPEND`). Empty means no effective capabilities.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Init `interface aidl <name>` declarations for lazy services. Used to
    /// resolve `ctl.interface_start`/`stop`/`restart` requests from
    /// servicemanager. Only meaningful for system tasks.
    #[serde(default)]
    pub interfaces: Vec<String>,
    /// Init-style Unix sockets created for this task and inherited via
    /// ANDROID_SOCKET_<name>.
    #[serde(default)]
    pub sockets: Vec<ServiceSocketSpec>,
    #[serde(default)]
    pub stdio: StdioMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum SessionCommand {
    Ping,
    Spawn { task: TaskSpec },
    Kill { id: String },
    Status,
    Shutdown { grace_ms: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRuntimeStatus {
    pub id: String,
    pub running: bool,
    pub pid: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SessionEvent {
    Ready {
        landlock_abi: i64,
        uid_map: Vec<IdMapEntry>,
        gid_map: Vec<IdMapEntry>,
    },
    Pong,
    Spawned {
        id: String,
        pid: i32,
    },
    Exited {
        id: String,
        code: Option<i32>,
        signal: Option<i32>,
    },
    Status {
        tasks: Vec<TaskRuntimeStatus>,
    },
    ShutdownComplete,
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxErrorPayload {
    pub message: String,
}

impl SandboxSpec {
    /// Canonicalize host paths and validate the session description before
    /// entering any namespace. Called by the sandbox host-side parent.
    pub fn normalize(mut self) -> Result<Self, String> {
        fn abs(p: &PathBuf, what: &str) -> Result<PathBuf, String> {
            std::fs::canonicalize(p)
                .map_err(|e| format!("cannot resolve {what} {}: {e}", p.display()))
        }
        self.bundle.system = abs(&self.bundle.system, "bundle system")?;
        self.bundle.system_ext = abs(&self.bundle.system_ext, "bundle system_ext")?;
        self.bundle.product = abs(&self.bundle.product, "bundle product")?;
        self.bundle.vendor = abs(&self.bundle.vendor, "bundle vendor")?;
        self.bundle.apex = abs(&self.bundle.apex, "bundle apex")?;
        self.bundle.linkerconfig = abs(&self.bundle.linkerconfig, "bundle linkerconfig")?;
        if let Some(p) = &self.bundle.property_info {
            self.bundle.property_info = Some(abs(p, "bundle property_info")?);
        }
        std::fs::create_dir_all(&self.data_dir)
            .map_err(|e| format!("create data dir {}: {e}", self.data_dir.display()))?;
        self.data_dir = abs(&self.data_dir, "data_dir")?;
        std::fs::create_dir_all(&self.run_dir)
            .map_err(|e| format!("create run dir {}: {e}", self.run_dir.display()))?;
        self.run_dir = abs(&self.run_dir, "run_dir")?;
        validate_id_map(&self.uid_map, "uid_map")?;
        validate_id_map(&self.gid_map, "gid_map")?;
        Ok(self)
    }
}

fn validate_id_map(m: &[IdMapEntry], what: &str) -> Result<(), String> {
    if m.is_empty() {
        return Err(format!("{what} is empty"));
    }
    for e in m {
        if e.count == 0
            || e.inside.checked_add(e.count).is_none()
            || e.outside.checked_add(e.count).is_none()
        {
            return Err(format!("{what} contains an invalid range"));
        }
    }
    // Keep ranges sorted and non-overlapping on both sides.
    let mut by_in = m.to_vec();
    by_in.sort_by_key(|e| e.inside);
    for pair in by_in.windows(2) {
        if pair[0].inside + pair[0].count > pair[1].inside {
            return Err(format!("{what} has overlapping inside ranges"));
        }
    }
    let mut by_out = m.to_vec();
    by_out.sort_by_key(|e| e.outside);
    for pair in by_out.windows(2) {
        if pair[0].outside + pair[0].count > pair[1].outside {
            return Err(format!("{what} has overlapping outside ranges"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(inside: u32, outside: u32, count: u32) -> IdMapEntry {
        IdMapEntry {
            inside,
            outside,
            count,
        }
    }

    #[test]
    fn id_map_accepts_standard_multi_uid_layout() {
        let map = vec![entry(0, 1000, 1), entry(1, 100000, 65535)];
        assert!(validate_id_map(&map, "uid_map").is_ok());
    }

    #[test]
    fn id_map_rejects_zero_count_and_overflow() {
        assert!(validate_id_map(&[entry(0, 1000, 0)], "uid_map").is_err());
        assert!(validate_id_map(&[entry(1, 100000, u32::MAX)], "uid_map").is_err());
        assert!(validate_id_map(&[], "uid_map").is_err());
    }

    #[test]
    fn id_map_rejects_overlap_inside_and_outside() {
        let inside_overlap = vec![entry(0, 1000, 1), entry(1, 100000, 5)];
        assert!(validate_id_map(&inside_overlap, "uid_map").is_ok());
        let bad_inside = vec![entry(0, 1000, 10), entry(5, 100000, 5)];
        assert!(validate_id_map(&bad_inside, "uid_map").is_err());
        let bad_outside = vec![entry(0, 1000, 10), entry(1, 1005, 5)];
        assert!(validate_id_map(&bad_outside, "uid_map").is_err());
    }

    #[test]
    fn session_protocol_round_trips() {
        let cmd = SessionCommand::Spawn {
            task: TaskSpec {
                id: "app".into(),
                program: "/system/bin/sh".into(),
                args: vec!["-c".into(), "true".into()],
                env: BTreeMap::new(),
                profile: TaskProfile::App,
                uid: Some(10000),
                gid: Some(10000),
                property_permissions: Vec::new(),
                child_property_permissions: BTreeMap::new(),
                capabilities: vec!["BLOCK_SUSPEND".into()],
                interfaces: Vec::new(),
                sockets: Vec::new(),
                stdio: StdioMode::Inherit,
            },
        };
        let json = serde_json::to_string(&cmd).unwrap();
        let decoded: SessionCommand = serde_json::from_str(&json).unwrap();
        match decoded {
            SessionCommand::Spawn { task } => {
                assert_eq!(task.id, "app");
                assert_eq!(task.profile, TaskProfile::App);
                assert_eq!(task.uid, Some(10000));
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn ready_event_reports_landlock_abi() {
        let ev = SessionEvent::Ready {
            landlock_abi: 6,
            uid_map: vec![entry(0, 1000, 1)],
            gid_map: vec![entry(0, 1000, 1)],
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains("\"event\":\"ready\""));
        let decoded: SessionEvent = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            decoded,
            SessionEvent::Ready {
                landlock_abi: 6,
                ..
            }
        ));
    }
}
