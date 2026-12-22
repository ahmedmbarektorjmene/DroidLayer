use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleManifest {
    pub schema: u32,
    pub android_version: String,
    pub source_build: String,
    pub provenance: String,
    pub source_tag: String,
}

#[derive(Debug, Clone)]
pub struct Bundle {
    pub root: PathBuf,
    pub manifest: BundleManifest,
    pub system: PathBuf,
    pub system_ext: PathBuf,
    pub product: PathBuf,
    pub vendor: PathBuf,
    pub apex: PathBuf,
    pub linkerconfig: PathBuf,
    pub property_info: PathBuf,
}

impl Bundle {
    pub fn load(root: &Path) -> Result<Self, String> {
        let root_abs =
            fs::canonicalize(root).map_err(|e| format!("bundle root {}: {e}", root.display()))?;
        let manifest_text = fs::read_to_string(root_abs.join("manifest.toml"))
            .map_err(|e| format!("read bundle manifest: {e}"))?;
        let manifest: BundleManifest =
            toml::from_str(&manifest_text).map_err(|e| format!("parse bundle manifest: {e}"))?;
        if manifest.schema != 1 {
            return Err(format!(
                "unsupported bundle manifest schema {} (expected 1)",
                manifest.schema
            ));
        }
        if !manifest.android_version.starts_with("17") {
            return Err(format!(
                "bundle Android version {:?} is not Android 17",
                manifest.android_version
            ));
        }
        let dir = |name: &str| -> Result<PathBuf, String> {
            let p = root_abs.join(name);
            let md = fs::metadata(&p).map_err(|e| format!("bundle {name}: {e}"))?;
            if !md.is_dir() {
                return Err(format!("bundle {name} is not a directory"));
            }
            fs::canonicalize(&p).map_err(|e| format!("resolve bundle {name}: {e}"))
        };
        let system = dir("system")?;
        let system_ext = dir("system_ext")?;
        let product = dir("product")?;
        let vendor = dir("vendor")?;
        let apex = dir("apex")?;
        let linkerconfig = dir("linkerconfig")?;
        let property_info = root_abs.join("property_info");
        let md = fs::metadata(&property_info).map_err(|e| format!("bundle property_info: {e}"))?;
        if !md.is_file() {
            return Err("bundle property_info is not a file".into());
        }
        // /system/bin/linker64 is normally an absolute symlink to
        // /apex/com.android.runtime/bin/linker64; it is resolved inside the
        // session root, so validate the link itself and the apex target.
        fs::symlink_metadata(system.join("bin/linker64"))
            .map_err(|_| "bundle system/bin/linker64 missing".to_string())?;
        if !fs::metadata(apex.join("com.android.runtime/bin/linker64")).is_ok() {
            return Err("bundle apex/com.android.runtime/bin/linker64 missing".into());
        }
        if !linkerconfig.join("ld.config.txt").is_file() {
            return Err("bundle linkerconfig/ld.config.txt missing".into());
        }
        Ok(Self {
            root: root_abs,
            manifest,
            system,
            system_ext,
            product,
            vendor,
            apex,
            linkerconfig,
            property_info,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn fixture(tag: &str, manifest: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "droidlinux-bundle-test-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        for d in [
            "system/bin",
            "system_ext",
            "product",
            "vendor",
            "apex/com.android.runtime/bin",
            "linkerconfig",
        ] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::write(dir.join("manifest.toml"), manifest).unwrap();
        fs::write(dir.join("property_info"), "example.ctrl=\n").unwrap();
        fs::write(dir.join("linkerconfig/ld.config.txt"), "# test\n").unwrap();
        fs::write(dir.join("apex/com.android.runtime/bin/linker64"), b"linker").unwrap();
        // Guest-absolute symlink, as in the Android system image.
        symlink(
            "/apex/com.android.runtime/bin/linker64",
            dir.join("system/bin/linker64"),
        )
        .unwrap();
        dir
    }

    const GOOD: &str = r#"schema = 1
android_version = "17"
source_build = "TEST.BUILD"
provenance = "unit-test"
source_tag = "android-17.0.0_r2"
"#;

    #[test]
    fn loads_valid_bundle_contract() {
        let dir = fixture("ok", GOOD);
        let b = Bundle::load(&dir).unwrap();
        assert_eq!(b.manifest.android_version, "17");
        assert_eq!(b.manifest.schema, 1);
        assert!(b.system.ends_with("system"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_wrong_android_or_schema_and_missing_parts() {
        let dir = fixture("badver", &GOOD.replace("= \"17\"", "= \"16\""));
        assert!(Bundle::load(&dir).unwrap_err().contains("not Android 17"));
        let _ = fs::remove_dir_all(dir);

        let dir = fixture("bad_schema", &GOOD.replace("schema = 1", "schema = 2"));
        assert!(Bundle::load(&dir).unwrap_err().contains("schema 2"));
        let _ = fs::remove_dir_all(dir);

        let dir = fixture("missing_linker", GOOD);
        fs::remove_file(dir.join("system/bin/linker64")).unwrap();
        assert!(Bundle::load(&dir).unwrap_err().contains("linker64 missing"));
        let _ = fs::remove_dir_all(dir);

        let dir = fixture("missing_info", GOOD);
        fs::remove_file(dir.join("property_info")).unwrap();
        assert!(Bundle::load(&dir).unwrap_err().contains("property_info"));
        let _ = fs::remove_dir_all(dir);
    }
}
