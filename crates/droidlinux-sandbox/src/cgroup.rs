//! Host-delegated cgroup v2 session hierarchy.
//!
//! Android's libprocessgroup needs a writable cgroup v2 mount at
//! /sys/fs/cgroup to create per-UID and per-process groups. An unprivileged
//! session cannot mount cgroup2 itself, so the sandbox places itself into a
//! child of an already user-writable delegated cgroup and bind-mounts that
//! delegated subtree into the session mount namespace. The kernel enforces the
//! same ownership and controller delegation rules as for any other cgroup v2
//! consumer; no Android processgroup behavior is stubbed.

use std::fs;
use std::path::{Path, PathBuf};

pub struct DelegatedCgroup {
    root: PathBuf,
    session: PathBuf,
    original: PathBuf,
}

fn current_cgroup_path() -> Result<String, String> {
    let text = fs::read_to_string("/proc/self/cgroup")
        .map_err(|e| format!("read /proc/self/cgroup: {e}"))?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("0::") {
            return Ok(rest.to_string());
        }
    }
    Err("/proc/self/cgroup has no unified (0::) hierarchy".into())
}

fn cgroup2_mountpoint() -> Result<PathBuf, String> {
    let text = fs::read_to_string("/proc/self/mountinfo")
        .map_err(|e| format!("read /proc/self/mountinfo: {e}"))?;
    for line in text.lines() {
        let mut parts = line.split(' ');
        // mountinfo: ... mount_point(5th) ... " - " fstype ...
        let mount_point = match parts.nth(4) {
            Some(p) => p,
            None => continue,
        };
        let after = match line.split_once(" - ") {
            Some((_, rest)) => rest,
            None => continue,
        };
        let fstype = after.split(' ').next().unwrap_or("");
        if fstype == "cgroup2" {
            // mountinfo escapes spaces and a few other bytes as octal.
            let unescaped = unescape_mount_path(mount_point);
            return Ok(PathBuf::from(unescaped));
        }
    }
    Err("no cgroup2 mount found in /proc/self/mountinfo".into())
}

fn unescape_mount_path(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let oct = &bytes[i + 1..i + 4];
            if oct.iter().all(|b| (b'0'..=b'7').contains(b)) {
                let val = (oct[0] - b'0') * 64 + (oct[1] - b'0') * 8 + (oct[2] - b'0');
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_controllers(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("cgroup.controllers"))
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

fn move_self_to(dir: &Path) -> Result<(), String> {
    let pid = std::process::id();
    fs::write(dir.join("cgroup.procs"), format!("{pid}\n"))
        .map_err(|e| format!("write {}: {e}", dir.join("cgroup.procs").display()))
}

fn remove_cgroup_tree(path: &Path) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            remove_cgroup_tree(&p);
        }
    }
    let _ = fs::remove_dir(path);
}

/// Remove abandoned droidlinux session hierarchies left behind when a daemon
/// was killed before its Drop cleanup could run. Active sessions are skipped
/// because their cgroup.events reports live descendants.
fn cleanup_stale_sessions(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.starts_with("droidlinux-session-") {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(events) = fs::read_to_string(path.join("cgroup.events")) else {
            continue;
        };
        let populated = events
            .lines()
            .find_map(|line| line.strip_prefix("populated "))
            .map(str::trim);
        if populated != Some("0") {
            continue;
        }
        // Avoid racing a just-created session before its sandbox moves in.
        let fresh = fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < std::time::Duration::from_secs(5));
        if !fresh {
            remove_cgroup_tree(&path);
        }
    }
}

impl DelegatedCgroup {
    /// Place the calling process into a fresh delegated cgroup hierarchy rooted
    /// at a user-writable cgroup2 child, with controllers enabled so Android
    /// libprocessgroup can create per-UID/process groups below it.
    pub fn create() -> Result<Self, String> {
        let mount = cgroup2_mountpoint()?;
        let rel = current_cgroup_path()?;
        let current = mount.join(rel.trim_start_matches('/'));
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let name = format!("droidlinux-session-{}-{nonce}", std::process::id());

        // Nearest writable ancestor with delegated controllers wins. The
        // current leaf usually has no subtree controllers enabled; its parent
        // (for example systemd's app.slice) commonly does.
        let mut candidates: Vec<PathBuf> = Vec::new();
        let mut cursor = Some(current.as_path());
        while let Some(dir) = cursor {
            candidates.push(dir.to_path_buf());
            if dir == mount {
                break;
            }
            cursor = dir.parent();
        }

        let mut last_err = String::from("no usable delegated cgroup parent");
        for parent in candidates {
            cleanup_stale_sessions(&parent);
            let root = parent.join(&name);
            if fs::create_dir(&root).is_err() {
                continue;
            }
            let session = root.join("session");
            if let Err(e) = fs::create_dir(&session) {
                let _ = fs::remove_dir(&root);
                last_err = format!("create {}: {e}", session.display());
                continue;
            }
            let controllers = read_controllers(&root);
            if controllers.is_empty() {
                let _ = fs::remove_dir(&session);
                let _ = fs::remove_dir(&root);
                last_err = format!("{} has no delegated controllers", parent.display());
                continue;
            }
            if let Err(e) = move_self_to(&session) {
                let _ = fs::remove_dir(&session);
                let _ = fs::remove_dir(&root);
                last_err = e;
                continue;
            }
            // The root cgroup has no member processes (the session is in a
            // child), so controllers can be enabled for its children.
            let mut enabled = Vec::new();
            for c in &controllers {
                let line = format!("+{c}\n");
                if fs::write(root.join("cgroup.subtree_control"), line).is_ok() {
                    enabled.push(c.clone());
                }
            }
            if enabled.is_empty() {
                let _ = move_self_to(&parent);
                remove_cgroup_tree(&root);
                last_err = format!("cannot enable controllers in {}", root.display());
                continue;
            }
            // Android libprocessgroup v2 groups live under top-level
            // system/ and apps/ directories (created by init on a device).
            // Enable the same controllers for their child cgroups.
            for top in ["system", "apps"] {
                let dir = root.join(top);
                if let Err(e) = fs::create_dir(&dir) {
                    let _ = move_self_to(&parent);
                    remove_cgroup_tree(&root);
                    last_err = format!("create {}: {e}", dir.display());
                    enabled.clear();
                    break;
                }
                let subtree = dir.join("cgroup.subtree_control");
                for c in &controllers {
                    let _ = fs::write(
                        &subtree,
                        format!(
                            "+{c}
"
                        ),
                    );
                }
            }
            if enabled.is_empty() {
                continue;
            }
            return Ok(Self {
                root,
                session,
                original: current,
            });
        }
        Err(format!("delegated cgroup setup failed: {last_err}"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cleanup(&self) {
        // Leave the session cgroup before removing it, then remove any empty
        // per-UID/process children left by Android libprocessgroup.
        let _ = move_self_to(&self.original);
        let _ = fs::remove_dir(&self.session);
        remove_cgroup_tree(&self.root);
    }
}

impl Drop for DelegatedCgroup {
    fn drop(&mut self) {
        self.cleanup();
    }
}
