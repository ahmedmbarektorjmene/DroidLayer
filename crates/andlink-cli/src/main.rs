use andlink_runtime::config::{self, default_config_path, render_initial_config, ResolvedConfig};
use andlink_runtime::control::{send_request, ControlRequest, StatusReport};
use andlink_runtime::hostcheck;
use andlink_runtime::layout::RuntimeLayout;
use std::fs;
use std::path::PathBuf;
use std::process::exit;

fn usage() -> ! {
    eprintln!("usage: andlink [--config PATH] <command>");
    eprintln!("commands:");
    eprintln!("  init --bundle PATH [--config PATH] [--force]   write initial version-1 config");
    eprintln!(
        "  doctor [--config PATH]                         check host and bundle prerequisites"
    );
    eprintln!("  status [--config PATH]                         query andlinkd status");
    eprintln!("  shutdown [--config PATH]                       request graceful daemon shutdown");
    eprintln!("  version                                        print version");
    exit(2);
}

fn print_status(s: &StatusReport) {
    println!(
        "daemon: pid={} clean_shutdown={} config={}",
        s.daemon.pid, s.daemon.clean_shutdown, s.daemon.config_path
    );
    println!(
        "session: state={} pid={:?} restarts={} binderfs={} landlock_abi={:?}",
        s.session.state,
        s.session.pid,
        s.session.restarts,
        s.session.binderfs,
        s.session.landlock_abi
    );
    for t in &s.tasks {
        println!(
            "task {}: state={} profile={} uid={:?} gid={:?} pid={:?} restarts={} last_exit={:?}",
            t.id, t.state, t.profile, t.uid, t.gid, t.pid, t.restarts, t.last_exit
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = None;
    let mut force = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => usage(),
            "--config" | "-c" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                config_path = Some(PathBuf::from(&args[i]));
            }
            "--bundle" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                bundle = Some(PathBuf::from(&args[i]));
            }
            "--force" => force = true,
            other if other.starts_with('-') => {
                eprintln!("andlink: unknown option {other}");
                usage();
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    let Some(cmd) = positional.first() else {
        usage();
    };
    let config_path = config_path.unwrap_or_else(default_config_path);

    match cmd.as_str() {
        "version" => {
            println!("andlink {}", env!("CARGO_PKG_VERSION"));
        }
        "init" => {
            let Some(bundle) = bundle else {
                eprintln!("andlink init: --bundle PATH is required");
                exit(2);
            };
            if config_path.exists() && !force {
                eprintln!(
                    "andlink init: {} already exists (use --force to overwrite)",
                    config_path.display()
                );
                exit(1);
            }
            if let Some(parent) = config_path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    eprintln!("andlink init: create {}: {e}", parent.display());
                    exit(1);
                }
            }
            let bundle_abs = if bundle.is_absolute() {
                bundle
            } else {
                match std::env::current_dir() {
                    Ok(cwd) => cwd.join(bundle),
                    Err(e) => {
                        eprintln!("andlink init: cwd: {e}");
                        exit(1);
                    }
                }
            };
            let text = render_initial_config(&bundle_abs, &[]);
            if let Err(e) = fs::write(&config_path, text) {
                eprintln!("andlink init: write {}: {e}", config_path.display());
                exit(1);
            }
            println!("wrote {}", config_path.display());
        }
        "doctor" => {
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("andlink doctor: {e}");
                    exit(2);
                }
            };
            let report = hostcheck::run(&cfg);
            report.print();
            if !report.ok() {
                exit(1);
            }
        }
        "status" => {
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("andlink status: {e}");
                    exit(2);
                }
            };
            let layout = RuntimeLayout::from_config(&cfg);
            match send_request(&layout, &ControlRequest::Status) {
                Ok(resp) if resp.ok => {
                    if let Some(status) = resp.status {
                        print_status(&status);
                    } else if let Some(msg) = resp.message {
                        println!("{msg}");
                    }
                }
                Ok(resp) => {
                    eprintln!(
                        "andlink status: {}",
                        resp.error.unwrap_or_else(|| "request failed".into())
                    );
                    exit(1);
                }
                Err(e) => {
                    eprintln!("andlink status: {e}");
                    exit(1);
                }
            }
        }
        "shutdown" => {
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("andlink shutdown: {e}");
                    exit(2);
                }
            };
            let layout = RuntimeLayout::from_config(&cfg);
            match send_request(&layout, &ControlRequest::Shutdown) {
                Ok(resp) if resp.ok => {
                    println!("{}", resp.message.unwrap_or_else(|| "shutting down".into()));
                }
                Ok(resp) => {
                    eprintln!(
                        "andlink shutdown: {}",
                        resp.error.unwrap_or_else(|| "request failed".into())
                    );
                    exit(1);
                }
                Err(e) => {
                    eprintln!("andlink shutdown: {e}");
                    exit(1);
                }
            }
        }
        other => {
            let _ = config::default_config_path();
            eprintln!("andlink: unknown command {other}");
            usage();
        }
    }
}
