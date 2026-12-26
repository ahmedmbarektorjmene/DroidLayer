use crate::config::SessionConfig;
use droidlinux_sandbox::{BundleDirs, IdMapEntry, SandboxSpec};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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
    let mut count = session.id_count.unwrap_or(default_count);
    if count == 0 {
        return Err("subordinate ID count is zero".into());
    }
    count = count.min(65_535);
    let uid_end = uid_base
        .checked_add(count)
        .ok_or_else(|| "uid range overflows u32".to_string())?;
    let subuid_end = subuid_base
        .checked_add(subuid_count)
        .ok_or_else(|| "host subuid range overflows u32".to_string())?;
    if uid_base < subuid_base || uid_end > subuid_end {
        return Err(format!(
            "session.subuid_base {uid_base} count {count} outside /etc/subuid range {subuid_base}:{subuid_count}"
        ));
    }
    let gid_end = gid_base
        .checked_add(count)
        .ok_or_else(|| "gid range overflows u32".to_string())?;
    let subgid_end = subgid_base
        .checked_add(subgid_count)
        .ok_or_else(|| "host subgid range overflows u32".to_string())?;
    if gid_base < subgid_base || gid_end > subgid_end {
        return Err(format!(
            "session.subgid_base {gid_base} count {count} outside /etc/subgid range {subgid_base}:{subgid_count}"
        ));
    }
    let uid_map = vec![
        IdMapEntry {
            inside: 0,
            outside: host_uid,
            count: 1,
        },
        IdMapEntry {
            inside: 1,
            outside: uid_base,
            count,
        },
    ];
    let gid_map = vec![
        IdMapEntry {
            inside: 0,
            outside: host_gid,
            count: 1,
        },
        IdMapEntry {
            inside: 1,
            outside: gid_base,
            count,
        },
    ];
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
    let mut env = BTreeMap::new();
    if cfg.graphics.enabled {
        graphics_sockets.push(droidlinux_sandbox::GraphicSocketBind {
            host_path: cfg.graphics.gpu_socket_path.clone(),
            guest_path: "/tmp/droidlinux-gpu.sock".into(),
        });
        graphics_sockets.push(droidlinux_sandbox::GraphicSocketBind {
            host_path: cfg.graphics.allocator_socket_path.clone(),
            guest_path: "/tmp/droidlinux-alloc.sock".into(),
        });
        if let Some(render_node) = cfg.graphics.resolved_render_node() {
            graphics_devices.push(droidlinux_sandbox::GraphicDeviceBind {
                host_path: render_node,
                guest_path: "/dev/dri/renderD128".into(),
            });
            env.insert(
                "DROIDLINUX_GPU_RENDER_NODE".into(),
                "/dev/dri/renderD128".into(),
            );
        }
        env.insert(
            "DROIDLINUX_GPU_SOCKET".into(),
            "/tmp/droidlinux-gpu.sock".into(),
        );
        env.insert(
            "ANDLINK_GFX_ALLOC_SOCKET".into(),
            "/tmp/droidlinux-alloc.sock".into(),
        );
        if let Some(modifier) = &cfg.graphics.drm_modifier {
            env.insert("ANDLINK_GFX_DRM_MODIFIER".into(), modifier.clone());
        }
    }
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
            "droidlinux-idmap-test-{}-{}",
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
    fn composes_default_maps_with_65535_subids() {
        let session = SessionConfig::default();
        let (u, g) = compose_maps(1000, 1000, 100000, 65536, 200000, 65536, &session).unwrap();
        assert_eq!(u.len(), 2);
        assert_eq!((u[0].inside, u[0].outside, u[0].count), (0, 1000, 1));
        assert_eq!((u[1].inside, u[1].outside, u[1].count), (1, 100000, 65535));
        assert_eq!((g[1].inside, g[1].outside, g[1].count), (1, 200000, 65535));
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
