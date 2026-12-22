use std::io::Read;
use std::process::exit;

use droidlinux_sandbox::session::run_session;
use droidlinux_sandbox::SandboxSpec;

fn usage() -> ! {
    eprintln!("usage: droidlinux-sandbox session --spec <FILE|-> --control-fd <FD>");
    exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        usage();
    }
    if args.is_empty() || args[0] != "session" {
        usage();
    }
    let mut spec_path: Option<String> = None;
    let mut control_fd: Option<i32> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--spec" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                spec_path = Some(args[i].clone());
            }
            "--control-fd" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                control_fd = args[i].parse::<i32>().ok();
            }
            _ => usage(),
        }
        i += 1;
    }
    let spec_path = match spec_path {
        Some(s) => s,
        None => usage(),
    };
    let control_fd = match control_fd {
        Some(fd) if fd >= 3 => fd,
        _ => usage(),
    };
    let mut raw = String::new();
    let read_result = if spec_path == "-" {
        std::io::stdin().read_to_string(&mut raw).map(|_| ())
    } else {
        std::fs::read_to_string(&spec_path).map(|s| {
            raw = s;
        })
    };
    if let Err(e) = read_result {
        eprintln!("droidlinux-sandbox: read spec: {e}");
        exit(125);
    }
    let spec: SandboxSpec = match serde_json::from_str(&raw) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("droidlinux-sandbox: parse spec: {e}");
            exit(125);
        }
    };
    exit(run_session(spec, control_fd));
}
