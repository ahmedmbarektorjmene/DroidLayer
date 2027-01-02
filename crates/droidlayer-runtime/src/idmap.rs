use crate::config::SessionConfig;
use droidlayer_sandbox::{BundleDirs, IdMapEntry, SandboxSpec};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn current_username(uid: u32) -> Option<String> {
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    let uid_s = uid.to_string();
    for line in passwd.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 3 && fields[2] == uid_s {
            return Some(fields[0].to_string());
        }
    }
    None
}

pub fn parse_subid_file(path: &Path, name: &str, uid: u32) -> Result<(u32, u32), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let uid_s = uid.to_string();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() != 3 {
            continue;
        }
        if fields[0] == name || fields[0] == uid_s {
            let base: u32 = fields[1]
                .parse()
                .map_err(|_| format!("invalid base in {}", path.display()))?;
            let count: u32 = fields[2]
                .parse()
                .map_err(|_| format!("invalid count in {}", path.display()))?;
            if count == 0 {
                return Err(format!(
                    "zero-length range for {name} in {}",
                    path.display()
                ));
            }
            return Ok((base, count));
        }
    }
    Err(format!(
        "no subordinate ID range for user {name} (uid {uid}) in {}",
        path.display()
    ))
}

/// Android ID ranges that the session user namespace must map.
///
/// Real app processes are assigned supplementary shared-application GIDs in
/// 50000-59999 in addition to their primary UID, and isolated processes
/// (WebView renderers, isolated services) drop to UIDs/GIDs in 90000-99999.
/// A map that only covers 1-29999 makes zygote fail when applying an app's
/// credentials and every app aborts at startup.
///
/// The ranges are sorted by inside ID; the last range is sized so the default
/// 65535 subordinate IDs fit the full /etc/subuid allocation while covering
/// system/app/SDK-sandbox/PCC (1-39999), shared app GIDs (50000-59999),
/// the low PCC cache GIDs available within the budget, and isolated processes
/// (90000-99999).
const ANDROID_ID_RANGES: &[(u32, u32)] = &[
    (1, 39_999),
    (50_000, 10_000),
    (60_000, 5_536),
    (90_000, 10_000),
];

/// Compose the session ID maps from the host user's subordinate ID ranges and
/// optional overrides. Kept pure so range validation can be unit tested.
#[allow(clippy::too_many_arguments)]
pub fn compose_maps(
    host_uid: u32,
    host_gid: u32,
    subuid_base: u32,
    subuid_count: u32,
    subgid_base: u32,
    subgid_count: u32,
    session: &SessionConfig,
) -> Result<(Vec<IdMapEntry>, Vec<IdMapEntry>), String> {
    let uid_base = session.subuid_base.unwrap_or(subuid_base);
    let gid_base = session.subgid_base.unwrap_or(subgid_base);
    let default_count = subuid_count.min(subgid_count);
    let requested_count = session.id_count.unwrap_or(default_count);
    if requested_count == 0 {
        return Err("subordinate ID count is zero".into());
    }
    let budget = requested_count.min(65_535);
    let mut uid_map = vec![IdMapEntry {
        inside: 0,
        outside: host_uid,
        count: 1,
    }];
    let mut gid_map = vec![IdMapEntry {
        inside: 0,
        outside: host_gid,
        count: 1,
    }];
    let mut used = 0u32;
    for &(inside, full_count) in ANDROID_ID_RANGES {
        let remaining = budget - used;
        if remaining == 0 {
            break;
        }
        let count = full_count.min(remaining);
        uid_map.push(IdMapEntry {
            inside,
            outside: uid_base + used,
            count,
        });
        gid_map.push(IdMapEntry {
            inside,
            outside: gid_base + used,
            count,
        });
        used += count;
    }
    let total_count = used;

    let uid_end = uid_base
        .checked_add(total_count)
        .ok_or_else(|| "uid range overflows u32".to_string())?;
    let subuid_end = subuid_base
        .checked_add(subuid_count)
        .ok_or_else(|| "host subuid range overflows u32".to_string())?;
    if uid_base < subuid_base || uid_end > subuid_end {
        return Err(format!(
            "session.subuid_base {uid_base} count {total_count} outside /etc/subuid range {subuid_base}:{subuid_count}"
        ));
    }
    let gid_end = gid_base
        .checked_add(total_count)
        .ok_or_else(|| "gid range overflows u32".to_string())?;
    let subgid_end = subgid_base
        .checked_add(subgid_count)
        .ok_or_else(|| "host subgid range overflows u32".to_string())?;
    if gid_base < subgid_base || gid_end > subgid_end {
        return Err(format!(
            "session.subgid_base {gid_base} count {total_count} outside /etc/subgid range {subgid_base}:{subgid_count}"
        ));
    }
    Ok((uid_map, gid_map))
}

pub fn build_session_id_maps(
    session: &SessionConfig,
) -> Result<(Vec<IdMapEntry>, Vec<IdMapEntry>), String> {
    let host_uid = unsafe { libc::getuid() };
    let host_gid = unsafe { libc::getgid() };
    let name = current_username(host_uid)
        .ok_or_else(|| format!("cannot resolve username for uid {host_uid} in /etc/passwd"))?;

    let (subuid_base, subuid_count) = parse_subid_file(Path::new("/etc/subuid"), &name, host_uid)
        .map_err(|e| {
        format!("{e}; configure /etc/subuid (required for multi-UID app isolation)")
    })?;
    let (subgid_base, subgid_count) = parse_subid_file(Path::new("/etc/subgid"), &name, host_gid)
        .map_err(|e| {
        format!("{e}; configure /etc/subgid (required for multi-UID app isolation)")
    })?;
    compose_maps(
        host_uid,
        host_gid,
        subuid_base,
        subuid_count,
        subgid_base,
        subgid_count,
        session,
    )
}

fn host_path_forbidden(path: &Path) -> bool {
    path == Path::new("/root") || path.starts_with("/root")
}

fn push_host_path(
    out: &mut Vec<droidlayer_sandbox::HostPathBind>,
    path: &Path,
    seen: &mut std::collections::BTreeSet<PathBuf>,
) {
    let Ok(real) = fs::canonicalize(path) else {
        return;
    };
    if !real.is_dir() || host_path_forbidden(&real) || !seen.insert(real.clone()) {
        return;
    }
    let Some(guest_path) = real.to_str().map(str::to_owned) else {
        return;
    };
    out.push(droidlayer_sandbox::HostPathBind {
        host_path: real,
        guest_path,
    });
}

/// Host-visible filesystem locations exposed inside the session at matching
/// paths: the user's home, mounted media roots, and individual mountpoints
/// below /mnt. `/root` is explicitly excluded.
pub fn discover_host_paths() -> Vec<droidlayer_sandbox::HostPathBind> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let host_uid = unsafe { libc::getuid() };
    let user = current_username(host_uid).unwrap_or_else(|| host_uid.to_string());
    if let Ok(home) = std::env::var("HOME") {
        push_host_path(&mut out, Path::new(&home), &mut seen);
    }
    push_host_path(
        &mut out,
        &PathBuf::from(format!("/run/media/{user}")),
        &mut seen,
    );
    push_host_path(&mut out, Path::new("/media"), &mut seen);
    // Expose host-mounted removable disks mounted directly under /mnt (for
    // example /mnt/usb), without replacing Android's /mnt/user etc.
    if let Ok(mountinfo) = fs::read_to_string("/proc/self/mountinfo") {
        for line in mountinfo.lines() {
            let mut fields = line.split_whitespace();
            let Some(mount_point) = fields.nth(4) else {
                continue;
            };
            if mount_point.contains('\\') {
                continue;
            }
            let mp = Path::new(mount_point);
            let is_mnt_child = mp.starts_with("/mnt") && mp != Path::new("/mnt");
            let is_media = mp.starts_with("/media") || mp.starts_with("/run/media");
            if is_mnt_child || is_media {
                push_host_path(&mut out, mp, &mut seen);
            }
        }
    }
    out.sort_by(|a, b| a.host_path.cmp(&b.host_path));
    out
}

pub fn build_sandbox_spec(
    cfg: &crate::config::ResolvedConfig,
    bundle: &crate::bundle::Bundle,
) -> Result<SandboxSpec, String> {
    let (uid_map, gid_map) = build_session_id_maps(&cfg.session)?;
    let layout = crate::layout::RuntimeLayout::from_config(cfg);
    // Validate task uids/gids against the actual subordinate range before launch.
    let uid_ok = |id: u32| {
        uid_map
            .iter()
            .any(|e| id >= e.inside && id < e.inside.saturating_add(e.count))
    };
    let gid_ok = |id: u32| {
        gid_map
            .iter()
            .any(|e| id >= e.inside && id < e.inside.saturating_add(e.count))
    };
    for t in &cfg.tasks {
        if let (Some(u), Some(g)) = (t.uid, t.gid) {
            if !uid_ok(u) || !gid_ok(g) {
                return Err(format!(
                    "task {} uid/gid {}:{} is outside the session subordinate ID range",
                    t.id, u, g
                ));
            }
        }
    }
    let mut graphics_sockets = Vec::new();
    let mut graphics_devices = Vec::new();
    let audio_socket = cfg
        .audio
        .enabled
        .then(|| droidlayer_sandbox::GraphicSocketBind {
            host_path: cfg.audio.bridge_socket_path.clone(),
            guest_path: cfg.audio.guest_socket_path.clone(),
        });
    let mut env = BTreeMap::new();
    if cfg.graphics.enabled {
        graphics_sockets.push(droidlayer_sandbox::GraphicSocketBind {
            host_path: cfg.graphics.gpu_socket_path.clone(),
            guest_path: "/tmp/droidlayer-gpu.sock".into(),
        });
        graphics_sockets.push(droidlayer_sandbox::GraphicSocketBind {
            host_path: cfg.graphics.allocator_socket_path.clone(),
            guest_path: "/tmp/droidlayer-alloc.sock".into(),
        });
        if let Some(render_node) = cfg.graphics.resolved_render_node() {
            graphics_devices.push(droidlayer_sandbox::GraphicDeviceBind {
                host_path: render_node,
                guest_path: "/dev/dri/renderD128".into(),
            });
            env.insert(
                "DROIDLAYER_GPU_RENDER_NODE".into(),
                "/dev/dri/renderD128".into(),
            );
        }
        env.insert(
            "DROIDLAYER_GPU_SOCKET".into(),
            "/tmp/droidlayer-gpu.sock".into(),
        );
        env.insert(
            "DROIDLAYER_GFX_ALLOC_SOCKET".into(),
            "/tmp/droidlayer-alloc.sock".into(),
        );
        if let Some(modifier) = &cfg.graphics.drm_modifier {
            env.insert("DROIDLAYER_GFX_DRM_MODIFIER".into(), modifier.clone());
        }
    }
    let host_paths = discover_host_paths();
    let shared_home = std::env::var("HOME").ok().and_then(|home| {
        fs::canonicalize(home)
            .ok()
            .filter(|p| p.is_dir() && !host_path_forbidden(p))
    });
    Ok(SandboxSpec {
        bundle: BundleDirs {
            system: bundle.system.clone(),
            system_ext: bundle.system_ext.clone(),
            product: bundle.product.clone(),
            vendor: bundle.vendor.clone(),
            apex: bundle.apex.clone(),
            linkerconfig: bundle.linkerconfig.clone(),
            property_info: Some(bundle.property_info.clone()),
        },
        data_dir: layout.data_dir.clone(),
        run_dir: layout.rootfs_dir(),
        uid_map,
        gid_map,
        binderfs: cfg.session.binderfs,
        graphics_sockets,
        graphics_devices,
        audio_socket,
        host_paths,
        shared_home,
        network_config_dir: Some(layout.network_dir()),
        env,
        boot_properties: cfg.session.boot_properties.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn tmp_file(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "droidlayer-idmap-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn parses_username_and_numeric_uid_entries() {
        let p = tmp_file("subuid", "# comment\n\ntorchi:100000:65536\n");
        assert_eq!(
            parse_subid_file(&p, "torchi", 1000).unwrap(),
            (100000, 65536)
        );
    }

    #[test]
    fn parse_numeric_fallback_and_errors() {
        let p = tmp_file("subuid2", "1000:200000:100\n");
        assert_eq!(parse_subid_file(&p, "torchi", 1000).unwrap(), (200000, 100));
        let zero = tmp_file("subuid3", "torchi:1000:0\n");
        assert!(parse_subid_file(&zero, "torchi", 1000).is_err());
        let missing = tmp_file("subuid4", "other:1000:10\n");
        assert!(parse_subid_file(&missing, "torchi", 1000).is_err());
        let bad = tmp_file("subuid5", "torchi:notanumber:10\n");
        assert!(parse_subid_file(&bad, "torchi", 1000).is_err());
        let _ = fs::remove_dir_all(missing.parent().unwrap());
    }

    #[test]
    fn host_path_discovery_excludes_root_and_skips_missing_or_duplicates() {
        assert!(host_path_forbidden(Path::new("/root")));
        assert!(host_path_forbidden(Path::new("/root/secret")));
        assert!(!host_path_forbidden(Path::new("/home/torchi")));
        assert!(!host_path_forbidden(Path::new("/rootfs")));

        let dir = std::env::temp_dir().join(format!(
            "droidlayer-host-path-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a");
        fs::create_dir_all(&a).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let root_link = dir.join("root-link");
        std::os::unix::fs::symlink("/root", &root_link).unwrap();
        let mut out = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        push_host_path(&mut out, &dir.join("missing"), &mut seen);
        push_host_path(&mut out, &root_link, &mut seen);
        push_host_path(&mut out, &a, &mut seen);
        push_host_path(&mut out, &link, &mut seen);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].host_path, fs::canonicalize(&a).unwrap());
        assert_eq!(out[0].guest_path, out[0].host_path.to_str().unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn composes_default_maps_with_android_ranges() {
        let session = SessionConfig::default();
        let (u, g) = compose_maps(1000, 1000, 100000, 65536, 200000, 65536, &session).unwrap();
        assert_eq!(u.len(), 5);
        assert_eq!((u[0].inside, u[0].outside, u[0].count), (0, 1000, 1));
        assert_eq!((u[1].inside, u[1].outside, u[1].count), (1, 100000, 39_999));
        assert_eq!(
            (u[2].inside, u[2].outside, u[2].count),
            (50_000, 139_999, 10_000)
        );
        assert_eq!(
            (u[3].inside, u[3].outside, u[3].count),
            (60_000, 149_999, 5_536)
        );
        assert_eq!(
            (u[4].inside, u[4].outside, u[4].count),
            (90_000, 155_535, 10_000)
        );
        assert_eq!(g.len(), 5);
        assert_eq!((g[0].inside, g[0].outside, g[0].count), (0, 1000, 1));
        assert_eq!((g[1].inside, g[1].outside, g[1].count), (1, 200000, 39_999));
        assert_eq!(
            (g[2].inside, g[2].outside, g[2].count),
            (50_000, 239_999, 10_000)
        );
        assert_eq!(
            (g[3].inside, g[3].outside, g[3].count),
            (60_000, 249_999, 5_536)
        );
        assert_eq!(
            (g[4].inside, g[4].outside, g[4].count),
            (90_000, 255_535, 10_000)
        );
    }

    #[test]
    fn composes_overrides_and_rejects_out_of_range() {
        let session = SessionConfig {
            binderfs: true,
            subuid_base: Some(120000),
            subgid_base: Some(220000),
            id_count: Some(2000),
            ..SessionConfig::default()
        };
        let (u, _) = compose_maps(1000, 1000, 100000, 65536, 200000, 65536, &session).unwrap();
        assert_eq!(u.len(), 2);
        assert_eq!((u[1].outside, u[1].count), (120000, 2000));

        let bad = SessionConfig {
            binderfs: true,
            subuid_base: Some(160000),
            subgid_base: Some(220000),
            id_count: Some(10000),
            ..SessionConfig::default()
        };
        let err = compose_maps(1000, 1000, 100000, 65536, 200000, 65536, &bad).unwrap_err();
        assert!(err.contains("outside /etc/subuid range"));

        let zero = SessionConfig {
            binderfs: true,
            subuid_base: None,
            subgid_base: None,
            id_count: Some(0),
            ..SessionConfig::default()
        };
        assert!(compose_maps(1000, 1000, 100000, 65536, 200000, 65536, &zero).is_err());
    }
}
