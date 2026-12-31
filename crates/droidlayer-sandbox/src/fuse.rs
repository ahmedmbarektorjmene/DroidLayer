//! Minimal raw FUSE server exposing the host user's home directory as
//! Android's shared internal storage at /storage/emulated/0.
//!
//! The server owns a directory fd for the host home and resolves every path
//! relative to it with openat2(RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|
//! RESOLVE_NO_MAGICLINKS). Host symlinks and special files are hidden. Host
//! filesystem permissions and ownership are never modified: FUSE reports
//! synthetic permissive attributes and enforces Android scoped storage from
//! the caller uid carried in each FUSE request header.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::storage;

const FUSE_ROOT_ID: u64 = 1;
const FUSE_INIT: u32 = 26;
const FUSE_LOOKUP: u32 = 1;
const FUSE_FORGET: u32 = 2;
const FUSE_GETATTR: u32 = 3;
const FUSE_SETATTR: u32 = 4;
const FUSE_READLINK: u32 = 5;
const FUSE_SYMLINK: u32 = 6;
const FUSE_MKNOD: u32 = 8;
const FUSE_MKDIR: u32 = 9;
const FUSE_UNLINK: u32 = 10;
const FUSE_RMDIR: u32 = 11;
const FUSE_RENAME: u32 = 12;
const FUSE_LINK: u32 = 13;
const FUSE_OPEN: u32 = 14;
const FUSE_READ: u32 = 15;
const FUSE_WRITE: u32 = 16;
const FUSE_STATFS: u32 = 17;
const FUSE_RELEASE: u32 = 18;
const FUSE_FSYNC: u32 = 20;
const FUSE_SETXATTR: u32 = 21;
const FUSE_GETXATTR: u32 = 22;
const FUSE_LISTXATTR: u32 = 23;
const FUSE_REMOVEXATTR: u32 = 24;
const FUSE_FLUSH: u32 = 25;
const FUSE_OPENDIR: u32 = 27;
const FUSE_READDIR: u32 = 28;
const FUSE_RELEASEDIR: u32 = 29;
const FUSE_FSYNCDIR: u32 = 30;
const FUSE_ACCESS: u32 = 34;
const FUSE_CREATE: u32 = 35;
const FUSE_INTERRUPT: u32 = 36;
const FUSE_DESTROY: u32 = 38;
const FUSE_BATCH_FORGET: u32 = 42;
const FUSE_FALLOCATE: u32 = 43;
const FUSE_RENAME2: u32 = 45;
const FUSE_LSEEK: u32 = 46;

const FUSE_ASYNC_READ: u32 = 1 << 0;
const FUSE_BIG_WRITES: u32 = 1 << 5;
const FUSE_PARALLEL_DIROPS: u32 = 1 << 18;
const FUSE_POSIX_ACL: u32 = 1 << 20;

const FATTR_MODE: u32 = 1 << 0;
const FATTR_SIZE: u32 = 1 << 3;
const FATTR_ATIME: u32 = 1 << 4;
const FATTR_MTIME: u32 = 1 << 5;
const FATTR_ATIME_NOW: u32 = 1 << 7;
const FATTR_MTIME_NOW: u32 = 1 << 8;

const S_IFMT: u32 = 0o170000;
const S_IFLNK: u32 = 0o120000;
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;

const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
const RESOLVE_NO_SYMLINKS: u64 = 0x04;
const RESOLVE_BENEATH: u64 = 0x08;
const RESOLVE_FLAGS: u64 = RESOLVE_NO_MAGICLINKS | RESOLVE_NO_SYMLINKS | RESOLVE_BENEATH;

const MAX_WRITE: u32 = 131072;
const READ_BUF_SIZE: usize = 256 * 1024;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseInHeader {
    len: u32,
    opcode: u32,
    unique: u64,
    nodeid: u64,
    uid: u32,
    gid: u32,
    pid: u32,
    total_extlen: u16,
    padding: u16,
}

#[repr(C)]
struct FuseOutHeader {
    len: u32,
    error: i32,
    unique: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseInitIn {
    major: u32,
    minor: u32,
    max_readahead: u32,
    flags: u32,
    flags2: u32,
    unused: [u32; 11],
}

#[repr(C)]
struct FuseInitOut {
    major: u32,
    minor: u32,
    max_readahead: u32,
    flags: u32,
    max_background: u16,
    congestion_threshold: u16,
    max_write: u32,
    time_gran: u32,
    max_pages: u16,
    map_alignment: u16,
    flags2: u32,
    max_stack_depth: u32,
    request_timeout: u16,
    unused: [u16; 11],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseAttr {
    ino: u64,
    size: u64,
    blocks: u64,
    atime: u64,
    mtime: u64,
    ctime: u64,
    atimensec: u32,
    mtimensec: u32,
    ctimensec: u32,
    mode: u32,
    nlink: u32,
    uid: u32,
    gid: u32,
    rdev: u32,
    blksize: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseEntryOut {
    nodeid: u64,
    generation: u64,
    entry_valid: u64,
    attr_valid: u64,
    entry_valid_nsec: u32,
    attr_valid_nsec: u32,
    attr: FuseAttr,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseAttrOut {
    attr_valid: u64,
    attr_valid_nsec: u32,
    dummy: u32,
    attr: FuseAttr,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseOpenOut {
    fh: u64,
    open_flags: u32,
    backing_id: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseGetxattrOut {
    size: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseWriteIn {
    fh: u64,
    offset: u64,
    size: u32,
    write_flags: u32,
    lock_owner: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseWriteOut {
    size: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseReadIn {
    fh: u64,
    offset: u64,
    size: u32,
    read_flags: u32,
    lock_owner: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseCreateIn {
    flags: u32,
    mode: u32,
    umask: u32,
    open_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseMkdirIn {
    mode: u32,
    umask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseMknodIn {
    mode: u32,
    rdev: u32,
    umask: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseRenameIn {
    newdir: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseRename2In {
    newdir: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseLinkIn {
    oldnodeid: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseSetattrIn {
    valid: u32,
    padding: u32,
    fh: u64,
    size: u64,
    lock_owner: u64,
    atime: u64,
    mtime: u64,
    ctime: u64,
    atimensec: u32,
    mtimensec: u32,
    ctimensec: u32,
    mode: u32,
    unused4: u32,
    uid: u32,
    gid: u32,
    unused5: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseReleaseIn {
    fh: u64,
    flags: u32,
    release_flags: u32,
    lock_owner: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseFsyncIn {
    fh: u64,
    fsync_flags: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseKstatfs {
    blocks: u64,
    bfree: u64,
    bavail: u64,
    files: u64,
    ffree: u64,
    bsize: u32,
    namelen: u32,
    frsize: u32,
    padding: u32,
    spare: [u32; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseStatfsOut {
    st: FuseKstatfs,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseFallocateIn {
    fh: u64,
    offset: u64,
    length: u64,
    mode: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseLseekIn {
    fh: u64,
    offset: u64,
    whence: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FuseLseekOut {
    offset: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

#[repr(C)]
struct FuseDirentHeader {
    ino: u64,
    off: u64,
    namelen: u32,
    typ: u32,
}

struct DirEntry {
    name: String,
    ino: u64,
    typ: u32,
}

struct DirHandle {
    entries: Vec<DirEntry>,
}

#[derive(Clone)]
struct Grant {
    path: String,
    prefix: bool,
    write: bool,
}

struct Policer {
    packages: HashMap<u32, Vec<String>>,
    loaded_at: Option<Instant>,
    grants: HashMap<u32, Vec<Grant>>,
    grants_loaded_at: Option<Instant>,
    home: Option<PathBuf>,
}

impl Policer {
    fn new(home: Option<PathBuf>) -> Self {
        Self {
            packages: HashMap::new(),
            loaded_at: None,
            grants: HashMap::new(),
            grants_loaded_at: None,
            home,
        }
    }

    fn is_system_uid(uid: u32) -> bool {
        uid < 10_000
    }

    fn reload(&mut self) {
        let now = Instant::now();
        if let Some(t) = self.loaded_at {
            if now.duration_since(t) < Duration::from_millis(500) {
                return;
            }
        }
        self.loaded_at = Some(now);
        let data = fs::read_to_string("/data/system/packages.list");
        let Ok(data) = data else {
            return;
        };
        let mut map: HashMap<u32, Vec<String>> = HashMap::new();
        for line in data.lines() {
            let mut fields = line.split_whitespace();
            let (Some(name), Some(uid_s)) = (fields.next(), fields.next()) else {
                continue;
            };
            let Ok(app_id) = uid_s.parse::<u32>() else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            for uid in [app_id, app_id.saturating_add(100_000)] {
                let list = map.entry(uid).or_default();
                if !list.iter().any(|p| p == name) {
                    list.push(name.to_string());
                }
            }
        }
        self.packages = map;
    }

    fn packages_for(&mut self, uid: u32) -> Vec<String> {
        if !self.packages.contains_key(&uid) {
            self.reload();
        }
        self.packages.get(&uid).cloned().unwrap_or_default()
    }

    fn reload_grants(&mut self) {
        let now = Instant::now();
        if let Some(t) = self.grants_loaded_at {
            if now.duration_since(t) < Duration::from_millis(250) {
                return;
            }
        }
        self.grants_loaded_at = Some(now);
        let data = match fs::read_to_string("/data/.droidlayer-wm/fs-grants") {
            Ok(data) => data,
            Err(_) => {
                self.grants.clear();
                return;
            }
        };
        let Some(home) = self.home.clone() else {
            self.grants.clear();
            return;
        };
        let mut map: HashMap<u32, Vec<Grant>> = HashMap::new();
        for line in data.lines() {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let Some(uid) = value.get("uid").and_then(|v| v.as_u64()) else {
                continue;
            };
            let Some(path) = value.get("path").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(rel) = Path::new(path).strip_prefix(&home).ok() else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if rel.split('/').any(|part| part == ".." || part == ".") {
                continue;
            }
            let grant = Grant {
                path: rel,
                prefix: value
                    .get("prefix")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                write: value
                    .get("write")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            };
            let key = uid as u32;
            let list = map.entry(key).or_default();
            if !list
                .iter()
                .any(|g| g.path == grant.path && g.prefix == grant.prefix && g.write == grant.write)
            {
                list.push(grant);
            }
        }
        self.grants = map;
    }

    fn grant_within(grant: &Grant, rel: &str) -> bool {
        if grant.prefix {
            grant.path.is_empty()
                || rel == grant.path
                || rel.starts_with(&format!("{}/", grant.path))
        } else {
            rel == grant.path
        }
    }

    fn grant_is_ancestor(grant: &Grant, rel: &str) -> bool {
        rel.is_empty() || grant.path.starts_with(&format!("{rel}/"))
    }

    fn grant_allows(&mut self, uid: u32, rel: &str, write: bool) -> bool {
        self.reload_grants();
        let Some(grants) = self.grants.get(&uid) else {
            return false;
        };
        grants.iter().any(|grant| {
            if Self::grant_within(grant, rel) {
                !write || grant.write
            } else {
                !write && Self::grant_is_ancestor(grant, rel)
            }
        })
    }

    fn is_media_provider(&mut self, uid: u32) -> bool {
        self.packages_for(uid).iter().any(|p| {
            p == "com.android.providers.media.module" || p == "com.android.providers.media"
        })
    }

    fn allowed(&mut self, uid: u32, logical: &str, host: &str, write: bool) -> bool {
        if Self::is_system_uid(uid) || self.is_media_provider(uid) {
            return true;
        }
        if self.grant_allows(uid, host, write) {
            return true;
        }
        if logical.is_empty() {
            return !write;
        }
        if logical == "Android"
            || matches!(logical, "Android/data" | "Android/media" | "Android/obb")
        {
            return !write;
        }
        let parts: Vec<&str> = logical.split('/').collect();
        if parts.len() >= 3 && parts[0] == "Android" && matches!(parts[1], "data" | "media" | "obb")
        {
            let pkgs = self.packages_for(uid);
            if pkgs.iter().any(|p| p == parts[2]) {
                return true;
            }
        }
        false
    }

    fn child_visible(
        &mut self,
        uid: u32,
        parent_logical: &str,
        name: &str,
        child_host: &str,
    ) -> bool {
        if Self::is_system_uid(uid) || self.is_media_provider(uid) {
            return true;
        }
        if self.grant_allows(uid, child_host, false) {
            return true;
        }
        match parent_logical {
            "" => name == "Android",
            "Android" => matches!(name, "data" | "media" | "obb"),
            "Android/data" | "Android/media" | "Android/obb" => {
                let pkgs = self.packages_for(uid);
                pkgs.iter().any(|p| p == name)
            }
            other
                if other.starts_with("Android/data/")
                    || other.starts_with("Android/media/")
                    || other.starts_with("Android/obb/") =>
            {
                let parts: Vec<&str> = other.split('/').collect();
                self.packages_for(uid)
                    .iter()
                    .any(|p| parts.get(2).is_some_and(|part| part == p))
            }
            _ => false,
        }
    }
}

struct FuseServer {
    fuse_fd: RawFd,
    root_fd: RawFd,
    nodes: HashMap<u64, String>,
    paths: HashMap<String, u64>,
    next_node: u64,
    files: HashMap<u64, File>,
    dirs: HashMap<u64, DirHandle>,
    next_fh: u64,
    policer: Policer,
    xattrs: HashMap<(String, String), Vec<u8>>,
}

fn errno_of(e: &io::Error) -> i32 {
    e.raw_os_error().unwrap_or(libc::EIO)
}

fn err_from_io(e: io::Error) -> i32 {
    -errno_of(&e)
}

fn as_bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()) }
}

unsafe fn read_struct<T: Copy>(data: &[u8], off: usize) -> Option<T> {
    let end = off.checked_add(std::mem::size_of::<T>())?;
    if end > data.len() {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(data.as_ptr().add(off) as *const T) })
}

fn cstr_at(data: &[u8], off: usize) -> Option<String> {
    if off >= data.len() {
        return None;
    }
    let rest = &data[off..];
    let nul = rest.iter().position(|b| *b == 0)?;
    let s = std::str::from_utf8(&rest[..nul]).ok()?;
    Some(s.to_string())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\0')
}

fn join_rel(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

fn split_parent(rel: &str) -> (&str, &str) {
    match rel.rfind('/') {
        Some(i) => (&rel[..i], &rel[i + 1..]),
        None => ("", rel),
    }
}

/// Raw Android emulated storage is rooted at an internal directory containing
/// per-user directories such as "0". The host home is exposed as virtual user
/// 0 ("0" and everything below it), while the FUSE mount root only exposes
/// that synthetic entry. Paths below the storage root are translated through
/// the Android-to-Linux directory aliases.
fn storage_logical(rel: &str) -> Option<&str> {
    if rel.is_empty() || rel == "0" {
        Some("")
    } else {
        rel.strip_prefix("0/")
    }
}

fn host_rel(rel: &str) -> Option<String> {
    let logical = storage_logical(rel)?;
    storage::guest_to_host_rel(logical)
}

fn openat2(dirfd: RawFd, rel: &str, flags: i32, mode: u32) -> io::Result<RawFd> {
    let path = if rel.is_empty() { "." } else { rel };
    let c = CString::new(path).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let how = OpenHow {
        flags: (flags | libc::O_CLOEXEC) as u64,
        mode: mode as u64,
        resolve: RESOLVE_FLAGS,
    };
    let r = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dirfd,
            c.as_ptr(),
            &how as *const OpenHow,
            std::mem::size_of::<OpenHow>(),
        )
    };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r as RawFd)
    }
}

impl FuseServer {
    fn new(fuse_fd: RawFd, root_fd: RawFd, home: Option<PathBuf>) -> Self {
        let mut nodes = HashMap::new();
        let mut paths = HashMap::new();
        nodes.insert(FUSE_ROOT_ID, String::new());
        paths.insert(String::new(), FUSE_ROOT_ID);
        Self {
            fuse_fd,
            root_fd,
            nodes,
            paths,
            next_node: FUSE_ROOT_ID + 1,
            files: HashMap::new(),
            dirs: HashMap::new(),
            next_fh: 1,
            policer: Policer::new(home),
            xattrs: HashMap::new(),
        }
    }

    fn node_for(&mut self, rel: &str) -> u64 {
        if rel.is_empty() {
            return FUSE_ROOT_ID;
        }
        if let Some(id) = self.paths.get(rel) {
            return *id;
        }
        let id = self.next_node;
        self.next_node += 1;
        self.nodes.insert(id, rel.to_string());
        self.paths.insert(rel.to_string(), id);
        id
    }

    fn path_for(&self, nodeid: u64) -> Option<&str> {
        self.nodes.get(&nodeid).map(|s| s.as_str())
    }

    fn remove_prefix(&mut self, prefix: &str) {
        let prefix_slash = format!("{prefix}/");
        let ids: Vec<u64> = self
            .nodes
            .iter()
            .filter_map(|(id, p)| {
                if p == prefix || p.starts_with(&prefix_slash) {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        for id in ids {
            if let Some(p) = self.nodes.remove(&id) {
                self.paths.remove(&p);
            }
        }
    }

    fn rename_prefix(&mut self, old: &str, new: &str) {
        if old.is_empty() {
            return;
        }
        let old_slash = format!("{old}/");
        let mut moved: Vec<(u64, String)> = self
            .nodes
            .iter()
            .filter_map(|(id, p)| {
                if p == old {
                    Some((*id, new.to_string()))
                } else if let Some(suffix) = p.strip_prefix(&old_slash) {
                    Some((*id, format!("{new}/{suffix}")))
                } else {
                    None
                }
            })
            .collect();
        if moved.is_empty() {
            return;
        }
        self.remove_prefix(new);
        moved.sort_by_key(|(_, p)| p.len());
        for (id, newp) in moved {
            if let Some(oldp) = self.nodes.get(&id).cloned() {
                self.paths.remove(&oldp);
            }
            self.paths.insert(newp.clone(), id);
            self.nodes.insert(id, newp);
        }
    }

    fn allowed_fuse(&mut self, uid: u32, rel: &str, write: bool) -> bool {
        let Some(logical) = storage_logical(rel) else {
            return false;
        };
        let Some(host) = storage::guest_to_host_rel(logical) else {
            return false;
        };
        self.policer.allowed(uid, logical, &host, write)
    }

    fn child_visible_fuse(&mut self, uid: u32, parent_rel: &str, name: &str) -> bool {
        let Some(parent_logical) = storage_logical(parent_rel) else {
            return false;
        };
        let child_rel = join_rel(parent_rel, name);
        let Some(child_logical) = storage_logical(&child_rel) else {
            return false;
        };
        let Some(host) = storage::guest_to_host_rel(child_logical) else {
            return false;
        };
        self.policer.child_visible(uid, parent_logical, name, &host)
    }

    fn host_path(&self, rel: &str) -> io::Result<String> {
        host_rel(rel).ok_or_else(|| io::Error::from_raw_os_error(libc::ENOENT))
    }

    fn open_parent(&self, rel: &str) -> io::Result<(File, String)> {
        let host = host_rel(rel).ok_or_else(|| io::Error::from_raw_os_error(libc::ENOENT))?;
        let (parent, name) = split_parent(&host);
        if !valid_name(name) {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }
        let fd = openat2(self.root_fd, parent, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        Ok((unsafe { File::from_raw_fd(fd) }, name.to_string()))
    }

    fn stat_rel(&self, rel: &str) -> Result<libc::stat, i32> {
        let rel = host_rel(rel).ok_or(-libc::ENOENT)?;
        let fd = openat2(self.root_fd, &rel, libc::O_PATH | libc::O_NOFOLLOW, 0)
            .map_err(|e| err_from_io(e))?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::fstat(fd, &mut st) };
        let err = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        if rc != 0 {
            return Err(err_from_io(err));
        }
        let ftype = (st.st_mode as u32) & S_IFMT;
        if ftype == S_IFLNK {
            return Err(-libc::ENOENT);
        }
        if ftype != S_IFDIR && ftype != S_IFREG {
            return Err(-libc::ENOENT);
        }
        Ok(st)
    }

    fn attr_for(&self, nodeid: u64, st: &libc::stat) -> FuseAttr {
        let ftype = (st.st_mode as u32) & S_IFMT;
        let mode = if ftype == S_IFDIR {
            S_IFDIR | 0o777
        } else {
            S_IFREG | 0o666
        };
        FuseAttr {
            ino: nodeid,
            size: st.st_size.max(0) as u64,
            blocks: st.st_blocks.max(0) as u64,
            atime: st.st_atime.max(0) as u64,
            mtime: st.st_mtime.max(0) as u64,
            ctime: st.st_ctime.max(0) as u64,
            atimensec: st.st_atime_nsec.max(0) as u32,
            mtimensec: st.st_mtime_nsec.max(0) as u32,
            ctimensec: st.st_ctime_nsec.max(0) as u32,
            mode,
            nlink: if st.st_nlink > 0 {
                st.st_nlink as u32
            } else {
                1
            },
            uid: 0,
            gid: 0,
            rdev: 0,
            blksize: 4096,
            flags: 0,
        }
    }

    fn entry_out(&mut self, nodeid: u64, st: &libc::stat) -> FuseEntryOut {
        FuseEntryOut {
            nodeid,
            generation: 1,
            entry_valid: 0,
            attr_valid: 0,
            entry_valid_nsec: 0,
            attr_valid_nsec: 0,
            attr: self.attr_for(nodeid, st),
        }
    }

    fn reply_raw(&self, unique: u64, error: i32, body: &[u8]) {
        let out = FuseOutHeader {
            len: if error == 0 {
                (16 + body.len()) as u32
            } else {
                16
            },
            error,
            unique,
        };
        let mut buf = Vec::with_capacity(out.len as usize);
        buf.extend_from_slice(as_bytes(&out));
        if error == 0 {
            buf.extend_from_slice(body);
        }
        let n =
            unsafe { libc::write(self.fuse_fd, buf.as_ptr() as *const libc::c_void, buf.len()) };
        let _ = n;
    }

    fn reply_struct<T>(&self, unique: u64, value: &T) {
        self.reply_raw(unique, 0, as_bytes(value));
    }

    fn reply_error(&self, unique: u64, err: i32) {
        let err = if err > 0 { -err } else { err };
        self.reply_raw(unique, err, &[]);
    }

    fn handle_request(&mut self, buf: &[u8]) {
        let Some(hdr) = (unsafe { read_struct::<FuseInHeader>(buf, 0) }) else {
            return;
        };
        let end = (hdr.len as usize).min(buf.len());
        if end < std::mem::size_of::<FuseInHeader>() {
            return;
        }
        let body = &buf[std::mem::size_of::<FuseInHeader>()..end];
        match hdr.opcode {
            FUSE_INIT => self.op_init(&hdr, body),
            FUSE_LOOKUP => self.op_lookup(&hdr, body),
            FUSE_GETATTR => self.op_getattr(&hdr, body),
            FUSE_SETATTR => self.op_setattr(&hdr, body),
            FUSE_READLINK => self.reply_error(hdr.unique, libc::ENOENT),
            FUSE_SYMLINK => self.reply_error(hdr.unique, libc::EPERM),
            FUSE_MKNOD => self.op_mknod(&hdr, body),
            FUSE_MKDIR => self.op_mkdir(&hdr, body),
            FUSE_UNLINK => self.op_unlink(&hdr, body, false),
            FUSE_RMDIR => self.op_unlink(&hdr, body, true),
            FUSE_RENAME => self.op_rename(&hdr, body, false),
            FUSE_RENAME2 => self.op_rename(&hdr, body, true),
            FUSE_LINK => self.op_link(&hdr, body),
            FUSE_OPEN => self.op_open(&hdr, body),
            FUSE_READ => self.op_read(&hdr, body),
            FUSE_WRITE => self.op_write(&hdr, body),
            FUSE_STATFS => self.op_statfs(&hdr),
            FUSE_RELEASE => self.op_release(&hdr, body, false),
            FUSE_RELEASEDIR => self.op_release(&hdr, body, true),
            FUSE_FSYNC | FUSE_FSYNCDIR => self.op_fsync(&hdr, body),
            FUSE_FLUSH => self.reply_raw(hdr.unique, 0, &[]),
            FUSE_SETXATTR => self.op_setxattr(&hdr, body),
            FUSE_GETXATTR => self.op_getxattr(&hdr, body),
            FUSE_LISTXATTR => self.op_listxattr(&hdr, body),
            FUSE_REMOVEXATTR => self.op_removexattr(&hdr, body),
            FUSE_OPENDIR => self.op_opendir(&hdr, body),
            FUSE_READDIR => self.op_readdir(&hdr, body),
            FUSE_ACCESS => self.reply_raw(hdr.unique, 0, &[]),
            FUSE_CREATE => self.op_create(&hdr, body),
            FUSE_INTERRUPT => self.reply_error(hdr.unique, libc::EAGAIN),
            FUSE_DESTROY => self.reply_raw(hdr.unique, 0, &[]),
            FUSE_FORGET | FUSE_BATCH_FORGET => {}
            FUSE_FALLOCATE => self.op_fallocate(&hdr, body),
            FUSE_LSEEK => self.op_lseek(&hdr, body),
            _ => self.reply_error(hdr.unique, libc::ENOSYS),
        }
    }

    fn op_init(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(init) = (unsafe { read_struct::<FuseInitIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if init.major != 7 {
            self.reply_error(hdr.unique, libc::EPROTO);
            return;
        }
        let minor = init.minor.min(47);
        let out = FuseInitOut {
            major: 7,
            minor,
            max_readahead: init.max_readahead.min(MAX_WRITE),
            flags: FUSE_ASYNC_READ | FUSE_BIG_WRITES | FUSE_PARALLEL_DIROPS | FUSE_POSIX_ACL,
            max_background: 16,
            congestion_threshold: 12,
            max_write: MAX_WRITE,
            time_gran: 1,
            max_pages: (MAX_WRITE / 4096) as u16,
            map_alignment: 0,
            flags2: 0,
            max_stack_depth: 0,
            request_timeout: 0,
            unused: [0; 11],
        };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_lookup(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(name) = cstr_at(body, 0) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&name) {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        }
        let Some(parent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if parent.is_empty() && name != "0" {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        }
        let rel = join_rel(&parent, &name);
        if !self.allowed_fuse(hdr.uid, &rel, false) {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        }
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        let nodeid = self.node_for(&rel);
        let entry = self.entry_out(nodeid, &st);
        self.reply_struct(hdr.unique, &entry);
    }

    fn op_getattr(&mut self, hdr: &FuseInHeader, _body: &[u8]) {
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, false) {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        }
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        let out = FuseAttrOut {
            attr_valid: 0,
            attr_valid_nsec: 0,
            dummy: 0,
            attr: self.attr_for(hdr.nodeid, &st),
        };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_setattr(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(sa) = (unsafe { read_struct::<FuseSetattrIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        if sa.valid & FATTR_SIZE != 0 && (st.st_mode as u32) & S_IFMT == S_IFREG {
            let host = match self.host_path(&rel) {
                Ok(p) => p.to_string(),
                Err(e) => {
                    self.reply_error(hdr.unique, err_from_io(e));
                    return;
                }
            };
            let res = if let Some(f) = self.files.get(&sa.fh) {
                f.set_len(sa.size)
            } else {
                openat2(self.root_fd, &host, libc::O_WRONLY | libc::O_NOFOLLOW, 0).and_then(|fd| {
                    let rc = unsafe { libc::ftruncate(fd, sa.size as libc::off_t) };
                    let err = io::Error::last_os_error();
                    unsafe { libc::close(fd) };
                    if rc == 0 { Ok(()) } else { Err(err) }
                })
            };
            if let Err(e) = res {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        }
        if sa.valid & (FATTR_ATIME | FATTR_MTIME | FATTR_ATIME_NOW | FATTR_MTIME_NOW) != 0 {
            if let Ok((parent, name)) = self.open_parent(&rel) {
                let mut times = [
                    libc::timespec {
                        tv_sec: 0,
                        tv_nsec: libc::UTIME_OMIT,
                    },
                    libc::timespec {
                        tv_sec: 0,
                        tv_nsec: libc::UTIME_OMIT,
                    },
                ];
                if sa.valid & FATTR_ATIME_NOW != 0 {
                    times[0].tv_nsec = libc::UTIME_NOW;
                } else if sa.valid & FATTR_ATIME != 0 {
                    times[0].tv_sec = sa.atime as libc::time_t;
                    times[0].tv_nsec = sa.atimensec as libc::c_long;
                }
                if sa.valid & FATTR_MTIME_NOW != 0 {
                    times[1].tv_nsec = libc::UTIME_NOW;
                } else if sa.valid & FATTR_MTIME != 0 {
                    times[1].tv_sec = sa.mtime as libc::time_t;
                    times[1].tv_nsec = sa.mtimensec as libc::c_long;
                }
                let cname = CString::new(name).unwrap();
                let _ = unsafe {
                    libc::utimensat(
                        parent.as_raw_fd(),
                        cname.as_ptr(),
                        times.as_ptr(),
                        libc::AT_SYMLINK_NOFOLLOW,
                    )
                };
            }
        }
        let _ = FATTR_MODE;
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        let out = FuseAttrOut {
            attr_valid: 0,
            attr_valid_nsec: 0,
            dummy: 0,
            attr: self.attr_for(hdr.nodeid, &st),
        };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_mknod(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(mk) = (unsafe { read_struct::<FuseMknodIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(name) = cstr_at(body, std::mem::size_of::<FuseMknodIn>()) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&name) {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let ftype = mk.mode & S_IFMT;
        if ftype != 0 && ftype != S_IFREG {
            self.reply_error(hdr.unique, libc::EPERM);
            return;
        }
        let Some(parent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let rel = join_rel(&parent, &name);
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let (pfd, n) = match self.open_parent(&rel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let cname = CString::new(n).unwrap();
        let mode = (mk.mode & 0o777).max(0o600);
        let rc = unsafe {
            libc::mknodat(
                pfd.as_raw_fd(),
                cname.as_ptr(),
                libc::S_IFREG | (mode as libc::mode_t),
                0,
            )
        };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        self.reply_entry_for(hdr, &rel);
    }

    fn op_mkdir(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(md) = (unsafe { read_struct::<FuseMkdirIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(name) = cstr_at(body, std::mem::size_of::<FuseMkdirIn>()) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&name) {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(parent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let rel = join_rel(&parent, &name);
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let (pfd, n) = match self.open_parent(&rel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let cname = CString::new(n).unwrap();
        let mode = ((md.mode & 0o777) | 0o700) as libc::mode_t;
        let rc = unsafe { libc::mkdirat(pfd.as_raw_fd(), cname.as_ptr(), mode) };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        self.reply_entry_for(hdr, &rel);
    }

    fn reply_entry_for(&mut self, hdr: &FuseInHeader, rel: &str) {
        let st = match self.stat_rel(rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        let nodeid = self.node_for(rel);
        let entry = self.entry_out(nodeid, &st);
        self.reply_struct(hdr.unique, &entry);
    }

    fn op_unlink(&mut self, hdr: &FuseInHeader, body: &[u8], dir: bool) {
        let Some(name) = cstr_at(body, 0) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&name) {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(parent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let rel = join_rel(&parent, &name);
        if rel == "0" || !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let (pfd, n) = match self.open_parent(&rel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let cname = CString::new(n).unwrap();
        let flags = if dir { libc::AT_REMOVEDIR } else { 0 };
        let rc = unsafe { libc::unlinkat(pfd.as_raw_fd(), cname.as_ptr(), flags) };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        self.remove_prefix(&rel);
        self.reply_raw(hdr.unique, 0, &[]);
    }

    fn op_rename(&mut self, hdr: &FuseInHeader, body: &[u8], rename2: bool) {
        let newdir_off;
        let flags;
        let names_off;
        if rename2 {
            let Some(r) = (unsafe { read_struct::<FuseRename2In>(body, 0) }) else {
                self.reply_error(hdr.unique, libc::EINVAL);
                return;
            };
            flags = r.flags;
            newdir_off = r.newdir;
            names_off = std::mem::size_of::<FuseRename2In>();
        } else {
            let Some(r) = (unsafe { read_struct::<FuseRenameIn>(body, 0) }) else {
                self.reply_error(hdr.unique, libc::EINVAL);
                return;
            };
            flags = 0;
            newdir_off = r.newdir;
            names_off = std::mem::size_of::<FuseRenameIn>();
        }
        let Some(oldname) = cstr_at(body, names_off) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let next = names_off + oldname.len() + 1;
        let Some(newname) = cstr_at(body, next) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&oldname) || !valid_name(&newname) {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(oldparent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let Some(newparent) = self.path_for(newdir_off).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let oldrel = join_rel(&oldparent, &oldname);
        let newrel = join_rel(&newparent, &newname);
        if oldrel.is_empty() || newrel.is_empty() || oldrel == "0" || newrel == "0" {
            self.reply_error(hdr.unique, libc::EBUSY);
            return;
        }
        if !self.allowed_fuse(hdr.uid, &oldrel, true) || !self.allowed_fuse(hdr.uid, &newrel, true)
        {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let (oldpfd, oldn) = match self.open_parent(&oldrel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let (newpfd, newn) = match self.open_parent(&newrel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let cold = CString::new(oldn).unwrap();
        let cnew = CString::new(newn).unwrap();
        let rc: libc::c_long = if flags != 0 {
            unsafe {
                libc::syscall(
                    libc::SYS_renameat2,
                    oldpfd.as_raw_fd(),
                    cold.as_ptr(),
                    newpfd.as_raw_fd(),
                    cnew.as_ptr(),
                    flags as libc::c_uint,
                )
            }
        } else {
            (unsafe {
                libc::renameat(
                    oldpfd.as_raw_fd(),
                    cold.as_ptr(),
                    newpfd.as_raw_fd(),
                    cnew.as_ptr(),
                )
            }) as libc::c_long
        };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        self.rename_prefix(&oldrel, &newrel);
        self.reply_raw(hdr.unique, 0, &[]);
    }

    fn op_link(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(link) = (unsafe { read_struct::<FuseLinkIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(name) = cstr_at(body, std::mem::size_of::<FuseLinkIn>()) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&name) {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(oldrel) = self.path_for(link.oldnodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let Some(newparent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let newrel = join_rel(&newparent, &name);
        if !self.allowed_fuse(hdr.uid, &oldrel, false) || !self.allowed_fuse(hdr.uid, &newrel, true)
        {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let (oldpfd, oldn) = match self.open_parent(&oldrel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let (newpfd, newn) = match self.open_parent(&newrel) {
            Ok(x) => x,
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let cold = CString::new(oldn).unwrap();
        let cnew = CString::new(newn).unwrap();
        let rc = unsafe {
            libc::linkat(
                oldpfd.as_raw_fd(),
                cold.as_ptr(),
                newpfd.as_raw_fd(),
                cnew.as_ptr(),
                0,
            )
        };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        self.reply_entry_for(hdr, &newrel);
    }

    fn canonical_xattr_rel(&self, rel: &str) -> Option<String> {
        let host = host_rel(rel)?;
        if host.is_empty() {
            Some(String::new())
        } else {
            Some(format!("0/{host}"))
        }
    }

    fn op_setxattr(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(size) = body
            .get(0..4)
            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as usize)
        else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let name_off = 8usize;
        let Some(name) = cstr_at(body, name_off) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if name.is_empty() || name.contains('\0') {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let value_off = name_off + name.len() + 1;
        if value_off + size > body.len() {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let Some(canon) = self.canonical_xattr_rel(&rel) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        // Keep Android metadata xattrs (POSIX ACLs from vold's PrepareDir,
        // MediaProvider's database next-row-id/user xattrs) in memory only.
        // They are not persisted to the host home filesystem.
        self.xattrs
            .insert((canon, name), body[value_off..value_off + size].to_vec());
        self.reply_raw(hdr.unique, 0, &[]);
    }

    fn op_getxattr(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(size) = body
            .get(0..4)
            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as usize)
        else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(name) = cstr_at(body, 8) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let Some(canon) = self.canonical_xattr_rel(&rel) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let Some(value) = self.xattrs.get(&(canon, name.clone())) else {
            self.reply_error(hdr.unique, libc::ENODATA);
            return;
        };
        if size == 0 {
            let out = FuseGetxattrOut {
                size: value.len() as u32,
                padding: 0,
            };
            self.reply_struct(hdr.unique, &out);
        } else if size < value.len() {
            self.reply_error(hdr.unique, libc::ERANGE);
        } else {
            self.reply_raw(hdr.unique, 0, value);
        }
    }

    fn op_listxattr(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(size) = body
            .get(0..4)
            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as usize)
        else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let Some(canon) = self.canonical_xattr_rel(&rel) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let mut names: Vec<String> = self
            .xattrs
            .keys()
            .filter(|(r, _)| r == &canon)
            .map(|(_, n)| n.clone())
            .collect();
        names.sort();
        let mut out = Vec::new();
        for n in names {
            out.extend_from_slice(n.as_bytes());
            out.push(0);
        }
        if size == 0 {
            let reply = FuseGetxattrOut {
                size: out.len() as u32,
                padding: 0,
            };
            self.reply_struct(hdr.unique, &reply);
        } else if size < out.len() {
            self.reply_error(hdr.unique, libc::ERANGE);
        } else {
            self.reply_raw(hdr.unique, 0, &out);
        }
    }

    fn op_removexattr(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(name) = cstr_at(body, 0) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let Some(canon) = self.canonical_xattr_rel(&rel) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if self.xattrs.remove(&(canon, name)).is_some() {
            self.reply_raw(hdr.unique, 0, &[]);
        } else {
            self.reply_error(hdr.unique, libc::ENODATA);
        }
    }

    fn op_open(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let flags = body
            .get(0..4)
            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as i32)
            .unwrap_or(libc::O_RDONLY);
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let write = (flags & libc::O_ACCMODE) != libc::O_RDONLY
            || (flags & (libc::O_TRUNC | libc::O_APPEND)) != 0;
        if !self.allowed_fuse(hdr.uid, &rel, write) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        if (st.st_mode as u32) & S_IFMT == S_IFDIR {
            self.reply_error(hdr.unique, libc::EISDIR);
            return;
        }
        let clean_flags = flags
            & (libc::O_ACCMODE
                | libc::O_APPEND
                | libc::O_TRUNC
                | libc::O_NONBLOCK
                | libc::O_SYNC
                | libc::O_DSYNC
                | libc::O_DIRECT
                | libc::O_NOATIME);
        let host = match self.host_path(&rel) {
            Ok(p) => p.to_string(),
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let fd = match openat2(self.root_fd, &host, clean_flags | libc::O_NOFOLLOW, 0) {
            Ok(fd) => fd,
            Err(e) => {
                self.reply_error(hdr.unique, -errno_of(&e));
                return;
            }
        };
        let fh = self.next_fh;
        self.next_fh += 1;
        self.files.insert(fh, unsafe { File::from_raw_fd(fd) });
        let out = FuseOpenOut {
            fh,
            open_flags: 0,
            backing_id: 0,
        };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_create(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(ci) = (unsafe { read_struct::<FuseCreateIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(name) = cstr_at(body, std::mem::size_of::<FuseCreateIn>()) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        if !valid_name(&name) {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(parent) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        let rel = join_rel(&parent, &name);
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let clean_flags = (ci.flags as i32)
            & (libc::O_ACCMODE
                | libc::O_APPEND
                | libc::O_TRUNC
                | libc::O_NONBLOCK
                | libc::O_SYNC
                | libc::O_DSYNC
                | libc::O_DIRECT);
        let mode = (ci.mode & 0o777).max(0o600);
        let host = match self.host_path(&rel) {
            Ok(p) => p.to_string(),
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let fd = match openat2(
            self.root_fd,
            &host,
            clean_flags | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW,
            mode,
        ) {
            Ok(fd) => fd,
            Err(e) => {
                self.reply_error(hdr.unique, -errno_of(&e));
                return;
            }
        };
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                unsafe { libc::close(fd) };
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        let nodeid = self.node_for(&rel);
        let entry = self.entry_out(nodeid, &st);
        let fh = self.next_fh;
        self.next_fh += 1;
        self.files.insert(fh, unsafe { File::from_raw_fd(fd) });
        let open = FuseOpenOut {
            fh,
            open_flags: 0,
            backing_id: 0,
        };
        let mut buf = Vec::with_capacity(std::mem::size_of::<FuseEntryOut>() + 16);
        buf.extend_from_slice(as_bytes(&entry));
        buf.extend_from_slice(as_bytes(&open));
        self.reply_raw(hdr.unique, 0, &buf);
    }

    fn op_read(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(ri) = (unsafe { read_struct::<FuseReadIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(f) = self.files.get(&ri.fh) else {
            self.reply_error(hdr.unique, libc::EBADF);
            return;
        };
        let size = (ri.size as usize).min(MAX_WRITE as usize);
        let mut data = vec![0u8; size];
        let n = unsafe {
            libc::pread(
                f.as_raw_fd(),
                data.as_mut_ptr() as *mut libc::c_void,
                size,
                ri.offset as libc::off_t,
            )
        };
        if n < 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        data.truncate(n as usize);
        self.reply_raw(hdr.unique, 0, &data);
    }

    fn op_write(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(wi) = (unsafe { read_struct::<FuseWriteIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let data_off = std::mem::size_of::<FuseWriteIn>();
        let size = wi.size as usize;
        if size > MAX_WRITE as usize || data_off + size > body.len() {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        }
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let Some(f) = self.files.get(&wi.fh) else {
            self.reply_error(hdr.unique, libc::EBADF);
            return;
        };
        let data = &body[data_off..data_off + size];
        let n = unsafe {
            libc::pwrite(
                f.as_raw_fd(),
                data.as_ptr() as *const libc::c_void,
                size,
                wi.offset as libc::off_t,
            )
        };
        if n < 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        let out = FuseWriteOut {
            size: n as u32,
            padding: 0,
        };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_release(&mut self, hdr: &FuseInHeader, body: &[u8], dir: bool) {
        let fhandle = unsafe { read_struct::<FuseReleaseIn>(body, 0) }
            .map(|r| r.fh)
            .unwrap_or(0);
        if dir {
            self.dirs.remove(&fhandle);
        } else {
            self.files.remove(&fhandle);
        }
        self.reply_raw(hdr.unique, 0, &[]);
    }

    fn op_fsync(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        if let Some(fi) = unsafe { read_struct::<FuseFsyncIn>(body, 0) } {
            if let Some(f) = self.files.get(&fi.fh) {
                let _ = f.sync_all();
            }
        }
        self.reply_raw(hdr.unique, 0, &[]);
    }

    fn op_opendir(&mut self, hdr: &FuseInHeader, _body: &[u8]) {
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, false) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let st = match self.stat_rel(&rel) {
            Ok(st) => st,
            Err(e) => {
                self.reply_error(hdr.unique, e);
                return;
            }
        };
        if (st.st_mode as u32) & S_IFMT != S_IFDIR {
            self.reply_error(hdr.unique, libc::ENOTDIR);
            return;
        }
        if rel.is_empty() {
            self.finish_opendir(hdr, &rel, Vec::new());
            return;
        }
        let host = match self.host_path(&rel) {
            Ok(p) => p.to_string(),
            Err(e) => {
                self.reply_error(hdr.unique, err_from_io(e));
                return;
            }
        };
        let fd = match openat2(self.root_fd, &host, libc::O_RDONLY | libc::O_DIRECTORY, 0) {
            Ok(fd) => fd,
            Err(e) => {
                self.reply_error(hdr.unique, -errno_of(&e));
                return;
            }
        };
        let mut names: Vec<(String, u32)> = Vec::new();
        let raw = unsafe { libc::dup(fd) };
        if raw >= 0 {
            let d = unsafe { libc::fdopendir(raw) };
            if !d.is_null() {
                loop {
                    let ent = unsafe { libc::readdir(d) };
                    if ent.is_null() {
                        break;
                    }
                    let (name, typ) = unsafe {
                        let name = CStr::from_ptr((*ent).d_name.as_ptr())
                            .to_string_lossy()
                            .into_owned();
                        (name, (*ent).d_type as u32)
                    };
                    if name != "." && name != ".." {
                        names.push((name, typ));
                    }
                }
                unsafe { libc::closedir(d) };
            } else {
                unsafe { libc::close(raw) };
            }
        }
        unsafe { libc::close(fd) };
        if rel == "0" {
            let mut transformed: Vec<(String, u32)> = names
                .into_iter()
                .filter(|(name, _)| !storage::hidden_host_root_name(name))
                .collect();
            for alias in storage::ALIASES {
                transformed.push((alias.guest.to_string(), libc::DT_DIR as u32));
            }
            names = transformed;
        }
        self.finish_opendir(hdr, &rel, names);
    }

    fn finish_opendir(
        &mut self,
        hdr: &FuseInHeader,
        rel: &str,
        mut raw_entries: Vec<(String, u32)>,
    ) {
        let mut entries: Vec<DirEntry> = Vec::new();
        let self_ino = self.node_for(rel);
        entries.push(DirEntry {
            name: ".".to_string(),
            ino: self_ino,
            typ: libc::DT_DIR as u32,
        });
        let parent_rel = split_parent(rel).0;
        let parent_ino = self.node_for(parent_rel);
        entries.push(DirEntry {
            name: "..".to_string(),
            ino: parent_ino,
            typ: libc::DT_DIR as u32,
        });
        if rel.is_empty() {
            let ino = self.node_for("0");
            entries.push(DirEntry {
                name: "0".to_string(),
                ino,
                typ: libc::DT_DIR as u32,
            });
        }
        raw_entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, reported_typ) in raw_entries {
            if rel.is_empty() || !valid_name(&name) {
                continue;
            }
            if !self.child_visible_fuse(hdr.uid, rel, &name) {
                continue;
            }
            let child = join_rel(rel, &name);
            let Ok(st) = self.stat_rel(&child) else {
                continue;
            };
            let ftype = (st.st_mode as u32) & S_IFMT;
            let typ = if ftype == S_IFDIR {
                libc::DT_DIR as u32
            } else if ftype == S_IFREG {
                libc::DT_REG as u32
            } else {
                let _ = reported_typ;
                continue;
            };
            let ino = self.node_for(&child);
            entries.push(DirEntry { name, ino, typ });
        }
        let fh = self.next_fh;
        self.next_fh += 1;
        self.dirs.insert(fh, DirHandle { entries });
        let out = FuseOpenOut {
            fh,
            open_flags: 0,
            backing_id: 0,
        };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_readdir(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(ri) = (unsafe { read_struct::<FuseReadIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(dir) = self.dirs.get(&ri.fh) else {
            self.reply_error(hdr.unique, libc::EBADF);
            return;
        };
        let max_size = (ri.size as usize).min(MAX_WRITE as usize);
        let start = ri.offset as usize;
        let mut out = Vec::with_capacity(max_size);
        for idx in start..dir.entries.len() {
            let e = &dir.entries[idx];
            let name_bytes = e.name.as_bytes();
            let ent_len = (std::mem::size_of::<FuseDirentHeader>() + name_bytes.len() + 7) & !7;
            if out.len() + ent_len > max_size {
                if out.is_empty() {
                    self.reply_error(hdr.unique, libc::EINVAL);
                    return;
                }
                break;
            }
            let dh = FuseDirentHeader {
                ino: e.ino,
                off: (idx + 1) as u64,
                namelen: name_bytes.len() as u32,
                typ: e.typ,
            };
            let base = out.len();
            out.extend_from_slice(as_bytes(&dh));
            out.extend_from_slice(name_bytes);
            out.resize(base + ent_len, 0);
        }
        self.reply_raw(hdr.unique, 0, &out);
    }

    fn op_statfs(&mut self, hdr: &FuseInHeader) {
        let mut sv: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::fstatvfs(self.root_fd, &mut sv) };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        let st = FuseKstatfs {
            blocks: sv.f_blocks,
            bfree: sv.f_bfree,
            bavail: sv.f_bavail,
            files: sv.f_files,
            ffree: sv.f_ffree,
            bsize: sv.f_bsize as u32,
            namelen: sv.f_namemax as u32,
            frsize: sv.f_frsize as u32,
            padding: 0,
            spare: [0; 6],
        };
        let out = FuseStatfsOut { st };
        self.reply_struct(hdr.unique, &out);
    }

    fn op_fallocate(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(fi) = (unsafe { read_struct::<FuseFallocateIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(rel) = self.path_for(hdr.nodeid).map(str::to_string) else {
            self.reply_error(hdr.unique, libc::ENOENT);
            return;
        };
        if !self.allowed_fuse(hdr.uid, &rel, true) {
            self.reply_error(hdr.unique, libc::EACCES);
            return;
        }
        let Some(f) = self.files.get(&fi.fh) else {
            self.reply_error(hdr.unique, libc::EBADF);
            return;
        };
        let rc = unsafe {
            libc::fallocate(
                f.as_raw_fd(),
                fi.mode as libc::c_int,
                fi.offset as libc::off_t,
                fi.length as libc::off_t,
            )
        };
        if rc != 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        self.reply_raw(hdr.unique, 0, &[]);
    }

    fn op_lseek(&mut self, hdr: &FuseInHeader, body: &[u8]) {
        let Some(li) = (unsafe { read_struct::<FuseLseekIn>(body, 0) }) else {
            self.reply_error(hdr.unique, libc::EINVAL);
            return;
        };
        let Some(f) = self.files.get(&li.fh) else {
            self.reply_error(hdr.unique, libc::EBADF);
            return;
        };
        let r = unsafe {
            libc::lseek(
                f.as_raw_fd(),
                li.offset as libc::off_t,
                li.whence as libc::c_int,
            )
        };
        if r < 0 {
            self.reply_error(hdr.unique, -errno_of(&io::Error::last_os_error()));
            return;
        }
        let out = FuseLseekOut { offset: r as u64 };
        self.reply_struct(hdr.unique, &out);
    }

    fn run(&mut self) {
        let mut buf = vec![0u8; READ_BUF_SIZE];
        loop {
            let n = unsafe {
                libc::read(
                    self.fuse_fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                break;
            }
            if n == 0 {
                break;
            }
            self.handle_request(&buf[..n as usize]);
        }
    }
}

fn ensure_dir_chain(root_fd: RawFd, rel: &str) -> io::Result<()> {
    if rel.is_empty() {
        return Ok(());
    }
    let mut current = unsafe { libc::dup(root_fd) };
    if current < 0 {
        return Err(io::Error::last_os_error());
    }
    for part in rel.split('/') {
        if !valid_name(part) {
            unsafe { libc::close(current) };
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }
        let c = CString::new(part).unwrap();
        let rc = unsafe { libc::mkdirat(current, c.as_ptr(), 0o755) };
        if rc != 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EEXIST) {
                unsafe { libc::close(current) };
                return Err(e);
            }
        }
        match openat2(
            current,
            part,
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
            0,
        ) {
            Ok(next) => {
                unsafe { libc::close(current) };
                current = next;
            }
            Err(e) => {
                unsafe { libc::close(current) };
                return Err(e);
            }
        }
    }
    unsafe { libc::close(current) };
    Ok(())
}

fn merge_legacy_dir(src: &Path, dst: &Path) {
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = src.join(&name);
        let d = dst.join(&name);
        let Ok(smd) = fs::symlink_metadata(&s) else {
            continue;
        };
        let ftype = smd.file_type();
        if !ftype.is_dir() && !ftype.is_file() {
            continue;
        }
        match fs::symlink_metadata(&d) {
            Ok(dmd) if dmd.is_dir() && ftype.is_dir() => merge_legacy_dir(&s, &d),
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let _ = fs::rename(&s, &d);
            }
            Err(_) => {}
        }
    }
    let _ = fs::remove_dir(src);
}

fn migrate_legacy_storage(home: &Path) {
    for alias in storage::ALIASES {
        if alias.guest == alias.host {
            continue;
        }
        let src = home.join(alias.guest);
        let dst = home.join(alias.host);
        let Ok(smd) = fs::symlink_metadata(&src) else {
            continue;
        };
        if !smd.is_dir() {
            continue;
        }
        match fs::symlink_metadata(&dst) {
            Ok(dmd) if dmd.is_dir() => merge_legacy_dir(&src, &dst),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let _ = fs::rename(&src, &dst);
            }
            Err(_) => {}
        }
    }
}

fn ensure_storage_layout(root_fd: RawFd, home: Option<&Path>) {
    for alias in storage::ALIASES {
        let _ = ensure_dir_chain(root_fd, alias.host);
    }
    for sub in [
        ".local/share/droidlayer/Android/data",
        ".local/share/droidlayer/Android/media",
        ".local/share/droidlayer/Android/obb",
    ] {
        let _ = ensure_dir_chain(root_fd, sub);
    }
    if let Some(home) = home {
        migrate_legacy_storage(home);
    }
}

static MOUNTED: AtomicBool = AtomicBool::new(false);

/// Mount the host home directory at the given mountpoint and start the FUSE
/// server thread. Must be called inside the guest mount namespace after pivot.
pub fn mount_host_home(host_home: &Path, mountpoint: &str) -> Result<(), String> {
    if MOUNTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let chome = CString::new(host_home.as_os_str().as_bytes())
        .map_err(|_| "host home path contains NUL".to_string())?;
    let root_fd = unsafe {
        libc::open(
            chome.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if root_fd < 0 {
        MOUNTED.store(false, Ordering::SeqCst);
        return Err(format!(
            "open host home {}: {}",
            host_home.display(),
            io::Error::last_os_error()
        ));
    }
    ensure_storage_layout(root_fd, Some(host_home));
    let cfuse = CString::new("/dev/fuse").unwrap();
    let fuse_fd = unsafe { libc::open(cfuse.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fuse_fd < 0 {
        let e = io::Error::last_os_error();
        unsafe { libc::close(root_fd) };
        MOUNTED.store(false, Ordering::SeqCst);
        return Err(format!("open /dev/fuse: {e}"));
    }
    let cmnt = CString::new(mountpoint).map_err(|_| "mountpoint contains NUL".to_string())?;
    let opts = format!(
        "fd={fuse_fd},rootmode=40777,user_id=0,group_id=0,max_read={MAX_WRITE},allow_other"
    );
    let copts = CString::new(opts).unwrap();
    let csrc = CString::new("droidlayer-home").unwrap();
    let cfstype = CString::new("fuse").unwrap();
    let rc = unsafe {
        libc::mount(
            csrc.as_ptr(),
            cmnt.as_ptr(),
            cfstype.as_ptr(),
            libc::MS_NOSUID | libc::MS_NODEV,
            copts.as_ptr() as *const libc::c_void,
        )
    };
    if rc != 0 {
        let e = io::Error::last_os_error();
        unsafe {
            libc::close(fuse_fd);
            libc::close(root_fd);
        }
        MOUNTED.store(false, Ordering::SeqCst);
        return Err(format!("mount fuse at {mountpoint}: {e}"));
    }
    let mut server = FuseServer::new(fuse_fd, root_fd, Some(host_home.to_path_buf()));
    std::thread::Builder::new()
        .name("droidlayer-fuse".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            server.run();
            unsafe {
                libc::close(server.fuse_fd);
                libc::close(server.root_fd);
            }
        })
        .map_err(|e| format!("spawn fuse server: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_aliases_map_android_dirs_to_linux_home() {
        use crate::storage::{guest_to_host_rel, hidden_host_root_name, host_to_guest_rel};
        assert_eq!(
            guest_to_host_rel("Download/file.zip").as_deref(),
            Some("Downloads/file.zip")
        );
        assert_eq!(
            guest_to_host_rel("DCIM/a.jpg").as_deref(),
            Some("Pictures/DCIM/a.jpg")
        );
        assert_eq!(
            guest_to_host_rel("Pictures/a.jpg").as_deref(),
            Some("Pictures/a.jpg")
        );
        assert_eq!(
            guest_to_host_rel("Movies/a.mp4").as_deref(),
            Some("Videos/a.mp4")
        );
        assert_eq!(
            guest_to_host_rel("Documents/a.txt").as_deref(),
            Some("Documents/a.txt")
        );
        assert_eq!(
            guest_to_host_rel("Music/a.mp3").as_deref(),
            Some("Music/a.mp3")
        );
        assert_eq!(
            guest_to_host_rel("Recordings/a.m4a").as_deref(),
            Some("Music/Recordings/a.m4a")
        );
        assert_eq!(
            guest_to_host_rel("Podcasts/a.mp3").as_deref(),
            Some("Music/Podcasts/a.mp3")
        );
        assert_eq!(
            guest_to_host_rel("Ringtones/a.ogg").as_deref(),
            Some(".local/share/droidlayer/media/Ringtones/a.ogg")
        );
        assert_eq!(
            guest_to_host_rel("Notifications/a.ogg").as_deref(),
            Some(".local/share/droidlayer/media/Notifications/a.ogg")
        );
        assert_eq!(
            guest_to_host_rel("Alarms/a.ogg").as_deref(),
            Some(".local/share/droidlayer/media/Alarms/a.ogg")
        );
        assert_eq!(
            guest_to_host_rel("Android/media/com.example.app/a").as_deref(),
            Some(".local/share/droidlayer/Android/media/com.example.app/a")
        );
        assert_eq!(
            guest_to_host_rel("Projects/a").as_deref(),
            Some("Projects/a")
        );
        assert_eq!(guest_to_host_rel("Downloads/a"), None);
        assert_eq!(guest_to_host_rel("Videos/a"), None);
        assert_eq!(guest_to_host_rel(".local/share/droidlayer"), None);
        assert_eq!(host_to_guest_rel("Downloads/file.zip"), "Download/file.zip");
        assert_eq!(host_to_guest_rel("Pictures/DCIM/a.jpg"), "DCIM/a.jpg");
        assert_eq!(host_to_guest_rel("Pictures/a.jpg"), "Pictures/a.jpg");
        assert_eq!(host_to_guest_rel("Videos/a.mp4"), "Movies/a.mp4");
        assert_eq!(
            host_to_guest_rel("Music/Recordings/a.m4a"),
            "Recordings/a.m4a"
        );
        assert_eq!(host_to_guest_rel("Music/Podcasts/a.mp3"), "Podcasts/a.mp3");
        assert_eq!(
            host_to_guest_rel(".local/share/droidlayer/Android/media/com.example.app/a"),
            "Android/media/com.example.app/a"
        );
        assert_eq!(
            host_to_guest_rel(".local/share/droidlayer/media/Ringtones/a.ogg"),
            "Ringtones/a.ogg"
        );
        assert!(hidden_host_root_name("Download"));
        assert!(hidden_host_root_name("Downloads"));
        assert!(hidden_host_root_name("Android"));
        assert!(hidden_host_root_name(".local"));
        assert!(!hidden_host_root_name("Projects"));
        assert_eq!(
            host_rel("0/Download/file").as_deref(),
            Some("Downloads/file")
        );
        assert_eq!(host_rel("0").as_deref(), Some(""));
        assert_eq!(host_rel("").as_deref(), Some(""));
        assert_eq!(host_rel("Download/file"), None);
    }

    #[test]
    fn policy_blocks_arbitrary_home_paths_for_apps() {
        let mut p = Policer::new(None);
        p.packages.insert(10_001, vec!["com.example.app".into()]);
        assert!(p.allowed(0, "Projects/secret.txt", "Projects/secret.txt", true));
        assert!(p.allowed(10_001, "", "", false));
        assert!(p.allowed(10_001, "Android", ".local/share/droidlayer/Android", false));
        assert!(p.allowed(
            10_001,
            "Android/media/com.example.app",
            ".local/share/droidlayer/Android/media/com.example.app",
            true
        ));
        assert!(p.allowed(
            10_001,
            "Android/media/com.example.app/backup.db",
            ".local/share/droidlayer/Android/media/com.example.app/backup.db",
            true
        ));
        assert!(!p.allowed(10_001, "Projects/secret.txt", "Projects/secret.txt", false));
        assert!(!p.allowed(
            10_001,
            "Android/media/other.pkg",
            ".local/share/droidlayer/Android/media/other.pkg",
            true
        ));
        assert!(!p.allowed(
            10_001,
            "Android/data",
            ".local/share/droidlayer/Android/data",
            true
        ));
        assert!(p.child_visible(10_001, "", "Android", ".local/share/droidlayer/Android"));
        assert!(!p.child_visible(10_001, "", "Projects", "Projects"));
    }
}
