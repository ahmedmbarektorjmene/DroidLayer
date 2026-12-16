//! Minimal safe-ish FFI wrapper over the Android 17 NDK binder runtime
//! (libbinder_ndk.so) used by Phase 1 Experiment C.
#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_void, CStr, CString};

pub enum AIBinder {}
pub enum AIBinder_Class {}
pub enum AParcel {}
pub enum AIBinder_DeathRecipient {}

pub type BinderStatus = i32;
pub type TransactionCode = u32;
pub type OnCreate = Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>;
pub type OnDestroy = Option<unsafe extern "C" fn(*mut c_void)>;
pub type OnTransact = unsafe extern "C" fn(
    *mut AIBinder,
    TransactionCode,
    *const AParcel,
    *mut AParcel,
) -> BinderStatus;
pub type StringAllocator = Option<
    unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_char) -> bool,
>;
pub type OnBinderDied = unsafe extern "C" fn(*mut c_void);

pub const EX_NONE: i32 = 0;
pub const EX_TRANSACTION_FAILED: i32 = -129;
pub const STATUS_OK: i32 = 0;

extern "C" {
    pub fn AIBinder_Class_define(
        descriptor: *const c_char,
        on_create: OnCreate,
        on_destroy: OnDestroy,
        on_transact: OnTransact,
    ) -> *mut AIBinder_Class;
    pub fn AIBinder_new(clazz: *const AIBinder_Class, args: *mut c_void) -> *mut AIBinder;
    pub fn AIBinder_associateClass(
        binder: *mut AIBinder,
        clazz: *const AIBinder_Class,
    ) -> bool;
    pub fn AIBinder_incStrong(binder: *mut AIBinder);
    pub fn AIBinder_decStrong(binder: *mut AIBinder);
    pub fn AIBinder_prepareTransaction(binder: *mut AIBinder, parcel: *mut *mut AParcel) -> BinderStatus;
    pub fn AIBinder_transact(
        binder: *mut AIBinder,
        code: TransactionCode,
        parcel: *mut *mut AParcel,
        out: *mut *mut AParcel,
        flags: u32,
    ) -> BinderStatus;
    pub fn AIBinder_getCallingUid() -> u32;
    pub fn AIBinder_getCallingPid() -> i32;
    pub fn AIBinder_DeathRecipient_new(on_died: OnBinderDied) -> *mut AIBinder_DeathRecipient;
    pub fn AIBinder_linkToDeath(
        binder: *mut AIBinder,
        recipient: *mut AIBinder_DeathRecipient,
        cookie: *mut c_void,
    ) -> BinderStatus;
    pub fn AIBinder_DeathRecipient_delete(recipient: *mut AIBinder_DeathRecipient);

    pub fn ABinderProcess_joinThreadPool();
    pub fn ABinderProcess_startThreadPool();
    pub fn ABinderProcess_setThreadPoolMaxThreadCount(num_threads: u32);
    pub fn AServiceManager_addService(binder: *mut AIBinder, name: *const c_char) -> i32;
    pub fn AServiceManager_checkService(name: *const c_char) -> *mut AIBinder;
    pub fn AServiceManager_isDeclared(name: *const c_char) -> bool;

    pub fn AParcel_delete(parcel: *mut AParcel);
    pub fn AParcel_writeInt32(parcel: *mut AParcel, value: i32) -> BinderStatus;
    pub fn AParcel_readInt32(parcel: *const AParcel, value: *mut i32) -> BinderStatus;
    pub fn AParcel_writeString(
        parcel: *mut AParcel,
        string: *const c_char,
        length: i32,
    ) -> BinderStatus;
    pub fn AParcel_readString(
        parcel: *const AParcel,
        data: *mut c_void,
        allocator: StringAllocator,
    ) -> BinderStatus;
    pub fn AParcel_writeParcelFileDescriptor(parcel: *mut AParcel, fd: i32) -> BinderStatus;
    pub fn AParcel_readParcelFileDescriptor(parcel: *const AParcel, fd: *mut i32) -> BinderStatus;
}

pub const TEST_DESCRIPTOR: &str = "andlink.phase1.ITest";
pub const CODE_PING: u32 = 1;
pub const CODE_ECHO_STRING: u32 = 2;
pub const CODE_FD_ECHO: u32 = 3;
pub const CODE_WHO: u32 = 4;

pub unsafe fn write_str(parcel: *mut AParcel, s: &str) -> BinderStatus {
    AParcel_writeString(parcel, s.as_ptr() as *const c_char, s.len() as i32)
}

struct StrOut {
    ptr: *mut c_char,
}

unsafe extern "C" fn alloc_string(
    data: *mut c_void,
    length: i32,
    buffer: *mut *mut c_char,
) -> bool {
    let out = &mut *(data as *mut StrOut);
    if length < 0 {
        out.ptr = std::ptr::null_mut();
        if !buffer.is_null() {
            *buffer = std::ptr::null_mut();
        }
        return true;
    }
    let p = libc::malloc(length as usize) as *mut c_char;
    if p.is_null() {
        return false;
    }
    *p = 0;
    out.ptr = p;
    if !buffer.is_null() {
        *buffer = p;
    }
    true
}

pub unsafe fn read_string(parcel: *const AParcel) -> Option<String> {
    let mut out = StrOut {
        ptr: std::ptr::null_mut(),
    };
    let st = AParcel_readString(parcel, &mut out as *mut StrOut as *mut c_void, Some(alloc_string));
    if st != STATUS_OK || out.ptr.is_null() {
        if !out.ptr.is_null() {
            libc::free(out.ptr as *mut c_void);
        }
        return None;
    }
    let s = CStr::from_ptr(out.ptr).to_string_lossy().into_owned();
    libc::free(out.ptr as *mut c_void);
    Some(s)
}

pub fn cstring(s: &str) -> CString {
    CString::new(s).unwrap()
}
