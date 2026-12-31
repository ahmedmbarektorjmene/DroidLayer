//! Host desktop shortcut integration for installed Android applications.
//!
//! Each installed package with a launcher activity gets one managed XDG
//! desktop entry under $XDG_DATA_HOME/applications (or ~/.local/share/
//! applications). The entry launches the app through the `droidlayer` CLI and is
//! rewritten on package update and removed on package uninstall.

use crate::apk::ApkInfo;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FALLBACK_ICON: &str = "application-x-executable";
const ENTRY_PREFIX: &str = "droidlayer-";
const CATEGORY_ICON_DARK_SVG: &[u8] =
    include_bytes!("../../../assets/DroidLayer-ApplicationsMenuCategory-dark.svg");
const CATEGORY_ICON_LIGHT_SVG: &[u8] =
    include_bytes!("../../../assets/DroidLayer-ApplicationsMenuCategory-light.svg");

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
                if p.is_absolute() { p } else { home_data_dir()? }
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

    pub fn icons_dir(&self) -> PathBuf {
        self.data_home
            .join("icons")
            .join("hicolor")
            .join("256x256")
            .join("apps")
    }

    pub fn icon_path(&self, package: &str, extension: &str) -> PathBuf {
        self.icons_dir()
            .join(format!("{ENTRY_PREFIX}{package}.{extension}"))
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

fn is_default_config_path(config_path: &Path) -> bool {
    let default = crate::config::default_config_path();
    if config_path == default {
        return true;
    }
    match (fs::canonicalize(config_path), fs::canonicalize(&default)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn build_command(executable: &Path, config_path: &Path, command_args: &[&str]) -> String {
    let mut args: Vec<String> = vec![executable.display().to_string()];
    if !is_default_config_path(config_path) {
        args.push("--config".to_string());
        args.push(config_path.display().to_string());
    }
    args.extend(command_args.iter().map(|arg| (*arg).to_string()));
    args.iter()
        .map(|a| quote_exec_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_exec(
    executable: &Path,
    config_path: &Path,
    package: &str,
    activity: Option<&str>,
) -> String {
    let mut args = vec!["launch", package];
    if let Some(activity) = activity {
        args.push(activity);
    }
    build_command(executable, config_path, &args)
}

/// Resolve the `droidlayer` CLI executable installed next to `droidlayerd`, falling
/// back to PATH. The daemon must not point desktop shortcuts at itself.
pub fn resolve_cli_executable(daemon_exe: &Path) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(env_bin) = env::var_os("DROIDLAYER_CLI_BIN").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(env_bin));
    }
    if let Some(dir) = daemon_exe.parent() {
        candidates.push(dir.join("droidlayer"));
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            candidates.push(dir.join("droidlayer"));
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
    Err("cannot find the droidlayer CLI executable next to droidlayerd or in PATH".into())
}

pub fn render_entry(
    info: &ApkInfo,
    config_path: &Path,
    executable: &Path,
    icon: Option<&Path>,
    uninstallable: bool,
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
    let comment = escape_desktop_value(&format!("Launch {} with DroidLayer", info.package_name));
    let mut entry = String::new();
    entry.push_str("[Desktop Entry]\n");
    entry.push_str("Type=Application\n");
    entry.push_str("Version=1.0\n");
    entry.push_str(&format!("Name={name}\n"));
    entry.push_str(&format!("Comment={comment}\n"));
    entry.push_str(&format!("Exec={exec}\n"));
    match icon {
        Some(icon) => entry.push_str(&format!(
            "Icon={}\n",
            escape_desktop_value(&icon.display().to_string())
        )),
        None => entry.push_str(&format!("Icon={FALLBACK_ICON}\n")),
    }
    entry.push_str("Terminal=false\n");
    entry.push_str("Categories=droidlayer;\n");
    entry.push_str("StartupNotify=true\n");
    entry.push_str("X-DroidLayer-Managed=true\n");
    entry.push_str(&format!(
        "X-DroidLayer-Package={}\n",
        escape_desktop_value(&info.package_name)
    ));
    if let Some(activity) = activity {
        entry.push_str(&format!(
            "X-DroidLayer-Activity={}\n",
            escape_desktop_value(activity)
        ));
    }
    if uninstallable {
        let uninstall_exec =
            build_command(executable, config_path, &["uninstall", &info.package_name]);
        let uninstall_keep_exec = build_command(
            executable,
            config_path,
            &["uninstall", "--keep-data", &info.package_name],
        );
        entry.push_str("Actions=Uninstall;UninstallKeepData;\n");
        entry.push_str("\n[Desktop Action Uninstall]\n");
        entry.push_str("Name=Uninstall\n");
        entry.push_str(&format!("Exec={uninstall_exec}\n"));
        entry.push_str("\n[Desktop Action UninstallKeepData]\n");
        entry.push_str("Name=Uninstall and keep data\n");
        entry.push_str(&format!("Exec={uninstall_keep_exec}\n"));
    }
    Ok(entry)
}

fn write_bytes_atomic(path: &Path, content: &[u8]) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("droidlayer.tmp"),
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
        file.write_all(content)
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

fn write_entry_atomic(path: &Path, content: &str) -> Result<(), String> {
    write_bytes_atomic(path, content.as_bytes())
}

const ICON_EXTENSIONS: [&str; 4] = ["png", "webp", "jpg", "jpeg"];

fn icon_extension(entry: &str) -> Option<&'static str> {
    let lower = entry.to_ascii_lowercase();
    if lower.ends_with(".png") {
        Some("png")
    } else if lower.ends_with(".webp") {
        Some("webp")
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("jpg")
    } else {
        None
    }
}

fn icon_bytes_valid(bytes: &[u8], extension: &str) -> bool {
    match extension {
        "png" => bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "jpg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

fn read_apk_entry(apk_path: &Path, entry: &str) -> Result<Vec<u8>, String> {
    let file = File::open(apk_path).map_err(|e| format!("open APK {}: {e}", apk_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("read APK {}: {e}", apk_path.display()))?;
    let mut member = archive
        .by_name(entry)
        .map_err(|e| format!("APK entry {entry}: {e}"))?;
    let limit = 8 * 1024 * 1024u64;
    let mut bytes = Vec::new();
    member
        .by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read APK entry {entry}: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("APK icon entry {entry} exceeds {limit} bytes"));
    }
    Ok(bytes)
}

fn remove_icon_files(paths: &DesktopPaths, package: &str) -> Result<bool, String> {
    let mut removed = false;
    for extension in ICON_EXTENSIONS {
        let path = paths.icon_path(package, extension);
        match fs::remove_file(&path) {
            Ok(()) => removed = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove {}: {e}", path.display())),
        }
    }
    Ok(removed)
}

/// Extract the APK's best raster application icon into the user's XDG icon
/// directory. Returns None and removes stale managed icons when the APK has no
/// usable raster icon, in which case the desktop entry uses a theme fallback.
fn sync_icon_at(paths: &DesktopPaths, info: &ApkInfo) -> Result<Option<PathBuf>, String> {
    validate_package_name(&info.package_name)?;
    let Some(entry) = info.application_icon.as_deref() else {
        remove_icon_files(paths, &info.package_name)?;
        return Ok(None);
    };
    let Some(extension) = icon_extension(entry) else {
        remove_icon_files(paths, &info.package_name)?;
        return Ok(None);
    };
    let bytes = match read_apk_entry(Path::new(&info.path), entry) {
        Ok(bytes) if icon_bytes_valid(&bytes, extension) => bytes,
        _ => {
            remove_icon_files(paths, &info.package_name)?;
            return Ok(None);
        }
    };
    let target = paths.icon_path(&info.package_name, extension);
    if fs::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
        write_bytes_atomic(&target, &bytes)?;
    }
    for other in ICON_EXTENSIONS {
        if other == extension {
            continue;
        }
        let stale = paths.icon_path(&info.package_name, other);
        match fs::remove_file(&stale) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove {}: {e}", stale.display())),
        }
    }
    Ok(Some(target))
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
        let icon_removed = remove_icon_files(paths, &info.package_name)?;
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("remove {}: {e}", path.display()))?;
            return Ok(ShortcutOutcome::Removed(path));
        }
        return Ok(if icon_removed {
            ShortcutOutcome::Removed(paths.icon_path(&info.package_name, "png"))
        } else {
            ShortcutOutcome::Absent
        });
    }
    let icon = sync_icon_at(paths, info)?;
    let content = render_entry(info, config_path, executable, icon.as_deref(), true)?;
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

fn unescape_desktop_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('s') => out.push(' '),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn parse_desktop_entry_name(content: &str) -> Option<String> {
    let mut in_entry = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Name=") {
            let name = unescape_desktop_value(rest);
            if !name.trim().is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// Read the display name from the managed desktop entry for an installed
/// package. Returns Ok(None) when no managed entry exists.
pub fn installed_app_title(package: &str) -> Result<Option<String>, String> {
    validate_package_name(package)?;
    let paths = DesktopPaths::from_env()?;
    let path = paths.entry_path(package);
    match fs::read_to_string(&path) {
        Ok(content) => Ok(parse_desktop_entry_name(&content)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("read {}: {e}", path.display())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestAppInfo {
    pub package_name: String,
    pub application_label: Option<String>,
    pub launcher_activity: Option<String>,
    pub uninstallable: bool,
}

impl DesktopPaths {
    pub fn desktop_directories_dir(&self) -> PathBuf {
        self.data_home.join("desktop-directories")
    }

    pub fn category_directory_path(&self) -> PathBuf {
        self.desktop_directories_dir()
            .join(format!("{ENTRY_PREFIX}category.directory"))
    }

    pub fn category_icon_path(&self, variant: &str) -> PathBuf {
        self.data_home
            .join("icons")
            .join("hicolor")
            .join("scalable")
            .join("apps")
            .join(format!("{ENTRY_PREFIX}category-{variant}.svg"))
    }

    pub fn category_menu_path(&self) -> PathBuf {
        config_home_dir()
            .join("menus")
            .join("applications-merged")
            .join("droidlayer.menu")
    }
}

fn config_home_dir() -> PathBuf {
    match env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|h| PathBuf::from(h).join(".config"))
            .unwrap_or_else(|| PathBuf::from(".config")),
    }
}

fn parse_kde_color(raw: &str) -> Option<(u8, u8, u8)> {
    let value = raw.trim();
    if let Some(hex) = value.strip_prefix('#') {
        let parse_pair = |s: &str| u8::from_str_radix(s, 16).ok();
        return match hex.len() {
            6 => Some((
                parse_pair(&hex[0..2])?,
                parse_pair(&hex[2..4])?,
                parse_pair(&hex[4..6])?,
            )),
            8 => Some((
                parse_pair(&hex[2..4])?,
                parse_pair(&hex[4..6])?,
                parse_pair(&hex[6..8])?,
            )),
            _ => None,
        };
    }
    let mut parts = value.split(',').map(str::trim);
    let r = parts.next()?.parse::<u8>().ok()?;
    let g = parts.next()?.parse::<u8>().ok()?;
    let b = parts.next()?.parse::<u8>().ok()?;
    Some((r, g, b))
}

fn category_glyph_variant_for_kdeglobals(path: &Path) -> &'static str {
    let Ok(content) = fs::read_to_string(path) else {
        return "dark";
    };
    let mut section = "";
    let mut background = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = &line[1..line.len() - 1];
            continue;
        }
        if section == "Colors:Window" {
            if let Some(value) = line.strip_prefix("BackgroundNormal=") {
                background = parse_kde_color(value);
            }
        }
    }
    match background {
        Some((r, g, b)) => {
            let luminance = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
            if luminance < 128.0 { "light" } else { "dark" }
        }
        None => "dark",
    }
}

fn ensure_category_icons(paths: &DesktopPaths) -> Result<(), String> {
    for (variant, bytes) in [
        ("dark", CATEGORY_ICON_DARK_SVG),
        ("light", CATEGORY_ICON_LIGHT_SVG),
    ] {
        let target = paths.category_icon_path(variant);
        if fs::read(&target).ok().as_deref() != Some(bytes) {
            write_bytes_atomic(&target, bytes)?;
        }
    }
    Ok(())
}

fn ensure_category_definition(paths: &DesktopPaths) -> Result<(), String> {
    ensure_category_icons(paths)?;
    let variant = category_glyph_variant_for_kdeglobals(&config_home_dir().join("kdeglobals"));
    let icon_name = format!("{ENTRY_PREFIX}category-{variant}");
    let directory = paths.category_directory_path();
    let directory_entry = format!(
        "[Desktop Entry]\nType=Directory\nName=droidlayer\nIcon={icon_name}\nComment=Android applications installed in DroidLayer\n"
    );
    if fs::read_to_string(&directory).ok().as_deref() != Some(directory_entry.as_str()) {
        write_entry_atomic(&directory, &directory_entry)?;
    }
    let menu = paths.category_menu_path();
    let menu_entry = "<!DOCTYPE Menu PUBLIC '-//freedesktop//DTD Menu 1.0//EN' 'http://www.freedesktop.org/standards/menu-spec/menu-1.0.dtd'>\n<Menu>\n <Name>droidlayer</Name>\n <Directory>droidlayer-category.directory</Directory>\n <Include>\n  <Category>droidlayer</Category>\n </Include>\n</Menu>\n";
    if fs::read_to_string(&menu).ok().as_deref() != Some(menu_entry) {
        write_entry_atomic(&menu, menu_entry)?;
    }
    if let Some(menus_dir) = menu.parent().and_then(Path::parent) {
        let kmenuedit = menus_dir.join("applications-kmenuedit.menu");
        if let Ok(existing) = fs::read_to_string(&kmenuedit) {
            let mut updated = existing.clone();
            if !updated.contains("<Name>droidlayer</Name>") {
                if let Some(idx) = updated.rfind("</Menu>") {
                    let mut with_menu = String::with_capacity(updated.len() + 256);
                    with_menu.push_str(&updated[..idx]);
                    with_menu.push_str(" <Menu>\n  <Name>droidlayer</Name>\n  <Directory>droidlayer-category.directory</Directory>\n  <Include>\n   <Category>droidlayer</Category>\n  </Include>\n </Menu>\n");
                    with_menu.push_str(&updated[idx..]);
                    updated = with_menu;
                }
            }
            let exclude_marker = "<Category>droidlayer</Category>\n </Exclude>";
            if !updated.contains(exclude_marker) {
                if let Some(idx) = updated.find("<Menu>\n") {
                    let insert_at = idx + "<Menu>\n".len();
                    let block = " <Exclude>\n  <Category>droidlayer</Category>\n </Exclude>\n";
                    let mut with_exclude = String::with_capacity(updated.len() + block.len());
                    with_exclude.push_str(&updated[..insert_at]);
                    with_exclude.push_str(block);
                    with_exclude.push_str(&updated[insert_at..]);
                    updated = with_exclude;
                }
            }
            if updated != existing {
                write_entry_atomic(&kmenuedit, &updated)?;
            }
        }
    }
    Ok(())
}

fn existing_icon(paths: &DesktopPaths, package: &str) -> Option<PathBuf> {
    ICON_EXTENSIONS.into_iter().find_map(|extension| {
        let candidate = paths.icon_path(package, extension);
        if candidate.is_file() {
            Some(candidate)
        } else {
            None
        }
    })
}

fn sync_guest_icon(
    paths: &DesktopPaths,
    package: &str,
    guest_icons_dir: &Path,
) -> Result<Option<PathBuf>, String> {
    let source = guest_icons_dir.join(format!("{package}.png"));
    let bytes = match fs::read(&source) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read {}: {e}", source.display())),
    };
    if !icon_bytes_valid(&bytes, "png") {
        return Ok(None);
    }
    let target = paths.icon_path(package, "png");
    if fs::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
        write_bytes_atomic(&target, &bytes)?;
    }
    for other in ICON_EXTENSIONS {
        if other == "png" {
            continue;
        }
        let stale = paths.icon_path(package, other);
        match fs::remove_file(&stale) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove {}: {e}", stale.display())),
        }
    }
    Ok(Some(target))
}

fn sync_guest_app_at(
    paths: &DesktopPaths,
    app: &GuestAppInfo,
    config_path: &Path,
    executable: &Path,
    guest_icons_dir: &Path,
) -> Result<ShortcutOutcome, String> {
    validate_package_name(&app.package_name)?;
    let activity = app
        .launcher_activity
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if activity.is_none() {
        return remove_app_at(paths, &app.package_name);
    }
    let path = paths.entry_path(&app.package_name);
    let info = ApkInfo {
        path: String::new(),
        size_bytes: 0,
        sha256: String::new(),
        package_name: app.package_name.clone(),
        version_code: None,
        version_name: None,
        application_label: app
            .application_label
            .clone()
            .filter(|s| !s.trim().is_empty()),
        application_icon: None,
        min_sdk: None,
        target_sdk: None,
        permissions: Vec::new(),
        native_abis: Vec::new(),
        native_libs: Vec::new(),
        selected_abi: None,
        activities: Vec::new(),
        launcher_activity: activity.map(ToOwned::to_owned),
        is_split: false,
        split_name: None,
        requires_splits: false,
        signature_schemes: Vec::new(),
        extract_native_libs: None,
    };
    let icon = match sync_guest_icon(paths, &app.package_name, guest_icons_dir)? {
        Some(path) => Some(path),
        None => existing_icon(paths, &app.package_name),
    };
    let content = render_entry(
        &info,
        config_path,
        executable,
        icon.as_deref(),
        app.uninstallable,
    )?;
    match fs::read_to_string(&path) {
        Ok(existing) if existing == content => Ok(ShortcutOutcome::Unchanged(path)),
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

/// Synchronize managed desktop shortcuts with the complete set of launcher
/// applications currently installed inside Android. This includes system and
/// package-manager-installed apps that were not installed through the CLI.
pub fn sync_guest_apps(
    apps: &[GuestAppInfo],
    config_path: &Path,
    executable: &Path,
    guest_icons_dir: &Path,
) -> Result<Vec<ShortcutOutcome>, String> {
    let paths = DesktopPaths::from_env()?;
    ensure_category_definition(&paths)?;
    let mut outcomes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for app in apps {
        if !seen.insert(app.package_name.clone()) {
            continue;
        }
        outcomes.push(sync_guest_app_at(
            &paths,
            app,
            config_path,
            executable,
            guest_icons_dir,
        )?);
    }
    let dir = paths.applications_dir();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(rest) = name.strip_prefix(ENTRY_PREFIX) else {
                continue;
            };
            let Some(package) = rest.strip_suffix(".desktop") else {
                continue;
            };
            if seen.contains(package) {
                continue;
            }
            if validate_package_name(package).is_ok() {
                outcomes.push(remove_app_at(&paths, package)?);
            }
        }
    }
    Ok(outcomes)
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
    let entry_removed = match fs::remove_file(&path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(format!("remove {}: {e}", path.display())),
    };
    let icon_removed = remove_icon_files(paths, package)?;
    if entry_removed {
        Ok(ShortcutOutcome::Removed(path))
    } else if icon_removed {
        Ok(ShortcutOutcome::Removed(paths.icon_path(package, "png")))
    } else {
        Ok(ShortcutOutcome::Absent)
    }
}

/// Delete the managed desktop shortcut for an uninstalled package.
pub fn remove_app(package: &str) -> Result<ShortcutOutcome, String> {
    let paths = DesktopPaths::from_env()?;
    remove_app_at(&paths, package)
}

/// Refresh desktop-environment caches after managed shortcuts or icons change
/// so newly installed or reinstalled applications appear with their icon and
/// without waiting for a session-wide menu rebuild.
pub fn refresh_desktop_caches() {
    let _ = Command::new("kbuildsycoca6")
        .arg("--noincremental")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Ok(paths) = DesktopPaths::from_env() {
        let icons = paths.data_home.join("icons").join("hicolor");
        if icons.is_dir() {
            let _ = Command::new("gtk-update-icon-cache")
                .arg("-f")
                .arg("-t")
                .arg(&icons)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_paths() -> DesktopPaths {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        DesktopPaths {
            data_home: env::temp_dir().join(format!(
                "droidlayer-desktop-test-{}-{n}",
                std::process::id()
            )),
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
            application_icon: None,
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
            Path::new("/opt/droidlayer/bin/droidlayer"),
            None,
            true,
        )
        .unwrap();
        assert!(entry.contains("Name=Example App\n"));
        assert!(entry.contains("Exec=/opt/droidlayer/bin/droidlayer --config \"/home/user/My Config/config.toml\" launch com.example.app com.example.app.MainActivity\n"));
        assert!(entry.contains("X-DroidLayer-Package=com.example.app\n"));
        assert!(entry.contains("Icon=application-x-executable\n"));
        assert!(entry.contains("X-DroidLayer-Activity=com.example.app.MainActivity\n"));
        assert!(entry.contains("Actions=Uninstall;UninstallKeepData;\n"));
        assert!(entry.contains("[Desktop Action Uninstall]\nName=Uninstall\nExec=/opt/droidlayer/bin/droidlayer --config \"/home/user/My Config/config.toml\" uninstall com.example.app\n"));
        assert!(entry.contains("[Desktop Action UninstallKeepData]\nName=Uninstall and keep data\nExec=/opt/droidlayer/bin/droidlayer --config \"/home/user/My Config/config.toml\" uninstall --keep-data com.example.app\n"));
        let with_icon = render_entry(
            &info,
            Path::new("/tmp/config.toml"),
            Path::new("/opt/droidlayer/bin/droidlayer"),
            Some(Path::new(
                "/home/user/.local/share/icons/droidlayer-app.png",
            )),
            true,
        )
        .unwrap();
        assert!(with_icon.contains("Icon=/home/user/.local/share/icons/droidlayer-app.png\n"));
        let system_entry = render_entry(
            &info,
            Path::new("/tmp/config.toml"),
            Path::new("/opt/droidlayer/bin/droidlayer"),
            None,
            false,
        )
        .unwrap();
        assert!(!system_entry.contains("Actions="));
        assert!(!system_entry.contains("[Desktop Action"));
        assert!(!system_entry.contains("uninstall"));

        let default_config = crate::config::default_config_path();
        let default_entry = render_entry(
            &info,
            &default_config,
            Path::new("/opt/droidlayer/bin/droidlayer"),
            None,
            true,
        )
        .unwrap();
        assert!(default_entry.contains(
            "Exec=/opt/droidlayer/bin/droidlayer launch com.example.app com.example.app.MainActivity\n"
        ));
        assert!(!default_entry.contains("--config"));
    }

    #[test]
    fn add_update_unchanged_remove_lifecycle() {
        let paths = temp_paths();
        let config = Path::new("/tmp/droidlayer/config.toml");
        let exe = Path::new("/usr/local/bin/droidlayer");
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

        let icon = paths.icon_path(&info.package_name, "png");
        fs::create_dir_all(icon.parent().unwrap()).unwrap();
        fs::write(&icon, b"icon").unwrap();
        let removed = remove_app_at(&paths, &info.package_name).unwrap();
        assert!(matches!(removed, ShortcutOutcome::Removed(_)));
        assert!(!path.exists());
        assert!(!icon.exists());
        let absent = remove_app_at(&paths, &info.package_name).unwrap();
        assert_eq!(absent, ShortcutOutcome::Absent);
        let _ = fs::remove_dir_all(&paths.data_home);
    }

    #[test]
    fn removes_stale_shortcut_when_launcher_activity_is_gone() {
        let paths = temp_paths();
        let config = Path::new("/tmp/droidlayer/config.toml");
        let exe = Path::new("/usr/local/bin/droidlayer");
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
    fn extracts_apk_icon_and_removes_it_on_uninstall() {
        let paths = temp_paths();
        fs::create_dir_all(&paths.data_home).unwrap();
        let apk = paths.data_home.join("icon-app.apk");
        let png = b"\x89PNG\r\n\x1a\nicon-bytes";
        {
            let file = File::create(&apk).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("res/icon.png", opts).unwrap();
            zw.write_all(png).unwrap();
            zw.finish().unwrap();
        }
        let config = Path::new("/tmp/droidlayer/config.toml");
        let exe = Path::new("/usr/local/bin/droidlayer");
        let mut info = sample_info();
        info.path = apk.display().to_string();
        info.application_icon = Some("res/icon.png".into());

        let added = sync_installed_app_at(&paths, &info, config, exe).unwrap();
        assert!(matches!(added, ShortcutOutcome::Added(_)));
        let icon = paths.icon_path(&info.package_name, "png");
        assert_eq!(fs::read(&icon).unwrap(), png);
        let entry = fs::read_to_string(paths.entry_path(&info.package_name)).unwrap();
        assert!(entry.contains(&format!("Icon={}\n", icon.display())));

        let removed = remove_app_at(&paths, &info.package_name).unwrap();
        assert!(matches!(removed, ShortcutOutcome::Removed(_)));
        assert!(!icon.exists());
        let _ = fs::remove_dir_all(&paths.data_home);
    }

    #[test]
    fn syncs_guest_apps_including_system_apps_and_removes_stale() {
        let paths = temp_paths();
        let config = Path::new("/tmp/droidlayer/config.toml");
        let exe = Path::new("/usr/local/bin/droidlayer");
        let mut info = sample_info();
        info.package_name = "com.stale.app".into();
        sync_installed_app_at(&paths, &info, config, exe).unwrap();
        let apps = vec![
            GuestAppInfo {
                package_name: "com.android.settings".into(),
                application_label: Some("Settings".into()),
                launcher_activity: Some("com.android.settings/.Settings".into()),
                uninstallable: false,
            },
            GuestAppInfo {
                package_name: "com.example.app".into(),
                application_label: Some("Example App".into()),
                launcher_activity: Some("com.example.app/.Main".into()),
                uninstallable: true,
            },
        ];
        // Use a temporary HOME so category menu files do not touch the user config.
        let fake_home = paths.data_home.join("home");
        fs::create_dir_all(&fake_home).unwrap();
        unsafe {
            env::set_var("HOME", &fake_home);
            env::set_var("XDG_DATA_HOME", &paths.data_home);
            env::remove_var("XDG_CONFIG_HOME");
        }
        let icons = paths.data_home.join("guest-icons");
        fs::create_dir_all(&icons).unwrap();
        fs::write(
            icons.join("com.example.app.png"),
            b"\x89PNG\r\n\x1a\nicon-bytes",
        )
        .unwrap();
        let outcomes = sync_guest_apps(&apps, config, exe, &icons).unwrap();
        assert!(
            outcomes
                .iter()
                .any(|o| matches!(o, ShortcutOutcome::Added(_)))
        );
        let settings = fs::read_to_string(paths.entry_path("com.android.settings")).unwrap();
        assert!(settings.contains("Name=Settings\n"));
        assert!(settings.contains("Categories=droidlayer;\n"));
        assert!(!settings.contains("Actions="));
        let example = fs::read_to_string(paths.entry_path("com.example.app")).unwrap();
        assert!(example.contains("Actions=Uninstall;UninstallKeepData;\n"));
        assert!(paths.category_directory_path().is_file());
        assert!(paths.category_menu_path().is_file());
        let category = fs::read_to_string(paths.category_directory_path()).unwrap();
        assert!(category.contains("Icon=droidlayer-category-dark\n"));
        assert_eq!(
            fs::read(paths.category_icon_path("dark")).unwrap(),
            CATEGORY_ICON_DARK_SVG
        );
        assert_eq!(
            fs::read(paths.category_icon_path("light")).unwrap(),
            CATEGORY_ICON_LIGHT_SVG
        );
        assert!(!paths.entry_path("com.stale.app").exists());
        let _ = fs::remove_dir_all(&paths.data_home);
    }

    #[test]
    fn selects_category_icon_variant_from_kde_window_background() {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "droidlayer-desktop-kde-test-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let dark = dir.join("dark-kdeglobals");
        fs::write(
            &dark,
            "[Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNormal=252,252,252\n",
        )
        .unwrap();
        assert_eq!(category_glyph_variant_for_kdeglobals(&dark), "light");
        let light = dir.join("light-kdeglobals");
        fs::write(
            &light,
            "[Colors:Window]\nBackgroundNormal=#FCFCFC\nForegroundNormal=#232629\n",
        )
        .unwrap();
        assert_eq!(category_glyph_variant_for_kdeglobals(&light), "dark");
        assert_eq!(
            category_glyph_variant_for_kdeglobals(&dir.join("missing")),
            "dark"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_package_names_that_could_escape_applications_dir() {
        for bad in ["", "../evil", "com/example", "com..app", ".hidden", "-bad"] {
            assert!(validate_package_name(bad).is_err(), "accepted {bad:?}");
        }
        assert!(validate_package_name("com.example.droidlayertest").is_ok());
    }

    #[test]
    fn parses_managed_entry_display_name() {
        let entry =
            "[Desktop Entry]\nType=Application\nName=F-Droid\\sClassic\n[Other]\nName=Wrong\n";
        assert_eq!(
            parse_desktop_entry_name(entry).as_deref(),
            Some("F-Droid Classic")
        );
        assert_eq!(parse_desktop_entry_name("[Other]\nName=Wrong\n"), None);
    }
}
