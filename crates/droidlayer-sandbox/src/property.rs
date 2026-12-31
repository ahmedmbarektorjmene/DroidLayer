//! Production Android property service (B4).
//!
//! Android's Bionic libc stores system properties in shared 128 KiB
//! \`prop_area\` files named by SELinux context under \`/dev/__properties__\`.
//! Clients map those files read-only and read/update \`prop_info\` records
//! using wait-free serial numbers. Writes are requested over
//! \`/dev/socket/property_service\` using the \`PROP_MSG_SETPROP2\` protocol.
//!
//! This module provides the single writer for the session. It initializes the
//! property areas from the bundle's serialized \`property_info\` trie, seeds
//! build properties from the read-only partitions, applies the same boot-time
//! derivations as AOSP init (product props, fingerprint, ABI list, vendor API
//! level), and serves the property socket with explicit per-task ACLs.
//!
//! The host has no SELinux. Instead of a permissive SELinux shim, writes are
//! default-deny: only system-profile tasks whose config lists an explicit
//! \`property_permissions\` pattern may write matching properties. App-profile
//! tasks are always denied. Types from \`property_info\` and Android name/value
//! rules are still enforced. The SELinux domain isolation itself is not
//! claimed and remains tracked as B2/B11.

use crate::TaskProfile;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering, fence};
use std::time::{Duration, Instant};

pub const PROP_AREA_SIZE: usize = 128 * 1024;
pub const PROP_AREA_HEADER_SIZE: usize = 128;
pub const PROP_AREA_DATA_SIZE: usize = PROP_AREA_SIZE - PROP_AREA_HEADER_SIZE;
pub const PROP_VALUE_MAX: usize = 92;
pub const PROP_NAME_MAX: usize = 32;
const PROP_AREA_MAGIC: u32 = 0x504f_5250;
const PROP_AREA_VERSION: u32 = 0xfc6e_d0ab;
const NONE_INDEX: u32 = u32::MAX;
const PROP_TRIE_NODE_SIZE: usize = 20;
const PROP_INFO_SIZE: usize = 96;
const LONG_FLAG: u32 = 1 << 16;
const LONG_ERROR: &str = "Must use __system_property_read_callback() to read";

pub const PROP_MSG_SETPROP: u32 = 1;
pub const PROP_MSG_SETPROP2: u32 = 0x0002_0001;

pub const PROP_SUCCESS: u32 = 0;
pub const PROP_ERROR_READ_CMD: u32 = 0x0004;
pub const PROP_ERROR_READ_DATA: u32 = 0x0008;
pub const PROP_ERROR_READ_ONLY_PROPERTY: u32 = 0x000b;
pub const PROP_ERROR_INVALID_NAME: u32 = 0x0010;
pub const PROP_ERROR_INVALID_VALUE: u32 = 0x0014;
pub const PROP_ERROR_PERMISSION_DENIED: u32 = 0x0018;
pub const PROP_ERROR_INVALID_CMD: u32 = 0x001b;
pub const PROP_ERROR_HANDLE_CONTROL_MESSAGE: u32 = 0x0020;
pub const PROP_ERROR_SET_FAILED: u32 = 0x0024;

const PROP_CONTEXT_ROOT: &str = "/dev/__properties__";
const PROP_SOCKET_PATH: &str = "/dev/socket/property_service";

#[derive(Debug, Clone)]
pub struct PropertyLookup {
    pub context_index: usize,
    pub context: String,
    pub type_name: String,
}

/// Parsed serialized property_info trie, compatible with Bionic
/// PropertyInfoArea / AOSP property_info_parser.
pub struct PropertyInfo {
    data: Vec<u8>,
    contexts: Vec<String>,
    types: Vec<String>,
    root_offset: u32,
}

#[derive(Clone, Copy)]
struct PropertyNode {
    property_entry: u32,
    num_child_nodes: u32,
    child_nodes: u32,
    num_prefixes: u32,
    prefix_entries: u32,
    num_exact_matches: u32,
    exact_match_entries: u32,
}

impl PropertyInfo {
    pub fn load(path: &Path) -> Result<Self, String> {
        let data = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        Self::parse(data).map_err(|e| format!("parse {}: {e}", path.display()))
    }

    pub fn parse(mut data: Vec<u8>) -> Result<Self, String> {
        if data.len() < 24 {
            return Err("property_info shorter than header".into());
        }
        let current_version = Self::read_u32_raw(&data, 0)?;
        let minimum_supported = Self::read_u32_raw(&data, 4)?;
        let size = Self::read_u32_raw(&data, 8)? as usize;
        if current_version != 1 || minimum_supported != 1 {
            return Err(format!(
                "unsupported property_info version {current_version}/{minimum_supported}"
            ));
        }
        if size < 24 || size > data.len() {
            return Err(format!(
                "invalid property_info size {size} (file {} bytes)",
                data.len()
            ));
        }
        data.truncate(size);
        let contexts_offset = Self::read_u32_raw(&data, 12)? as usize;
        let types_offset = Self::read_u32_raw(&data, 16)? as usize;
        let root_offset = Self::read_u32_raw(&data, 20)?;
        if root_offset as usize >= size {
            return Err("property_info root offset out of range".into());
        }
        let contexts = Self::parse_string_table(&data, contexts_offset, "contexts")?;
        let types = Self::parse_string_table(&data, types_offset, "types")?;
        if contexts.is_empty() {
            return Err("property_info has no contexts".into());
        }
        Ok(Self {
            data,
            contexts,
            types,
            root_offset,
        })
    }

    pub fn contexts(&self) -> &[String] {
        &self.contexts
    }

    fn read_u32_raw(data: &[u8], off: usize) -> Result<u32, String> {
        let end = off
            .checked_add(4)
            .ok_or_else(|| "offset overflow".to_string())?;
        let bytes = data
            .get(off..end)
            .ok_or_else(|| format!("offset {off} out of bounds"))?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn c_string_raw(data: &[u8], off: usize) -> Result<String, String> {
        let rest = data
            .get(off..)
            .ok_or_else(|| format!("string offset {off} out of bounds"))?;
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| format!("unterminated string at {off}"))?;
        std::str::from_utf8(&rest[..len])
            .map(|s| s.to_string())
            .map_err(|_| format!("non-UTF8 string at {off}"))
    }

    fn parse_string_table(
        data: &[u8],
        table_offset: usize,
        what: &str,
    ) -> Result<Vec<String>, String> {
        let count = Self::read_u32_raw(data, table_offset)? as usize;
        if count > 1_000_000 {
            return Err(format!("{what} table too large: {count}"));
        }
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let slot = table_offset
                .checked_add(4 + i * 4)
                .ok_or_else(|| "table overflow".to_string())?;
            let str_off = Self::read_u32_raw(data, slot)? as usize;
            out.push(Self::c_string_raw(data, str_off)?);
        }
        Ok(out)
    }

    fn u32_at(&self, off: usize) -> Option<u32> {
        Self::read_u32_raw(&self.data, off).ok()
    }

    fn string_at(&self, off: usize) -> Option<&str> {
        let rest = self.data.get(off..)?;
        let len = rest.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&rest[..len]).ok()
    }

    fn node_at(&self, offset: u32) -> Option<PropertyNode> {
        let off = offset as usize;
        Some(PropertyNode {
            property_entry: self.u32_at(off)?,
            num_child_nodes: self.u32_at(off + 4)?,
            child_nodes: self.u32_at(off + 8)?,
            num_prefixes: self.u32_at(off + 12)?,
            prefix_entries: self.u32_at(off + 16)?,
            num_exact_matches: self.u32_at(off + 20)?,
            exact_match_entries: self.u32_at(off + 24)?,
        })
    }

    fn entry_at(&self, offset: u32) -> Option<(&str, u32, u32)> {
        let off = offset as usize;
        let name_offset = self.u32_at(off)? as usize;
        let namelen = self.u32_at(off + 4)?;
        let context_index = self.u32_at(off + 8)?;
        let type_index = self.u32_at(off + 12)?;
        let name = self.string_at(name_offset)?;
        let _ = namelen;
        Some((name, context_index, type_index))
    }

    fn check_prefix_match(
        &self,
        remaining: &str,
        node: &PropertyNode,
        context_index: &mut u32,
        type_index: &mut u32,
    ) {
        let entries_off = node.prefix_entries as usize;
        for i in 0..node.num_prefixes {
            let Some(slot) = (entries_off as u64).checked_add((i as u64) * 4) else {
                return;
            };
            let Some(entry_offset) = self.u32_at(slot as usize) else {
                return;
            };
            let Some((name, ctx, ty)) = self.entry_at(entry_offset) else {
                continue;
            };
            if name.len() > remaining.len() {
                continue;
            }
            if remaining.as_bytes().starts_with(name.as_bytes()) {
                if ctx != NONE_INDEX {
                    *context_index = ctx;
                }
                if ty != NONE_INDEX {
                    *type_index = ty;
                }
                return;
            }
        }
    }

    fn find_child<'a>(&'a self, node: &PropertyNode, token: &str) -> Option<PropertyNode> {
        for i in 0..node.num_child_nodes {
            let slot = node.child_nodes as usize + (i as usize) * 4;
            let Some(child_offset) = self.u32_at(slot) else {
                return None;
            };
            let Some(child) = self.node_at(child_offset) else {
                return None;
            };
            let Some((name, _, _)) = self.entry_at(child.property_entry) else {
                continue;
            };
            if name == token {
                return Some(child);
            }
        }
        None
    }

    /// Mirrors PropertyInfoArea::GetPropertyInfoIndexes.
    pub fn lookup(&self, name: &str) -> Option<PropertyLookup> {
        let mut return_context = NONE_INDEX;
        let mut return_type = NONE_INDEX;
        let mut remaining = name;
        let mut node = self.node_at(self.root_offset)?;
        loop {
            let Some((_, node_ctx, node_ty)) = self.entry_at(node.property_entry) else {
                return None;
            };
            if node_ctx != NONE_INDEX {
                return_context = node_ctx;
            }
            if node_ty != NONE_INDEX {
                return_type = node_ty;
            }
            self.check_prefix_match(remaining, &node, &mut return_context, &mut return_type);
            let Some(sep) = remaining.find('.') else {
                break;
            };
            let token = &remaining[..sep];
            if token.is_empty() {
                return None;
            }
            let Some(child) = self.find_child(&node, token) else {
                break;
            };
            node = child;
            remaining = &remaining[sep + 1..];
        }
        for i in 0..node.num_exact_matches {
            let slot = node.exact_match_entries as usize + (i as usize) * 4;
            let Some(entry_offset) = self.u32_at(slot) else {
                break;
            };
            let Some((entry_name, ctx, ty)) = self.entry_at(entry_offset) else {
                continue;
            };
            if entry_name == remaining {
                let ctx = if ctx != NONE_INDEX {
                    ctx
                } else {
                    return_context
                };
                let ty = if ty != NONE_INDEX { ty } else { return_type };
                return self.finish_lookup(ctx, ty);
            }
        }
        self.check_prefix_match(remaining, &node, &mut return_context, &mut return_type);
        self.finish_lookup(return_context, return_type)
    }

    fn finish_lookup(&self, ctx: u32, ty: u32) -> Option<PropertyLookup> {
        if ctx == NONE_INDEX {
            return None;
        }
        let context = self.contexts.get(ctx as usize)?.clone();
        let type_name = if ty == NONE_INDEX {
            String::new()
        } else {
            self.types.get(ty as usize)?.clone()
        };
        Some(PropertyLookup {
            context_index: ctx as usize,
            context,
            type_name,
        })
    }
}

pub fn is_legal_property_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes[0] == b'.' || bytes[bytes.len() - 1] == b'.' {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'.' {
            if i == 0 || bytes[i - 1] == b'.' {
                return false;
            }
            continue;
        }
        if b == b'_' || b == b'-' || b == b'@' || b == b':' {
            continue;
        }
        if b.is_ascii_alphanumeric() {
            continue;
        }
        return false;
    }
    true
}

/// Validate a configured property ACL pattern: either an exact legal property
/// name or a prefix pattern ending in '*'. Examples: "servicemanager.ready",
/// "hwservicemanager.*".
pub fn is_valid_permission_pattern(pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        if prefix.is_empty() || prefix.starts_with('.') || prefix.contains("..") {
            return false;
        }
        if let Some(last) = prefix.as_bytes().last() {
            if *last == b'.' {
                // allowed for prefix patterns such as "foo.*"
            }
        }
        return prefix.bytes().all(|b| {
            b == b'.'
                || b == b'_'
                || b == b'-'
                || b == b'@'
                || b == b':'
                || b.is_ascii_alphanumeric()
        });
    }
    is_legal_property_name(pattern)
}

pub fn process_name(pid: u32) -> Option<String> {
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let first = bytes.split(|b| *b == 0).next()?;
    let name = std::str::from_utf8(first).ok()?.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn permission_matches(pattern: &str, name: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        name.starts_with(prefix)
    } else {
        pattern == name
    }
}

/// Validate a configured boot property name/value before the session starts.
/// Control properties are rejected until real control actions exist.
pub fn validate_configured_boot_property(name: &str, value: &str) -> Result<(), String> {
    if name.starts_with("ctl.") || name == "sys.powerctl" || name == "selinux.restorecon_recursive"
    {
        return Err(format!(
            "boot property {name:?} is a control property and is not supported"
        ));
    }
    if !is_legal_property_name(name) {
        return Err(format!("invalid boot property name {name:?}"));
    }
    if !is_legal_property_value(name, value) {
        return Err(format!("invalid value for boot property {name:?}"));
    }
    Ok(())
}

fn trim_c_whitespace(value: &str) -> &str {
    let bytes = value.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() && matches!(bytes[start], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
    {
        start += 1;
    }
    &value[start..]
}

fn check_int(value: &str) -> bool {
    let s = trim_c_whitespace(value);
    if s.is_empty() {
        return false;
    }
    // Mirror android::base::ParseInt: base 16 only when the input starts with
    // 0x/0X, otherwise base 10 with an optional sign.
    if let Some(digits) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        return u64::from_str_radix(digits, 16)
            .map(|v| v <= i64::MAX as u64)
            .unwrap_or(false);
    }
    let (neg, digits) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(v) = digits.parse::<u64>() else {
        return false;
    };
    if neg {
        v <= (i64::MAX as u64) + 1
    } else {
        v <= i64::MAX as u64
    }
}

fn check_uint(value: &str) -> bool {
    let s = trim_c_whitespace(value);
    if s.is_empty() || s.starts_with('-') {
        return false;
    }
    if let Some(digits) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        return u64::from_str_radix(digits, 16).is_ok();
    }
    let digits = s.strip_prefix('+').unwrap_or(s);
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits.parse::<u64>().is_ok()
}

pub fn check_property_type(type_string: &str, value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let mut parts = type_string.split(' ');
    let Some(kind) = parts.next() else {
        return false;
    };
    match kind {
        "string" => true,
        "bool" => matches!(value, "true" | "false" | "1" | "0"),
        "int" => check_int(value),
        "uint" => check_uint(value),
        "double" => value.parse::<f64>().is_ok(),
        "size" => {
            let bytes = value.as_bytes();
            if bytes.len() < 2 {
                return false;
            }
            let suffix = bytes[bytes.len() - 1];
            if !matches!(suffix, b'g' | b'k' | b'm') {
                return false;
            }
            let digits = &value[..value.len() - 1];
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        }
        "enum" => parts.any(|candidate| candidate == value),
        _ => false,
    }
}

pub fn is_legal_property_value(name: &str, value: &str) -> bool {
    if value.as_bytes().contains(&0) {
        return false;
    }
    if value.len() >= PROP_VALUE_MAX && !name.starts_with("ro.") {
        return false;
    }
    true
}

/// One Bionic prop_area shared memory file.
pub struct PropArea {
    base: *mut u8,
}

impl PropArea {
    fn init_new(path: &Path) -> io::Result<Self> {
        let cpath = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
        let fd = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o444,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::ftruncate(fd, PROP_AREA_SIZE as libc::off_t) } != 0 {
            let e = io::Error::last_os_error();
            unsafe { libc::close(fd) };
            return Err(e);
        }
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                PROP_AREA_SIZE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        let err = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        if ptr == libc::MAP_FAILED {
            return Err(err);
        }
        let mut area = Self {
            base: ptr as *mut u8,
        };
        area.init_header();
        Ok(area)
    }

    fn init_header(&mut self) {
        unsafe {
            // Fresh sparse file pages are zero filled. Replicate prop_area ctor:
            // bytes_used = root node + aligned dirty backup area (112).
            self.write_u32(0, 112);
            self.serial_atomic(4).store(0, Ordering::Relaxed);
            self.write_u32(8, PROP_AREA_MAGIC);
            self.write_u32(12, PROP_AREA_VERSION);
            std::ptr::write_bytes(self.base.add(16), 0, 28 * 4);
        }
    }

    fn data_base(&self) -> *mut u8 {
        unsafe { self.base.add(PROP_AREA_HEADER_SIZE) }
    }

    fn serial_atomic(&self, abs_off: usize) -> &AtomicU32 {
        unsafe { &*(self.base.add(abs_off) as *const AtomicU32) }
    }

    unsafe fn write_u32(&mut self, abs_off: usize, value: u32) {
        unsafe { std::ptr::write_unaligned(self.base.add(abs_off) as *mut u32, value) };
    }

    unsafe fn read_u32_at(&self, data_off: u32) -> u32 {
        unsafe { std::ptr::read_unaligned(self.data_base().add(data_off as usize) as *const u32) }
    }

    unsafe fn write_data_u32(&mut self, data_off: u32, value: u32) {
        unsafe {
            std::ptr::write_unaligned(self.data_base().add(data_off as usize) as *mut u32, value)
        };
    }

    fn data_slice(&self, data_off: u32, len: usize) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.data_base().add(data_off as usize), len) }
    }

    fn data_slice_mut(&mut self, data_off: u32, len: usize) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.data_base().add(data_off as usize), len) }
    }

    fn bytes_used(&self) -> usize {
        unsafe { std::ptr::read_unaligned(self.base as *const u32) as usize }
    }

    fn set_bytes_used(&mut self, used: usize) {
        unsafe {
            std::ptr::write_unaligned(self.base as *mut u32, used as u32);
        }
    }

    fn allocate_obj(&mut self, size: usize) -> Option<u32> {
        let aligned = (size + 3) & !3;
        let used = self.bytes_used();
        if used.checked_add(aligned)? > PROP_AREA_DATA_SIZE {
            return None;
        }
        let off = used as u32;
        self.set_bytes_used(used + aligned);
        Some(off)
    }

    fn new_prop_trie_node(&mut self, name: &[u8]) -> Option<u32> {
        let off = self.allocate_obj(PROP_TRIE_NODE_SIZE + name.len() + 1)?;
        unsafe {
            self.write_data_u32(off, name.len() as u32);
            self.write_data_u32(off + 4, 0);
            self.write_data_u32(off + 8, 0);
            self.write_data_u32(off + 12, 0);
            self.write_data_u32(off + 16, 0);
        }
        let slice = self.data_slice_mut(off + 20, name.len() + 1);
        slice[..name.len()].copy_from_slice(name);
        slice[name.len()] = 0;
        Some(off)
    }

    fn new_prop_info(&mut self, name: &[u8], value: &[u8]) -> Option<u32> {
        let info_off = self.allocate_obj(PROP_INFO_SIZE + name.len() + 1)?;
        let serial_ptr = unsafe { self.data_base().add(info_off as usize) as *const AtomicU32 };
        if value.len() >= PROP_VALUE_MAX {
            let long_off = self.allocate_obj(value.len() + 1)?;
            let long_offset = long_off.wrapping_sub(info_off);
            self.serial_atomic_checked(serial_ptr).store(
                ((LONG_ERROR.len() as u32) << 24) | LONG_FLAG,
                Ordering::Relaxed,
            );
            let err = self.data_slice_mut(info_off + 4, 56);
            err.fill(0);
            let bytes = LONG_ERROR.as_bytes();
            err[..bytes.len()].copy_from_slice(bytes);
            let off_bytes = long_offset.to_le_bytes();
            let off_slice = self.data_slice_mut(info_off + 4 + 56, 4);
            off_slice.copy_from_slice(&off_bytes);
            let long_val = self.data_slice_mut(long_off, value.len() + 1);
            long_val[..value.len()].copy_from_slice(value);
            long_val[value.len()] = 0;
        } else {
            self.serial_atomic_checked(serial_ptr)
                .store((value.len() as u32) << 24, Ordering::Relaxed);
            let val = self.data_slice_mut(info_off + 4, PROP_VALUE_MAX);
            val[..value.len()].copy_from_slice(value);
            val[value.len()] = 0;
        }
        let name_slice = self.data_slice_mut(info_off + 96, name.len() + 1);
        name_slice[..name.len()].copy_from_slice(name);
        name_slice[name.len()] = 0;
        Some(info_off)
    }

    fn serial_atomic_checked(&self, ptr: *const AtomicU32) -> &AtomicU32 {
        unsafe { &*ptr }
    }

    fn cmp_prop_name(one: &[u8], two: &[u8]) -> std::cmp::Ordering {
        one.len().cmp(&two.len()).then_with(|| one.cmp(two))
    }

    fn find_trie_node(&mut self, root: u32, token: &[u8], alloc: bool) -> Option<u32> {
        let mut current = root;
        loop {
            let (name_len, left, right) = unsafe {
                (
                    self.read_u32_at(current) as usize,
                    self.read_u32_at(current + 8),
                    self.read_u32_at(current + 12),
                )
            };
            let name = self.data_slice(current + 20, name_len);
            match Self::cmp_prop_name(token, name) {
                std::cmp::Ordering::Equal => return Some(current),
                ord => {
                    let link_field = if ord == std::cmp::Ordering::Less {
                        current + 8
                    } else {
                        current + 12
                    };
                    let child_off = if ord == std::cmp::Ordering::Less {
                        left
                    } else {
                        right
                    };
                    if child_off != 0 {
                        current = child_off;
                    } else if !alloc {
                        return None;
                    } else {
                        let new_off = self.new_prop_trie_node(token)?;
                        let field_ptr = unsafe {
                            self.data_base().add(link_field as usize) as *const AtomicU32
                        };
                        unsafe {
                            (&*field_ptr).store(new_off, Ordering::Release);
                        }
                        return Some(new_off);
                    }
                }
            }
        }
    }

    fn find_property(&mut self, name: &str, value: Option<&[u8]>) -> Option<u32> {
        let alloc = value.is_some();
        let mut remaining = name.as_bytes();
        let mut current = 0u32;
        loop {
            let sep = remaining.iter().position(|&b| b == b'.');
            let want_subtree = sep.is_some();
            let token = &remaining[..sep.unwrap_or(remaining.len())];
            if token.is_empty() {
                return None;
            }
            let children_off = unsafe { self.read_u32_at(current + 16) };
            let root = if children_off != 0 {
                children_off
            } else if alloc {
                let root = self.new_prop_trie_node(token)?;
                let child_ptr =
                    unsafe { self.data_base().add((current + 16) as usize) as *const AtomicU32 };
                unsafe {
                    (&*child_ptr).store(root, Ordering::Release);
                }
                root
            } else {
                return None;
            };
            current = self.find_trie_node(root, token, alloc)?;
            if !want_subtree {
                break;
            }
            remaining = &remaining[sep.unwrap() + 1..];
        }
        let prop_off = unsafe { self.read_u32_at(current + 4) };
        if prop_off != 0 {
            return Some(prop_off);
        }
        if let Some(value) = value {
            let info_off = self.new_prop_info(name.as_bytes(), value)?;
            let prop_ptr =
                unsafe { self.data_base().add((current + 4) as usize) as *const AtomicU32 };
            unsafe {
                (&*prop_ptr).store(info_off, Ordering::Release);
            }
            Some(info_off)
        } else {
            None
        }
    }

    pub fn find(&mut self, name: &str) -> Option<u32> {
        self.find_property(name, None)
    }

    fn bump_serial(&mut self, serial_area: &PropArea) {
        let serial = serial_area.serial_atomic(4);
        let next = serial.load(Ordering::Relaxed).wrapping_add(1);
        serial.store(next, Ordering::Release);
        futex_wake(serial as *const AtomicU32);
    }

    pub fn add(&mut self, name: &str, value: &[u8], serial_area: &PropArea) -> bool {
        if self.find_property(name, Some(value)).is_none() {
            return false;
        }
        self.bump_serial(serial_area);
        true
    }

    pub fn update(&mut self, info_off: u32, value: &[u8], serial_area: &PropArea) -> bool {
        if value.len() >= PROP_VALUE_MAX {
            return false;
        }
        let pi_ptr = unsafe { self.data_base().add(info_off as usize) };
        let serial = unsafe { &*(pi_ptr as *const AtomicU32) };
        let old_serial = serial.load(Ordering::Relaxed);
        if old_serial & LONG_FLAG != 0 {
            return false;
        }
        let old_len = (old_serial >> 24) as usize;
        if old_len >= PROP_VALUE_MAX {
            return false;
        }
        // Copy old value into dirty backup area (data_ + sizeof(prop_trie_node)).
        let old_value = self.data_slice(info_off + 4, old_len + 1).to_vec();
        let backup = self.data_slice_mut(20, old_len + 1);
        backup.copy_from_slice(&old_value);
        let dirty = old_serial | 1;
        serial.store(dirty, Ordering::Release);
        fence(Ordering::Release);
        let new_value = self.data_slice_mut(info_off + 4, PROP_VALUE_MAX);
        new_value[..value.len()].copy_from_slice(value);
        new_value[value.len()] = 0;
        let new_serial = ((value.len() as u32) << 24) | (dirty.wrapping_add(1) & 0x00ff_ffff);
        serial.store(new_serial, Ordering::Release);
        futex_wake(serial as *const AtomicU32);
        self.bump_serial(serial_area);
        true
    }

    pub fn get(&self, name: &str) -> Option<String> {
        // find_property only needs &mut for alloc path; use a small read-only
        // cursor here by cloning traversal logic without allocation.
        let mut remaining = name.as_bytes();
        let mut current = 0u32;
        loop {
            let sep = remaining.iter().position(|&b| b == b'.');
            let want_subtree = sep.is_some();
            let token = &remaining[..sep.unwrap_or(remaining.len())];
            let children_off = unsafe { self.read_u32_at(current + 16) };
            if children_off == 0 {
                return None;
            }
            let mut cur = children_off;
            let node_off = loop {
                let name_len = unsafe { self.read_u32_at(cur) } as usize;
                let node_name = self.data_slice(cur + 20, name_len);
                match Self::cmp_prop_name(token, node_name) {
                    std::cmp::Ordering::Equal => break cur,
                    std::cmp::Ordering::Less => {
                        let left = unsafe { self.read_u32_at(cur + 8) };
                        if left == 0 {
                            return None;
                        }
                        cur = left;
                    }
                    std::cmp::Ordering::Greater => {
                        let right = unsafe { self.read_u32_at(cur + 12) };
                        if right == 0 {
                            return None;
                        }
                        cur = right;
                    }
                }
            };
            current = node_off;
            if !want_subtree {
                break;
            }
            remaining = &remaining[sep.unwrap() + 1..];
        }
        let prop_off = unsafe { self.read_u32_at(current + 4) };
        if prop_off == 0 {
            return None;
        }
        let pi_ptr = unsafe { self.data_base().add(prop_off as usize) };
        let serial = unsafe { (*(pi_ptr as *const AtomicU32)).load(Ordering::Acquire) };
        if serial & LONG_FLAG != 0 {
            let offset =
                unsafe { std::ptr::read_unaligned(pi_ptr.add(4 + 56) as *const u32) } as usize;
            let long_ptr = unsafe { pi_ptr.add(offset) };
            let mut len = 0usize;
            unsafe {
                while *long_ptr.add(len) != 0 {
                    len += 1;
                    if len >= PROP_AREA_DATA_SIZE {
                        return None;
                    }
                }
                let bytes = std::slice::from_raw_parts(long_ptr, len);
                return Some(String::from_utf8_lossy(bytes).into_owned());
            }
        }
        let len = (serial >> 24) as usize;
        if len >= PROP_VALUE_MAX {
            return None;
        }
        let bytes = self.data_slice(prop_off + 4, len);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

impl Drop for PropArea {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.base as *mut libc::c_void, PROP_AREA_SIZE);
        }
    }
}

fn futex_wake(addr: *const AtomicU32) {
    unsafe {
        let _ = libc::syscall(
            libc::SYS_futex,
            addr as *const u32,
            libc::FUTEX_WAKE,
            i32::MAX,
            std::ptr::null::<libc::timespec>(),
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

struct PeerCred {
    pid: u32,
    uid: u32,
    gid: u32,
}

fn peer_cred(fd: RawFd) -> Option<PeerCred> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    if rc != 0 {
        return None;
    }
    Some(PeerCred {
        pid: cred.pid.max(0) as u32,
        uid: cred.uid,
        gid: cred.gid,
    })
}

fn read_exact_timeout(
    stream: &mut UnixStream,
    buf: &mut [u8],
    deadline: Instant,
) -> io::Result<bool> {
    let mut off = 0usize;
    while off < buf.len() {
        let now = Instant::now();
        if now >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "property read timeout",
            ));
        }
        let remaining = deadline.duration_since(now);
        let ms = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
        let mut pfd = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(e);
        }
        if rc == 0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "property read timeout",
            ));
        }
        if pfd.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "socket error",
            ));
        }
        match stream.read(&mut buf[off..]) {
            Ok(0) => {
                if off == 0 {
                    return Ok(false);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated property message",
                ));
            }
            Ok(n) => off += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn write_u32(stream: &mut UnixStream, value: u32) -> io::Result<()> {
    stream.write_all(&value.to_le_bytes())
}

pub struct PropertyService {
    info: PropertyInfo,
    areas: Vec<PropArea>,
    serial: PropArea,
    listener: UnixListener,
    listener_path: PathBuf,
    /// Number of properties seeded by boot loading/derivation (diagnostic only).
    seeded: usize,
    /// Authorized init control messages (ctl.start/stop/restart) queued for
    /// the session supervisor, which owns task lifecycle just like init.
    control_requests: Vec<(String, String)>,
}

impl PropertyService {
    pub fn start(boot_properties: &BTreeMap<String, String>) -> Result<Option<Self>, String> {
        Self::start_in(
            Path::new(PROP_CONTEXT_ROOT),
            Path::new(PROP_SOCKET_PATH),
            None,
            boot_properties,
        )
    }

    /// Start the property service with explicit paths. Production sessions use
    /// start(); tests use this to run against a private directory.
    pub fn start_in(
        root: &Path,
        socket_path: &Path,
        prop_files: Option<&[PathBuf]>,
        boot_properties: &BTreeMap<String, String>,
    ) -> Result<Option<Self>, String> {
        let info_path = root.join("property_info");
        if !info_path.exists() {
            eprintln!("[droidlayer-property] property_info absent; property service disabled");
            return Ok(None);
        }
        let info = PropertyInfo::load(&info_path)?;
        for (name, value) in boot_properties {
            validate_configured_boot_property(name, value)?;
            let Some(lookup) = info.lookup(name) else {
                return Err(format!(
                    "boot property {name:?} has no property_info context"
                ));
            };
            if !check_property_type(&lookup.type_name, value) {
                return Err(format!(
                    "boot property {name:?} value does not match type '{}'",
                    lookup.type_name
                ));
            }
        }
        let mut areas = Vec::with_capacity(info.contexts().len());
        for context in info.contexts() {
            if context.is_empty()
                || context.contains('/')
                || context.contains('\0')
                || context.contains("..")
            {
                return Err(format!("unsafe property context name {context:?}"));
            }
            let path = root.join(context);
            let area = PropArea::init_new(&path)
                .map_err(|e| format!("init property area {}: {e}", path.display()))?;
            areas.push(area);
        }
        let serial_path = root.join("properties_serial");
        let serial = PropArea::init_new(&serial_path)
            .map_err(|e| format!("init {}: {e}", serial_path.display()))?;
        let listener_path = socket_path.to_path_buf();
        if let Some(parent) = listener_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        match fs::remove_file(&listener_path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove {}: {e}", listener_path.display())),
        }
        let listener = UnixListener::bind(&listener_path)
            .map_err(|e| format!("bind {}: {e}", listener_path.display()))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("set nonblocking listener: {e}"))?;
        fs::set_permissions(&listener_path, fs::Permissions::from_mode(0o666))
            .map_err(|e| format!("chmod {}: {e}", listener_path.display()))?;

        let mut service = Self {
            info,
            areas,
            serial,
            listener,
            listener_path,
            seeded: 0,
            control_requests: Vec::new(),
        };
        service.seed_boot_properties(prop_files, boot_properties)?;
        eprintln!(
            "[droidlayer-property] ready: {} contexts, {} seeded property values (serial {})",
            service.info.contexts().len(),
            service.seeded_count(),
            service.serial_serial()
        );
        Ok(Some(service))
    }

    fn seeded_count(&self) -> usize {
        self.seeded
    }

    fn serial_serial(&self) -> u32 {
        self.serial.serial_atomic(4).load(Ordering::Relaxed)
    }

    pub fn listener_fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }

    /// Drain authorized init control properties (ctl.start/stop/restart) that
    /// the session supervisor must execute against its managed tasks.
    pub fn take_control_requests(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.control_requests)
    }

    pub fn accept_pending<'a, F>(&mut self, lookup: F)
    where
        F: Fn(u32) -> Option<&'a crate::TaskSpec>,
    {
        for _ in 0..64 {
            let (mut stream, _) = match self.listener.accept() {
                Ok(v) => v,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    eprintln!("[droidlayer-property] accept failed: {e}");
                    break;
                }
            };
            let _ = stream.set_nonblocking(false);
            let Some(cred) = peer_cred(stream.as_raw_fd()) else {
                eprintln!("[droidlayer-property] failed to read SO_PEERCRED");
                continue;
            };
            let task = lookup(cred.pid);
            let deadline = Instant::now() + Duration::from_secs(5);
            if let Err(e) = self.handle_client(&mut stream, cred, task, deadline) {
                eprintln!("[droidlayer-property] client error: {e}");
            }
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn handle_client(
        &mut self,
        stream: &mut UnixStream,
        cred: PeerCred,
        task: Option<&crate::TaskSpec>,
        deadline: Instant,
    ) -> io::Result<()> {
        let mut cmd_buf = [0u8; 4];
        match read_exact_timeout(stream, &mut cmd_buf, deadline) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(_) => {
                let _ = write_u32(stream, PROP_ERROR_READ_CMD);
                return Ok(());
            }
        }
        let cmd = u32::from_le_bytes(cmd_buf);
        match cmd {
            PROP_MSG_SETPROP => {
                let mut name_buf = [0u8; PROP_NAME_MAX];
                let mut value_buf = [0u8; PROP_VALUE_MAX];
                if !read_exact_timeout(stream, &mut name_buf, deadline)?
                    || !read_exact_timeout(stream, &mut value_buf, deadline)?
                {
                    return Ok(());
                }
                let name = cstr_field(&name_buf);
                let value = cstr_field(&value_buf);
                let result = self.handle_property_set(&name, &value, &cred, task);
                if result != PROP_SUCCESS {
                    eprintln!(
                        "[droidlayer-property] v1 set '{name}' from pid={} uid={} denied/failed: {:#x}",
                        cred.pid, cred.uid, result
                    );
                }
            }
            PROP_MSG_SETPROP2 => {
                let name_bytes = match recv_string(stream, deadline) {
                    Ok(v) => v,
                    Err(_) => {
                        let _ = write_u32(stream, PROP_ERROR_READ_DATA);
                        return Ok(());
                    }
                };
                let value_bytes = match recv_string(stream, deadline) {
                    Ok(v) => v,
                    Err(_) => {
                        let _ = write_u32(stream, PROP_ERROR_READ_DATA);
                        return Ok(());
                    }
                };
                let result = match (
                    std::str::from_utf8(&name_bytes),
                    std::str::from_utf8(&value_bytes),
                ) {
                    (Err(_), _) => PROP_ERROR_INVALID_NAME,
                    (Ok(name), Err(_)) => {
                        let _ = name;
                        PROP_ERROR_INVALID_VALUE
                    }
                    (Ok(name), Ok(value)) => self.handle_property_set(name, value, &cred, task),
                };
                write_u32(stream, result)?;
            }
            _ => {
                write_u32(stream, PROP_ERROR_INVALID_CMD)?;
            }
        }
        Ok(())
    }

    fn handle_property_set(
        &mut self,
        name: &str,
        value: &str,
        cred: &PeerCred,
        task: Option<&crate::TaskSpec>,
    ) -> u32 {
        if !is_legal_property_name(name) {
            self.log_deny(cred, task, name, "illegal property name");
            return PROP_ERROR_INVALID_NAME;
        }
        let is_control = matches!(
            name,
            "ctl.start"
                | "ctl.stop"
                | "ctl.restart"
                | "ctl.interface_start"
                | "ctl.interface_stop"
                | "ctl.interface_restart"
        );
        if (name.starts_with("ctl.") && !is_control) || name == "sys.powerctl" {
            self.log_deny(cred, task, name, "control properties are not enabled");
            return PROP_ERROR_HANDLE_CONTROL_MESSAGE;
        }
        if !is_legal_property_value(name, value) {
            self.log_deny(cred, task, name, "illegal property value");
            return PROP_ERROR_INVALID_VALUE;
        }
        let Some(info) = self.info.lookup(name) else {
            self.log_deny(cred, task, name, "no property_info context");
            return PROP_ERROR_PERMISSION_DENIED;
        };
        let allowed = match task {
            Some(t) if t.profile == TaskProfile::System => {
                t.property_permissions
                    .iter()
                    .any(|pattern| permission_matches(pattern, name))
                    || (!t.child_property_permissions.is_empty()
                        && process_name(cred.pid)
                            .and_then(|child| t.child_property_permissions.get(&child))
                            .is_some_and(|patterns| {
                                patterns
                                    .iter()
                                    .any(|pattern| permission_matches(pattern, name))
                            }))
            }
            _ => false,
        };
        if !allowed {
            self.log_deny(
                cred,
                task,
                name,
                &format!("no ACL grant (target context {})", info.context),
            );
            return PROP_ERROR_PERMISSION_DENIED;
        }
        if !check_property_type(&info.type_name, value) {
            self.log_deny(
                cred,
                task,
                name,
                &format!("value does not match type '{}'", info.type_name),
            );
            return PROP_ERROR_INVALID_VALUE;
        }
        if is_control {
            self.control_requests
                .push((name.to_string(), value.to_string()));
            eprintln!(
                "[droidlayer-property] task={} pid={} uid={} control {}={}",
                task.map(|t| t.id.as_str()).unwrap_or("?"),
                cred.pid,
                cred.uid,
                name,
                value
            );
            return PROP_SUCCESS;
        }
        if name == "selinux.restorecon_recursive" && !value.is_empty() {
            // AOSP init treats a non-empty write to this property as a request
            // to recursively restore SELinux labels, then publishes the
            // completed path so callers such as vold's RestoreconRecursive()
            // can proceed. The host has no SELinux LSM (tracked gap B2/B11),
            // so no labels can be applied here; complete the property protocol
            // under the same explicit per-task ACL instead of hanging vold.
            eprintln!(
                "[droidlayer-property] task={} pid={} uid={} restorecon {} (host has no SELinux; no relabel)",
                task.map(|t| t.id.as_str()).unwrap_or("?"),
                cred.pid,
                cred.uid,
                value
            );
            let res = self.set_internal(name, value, Some(&info));
            if res == PROP_SUCCESS {
                eprintln!(
                    "[droidlayer-property] task={} pid={} uid={} set {}={} (context {})",
                    task.map(|t| t.id.as_str()).unwrap_or("?"),
                    cred.pid,
                    cred.uid,
                    name,
                    value,
                    info.context
                );
            }
            return res;
        }
        let res = self.set_internal(name, value, Some(&info));
        if res == PROP_SUCCESS {
            eprintln!(
                "[droidlayer-property] task={} pid={} uid={} set {}={} (context {})",
                task.map(|t| t.id.as_str()).unwrap_or("?"),
                cred.pid,
                cred.uid,
                name,
                value,
                info.context
            );
        }
        res
    }

    fn log_deny(&self, cred: &PeerCred, task: Option<&crate::TaskSpec>, name: &str, reason: &str) {
        eprintln!(
            "[droidlayer-property] deny '{}' task={} pid={} uid={} gid={}: {}",
            name,
            task.map(|t| t.id.as_str()).unwrap_or("unmanaged"),
            cred.pid,
            cred.uid,
            cred.gid,
            reason
        );
    }

    fn set_internal(&mut self, name: &str, value: &str, known: Option<&PropertyLookup>) -> u32 {
        if !is_legal_property_name(name) || !is_legal_property_value(name, value) {
            return PROP_ERROR_INVALID_NAME;
        }
        let info = match known {
            Some(info) => PropertyLookup {
                context_index: info.context_index,
                context: info.context.clone(),
                type_name: info.type_name.clone(),
            },
            None => match self.info.lookup(name) {
                Some(info) => info,
                None => return PROP_ERROR_PERMISSION_DENIED,
            },
        };
        if !check_property_type(&info.type_name, value) {
            return PROP_ERROR_INVALID_VALUE;
        }
        let Some(area) = self.areas.get_mut(info.context_index) else {
            return PROP_ERROR_PERMISSION_DENIED;
        };
        if let Some(info_off) = area.find(name) {
            if name.starts_with("ro.") {
                return PROP_ERROR_READ_ONLY_PROPERTY;
            }
            if value.len() >= PROP_VALUE_MAX {
                return PROP_ERROR_INVALID_VALUE;
            }
            if area.update(info_off, value.as_bytes(), &self.serial) {
                PROP_SUCCESS
            } else {
                PROP_ERROR_SET_FAILED
            }
        } else {
            if area.add(name, value.as_bytes(), &self.serial) {
                PROP_SUCCESS
            } else {
                PROP_ERROR_SET_FAILED
            }
        }
    }

    fn set_trusted(&mut self, name: &str, value: &str) -> u32 {
        self.set_internal(name, value, None)
    }

    pub fn get(&self, name: &str) -> Option<String> {
        let info = self.info.lookup(name)?;
        let area = self.areas.get(info.context_index)?;
        area.get(name)
    }

    fn exists(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn seed_boot_properties(
        &mut self,
        prop_files: Option<&[PathBuf]>,
        boot_properties: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        let default_files: Vec<PathBuf> = [
            "/system/build.prop",
            "/system_ext/etc/build.prop",
            "/system_dlkm/etc/build.prop",
            "/vendor/default.prop",
            "/vendor/build.prop",
            "/vendor_dlkm/etc/build.prop",
            "/odm_dlkm/etc/build.prop",
            "/odm/etc/build.prop",
            "/product/etc/build.prop",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let standard_layout = prop_files.is_none();
        let files: &[PathBuf] = prop_files.unwrap_or(&default_files);
        for file in files {
            match fs::read_to_string(file) {
                Ok(text) => {
                    let count = parse_prop_file(&text, &mut props);
                    eprintln!(
                        "[droidlayer-property] loaded {count} entries from {}",
                        file.display()
                    );
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => eprintln!("[droidlayer-property] cannot read {}: {e}", file.display()),
            }
        }
        // product/etc/build.prop is canonical since S; older bundles used /product/build.prop.
        if standard_layout && !props.keys().any(|k| k.starts_with("ro.product.product.")) {
            if let Ok(text) = fs::read_to_string("/product/build.prop") {
                parse_prop_file(&text, &mut props);
            }
        }
        match self.set_trusted("ro.property_service.version", "2") {
            PROP_SUCCESS => self.seeded += 1,
            code => {
                eprintln!(
                    "[droidlayer-property] failed to set ro.property_service.version: {code:#x}"
                )
            }
        }
        let attempted = props.len();
        let mut applied = 0usize;
        for (name, value) in props {
            let code = self.set_trusted(&name, &value);
            if code == PROP_SUCCESS {
                applied += 1;
            } else {
                eprintln!("[droidlayer-property] boot prop {name} rejected: {code:#x}");
            }
        }
        self.seeded += applied;
        eprintln!(
            "[droidlayer-property] applied {applied}/{attempted} boot properties from build.prop files"
        );
        let boot_attempted = boot_properties.len();
        let mut boot_applied = 0usize;
        for (name, value) in boot_properties {
            if let Some(existing) = self.get(name) {
                if existing == *value {
                    boot_applied += 1;
                    continue;
                }
                return Err(format!(
                    "configured boot property {name}={value:?} conflicts with existing value {existing:?}"
                ));
            }
            let code = self.set_trusted(name, value);
            if code != PROP_SUCCESS {
                return Err(format!(
                    "configured boot property {name}={value:?} rejected: {code:#x}"
                ));
            }
            boot_applied += 1;
            eprintln!("[droidlayer-property] configured boot property {name}={value}");
        }
        if boot_attempted > 0 {
            self.seeded += boot_applied;
            eprintln!(
                "[droidlayer-property] applied {boot_applied}/{boot_attempted} configured boot properties"
            );
        }
        self.derive_boot_properties();
        Ok(())
    }

    fn set_derived(&mut self, name: &str, value: &str, log: bool) {
        if self.exists(name) {
            return;
        }
        let code = self.set_trusted(name, value);
        if code == PROP_SUCCESS {
            self.seeded += 1;
            if log {
                eprintln!("[droidlayer-property] derived {name}={value}");
            }
        } else {
            eprintln!("[droidlayer-property] derive {name}={value} rejected: {code:#x}");
        }
    }

    fn derive_boot_properties(&mut self) {
        let allowed_sources = ["odm", "product", "system_ext", "system", "vendor"];
        let default_order = "product,odm,vendor,system_ext,system";
        let order_raw = self
            .get("ro.product.property_source_order")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_order.to_string());
        let order: Vec<&str> = order_raw
            .split(',')
            .filter(|s| allowed_sources.contains(s))
            .collect();
        let order = if order.is_empty() {
            default_order.split(',').collect()
        } else {
            order
        };
        for field in ["brand", "device", "manufacturer", "model", "name"] {
            let base = format!("ro.product.{field}");
            if self.get(&base).map(|v| !v.is_empty()).unwrap_or(false) {
                continue;
            }
            for source in &order {
                let source_prop = format!("ro.product.{source}.{field}");
                if let Some(value) = self.get(&source_prop).filter(|v| !v.is_empty()) {
                    self.set_derived(&base, &value, true);
                    break;
                }
            }
        }
        if let Some(device) = self.get("ro.product.device").filter(|v| !v.is_empty()) {
            self.set_derived("ro.build.product", &device, true);
        }
        if !self.exists("ro.build.fingerprint") {
            let brand = self
                .get("ro.product.brand")
                .unwrap_or_else(|| "unknown".into());
            let name = self
                .get("ro.product.name")
                .unwrap_or_else(|| "unknown".into());
            let device = self
                .get("ro.product.device")
                .unwrap_or_else(|| "unknown".into());
            let mut fingerprint = format!("{brand}/{name}");
            let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            let sixteen = self
                .get("ro.product.build.16k_page.enabled")
                .map(|v| v == "true" || v == "1")
                .unwrap_or(false);
            if sixteen && page_size == 16384 {
                fingerprint.push_str("_16kb");
            }
            let release = self
                .get("ro.build.version.release_or_codename")
                .unwrap_or_else(|| "unknown".into());
            let id = self.get("ro.build.id").unwrap_or_else(|| "unknown".into());
            let incremental = self
                .get("ro.build.version.incremental")
                .unwrap_or_else(|| "unknown".into());
            let build_type = self
                .get("ro.build.type")
                .unwrap_or_else(|| "unknown".into());
            let tags = self
                .get("ro.build.tags")
                .unwrap_or_else(|| "unknown".into());
            fingerprint.push_str(&format!(
                "/{device}:{release}/{id}/{incremental}:{build_type}/{tags}"
            ));
            self.set_derived("ro.build.fingerprint", &fingerprint, true);
        }
        if !self.exists("ro.product.cpu.abilist") {
            let mut abilist32 = String::new();
            let mut abilist64 = String::new();
            for source in ["product", "odm", "vendor", "system"] {
                let p32 = format!("ro.{source}.product.cpu.abilist32");
                let p64 = format!("ro.{source}.product.cpu.abilist64");
                abilist32 = self.get(&p32).unwrap_or_default();
                abilist64 = self.get(&p64).unwrap_or_default();
                if !abilist32.is_empty() || !abilist64.is_empty() {
                    break;
                }
            }
            let mut merged = abilist64.clone();
            if !abilist32.is_empty() {
                if !merged.is_empty() {
                    merged.push(',');
                }
                merged.push_str(&abilist32);
            }
            self.set_derived("ro.product.cpu.abilist", &merged, true);
            self.set_derived("ro.product.cpu.abilist32", &abilist32, false);
            self.set_derived("ro.product.cpu.abilist64", &abilist64, false);
        }
        if !self.exists("ro.vendor.api_level") {
            const VENDOR_API_MAX: i64 = 1_000_000;
            const API_FUTURE: i64 = 10_000;
            const API_V: i64 = 35;
            let board_first = self
                .get("ro.board.first_api_level")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(VENDOR_API_MAX);
            let frozen = board_first != VENDOR_API_MAX;
            let board_api = self
                .get("ro.board.api_level")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(board_first);
            let effective_board = if frozen { board_api } else { VENDOR_API_MAX };
            let mut product_first = self
                .get("ro.product.first_api_level")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(API_FUTURE);
            if product_first == API_FUTURE {
                product_first = self
                    .get("ro.build.version.sdk")
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(API_FUTURE);
            }
            let converted = if product_first < API_V {
                product_first
            } else if product_first < API_FUTURE {
                202404 + (product_first - API_V) * 100
            } else {
                -1
            };
            let vendor_level = if converted < 0 {
                VENDOR_API_MAX
            } else {
                converted.min(effective_board)
            };
            self.set_derived("ro.vendor.api_level", &vendor_level.to_string(), true);
        }
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page_size > 0 {
            self.set_derived(
                "ro.boot.hardware.cpu.pagesize",
                &page_size.to_string(),
                false,
            );
        }
    }
}

impl Drop for PropertyService {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.listener_path);
    }
}

fn cstr_field(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

fn recv_string(stream: &mut UnixStream, deadline: Instant) -> io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    if !read_exact_timeout(stream, &mut len_buf, deadline)? {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "missing length",
        ));
    }
    let len = u32::from_le_bytes(len_buf);
    if len > 0xffff {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "string too large",
        ));
    }
    if len == 0 {
        return Ok(Vec::new());
    }
    let mut data = vec![0u8; len as usize];
    if !read_exact_timeout(stream, &mut data, deadline)? {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "missing string",
        ));
    }
    Ok(data)
}

fn parse_prop_file(text: &str, out: &mut BTreeMap<String, String>) -> usize {
    let mut count = 0usize;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("import ") {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.starts_with("ctl.") || key == "sys.powerctl" || key == "selinux.restorecon_recursive"
        {
            continue;
        }
        if !is_legal_property_name(key) {
            continue;
        }
        out.insert(key.to_string(), value.to_string());
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "droidlayer-property-test-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, AtomicOrdering::Relaxed)
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn encode_property_info() -> Vec<u8> {
        // Minimal serialized property info: contexts [build, bool, default],
        // types [int, bool, string], root prefixes for test.bool, ro., default.
        let contexts = [
            "u:object_r:test_build_prop:s0",
            "u:object_r:test_bool_prop:s0",
            "u:object_r:default_prop:s0",
        ];
        let types = ["int", "bool", "string"];
        let mut data = vec![0u8; 24];
        let contexts_off = 24;
        let push_u32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
        push_u32(&mut data, contexts.len() as u32);
        let offs_pos = data.len();
        for _ in 0..contexts.len() {
            push_u32(&mut data, 0);
        }
        for (i, s) in contexts.iter().enumerate() {
            let off = data.len() as u32;
            data[offs_pos + i * 4..offs_pos + i * 4 + 4].copy_from_slice(&off.to_le_bytes());
            data.extend_from_slice(s.as_bytes());
            data.push(0);
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let types_off = data.len() as u32;
        push_u32(&mut data, types.len() as u32);
        let toffs_pos = data.len();
        for _ in 0..types.len() {
            push_u32(&mut data, 0);
        }
        for (i, s) in types.iter().enumerate() {
            let off = data.len() as u32;
            data[toffs_pos + i * 4..toffs_pos + i * 4 + 4].copy_from_slice(&off.to_le_bytes());
            data.extend_from_slice(s.as_bytes());
            data.push(0);
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        // Trie node and entries.
        let root_off = data.len() as u32;
        // root node placeholder (28 bytes)
        data.resize(data.len() + 28, 0);
        let root_entry_off = data.len() as u32;
        let empty_name_off = data.len() as u32 + 16;
        push_u32(&mut data, empty_name_off);
        push_u32(&mut data, 0);
        push_u32(&mut data, NONE_INDEX);
        push_u32(&mut data, NONE_INDEX);
        data.push(0);
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let mut prefix_offsets = Vec::new();
        for (name, ctx, ty) in [
            ("test.bool", 1u32, 1u32),
            ("ro.", 0u32, 0u32),
            ("ctl.", 2u32, 2u32),
            ("", 2u32, 2u32),
        ] {
            let name_off = data.len() as u32;
            data.extend_from_slice(name.as_bytes());
            data.push(0);
            while data.len() % 4 != 0 {
                data.push(0);
            }
            let entry_off = data.len() as u32;
            push_u32(&mut data, name_off);
            push_u32(&mut data, name.len() as u32);
            push_u32(&mut data, ctx);
            push_u32(&mut data, ty);
            prefix_offsets.push(entry_off);
        }
        let prefix_array_off = data.len() as u32;
        for off in &prefix_offsets {
            push_u32(&mut data, *off);
        }
        // Fill root node.
        let node = [
            root_entry_off,
            0u32,
            0u32,
            4u32,
            prefix_array_off,
            0u32,
            0u32,
        ];
        for (i, v) in node.iter().enumerate() {
            data[root_off as usize + i * 4..root_off as usize + i * 4 + 4]
                .copy_from_slice(&v.to_le_bytes());
        }
        let size = data.len() as u32;
        data[0..4].copy_from_slice(&1u32.to_le_bytes());
        data[4..8].copy_from_slice(&1u32.to_le_bytes());
        data[8..12].copy_from_slice(&size.to_le_bytes());
        data[12..16].copy_from_slice(&(contexts_off as u32).to_le_bytes());
        data[16..20].copy_from_slice(&types_off.to_le_bytes());
        data[20..24].copy_from_slice(&root_off.to_le_bytes());
        data
    }

    #[test]
    fn parses_serialized_property_info_and_lookup_prefixes() {
        let info = PropertyInfo::parse(encode_property_info()).unwrap();
        assert_eq!(info.contexts().len(), 3);
        let ro = info.lookup("ro.build.version.sdk").unwrap();
        assert_eq!(ro.context, "u:object_r:test_build_prop:s0");
        assert_eq!(ro.type_name, "int");
        let unknown = info.lookup("foo.bar").unwrap();
        assert_eq!(unknown.context, "u:object_r:default_prop:s0");
        assert_eq!(unknown.type_name, "string");
        // Prefixes on the root include "ro." first, then default.
        let ro2 = info.lookup("ro.anything").unwrap();
        assert_eq!(ro2.context_index, 0);
    }

    #[test]
    fn validates_property_names_values_and_types() {
        assert!(is_legal_property_name("ro.build.version.sdk"));
        assert!(is_legal_property_name("servicemanager.ready"));
        assert!(!is_legal_property_name(""));
        assert!(!is_legal_property_name(".ro"));
        assert!(!is_legal_property_name("ro."));
        assert!(!is_legal_property_name("ro..x"));
        assert!(!is_legal_property_name("ro/bad"));
        assert!(!is_legal_property_name("ro bad"));
        assert!(is_valid_permission_pattern("servicemanager.ready"));
        assert!(is_valid_permission_pattern("hwservicemanager.*"));
        assert!(!is_valid_permission_pattern("*"));
        assert!(!is_valid_permission_pattern("bad/name"));
        assert!(permission_matches(
            "hwservicemanager.*",
            "hwservicemanager.disabled"
        ));
        assert!(!permission_matches(
            "hwservicemanager.*",
            "ro.hwservicemanager.disabled"
        ));
        assert!(permission_matches(
            "servicemanager.ready",
            "servicemanager.ready"
        ));
        assert!(is_legal_property_value("foo", &"x".repeat(91)));
        assert!(!is_legal_property_value("foo", &"x".repeat(92)));
        assert!(is_legal_property_value("ro.foo", &"x".repeat(300)));
        assert!(check_property_type("bool", "true"));
        assert!(!check_property_type("bool", "yes"));
        assert!(!check_property_type("int", "-0x10"));
        assert!(check_property_type("int", "0x10"));
        assert!(check_property_type("int", "37"));
        assert!(check_property_type("int", "-9223372036854775808"));
        assert!(!check_property_type("int", "9223372036854775808"));
        assert!(!check_property_type("int", "1x"));
        assert!(check_property_type("uint", "0x10"));
        assert!(check_property_type("uint", "+10"));
        assert!(!check_property_type("uint", "+0x10"));
        assert!(!check_property_type("uint", "-1"));
        assert!(check_property_type("enum a b", "b"));
        assert!(!check_property_type("enum a b", "c"));
        assert!(check_property_type("string", "anything"));
        assert!(check_property_type("int", ""));
    }

    #[test]
    fn prop_area_add_update_get_serial_and_long_value() {
        let dir = tmpdir("area");
        let path = dir.join("u:object_r:test_prop:s0");
        let mut area = PropArea::init_new(&path).unwrap();
        let serial_path = dir.join("properties_serial");
        let serial = PropArea::init_new(&serial_path).unwrap();
        assert_eq!(serial.serial_atomic(4).load(Ordering::Relaxed), 0);
        assert!(area.add("ro.build.version.sdk", b"37", &serial));
        assert_eq!(area.get("ro.build.version.sdk").as_deref(), Some("37"));
        assert_eq!(serial.serial_atomic(4).load(Ordering::Relaxed), 1);
        assert!(area.find("ro.build.version.sdk").is_some());
        let off = area.find("foo.bar").is_none();
        assert!(off);
        assert!(area.add("foo.bar", b"one", &serial));
        assert_eq!(area.get("foo.bar").as_deref(), Some("one"));
        let pi = area.find("foo.bar").unwrap();
        assert!(area.update(pi, b"two", &serial));
        assert_eq!(area.get("foo.bar").as_deref(), Some("two"));
        assert_eq!(serial.serial_atomic(4).load(Ordering::Relaxed), 3);
        // Check prop_info serial is even and encodes value length.
        let serial_val = unsafe {
            (*(area.data_base().add(pi as usize) as *const AtomicU32)).load(Ordering::Relaxed)
        };
        assert_eq!(serial_val & 1, 0);
        assert_eq!(serial_val >> 24, 3);
        let val = area.get("foo.bar").unwrap();
        assert_eq!(val.len(), 3);
        let long_val = "y".repeat(200);
        assert!(area.add("ro.long.value", long_val.as_bytes(), &serial));
        assert_eq!(
            area.get("ro.long.value").as_deref(),
            Some(long_val.as_str())
        );
        // File must be exactly 128 KiB with Bionic magic/version and no write bits.
        let meta = fs::metadata(&path).unwrap();
        assert_eq!(meta.len(), PROP_AREA_SIZE as u64);
        assert_eq!(meta.permissions().mode() & 0o222, 0);
        let raw = fs::read(&path).unwrap();
        assert_eq!(
            u32::from_le_bytes(raw[8..12].try_into().unwrap()),
            PROP_AREA_MAGIC
        );
        assert_eq!(
            u32::from_le_bytes(raw[12..16].try_into().unwrap()),
            PROP_AREA_VERSION
        );
        drop(area);
        drop(serial);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn parses_build_prop_lines_and_skips_control_properties() {
        let mut out = BTreeMap::new();
        let n = parse_prop_file(
            "# comment\nro.foo = bar \nctl.start=surfaceflinger\nsys.powerctl=reboot\nbad/key=x\npersist.x=y\n",
            &mut out,
        );
        assert_eq!(n, 2);
        assert_eq!(out.get("ro.foo").map(String::as_str), Some("bar"));
        assert_eq!(out.get("persist.x").map(String::as_str), Some("y"));
        assert!(!out.contains_key("ctl.start"));
        assert!(!out.contains_key("sys.powerctl"));
    }

    fn test_task(id: &str, profile: TaskProfile, perms: &[&str]) -> crate::TaskSpec {
        crate::TaskSpec {
            id: id.to_string(),
            program: "/system/bin/true".to_string(),
            args: Vec::new(),
            env: BTreeMap::new(),
            profile,
            uid: None,
            gid: None,
            property_permissions: perms.iter().map(|s| s.to_string()).collect(),
            child_property_permissions: BTreeMap::new(),
            capabilities: Vec::new(),
            interfaces: Vec::new(),
            sockets: Vec::new(),
            stdio: crate::StdioMode::Inherit,
        }
    }

    fn start_test_service(
        tag: &str,
        prop_files: Option<&[PathBuf]>,
    ) -> (PathBuf, PathBuf, PropertyService) {
        let dir = tmpdir(tag);
        fs::write(dir.join("property_info"), encode_property_info()).unwrap();
        let socket = dir.join("property_service");
        let svc = PropertyService::start_in(&dir, &socket, prop_files, &BTreeMap::new())
            .unwrap()
            .unwrap();
        (dir, socket, svc)
    }

    fn write_v2_request(socket: &Path, name: &str, value: &str) -> UnixStream {
        let mut stream = UnixStream::connect(socket).unwrap();
        let mut buf = Vec::new();
        buf.extend_from_slice(&PROP_MSG_SETPROP2.to_le_bytes());
        buf.extend_from_slice(&(name.len() as u32).to_le_bytes());
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(&(value.len() as u32).to_le_bytes());
        buf.extend_from_slice(value.as_bytes());
        stream.write_all(&buf).unwrap();
        stream
    }

    fn request_v2(
        svc: &mut PropertyService,
        socket: &Path,
        task: &crate::TaskSpec,
        name: &str,
        value: &str,
    ) -> u32 {
        let mut stream = write_v2_request(socket, name, value);
        svc.accept_pending(|_| Some(task));
        let mut resp = [0u8; 4];
        stream.read_exact(&mut resp).unwrap();
        u32::from_le_bytes(resp)
    }

    #[test]
    fn property_service_v2_protocol_acl_types_readonly_and_serial() {
        let (dir, socket, mut svc) = start_test_service("svc-v2", Some(&[]));
        assert_eq!(svc.get("ro.property_service.version").as_deref(), Some("2"));
        let serial_before = u32::from_le_bytes(
            fs::read(dir.join("properties_serial")).unwrap()[4..8]
                .try_into()
                .unwrap(),
        );

        let system = test_task(
            "svc",
            TaskProfile::System,
            &[
                "test.*",
                "ro.test.*",
                "ctl.start",
                "ctl.stop",
                "ctl.interface_start",
                "selinux.restorecon_recursive",
            ],
        );
        let denied = test_task("denied", TaskProfile::System, &[]);
        let app = test_task("app", TaskProfile::App, &["test.*"]);

        // Allowed mutable property add and update.
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "test.string", "hello"),
            PROP_SUCCESS
        );
        assert_eq!(svc.get("test.string").as_deref(), Some("hello"));
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "test.string", "world"),
            PROP_SUCCESS
        );
        assert_eq!(svc.get("test.string").as_deref(), Some("world"));
        let serial_after = u32::from_le_bytes(
            fs::read(dir.join("properties_serial")).unwrap()[4..8]
                .try_into()
                .unwrap(),
        );
        assert_eq!(serial_after, serial_before + 2);

        // Type validation for a bool property.
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "test.bool", "yes"),
            PROP_ERROR_INVALID_VALUE
        );
        assert_eq!(svc.get("test.bool"), None);
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "test.bool", "true"),
            PROP_SUCCESS
        );
        assert_eq!(svc.get("test.bool").as_deref(), Some("true"));

        // Write-once ro.* semantics.
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "ro.test.key", "1"),
            PROP_SUCCESS
        );
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "ro.test.key", "2"),
            PROP_ERROR_READ_ONLY_PROPERTY
        );
        assert_eq!(svc.get("ro.test.key").as_deref(), Some("1"));

        // Default-deny ACL and app-profile denial.
        assert_eq!(
            request_v2(&mut svc, &socket, &denied, "test.string", "hacked"),
            PROP_ERROR_PERMISSION_DENIED
        );
        assert_eq!(svc.get("test.string").as_deref(), Some("world"));
        assert_eq!(
            request_v2(&mut svc, &socket, &app, "test.string", "hacked"),
            PROP_ERROR_PERMISSION_DENIED
        );

        // Malformed name, control property, invalid command, oversized string.
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "bad..name", "x"),
            PROP_ERROR_INVALID_NAME
        );
        assert_eq!(
            request_v2(&mut svc, &socket, &denied, "ctl.start", "x"),
            PROP_ERROR_PERMISSION_DENIED
        );
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "ctl.start", "idmap2d"),
            PROP_SUCCESS
        );
        assert_eq!(
            request_v2(
                &mut svc,
                &socket,
                &system,
                "ctl.interface_start",
                "aidl/artd"
            ),
            PROP_SUCCESS
        );
        assert_eq!(
            svc.take_control_requests(),
            vec![
                ("ctl.start".to_string(), "idmap2d".to_string()),
                ("ctl.interface_start".to_string(), "aidl/artd".to_string()),
            ]
        );
        assert_eq!(
            request_v2(&mut svc, &socket, &system, "sys.powerctl", "x"),
            PROP_ERROR_HANDLE_CONTROL_MESSAGE
        );
        // selinux.restorecon_recursive follows init's request/completion
        // protocol, gated by an explicit ACL grant.
        assert_eq!(
            request_v2(
                &mut svc,
                &socket,
                &denied,
                "selinux.restorecon_recursive",
                "/data/system_ce/0"
            ),
            PROP_ERROR_PERMISSION_DENIED
        );
        assert_eq!(
            request_v2(
                &mut svc,
                &socket,
                &app,
                "selinux.restorecon_recursive",
                "/data/system_ce/0"
            ),
            PROP_ERROR_PERMISSION_DENIED
        );
        assert_eq!(
            request_v2(
                &mut svc,
                &socket,
                &system,
                "selinux.restorecon_recursive",
                ""
            ),
            PROP_SUCCESS
        );
        assert_eq!(svc.get("selinux.restorecon_recursive").as_deref(), Some(""));
        assert_eq!(
            request_v2(
                &mut svc,
                &socket,
                &system,
                "selinux.restorecon_recursive",
                "/data/system_ce/0"
            ),
            PROP_SUCCESS
        );
        assert_eq!(
            svc.get("selinux.restorecon_recursive").as_deref(),
            Some("/data/system_ce/0")
        );
        let mut bad_cmd = UnixStream::connect(&socket).unwrap();
        bad_cmd.write_all(&0xdead_beefu32.to_le_bytes()).unwrap();
        svc.accept_pending(|_| Some(&system));
        let mut resp = [0u8; 4];
        bad_cmd.read_exact(&mut resp).unwrap();
        assert_eq!(u32::from_le_bytes(resp), PROP_ERROR_INVALID_CMD);

        let mut oversized = UnixStream::connect(&socket).unwrap();
        oversized
            .write_all(&PROP_MSG_SETPROP2.to_le_bytes())
            .unwrap();
        oversized.write_all(&0x10000u32.to_le_bytes()).unwrap();
        svc.accept_pending(|_| Some(&system));
        oversized.read_exact(&mut resp).unwrap();
        assert_eq!(u32::from_le_bytes(resp), PROP_ERROR_READ_DATA);

        // Legacy v1 protocol updates the same shared area and closes without reply.
        let mut v1 = UnixStream::connect(&socket).unwrap();
        let mut msg = Vec::new();
        msg.extend_from_slice(&PROP_MSG_SETPROP.to_le_bytes());
        let mut name = [0u8; PROP_NAME_MAX];
        name[.."test.string".len()].copy_from_slice(b"test.string");
        let mut value = [0u8; PROP_VALUE_MAX];
        value[.."legacy".len()].copy_from_slice(b"legacy");
        msg.extend_from_slice(&name);
        msg.extend_from_slice(&value);
        v1.write_all(&msg).unwrap();
        svc.accept_pending(|_| Some(&system));
        let mut eof = [0u8; 1];
        assert_eq!(v1.read(&mut eof).unwrap(), 0);
        assert_eq!(svc.get("test.string").as_deref(), Some("legacy"));

        // Area files and socket permissions.
        let ctx_meta = fs::metadata(dir.join("u:object_r:default_prop:s0")).unwrap();
        assert_eq!(ctx_meta.len(), PROP_AREA_SIZE as u64);
        assert_eq!(ctx_meta.permissions().mode() & 0o777, 0o444);
        let sock_meta = fs::metadata(&socket).unwrap();
        assert_eq!(sock_meta.permissions().mode() & 0o777, 0o666);

        drop(svc);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn property_service_seeds_build_props_last_wins_and_derives() {
        let dir = tmpdir("svc-seed");
        let p1 = dir.join("one.prop");
        let p2 = dir.join("two.prop");
        fs::write(
            &p1,
            "ro.build.version.sdk=37\nro.property_service.version=1\nro.product.brand=Android\n",
        )
        .unwrap();
        fs::write(&p2, "ro.build.version.sdk=38\n").unwrap();
        fs::write(dir.join("property_info"), encode_property_info()).unwrap();
        let socket = dir.join("property_service");
        let files = vec![p1, p2];
        let svc = PropertyService::start_in(&dir, &socket, Some(&files), &BTreeMap::new())
            .unwrap()
            .unwrap();
        assert_eq!(svc.get("ro.property_service.version").as_deref(), Some("2"));
        assert_eq!(svc.get("ro.build.version.sdk").as_deref(), Some("38"));
        assert_eq!(svc.get("ro.vendor.api_level").as_deref(), Some("202704"));
        // The synthetic ro. prefix types every ro.* property as int, so the
        // string brand property must have been rejected by type validation.
        assert_eq!(svc.get("ro.product.brand"), None);
        drop(svc);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn property_service_applies_configured_boot_properties_and_rejects_conflicts() {
        let dir = tmpdir("svc-bootprops");
        let p = dir.join("props");
        fs::write(&p, "ro.product.brand=Android\n").unwrap();
        fs::write(dir.join("property_info"), encode_property_info()).unwrap();
        let socket = dir.join("property_service");
        let mut boot = BTreeMap::new();
        boot.insert("ro.test.boot".to_string(), "7".to_string());
        let svc = PropertyService::start_in(&dir, &socket, Some(std::slice::from_ref(&p)), &boot)
            .unwrap()
            .unwrap();
        assert_eq!(svc.get("ro.test.boot").as_deref(), Some("7"));
        drop(svc);

        let mut conflict = BTreeMap::new();
        conflict.insert("ro.test.boot".to_string(), "8".to_string());
        assert!(
            PropertyService::start_in(&dir, &socket, Some(std::slice::from_ref(&p)), &conflict)
                .is_err()
        );

        let mut bad_type = BTreeMap::new();
        bad_type.insert("test.bool".to_string(), "yes".to_string());
        assert!(
            PropertyService::start_in(&dir, &socket, Some(std::slice::from_ref(&p)), &bad_type)
                .is_err()
        );
        let _ = fs::remove_dir_all(dir);
    }
}
