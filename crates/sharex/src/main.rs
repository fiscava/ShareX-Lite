//! ShareX-Lite entry point.
//!
//! Usage:
//!   sharex [-portable|-p] [-sandbox] [-silent] [-<Job>]   Start ShareX-Lite; `-RectangleRegion`, `-PrintScreen`, ... run a job.
//!   sharex --image-editor [FILE]                           Open the standalone Annotation Editor.
//!   sharex instance list|add|duplicate|rename|remove ...   Manage named destination instances.
//!   sharex route list|set|remove|explain|migrate ...       Manage, explain, or migrate file type routes.
//!   sharex upload [--as-file] [--explain] [--instance X] F Upload a file or explain its route without uploading.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod cli_routes;

use sharex_ipc::{self as single_instance, sys};
#[cfg(test)]
use sharex_nsh::hotkeys::validate_forwarded as validate_nsh_forwarded;
use sharex_nsh::state::LaunchOptions;
use std::path::PathBuf;

enum Command {
    /// Standalone Annotation Editor (`--image-editor` / `-image-editor`).
    ImageEditor(Option<PathBuf>),
    App(Box<LaunchOptions>),
}

fn parse_args() -> Command {
    parse_args_from(std::env::args().skip(1).collect())
}

fn parse_args_from(args: Vec<String>) -> Command {
    let (args, _) = take_restart_after(args);
    let mut name_follows = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let is_param = std::mem::take(&mut name_follows);
        if is_param || !arg.starts_with(['-', '/']) {
            continue;
        }
        let name = arg.trim_start_matches(['-', '/']);
        if name.eq_ignore_ascii_case("task") || name.eq_ignore_ascii_case("workflow") {
            name_follows = true;
            continue;
        }
        if name.eq_ignore_ascii_case("image-editor") {
            return Command::ImageEditor(iter.next().map(PathBuf::from));
        }
    }
    let args: Vec<String> = args
        .into_iter()
        .map(|a| if a == "--region" { "-RectangleRegion".to_string() } else { a })
        .collect();
    Command::App(Box::new(LaunchOptions::parse(args)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EarlyExit {
    Help,
    Version,
}

fn is_leading_start_option(arg: &str) -> bool {
    let Some(name) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-')).or_else(|| arg.strip_prefix('/')) else {
        return false;
    };
    name.eq_ignore_ascii_case("portable")
        || name.eq_ignore_ascii_case("p")
        || name.eq_ignore_ascii_case("sandbox")
        || name.eq_ignore_ascii_case("silent")
}

fn is_help_request(arg: &str) -> bool {
    matches!(arg, "--help" | "-help" | "-h" | "-?" | "/?" | "/h" | "/help" | "help")
}

fn is_version_request(arg: &str) -> bool {
    matches!(arg, "--version" | "-version" | "-V" | "/version")
}

fn early_exit(args: &[String]) -> Option<EarlyExit> {
    let idx = args.iter().position(|a| !is_leading_start_option(a))?;
    let rest = &args[idx..];
    let first = rest[0].as_str();
    if is_help_request(first) {
        return Some(EarlyExit::Help);
    }
    if is_version_request(first) {
        return Some(EarlyExit::Version);
    }
    if matches!(first, "instance" | "route" | "upload") && rest.get(1).is_some_and(|next| is_help_request(next)) {
        return Some(EarlyExit::Help);
    }
    None
}

fn usage_text() -> String {
    format!(
        "\
ShareX-Lite: screen capture, screen recording, annotation, and file sharing.

Usage:
  sharex [OPTIONS] [-<Job>|FILE...]
  sharex -ImageEditor [FILE]
  sharex <SUBCOMMAND> ...

Options:
  -portable, -p           Store settings next to the executable (ShareX/ folder)
  -sandbox                Read settings without writing back
  -silent                 Start in the tray without opening the main window
  -multi                  Allow another ShareX instance for the same folder
  -ImageEditor [FILE]     Open only the standalone Annotation Editor
  -RectangleRegion        Start region capture (`--region` is an alias)
  -PrintScreen            Capture the entire desktop
  --diagnose              Print session profile and backend plan
  --export-profile        Print session profile JSON for tests
  -h, --help              Print this help and exit
  -V, --version           Print the version and exit

Subcommands:
{}
",
        cli_routes::usage_text()
    )
}

const RESTART_AFTER: &str = "restart-after";

fn is_restart_after(arg: &str) -> bool {
    arg.trim_start_matches(['-', '/']).eq_ignore_ascii_case(RESTART_AFTER) && (arg.starts_with('-') || arg.starts_with('/'))
}

fn take_restart_after(args: Vec<String>) -> (Vec<String>, Option<u32>) {
    let mut out = Vec::with_capacity(args.len());
    let mut pid = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if is_restart_after(&arg) {
            pid = iter.next().and_then(|p| p.parse().ok());
        } else {
            out.push(arg);
        }
    }
    (out, pid)
}

fn main() -> std::process::ExitCode {
    sharex_core::sys::restrict_dll_search_path();
    sharex_capture::profile::process_started();
    sharex_core::debug_log::log_panics();
    let (raw_args, restart_after) = take_restart_after(std::env::args().skip(1).collect());
    if let Some(pid) = restart_after {
        sys::wait_for_exit(pid, std::time::Duration::from_secs(10));
    }
    if let Some(exit) = early_exit(&raw_args) {
        attach_parent_console();
        match exit {
            EarlyExit::Help => println!("{}", usage_text()),
            EarlyExit::Version => println!("sharex {}", env!("CARGO_PKG_VERSION")),
        }
        return std::process::ExitCode::SUCCESS;
    }
    attach_parent_console();
    if diagnose() {
        return std::process::ExitCode::SUCCESS;
    }
    if let Some(code) = cli_routes::try_run(&raw_args) {
        return std::process::ExitCode::from(code as u8);
    }
    init_logger();
    let command = parse_args();

    let (opts, listener) = match command {
        Command::ImageEditor(path) => (
            LaunchOptions {
                editor_only: Some(path),
                multi: true,
                ..LaunchOptions::parse(raw_args.clone())
            },
            None,
        ),
        Command::App(options) => {
            sys::hold_app_mutex();
            let detected = sharex_core::AppPaths::detect_startup(&raw_args);
            for err in &detected.errors {
                eprintln!("{}: {}", err.caption(), err.message());
            }
            let Some(listener) = claim_single_instance(&detected.paths, &options) else {
                return std::process::ExitCode::SUCCESS;
            };
            (*options, listener)
        }
    };

    let code = sharex_nsh::run_app(opts, listener);
    log::info!("ShareX-Lite closed.");
    code
}

#[cfg(test)]
fn validate_forwarded(args: &[String]) -> Result<(), String> {
    if early_exit(args).is_some() {
        return Err("that command runs on its own, not in a running ShareX".to_string());
    }
    validate_nsh_forwarded(args)
}

fn claim_single_instance(paths: &sharex_core::AppPaths, options: &LaunchOptions) -> Option<Option<sys::Listener>> {
    if options.multi {
        return Some(None);
    }
    let location = match single_instance::location_for(&paths.personal_folder, paths.sandbox) {
        Ok(location) => location,
        Err(e) => {
            log::warn!("single instance is off: {e}");
            return Some(None);
        }
    };
    let args = single_instance::strip_location_flags(&options.args);
    let forwarded = match std::env::current_dir() {
        Ok(cwd) => single_instance::absolutize_paths(&args, &cwd),
        Err(_) => args,
    };
    let activation_token = activation_token_to_forward();
    match single_instance::acquire(&location, &forwarded, activation_token.as_deref()) {
        Ok(single_instance::Outcome::First(listener)) => Some(Some(listener)),
        Ok(single_instance::Outcome::Forwarded) => {
            log::info!("ShareX is already running: the arguments went to it");
            drop_activation_token_from_env();
            None
        }
        Err(single_instance::Error::Unavailable(e)) => {
            log::warn!("single instance is off: {e}");
            Some(None)
        }
        Err(single_instance::Error::Failed(e)) => {
            eprintln!("sharex: {e}");
            std::process::exit(1);
        }
    }
}

const XDG_ACTIVATION_TOKEN: &str = "XDG_ACTIVATION_TOKEN";

fn activation_token_to_forward() -> Option<String> {
    if cfg!(not(all(unix, not(target_os = "macos")))) {
        return None;
    }
    single_instance::activation_token_from_env(std::env::var_os(XDG_ACTIVATION_TOKEN))
}

fn drop_activation_token_from_env() {
    if cfg!(all(unix, not(target_os = "macos"))) && std::env::var_os(XDG_ACTIVATION_TOKEN).is_some() {
        // SAFETY: called before multi-threaded UI startup.
        unsafe { std::env::remove_var(XDG_ACTIVATION_TOKEN) };
    }
}

fn guard_record(target: &str, level: log::Level, message: &str) -> Option<String> {
    let is_libwayshot = target == "libwayshot_xcap"
        || target.starts_with("libwayshot_xcap::")
        || target == "libwayshot"
        || target.starts_with("libwayshot::");
    if is_libwayshot
        && matches!(level, log::Level::Error | log::Level::Warn)
        && matches!(
            message,
            "Ignoring a wl_output with version < 4." | "Ignoring a wl_output with version < 4" | "No suitable frame format found"
        )
    {
        return None;
    }
    let (prefix, line) = match message.find("OUT: ") {
        Some(i) if message[..i].trim_start_matches(|c: char| c.is_ascii_uppercase() || c == ' ').is_empty() => message.split_at(i + 5),
        _ => ("", message),
    };
    for command in ["PASS ", "ACCT "] {
        if line.trim_start().to_ascii_uppercase().starts_with(command) {
            return Some(format!("{prefix}{command}***"));
        }
    }
    Some(message.to_string())
}

/// The log filter without a `RUST_LOG`: information and up, but only warnings and errors from the Linux desktop crates,
/// which log every D-Bus call and every capture step at info. `tracing` gives a span without fields the target
/// `tracing::span` in place of its crate. `RUST_LOG=info` shows them all again.
const DEFAULT_LOG_FILTER: &str = "info,zbus=warn,libwayshot_xcap=warn,tracing::span=warn";

fn init_logger() {
    struct Logger(env_logger::Logger);
    impl log::Log for Logger {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            self.0.enabled(metadata)
        }
        fn log(&self, record: &log::Record) {
            if !self.0.matches(record) {
                return;
            }
            let message = record.args().to_string();
            match guard_record(record.target(), record.level(), &message) {
                None => {}
                Some(text) if text == message => {
                    self.0.log(record);
                    sharex_core::debug_log::write_line(&sharex_core::debug_log::record_message(record));
                }
                Some(text) => {
                    let args = format_args!("{text}");
                    let safe = log::Record::builder().args(args).level(record.level()).target(record.target()).build();
                    self.0.log(&safe);
                    sharex_core::debug_log::write_line(&sharex_core::debug_log::record_message(&safe));
                }
            }
        }
        fn flush(&self) {
            self.0.flush();
        }
    }
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(DEFAULT_LOG_FILTER));
    let console = builder.build();
    log::set_max_level(console.filter());
    if let Err(e) = log::set_boxed_logger(Box::new(Logger(console))) {
        eprintln!("cannot start logging: {e}");
    }
}

fn diagnose() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    if !has("--diagnose") {
        return false;
    }
    if has("--export-profile") {
        let doc = serde_json::json!({ "environment": sharex_session::Environment::from_process(), "expect": {} });
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        return true;
    }
    let profile = sharex_session::SessionProfile::detect();
    let plan = sharex_session::plan(&profile, &sharex_session::Overrides::from_process());
    println!("OS:          {:?}", profile.os);
    println!("Session:     {:?}", profile.session_type);
    println!("Compositor:  {} (desktop: {:?})", profile.compositor.name(), profile.desktop);
    println!("Sandbox:     {:?}", profile.sandbox);
    println!("Distro:      {} {}", profile.distro.id, profile.distro.version_id);
    match &profile.wayland_globals {
        Some(g) => println!("Globals:     {} offered", g.len()),
        None => println!("Globals:     not probed yet (every rung stays in the plan until it is)"),
    }
    println!("\nBackend plan, first choice first:");
    for (feature, rungs) in &plan.rungs {
        let names: Vec<_> = rungs.iter().map(|b| b.name()).collect();
        println!("  {:<14}{}", format!("{feature:?}"), names.join(" > "));
    }
    for note in &plan.notes {
        println!("note: {note}");
    }
    true
}

#[cfg(target_os = "windows")]
fn attach_parent_console() {
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console() {}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_string()).collect()
    }

    #[test]
    fn restart_after_is_taken_out_of_the_arguments() {
        let (rest, pid) = take_restart_after(s(&["-portable", "-silent", "-restart-after", "1234", "-RectangleRegion"]));
        assert_eq!(rest, s(&["-portable", "-silent", "-RectangleRegion"]));
        assert_eq!(pid, Some(1234));
        let (rest, pid) = take_restart_after(s(&["--Restart-After", "x", "file.png"]));
        assert_eq!((rest, pid), (s(&["file.png"]), None));
        assert_eq!(take_restart_after(s(&["restart-after", "5"])).1, None);
    }

    #[test]
    fn password_lines_and_libwayshot_noise_are_filtered() {
        assert_eq!(guard_record("other", Level::Debug, "CC OUT: PASS hunter2").as_deref(), Some("CC OUT: PASS ***"));
        assert_eq!(guard_record("other", Level::Info, "PASS hunter2").as_deref(), Some("PASS ***"));
        assert_eq!(guard_record("other", Level::Info, "acct hunter2").as_deref(), Some("ACCT ***"));
        assert_eq!(guard_record("other", Level::Info, "Passing the test").as_deref(), Some("Passing the test"));
        assert_eq!(guard_record("libwayshot_xcap::dispatch", Level::Error, "Ignoring a wl_output with version < 4."), None);
        assert_eq!(guard_record("libwayshot_xcap", Level::Error, "No suitable frame format found"), None);
        assert_eq!(guard_record("sharex_capture", Level::Error, "No suitable frame format found").as_deref(), Some("No suitable frame format found"));
    }

    #[test]
    fn a_running_instance_refuses_startup_options_and_standalone_commands() {
        for args in [
            &["-multi"][..],
            &["-m"],
            &["/multi"],
            &["-portable"],
            &["--sandbox"],
            &["---sandbox"],
            &["/sandbox"],
            &["-nohotkeys"],
            &["-p", "-RectangleRegion"],
            &["--diagnose"],
            &["--help"],
            &["-V"],
            &["instance", "list"],
            &["route", "list"],
            &["upload", "a.png"],
            &["-silent", "upload", "a.png"],
            &["-s", "upload", "a.png"],
            &["/s", "upload", "a.png"],
        ] {
            assert!(crate::validate_forwarded(&s(args)).is_err(), "args: {args:?}");
        }
        for args in [
            &[][..],
            &["-RectangleRegion"],
            &["-silent"],
            &["-task", "My task", "a.png"],
            &["-task", "upload", "a.png"],
            &["-ImageEditor", "a.png"],
            &["a.png", "upload.png"],
            &["-PrintScreen"],
        ] {
            assert!(crate::validate_forwarded(&s(args)).is_ok(), "args: {args:?}");
        }
    }

    #[test]
    fn the_parameter_of_a_switch_is_not_a_command_line_verb() {
        assert_eq!(cli_routes::try_run(&s(&["-task", "upload", "a.png"])), None);
        assert_eq!(cli_routes::try_run(&s(&["-task", "route"])), None);
        assert_eq!(cli_routes::verb_index(&s(&["/portable", "upload", "a.png"])), Some(1));
        assert_eq!(cli_routes::verb_index(&s(&["-p", "/sandbox", "route"])), Some(2));
        assert!(matches!(parse_args_from(s(&["-task", "image-editor"])), Command::App(_)));
        assert!(matches!(parse_args_from(s(&["image-editor"])), Command::App(_)));
        assert!(matches!(parse_args_from(s(&["-image-editor", "a.png"])), Command::ImageEditor(Some(_))));
    }

    #[test]
    fn help_requests_trigger_help() {
        for args in [
            &["--help"][..],
            &["-h"],
            &["-help"],
            &["-?"],
            &["/?"],
            &["/h"],
            &["/help"],
            &["help"],
            &["-portable", "--help"],
            &["-sandbox", "-p", "-h"],
            &["--PORTABLE", "/silent", "-help"],
            &["upload", "--help"],
            &["route", "-h"],
            &["instance", "help"],
            &["-portable", "upload", "-h"],
        ] {
            assert_eq!(early_exit(&s(args)), Some(EarlyExit::Help), "args: {args:?}");
        }
    }

    #[test]
    fn version_requests_trigger_version() {
        for args in [
            &["--version"][..],
            &["-V"],
            &["-version"],
            &["/version"],
            &["-portable", "--version"],
            &["--sandbox", "/P", "-V"],
        ] {
            assert_eq!(early_exit(&s(args)), Some(EarlyExit::Version), "args: {args:?}");
        }
    }

    #[test]
    fn non_early_exit_arguments_return_none() {
        for args in [
            &[][..],
            &["-v"],
            &["-portable"],
            &["-ImageEditor", "-h"],
            &["-ImageEditor", "/h"],
            &["-ImageEditor", "-V"],
            &["route", "explain", "/h"],
            &["instance", "rename", "x", "-h"],
            &["instance", "add", "Imgur", "-V"],
            &["-task", "upload", "--help"],
            &["upload", "help.txt"],
            &["upload", "-h.png"],
            &["route", "set", "png", "help"],
            &["-portable", "-RectangleRegion"],
            &["route", "list"],
        ] {
            assert_eq!(early_exit(&s(args)), None, "args: {args:?}");
        }
    }

    #[test]
    fn usage_text_preserves_indentation_and_reuses_cli_routes() {
        let text = usage_text();
        assert!(text.contains(&cli_routes::usage_text()));
        assert!(text.contains("-RectangleRegion"));
        assert!(text.contains("-PrintScreen"));
    }
}
