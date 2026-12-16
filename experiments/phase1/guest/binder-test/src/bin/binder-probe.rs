//! Minimal raw /dev/binder probe for Experiment C: distinguishes kernel binder
//! driver issues from libbinder/user-space issues.
use std::ffi::CString;

const BINDER_VERSION: libc::c_ulong = 0xc004_6209;
const BINDER_SET_MAX_THREADS: libc::c_ulong = 0x4004_6205;

#[repr(C)]
struct BinderVersion {
    protocol_version: i32,
}

fn main() {
    let path = CString::new("/dev/binder").unwrap();
    println!("step=open");
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        println!("open failed: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }
    println!("open ok fd={fd}");
    let mut ver = BinderVersion { protocol_version: -1 };
    let rc = unsafe { libc::ioctl(fd, BINDER_VERSION as _, &mut ver) };
    println!(
        "BINDER_VERSION rc={rc} errno={} protocol={}",
        std::io::Error::last_os_error(),
        ver.protocol_version
    );
    let max: u32 = 0;
    let rc = unsafe { libc::ioctl(fd, BINDER_SET_MAX_THREADS as _, &max) };
    println!(
        "BINDER_SET_MAX_THREADS rc={rc} errno={}",
        std::io::Error::last_os_error()
    );
    println!("step=mmap");
    let p = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            1024 * 1024,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            fd,
            0,
        )
    };
    println!("mmap ptr={p:?} failed={}", p == libc::MAP_FAILED);
    if p != libc::MAP_FAILED {
        unsafe { libc::munmap(p, 1024 * 1024) };
    }
    unsafe { libc::close(fd) };
    println!("PROBE=DONE");
}
