slint::include_modules!();

use crate::installer;
use slint::{ModelRc, SharedString, VecModel};
use std::path::{Path, PathBuf};
use std::process::Command;

fn to_model(items: &[String]) -> ModelRc<SharedString> {
    let values: Vec<SharedString> = items
        .iter()
        .map(|s| SharedString::from(s.as_str()))
        .collect();
    ModelRc::new(VecModel::from(values))
}

fn pick_file(title: &str, filter: &str) -> Option<PathBuf> {
    for (program, args) in [
        ("zenity", vec!["--file-selection", "--title", title]),
        ("kdialog", vec!["--getopenfilename", ".", filter]),
    ] {
        let mut cmd = Command::new(program);
        for arg in &args {
            cmd.arg(arg);
        }
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !path.is_empty() {
                    return Some(PathBuf::from(path));
                }
            }
            return None;
        }
    }
    None
}

fn hardware_selection(index: i32) -> (bool, Option<String>) {
    let gpus = installer::detect_gpu_selectors();
    match index {
        0 => (false, None),
        1 => (true, gpus.first().cloned()),
        2 => (true, gpus.get(1).cloned()),
        3 => (true, gpus.get(2).cloned()),
        _ => (true, None),
    }
}

fn refresh_installed(ui: &AppWindow, config_path: &Path) {
    let state = installer::installed_state(config_path);
    ui.set_installed(state.installed);
    ui.set_gapps_installed(state.installed && state.gapps);
    ui.set_page(if state.installed { 1 } else { 0 });
    if state.installed {
        let tag = state.source_tag.clone().unwrap_or_default();
        let build = state.source_build.clone().unwrap_or_default();
        let gapps = if state.gapps { " + GApps" } else { "" };
        ui.set_installed_tag(SharedString::from(format!(
            "Android image {tag} ({build}){gapps}"
        )));
        let apps = installer::list_user_apps(config_path).unwrap_or_default();
        ui.set_apps(to_model(&apps));
        let leftovers = installer::leftover_data_apps(config_path).unwrap_or_default();
        ui.set_leftovers(to_model(&leftovers));
    } else {
        ui.set_installed_tag(SharedString::from("Android is not installed"));
        ui.set_apps(to_model(&[]));
        ui.set_leftovers(to_model(&[]));
    }
    ui.set_error_text(SharedString::from(""));
}

fn set_busy_progress(weak: &slint::Weak<AppWindow>, status: String, progress: f32, detail: String) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_busy(true);
            ui.set_status(SharedString::from(status));
            ui.set_progress(progress);
            ui.set_detail(SharedString::from(detail));
        }
    });
}

fn finish(weak: &slint::Weak<AppWindow>, result: Result<String, String>) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_busy(false);
            ui.set_progress(0.0);
            match result {
                Ok(message) => {
                    ui.set_status(SharedString::from(message.clone()));
                    ui.set_detail(SharedString::from(message));
                    ui.set_error_text(SharedString::from(""));
                }
                Err(error) => {
                    ui.set_status(SharedString::from("Failed"));
                    ui.set_detail(SharedString::from(error.clone()));
                    ui.set_error_text(SharedString::from(error));
                }
            }
        }
    });
}

fn refresh_releases(ui: &slint::Weak<AppWindow>) {
    let weak = ui.clone();
    std::thread::spawn(move || {
        let result = installer::fetch_releases();
        let weak2 = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = weak2.upgrade() {
                match result {
                    Ok(releases) => {
                        let labels: Vec<String> = releases.iter().map(|r| r.label()).collect();
                        app.set_releases(to_model(&labels));
                        app.set_release_index(0);
                        app.set_error_text(SharedString::from(""));
                    }
                    Err(error) => {
                        app.set_error_text(SharedString::from(format!(
                            "Could not load GitHub releases: {error}"
                        )));
                    }
                }
            }
        });
    });
}

pub fn run() -> Result<(), String> {
    let window = AppWindow::new().map_err(|e| format!("create Slint window: {e}"))?;
    let config_path = installer::default_config();
    refresh_installed(&window, &config_path);
    let weak = window.as_weak();
    refresh_releases(&weak);

    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_refresh(move || {
            if let Some(ui) = weak.upgrade() {
                let installed = ui.get_installed();
                ui.set_error_text(SharedString::from(""));
                if installed {
                    refresh_installed(&ui, &config_path);
                } else {
                    refresh_releases(&weak);
                }
            }
        });
    }
    {
        let weak = weak.clone();
        window.on_choose_local_image(move || {
            if let Some(path) = pick_file(
                "Select DroidLayer Android image",
                "*.tar.gz *.tgz *.tar",
            ) {
                if let Some(ui) = weak.upgrade() {
                    ui.set_local_image(SharedString::from(path.display().to_string()));
                    ui.set_local_image_mode(true);
                }
            } else if let Some(ui) = weak.upgrade() {
                ui.set_error_text(SharedString::from(
                    "No file selected (install zenity or kdialog for file dialogs, or type the path).",
                ));
            }
        });
    }
    {
        let weak = weak.clone();
        window.on_choose_gapps(move || {
            if let Some(path) = pick_file("Select LiteGapps archive", "*.zip") {
                if let Some(ui) = weak.upgrade() {
                    ui.set_gapps_path(SharedString::from(path.display().to_string()));
                    ui.set_gapps_enabled(true);
                }
            } else if let Some(ui) = weak.upgrade() {
                ui.set_error_text(SharedString::from(
                    "No GApps archive selected (type the path manually if no dialog is available).",
                ));
            }
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_install(move || {
            let Some(ui) = weak.upgrade() else { return };
            let local_mode = ui.get_local_image_mode();
            let local_path = PathBuf::from(ui.get_local_image().to_string());
            let releases = ui.get_releases();
            let release_index = ui.get_release_index() as usize;
            let hardware = ui.get_hardware_index();
            let gapps_enabled = ui.get_gapps_enabled();
            let gapps_path = PathBuf::from(ui.get_gapps_path().to_string());
            let weak_for_thread = weak.clone();
            let config_path = config_path.clone();
            ui.set_busy(true);
            ui.set_progress(0.0);
            ui.set_status(SharedString::from("Preparing installation"));
            ui.set_detail(SharedString::from(""));
            ui.set_error_text(SharedString::from(""));
            let releases_snapshot = releases.clone();
            std::thread::spawn(move || {
                let mut opts = installer::InstallOptions {
                    gapps_archive: if gapps_enabled {
                        Some(gapps_path)
                    } else {
                        None
                    },
                    ..Default::default()
                };
                let (graphics_enabled, gpu_selector) = hardware_selection(hardware);
                opts.graphics_enabled = graphics_enabled;
                opts.gpu_selector = gpu_selector;
                opts.force_config = true;
                let mut progress = |msg: &str, frac: f32| {
                    set_busy_progress(&weak_for_thread, msg.to_string(), frac, msg.to_string());
                };
                let result = if local_mode {
                    if !local_path.is_file() && !local_path.is_dir() {
                        Err(format!("Local image not found: {}", local_path.display()))
                    } else {
                        installer::install_image_archive(
                            &local_path,
                            &config_path,
                            &opts,
                            &mut progress,
                        )
                        .map(|r| {
                            format!(
                                "Installed Android image {} ({}). SHA-256: {}",
                                r.source_tag, r.source_build, r.sha256
                            )
                        })
                    }
                } else {
                    match installer::fetch_releases() {
                        Ok(releases) => {
                            match releases.get(release_index).or_else(|| releases.first()) {
                                Some(release) => installer::install_release_image(
                                    release,
                                    &config_path,
                                    &opts,
                                    &mut progress,
                                )
                                .map(|r| {
                                    format!(
                                        "Installed Android image {} ({}). SHA-256: {}",
                                        r.source_tag, r.source_build, r.sha256
                                    )
                                }),
                                None => Err("No release image is available".into()),
                            }
                        }
                        Err(e) => Err(e),
                    }
                };
                let _ = releases_snapshot;
                if let Some(ui) = weak_for_thread.upgrade() {
                    refresh_installed(&ui, &config_path);
                }
                finish(&weak_for_thread, result);
            });
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_check_updates(move || {
            let Some(ui) = weak.upgrade() else { return };
            let current = installer::installed_state(&config_path)
                .source_tag
                .unwrap_or_default();
            let weak2 = weak.clone();
            ui.set_update_status(SharedString::from("Checking GitHub releases..."));
            std::thread::spawn(move || {
                let result = installer::fetch_releases();
                let weak3 = weak2.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak3.upgrade() {
                        match result {
                            Ok(releases) => {
                                let latest =
                                    releases.first().map(|r| r.tag.clone()).unwrap_or_default();
                                if latest.is_empty() {
                                    app.set_update_status(SharedString::from(
                                        "No release images found",
                                    ));
                                } else if latest == current {
                                    app.set_update_status(SharedString::from("Up to date"));
                                } else {
                                    app.set_update_status(SharedString::from(format!(
                                        "Update available: {latest} (installed: {})",
                                        if current.is_empty() {
                                            "unknown"
                                        } else {
                                            &current
                                        }
                                    )));
                                }
                            }
                            Err(error) => {
                                app.set_update_status(SharedString::from(format!(
                                    "Update check failed: {error}"
                                )));
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_update_image(move || {
            let Some(ui) = weak.upgrade() else { return };
            let hardware = ui.get_hardware_index();
            let gapps_enabled = ui.get_gapps_enabled();
            let gapps_path = PathBuf::from(ui.get_gapps_path().to_string());
            let weak2 = weak.clone();
            let config_path = config_path.clone();
            ui.set_busy(true);
            ui.set_progress(0.0);
            ui.set_status(SharedString::from("Checking for Android image update"));
            ui.set_error_text(SharedString::from(""));
            std::thread::spawn(move || {
                let result = (|| -> Result<String, String> {
                    let releases = installer::fetch_releases()?;
                    let release = releases.first().ok_or("No release image is available")?;
                    let mut opts = installer::InstallOptions::default();
                    let (graphics_enabled, gpu_selector) = hardware_selection(hardware);
                    opts.graphics_enabled = graphics_enabled;
                    opts.gpu_selector = gpu_selector;
                    if gapps_enabled && gapps_path.is_file() {
                        opts.gapps_archive = Some(gapps_path);
                    }
                    let mut progress = |msg: &str, frac: f32| {
                        set_busy_progress(&weak2, msg.to_string(), frac, msg.to_string());
                    };
                    let report = installer::install_release_image(
                        release,
                        &config_path,
                        &opts,
                        &mut progress,
                    )?;
                    Ok(format!(
                        "Updated to Android image {} ({}). SHA-256: {}",
                        report.source_tag, report.source_build, report.sha256
                    ))
                })();
                if let Some(ui) = weak2.upgrade() {
                    refresh_installed(&ui, &config_path);
                    ui.set_update_status(SharedString::from("Up to date"));
                }
                finish(&weak2, result);
            });
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_register_device(move || {
            let Some(ui) = weak.upgrade() else { return };
            let weak = weak.clone();
            let config_path = config_path.clone();
            ui.set_busy(true);
            ui.set_progress(0.0);
            ui.set_status(SharedString::from(
                "Reading Google Services Framework ID from Android...",
            ));
            ui.set_detail(SharedString::from(""));
            ui.set_error_text(SharedString::from(""));
            std::thread::spawn(move || {
                let result = installer::register_device(&config_path);
                finish(&weak, result);
            });
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_launch_app(move |package| {
            let weak = weak.clone();
            let config_path = config_path.clone();
            let package = package.to_string();
            std::thread::spawn(move || {
                let result = installer::launch_app(&config_path, &package);
                finish(&weak, result);
            });
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_uninstall_app(move |package, keep_data| {
            let weak = weak.clone();
            let config_path = config_path.clone();
            let package = package.to_string();
            std::thread::spawn(move || {
                let result = installer::uninstall_app(&config_path, &package, keep_data);
                if let Some(ui) = weak.upgrade() {
                    refresh_installed(&ui, &config_path);
                }
                finish(&weak, result);
            });
        });
    }
    {
        let weak = weak.clone();
        let config_path = config_path.clone();
        window.on_delete_leftover(move |package| {
            let weak = weak.clone();
            let config_path = config_path.clone();
            let package = package.to_string();
            std::thread::spawn(move || {
                let result = installer::delete_leftover_data(&config_path, &package)
                    .map(|_| format!("Deleted leftover data for {package}"));
                if let Some(ui) = weak.upgrade() {
                    refresh_installed(&ui, &config_path);
                }
                finish(&weak, result);
            });
        });
    }
    window.on_execute_patches(|| {});

    window.run().map_err(|e| format!("run Slint window: {e}"))
}
