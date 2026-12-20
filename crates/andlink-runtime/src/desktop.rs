//! Host desktop shortcut integration for installed Android applications.
//!
//! Each installed package with a launcher activity gets one managed XDG
//! desktop entry under $XDG_DATA_HOME/applications (or ~/.local/share/
//! applications). The entry launches the app through the `andlink` CLI and is
//! rewritten on package update and removed on package uninstall.

use crate::apk::ApkInfo;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const FALLBACK_ICON: &str = "application-x-executable";
const ENTRY_PREFIX: &str = "andlink-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutOutcome {
    Added(PathBuf),
    Updated(PathBuf),
    Unchanged(PathBuf),
    Removed(PathBuf),
    Absent,
}

impl ShortcutOutcome {
    pub fn path(&self) -> Option<&Path> {
        match self {
            ShortcutOutcome::Added(p)
            | ShortcutOutcome::Updated(p)
            | ShortcutOutcome::Unchanged(p)
            | ShortcutOutcome::Removed(p) => Some(p),
            ShortcutOutcome::Absent => None,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            ShortcutOutcome::Added(p) => format!("desktop shortcut added: {}", p.display()),
            ShortcutOutcome::Updated(p) => format!("desktop shortcut updated: {}", p.display()),
            ShortcutOutcome::Unchanged(p) => {
                format!("desktop shortcut unchanged: {}", p.display())
            }
            ShortcutOutcome::Removed(p) => format!("desktop shortcut removed: {}", p.display()),
            ShortcutOutcome::Absent => "no desktop shortcut present".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DesktopPaths {
    pub data_home: PathBuf,
}

impl DesktopPaths {
    pub fn from_env() -> Result<Self, String> {
        let data_home = match env::var_os("XDG_DATA_HOME") {
            Some(v) if !v.is_empty() => {
                let p = PathBuf::from(v);
                if p.is_absolute() {
                    p
                } else {
                    home_data_dir()?
                }
            }
            _ => home_data_dir()?,
        };
        Ok(Self { data_home })
    }

    pub fn applications_dir(&self) -> PathBuf {
        self.data_home.join("applications")
    }

    pub fn entry_path(&self, package: &str) -> PathBuf {
        self.applications_dir()
            .join(format!("{ENTRY_PREFIX}{package}.desktop"))
    }
}

fn home_data_dir() -> Result<PathBuf, String> {
    let home = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "neither XDG_DATA_HOME nor HOME is set".to_string())?;
    Ok(PathBuf::from(home).join(".local").join("share"))
}

/// Package names are used as desktop-entry file names, so keep this validation
/// strict and shared with control-request handling.
pub fn validate_package_name(package: &str) -> Result<(), String> {
    if package.is_empty() || package.len() > 255 {
        return Err("package name must be 1..255 characters".into());
    }
    for segment in package.split('.') {
        if segment.is_empty() || segment.len() > 64 {
            return Err(format!("invalid package name {package:?}"));
        }
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return Err(format!("invalid package name {package:?}"));
        };
        if !(first.is_ascii_alphabetic() || first == '_') {
            return Err(format!("invalid package name {package:?}"));
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("invalid package name {package:?}"));
        }
    }
    Ok(())
}

fn escape_desktop_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn quote_exec_arg(arg: &str) -> String {
    let escaped = arg.replace('%', "%%");
    let needs_quotes = escaped.is_empty()
        || escaped.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\''
                        | '\\'
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '$'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                        | '`'
                )
        });
    if !needs_quotes {
        return escaped;
    }
    let mut out = String::with_capacity(escaped.len() + 2);
    out.push('"');
    for c in escaped.chars() {
        if matches!(c, '"' | '\\' | '`' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn build_exec(
    executable: &Path,
    config_path: &Path,
    package: &str,
    activity: Option<&str>,
) -> String {
    let mut args: Vec<String> = vec![
        executable.display().to_string(),
        "--config".to_string(),
        config_path.display().to_string(),
        "launch".to_string(),
        package.to_string(),
    ];
    if let Some(activity) = activity {
        args.push(activity.to_string());
    }
    args.iter()
        .map(|a| quote_exec_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolve the `andlink` CLI executable installed next to `andlinkd`, falling
/// back to PATH. The daemon must not point desktop shortcuts at itself.
pub fn resolve_cli_executable(daemon_exe: &Path) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(env_bin) = env::var_os("ANDLINK_CLI_BIN").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(env_bin));
    }
    if let Some(dir) = daemon_exe.parent() {
        candidates.push(dir.join("andlink"));
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            candidates.push(dir.join("andlink"));
        }
    }
    for candidate in candidates {
        let Ok(md) = fs::metadata(&candidate) else {
            continue;
        };
        if md.is_file() && md.permissions().mode() & 0o111 != 0 {
            return fs::canonicalize(&candidate)
                .map_err(|e| format!("resolve {}: {e}", candidate.display()));
        }
    }
    Err("cannot find the andlink CLI executable next to andlinkd or in PATH".into())
}

pub fn render_entry(
    info: &ApkInfo,
    config_path: &Path,
    executable: &Path,
) -> Result<String, String> {
    validate_package_name(&info.package_name)?;
    let name = info
        .application_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&info.package_name);
    let activity = info.launcher_activity.as_deref();
    let exec = build_exec(executable, config_path, &info.package_name, activity);
    let name = escape_desktop_value(name);
    let comment = escape_desktop_value(&format!("Launch {} with Android-Linux", info.package_name));
    let mut entry = String::new();
    entry.push_str("[Desktop Entry]\n");
    entry.push_str("Type=Application\n");
    entry.push_str("Version=1.0\n");
    entry.push_str(&format!("Name={name}\n"));
    entry.push_str(&format!("Comment={comment}\n"));
    entry.push_str(&format!("Exec={exec}\n"));
    entry.push_str(&format!("Icon={FALLBACK_ICON}\n"));
    entry.push_str("Terminal=false\n");
    entry.push_str("Categories=Utility;\n");
    entry.push_str("StartupNotify=true\n");
    entry.push_str("X-Andlink-Managed=true\n");
    entry.push_str(&format!(
        "X-Andlink-Package={}\n",
        escape_desktop_value(&info.package_name)
    ));
    if let Some(activity) = activity {
        entry.push_str(&format!(
            "X-Andlink-Activity={}\n",
            escape_desktop_value(activity)
        ));
    }
    Ok(entry)
}

fn write_entry_atomic(path: &Path, content: &str) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("desktop entry {} has no parent directory", path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("andlink.desktop"),
        std::process::id()
    );
    let tmp = dir.join(tmp_name);
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o644)
        .open(&tmp)
        .map_err(|e| format!("open {}: {e}", tmp.display()))?;
    let result = (|| -> Result<(), String> {
        file.write_all(content.as_bytes())
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
        fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn sync_installed_app_at(
    paths: &DesktopPaths,
    info: &ApkInfo,
    config_path: &Path,
    executable: &Path,
) -> Result<ShortcutOutcome, String> {
    validate_package_name(&info.package_name)?;
    let path = paths.entry_path(&info.package_name);
    if info.launcher_activity.is_none() {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("remove {}: {e}", path.display()))?;
            return Ok(ShortcutOutcome::Removed(path));
        }
        return Ok(ShortcutOutcome::Absent);
    }
    let content = render_entry(info, config_path, executable)?;
    match fs::read_to_string(&path) {
        Ok(existing) if existing == content => return Ok(ShortcutOutcome::Unchanged(path)),
        Ok(_) => {
            write_entry_atomic(&path, &content)?;
            Ok(ShortcutOutcome::Updated(path))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            write_entry_atomic(&path, &content)?;
            Ok(ShortcutOutcome::Added(path))
        }
        Err(e) => Err(format!("read {}: {e}", path.display())),
    }
}

/// Add or update the managed desktop shortcut for an installed package. If the
/// APK no longer declares a launcher activity, any stale shortcut is removed.
pub fn sync_installed_app(
    info: &ApkInfo,
    config_path: &Path,
    executable: &Path,
) -> Result<ShortcutOutcome, String> {
    let paths = DesktopPaths::from_env()?;
    sync_installed_app_at(&paths, info, config_path, executable)
}

fn remove_app_at(paths: &DesktopPaths, package: &str) -> Result<ShortcutOutcome, String> {
    validate_package_name(package)?;
    let path = paths.entry_path(package);
    match fs::remove_file(&path) {
        Ok(()) => Ok(ShortcutOutcome::Removed(path)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ShortcutOutcome::Absent),
        Err(e) => Err(format!("remove {}: {e}", path.display())),
    }
}

/// Delete the managed desktop shortcut for an uninstalled package.
pub fn remove_app(package: &str) -> Result<ShortcutOutcome, String> {
    let paths = DesktopPaths::from_env()?;
    remove_app_at(&paths, package)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_paths() -> DesktopPaths {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        DesktopPaths {
            data_home: env::temp_dir()
                .join(format!("andlink-desktop-test-{}-{n}", std::process::id())),
        }
    }

    fn sample_info() -> ApkInfo {
        ApkInfo {
            path: "/tmp/app.apk".into(),
            size_bytes: 1,
            sha256: "00".into(),
            package_name: "com.example.app".into(),
            version_code: Some(1),
            version_name: Some("1.0".into()),
            application_label: Some("Example App".into()),
            min_sdk: Some(28),
            target_sdk: Some(37),
            permissions: vec![],
            native_abis: vec![],
            native_libs: vec![],
            selected_abi: None,
            activities: vec![],
            launcher_activity: Some("com.example.app.MainActivity".into()),
            is_split: false,
            split_name: None,
            requires_splits: false,
            signature_schemes: vec!["v2".into()],
            extract_native_libs: None,
        }
    }

    #[test]
    fn renders_desktop_entry_with_safe_exec_quoting() {
        let info = sample_info();
        let entry = render_entry(
            &info,
            Path::new("/home/user/My Config/config.toml"),
            Path::new("/opt/andlink/bin/andlink"),
        )
        .unwrap();
        assert!(entry.contains("Name=Example App\n"));
        assert!(entry.contains("Exec=/opt/andlink/bin/andlink --config \"/home/user/My Config/config.toml\" launch com.example.app com.example.app.MainActivity\n"));
        assert!(entry.contains("X-Andlink-Package=com.example.app\n"));
        assert!(entry.contains("X-Andlink-Activity=com.example.app.MainActivity\n"));
    }

    #[test]
    fn add_update_unchanged_remove_lifecycle() {
        let paths = temp_paths();
        let config = Path::new("/tmp/andlink/config.toml");
        let exe = Path::new("/usr/local/bin/andlink");
        let mut info = sample_info();

        let added = sync_installed_app_at(&paths, &info, config, exe).unwrap();
        assert!(matches!(added, ShortcutOutcome::Added(_)));
        let path = paths.entry_path(&info.package_name);
        let first = fs::read_to_string(&path).unwrap();

        let unchanged = sync_installed_app_at(&paths, &info, config, exe).unwrap();
        assert!(matches!(unchanged, ShortcutOutcome::Unchanged(_)));

        info.application_label = Some("Renamed App".into());
        let updated = sync_installed_app_at(&paths, &info, config, exe).unwrap();
        assert!(matches!(updated, ShortcutOutcome::Updated(_)));
        let second = fs::read_to_string(&path).unwrap();
        assert_ne!(first, second);
        assert!(second.contains("Name=Renamed App\n"));

        let removed = remove_app_at(&paths, &info.package_name).unwrap();
        assert!(matches!(removed, ShortcutOutcome::Removed(_)));
        assert!(!path.exists());
        let absent = remove_app_at(&paths, &info.package_name).unwrap();
        assert_eq!(absent, ShortcutOutcome::Absent);
        let _ = fs::remove_dir_all(&paths.data_home);
    }

    #[test]
    fn removes_stale_shortcut_when_launcher_activity_is_gone() {
        let paths = temp_paths();
        let config = Path::new("/tmp/andlink/config.toml");
        let exe = Path::new("/usr/local/bin/andlink");
        let mut info = sample_info();
        assert!(matches!(
            sync_installed_app_at(&paths, &info, config, exe).unwrap(),
            ShortcutOutcome::Added(_)
        ));
        info.launcher_activity = None;
        let stale = sync_installed_app_at(&paths, &info, config, exe).unwrap();
        assert!(matches!(stale, ShortcutOutcome::Removed(_)));
        assert!(!paths.entry_path(&info.package_name).exists());
        let _ = fs::remove_dir_all(&paths.data_home);
    }

    #[test]
    fn rejects_package_names_that_could_escape_applications_dir() {
        for bad in ["", "../evil", "com/example", "com..app", ".hidden", "-bad"] {
            assert!(validate_package_name(bad).is_err(), "accepted {bad:?}");
        }
        assert!(validate_package_name("com.example.andlinktest").is_ok());
    }
}
