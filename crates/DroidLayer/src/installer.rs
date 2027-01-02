use droidlayer_runtime::bundle::Bundle;
use droidlayer_runtime::config::{
    ResolvedConfig, default_config_path, render_default_config_with_graphics,
};
use droidlayer_runtime::control::{ControlRequest, ControlResponse, send_request};
use droidlayer_runtime::layout::RuntimeLayout;
use flate2::read::GzDecoder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const REPO: &str = "ahmedmbarektorjmene/DroidLayer";
pub const IMAGE_ASSET: &str = "DroidLayer-android-17-x86_64.tar.gz";
pub const IMAGE_SHA_ASSET: &str = "DroidLayer-android-17-x86_64.tar.gz.sha256";
pub const RELEASES_API: &str =
    "https://api.github.com/repos/ahmedmbarektorjmene/DroidLayer/releases?per_page=30";

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

const GAPPS_SCRIPT: &str = include_str!("../../../android/install-gapps.sh");
const GAPPS_OVERLAY_XML: &[u8] = include_bytes!(
    "../../../packaging/gapps/overlay/product/etc/permissions/privapp-permissions-droidlayer-gapps.xml"
);

#[derive(Clone, Debug)]
pub struct ReleaseImage {
    pub tag: String,
    pub name: String,
    pub url: String,
    pub sha_url: Option<String>,
    pub size: u64,
    pub published: String,
}

impl ReleaseImage {
    pub fn label(&self) -> String {
        if self.published.is_empty() {
            self.tag.clone()
        } else {
            format!(
                "{}  ({})",
                self.tag,
                &self.published[..self.published.len().min(10)]
            )
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InstallOptions {
    pub gapps_archive: Option<PathBuf>,
    pub apksigner: Option<PathBuf>,
    pub graphics_enabled: bool,
    pub gpu_selector: Option<String>,
    pub source_tag: Option<String>,
    pub image_sha256: Option<String>,
    pub force_config: bool,
}

#[derive(Clone, Debug)]
pub struct InstallReport {
    pub image_dir: PathBuf,
    #[allow(dead_code)]
    pub config_path: PathBuf,
    pub source_tag: String,
    pub source_build: String,
    pub sha256: String,
    pub gapps: bool,
}

#[derive(Clone, Debug, Default)]
pub struct InstalledState {
    pub installed: bool,
    #[allow(dead_code)]
    pub bundle_dir: Option<PathBuf>,
    pub source_tag: Option<String>,
    pub source_build: Option<String>,
    pub gapps: bool,
    #[allow(dead_code)]
    pub data_dir: Option<PathBuf>,
}

pub fn data_home() -> PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(".local/share"),
    }
}

pub fn default_base_dir() -> PathBuf {
    data_home().join("droidlayer")
}

pub fn default_image_dir() -> PathBuf {
    default_base_dir().join("image")
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}", std::process::id(), nanos)
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1024 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    Ok(out)
}

fn fetch_text(url: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "3",
            "--connect-timeout",
            "20",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: DroidLayer",
            url,
        ])
        .output()
        .map_err(|e| format!("run curl: {e} (is curl installed?)"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("curl {url} failed: {}", err.trim()));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("invalid UTF-8 from {url}: {e}"))
}

pub fn fetch_releases() -> Result<Vec<ReleaseImage>, String> {
    let text = fetch_text(RELEASES_API)?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("parse GitHub releases: {e}"))?;
    let mut releases = Vec::new();
    for rel in value.as_array().into_iter().flatten() {
        if rel["draft"].as_bool() == Some(true) {
            continue;
        }
        let Some(tag) = rel["tag_name"].as_str() else {
            continue;
        };
        let assets = rel["assets"].as_array();
        let Some(assets) = assets else { continue };
        let Some(asset) = assets
            .iter()
            .find(|a| a["name"].as_str() == Some(IMAGE_ASSET))
        else {
            continue;
        };
        let Some(url) = asset["browser_download_url"].as_str() else {
            continue;
        };
        let sha_url = assets
            .iter()
            .find(|a| a["name"].as_str() == Some(IMAGE_SHA_ASSET))
            .and_then(|a| a["browser_download_url"].as_str())
            .map(str::to_string);
        releases.push(ReleaseImage {
            tag: tag.to_string(),
            name: IMAGE_ASSET.to_string(),
            url: url.to_string(),
            sha_url,
            size: asset["size"].as_u64().unwrap_or(0),
            published: rel["published_at"].as_str().unwrap_or("").to_string(),
        });
    }
    if releases.is_empty() {
        return Err(format!(
            "no GitHub release with {IMAGE_ASSET} was found for {REPO}"
        ));
    }
    Ok(releases)
}

pub fn download_release_image(
    release: &ReleaseImage,
    dest: &Path,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<String, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    progress(
        &format!("Downloading {} ({})", release.tag, release.name),
        0.0,
    );
    let mut child = Command::new("curl")
        .args([
            "-fL",
            "--retry",
            "3",
            "--silent",
            "--show-error",
            "-H",
            "User-Agent: DroidLayer",
            &release.url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("run curl: {e} (is curl installed?)"))?;
    let mut stdout = child.stdout.take().ok_or("curl stdout unavailable")?;
    let mut file = fs::File::create(dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
    let mut buf = [0u8; 256 * 1024];
    let mut downloaded = 0u64;
    let total = release.size;
    let mut last_report = Instant::now() - Duration::from_secs(1);
    loop {
        let n = stdout
            .read(&mut buf)
            .map_err(|e| format!("read download stream: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("write {}: {e}", dest.display()))?;
        downloaded += n as u64;
        if last_report.elapsed() >= Duration::from_millis(120) {
            let frac = if total > 0 {
                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            progress(
                &format!(
                    "Downloading {}: {} / {}",
                    release.tag,
                    human_size(downloaded),
                    if total > 0 {
                        human_size(total)
                    } else {
                        "?".into()
                    }
                ),
                frac,
            );
            last_report = Instant::now();
        }
    }
    drop(file);
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait for curl: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("download failed: {}", err.trim()));
    }
    progress("Verifying image SHA-256", 1.0);
    let actual = sha256_file(dest)?;
    let Some(sha_url) = release.sha_url.as_deref() else {
        return Err(format!(
            "release {} has no {IMAGE_SHA_ASSET}; refusing unverified image",
            release.tag
        ));
    };
    let expected_text = fetch_text(sha_url)?;
    let expected = expected_text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("invalid checksum file at {sha_url}"));
    }
    if expected != actual {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "image checksum mismatch for {}: expected {expected}, got {actual}",
            release.tag
        ));
    }
    Ok(actual)
}

pub fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    let md = fs::symlink_metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    if md.file_type().is_symlink() {
        let target = fs::read_link(src).map_err(|e| format!("readlink {}: {e}", src.display()))?;
        symlink(&target, dst).map_err(|e| format!("symlink {}: {e}", dst.display()))?;
        return Ok(());
    }
    if md.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
            let entry = entry.map_err(|e| format!("read {}: {e}", src.display()))?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        fs::set_permissions(dst, fs::Permissions::from_mode(md.permissions().mode()))
            .map_err(|e| format!("chmod {}: {e}", dst.display()))?;
        return Ok(());
    }
    if md.is_file() {
        fs::copy(src, dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
        fs::set_permissions(dst, fs::Permissions::from_mode(md.permissions().mode()))
            .map_err(|e| format!("chmod {}: {e}", dst.display()))?;
        return Ok(());
    }
    Err(format!("unsupported file type: {}", src.display()))
}

fn validate_symlinks(root: &Path) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| format!("read {}: {e}", dir.display()))?;
            let path = entry.path();
            let md =
                fs::symlink_metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
            if md.file_type().is_symlink() {
                let target = fs::read_link(&path)
                    .map_err(|e| format!("readlink {}: {e}", path.display()))?;
                if target.is_absolute() {
                    continue;
                }
                let rel = path
                    .strip_prefix(root)
                    .map_err(|e| format!("strip prefix: {e}"))?;
                let mut depth: i32 = rel.components().count() as i32 - 1;
                let mut escaped = false;
                for comp in target.components() {
                    match comp {
                        Component::ParentDir => {
                            depth -= 1;
                            if depth < 0 {
                                escaped = true;
                                break;
                            }
                        }
                        Component::Normal(_) => depth += 1,
                        Component::CurDir => {}
                        _ => {}
                    }
                }
                if escaped {
                    return Err(format!(
                        "relative symlink escapes image root: {} -> {}",
                        path.display(),
                        target.display()
                    ));
                }
            } else if md.is_dir() {
                walk(root, &path)?;
            }
        }
        Ok(())
    }
    walk(root, root)
}

fn stage_image(
    source: &Path,
    staging: &Path,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<PathBuf, String> {
    let md = fs::metadata(source).map_err(|e| format!("image {}: {e}", source.display()))?;
    if md.is_dir() {
        progress("Copying local Android image into staging", 0.4);
        copy_tree(source, staging)?;
        return Ok(staging.to_path_buf());
    }
    if !md.is_file() {
        return Err(format!(
            "image is not a file or directory: {}",
            source.display()
        ));
    }
    progress("Extracting Android image", 0.4);
    let file = fs::File::open(source).map_err(|e| format!("open {}: {e}", source.display()))?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    archive
        .unpack(staging)
        .map_err(|e| format!("extract {}: {e}", source.display()))?;
    if staging.join("manifest.toml").is_file() {
        return Ok(staging.to_path_buf());
    }
    let mut dirs = Vec::new();
    for entry in fs::read_dir(staging).map_err(|e| format!("read staging: {e}"))? {
        let entry = entry.map_err(|e| format!("read staging: {e}"))?;
        if entry.path().is_dir() && entry.path().join("manifest.toml").is_file() {
            dirs.push(entry.path());
        }
    }
    if dirs.len() == 1 {
        Ok(dirs.remove(0))
    } else {
        Err("image archive does not contain manifest.toml at its root".into())
    }
}

pub fn apply_gapps_to_dir(
    dir: &Path,
    archive: &Path,
    apksigner: Option<&Path>,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<(), String> {
    if !archive.is_file() {
        return Err(format!("GApps archive not found: {}", archive.display()));
    }
    let work = std::env::temp_dir().join(format!("droidlayer-gapps-embed-{}", unique_suffix()));
    let overlay = work.join("overlay");
    let xml_dir = overlay.join("product/etc/permissions");
    fs::create_dir_all(&xml_dir).map_err(|e| format!("create {}: {e}", xml_dir.display()))?;
    fs::write(
        xml_dir.join("privapp-permissions-droidlayer-gapps.xml"),
        GAPPS_OVERLAY_XML,
    )
    .map_err(|e| format!("write GApps overlay: {e}"))?;
    let script = work.join("install-gapps.sh");
    fs::write(&script, GAPPS_SCRIPT).map_err(|e| format!("write GApps script: {e}"))?;
    progress("Patching Google Apps into the Android system image", 0.75);
    let mut cmd = Command::new("bash");
    cmd.arg(&script)
        .arg(dir)
        .arg("--archive")
        .arg(archive)
        .arg("--overlay-dir")
        .arg(&overlay);
    if let Some(signer) = apksigner {
        cmd.arg("--apksigner").arg(signer);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("run GApps patcher: {e}"))?;
    let _ = fs::remove_dir_all(&work);
    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else {
            stdout.trim().to_string()
        };
        return Err(format!("GApps patching failed: {detail}"));
    }
    Ok(())
}

fn write_install_metadata(base: &Path, report: &InstallReport, opts: &InstallOptions) {
    let _ = fs::create_dir_all(base);
    let meta = serde_json::json!({
        "schema": 1,
        "image_dir": report.image_dir.display().to_string(),
        "source_tag": report.source_tag,
        "source_build": report.source_build,
        "image_sha256": report.sha256,
        "gapps": report.gapps,
        "graphics_enabled": opts.graphics_enabled,
        "gpu_selector": opts.gpu_selector,
        "installed_at": SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    });
    let path = base.join("install.json");
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(&meta).unwrap_or_else(|_| meta.to_string()),
    );
}

fn write_default_config(
    config_path: &Path,
    bundle: &Path,
    opts: &InstallOptions,
) -> Result<(), String> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let text = render_default_config_with_graphics(
        bundle,
        opts.graphics_enabled,
        opts.gpu_selector.as_deref(),
    );
    fs::write(config_path, text).map_err(|e| format!("write {}: {e}", config_path.display()))
}

fn update_config_bundle_path(config_path: &Path, bundle: &Path) -> Result<(), String> {
    let text = fs::read_to_string(config_path)
        .map_err(|e| format!("read {}: {e}", config_path.display()))?;
    let escaped = serde_json::to_string(&bundle.to_string_lossy())
        .unwrap_or_else(|_| format!("{:?}", bundle.to_string_lossy()));
    let mut in_paths = false;
    let mut replaced = false;
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_paths = trimmed == "[paths]";
        }
        if in_paths && !replaced && trimmed.starts_with("bundle") && trimmed.contains('=') {
            out.push_str(&format!("bundle = {escaped}\n"));
            replaced = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !replaced {
        return write_default_config(
            config_path,
            bundle,
            &InstallOptions {
                graphics_enabled: true,
                ..Default::default()
            },
        );
    }
    fs::write(config_path, out).map_err(|e| format!("write {}: {e}", config_path.display()))
}

pub fn install_image_at(
    source: &Path,
    image_dir: &Path,
    config_path: &Path,
    opts: &InstallOptions,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<InstallReport, String> {
    let base = image_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(default_base_dir);
    for dir in [
        base.clone(),
        base.join("data"),
        base.join("logs"),
        base.join("state"),
        base.join("media"),
    ] {
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let parent = image_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let staging = parent.join(format!(".image-staging-{}", unique_suffix()));
    fs::create_dir_all(&staging).map_err(|e| format!("create staging: {e}"))?;
    let result = (|| -> Result<InstallReport, String> {
        let root = stage_image(source, &staging, progress)?;
        progress("Validating Android image manifest and layout", 0.55);
        validate_symlinks(&root)?;
        let bundle = Bundle::load(&root)?;
        let sha256 = opts
            .image_sha256
            .clone()
            .or_else(|| {
                if source.is_file() {
                    sha256_file(source).ok()
                } else {
                    None
                }
            })
            .unwrap_or_default();
        let gapps = opts.gapps_archive.is_some();
        if let Some(archive) = opts.gapps_archive.as_deref() {
            apply_gapps_to_dir(&root, archive, opts.apksigner.as_deref(), progress)?;
            progress("Verifying Google Apps signatures and image layout", 0.85);
            Bundle::load(&root)?;
        }
        progress("Publishing Android system image", 0.9);
        let backup = parent.join(format!(".image-backup-{}", unique_suffix()));
        let had_existing = image_dir.exists();
        if had_existing {
            fs::rename(image_dir, &backup)
                .map_err(|e| format!("backup {}: {e}", image_dir.display()))?;
        }
        if let Err(e) = fs::rename(&root, image_dir) {
            if had_existing {
                let _ = fs::rename(&backup, image_dir);
            }
            return Err(format!("publish {}: {e}", image_dir.display()));
        }
        if had_existing {
            let _ = fs::remove_dir_all(&backup);
        }
        let report = InstallReport {
            image_dir: image_dir.to_path_buf(),
            config_path: config_path.to_path_buf(),
            source_tag: opts
                .source_tag
                .clone()
                .unwrap_or_else(|| bundle.manifest.source_tag.clone()),
            source_build: bundle.manifest.source_build.clone(),
            sha256,
            gapps,
        };
        if !config_path.exists() || opts.force_config {
            write_default_config(config_path, image_dir, opts)?;
        } else {
            update_config_bundle_path(config_path, image_dir)?;
        }
        write_install_metadata(&base, &report, opts);
        progress("Android image installed and verified", 1.0);
        Ok(report)
    })();
    if result.is_err() || !staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    } else if let Ok(root) = stage_image(source, &staging, &mut |_, _| {}) {
        // If the archive unpacked into a nested directory, root was moved out;
        // remove the now-empty staging container as well.
        if root != staging {
            let _ = fs::remove_dir_all(&staging);
        }
    } else {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

pub fn install_image_archive(
    archive: &Path,
    config_path: &Path,
    opts: &InstallOptions,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<InstallReport, String> {
    install_image_at(archive, &default_image_dir(), config_path, opts, progress)
}

pub fn install_release_image(
    release: &ReleaseImage,
    config_path: &Path,
    opts: &InstallOptions,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<InstallReport, String> {
    let cache = default_base_dir().join("cache");
    fs::create_dir_all(&cache).map_err(|e| format!("create {}: {e}", cache.display()))?;
    let safe_tag: String = release
        .tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let download = cache.join(format!("{safe_tag}-{IMAGE_ASSET}"));
    let sha = download_release_image(release, &download, progress)?;
    let mut opts = opts.clone();
    opts.source_tag = Some(release.tag.clone());
    opts.image_sha256 = Some(sha);
    let result = install_image_archive(&download, config_path, &opts, progress);
    let _ = fs::remove_file(&download);
    result
}

pub fn installed_state(config_path: &Path) -> InstalledState {
    let Ok(cfg) = ResolvedConfig::load(config_path) else {
        return InstalledState::default();
    };
    let Ok(bundle) = Bundle::load(&cfg.bundle_dir) else {
        return InstalledState::default();
    };
    let meta = fs::read_to_string(default_base_dir().join("install.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let source_tag = meta
        .as_ref()
        .and_then(|m| m["source_tag"].as_str())
        .map(str::to_string)
        .or_else(|| Some(bundle.manifest.source_tag.clone()));
    InstalledState {
        installed: true,
        bundle_dir: Some(cfg.bundle_dir.clone()),
        source_tag,
        source_build: Some(bundle.manifest.source_build.clone()),
        gapps: cfg.bundle_dir.join("gapps.toml").is_file(),
        data_dir: Some(cfg.data_dir.clone()),
    }
}

fn embedded_bin_dir() -> PathBuf {
    default_base_dir()
        .join("bin")
        .join(env!("CARGO_PKG_VERSION"))
}

fn write_embedded(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = embedded_bin_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let dest = dir.join(name);
    let needs_write = match fs::metadata(&dest) {
        Ok(md) => md.len() != bytes.len() as u64,
        Err(_) => true,
    };
    if needs_write {
        let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
        fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
    }
    Ok(dest)
}

/// Extract any companion binaries embedded in this single-file droidlayer
/// executable and return environment variable overrides for the daemon.
pub fn prepare_embedded_companions() -> Result<Vec<(&'static str, PathBuf)>, String> {
    let entries: [(&str, &str, &[u8], &str); 5] = [
        (
            "DROIDLAYER_PRESENTER_BIN",
            "droidlayer-presenter",
            EMBEDDED_PRESENTER,
            "",
        ),
        (
            "DROIDLAYER_SANDBOX_BIN",
            "droidlayer-sandbox",
            EMBEDDED_SANDBOX,
            "",
        ),
        (
            "DROIDLAYER_GPU_DAEMON",
            "droidlayer-gpu-server",
            EMBEDDED_GPU_SERVER,
            "",
        ),
        (
            "DROIDLAYER_GPU_ALLOCATOR",
            "droidlayer-gpu-allocator",
            EMBEDDED_GPU_ALLOCATOR,
            "",
        ),
        (
            "DROIDLAYER_AUDIO_BRIDGE",
            "droidlayer-audio-bridge",
            EMBEDDED_AUDIO_BRIDGE,
            "",
        ),
    ];
    let mut env = Vec::new();
    for (var, name, bytes, _) in entries {
        if !bytes.is_empty() {
            env.push((var, write_embedded(name, bytes)?));
        }
    }
    Ok(env)
}

fn embedded_daemon_path() -> Option<PathBuf> {
    if EMBEDDED_DAEMON.is_empty() {
        return None;
    }
    write_embedded("droidlayerd", EMBEDDED_DAEMON).ok()
}

pub fn find_daemon_bin() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("DROIDLAYERD_BIN") {
        let p = PathBuf::from(value);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let exe = fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("droidlayerd");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Some(embedded) = embedded_daemon_path() {
        return Some(embedded);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("droidlayerd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn ensure_daemon_running(layout: &RuntimeLayout, config_path: &Path) -> Result<(), String> {
    if UnixStream::connect(layout.socket_path()).is_ok() {
        return Ok(());
    }
    let daemon = find_daemon_bin().ok_or_else(|| {
        "droidlayerd is not running and could not be found next to droidlayer or in PATH"
            .to_string()
    })?;
    let mut cmd = Command::new(&daemon);
    cmd.arg("--config")
        .arg(config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (var, path) in prepare_embedded_companions()? {
        cmd.env(var, path);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("start {}: {e}", daemon.display()))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if UnixStream::connect(layout.socket_path()).is_ok() {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "droidlayerd exited during startup ({status}); see its log for details"
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for droidlayerd ({}) to create {}",
                daemon.display(),
                layout.socket_path().display()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn control_request(
    config_path: &Path,
    request: &ControlRequest,
) -> Result<ControlResponse, String> {
    let cfg = ResolvedConfig::load(config_path)?;
    let layout = RuntimeLayout::from_config(&cfg);
    ensure_daemon_running(&layout, config_path)?;
    send_request(&layout, request)
}

fn parse_package_list(resp: ControlResponse) -> Result<Vec<String>, String> {
    if !resp.ok {
        return Err(resp
            .error
            .unwrap_or_else(|| "failed to list installed applications".into()));
    }
    Ok(resp
        .message
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

pub fn list_apps(config_path: &Path) -> Result<Vec<String>, String> {
    parse_package_list(control_request(config_path, &ControlRequest::ListApps)?)
}

/// List only user-installed (third-party) apps for display in the GUI.
pub fn list_user_apps(config_path: &Path) -> Result<Vec<String>, String> {
    parse_package_list(control_request(config_path, &ControlRequest::ListUserApps)?)
}

pub const PLAY_PROTECT_REGISTRATION_URL: &str = "https://www.google.com/android/uncertified/";

pub fn gsf_id(config_path: &Path) -> Result<String, String> {
    let response = control_request(config_path, &ControlRequest::GsfId)?;
    if !response.ok {
        return Err(response
            .error
            .unwrap_or_else(|| "could not read the GSF ID".to_string()));
    }
    let id = response
        .message
        .as_deref()
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if id.is_empty() {
        return Err("Android did not report a Google Services Framework ID yet; launch Android or the Play Store once, then retry.".into());
    }
    if !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("Android reported an invalid GSF ID: {id}"));
    }
    Ok(id.to_string())
}

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let candidates: [(&str, &[&str]); 3] = [
        ("wl-copy", &["--type", "text/plain"]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    let mut errors = Vec::new();
    for (program, args) in candidates {
        let mut child = match Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("{program}: not found"));
                continue;
            }
            Err(e) => {
                errors.push(format!("{program}: {e}"));
                continue;
            }
        };
        if let Some(mut stdin) = child.stdin.take() {
            if let Err(e) = stdin.write_all(text.as_bytes()) {
                let _ = child.kill();
                let _ = child.wait();
                errors.push(format!("{program}: write clipboard: {e}"));
                continue;
            }
        }
        match child.wait() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => errors.push(format!("{program}: exited with {status}")),
            Err(e) => errors.push(format!("{program}: wait: {e}")),
        }
    }
    Err(format!(
        "no working clipboard command found ({})",
        errors.join("; ")
    ))
}

pub fn open_url(url: &str) -> Result<(), String> {
    let mut errors = Vec::new();
    for (program, args) in [("xdg-open", vec![url]), ("gio", vec!["open", url])] {
        match Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => errors.push(format!("{program}: exited with {status}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("{program}: not found"));
            }
            Err(e) => errors.push(format!("{program}: {e}")),
        }
    }
    Err(format!(
        "could not open a web browser ({})",
        errors.join("; ")
    ))
}

pub fn register_device(config_path: &Path) -> Result<String, String> {
    let id = gsf_id(config_path)?;
    copy_to_clipboard(&id)
        .map_err(|e| format!("GSF ID is {id}, but copying it to the clipboard failed: {e}"))?;
    match open_url(PLAY_PROTECT_REGISTRATION_URL) {
        Ok(()) => Ok(format!(
            "Copied GSF ID {id} to the clipboard and opened Google Play Protect device registration."
        )),
        Err(e) => Err(format!(
            "Copied GSF ID {id} to the clipboard, but opening the registration page failed: {e}"
        )),
    }
}

pub fn launch_app(config_path: &Path, package: &str) -> Result<String, String> {
    let resp = control_request(
        config_path,
        &ControlRequest::Launch {
            package: package.to_string(),
            activity: None,
        },
    )?;
    if resp.ok {
        Ok(resp
            .message
            .unwrap_or_else(|| format!("launched {package}")))
    } else {
        Err(resp
            .error
            .unwrap_or_else(|| format!("failed to launch {package}")))
    }
}

pub fn uninstall_app(config_path: &Path, package: &str, keep_data: bool) -> Result<String, String> {
    let resp = control_request(
        config_path,
        &ControlRequest::Uninstall {
            package: package.to_string(),
            keep_data,
        },
    )?;
    if resp.ok {
        Ok(resp
            .message
            .unwrap_or_else(|| format!("uninstalled {package}")))
    } else {
        Err(resp
            .error
            .unwrap_or_else(|| format!("failed to uninstall {package}")))
    }
}

fn is_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && name.contains('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
}

pub fn leftover_data_apps(config_path: &Path) -> Result<Vec<String>, String> {
    let cfg = ResolvedConfig::load(config_path)?;
    let installed: std::collections::BTreeSet<String> = list_apps(config_path)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let mut leftovers = std::collections::BTreeSet::new();
    let roots = [
        cfg.data_dir.join("data"),
        cfg.data_dir.join("user/0"),
        cfg.data_dir.join("user_de/0"),
    ];
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if is_package_name(&name) && !installed.contains(&name) {
                leftovers.insert(name);
            }
        }
    }
    Ok(leftovers.into_iter().collect())
}

pub fn delete_leftover_data(config_path: &Path, package: &str) -> Result<(), String> {
    if !is_package_name(package) || package.contains("..") {
        return Err(format!("invalid package name: {package}"));
    }
    let cfg = ResolvedConfig::load(config_path)?;
    let roots = [
        cfg.data_dir.join("data").join(package),
        cfg.data_dir.join("user/0").join(package),
        cfg.data_dir.join("user_de/0").join(package),
    ];
    let mut removed = false;
    for path in roots {
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|e| format!("remove {}: {e}", path.display()))?;
            removed = true;
        }
    }
    if removed {
        Ok(())
    } else {
        Err(format!("no leftover data found for {package}"))
    }
}

pub fn detect_gpu_selectors() -> Vec<String> {
    let mut gpus = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/bus/pci/devices") {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(class) = fs::read_to_string(path.join("class")) {
                if class.trim().starts_with("0x03") {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        gpus.push(name.to_string());
                    }
                }
            }
        }
    }
    gpus.sort();
    gpus.dedup();
    gpus
}

pub fn default_config() -> PathBuf {
    default_config_path()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_size_formats_units() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(2 * 1024 * 1024), "2.0 MiB");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.00 GiB");
    }

    #[test]
    fn validates_package_names() {
        assert!(is_package_name("com.example.app"));
        assert!(!is_package_name(""));
        assert!(!is_package_name("no_dot"));
        assert!(!is_package_name("com.example/../evil"));
        assert!(!is_package_name("com.example.app;rm"));
    }

    #[test]
    fn default_paths_live_under_user_data_dir() {
        let base = default_base_dir();
        assert!(base.ends_with("droidlayer"));
        assert_eq!(default_image_dir(), base.join("image"));
    }
}
