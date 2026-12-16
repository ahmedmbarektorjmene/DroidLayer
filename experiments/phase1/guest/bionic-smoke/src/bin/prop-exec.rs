//! prop-exec: seed Bionic static properties (the subset required by the Phase 1
//! spikes) into the supervisor-staged /dev/__properties__ area, then exec a guest
//! program in the same process so the freshly created property files stay mapped
//! and visible to the next Bionic process.
use std::ffi::{c_char, c_int, c_uint, c_void, CString};

extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
type AreaInit = unsafe extern "C" fn() -> c_int;
type PropAdd = unsafe extern "C" fn(*const c_char, c_uint, *const c_char, c_uint) -> c_int;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sep = args.iter().position(|a| a == "--").unwrap_or_else(|| {
        eprintln!("usage: prop-exec KEY=VALUE... -- PROGRAM [ARGS...]");
        std::process::exit(2);
    });
    let props = &args[..sep];
    let prog = &args[sep + 1];
    let init: AreaInit = unsafe {
        let c = CString::new("__system_property_area_init").unwrap();
        std::mem::transmute(dlsym(std::ptr::null_mut(), c.as_ptr()))
    };
    let add: PropAdd = unsafe {
        let c = CString::new("__system_property_add").unwrap();
        std::mem::transmute(dlsym(std::ptr::null_mut(), c.as_ptr()))
    };
    let rc = unsafe { init() };
    eprintln!("[prop-exec] area_init rc={rc} (ignored; staged property_info present)");
    for kv in props {
        let (k, v) = kv.split_once('=').unwrap_or_else(|| {
            eprintln!("[prop-exec] bad property '{kv}'");
            std::process::exit(2);
        });
        let ck = CString::new(k).unwrap();
        let cv = CString::new(v).unwrap();
        let rc = unsafe { add(ck.as_ptr(), k.len() as u32, cv.as_ptr(), v.len() as u32) };
        if rc != 0 {
            eprintln!("[prop-exec] warn: property '{k}' rejected rc={rc}");
        }
    }
    let cprog = CString::new(prog.as_str()).unwrap();
    let argv_strings: Vec<CString> = std::iter::once(CString::new(prog.as_str()).unwrap())
        .chain(args[sep + 2..].iter().map(|s| CString::new(s.as_str()).unwrap()))
        .collect();
    let mut argv: Vec<*const c_char> = argv_strings.iter().map(|c| c.as_ptr()).collect();
    argv.push(std::ptr::null());
    eprintln!("[prop-exec] seeded {} properties; exec {}", props.len(), prog);
    unsafe {
        libc::execv(cprog.as_ptr(), argv.as_ptr());
        let err = std::io::Error::last_os_error();
        eprintln!("[prop-exec] exec failed: {err}");
    }
    std::process::exit(127);
}
