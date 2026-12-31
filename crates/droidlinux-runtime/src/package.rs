//! Host-side staging and preflight for APK files and Android installation
//! bundles (.apks, .xapk, .apkm).
//!
//! Archives are unpacked into a caller-owned staging directory; validation
//! only accepts a signed x86_64-compatible base APK plus matching split APKs.
//! Actual installation still runs through Android PackageManager/installd.

use crate::apk::{ApkError, ApkInfo, InstallPreflight, MAX_APK_BYTES, SUPPORTED_ABI, inspect_apk};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_BUNDLE_ENTRIES: usize = 256;
const MAX_BUNDLE_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const WORK_DIR: &str = ".droidlinux-package-work";

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFormat {
    Apk,
    Apks,
    Xapk,
    Apkm,
}

impl PackageFormat {
    pub fn from_path(path: &Path) -> Self {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("apks") => Self::Apks,
            Some("xapk") => Self::Xapk,
            Some("apkm") => Self::Apkm,
            _ => Self::Apk,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Apk => "APK",
            Self::Apks => "APKS",
            Self::Xapk => "XAPK",
            Self::Apkm => "APKM",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StagedPackage {
    pub format: PackageFormat,
    pub base_apk: PathBuf,
    pub split_apks: Vec<PathBuf>,
    pub base_info: ApkInfo,
    pub base_preflight: InstallPreflight,
    pub split_infos: Vec<ApkInfo>,
}

#[derive(Debug, Clone)]
pub struct PackagePreflight {
    pub format: PackageFormat,
    pub package_name: String,
    pub version_code: Option<u64>,
    pub split_count: usize,
}

/// Stage an APK or installation bundle into `dest_dir`.
///
/// For bundles, the selected base APK is written as `base.apk` and matching
/// split APKs as `split-NN.apk`. Non-x86_64 ABI splits are discarded.
pub fn stage_package(source: &Path, dest_dir: &Path) -> Result<StagedPackage, ApkError> {
    fs::create_dir_all(dest_dir).map_err(|e| {
        ApkError::new(
            "StageError",
            format!("create staging directory {}: {e}", dest_dir.display()),
        )
    })?;
    let format = PackageFormat::from_path(source);
    match format {
        PackageFormat::Apk => stage_single_apk(source, dest_dir, format),
        PackageFormat::Apks | PackageFormat::Xapk | PackageFormat::Apkm => {
            stage_archive(source, dest_dir, format)
        }
    }
}

/// Run the same host-side validation as installation without retaining the
/// staged files.
pub fn preflight_package(source: &Path) -> Result<PackagePreflight, ApkError> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "droidlinux-package-preflight-{}-{seq}",
        std::process::id()
    ));
    let result = stage_package(source, &dir);
    let _ = fs::remove_dir_all(&dir);
    let staged = result?;
    Ok(PackagePreflight {
        format: staged.format,
        package_name: staged.base_preflight.package_name.clone(),
        version_code: staged.base_preflight.version_code,
        split_count: staged.split_apks.len(),
    })
}

fn stage_single_apk(
    source: &Path,
    dest_dir: &Path,
    format: PackageFormat,
) -> Result<StagedPackage, ApkError> {
    let md = fs::metadata(source)
        .map_err(|e| ApkError::new("IoError", format!("cannot stat {}: {e}", source.display())))?;
    if !md.is_file() {
        return Err(ApkError::new(
            "NotAFile",
            format!("{} is not a regular file", source.display()),
        ));
    }
    let base_apk = dest_dir.join("base.apk");
    fs::copy(source, &base_apk).map_err(|e| {
        ApkError::new(
            "StageError",
            format!("stage {} as {}: {e}", source.display(), base_apk.display()),
        )
    })?;
    set_staged_mode(&base_apk)?;
    let base_info = inspect_apk(&base_apk)?;
    let base_preflight = base_info.preflight()?;
    Ok(StagedPackage {
        format,
        base_apk,
        split_apks: Vec::new(),
        base_info,
        base_preflight,
        split_infos: Vec::new(),
    })
}

fn set_staged_mode(path: &Path) -> Result<(), ApkError> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o644))
        .map_err(|e| ApkError::new("StageError", format!("chmod {}: {e}", path.display())))
}

fn stage_archive(
    source: &Path,
    dest_dir: &Path,
    format: PackageFormat,
) -> Result<StagedPackage, ApkError> {
    let file = File::open(source)
        .map_err(|e| ApkError::new("IoError", format!("cannot open {}: {e}", source.display())))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        ApkError::new(
            "InvalidArchive",
            format!(
                "{} is not a valid {} archive: {e}",
                source.display(),
                format.label()
            ),
        )
    })?;

    let mut apk_entries: Vec<(usize, String, u64)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| ApkError::new("InvalidArchive", format!("archive entry {i}: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|e| ApkError::new("InvalidArchive", format!("archive entry name {i}: {e}")))?
            .replace('\\', "/");
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".apk")
            || lower.starts_with("__macosx/")
            || lower.contains("/__macosx/")
        {
            continue;
        }
        apk_entries.push((i, name, entry.size()));
    }
    if apk_entries.is_empty() {
        return Err(ApkError::new(
            "MissingBaseApk",
            format!("{} contains no APK files", source.display()),
        ));
    }

    // Bundletool .apks archives include splits/ plus optional standalones/
    // and instant/ trees. Prefer splits/; otherwise if only standalones/ are
    // present use those; XAPK/APKM normally place APKs at the archive root.
    let split_prefix = apk_entries
        .iter()
        .any(|(_, name, _)| name.starts_with("splits/"));
    let standalone_prefix = apk_entries
        .iter()
        .any(|(_, name, _)| name.starts_with("standalones/"));
    let mut candidates: Vec<(usize, String, u64)> = if split_prefix {
        apk_entries
            .into_iter()
            .filter(|(_, name, _)| name.starts_with("splits/"))
            .collect()
    } else if standalone_prefix {
        apk_entries
            .into_iter()
            .filter(|(_, name, _)| name.starts_with("standalones/"))
            .collect()
    } else {
        apk_entries
    };
    if candidates.len() > MAX_BUNDLE_ENTRIES {
        return Err(ApkError::new(
            "ArchiveTooLarge",
            format!(
                "archive contains {} APK entries; limit is {MAX_BUNDLE_ENTRIES}",
                candidates.len()
            ),
        ));
    }
    let mut total_bytes = 0u64;
    for (_, _, size) in &candidates {
        if *size > MAX_APK_BYTES {
            return Err(ApkError::new(
                "ApkTooLarge",
                format!("APK entry is {size} bytes; limit is {MAX_APK_BYTES}"),
            ));
        }
        total_bytes = total_bytes.saturating_add(*size);
    }
    if total_bytes > MAX_BUNDLE_BYTES {
        return Err(ApkError::new(
            "ArchiveTooLarge",
            format!("archive expands to {total_bytes} bytes; limit is {MAX_BUNDLE_BYTES}"),
        ));
    }
    candidates.sort_by(|a, b| a.1.cmp(&b.1));

    let work = dest_dir.join(WORK_DIR);
    fs::create_dir_all(&work).map_err(|e| {
        ApkError::new(
            "StageError",
            format!("create archive work directory {}: {e}", work.display()),
        )
    })?;

    let mut extracted: Vec<(PathBuf, ApkInfo)> = Vec::with_capacity(candidates.len());
    for (index, (zip_index, name, _size)) in candidates.iter().enumerate() {
        let target = work.join(format!("candidate-{index:03}.apk"));
        let mut entry = archive.by_index(*zip_index).map_err(|e| {
            ApkError::new("InvalidArchive", format!("open archive entry {name}: {e}"))
        })?;
        let mut out = File::create(&target).map_err(|e| {
            ApkError::new(
                "StageError",
                format!("create staged APK {}: {e}", target.display()),
            )
        })?;
        io::copy(&mut entry, &mut out).map_err(|e| {
            ApkError::new("StageError", format!("extract archive entry {name}: {e}"))
        })?;
        drop(out);
        let info = inspect_apk(&target)?;
        extracted.push((target, info));
    }

    let base_index = choose_base_index(&extracted)?;
    let base_path = extracted[base_index].0.clone();
    let base_info = extracted[base_index].1.clone();
    let base_preflight = base_info.preflight_bundle_base()?;
    let package_name = base_info.package_name.clone();

    let mut has_abi_split = false;
    let mut has_x86_64_abi_split = false;
    let mut seen_split_names = std::collections::HashSet::new();
    let mut selected_paths: Vec<(PathBuf, ApkInfo)> = Vec::new();
    for (index, (path, info)) in extracted.into_iter().enumerate() {
        if index == base_index {
            continue;
        }
        let split_name = info.split_name.clone().unwrap_or_default();
        if !info.is_split || split_name.is_empty() {
            let _ = fs::remove_file(&path);
            continue;
        }
        if info.package_name != package_name {
            return Err(ApkError::new(
                "PackageMismatch",
                format!(
                    "split APK package {} does not match base package {package_name}",
                    info.package_name
                ),
            ));
        }
        let lower_split = split_name.to_ascii_lowercase();
        if is_abi_split(&lower_split) {
            has_abi_split = true;
            if lower_split != "config.x86_64" && lower_split != "config.x86_64." {
                let _ = fs::remove_file(&path);
                continue;
            }
            has_x86_64_abi_split = true;
        }
        if !seen_split_names.insert(lower_split) {
            let _ = fs::remove_file(&path);
            continue;
        }
        info.preflight_split()?;
        selected_paths.push((path, info));
    }
    if has_abi_split && !has_x86_64_abi_split {
        return Err(ApkError::new(
            "UnsupportedAbi",
            format!(
                "bundle contains ABI splits but no {SUPPORTED_ABI} split (runtime supports only {SUPPORTED_ABI})"
            ),
        ));
    }
    if base_info.requires_splits && selected_paths.is_empty() {
        return Err(ApkError::new(
            "MissingSplitApk",
            "base APK requires splits but the bundle contains none",
        ));
    }

    let base_apk = dest_dir.join("base.apk");
    move_staged(&base_path, &base_apk)?;
    let mut split_apks = Vec::with_capacity(selected_paths.len());
    let mut split_infos = Vec::with_capacity(selected_paths.len());
    for (index, (path, info)) in selected_paths.into_iter().enumerate() {
        let target = dest_dir.join(format!("split-{index:02}.apk"));
        move_staged(&path, &target)?;
        split_apks.push(target);
        split_infos.push(info);
    }
    let _ = fs::remove_dir_all(&work);

    Ok(StagedPackage {
        format,
        base_apk,
        split_apks,
        base_info,
        base_preflight,
        split_infos,
    })
}

fn move_staged(from: &Path, to: &Path) -> Result<(), ApkError> {
    if fs::rename(from, to).is_err() {
        fs::copy(from, to).map_err(|e| {
            ApkError::new(
                "StageError",
                format!("stage {} to {}: {e}", from.display(), to.display()),
            )
        })?;
        let _ = fs::remove_file(from);
    }
    set_staged_mode(to)
}

fn choose_base_index(extracted: &[(PathBuf, ApkInfo)]) -> Result<usize, ApkError> {
    let bases: Vec<usize> = extracted
        .iter()
        .enumerate()
        .filter(|(_, (_, info))| {
            !info.is_split && info.split_name.as_deref().unwrap_or("").is_empty()
        })
        .map(|(index, _)| index)
        .collect();
    if bases.is_empty() {
        return Err(ApkError::new(
            "MissingBaseApk",
            "archive contains no base APK (only split APKs were found)",
        ));
    }
    if bases.len() == 1 {
        return Ok(bases[0]);
    }
    // Standalone APK sets can include multiple ABI variants. Prefer an
    // x86_64-compatible base, then a pure-Java base, then any valid base.
    for index in &bases {
        let info = &extracted[*index].1;
        if info.selected_abi.as_deref() == Some(SUPPORTED_ABI)
            && info.preflight_bundle_base().is_ok()
        {
            return Ok(*index);
        }
    }
    for index in &bases {
        let info = &extracted[*index].1;
        if info.native_abis.is_empty() && info.preflight_bundle_base().is_ok() {
            return Ok(*index);
        }
    }
    for index in &bases {
        if extracted[*index].1.preflight_bundle_base().is_ok() {
            return Ok(*index);
        }
    }
    Err(ApkError::new(
        "UnsupportedAbi",
        format!("archive has no {SUPPORTED_ABI}-compatible base APK"),
    ))
}

fn is_abi_split(split_name: &str) -> bool {
    let Some(suffix) = split_name.strip_prefix("config.") else {
        return false;
    };
    matches!(
        suffix,
        "armeabi" | "armeabi_v7a" | "arm64_v8a" | "x86" | "x86_64" | "mips" | "mips64" | "riscv64"
    )
}
