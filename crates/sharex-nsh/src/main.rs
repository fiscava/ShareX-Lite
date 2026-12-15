//! Runs ShareX-Lite's Native Shell app on the machine's native backend.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

use sharex_ipc as single_instance;
use sharex_nsh::{hotkeys, state};
use std::sync::Arc;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> std::process::ExitCode {
    env_logger::init();
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let opts = state::LaunchOptions::parse(raw_args.clone());
    state::set_launch_options(opts.clone());

    let detected = sharex_core::AppPaths::detect_startup(&raw_args);
    let mut _ipc_cleanup = None;
    if !opts.multi {
        if let Ok(location) = single_instance::location_for(&detected.paths.personal_folder, detected.paths.sandbox) {
            let stripped = single_instance::strip_location_flags(&raw_args);
            let forwarded = match std::env::current_dir() {
                Ok(cwd) => single_instance::absolutize_paths(&stripped, &cwd),
                Err(_) => stripped,
            };
            match single_instance::acquire(&location, &forwarded, None) {
                Ok(single_instance::Outcome::First(listener)) => {
                    _ipc_cleanup = Some(listener.cleanup());
                    let ctrl = state::init_controller();
                    single_instance::serve(
                        listener,
                        Arc::new(move |req: single_instance::Request| {
                            hotkeys::handle_ipc_args(req.args, &ctrl);
                            Ok(())
                        }),
                    );
                }
                Ok(single_instance::Outcome::Forwarded) => {
                    return std::process::ExitCode::SUCCESS;
                }
                Err(_) => {
                    log::warn!("single-instance IPC unavailable; continuing standalone");
                }
            }
        }
    }

    let _ = state::init_controller();

    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<sharex_nsh::App>()),
        platform::AppOptions {
            title: sharex_nsh::APP_TITLE.to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: sharex_nsh::APP_ID.to_owned(),
            size: (980, 660),
            ..Default::default()
        },
    )
    .into()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run this binary on macOS, Windows or Linux.");
