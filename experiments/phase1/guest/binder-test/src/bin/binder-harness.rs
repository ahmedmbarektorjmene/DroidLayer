//! Experiment C orchestrator. Runs inside a single andlink-nsrun session that
//! owns one binderfs mount, so all Android processes share the same binder
//! context. Starts the unmodified Android 17 servicemanager, a test service
//! (UID 1000), and test clients as app UIDs 10000/10001.
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn spawn_as(prog: &str, args: &[&str], uid: u32, gid: u32) -> std::io::Result<Child> {
    let mut c = Command::new(prog);
    c.args(args);
    c.stdout(Stdio::inherit()).stderr(Stdio::inherit());
    if uid != 0 || gid != 0 {
        unsafe {
            c.pre_exec(move || {
                if libc::setgid(gid) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::setuid(uid) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    c.spawn()
}

fn run_as(prog: &str, args: &[&str], uid: u32, gid: u32) -> bool {
    match spawn_as(prog, args, uid, gid) {
        Ok(mut child) => match child.wait() {
            Ok(st) => {
                println!("[harness] uid={uid} {prog} {:?} exit={:?}", args, st.code());
                st.success()
            }
            Err(e) => {
                eprintln!("[harness] wait failed: {e}");
                false
            }
        },
        Err(e) => {
            eprintln!("[harness] spawn uid={uid} {prog} failed: {e}");
            false
        }
    }
}

fn write_marker(name: &str) {
    let _ = std::fs::write(format!("/data/local/tmp/binder/{name}"), "1");
}

fn marker_exists(name: &str) -> bool {
    Path::new(&format!("/data/local/tmp/binder/{name}")).exists()
}

fn main() {
    let sm = std::env::args().nth(1).unwrap_or_else(|| "/system/bin/servicemanager".into());
    let svc = "/andlink/binder-svc";
    let client = "/andlink/binder-client";
    let dir = "/data/local/tmp/binder";
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).expect("mkdir marker dir");
    unsafe {
        libc::chmod(cstring_path(dir).as_ptr(), 0o777);
    }
    let mut pass = true;

    println!("[harness] starting servicemanager (uid 0)");
    let mut sm_child = match spawn_as(&sm, &[], 0, 0) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[harness] FAIL spawn servicemanager: {e}");
            std::process::exit(1);
        }
    };
    std::thread::sleep(Duration::from_millis(500));
    if let Ok(Some(st)) = sm_child.try_wait() {
        eprintln!("[harness] FAIL servicemanager exited early: {st:?}");
        pass = false;
    }

    println!("[harness] starting test service as uid 1000");
    let svc_name = "andlink.test.ITest";
    let mut svc_child = match spawn_as(svc, &[svc_name], 1000, 1000) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[harness] FAIL spawn service: {e}");
            let _ = sm_child.kill();
            std::process::exit(1);
        }
    };
    std::thread::sleep(Duration::from_millis(400));

    // Primary client as app uid 10000.
    if !run_as(client, &[svc_name], 10000, 10000) {
        pass = false;
    }
    // Second app UID: calling UID semantics.
    if !run_as(client, &[svc_name], 10001, 10001) {
        pass = false;
    }

    // Concurrent clients (mixed UIDs).
    let mut concurrent: Vec<Child> = Vec::new();
    for uid in [10000u32, 10001, 10000, 10001] {
        match spawn_as(client, &[svc_name], uid, uid) {
            Ok(c) => concurrent.push(c),
            Err(e) => {
                eprintln!("[harness] FAIL spawn concurrent client: {e}");
                pass = false;
            }
        }
    }
    for (i, mut c) in concurrent.into_iter().enumerate() {
        match c.wait() {
            Ok(st) if st.success() => println!("[harness] concurrent[{i}] PASS"),
            Ok(st) => {
                println!("[harness] concurrent[{i}] FAIL exit={:?}", st.code());
                pass = false;
            }
            Err(e) => {
                println!("[harness] concurrent[{i}] wait error {e}");
                pass = false;
            }
        }
    }

    // Death notification: a second service is killed while a client watches it.
    let die_name = "andlink.test.Die";
    let mut die_svc = spawn_as(svc, &[die_name], 1000, 1000).expect("spawn die svc");
    std::thread::sleep(Duration::from_millis(400));
    let mut death_client = spawn_as(client, &["death", die_name], 10000, 10000)
        .expect("spawn death client");
    let start = Instant::now();
    while !marker_exists("linked") && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    if marker_exists("linked") {
        let _ = die_svc.kill();
        let _ = die_svc.wait();
        let start2 = Instant::now();
        while !marker_exists("death") && start2.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if marker_exists("death") {
            println!("[harness] death notification PASS");
        } else {
            println!("[harness] death notification FAIL (timeout)");
            pass = false;
        }
    } else {
        println!("[harness] death notification FAIL (client never linked)");
        let _ = die_svc.kill();
        pass = false;
    }
    match death_client.wait() {
        Ok(st) if st.success() => {}
        Ok(st) => {
            println!("[harness] death client FAIL exit={:?}", st.code());
            pass = false;
        }
        Err(e) => {
            println!("[harness] death client wait error {e}");
            pass = false;
        }
    }

    let _ = svc_child.kill();
    let _ = svc_child.wait();
    if let Ok(Some(st)) = sm_child.try_wait() {
        println!("[harness] servicemanager exited unexpectedly: {st:?}");
        pass = false;
    }
    let _ = sm_child.kill();
    let _ = sm_child.wait();

    if pass {
        println!("[harness] HARNESS=PASS");
        std::process::exit(0);
    } else {
        println!("[harness] HARNESS=FAIL");
        std::process::exit(1);
    }
}

fn cstring_path(s: &str) -> std::ffi::CString {
    std::ffi::CString::new(s).unwrap()
}
