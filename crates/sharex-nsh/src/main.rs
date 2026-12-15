//! Runs ShareX-Lite's Native Shell app directly on the machine's native backend.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use sharex_ipc as single_instance;
use sharex_nsh::state;

fn main() -> std::process::ExitCode {
    env_logger::init();
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let opts = state::LaunchOptions::parse(raw_args.clone());
    let detected = sharex_core::AppPaths::detect_startup(&raw_args);
    let mut listener = None;

    if !opts.multi && opts.editor_only.is_none() {
        if let Ok(location) = single_instance::location_for(&detected.paths.personal_folder, detected.paths.sandbox) {
            let stripped = single_instance::strip_location_flags(&raw_args);
            let forwarded = match std::env::current_dir() {
                Ok(cwd) => single_instance::absolutize_paths(&stripped, &cwd),
                Err(_) => stripped,
            };
            match single_instance::acquire(&location, &forwarded, None) {
                Ok(single_instance::Outcome::First(l)) => listener = Some(l),
                Ok(single_instance::Outcome::Forwarded) => return std::process::ExitCode::SUCCESS,
                Err(_) => log::warn!("single-instance IPC unavailable; continuing standalone"),
            }
        }
    }

    sharex_nsh::run_app(opts, listener)
}
