use crate::config::ResolvedConfig;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct RuntimeLayout {
    pub bundle_dir: PathBuf,
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub state_dir: PathBuf,
    pub run_dir: PathBuf,
}

impl RuntimeLayout {
    pub fn from_config(cfg: &ResolvedConfig) -> Self {
        Self {
            bundle_dir: cfg.bundle_dir.clone(),
            data_dir: cfg.data_dir.clone(),
            logs_dir: cfg.logs_dir.clone(),
            state_dir: cfg.state_dir.clone(),
            run_dir: cfg.run_dir.clone(),
        }
    }

    pub fn rootfs_dir(&self) -> PathBuf {
        self.run_dir.join("rootfs")
    }
    pub fn socket_path(&self) -> PathBuf {
        self.run_dir.join("droidlayerd.sock")
    }
    pub fn pid_path(&self) -> PathBuf {
        self.run_dir.join("droidlayerd.pid")
    }
    pub fn lock_path(&self) -> PathBuf {
        self.run_dir.join("droidlayerd.lock")
    }
    pub fn daemon_log(&self) -> PathBuf {
        self.logs_dir.join("droidlayerd.log")
    }
    pub fn session_log(&self) -> PathBuf {
        self.logs_dir.join("session.log")
    }
    pub fn state_file(&self) -> PathBuf {
        self.state_dir.join("state.json")
    }
    /// Host directory with the published host network description, bind-mounted
    /// read-only into the sandbox at /run/droidlayer-net.
    pub fn network_dir(&self) -> PathBuf {
        self.run_dir.join("net")
    }

    pub fn ensure(&self) -> Result<(), String> {
        let uid = unsafe { libc::geteuid() };
        for (dir, mode) in [
            (&self.data_dir, 0o755),
            (&self.logs_dir, 0o750),
            (&self.state_dir, 0o750),
            (&self.run_dir, 0o700),
        ] {
            fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
            let md = fs::metadata(dir).map_err(|e| format!("stat {}: {e}", dir.display()))?;
            use std::os::unix::fs::MetadataExt;
            if md.uid() != uid {
                return Err(format!(
                    "runtime directory {} is owned by uid {}, expected uid {}",
                    dir.display(),
                    md.uid(),
                    uid
                ));
            }
            if !md.is_dir() {
                return Err(format!("{} is not a directory", dir.display()));
            }
            fs::set_permissions(dir, fs::Permissions::from_mode(mode))
                .map_err(|e| format!("chmod {}: {e}", dir.display()))?;
        }
        fs::create_dir_all(self.rootfs_dir())
            .map_err(|e| format!("create {}: {e}", self.rootfs_dir().display()))?;
        fs::set_permissions(self.rootfs_dir(), fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("chmod rootfs dir: {e}"))?;
        fs::create_dir_all(self.network_dir())
            .map_err(|e| format!("create {}: {e}", self.network_dir().display()))?;
        fs::set_permissions(self.network_dir(), fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod network dir: {e}"))?;
        Ok(())
    }

    pub fn write_state(&self, value: &serde_json::Value) -> Result<(), String> {
        let tmp = self
            .state_dir
            .join(format!("state.json.tmp.{}", std::process::id()));
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("open {}: {e}", tmp.display()))?;
        let data = serde_json::to_vec_pretty(value).map_err(|e| format!("serialize state: {e}"))?;
        f.write_all(&data)
            .map_err(|e| format!("write state: {e}"))?;
        f.sync_all().ok();
        fs::rename(&tmp, self.state_file()).map_err(|e| format!("rename state file: {e}"))?;
        Ok(())
    }
}

/// Single-instance lock held for the lifetime of droidlayerd.
pub struct InstanceLock {
    file: fs::File,
}

impl InstanceLock {
    pub fn acquire(run_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(run_dir).map_err(|e| format!("create run dir: {e}"))?;
        let path = run_dir.join("droidlayerd.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("open lock {}: {e}", path.display()))?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            return Err(format!(
                "another droidlayerd instance holds {} ({})",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self { file })
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}
