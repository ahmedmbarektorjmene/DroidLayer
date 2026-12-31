use droidlinux_runtime::apk::{ApkInfo, inspect_apk, preflight_apk};
use droidlinux_runtime::config::{
    self, ResolvedConfig, default_config_path, render_default_config,
};
use droidlinux_runtime::control::{ControlRequest, ControlResponse, StatusReport, send_request};
use droidlinux_runtime::hostcheck;
use droidlinux_runtime::layout::RuntimeLayout;
use droidlinux_runtime::package::{PackageFormat, preflight_package};
use std::fs;
use std::io::IsTerminal;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::time::{Duration, Instant};

fn usage() -> ! {
    eprintln!("usage: droidlinux [--config PATH] <command>");
    eprintln!("commands:");
    eprintln!(
        "  init [--bundle PATH] [--config PATH] [--force] [--gapps] [--gapps-archive ZIP] [--apksigner PATH]"
    );
    eprintln!(
        "                                                 write initial config and install the bundle (default /opt/droidlinux)"
    );
    eprintln!(
        "  doctor [--config PATH]                         check host and bundle prerequisites"
    );
    eprintln!(
        "  status [--config PATH]                         query andlinkd status
  applications [--config PATH]                    list installed Android apps"
    );
    eprintln!("  shutdown [--config PATH]                       request graceful daemon shutdown");
    eprintln!(
        "  install <FILE.apk|apks|xapk|apkm> [--config PATH] install app or bundle and synchronize its desktop shortcut"
    );
    eprintln!(
        "  uninstall <PACKAGE> [--keep-data] [--config PATH] uninstall APK and remove its desktop shortcut"
    );
    eprintln!(
        "  launch <PACKAGE> [ACTIVITY] [--config PATH]    launch installed app via ActivityManager/Zygote"
    );
    eprintln!(
        "  apk inspect <FILE.apk> [--json]                inspect APK metadata and install preflight"
    );
    eprintln!(
        "  apk check <FILE.apk> [--json]                  validate APK install preflight (exit 1 if unsupported)"
    );
    eprintln!("  version                                        print version");
    exit(2);
}

fn print_apk_info(info: &ApkInfo) {
    println!("path: {}", info.path);
    println!("size: {} bytes  sha256: {}", info.size_bytes, info.sha256);
    println!(
        "package: {}  versionCode: {:?}  versionName: {:?}",
        info.package_name, info.version_code, info.version_name
    );
    println!("application label: {:?}", info.application_label);
    println!(
        "sdk: min={:?} target={:?}  extractNativeLibs={:?}",
        info.min_sdk, info.target_sdk, info.extract_native_libs
    );
    println!(
        "launcher: {:?}  activities: {}",
        info.launcher_activity,
        info.activities.len()
    );
    for a in &info.activities {
        println!(
            "  activity {} exported={:?} launcher={}",
            a.name, a.exported, a.launcher
        );
    }
    println!("native ABIs: [{}]", info.native_abis.join(", "));
    println!("selected ABI: {:?}", info.selected_abi);
    for l in &info.native_libs {
        println!("  native lib: {l}");
    }
    println!("permissions: [{}]", info.permissions.join(", "));
    println!(
        "split: {} splitName={:?} requiresSplits={}",
        info.is_split, info.split_name, info.requires_splits
    );
    println!("signature schemes: [{}]", info.signature_schemes.join(", "));
    match info.preflight() {
        Ok(pf) => println!(
            "install preflight: OK (package={} selected_abi={:?} launcher={:?})",
            pf.package_name, pf.selected_abi, pf.launcher_activity
        ),
        Err(e) => println!("install preflight: FAILED ({e})"),
    }
}

fn cmd_apk(sub: Option<&str>, path: Option<&PathBuf>, json: bool) -> ! {
    let Some(sub) = sub else {
        eprintln!("droidlinux apk: expected subcommand 'inspect' or 'check'");
        exit(2);
    };
    let Some(path) = path else {
        eprintln!("droidlinux apk {sub}: APK path is required");
        exit(2);
    };
    match sub {
        "inspect" => match inspect_apk(path) {
            Ok(info) => {
                if json {
                    match serde_json::to_string_pretty(&info) {
                        Ok(s) => println!("{s}"),
                        Err(e) => {
                            eprintln!("droidlinux apk inspect: serialize: {e}");
                            exit(1);
                        }
                    }
                } else {
                    print_apk_info(&info);
                }
                exit(0);
            }
            Err(e) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&e).unwrap_or_else(|_| e.to_string())
                    );
                }
                eprintln!("droidlinux apk inspect: {e}");
                exit(1);
            }
        },
        "check" => match preflight_apk(path) {
            Ok((_info, pf)) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&pf)
                            .unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}"))
                    );
                } else {
                    println!(
                        "install preflight OK: package={} version={:?}/{:?} min_sdk={:?} target_sdk={:?} launcher={:?} abi={:?} schemes=[{}] sha256={}",
                        pf.package_name,
                        pf.version_code,
                        pf.version_name,
                        pf.min_sdk,
                        pf.target_sdk,
                        pf.launcher_activity,
                        pf.selected_abi,
                        pf.signature_schemes.join(","),
                        pf.apk_sha256
                    );
                }
                exit(0);
            }
            Err(e) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&e).unwrap_or_else(|_| e.to_string())
                    );
                }
                eprintln!("droidlinux apk check: FAILED ({e})");
                exit(1);
            }
        },
        other => {
            eprintln!("droidlinux apk: unknown subcommand {other}");
            exit(2);
        }
    }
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

fn report_operation(label: &str, resp: ControlResponse) {
    if let Some(result) = &resp.result {
        if !result.output.is_empty() {
            print!("{}", result.output);
            if !result.output.ends_with('\n') {
                println!();
            }
        }
    }
    if resp.ok {
        if let Some(msg) = resp.message {
            println!("{msg}");
        }
    } else {
        eprintln!(
            "droidlinux {label}: {}",
            resp.error.unwrap_or_else(|| "request failed".into())
        );
    }
}

fn find_daemon_bin() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("DROIDLINUXD_BIN") {
        let p = PathBuf::from(value);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let exe = fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("droidlinuxd");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("droidlinuxd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn ensure_daemon_running(layout: &RuntimeLayout, config_path: &Path) -> Result<(), String> {
    if UnixStream::connect(layout.socket_path()).is_ok() {
        return Ok(());
    }
    let daemon = find_daemon_bin().ok_or_else(|| {
        "droidlinuxd is not running and could not be found next to droidlinux or in PATH"
            .to_string()
    })?;
    let mut cmd = Command::new(&daemon);
    cmd.arg("--config")
        .arg(config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("start {}: {e}", daemon.display()))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if UnixStream::connect(layout.socket_path()).is_ok() {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "droidlinuxd exited during startup ({status}); see its log for details"
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for droidlinuxd ({}) to create {}",
                daemon.display(),
                layout.socket_path().display()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn notify_desktop(summary: &str, body: &str, is_error: bool) {
    if std::io::stdin().is_terminal() || std::io::stdout().is_terminal() {
        return;
    }
    let mut cmd = Command::new("notify-send");
    cmd.arg("--app-name=Android-Linux");
    if is_error {
        cmd.arg("--urgency=critical");
    }
    cmd.arg(summary)
        .arg(body)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = cmd.spawn();
}

const GAPPS_ARCHIVE_NAME: &str = "LiteGapps-x86_64-17.0-20261204-official.zip";

fn find_install_script() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("DROIDLINUX_INSTALL_SCRIPT") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
        eprintln!(
            "droidlinux init: DROIDLINUX_INSTALL_SCRIPT is not a file: {}",
            path.display()
        );
        return None;
    }

    if let Ok(exe) = std::env::current_exe() {
        let exe = fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(bin_dir) = exe.parent() {
            // Repo checkout: target/{release,debug}/droidlinux -> scripts/install.sh.
            for ancestor in bin_dir.ancestors().take(5) {
                let candidate = ancestor.join("scripts").join("install.sh");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            // Installed prefix layout: <prefix>/bin/droidlinux -> <prefix>/share/droidlinux/install.sh.
            let candidate = bin_dir
                .join("..")
                .join("share")
                .join("droidlinux")
                .join("install.sh");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let system = PathBuf::from("/usr/share/droidlinux/install.sh");
    system.is_file().then_some(system)
}

fn resolve_path(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        return path;
    }
    match std::env::current_dir() {
        Ok(cwd) => cwd.join(path),
        Err(_) => path,
    }
}

fn discover_gapps_archive() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("LITEGAPPS_ARCHIVE") {
        if !value.is_empty() {
            return Some(resolve_path(PathBuf::from(value)));
        }
    }

    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(GAPPS_ARCHIVE_NAME));
    }
    if let Ok(exe) = std::env::current_exe() {
        let exe = fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(bin_dir) = exe.parent() {
            for ancestor in bin_dir.ancestors().take(5) {
                candidates.push(ancestor.join(GAPPS_ARCHIVE_NAME));
            }
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = None;
    let mut force = false;
    let mut gapps = false;
    let mut gapps_archive: Option<PathBuf> = None;
    let mut apksigner: Option<PathBuf> = None;
    let mut json = false;
    let mut keep_data = false;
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
            "--gapps" => gapps = true,
            "--gapps-archive" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                gapps_archive = Some(PathBuf::from(&args[i]));
            }
            "--apksigner" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                apksigner = Some(PathBuf::from(&args[i]));
            }
            "--json" => json = true,
            "--keep-data" | "-k" => keep_data = true,
            other if other.starts_with('-') => {
                eprintln!("droidlinux: unknown option {other}");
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
            println!("droidlinux {}", env!("CARGO_PKG_VERSION"));
        }
        "init" => {
            let bundle = bundle.unwrap_or_else(|| std::path::PathBuf::from("/opt/droidlinux/"));
            if config_path.exists() && !force {
                eprintln!(
                    "droidlinux init: {} already exists (use --force to overwrite)",
                    config_path.display()
                );
                exit(1);
            }
            let bundle_abs = resolve_path(bundle);

            let mut gapps_archive = gapps_archive.map(resolve_path);
            let want_gapps = gapps || gapps_archive.is_some();
            if want_gapps && gapps_archive.is_none() {
                gapps_archive = discover_gapps_archive();
            }
            if want_gapps {
                let Some(archive) = gapps_archive.as_ref() else {
                    eprintln!(
                        "droidlinux init: --gapps requires --gapps-archive PATH or LITEGAPPS_ARCHIVE"
                    );
                    exit(1);
                };
                if !archive.is_file() {
                    eprintln!(
                        "droidlinux init: GApps archive not found: {}",
                        archive.display()
                    );
                    exit(1);
                }
            }

            let Some(install_script) = find_install_script() else {
                eprintln!(
                    "droidlinux init: cannot find scripts/install.sh (searched repo checkout, prefix share directory and /usr/share/droidlinux)"
                );
                exit(1);
            };

            let mut cmd = std::process::Command::new("bash");
            cmd.arg(&install_script).env("PHASE2_BUNDLE", &bundle_abs);
            if want_gapps {
                cmd.arg("--gapps");
                if let Some(archive) = gapps_archive.as_ref() {
                    cmd.arg("--archive").arg(archive);
                }
            }
            if let Some(signer) = apksigner.as_ref() {
                cmd.arg("--apksigner").arg(resolve_path(signer.clone()));
            }
            match cmd.status() {
                Ok(status) if status.success() => {
                    println!("droidlinux init: bundle setup complete");
                }
                _ => {
                    eprintln!("droidlinux init: bundle setup failed");
                    exit(1);
                }
            }

            if let Some(parent) = config_path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    eprintln!("droidlinux init: create {}: {e}", parent.display());
                    exit(1);
                }
            }
            let text = render_default_config(&bundle_abs);
            if let Err(e) = fs::write(&config_path, text) {
                eprintln!("droidlinux init: write {}: {e}", config_path.display());
                exit(1);
            }
            println!("wrote {}", config_path.display());
        }
        "doctor" => {
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("droidlinux doctor: {e}");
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
                    eprintln!("droidlinux status: {e}");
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
                        "droidlinux status: {}",
                        resp.error.unwrap_or_else(|| "request failed".into())
                    );
                    exit(1);
                }
                Err(e) => {
                    eprintln!("droidlinux status: {e}");
                    exit(1);
                }
            }
        }
        "shutdown" => {
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("droidlinux shutdown: {e}");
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
                        "droidlinux shutdown: {}",
                        resp.error.unwrap_or_else(|| "request failed".into())
                    );
                    exit(1);
                }
                Err(e) => {
                    eprintln!("droidlinux shutdown: {e}");
                    exit(1);
                }
            }
        }
        "install" => {
            let Some(apk) = positional.get(1) else {
                eprintln!("droidlinux install: APK path is required");
                exit(2);
            };
            if positional.len() > 2 {
                eprintln!("droidlinux install: too many arguments");
                exit(2);
            }
            let apk_path = match fs::canonicalize(apk) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("droidlinux install: {apk}: {e}");
                    exit(1);
                }
            };
            let preflight = if PackageFormat::from_path(&apk_path) == PackageFormat::Apk {
                preflight_apk(&apk_path).map(|_| ())
            } else {
                preflight_package(&apk_path).map(|_| ())
            };
            if let Err(e) = preflight {
                eprintln!("droidlinux install: preflight failed: {e}");
                exit(1);
            }
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("droidlinux install: {e}");
                    exit(2);
                }
            };
            let layout = RuntimeLayout::from_config(&cfg);
            if let Err(e) = ensure_daemon_running(&layout, &config_path) {
                notify_desktop("Android app install failed", &e, true);
                eprintln!("droidlinux install: {e}");
                exit(1);
            }
            let request = ControlRequest::Install {
                apk_path: apk_path.display().to_string(),
            };
            match send_request(&layout, &request) {
                Ok(resp) => {
                    let ok = resp.ok;
                    let message = if ok {
                        resp.message
                            .clone()
                            .unwrap_or_else(|| "Installation complete".into())
                    } else {
                        resp.error
                            .clone()
                            .unwrap_or_else(|| "Installation failed".into())
                    };
                    report_operation("install", resp);
                    notify_desktop(
                        if ok {
                            "Android app installed"
                        } else {
                            "Android app install failed"
                        },
                        &message,
                        !ok,
                    );
                    if !ok {
                        exit(1);
                    }
                }
                Err(e) => {
                    notify_desktop("Android app install failed", &e, true);
                    eprintln!("droidlinux install: {e}");
                    exit(1);
                }
            }
        }
        "uninstall" => {
            let Some(package) = positional.get(1) else {
                eprintln!("droidlinux uninstall: package name is required");
                exit(2);
            };
            if positional.len() > 2 {
                eprintln!("droidlinux uninstall: too many arguments");
                exit(2);
            }
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("droidlinux uninstall: {e}");
                    exit(2);
                }
            };
            let layout = RuntimeLayout::from_config(&cfg);
            if let Err(e) = ensure_daemon_running(&layout, &config_path) {
                notify_desktop("Android app uninstall failed", &e, true);
                eprintln!("droidlinux uninstall: {e}");
                exit(1);
            }
            let request = ControlRequest::Uninstall {
                package: package.clone(),
                keep_data,
            };
            match send_request(&layout, &request) {
                Ok(resp) => {
                    let ok = resp.ok;
                    let message = if ok {
                        resp.message
                            .clone()
                            .unwrap_or_else(|| "Uninstallation complete".into())
                    } else {
                        resp.error
                            .clone()
                            .unwrap_or_else(|| "Uninstallation failed".into())
                    };
                    report_operation("uninstall", resp);
                    notify_desktop(
                        if ok {
                            "Android app uninstalled"
                        } else {
                            "Android app uninstall failed"
                        },
                        &message,
                        !ok,
                    );
                    if !ok {
                        exit(1);
                    }
                }
                Err(e) => {
                    notify_desktop("Android app uninstall failed", &e, true);
                    eprintln!("droidlinux uninstall: {e}");
                    exit(1);
                }
            }
        }
        "applications" => {
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("droidlinux applications: {e}");
                    exit(2);
                }
            };
            let layout = RuntimeLayout::from_config(&cfg);
            if let Err(e) = ensure_daemon_running(&layout, &config_path) {
                eprintln!("droidlinux applications: {e}");
                exit(1);
            }
            let request = ControlRequest::ListApps;
            match send_request(&layout, &request) {
                Ok(resp) => {
                    if let Some(m) = resp.message {
                        print!("{m}");
                    }
                    if !resp.ok {
                        exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("droidlinux applications: {e}");
                    exit(1);
                }
            }
        }
        "launch" => {
            let Some(package) = positional.get(1) else {
                eprintln!("droidlinux launch: package name is required");
                exit(2);
            };
            if positional.len() > 3 {
                eprintln!("droidlinux launch: too many arguments");
                exit(2);
            }
            let activity = positional.get(2).cloned();
            let cfg = match ResolvedConfig::load(&config_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("droidlinux launch: {e}");
                    exit(2);
                }
            };
            let layout = RuntimeLayout::from_config(&cfg);
            if let Err(e) = ensure_daemon_running(&layout, &config_path) {
                eprintln!("droidlinux launch: {e}");
                exit(1);
            }
            let request = ControlRequest::Launch {
                package: package.clone(),
                activity,
            };
            match send_request(&layout, &request) {
                Ok(resp) => {
                    let ok = resp.ok;
                    report_operation("launch", resp);
                    if !ok {
                        exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("droidlinux launch: {e}");
                    exit(1);
                }
            }
        }
        "apk" => {
            let sub = positional.get(1).map(|s| s.as_str());
            let path = positional.get(2).map(PathBuf::from);
            cmd_apk(sub, path.as_ref(), json);
        }
        other => {
            let _ = config::default_config_path();
            eprintln!("droidlinux: unknown command {other}");
            usage();
        }
    }
}
