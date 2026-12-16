//! Experiment C service: registers an AIDL-like interface with the unmodified
//! AOSP servicemanager through libbinder_ndk and serves transactions.
use binder_test::*;
use std::ffi::c_void;
use std::io::Read;

unsafe extern "C" fn on_create(args: *mut c_void) -> *mut c_void {
    args
}

unsafe extern "C" fn on_destroy(_data: *mut c_void) {}

unsafe extern "C" fn on_transact(
    _binder: *mut AIBinder,
    code: TransactionCode,
    in_parcel: *const AParcel,
    out_parcel: *mut AParcel,
) -> BinderStatus {
    match code {
        CODE_PING => {
            let mut v: i32 = 0;
            if AParcel_readInt32(in_parcel, &mut v) != STATUS_OK {
                return EX_TRANSACTION_FAILED;
            }
            let reply = v.wrapping_add(1);
            AParcel_writeInt32(out_parcel, reply);
            AParcel_writeInt32(out_parcel, AIBinder_getCallingUid() as i32);
            AParcel_writeInt32(out_parcel, AIBinder_getCallingPid());
            EX_NONE
        }
        CODE_ECHO_STRING => {
            let Some(s) = read_string(in_parcel) else {
                return EX_TRANSACTION_FAILED;
            };
            let reply = format!("echo:{s}");
            write_str(out_parcel, &reply);
            EX_NONE
        }
        CODE_FD_ECHO => {
            let mut fd: i32 = -1;
            if AParcel_readParcelFileDescriptor(in_parcel, &mut fd) != STATUS_OK || fd < 0 {
                return EX_TRANSACTION_FAILED;
            }
            let mut buf = Vec::new();
            let mut f = unsafe { <std::fs::File as std::os::unix::io::FromRawFd>::from_raw_fd(fd) };
            let _ = f.read_to_end(&mut buf);
            let s = String::from_utf8_lossy(&buf).into_owned();
            let reply = format!("fd:{s}");
            write_str(out_parcel, &reply);
            AParcel_writeInt32(out_parcel, AIBinder_getCallingUid() as i32);
            EX_NONE
        }
        CODE_WHO => {
            AParcel_writeInt32(out_parcel, AIBinder_getCallingUid() as i32);
            AParcel_writeInt32(out_parcel, AIBinder_getCallingPid());
            EX_NONE
        }
        _ => EX_TRANSACTION_FAILED,
    }
}

fn main() {
    let name = std::env::args().nth(1).unwrap_or_else(|| "andlink.test.ITest".into());
    eprintln!("[svc] main entry pid={} uid={}", std::process::id(), unsafe { libc::getuid() });
    let desc = cstring(TEST_DESCRIPTOR);
    unsafe {
        eprintln!("[svc] define class");
        let clazz = AIBinder_Class_define(
            desc.as_ptr(),
            Some(on_create),
            Some(on_destroy),
            on_transact,
        );
        if clazz.is_null() {
            eprintln!("[svc] AIBinder_Class_define failed");
            std::process::exit(1);
        }
        eprintln!("[svc] new binder");
        let binder = AIBinder_new(clazz, std::ptr::null_mut());
        if binder.is_null() {
            eprintln!("[svc] AIBinder_new failed");
            std::process::exit(1);
        }
        let cname = cstring(&name);
        eprintln!("[svc] addService...");
        let rc = AServiceManager_addService(binder, cname.as_ptr());
        eprintln!("[svc] addService returned {rc}");
        eprintln!(
            "[svc] pid={} uid={} name={} addService_rc={}",
            std::process::id(),
            libc::getuid(),
            name,
            rc
        );
        if rc != EX_NONE {
            std::process::exit(2);
        }
        println!("[svc] REGISTERED {name}");
        // Serve incoming transactions on this thread until killed.
        ABinderProcess_joinThreadPool();
    }
}
