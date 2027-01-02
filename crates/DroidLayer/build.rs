use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("material".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rerun-if-changed=../../assets/DroidLayer.svg");
    println!("cargo:rerun-if-changed=../../android/install-gapps.sh");
    println!(
        "cargo:rerun-if-changed=../../packaging/gapps/overlay/product/etc/permissions/privapp-permissions-droidlayer-gapps.xml"
    );
    println!("cargo:rerun-if-env-changed=DROIDLAYER_EMBED_BINARIES_DIR");

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let embed_dir = env::var_os("DROIDLAYER_EMBED_BINARIES_DIR").map(PathBuf::from);
    let entries = [
        ("EMBEDDED_DAEMON", "droidlayerd"),
        ("EMBEDDED_PRESENTER", "droidlayer-presenter"),
        ("EMBEDDED_SANDBOX", "droidlayer-sandbox"),
        ("EMBEDDED_GPU_SERVER", "droidlayer-gpu-server"),
        ("EMBEDDED_GPU_ALLOCATOR", "droidlayer-gpu-allocator"),
        ("EMBEDDED_AUDIO_BRIDGE", "droidlayer-audio-bridge"),
    ];
    let mut generated = String::new();
    for (ident, file) in entries {
        let expr = match embed_dir.as_ref().map(|d| d.join(file)) {
            Some(path) if path.is_file() => {
                println!("cargo:rerun-if-changed={}", path.display());
                format!("include_bytes!({:?})", path.display().to_string())
            }
            _ => "&[]".to_string(),
        };
        generated.push_str(&format!("pub static {ident}: &[u8] = {expr};\n"));
    }
    fs::write(out.join("embedded.rs"), generated).expect("write embedded.rs");
}
