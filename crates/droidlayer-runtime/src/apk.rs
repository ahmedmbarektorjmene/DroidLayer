//! APK inspection and preflight validation for the Android domain.
//!
//! This module performs host-side static preflight only. It never installs an
//! APK and never fabricates PackageManager state: actual installation must go
//! through Android's PackageManager/installd inside a running Android session.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The only Android ABI supported by this x86_64 runtime.
pub const SUPPORTED_ABI: &str = "x86_64";
/// Conservative upper bound for a single APK accepted by the host preflight.
pub const MAX_APK_BYTES: u64 = 4 * 1024 * 1024 * 1024;

const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_XML_TYPE: u16 = 0x0003;
const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
const RES_XML_END_ELEMENT_TYPE: u16 = 0x0103;

const TYPE_REFERENCE: u8 = 0x01;
const TYPE_STRING: u8 = 0x03;
const TYPE_INT_DEC: u8 = 0x10;
const TYPE_INT_HEX: u8 = 0x11;
const TYPE_INT_BOOLEAN: u8 = 0x12;

const APK_SIG_BLOCK_MAGIC: &[u8; 16] = b"APK Sig Block 42";
const APK_SIG_SCHEME_V2_ID: u32 = 0x7109_871a;
const APK_SIG_SCHEME_V3_ID: u32 = 0xf053_68c0;
const APK_SIG_SCHEME_V31_ID: u32 = 0x1b93_ad61;

/// Structured APK/preflight error with a stable machine-readable code.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApkError {
    pub code: String,
    pub message: String,
}

impl ApkError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ApkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApkError {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActivityInfo {
    pub name: String,
    pub exported: Option<bool>,
    pub launcher: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApkInfo {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub package_name: String,
    pub version_code: Option<u64>,
    pub version_name: Option<String>,
    /// Resolved application label used for host desktop shortcuts.
    pub application_label: Option<String>,
    /// Resolved application icon ZIP entry path (best available raster density).
    pub application_icon: Option<String>,
    pub min_sdk: Option<u32>,
    pub target_sdk: Option<u32>,
    pub permissions: Vec<String>,
    pub native_abis: Vec<String>,
    pub native_libs: Vec<String>,
    pub selected_abi: Option<String>,
    pub activities: Vec<ActivityInfo>,
    pub launcher_activity: Option<String>,
    pub is_split: bool,
    pub split_name: Option<String>,
    pub requires_splits: bool,
    pub signature_schemes: Vec<String>,
    pub extract_native_libs: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallPreflight {
    pub package_name: String,
    pub version_code: Option<u64>,
    pub version_name: Option<String>,
    pub min_sdk: Option<u32>,
    pub target_sdk: Option<u32>,
    pub launcher_activity: Option<String>,
    pub selected_abi: Option<String>,
    pub permissions: Vec<String>,
    pub signature_schemes: Vec<String>,
    pub apk_sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default)]
struct Attr {
    name: String,
    raw_value: Option<String>,
    data_type: u8,
    data: u32,
}

impl Attr {
    fn as_string(&self, pool: &StringPool) -> Option<String> {
        if let Some(raw) = &self.raw_value {
            if !raw.is_empty() {
                return Some(raw.clone());
            }
        }
        if self.data_type == TYPE_STRING {
            pool.get(self.data as usize).map(|s| s.to_string())
        } else if self.data_type == TYPE_INT_DEC || self.data_type == TYPE_INT_HEX {
            Some(self.data.to_string())
        } else if self.data_type == TYPE_INT_BOOLEAN {
            Some(if self.data != 0 { "true" } else { "false" }.to_string())
        } else if self.data_type == TYPE_REFERENCE {
            None
        } else {
            self.raw_value.clone()
        }
    }

    fn as_u64(&self, pool: &StringPool) -> Option<u64> {
        match self.data_type {
            TYPE_INT_DEC | TYPE_INT_HEX => Some(u64::from(self.data)),
            TYPE_STRING => self
                .as_string(pool)
                .and_then(|s| parse_int_literal(&s))
                .map(|v| v as u64),
            _ => self
                .raw_value
                .as_deref()
                .and_then(parse_int_literal)
                .map(|v| v as u64),
        }
    }

    fn as_bool(&self, pool: &StringPool) -> Option<bool> {
        match self.data_type {
            TYPE_INT_BOOLEAN => Some(self.data != 0),
            TYPE_INT_DEC | TYPE_INT_HEX => Some(self.data != 0),
            TYPE_STRING => match self.as_string(pool)?.as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            },
            _ => self.raw_value.as_deref().and_then(|s| match s {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            }),
        }
    }
}

fn parse_int_literal(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

#[derive(Debug, Default)]
struct StringPool {
    strings: Vec<String>,
}

impl StringPool {
    fn get(&self, idx: usize) -> Option<&str> {
        self.strings.get(idx).map(|s| s.as_str())
    }
}

fn rd_u16(d: &[u8], off: usize) -> Option<u16> {
    let b = d.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn rd_u32(d: &[u8], off: usize) -> Option<u32> {
    let b = d.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn parse_string_pool(chunk: &[u8]) -> Result<StringPool, ApkError> {
    if chunk.len() < 28 {
        return Err(ApkError::new(
            "MalformedManifest",
            "string pool chunk is truncated",
        ));
    }
    let string_count = rd_u32(chunk, 8).unwrap_or(0) as usize;
    let flags = rd_u32(chunk, 16).unwrap_or(0);
    let strings_start = rd_u32(chunk, 20).unwrap_or(0) as usize;
    let header_size = rd_u16(chunk, 2).unwrap_or(28) as usize;
    let utf8 = (flags & 0x100) != 0;
    let offsets_end = header_size
        .checked_add(string_count.checked_mul(4).ok_or_else(|| {
            ApkError::new("MalformedManifest", "string pool offset table overflows")
        })?)
        .ok_or_else(|| ApkError::new("MalformedManifest", "string pool offset table overflows"))?;
    if offsets_end > chunk.len() {
        return Err(ApkError::new(
            "MalformedManifest",
            "string pool offset table exceeds chunk",
        ));
    }
    let strings_base = strings_start;
    if strings_base > chunk.len() {
        return Err(ApkError::new(
            "MalformedManifest",
            "string pool data offset exceeds chunk",
        ));
    }
    let mut strings = Vec::with_capacity(string_count);
    for i in 0..string_count {
        let off = rd_u32(chunk, header_size + i * 4).unwrap_or(0) as usize;
        let mut p = strings_base
            .checked_add(off)
            .ok_or_else(|| ApkError::new("MalformedManifest", "string offset overflow"))?;
        if p >= chunk.len() {
            return Err(ApkError::new(
                "MalformedManifest",
                "string offset points outside string pool",
            ));
        }
        if utf8 {
            // UTF-16 length prefix (1 or 2 bytes).
            let b0 = chunk[p];
            p += 1;
            let _utf16_len = if b0 & 0x80 != 0 {
                if p >= chunk.len() {
                    return Err(ApkError::new(
                        "MalformedManifest",
                        "truncated UTF-8 string length",
                    ));
                }
                let b1 = chunk[p];
                p += 1;
                ((u32::from(b0 & 0x7f)) << 8) | u32::from(b1)
            } else {
                u32::from(b0)
            };
            if p >= chunk.len() {
                return Err(ApkError::new(
                    "MalformedManifest",
                    "truncated UTF-8 string byte length",
                ));
            }
            let c0 = chunk[p];
            p += 1;
            let byte_len = if c0 & 0x80 != 0 {
                if p >= chunk.len() {
                    return Err(ApkError::new(
                        "MalformedManifest",
                        "truncated UTF-8 string byte length",
                    ));
                }
                let c1 = chunk[p];
                p += 1;
                ((usize::from(c0 & 0x7f)) << 8) | usize::from(c1)
            } else {
                usize::from(c0)
            };
            let end = p
                .checked_add(byte_len)
                .ok_or_else(|| ApkError::new("MalformedManifest", "string length overflow"))?;
            let bytes = chunk
                .get(p..end)
                .ok_or_else(|| ApkError::new("MalformedManifest", "string data exceeds chunk"))?;
            strings.push(String::from_utf8_lossy(bytes).into_owned());
        } else {
            let w0 = rd_u16(chunk, p).ok_or_else(|| {
                ApkError::new("MalformedManifest", "truncated UTF-16 string length")
            })?;
            p += 2;
            let unit_len = if w0 & 0x8000 != 0 {
                let w1 = rd_u16(chunk, p).ok_or_else(|| {
                    ApkError::new("MalformedManifest", "truncated UTF-16 string length")
                })?;
                p += 2;
                (usize::from(w0 & 0x7fff) << 16) | usize::from(w1)
            } else {
                usize::from(w0)
            };
            let byte_len = unit_len
                .checked_mul(2)
                .ok_or_else(|| ApkError::new("MalformedManifest", "string length overflow"))?;
            let end = p
                .checked_add(byte_len)
                .ok_or_else(|| ApkError::new("MalformedManifest", "string length overflow"))?;
            let bytes = chunk
                .get(p..end)
                .ok_or_else(|| ApkError::new("MalformedManifest", "string data exceeds chunk"))?;
            let mut units = Vec::with_capacity(unit_len);
            for pair in bytes.chunks_exact(2) {
                units.push(u16::from_le_bytes([pair[0], pair[1]]));
            }
            strings.push(String::from_utf16_lossy(&units));
        }
    }
    Ok(StringPool { strings })
}

#[derive(Debug, Clone)]
enum ManifestText {
    Literal(String),
    Resource(u32),
}

#[derive(Debug, Default)]
struct ManifestData {
    package_name: String,
    version_code: Option<u64>,
    version_name: Option<String>,
    application_label: Option<ManifestText>,
    application_icon: Option<ManifestText>,
    min_sdk: Option<u32>,
    target_sdk: Option<u32>,
    permissions: Vec<String>,
    activities: Vec<ActivityInfo>,
    is_split: bool,
    split_name: Option<String>,
    requires_splits: bool,
    extract_native_libs: Option<bool>,
}

#[derive(Debug)]
struct ActivityBuilder {
    name: String,
    exported: Option<bool>,
    enabled: bool,
    has_main: bool,
    has_launcher: bool,
}

fn parse_axml_manifest(data: &[u8]) -> Result<ManifestData, ApkError> {
    if data.len() < 8 {
        return Err(ApkError::new(
            "MalformedManifest",
            "binary AndroidManifest.xml is truncated",
        ));
    }
    let root_type = rd_u16(data, 0).unwrap_or(0);
    let root_header = rd_u16(data, 2).unwrap_or(0) as usize;
    let root_size = rd_u32(data, 4).unwrap_or(0) as usize;
    if root_type != RES_XML_TYPE {
        return Err(ApkError::new(
            "MalformedManifest",
            format!("unexpected binary XML chunk type 0x{root_type:04x}"),
        ));
    }
    if root_header < 8 || root_size > data.len() || root_size < root_header {
        return Err(ApkError::new(
            "MalformedManifest",
            "invalid binary XML root header",
        ));
    }
    let mut pool = StringPool::default();
    let mut manifest = ManifestData::default();
    let mut stack: Vec<String> = Vec::new();
    let mut current_activity: Option<ActivityBuilder> = None;
    let mut saw_manifest = false;
    let mut off = root_header;
    while off + 8 <= root_size {
        let chunk_type = rd_u16(data, off).unwrap_or(0);
        let chunk_header = rd_u16(data, off + 2).unwrap_or(0) as usize;
        let chunk_size = rd_u32(data, off + 4).unwrap_or(0) as usize;
        if chunk_header < 8 || chunk_size < chunk_header || off + chunk_size > root_size {
            return Err(ApkError::new(
                "MalformedManifest",
                "invalid binary XML chunk header",
            ));
        }
        let chunk = &data[off..off + chunk_size];
        match chunk_type {
            RES_STRING_POOL_TYPE => {
                let parsed = parse_string_pool(chunk)?;
                if pool.strings.is_empty() {
                    pool = parsed;
                }
            }
            0x0180 => { /* resource map: attributes are matched by name string */ }
            RES_XML_START_ELEMENT_TYPE => {
                let (ns_idx, name_idx, attrs) = parse_start_element(chunk, pool.strings.len())?;
                let _ = ns_idx;
                let name = pool
                    .get(name_idx as usize)
                    .ok_or_else(|| {
                        ApkError::new("MalformedManifest", "element name index out of range")
                    })?
                    .to_string();
                let attrs = resolve_attrs(attrs, &pool)?;
                stack.push(name.clone());
                let path: Vec<&str> = stack.iter().map(|s| s.as_str()).collect();
                match path.as_slice() {
                    ["manifest"] => {
                        saw_manifest = true;
                        manifest.package_name = attr_str(&attrs, "package").unwrap_or_default();
                        manifest.version_code = attr_u64(&attrs, &pool, "versionCode");
                        manifest.version_name = attr_str(&attrs, "versionName");
                        manifest.split_name = attr_str(&attrs, "split").filter(|s| !s.is_empty());
                        manifest.is_split = manifest.split_name.is_some()
                            || attr_bool(&attrs, &pool, "isFeatureSplit").unwrap_or(false);
                    }
                    ["manifest", "uses-sdk"] => {
                        manifest.min_sdk = attr_u64(&attrs, &pool, "minSdkVersion")
                            .and_then(|v| u32::try_from(v).ok());
                        manifest.target_sdk = attr_u64(&attrs, &pool, "targetSdkVersion")
                            .and_then(|v| u32::try_from(v).ok());
                    }
                    ["manifest", "uses-permission"]
                    | ["manifest", "uses-permission-sdk-23"]
                    | ["manifest", "uses-permission-sdk-m"] => {
                        if let Some(name) = attr_str(&attrs, "name") {
                            if !name.is_empty() {
                                manifest.permissions.push(name);
                            }
                        }
                    }
                    ["manifest", "application"] => {
                        manifest.extract_native_libs =
                            attr_bool(&attrs, &pool, "extractNativeLibs");
                        manifest.application_label = attr_text(&attrs, "label");
                        manifest.application_icon =
                            attr_text(&attrs, "icon").or_else(|| attr_text(&attrs, "roundIcon"));
                    }
                    ["manifest", "application", "meta-data"] => {
                        if attr_str(&attrs, "name").as_deref()
                            == Some("com.android.vending.splits.required")
                            && attr_bool(&attrs, &pool, "value").unwrap_or(false)
                        {
                            manifest.requires_splits = true;
                        }
                    }
                    ["manifest", "application", "activity"]
                    | ["manifest", "application", "activity-alias"] => {
                        let raw_name = attr_str(&attrs, "name").unwrap_or_default();
                        if !raw_name.is_empty() {
                            let name = resolve_component(&manifest.package_name, &raw_name);
                            current_activity = Some(ActivityBuilder {
                                name,
                                exported: attr_bool(&attrs, &pool, "exported"),
                                enabled: attr_bool(&attrs, &pool, "enabled").unwrap_or(true),
                                has_main: false,
                                has_launcher: false,
                            });
                        }
                    }
                    [
                        "manifest",
                        "application",
                        "activity",
                        "intent-filter",
                        "action",
                    ]
                    | [
                        "manifest",
                        "application",
                        "activity-alias",
                        "intent-filter",
                        "action",
                    ] => {
                        if attr_str(&attrs, "name").as_deref() == Some("android.intent.action.MAIN")
                        {
                            if let Some(a) = current_activity.as_mut() {
                                a.has_main = true;
                            }
                        }
                    }
                    [
                        "manifest",
                        "application",
                        "activity",
                        "intent-filter",
                        "category",
                    ]
                    | [
                        "manifest",
                        "application",
                        "activity-alias",
                        "intent-filter",
                        "category",
                    ] => {
                        if attr_str(&attrs, "name").as_deref()
                            == Some("android.intent.category.LAUNCHER")
                        {
                            if let Some(a) = current_activity.as_mut() {
                                a.has_launcher = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            RES_XML_END_ELEMENT_TYPE => {
                let path: Vec<String> = stack.clone();
                let ends_activity = path.len() == 3
                    && path[0] == "manifest"
                    && path[1] == "application"
                    && (path[2] == "activity" || path[2] == "activity-alias");
                if current_activity.is_some() && ends_activity {
                    if let Some(a) = current_activity.take() {
                        manifest.activities.push(ActivityInfo {
                            name: a.name,
                            exported: a.exported,
                            launcher: a.enabled && a.has_main && a.has_launcher,
                        });
                    }
                }
                stack.pop();
            }
            _ => {}
        }
        off += chunk_size;
    }
    if !saw_manifest {
        return Err(ApkError::new(
            "MalformedManifest",
            "binary AndroidManifest.xml has no <manifest> element",
        ));
    }
    if manifest.package_name.is_empty() {
        return Err(ApkError::new(
            "MalformedManifest",
            "AndroidManifest.xml does not declare a package name",
        ));
    }
    manifest.permissions.sort();
    manifest.permissions.dedup();
    Ok(manifest)
}

fn parse_start_element(
    chunk: &[u8],
    string_count: usize,
) -> Result<(u32, u32, Vec<Attr>), ApkError> {
    if chunk.len() < 36 {
        return Err(ApkError::new(
            "MalformedManifest",
            "start element chunk is truncated",
        ));
    }
    let header_size = rd_u16(chunk, 2).unwrap_or(16) as usize;
    let ext = header_size;
    let ns_idx = rd_u32(chunk, ext).unwrap_or(0);
    let name_idx = rd_u32(chunk, ext + 4).unwrap_or(0);
    let attr_start = rd_u16(chunk, ext + 8).unwrap_or(20) as usize;
    let attr_size = rd_u16(chunk, ext + 10).unwrap_or(20) as usize;
    let attr_count = rd_u16(chunk, ext + 12).unwrap_or(0) as usize;
    if attr_size < 20 {
        return Err(ApkError::new(
            "MalformedManifest",
            "invalid attribute size in binary XML",
        ));
    }
    let base = ext
        .checked_add(attr_start)
        .ok_or_else(|| ApkError::new("MalformedManifest", "attribute offset overflow"))?;
    let mut attrs = Vec::with_capacity(attr_count);
    for i in 0..attr_count {
        let a = base
            .checked_add(
                i.checked_mul(attr_size).ok_or_else(|| {
                    ApkError::new("MalformedManifest", "attribute offset overflow")
                })?,
            )
            .ok_or_else(|| ApkError::new("MalformedManifest", "attribute offset overflow"))?;
        let end = a + 20;
        if end > chunk.len() {
            return Err(ApkError::new(
                "MalformedManifest",
                "attribute exceeds start element chunk",
            ));
        }
        let name_idx = rd_u32(chunk, a + 4).unwrap_or(0);
        let raw_idx = rd_u32(chunk, a + 8).unwrap_or(u32::MAX);
        let data_type = chunk[a + 15];
        let data = rd_u32(chunk, a + 16).unwrap_or(0);
        if name_idx as usize >= string_count && string_count > 0 {
            return Err(ApkError::new(
                "MalformedManifest",
                "attribute name index out of range",
            ));
        }
        let _ = raw_idx;
        attrs.push(Attr {
            name: String::new(),
            raw_value: None,
            data_type,
            data,
        });
        // Stash the raw name index in a side channel using a second pass below.
        let last = attrs.last_mut().unwrap();
        last.name = format!("__idx:{name_idx}:{raw_idx}");
    }
    Ok((ns_idx, name_idx, attrs))
}

fn resolve_attrs(attrs: Vec<Attr>, pool: &StringPool) -> Result<Vec<Attr>, ApkError> {
    let mut out = Vec::with_capacity(attrs.len());
    for mut a in attrs {
        let parts: Vec<&str> = a.name.split(':').collect();
        if parts.len() != 3 || parts[0] != "__idx" {
            return Err(ApkError::new(
                "MalformedManifest",
                "internal attribute decoding error",
            ));
        }
        let name_idx: u32 = parts[1].parse().unwrap_or(u32::MAX);
        let raw_idx: u32 = parts[2].parse().unwrap_or(u32::MAX);
        let name = pool
            .get(name_idx as usize)
            .ok_or_else(|| ApkError::new("MalformedManifest", "attribute name index out of range"))?
            .to_string();
        let raw_value = if raw_idx == u32::MAX {
            None
        } else {
            pool.get(raw_idx as usize).map(|s| s.to_string())
        };
        a.name = name;
        a.raw_value = raw_value;
        if a.raw_value.is_none() && a.data_type == TYPE_STRING {
            a.raw_value = pool.get(a.data as usize).map(|s| s.to_string());
        }
        out.push(a);
    }
    Ok(out)
}

fn attr_text(attrs: &[Attr], name: &str) -> Option<ManifestText> {
    let attr = attrs.iter().find(|a| a.name == name)?;
    if attr.data_type == TYPE_REFERENCE && attr.data != 0 {
        return Some(ManifestText::Resource(attr.data));
    }
    attr.raw_value
        .as_ref()
        .filter(|s| !s.is_empty())
        .cloned()
        .map(ManifestText::Literal)
}

fn attr_str(attrs: &[Attr], name: &str) -> Option<String> {
    // String attributes are resolved without the pool because raw strings are
    // already decoded; typed strings are uncommon in these manifest fields.
    attrs
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.raw_value.clone())
}

fn attr_u64(attrs: &[Attr], pool: &StringPool, name: &str) -> Option<u64> {
    attrs
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.as_u64(pool))
}

fn attr_bool(attrs: &[Attr], pool: &StringPool, name: &str) -> Option<bool> {
    attrs
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.as_bool(pool))
}

const RES_TABLE_TYPE: u16 = 0x0002;
const RES_TABLE_PACKAGE_TYPE: u16 = 0x0200;
const RES_TABLE_TYPE_TYPE: u16 = 0x0201;
const TYPE_NULL: u8 = 0x00;
const TYPE_DYNAMIC_REFERENCE: u8 = 0x07;
const RES_TABLE_TYPE_FLAG_SPARSE: u8 = 0x01;
const RES_TABLE_TYPE_FLAG_OFFSET16: u8 = 0x02;

#[derive(Debug)]
struct ResTypeChunk {
    type_id: u8,
    flags: u8,
    entry_count: u32,
    header_size: usize,
    entries_start: usize,
    chunk_offset: usize,
    is_default_config: bool,
    density: u16,
}

#[derive(Debug)]
struct ResPackage {
    id: u32,
    type_chunks: Vec<ResTypeChunk>,
}

#[derive(Debug, Default)]
struct ResourceTable {
    data: Vec<u8>,
    global_strings: Vec<String>,
    packages: Vec<ResPackage>,
}

enum ResolvedValue {
    String(String),
    Reference(u32),
    Other,
}

impl ResourceTable {
    fn parse(data: Vec<u8>) -> Option<Self> {
        if data.len() < 12 || rd_u16(&data, 0)? != RES_TABLE_TYPE {
            return None;
        }
        let header_size = rd_u16(&data, 2)? as usize;
        let total_size = rd_u32(&data, 4)? as usize;
        if header_size < 12 || header_size > data.len() || total_size > data.len() {
            return None;
        }
        let mut table = ResourceTable {
            data,
            global_strings: Vec::new(),
            packages: Vec::new(),
        };
        let mut off = header_size;
        while off + 8 <= total_size {
            let chunk_type = rd_u16(&table.data, off)?;
            let chunk_header = rd_u16(&table.data, off + 2)? as usize;
            let chunk_size = rd_u32(&table.data, off + 4)? as usize;
            if chunk_header < 8 || chunk_size < chunk_header || off + chunk_size > total_size {
                break;
            }
            match chunk_type {
                RES_STRING_POOL_TYPE => {
                    if table.global_strings.is_empty() {
                        if let Ok(pool) = parse_string_pool(&table.data[off..off + chunk_size]) {
                            table.global_strings = pool.strings;
                        }
                    }
                }
                RES_TABLE_PACKAGE_TYPE => {
                    if let Some(pkg) = parse_resource_package(&table.data, off, chunk_size) {
                        table.packages.push(pkg);
                    }
                }
                _ => {}
            }
            off += chunk_size;
        }
        Some(table)
    }

    fn resolve_string(&self, res_id: u32) -> Option<String> {
        let mut current = res_id;
        for _ in 0..8 {
            match self.lookup(current)? {
                ResolvedValue::String(s) => return Some(s),
                ResolvedValue::Reference(next) if next != 0 && next != current => {
                    current = next;
                }
                _ => return None,
            }
        }
        None
    }

    /// Resolve a resource to the best raster file path in the APK. Android
    /// ships legacy launcher icons per density alongside anydpi adaptive XML
    /// icons; pick the highest-density raster (PNG/WebP/JPEG) and fall back to
    /// resource references if needed.
    fn resolve_file(&self, res_id: u32) -> Option<String> {
        let mut current = res_id;
        for _ in 0..8 {
            let pkg_id = (current >> 24) & 0xff;
            let type_id = ((current >> 16) & 0xff) as u8;
            let entry_idx = (current & 0xffff) as u16;
            let Some(pkg) = self.packages.iter().find(|p| p.id == pkg_id) else {
                return None;
            };
            let mut best: Option<(u32, String)> = None;
            let mut reference = None;
            for chunk in &pkg.type_chunks {
                if chunk.type_id != type_id {
                    continue;
                }
                let Some(value) = self.value_at(chunk, entry_idx) else {
                    continue;
                };
                match value {
                    ResolvedValue::String(s) => {
                        let Some(rank) = raster_extension_rank(&s) else {
                            continue;
                        };
                        let score = rank * 1_000_000 + chunk.density as u32;
                        if best.as_ref().map_or(true, |(b, _)| score > *b) {
                            best = Some((score, s));
                        }
                    }
                    ResolvedValue::Reference(next)
                        if next != 0 && next != current && reference.is_none() =>
                    {
                        reference = Some(next);
                    }
                    _ => {}
                }
            }
            if let Some((_, path)) = best {
                return Some(path);
            }
            current = reference?;
        }
        None
    }

    fn lookup(&self, res_id: u32) -> Option<ResolvedValue> {
        let pkg_id = (res_id >> 24) & 0xff;
        let type_id = ((res_id >> 16) & 0xff) as u8;
        let entry_idx = (res_id & 0xffff) as u16;
        let pkg = self.packages.iter().find(|p| p.id == pkg_id)?;
        let mut selected: Option<&ResTypeChunk> = None;
        for chunk in &pkg.type_chunks {
            if chunk.type_id != type_id {
                continue;
            }
            if chunk.is_default_config {
                selected = Some(chunk);
                break;
            }
            if selected.is_none() {
                selected = Some(chunk);
            }
        }
        let chunk = selected?;
        self.value_at(chunk, entry_idx)
    }

    fn value_at(&self, chunk: &ResTypeChunk, entry_idx: u16) -> Option<ResolvedValue> {
        let entry_off = self.entry_offset(chunk, entry_idx)?;
        let base = chunk
            .chunk_offset
            .checked_add(chunk.entries_start)?
            .checked_add(entry_off)?;
        let entry_size = rd_u16(&self.data, base)? as usize;
        let entry_flags = rd_u16(&self.data, base + 2)?;
        if entry_flags & 0x0001 != 0 || entry_flags & 0x0008 != 0 || entry_size < 8 {
            return None;
        }
        let value_pos = base.checked_add(entry_size)?;
        if value_pos + 8 > self.data.len() {
            return None;
        }
        let data_type = self.data[value_pos + 3];
        let data = rd_u32(&self.data, value_pos + 4)?;
        match data_type {
            TYPE_STRING => self
                .global_strings
                .get(data as usize)
                .cloned()
                .map(ResolvedValue::String),
            TYPE_REFERENCE | TYPE_DYNAMIC_REFERENCE => Some(ResolvedValue::Reference(data)),
            TYPE_NULL => Some(ResolvedValue::Other),
            _ => Some(ResolvedValue::Other),
        }
    }

    fn entry_offset(&self, chunk: &ResTypeChunk, entry_idx: u16) -> Option<usize> {
        let offsets_pos = chunk.chunk_offset.checked_add(chunk.header_size)?;
        let entries_pos = chunk.chunk_offset.checked_add(chunk.entries_start)?;
        if chunk.flags & RES_TABLE_TYPE_FLAG_SPARSE != 0 {
            let mut p = offsets_pos;
            for _ in 0..chunk.entry_count {
                let idx = rd_u16(&self.data, p)?;
                let off = rd_u16(&self.data, p + 2)?;
                if idx == entry_idx {
                    if off == 0xffff {
                        return None;
                    }
                    return Some((off as usize) * 4);
                }
                p += 4;
            }
            return None;
        }
        if entry_idx as u32 >= chunk.entry_count {
            return None;
        }
        if chunk.flags & RES_TABLE_TYPE_FLAG_OFFSET16 != 0 {
            let upos = offsets_pos.checked_add((entry_idx as usize) * 2)?;
            let off = rd_u16(&self.data, upos)?;
            if off == 0xffff {
                return None;
            }
            return Some((off as usize) * 4);
        }
        let upos = offsets_pos.checked_add((entry_idx as usize) * 4)?;
        let off = rd_u32(&self.data, upos)?;
        if off == 0xffff_ffff || (upos + 4) > entries_pos {
            return None;
        }
        Some(off as usize)
    }
}

fn parse_resource_package(data: &[u8], pkg_off: usize, pkg_size: usize) -> Option<ResPackage> {
    let header_size = rd_u16(data, pkg_off + 2)? as usize;
    if header_size < 284 || header_size > pkg_size {
        return None;
    }
    let id = rd_u32(data, pkg_off + 8)?;
    let mut type_chunks = Vec::new();
    let mut off = pkg_off + header_size;
    let end = pkg_off + pkg_size;
    while off + 8 <= end {
        let chunk_type = rd_u16(data, off)?;
        let chunk_header = rd_u16(data, off + 2)? as usize;
        let chunk_size = rd_u32(data, off + 4)? as usize;
        if chunk_header < 8 || chunk_size < chunk_header || off + chunk_size > end {
            break;
        }
        if chunk_type == RES_TABLE_TYPE_TYPE {
            if let Some(chunk) = parse_res_type_chunk(data, off, chunk_header, chunk_size) {
                type_chunks.push(chunk);
            }
        }
        off += chunk_size;
    }
    Some(ResPackage { id, type_chunks })
}

fn parse_res_type_chunk(
    data: &[u8],
    off: usize,
    header_size: usize,
    chunk_size: usize,
) -> Option<ResTypeChunk> {
    if chunk_size < 24 || off + chunk_size > data.len() {
        return None;
    }
    let type_id = data[off + 8];
    let flags = data[off + 9];
    let entry_count = rd_u32(data, off + 12)?;
    let entries_start = rd_u32(data, off + 16)? as usize;
    if entries_start > chunk_size || header_size > entries_start {
        return None;
    }
    let config_size = rd_u32(data, off + 20)? as usize;
    let config_end = 20usize.checked_add(config_size)?;
    if config_size < 4 || config_end > header_size {
        return None;
    }
    let is_default_config = data[off + 24..off + config_end].iter().all(|b| *b == 0);
    // ResTable_config::density is a u16 at offset 14 of the config struct.
    let density = if config_size >= 16 {
        rd_u16(data, off + 20 + 14).unwrap_or(0)
    } else {
        0
    };
    Some(ResTypeChunk {
        type_id,
        flags,
        entry_count,
        header_size,
        entries_start,
        chunk_offset: off,
        is_default_config,
        density,
    })
}

fn raster_extension_rank(path: &str) -> Option<u32> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        Some(3)
    } else if lower.ends_with(".webp") {
        Some(2)
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some(1)
    } else {
        None
    }
}

fn resolve_component(package: &str, raw: &str) -> String {
    if raw.starts_with('.') {
        format!("{package}{raw}")
    } else if !raw.contains('.') {
        format!("{package}.{raw}")
    } else {
        raw.to_string()
    }
}

/// Inspect an APK file and return parsed metadata. Does not install or modify
/// any Android state.
pub fn inspect_apk(path: &Path) -> Result<ApkInfo, ApkError> {
    let mut file = File::open(path)
        .map_err(|e| ApkError::new("IoError", format!("cannot open {}: {e}", path.display())))?;
    let meta = file
        .metadata()
        .map_err(|e| ApkError::new("IoError", format!("cannot stat {}: {e}", path.display())))?;
    if !meta.is_file() {
        return Err(ApkError::new(
            "NotAFile",
            format!("{} is not a regular file", path.display()),
        ));
    }
    let size_bytes = meta.len();
    if size_bytes == 0 {
        return Err(ApkError::new("EmptyApk", "APK file is empty"));
    }
    if size_bytes > MAX_APK_BYTES {
        return Err(ApkError::new(
            "ApkTooLarge",
            format!("APK is {size_bytes} bytes; limit is {MAX_APK_BYTES}"),
        ));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| ApkError::new("IoError", format!("read {}: {e}", path.display())))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let sha256 = hex_encode(&hasher.finalize());
    file.seek(SeekFrom::Start(0))
        .map_err(|e| ApkError::new("IoError", format!("seek {}: {e}", path.display())))?;

    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        ApkError::new(
            "InvalidZip",
            format!("{} is not a valid ZIP/APK archive: {e}", path.display()),
        )
    })?;

    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| ApkError::new("InvalidZip", format!("ZIP entry {i} unreadable: {e}")))?;
        names.push(
            entry
                .name()
                .map_err(|e| ApkError::new("InvalidZip", format!("ZIP entry name {i}: {e}")))?
                .to_string(),
        );
    }

    let manifest_bytes = {
        let mut mf = archive.by_name("AndroidManifest.xml").map_err(|_| {
            ApkError::new("MissingManifest", "APK has no AndroidManifest.xml entry")
        })?;
        let mut out = Vec::new();
        let limit = 64 * 1024 * 1024usize;
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = mf.read(&mut chunk).map_err(|e| {
                ApkError::new(
                    "MalformedManifest",
                    format!("read AndroidManifest.xml: {e}"),
                )
            })?;
            if n == 0 {
                break;
            }
            if out.len() + n > limit {
                return Err(ApkError::new(
                    "MalformedManifest",
                    "AndroidManifest.xml is unreasonably large",
                ));
            }
            out.extend_from_slice(&chunk[..n]);
        }
        out
    };
    let manifest = parse_axml_manifest(&manifest_bytes)?;

    let needs_resources = matches!(manifest.application_label, Some(ManifestText::Resource(_)))
        || matches!(manifest.application_icon, Some(ManifestText::Resource(_)));
    let resources = if needs_resources {
        archive
            .by_name("resources.arsc")
            .ok()
            .and_then(|mut entry| {
                let mut out = Vec::new();
                let limit = 256 * 1024 * 1024usize;
                let mut chunk = [0u8; 16 * 1024];
                loop {
                    let n = entry.read(&mut chunk).ok()?;
                    if n == 0 {
                        break;
                    }
                    if out.len() + n > limit {
                        return None;
                    }
                    out.extend_from_slice(&chunk[..n]);
                }
                Some(out)
            })
            .and_then(ResourceTable::parse)
    } else {
        None
    };

    let application_label = match &manifest.application_label {
        Some(ManifestText::Literal(s)) => Some(s.clone()),
        Some(ManifestText::Resource(id)) => resources
            .as_ref()
            .and_then(|table| table.resolve_string(*id)),
        None => None,
    };
    let application_icon = match &manifest.application_icon {
        Some(ManifestText::Resource(id)) => resources
            .as_ref()
            .and_then(|table| table.resolve_file(*id))
            .filter(|entry| names.iter().any(|name| name == entry)),
        _ => None,
    };

    let mut native_libs = Vec::new();
    let mut abi_set = std::collections::BTreeSet::new();
    for name in &names {
        if let Some(rest) = name.strip_prefix("lib/") {
            let mut parts = rest.split('/');
            if let (Some(abi), Some(file), None) = (parts.next(), parts.next(), parts.next()) {
                if !abi.is_empty() && file.ends_with(".so") {
                    abi_set.insert(abi.to_string());
                    native_libs.push(format!("lib/{abi}/{file}"));
                }
            }
        }
    }
    native_libs.sort();
    native_libs.dedup();
    let native_abis: Vec<String> = abi_set.into_iter().collect();
    let selected_abi = if native_abis.is_empty() {
        None
    } else if native_abis.iter().any(|a| a == SUPPORTED_ABI) {
        Some(SUPPORTED_ABI.to_string())
    } else {
        None
    };

    let mut signature_schemes = Vec::new();
    let has_v1_sf = names
        .iter()
        .any(|n| n.starts_with("META-INF/") && n.ends_with(".SF") && n.matches('/').count() == 1);
    let has_v1_sig = names.iter().any(|n| {
        n.starts_with("META-INF/")
            && n.matches('/').count() == 1
            && (n.ends_with(".RSA") || n.ends_with(".DSA") || n.ends_with(".EC"))
    });
    if has_v1_sf && has_v1_sig {
        signature_schemes.push("v1".to_string());
    }
    let mut f = archive.into_inner();
    let block_schemes = detect_signing_block(&mut f, size_bytes).unwrap_or_default();
    signature_schemes.extend(block_schemes);

    let launcher_activity = manifest
        .activities
        .iter()
        .find(|a| a.launcher)
        .map(|a| a.name.clone());

    Ok(ApkInfo {
        path: path.display().to_string(),
        size_bytes,
        sha256,
        package_name: manifest.package_name,
        version_code: manifest.version_code,
        version_name: manifest.version_name,
        application_label,
        application_icon,
        min_sdk: manifest.min_sdk,
        target_sdk: manifest.target_sdk,
        permissions: manifest.permissions,
        native_abis,
        native_libs,
        selected_abi,
        activities: manifest.activities,
        launcher_activity,
        is_split: manifest.is_split,
        split_name: manifest.split_name,
        requires_splits: manifest.requires_splits,
        signature_schemes,
        extract_native_libs: manifest.extract_native_libs,
    })
}

impl ApkInfo {
    fn validate_signature_and_abi(&self) -> Result<(), ApkError> {
        if self.signature_schemes.is_empty() {
            return Err(ApkError::new(
                "UnsignedApk",
                "APK has no APK Signature Scheme v1/v2/v3 signature",
            ));
        }
        if !self.native_abis.is_empty() && self.selected_abi.is_none() {
            return Err(ApkError::new(
                "UnsupportedAbi",
                format!(
                    "APK contains native ABIs [{}] but the runtime supports only {SUPPORTED_ABI}",
                    self.native_abis.join(", ")
                ),
            ));
        }
        Ok(())
    }

    fn install_preflight(&self) -> InstallPreflight {
        InstallPreflight {
            package_name: self.package_name.clone(),
            version_code: self.version_code,
            version_name: self.version_name.clone(),
            min_sdk: self.min_sdk,
            target_sdk: self.target_sdk,
            launcher_activity: self.launcher_activity.clone(),
            selected_abi: self.selected_abi.clone(),
            permissions: self.permissions.clone(),
            signature_schemes: self.signature_schemes.clone(),
            apk_sha256: self.sha256.clone(),
            size_bytes: self.size_bytes,
        }
    }

    /// Validate whether this APK is eligible for the current runtime's install
    /// preflight (x86_64, signed, single-APK, not a split/feature split).
    pub fn preflight(&self) -> Result<InstallPreflight, ApkError> {
        if self.is_split || self.requires_splits {
            return Err(ApkError::new(
                "UnsupportedSplitApk",
                format!(
                    "split/feature APK installs are not supported by single-APK preflight (split={:?}, requires_splits={})",
                    self.split_name, self.requires_splits
                ),
            ));
        }
        self.validate_signature_and_abi()?;
        Ok(self.install_preflight())
    }

    /// Base APK preflight for an APK bundle that supplies its split APKs.
    pub fn preflight_bundle_base(&self) -> Result<InstallPreflight, ApkError> {
        if self.is_split || self.split_name.is_some() {
            return Err(ApkError::new(
                "UnsupportedSplitApk",
                "bundle must contain a base APK, not a split APK",
            ));
        }
        self.validate_signature_and_abi()?;
        Ok(self.install_preflight())
    }

    /// Validate an individual split APK belonging to a bundle.
    pub fn preflight_split(&self) -> Result<(), ApkError> {
        if !self.is_split || self.split_name.as_deref().unwrap_or("").is_empty() {
            return Err(ApkError::new(
                "NotSplitApk",
                "bundle entry was expected to be a split APK",
            ));
        }
        self.validate_signature_and_abi()
    }
}

/// Inspect and run the install preflight, returning structured errors.
pub fn preflight_apk(path: &Path) -> Result<(ApkInfo, InstallPreflight), ApkError> {
    let info = inspect_apk(path)?;
    let preflight = info.preflight()?;
    Ok((info, preflight))
}

fn detect_signing_block(file: &mut File, file_len: u64) -> Result<Vec<String>, ApkError> {
    if file_len < 22 + 16 + 8 {
        return Ok(Vec::new());
    }
    let tail_len = file_len.min(65_557) as usize;
    let mut tail = vec![0u8; tail_len];
    file.seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| ApkError::new("IoError", format!("seek EOCD: {e}")))?;
    file.read_exact(&mut tail)
        .map_err(|e| ApkError::new("IoError", format!("read EOCD: {e}")))?;
    let mut eocd_pos = None;
    if tail_len >= 22 {
        for i in (0..=tail_len - 22).rev() {
            if tail[i] == 0x50 && tail[i + 1] == 0x4b && tail[i + 2] == 0x05 && tail[i + 3] == 0x06
            {
                eocd_pos = Some(i);
                break;
            }
        }
    }
    let Some(eocd) = eocd_pos else {
        return Ok(Vec::new());
    };
    if eocd + 20 > tail.len() {
        return Ok(Vec::new());
    }
    let cd_offset = rd_u32(&tail, eocd + 16).unwrap_or(0) as u64;
    if cd_offset == 0xffff_ffff || cd_offset < 32 || cd_offset > file_len {
        return Ok(Vec::new());
    }
    let footer_off = cd_offset - 24;
    let mut footer = [0u8; 24];
    file.seek(SeekFrom::Start(footer_off))
        .map_err(|e| ApkError::new("IoError", format!("seek signing footer: {e}")))?;
    file.read_exact(&mut footer)
        .map_err(|e| ApkError::new("IoError", format!("read signing footer: {e}")))?;
    if &footer[8..] != APK_SIG_BLOCK_MAGIC {
        return Ok(Vec::new());
    }
    let block_size = u64::from_le_bytes(footer[..8].try_into().unwrap());
    // APK Signing Block: [size:u64][pairs...][size:u64][magic:16]. The size
    // field excludes itself (so total size is size + 8).
    if block_size < 24
        || block_size > 256 * 1024 * 1024
        || block_size.checked_add(8).map_or(true, |t| t > cd_offset)
    {
        return Ok(Vec::new());
    }
    let block_start = cd_offset - (block_size + 8);
    let pairs_len = (block_size - 24) as usize;
    let mut pairs = vec![0u8; pairs_len];
    file.seek(SeekFrom::Start(block_start + 8))
        .map_err(|e| ApkError::new("IoError", format!("seek signing block: {e}")))?;
    file.read_exact(&mut pairs)
        .map_err(|e| ApkError::new("IoError", format!("read signing block: {e}")))?;
    let mut schemes = Vec::new();
    let mut p = 0usize;
    while p + 12 <= pairs.len() {
        let len = u64::from_le_bytes(pairs[p..p + 8].try_into().unwrap());
        p += 8;
        if len < 4 || len > (pairs.len() - p) as u64 {
            break;
        }
        let id = u32::from_le_bytes(pairs[p..p + 4].try_into().unwrap());
        match id {
            APK_SIG_SCHEME_V2_ID => schemes.push("v2".to_string()),
            APK_SIG_SCHEME_V3_ID => schemes.push("v3".to_string()),
            APK_SIG_SCHEME_V31_ID => schemes.push("v3.1".to_string()),
            _ => {}
        }
        let value_len = (len - 4) as usize;
        p += 4 + value_len;
    }
    schemes.sort();
    schemes.dedup();
    Ok(schemes)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use zip::write::SimpleFileOptions;

    fn tmp_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "droidlayer-apk-test-{}-{}-{}.apk",
            std::process::id(),
            std::thread::current().name().unwrap_or("t"),
            name
        ));
        p
    }

    // Minimal binary AXML builder for parser tests.
    struct Axml {
        strings: Vec<String>,
        chunks: Vec<Vec<u8>>,
    }

    impl Axml {
        fn new() -> Self {
            Self {
                strings: vec![String::new()],
                chunks: Vec::new(),
            }
        }
        fn s(&mut self, s: &str) -> u32 {
            if let Some(i) = self.strings.iter().position(|x| x == s) {
                return i as u32;
            }
            let i = self.strings.len() as u32;
            self.strings.push(s.to_string());
            i
        }
        fn start(&mut self, name: &str, attrs: &[(&str, AttrVal)]) {
            let name_i = self.s(name);
            let mut attrs_enc = Vec::new();
            for (an, av) in attrs {
                let an_i = self.s(an);
                let mut a = Vec::new();
                a.extend_from_slice(&u32::MAX.to_le_bytes()); // ns
                a.extend_from_slice(&an_i.to_le_bytes()); // name
                match av {
                    AttrVal::Str(v) => {
                        let vi = self.s(v);
                        a.extend_from_slice(&vi.to_le_bytes()); // raw
                        a.extend_from_slice(&8u16.to_le_bytes()); // size
                        a.push(0);
                        a.push(TYPE_STRING);
                        a.extend_from_slice(&vi.to_le_bytes());
                    }
                    AttrVal::Int(v) => {
                        a.extend_from_slice(&u32::MAX.to_le_bytes());
                        a.extend_from_slice(&8u16.to_le_bytes());
                        a.push(0);
                        a.push(TYPE_INT_DEC);
                        a.extend_from_slice(&v.to_le_bytes());
                    }
                    AttrVal::Bool(v) => {
                        a.extend_from_slice(&u32::MAX.to_le_bytes());
                        a.extend_from_slice(&8u16.to_le_bytes());
                        a.push(0);
                        a.push(TYPE_INT_BOOLEAN);
                        a.extend_from_slice(&(if *v { 1u32 } else { 0u32 }).to_le_bytes());
                    }
                    AttrVal::Ref(v) => {
                        a.extend_from_slice(&u32::MAX.to_le_bytes());
                        a.extend_from_slice(&8u16.to_le_bytes());
                        a.push(0);
                        a.push(TYPE_REFERENCE);
                        a.extend_from_slice(&v.to_le_bytes());
                    }
                }
                attrs_enc.extend_from_slice(&a);
            }
            let mut c = Vec::new();
            let total = 16 + 20 + attrs_enc.len();
            c.extend_from_slice(&RES_XML_START_ELEMENT_TYPE.to_le_bytes());
            c.extend_from_slice(&16u16.to_le_bytes());
            c.extend_from_slice(&(total as u32).to_le_bytes());
            c.extend_from_slice(&1u32.to_le_bytes()); // line
            c.extend_from_slice(&u32::MAX.to_le_bytes()); // comment
            c.extend_from_slice(&u32::MAX.to_le_bytes()); // ns
            c.extend_from_slice(&name_i.to_le_bytes());
            c.extend_from_slice(&20u16.to_le_bytes()); // attrStart
            c.extend_from_slice(&20u16.to_le_bytes()); // attrSize
            c.extend_from_slice(&(attrs.len() as u16).to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&attrs_enc);
            self.chunks.push(c);
        }
        fn end(&mut self, name: &str) {
            let name_i = self.s(name);
            let mut c = Vec::new();
            c.extend_from_slice(&RES_XML_END_ELEMENT_TYPE.to_le_bytes());
            c.extend_from_slice(&16u16.to_le_bytes());
            c.extend_from_slice(&24u32.to_le_bytes());
            c.extend_from_slice(&1u32.to_le_bytes());
            c.extend_from_slice(&u32::MAX.to_le_bytes());
            c.extend_from_slice(&u32::MAX.to_le_bytes());
            c.extend_from_slice(&name_i.to_le_bytes());
            self.chunks.push(c);
        }
        fn finish(self) -> Vec<u8> {
            // Build UTF-8 string pool chunk.
            let mut data = Vec::new();
            let mut offsets = Vec::new();
            for s in &self.strings {
                offsets.push(data.len() as u32);
                let bytes = s.as_bytes();
                let mut v = Vec::new();
                let ulen = s.chars().count();
                if ulen > 0x7f {
                    v.push(0x80 | ((ulen >> 8) as u8));
                    v.push((ulen & 0xff) as u8);
                } else {
                    v.push(ulen as u8);
                }
                let blen = bytes.len();
                if blen > 0x7f {
                    v.push(0x80 | ((blen >> 8) as u8));
                    v.push((blen & 0xff) as u8);
                } else {
                    v.push(blen as u8);
                }
                v.extend_from_slice(bytes);
                v.push(0);
                data.extend_from_slice(&v);
            }
            let header_size = 28u32;
            let strings_start = header_size + (offsets.len() as u32) * 4;
            let mut pool = Vec::new();
            let pool_size = strings_start as usize + data.len();
            pool.extend_from_slice(&RES_STRING_POOL_TYPE.to_le_bytes());
            pool.extend_from_slice(&28u16.to_le_bytes());
            pool.extend_from_slice(&(pool_size as u32).to_le_bytes());
            pool.extend_from_slice(&(self.strings.len() as u32).to_le_bytes());
            pool.extend_from_slice(&0u32.to_le_bytes());
            pool.extend_from_slice(&0x100u32.to_le_bytes());
            pool.extend_from_slice(&strings_start.to_le_bytes());
            pool.extend_from_slice(&0u32.to_le_bytes());
            for o in offsets {
                pool.extend_from_slice(&o.to_le_bytes());
            }
            pool.extend_from_slice(&data);
            let mut xml = Vec::new();
            let total = 8 + pool.len() + self.chunks.iter().map(|c| c.len()).sum::<usize>();
            xml.extend_from_slice(&RES_XML_TYPE.to_le_bytes());
            xml.extend_from_slice(&8u16.to_le_bytes());
            xml.extend_from_slice(&(total as u32).to_le_bytes());
            xml.extend_from_slice(&pool);
            for c in self.chunks {
                xml.extend_from_slice(&c);
            }
            xml
        }
    }

    enum AttrVal<'a> {
        Str(&'a str),
        Int(u32),
        Bool(bool),
        Ref(u32),
    }

    fn sample_axml(pkg: &str, with_activity: bool, split: Option<&str>) -> Vec<u8> {
        let mut x = Axml::new();
        let _ = split;
        // versionCode/versionName/bools use Str/Int as appropriate.
        x.start(
            "manifest",
            &[
                ("package", AttrVal::Str(pkg)),
                ("versionCode", AttrVal::Int(42)),
                ("versionName", AttrVal::Str("1.2.3")),
            ],
        );
        x.start(
            "uses-sdk",
            &[
                ("minSdkVersion", AttrVal::Int(28)),
                ("targetSdkVersion", AttrVal::Int(37)),
            ],
        );
        x.end("uses-sdk");
        x.start(
            "uses-permission",
            &[("name", AttrVal::Str("android.permission.INTERNET"))],
        );
        x.end("uses-permission");
        x.start("application", &[("label", AttrVal::Str("Demo App"))]);
        if with_activity {
            x.start(
                "activity",
                &[
                    ("name", AttrVal::Str(".MainActivity")),
                    ("exported", AttrVal::Bool(true)),
                ],
            );
            x.start("intent-filter", &[]);
            x.start(
                "action",
                &[("name", AttrVal::Str("android.intent.action.MAIN"))],
            );
            x.end("action");
            x.start(
                "category",
                &[("name", AttrVal::Str("android.intent.category.LAUNCHER"))],
            );
            x.end("category");
            x.end("intent-filter");
            x.end("activity");
        }
        x.end("application");
        x.end("manifest");
        x.finish()
    }

    fn write_apk(path: &Path, manifest: Vec<u8>, extra: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("AndroidManifest.xml", opts).unwrap();
        zw.write_all(&manifest).unwrap();
        for (name, data) in extra {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn parses_manifest_native_libs_and_v1_signature() {
        let path = tmp_path("valid");
        write_apk(
            &path,
            sample_axml("com.example.droidlayertest", true, None),
            &[
                ("lib/x86_64/libdroidlayertest.so", b"ELF"),
                ("META-INF/CERT.SF", b"sig"),
                ("META-INF/CERT.RSA", b"cert"),
            ],
        );
        let info = inspect_apk(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(info.package_name, "com.example.droidlayertest");
        assert_eq!(info.version_code, Some(42));
        assert_eq!(info.version_name.as_deref(), Some("1.2.3"));
        assert_eq!(info.application_label.as_deref(), Some("Demo App"));
        assert_eq!(info.min_sdk, Some(28));
        assert_eq!(info.target_sdk, Some(37));
        assert_eq!(info.permissions, vec!["android.permission.INTERNET"]);
        assert_eq!(info.native_abis, vec!["x86_64"]);
        assert_eq!(info.selected_abi.as_deref(), Some("x86_64"));
        assert_eq!(
            info.launcher_activity.as_deref(),
            Some("com.example.droidlayertest.MainActivity")
        );
        assert_eq!(info.signature_schemes, vec!["v1"]);
        let pf = info.preflight().unwrap();
        assert_eq!(pf.package_name, "com.example.droidlayertest");
        assert_eq!(pf.apk_sha256.len(), 64);
    }

    fn minimal_string_resource_table(label: &str) -> Vec<u8> {
        // UTF-8 string pool containing one string.
        let bytes = label.as_bytes();
        let mut data = Vec::new();
        data.push(label.chars().count() as u8);
        data.push(bytes.len() as u8);
        data.extend_from_slice(bytes);
        data.push(0);
        let header_size = 28u32;
        let strings_start = header_size + 4;
        let pool_size = strings_start as usize + data.len();
        let mut pool = Vec::new();
        pool.extend_from_slice(&RES_STRING_POOL_TYPE.to_le_bytes());
        pool.extend_from_slice(&28u16.to_le_bytes());
        pool.extend_from_slice(&(pool_size as u32).to_le_bytes());
        pool.extend_from_slice(&1u32.to_le_bytes());
        pool.extend_from_slice(&0u32.to_le_bytes());
        pool.extend_from_slice(&0x100u32.to_le_bytes());
        pool.extend_from_slice(&strings_start.to_le_bytes());
        pool.extend_from_slice(&0u32.to_le_bytes());
        pool.extend_from_slice(&0u32.to_le_bytes());
        pool.extend_from_slice(&data);

        // ResTable_type with one entry at type id 3, entry 0, default config.
        let entries_start = 28u32;
        let mut type_chunk = Vec::new();
        type_chunk.extend_from_slice(&RES_TABLE_TYPE_TYPE.to_le_bytes());
        type_chunk.extend_from_slice(&24u16.to_le_bytes());
        type_chunk.extend_from_slice(&44u32.to_le_bytes());
        type_chunk.push(3); // type id
        type_chunk.push(0); // flags
        type_chunk.extend_from_slice(&0u16.to_le_bytes());
        type_chunk.extend_from_slice(&1u32.to_le_bytes()); // entryCount
        type_chunk.extend_from_slice(&entries_start.to_le_bytes());
        type_chunk.extend_from_slice(&4u32.to_le_bytes()); // config.size
        type_chunk.extend_from_slice(&0u32.to_le_bytes()); // entry offset
        type_chunk.extend_from_slice(&8u16.to_le_bytes()); // entry size
        type_chunk.extend_from_slice(&0u16.to_le_bytes()); // flags
        type_chunk.extend_from_slice(&0u32.to_le_bytes()); // key
        type_chunk.extend_from_slice(&8u16.to_le_bytes()); // value size
        type_chunk.push(0);
        type_chunk.push(TYPE_STRING);
        type_chunk.extend_from_slice(&0u32.to_le_bytes()); // string index

        let header_size = 288u32;
        let pkg_size = header_size as usize + type_chunk.len();
        let mut pkg = Vec::new();
        pkg.extend_from_slice(&RES_TABLE_PACKAGE_TYPE.to_le_bytes());
        pkg.extend_from_slice(&(header_size as u16).to_le_bytes());
        pkg.extend_from_slice(&(pkg_size as u32).to_le_bytes());
        pkg.extend_from_slice(&0x7fu32.to_le_bytes());
        pkg.resize(12 + 256, 0); // package name UTF-16
        pkg.resize(header_size as usize, 0);
        pkg.extend_from_slice(&type_chunk);

        let total = 12 + pool.len() + pkg.len();
        let mut table = Vec::new();
        table.extend_from_slice(&RES_TABLE_TYPE.to_le_bytes());
        table.extend_from_slice(&12u16.to_le_bytes());
        table.extend_from_slice(&(total as u32).to_le_bytes());
        table.extend_from_slice(&1u32.to_le_bytes());
        table.extend_from_slice(&pool);
        table.extend_from_slice(&pkg);
        table
    }

    #[test]
    fn skips_disabled_launcher_aliases() {
        let path = tmp_path("disabledalias");
        let mut x = Axml::new();
        x.start(
            "manifest",
            &[
                ("package", AttrVal::Str("com.example.alias")),
                ("versionCode", AttrVal::Int(1)),
            ],
        );
        x.start("application", &[]);
        x.start(
            "activity-alias",
            &[
                ("name", AttrVal::Str("com.example.alias.DisabledLauncher")),
                (
                    "targetActivity",
                    AttrVal::Str("com.example.alias.MainActivity"),
                ),
                ("enabled", AttrVal::Bool(false)),
                ("exported", AttrVal::Bool(true)),
            ],
        );
        x.start("intent-filter", &[]);
        x.start(
            "action",
            &[("name", AttrVal::Str("android.intent.action.MAIN"))],
        );
        x.end("action");
        x.start(
            "category",
            &[("name", AttrVal::Str("android.intent.category.LAUNCHER"))],
        );
        x.end("category");
        x.end("intent-filter");
        x.end("activity-alias");
        x.start(
            "activity-alias",
            &[
                ("name", AttrVal::Str("com.example.alias.EnabledLauncher")),
                (
                    "targetActivity",
                    AttrVal::Str("com.example.alias.MainActivity"),
                ),
                ("exported", AttrVal::Bool(true)),
            ],
        );
        x.start("intent-filter", &[]);
        x.start(
            "action",
            &[("name", AttrVal::Str("android.intent.action.MAIN"))],
        );
        x.end("action");
        x.start(
            "category",
            &[("name", AttrVal::Str("android.intent.category.LAUNCHER"))],
        );
        x.end("category");
        x.end("intent-filter");
        x.end("activity-alias");
        x.end("application");
        x.end("manifest");
        write_apk(
            &path,
            x.finish(),
            &[("META-INF/CERT.SF", b"sig"), ("META-INF/CERT.RSA", b"cert")],
        );
        let info = inspect_apk(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            info.launcher_activity.as_deref(),
            Some("com.example.alias.EnabledLauncher")
        );
    }

    #[test]
    fn resolves_string_resource_application_label() {
        let path = tmp_path("reslabel");
        let mut x = Axml::new();
        x.start(
            "manifest",
            &[
                ("package", AttrVal::Str("com.example.reslabel")),
                ("versionCode", AttrVal::Int(1)),
            ],
        );
        x.start("application", &[("label", AttrVal::Ref(0x7f03_0000))]);
        x.end("application");
        x.end("manifest");
        let res = minimal_string_resource_table("Resource App");
        write_apk(
            &path,
            x.finish(),
            &[
                ("resources.arsc", &res),
                ("META-INF/CERT.SF", b"sig"),
                ("META-INF/CERT.RSA", b"cert"),
            ],
        );
        let info = inspect_apk(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(info.application_label.as_deref(), Some("Resource App"));
        assert_eq!(info.package_name, "com.example.reslabel");
        assert!(info.preflight().is_ok());
    }

    #[test]
    fn rejects_arm_only_native_apk_in_preflight() {
        let path = tmp_path("arm");
        write_apk(
            &path,
            sample_axml("com.example.armtest", false, None),
            &[
                ("lib/arm64-v8a/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"sig"),
                ("META-INF/CERT.RSA", b"cert"),
            ],
        );
        let info = inspect_apk(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(info.native_abis, vec!["arm64-v8a"]);
        assert!(info.selected_abi.is_none());
        let err = info.preflight().unwrap_err();
        assert_eq!(err.code, "UnsupportedAbi");
        assert!(err.message.contains("x86_64"));
    }

    #[test]
    fn rejects_unsigned_and_split_apks() {
        let path = tmp_path("unsigned");
        write_apk(&path, sample_axml("com.example.unsigned", false, None), &[]);
        let info = inspect_apk(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(info.preflight().unwrap_err().code, "UnsignedApk");

        let path2 = tmp_path("split");
        // A split APK manifest: construct with split attribute manually.
        let mut x = Axml::new();
        x.start(
            "manifest",
            &[
                ("package", AttrVal::Str("com.example.split")),
                ("split", AttrVal::Str("config.x86_64")),
            ],
        );
        x.start("application", &[]);
        x.end("application");
        x.end("manifest");
        write_apk(
            &path2,
            x.finish(),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let info2 = inspect_apk(&path2).unwrap();
        let _ = std::fs::remove_file(&path2);
        assert!(info2.is_split);
        assert_eq!(info2.split_name.as_deref(), Some("config.x86_64"));
        assert_eq!(info2.preflight().unwrap_err().code, "UnsupportedSplitApk");
    }

    fn requires_splits_manifest(pkg: &str) -> Vec<u8> {
        let mut x = Axml::new();
        x.start(
            "manifest",
            &[
                ("package", AttrVal::Str(pkg)),
                ("versionCode", AttrVal::Int(43)),
                ("versionName", AttrVal::Str("1.2.4")),
            ],
        );
        x.start(
            "uses-sdk",
            &[
                ("minSdkVersion", AttrVal::Int(28)),
                ("targetSdkVersion", AttrVal::Int(37)),
            ],
        );
        x.end("uses-sdk");
        x.start("application", &[]);
        x.start(
            "meta-data",
            &[
                ("name", AttrVal::Str("com.android.vending.splits.required")),
                ("value", AttrVal::Bool(true)),
            ],
        );
        x.end("meta-data");
        x.end("application");
        x.end("manifest");
        x.finish()
    }

    fn split_manifest(pkg: &str, split: &str) -> Vec<u8> {
        let mut x = Axml::new();
        x.start(
            "manifest",
            &[
                ("package", AttrVal::Str(pkg)),
                ("split", AttrVal::Str(split)),
            ],
        );
        x.start("application", &[]);
        x.end("application");
        x.end("manifest");
        x.finish()
    }

    fn apk_bytes(name: &str, manifest: Vec<u8>, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let path = tmp_path(name);
        write_apk(&path, manifest, extra);
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        bytes
    }

    fn write_bundle(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn stages_apks_bundle_and_selects_x86_64_splits() {
        let base = apk_bytes(
            "bundle-base",
            sample_axml("com.example.bundle", true, None),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let split_x86 = apk_bytes(
            "bundle-x86",
            split_manifest("com.example.bundle", "config.x86_64"),
            &[
                ("lib/x86_64/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"s"),
                ("META-INF/CERT.RSA", b"c"),
            ],
        );
        let split_arm = apk_bytes(
            "bundle-arm",
            split_manifest("com.example.bundle", "config.arm64_v8a"),
            &[
                ("lib/arm64-v8a/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"s"),
                ("META-INF/CERT.RSA", b"c"),
            ],
        );
        let split_density = apk_bytes(
            "bundle-density",
            split_manifest("com.example.bundle", "config.xxhdpi"),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let archive = tmp_path("bundle").with_extension("apks");
        write_bundle(
            &archive,
            &[
                ("toc.pb", b"metadata"),
                ("splits/base-master.apk", &base),
                ("splits/base-x86_64.apk", &split_x86),
                ("splits/base-arm64_v8a.apk", &split_arm),
                ("splits/base-xxhdpi.apk", &split_density),
                ("standalones/standalone-arm64_v8a.apk", &split_arm),
            ],
        );
        let dest = tmp_path("apks-stage").with_extension("dir");
        let _ = std::fs::remove_dir_all(&dest);
        let staged = crate::package::stage_package(&archive, &dest).unwrap();
        assert_eq!(staged.format, crate::package::PackageFormat::Apks);
        assert_eq!(staged.base_preflight.package_name, "com.example.bundle");
        assert_eq!(staged.split_apks.len(), 2);
        let names: Vec<&str> = staged
            .split_infos
            .iter()
            .filter_map(|i| i.split_name.as_deref())
            .collect();
        assert!(names.contains(&"config.x86_64"));
        assert!(names.contains(&"config.xxhdpi"));
        assert!(!names.contains(&"config.arm64_v8a"));
        assert!(staged.base_apk.is_file());
        assert!(staged.split_apks.iter().all(|p| p.is_file()));
        let _ = std::fs::remove_dir_all(&dest);
        let _ = std::fs::remove_file(&archive);
    }

    #[test]
    fn stages_xapk_root_layout_and_rejects_missing_x86_64_abi_split() {
        let base = apk_bytes(
            "xapk-base",
            sample_axml("com.example.xapk", false, None),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let split_x86 = apk_bytes(
            "xapk-x86",
            split_manifest("com.example.xapk", "config.x86_64"),
            &[
                ("lib/x86_64/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"s"),
                ("META-INF/CERT.RSA", b"c"),
            ],
        );
        let split_arm = apk_bytes(
            "xapk-arm",
            split_manifest("com.example.xapk", "config.arm64_v8a"),
            &[
                ("lib/arm64-v8a/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"s"),
                ("META-INF/CERT.RSA", b"c"),
            ],
        );
        let archive = tmp_path("xapk").with_extension("xapk");
        write_bundle(
            &archive,
            &[
                ("manifest.json", b"{}"),
                ("com.example.xapk.apk", &base),
                ("config.x86_64.apk", &split_x86),
                ("config.arm64_v8a.apk", &split_arm),
            ],
        );
        let dest = tmp_path("xapk-stage").with_extension("dir");
        let _ = std::fs::remove_dir_all(&dest);
        let staged = crate::package::stage_package(&archive, &dest).unwrap();
        assert_eq!(staged.format, crate::package::PackageFormat::Xapk);
        assert_eq!(staged.split_apks.len(), 1);
        assert_eq!(
            staged.split_infos[0].split_name.as_deref(),
            Some("config.x86_64")
        );
        let _ = std::fs::remove_dir_all(&dest);
        let _ = std::fs::remove_file(&archive);

        let arm_only = tmp_path("apkm-arm").with_extension("apkm");
        write_bundle(
            &arm_only,
            &[("base.apk", &base), ("config.arm64_v8a.apk", &split_arm)],
        );
        let dest2 = tmp_path("apkm-stage").with_extension("dir");
        let _ = std::fs::remove_dir_all(&dest2);
        let err = crate::package::stage_package(&arm_only, &dest2).unwrap_err();
        assert_eq!(err.code, "UnsupportedAbi");
        let _ = std::fs::remove_dir_all(&dest2);
        let _ = std::fs::remove_file(&arm_only);
    }

    #[test]
    fn rejects_corrupt_and_missing_manifest() {
        let path = tmp_path("corrupt");
        std::fs::write(&path, b"not a zip file").unwrap();
        let err = inspect_apk(&path).unwrap_err();
        let _ = std::fs::remove_file(&path);
        assert_eq!(err.code, "InvalidZip");

        let path2 = tmp_path("nomanifest");
        let f = File::create(&path2).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("classes.dex", opts).unwrap();
        zw.write_all(b"dex").unwrap();
        zw.finish().unwrap();
        let err2 = inspect_apk(&path2).unwrap_err();
        let _ = std::fs::remove_file(&path2);
        assert_eq!(err2.code, "MissingManifest");
    }

    #[test]
    fn detects_package_formats_by_case_insensitive_extension() {
        use crate::package::PackageFormat;
        assert_eq!(
            PackageFormat::from_path(Path::new("app.apk")),
            PackageFormat::Apk
        );
        assert_eq!(
            PackageFormat::from_path(Path::new("app.APKS")),
            PackageFormat::Apks
        );
        assert_eq!(
            PackageFormat::from_path(Path::new("app.XapK")),
            PackageFormat::Xapk
        );
        assert_eq!(
            PackageFormat::from_path(Path::new("app.apkm")),
            PackageFormat::Apkm
        );
        assert_eq!(PackageFormat::Apkm.label(), "APKM");
    }

    #[test]
    fn stages_apkm_and_rejects_invalid_archives_safely() {
        let base = apk_bytes(
            "apkm-base",
            sample_axml("com.example.apkm", true, None),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let split_x86 = apk_bytes(
            "apkm-x86",
            split_manifest("com.example.apkm", "config.x86_64"),
            &[
                ("lib/x86_64/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"s"),
                ("META-INF/CERT.RSA", b"c"),
            ],
        );
        let split_density = apk_bytes(
            "apkm-density",
            split_manifest("com.example.apkm", "config.xxhdpi"),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let archive = tmp_path("apkm").with_extension("apkm");
        write_bundle(
            &archive,
            &[
                ("base.apk", &base),
                ("config.x86_64.apk", &split_x86),
                ("config.xxhdpi.apk", &split_density),
            ],
        );
        let dest = tmp_path("apkm-stage").with_extension("dir");
        let _ = std::fs::remove_dir_all(&dest);
        let staged = crate::package::stage_package(&archive, &dest).unwrap();
        assert_eq!(staged.format, crate::package::PackageFormat::Apkm);
        assert_eq!(staged.split_apks.len(), 2);
        assert!(staged.base_apk.is_file());
        let _ = std::fs::remove_dir_all(&dest);
        let _ = std::fs::remove_file(&archive);

        // Every APK entry is written to a generated path inside the staging
        // tree, so a traversal-looking archive name cannot escape it.
        let traversal = tmp_path("traversal").with_extension("apks");
        write_bundle(
            &traversal,
            &[
                ("../escaped.apk", &base),
                ("split/../config.x86_64.apk", &split_x86),
            ],
        );
        let dest2 = tmp_path("traversal-stage").with_extension("dir");
        let _ = std::fs::remove_dir_all(&dest2);
        let staged2 = crate::package::stage_package(&traversal, &dest2).unwrap();
        assert_eq!(staged2.split_apks.len(), 1);
        assert!(!dest2.join("escaped.apk").exists());
        let _ = std::fs::remove_dir_all(&dest2);
        let _ = std::fs::remove_file(&traversal);

        let not_zip = tmp_path("not-zip").with_extension("xapk");
        std::fs::write(&not_zip, b"not a zip").unwrap();
        let dest3 = tmp_path("not-zip-stage").with_extension("dir");
        let err = crate::package::stage_package(&not_zip, &dest3).unwrap_err();
        assert_eq!(err.code, "InvalidArchive");
        let _ = std::fs::remove_dir_all(&dest3);
        let _ = std::fs::remove_file(&not_zip);

        let missing_base = tmp_path("missing-base").with_extension("xapk");
        write_bundle(&missing_base, &[("config.x86_64.apk", &split_x86)]);
        let dest4 = tmp_path("missing-base-stage").with_extension("dir");
        let err = crate::package::stage_package(&missing_base, &dest4).unwrap_err();
        assert_eq!(err.code, "MissingBaseApk");
        let _ = std::fs::remove_dir_all(&dest4);
        let _ = std::fs::remove_file(&missing_base);

        let wrong_pkg_split = apk_bytes(
            "wrong-pkg-x86",
            split_manifest("com.example.other", "config.x86_64"),
            &[
                ("lib/x86_64/libfoo.so", b"ELF"),
                ("META-INF/CERT.SF", b"s"),
                ("META-INF/CERT.RSA", b"c"),
            ],
        );
        let mismatch = tmp_path("mismatch").with_extension("apkm");
        write_bundle(
            &mismatch,
            &[("base.apk", &base), ("config.x86_64.apk", &wrong_pkg_split)],
        );
        let dest5 = tmp_path("mismatch-stage").with_extension("dir");
        let err = crate::package::stage_package(&mismatch, &dest5).unwrap_err();
        assert_eq!(err.code, "PackageMismatch");
        let _ = std::fs::remove_dir_all(&dest5);
        let _ = std::fs::remove_file(&mismatch);

        // Base requiring splits cannot be installed without any split APK.
        let split_required_base = apk_bytes(
            "split-required-base",
            requires_splits_manifest("com.example.apkm"),
            &[("META-INF/CERT.SF", b"s"), ("META-INF/CERT.RSA", b"c")],
        );
        let missing_split = tmp_path("missing-split").with_extension("xapk");
        write_bundle(&missing_split, &[("base.apk", &split_required_base)]);
        let dest6 = tmp_path("missing-split-stage").with_extension("dir");
        let err = crate::package::stage_package(&missing_split, &dest6).unwrap_err();
        assert_eq!(err.code, "MissingSplitApk");
        let _ = std::fs::remove_dir_all(&dest6);
        let _ = std::fs::remove_file(&missing_split);
    }
}
