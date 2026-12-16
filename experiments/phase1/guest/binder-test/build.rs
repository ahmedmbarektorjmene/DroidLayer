// Link against the Android 17 system image's libbinder_ndk.so, which is the
// platform NDK binder runtime (the NDK sysroot does not ship a stub for it).
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest.join("../../../..");
    let libdir = repo.join(".phase1-work/root/system/system/lib64");
    let libdir = libdir.canonicalize().unwrap_or(libdir);
    println!("cargo:rustc-link-search=native={}", libdir.display());
    println!("cargo:rustc-link-lib=dylib=binder_ndk");
    println!("cargo:rerun-if-changed=build.rs");
}
