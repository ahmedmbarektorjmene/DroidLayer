use std::cell::Cell;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::time::Instant;

extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: c_int = 2;

type AreaInit = unsafe extern "C" fn() -> c_int;
type PropAdd = unsafe extern "C" fn(*const c_char, c_uint, *const c_char, c_uint) -> c_int;
type PropGet = unsafe extern "C" fn(*const c_char, *mut c_char) -> c_int;

fn sym<T>(name: &str) -> T {
    let c = CString::new(name).unwrap();
    let p = unsafe { dlsym(std::ptr::null_mut(), c.as_ptr()) };
    if p.is_null() {
        panic!("missing Bionic symbol {name}");
    }
    unsafe { std::mem::transmute_copy(&p) }
}

fn dlerr() -> String {
    unsafe {
        let e = dlerror();
        if e.is_null() { "none".into() } else { CStr::from_ptr(e).to_string_lossy().into_owned() }
    }
}

fn property_test() -> bool {
    println!("[props] begin");
    let area_init: AreaInit = sym("__system_property_area_init");
    let add: PropAdd = sym("__system_property_add");
    let get: PropGet = sym("__system_property_get");
    let rc = unsafe { area_init() };
    println!("[props] area_init rc={rc} errno={:?}", std::io::Error::last_os_error());
    // With property_info pre-staged by the host supervisor, add/get work even
    // though area_init reports -1 because security.selinux xattrs are absent.
    let props = [
        ("ro.build.version.sdk", "37"),
        ("ro.product.cpu.abilist", "x86_64"),
        ("ro.hardware", "andlink"),
        ("ro.andlink.phase", "1"),
    ];
    let mut ok = true;
    for (k, v) in props {
        let ck = CString::new(k).unwrap();
        let cv = CString::new(v).unwrap();
        let r = unsafe { add(ck.as_ptr(), k.len() as u32, cv.as_ptr(), v.len() as u32) };
        println!("[props] add {k}={v} rc={r} errno={:?}", std::io::Error::last_os_error());
        if r != 0 { ok = false; }
    }
    for (k, v) in props {
        let ck = CString::new(k).unwrap();
        let mut buf = [0 as c_char; 128];
        let n = unsafe { get(ck.as_ptr(), buf.as_mut_ptr()) };
        let got = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
        println!("[props] get {k} -> len={n} val={got}");
        if got != v { ok = false; }
    }
    if let Ok(rd) = std::fs::read_dir("/dev/__properties__") {
        let mut names: Vec<String> = rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        println!("[props] /dev/__properties__ entries={names:?}");
    }
    println!("[props] result={}", if ok { "PASS" } else { "FAIL" });
    ok
}

fn dlopen_test() -> bool {
    println!("[dlopen] begin");
    let path = CString::new("/andlink/libsmoke_cdylib.so").unwrap();
    let h = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
    if h.is_null() {
        println!("[dlopen] FAIL dlopen: {}", dlerr());
        return false;
    }
    let val: extern "C" fn(u32) -> u32 = unsafe {
        let c = CString::new("smoke_value").unwrap();
        let p = dlsym(h, c.as_ptr());
        if p.is_null() { println!("[dlopen] FAIL dlsym: {}", dlerr()); let _ = dlclose(h); return false; }
        std::mem::transmute(p)
    };
    let ctor: extern "C" fn() -> i32 = unsafe {
        let c = CString::new("smoke_constructor_ran").unwrap();
        std::mem::transmute(dlsym(h, c.as_ptr()))
    };
    let initv: extern "C" fn() -> u32 = unsafe {
        let c = CString::new("smoke_init_value").unwrap();
        std::mem::transmute(dlsym(h, c.as_ptr()))
    };
    let tlsinc: extern "C" fn() -> u32 = unsafe {
        let c = CString::new("smoke_tls_inc").unwrap();
        std::mem::transmute(dlsym(h, c.as_ptr()))
    };
    let v = val(10);
    let ctor_ran = ctor();
    let init = initv();
    println!("[dlopen] smoke_value(10)={v} (expect 37)");
    println!("[dlopen] init_array constructor ran={ctor_ran} init_value={init:#x}");
    let main_tls1 = tlsinc();
    let main_tls2 = tlsinc();
    println!("[dlopen] main thread tls={main_tls1},{main_tls2}");
    let th = std::thread::spawn(move || {
        let a = tlsinc();
        let b = tlsinc();
        (a, b)
    });
    let (ta, tb) = th.join().unwrap();
    println!("[dlopen] worker thread tls={ta},{tb}");
    let ok = v == 37 && ctor_ran == 1 && init == 0x5a17_0001 && main_tls1 == 1 && main_tls2 == 2 && ta == 1 && tb == 2;
    let rc = unsafe { dlclose(h) };
    println!("[dlopen] dlclose rc={rc} result={}", if ok { "PASS" } else { "FAIL" });
    ok
}

fn threads_test() -> bool {
    println!("[threads] begin");
    let t0 = Instant::now();
    let mut handles = Vec::new();
    for i in 0..4u64 {
        handles.push(std::thread::spawn(move || {
            let tid = unsafe { libc::gettid() };
            let mut sum = 0u64;
            for j in 0..200_000u64 { sum = sum.wrapping_add(j.wrapping_mul(i + 1)); }
            (tid, sum)
        }));
    }
    let mut results = Vec::new();
    for h in handles { results.push(h.join().unwrap()); }
    println!("[threads] joined {} threads in {:?}: {:?}", results.len(), t0.elapsed(), results);
    let ok = results.len() == 4 && results.iter().all(|(tid, _)| *tid > 0);
    println!("[threads] result={}", if ok { "PASS" } else { "FAIL" });
    ok
}

fn main() {
    println!("[smoke] pid={} uid={} gid={}", std::process::id(), unsafe { libc::getuid() }, unsafe { libc::getgid() });
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    for line in maps.lines() {
        if line.contains("linker64") || line.contains("libc.so") {
            println!("[smoke] map: {line}");
            if line.contains("linker64") { break; }
        }
    }
    println!("[smoke] ANDROID_ROOT={:?} ANDROID_ART_ROOT={:?}", std::env::var("ANDROID_ROOT"), std::env::var("ANDROID_ART_ROOT"));
    let a = property_test();
    let b = dlopen_test();
    let c = threads_test();
    let ok = a && b && c;
    println!("[smoke] OVERALL={}", if ok { "PASS" } else { "FAIL" });
    if !ok { std::process::exit(1); }
}
