//! Experiment C client: discovers a service through the unmodified Android 17
//! servicemanager and performs binder transactions (ints, strings, FD passing,
//! calling-UID inspection, death notification).
use binder_test::*;
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, Ordering};

static DIED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn on_binder_died(_cookie: *mut std::ffi::c_void) {
    DIED.store(true, Ordering::SeqCst);
    println!("[client] onBinderDied callback");
}

fn wait_for_service(name: &str) -> *mut AIBinder {
    let cname = cstring(name);
    for i in 0..100 {
        let b = unsafe { AServiceManager_checkService(cname.as_ptr()) };
        if !b.is_null() {
            return b;
        }
        if i == 50 {
            eprintln!("[client] still waiting for {name}");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::ptr::null_mut()
}

fn mode_call(name: &str) -> i32 {
    let remote = wait_for_service(name);
    if remote.is_null() {
        eprintln!("[client] FAIL service {name} not found");
        return 1;
    }
    println!(
        "[client] pid={} uid={} found service {name} isDeclared={}",
        std::process::id(),
        unsafe { libc::getuid() },
        unsafe { AServiceManager_isDeclared(cstring(name).as_ptr()) }
    );
    let desc = cstring(TEST_DESCRIPTOR);
    let mut fail = 0;
    unsafe {
        let clazz = AIBinder_Class_define(
            desc.as_ptr(),
            Some(client_on_create),
            Some(client_on_destroy),
            on_transact_client_stub,
        );
        if clazz.is_null() {
            eprintln!("[client] FAIL class define");
            return 1;
        }
        if !AIBinder_associateClass(remote, clazz) {
            eprintln!("[client] FAIL associateClass");
            return 1;
        }
        let my_uid = libc::getuid() as i32;

        // CODE_PING: 41 -> 42 plus calling uid/pid.
        let mut in_p: *mut AParcel = std::ptr::null_mut();
        if AIBinder_prepareTransaction(remote, &mut in_p) != STATUS_OK {
            eprintln!("[client] FAIL prepare PING");
            return 1;
        }
        AParcel_writeInt32(in_p, 41);
        let mut out_p: *mut AParcel = std::ptr::null_mut();
        let st = AIBinder_transact(remote, CODE_PING, &mut in_p, &mut out_p, 0);
        if st != STATUS_OK {
            eprintln!("[client] FAIL transact PING status={st}");
            return 1;
        }
        let mut reply = 0i32;
        let mut suid = 0i32;
        let mut spid = 0i32;
        AParcel_readInt32(out_p, &mut reply);
        AParcel_readInt32(out_p, &mut suid);
        AParcel_readInt32(out_p, &mut spid);
        AParcel_delete(out_p);
        let ping_ok = reply == 42 && suid == my_uid && spid > 0;
        println!(
            "[client] PING reply={reply} expected=42 server_saw_uid={suid} client_uid={my_uid} server_saw_pid={spid} -> {}",
            if ping_ok { "PASS" } else { "FAIL" }
        );
        if !ping_ok { fail += 1; }

        // CODE_ECHO_STRING.
        let mut in_p: *mut AParcel = std::ptr::null_mut();
        AIBinder_prepareTransaction(remote, &mut in_p);
        write_str(in_p, "hello-binder");
        let mut out_p: *mut AParcel = std::ptr::null_mut();
        let st = AIBinder_transact(remote, CODE_ECHO_STRING, &mut in_p, &mut out_p, 0);
        if st == STATUS_OK {
            let s = read_string(out_p).unwrap_or_default();
            AParcel_delete(out_p);
            let ok = s == "echo:hello-binder";
            println!("[client] ECHO_STRING reply={s:?} -> {}", if ok { "PASS" } else { "FAIL" });
            if !ok { fail += 1; }
        } else {
            println!("[client] ECHO_STRING status={st} -> FAIL");
            fail += 1;
        }

        // CODE_FD_ECHO: pass a memfd/file descriptor to the service.
        let dir = "/data/local/tmp/binder";
        let _ = std::fs::create_dir_all(dir);
        let path = format!("{dir}/fd-src-{}", std::process::id());
        let payload = format!("fd-payload-uid-{my_uid}");
        std::fs::write(&path, &payload).unwrap();
        let pfd = libc::open(cstring(&path).as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        if pfd < 0 {
            println!("[client] FD_ECHO open failed -> FAIL");
            fail += 1;
        } else {
            let mut in_p: *mut AParcel = std::ptr::null_mut();
            AIBinder_prepareTransaction(remote, &mut in_p);
            AParcel_writeParcelFileDescriptor(in_p, pfd);
            let mut out_p: *mut AParcel = std::ptr::null_mut();
            let st = AIBinder_transact(remote, CODE_FD_ECHO, &mut in_p, &mut out_p, 0);
            libc::close(pfd);
            if st == STATUS_OK {
                let s = read_string(out_p).unwrap_or_default();
                let mut uid2 = 0i32;
                AParcel_readInt32(out_p, &mut uid2);
                AParcel_delete(out_p);
                let ok = s == format!("fd:{payload}") && uid2 == my_uid;
                println!("[client] FD_ECHO reply={s:?} uid={uid2} -> {}", if ok { "PASS" } else { "FAIL" });
                if !ok { fail += 1; }
            } else {
                println!("[client] FD_ECHO status={st} -> FAIL");
                fail += 1;
            }
        }

        // CODE_WHO.
        let mut in_p: *mut AParcel = std::ptr::null_mut();
        AIBinder_prepareTransaction(remote, &mut in_p);
        let mut out_p: *mut AParcel = std::ptr::null_mut();
        let st = AIBinder_transact(remote, CODE_WHO, &mut in_p, &mut out_p, 0);
        if st == STATUS_OK {
            let mut uid3 = 0i32;
            let mut pid3 = 0i32;
            AParcel_readInt32(out_p, &mut uid3);
            AParcel_readInt32(out_p, &mut pid3);
            AParcel_delete(out_p);
            let ok = uid3 == my_uid && pid3 > 0;
            println!("[client] WHO uid={uid3} pid={pid3} -> {}", if ok { "PASS" } else { "FAIL" });
            if !ok { fail += 1; }
        } else {
            println!("[client] WHO status={st} -> FAIL");
            fail += 1;
        }
        AIBinder_decStrong(remote);
    }
    if fail == 0 {
        println!("[client] CLIENT=PASS");
        0
    } else {
        println!("[client] CLIENT=FAIL count={fail}");
        1
    }
}

unsafe extern "C" fn client_on_create(args: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    args
}

unsafe extern "C" fn client_on_destroy(_data: *mut std::ffi::c_void) {}

unsafe extern "C" fn on_transact_client_stub(
    _binder: *mut AIBinder,
    _code: TransactionCode,
    _in_parcel: *const AParcel,
    _out_parcel: *mut AParcel,
) -> BinderStatus {
    EX_TRANSACTION_FAILED
}

fn mode_death(name: &str) -> i32 {
    let remote = wait_for_service(name);
    if remote.is_null() {
        eprintln!("[client-death] FAIL service {name} not found");
        return 1;
    }
    DIED.store(false, Ordering::SeqCst);
    unsafe {
        let recipient = AIBinder_DeathRecipient_new(on_binder_died);
        if recipient.is_null() {
            eprintln!("[client-death] FAIL DeathRecipient_new");
            return 1;
        }
        let st = AIBinder_linkToDeath(remote, recipient, std::ptr::null_mut());
        println!("[client-death] linkToDeath status={st}");
        if st != STATUS_OK {
            return 1;
        }
        // Death notifications arrive through the binder thread pool; start it
        // so the driver's BR_DEAD_BINDER command is processed (and pending
        // commands such as BC_REQUEST_DEATH_NOTIFICATION are flushed).
        ABinderProcess_setThreadPoolMaxThreadCount(1);
        ABinderProcess_startThreadPool();
        let _ = std::fs::create_dir_all("/data/local/tmp/binder");
        let _ = std::fs::write("/data/local/tmp/binder/linked", "1");
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(10) {
            if DIED.load(Ordering::SeqCst) {
                let _ = std::fs::write("/data/local/tmp/binder/death", "1");
                println!("[client-death] DEATH_NOTIFIED elapsed_ms={}", start.elapsed().as_millis());
                return 0;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        println!("[client-death] FAIL no death notification");
        let _ = AIBinder_DeathRecipient_delete(recipient);
        1
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = if args.len() >= 3 && args[1] == "death" {
        mode_death(&args[2])
    } else if args.len() >= 2 {
        mode_call(&args[1])
    } else {
        eprintln!("usage: binder-client <service> | binder-client death <service>");
        2
    };
    std::process::exit(code);
}
