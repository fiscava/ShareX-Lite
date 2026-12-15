//! Core ShareX-Lite application state, settings persistence, and reactive NSH signals.

use crate::thumbs::ThumbStore;
use nsh_core::{element::ImageSrc, prelude::*};
use sharex_annotate::EditorTool;
use sharex_capture::PixelRect;
use sharex_core::AppPaths;
use sharex_core::enums::HotkeyType;
use sharex_core::input_key::HotkeyInfo;
use sharex_core::settings::{
    self, ApplicationConfig, HotkeysConfig, TaskSettings,
};
use sharex_history::{History, HistoryQuery, MediaFilter, TimelineEntry, TimelineId, UnifiedTimeline};
use sharex_uploaders::{RouteStore, UploadersConfig, secrets::PlatformSecretStore};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Poll, Waker};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HotkeyRegStatus {
    #[default]
    NotConfigured,
    Registered,
    Failed,
    WaylandManual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    ThumbnailGrid,
    ListPreview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub title: String,
    pub subtitle: String,
    pub file_path: Option<PathBuf>,
    pub url: Option<String>,
    pub timeline_id: Option<TimelineId>,
}

/// Startup options parsed from process arguments (`-portable`, `-sandbox`, `-silent`, `-multi`, job flags).
#[derive(Clone, Debug, Default)]
pub struct LaunchOptions {
    pub args: Vec<String>,
    pub portable: bool,
    pub sandbox: bool,
    pub silent: bool,
    pub multi: bool,
    pub no_hotkeys: bool,
    pub allow_custom_config: bool,
    pub no_tray: bool,
    pub initial_job: Option<HotkeyType>,
    pub files: Vec<PathBuf>,
    pub editor_only: Option<Option<PathBuf>>,
}

pub fn is_process_setup_flag(name: &str) -> bool {
    [
        "portable",
        "p",
        "sandbox",
        "multi",
        "m",
        "nohotkeys",
        "AllowCustomConfig",
        "NoTray",
    ]
    .iter()
    .any(|n| name.eq_ignore_ascii_case(n))
}

impl LaunchOptions {
    /// Parses OS process arguments (`std::env::args()`), skipping executable `argv[0]`.
    pub fn parse_process_args(args: Vec<String>) -> Self {
        Self::parse(args.into_iter().skip(1).collect())
    }

    /// Parses CLI or forwarded IPC arguments (without `argv[0]`).
    pub fn parse(args: Vec<String>) -> Self {
        let mut opts = Self { args: args.clone(), ..Default::default() };
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if !arg.starts_with(['-', '/']) {
                let p = PathBuf::from(arg);
                if p.exists() {
                    opts.files.push(p);
                }
                continue;
            }
            let trimmed = arg.trim_start_matches(['-', '/']);
            if trimmed.eq_ignore_ascii_case("portable") || trimmed.eq_ignore_ascii_case("p") {
                opts.portable = true;
            } else if trimmed.eq_ignore_ascii_case("sandbox") {
                opts.sandbox = true;
            } else if trimmed.eq_ignore_ascii_case("silent") || trimmed.eq_ignore_ascii_case("s") {
                opts.silent = true;
            } else if trimmed.eq_ignore_ascii_case("multi") || trimmed.eq_ignore_ascii_case("m") {
                opts.multi = true;
            } else if trimmed.eq_ignore_ascii_case("nohotkeys") {
                opts.no_hotkeys = true;
            } else if trimmed.eq_ignore_ascii_case("AllowCustomConfig") {
                opts.allow_custom_config = true;
            } else if trimmed.eq_ignore_ascii_case("NoTray") {
                opts.no_tray = true;
            } else if trimmed.eq_ignore_ascii_case("task") || trimmed.eq_ignore_ascii_case("workflow") {
                let _ = iter.next();
            } else if trimmed.eq_ignore_ascii_case("image-editor") {
                let take_next = iter.peek().is_some_and(|next| !next.starts_with(['-', '/']));
                let file = if take_next { iter.next().map(PathBuf::from) } else { None };
                opts.editor_only = Some(file);
            } else if trimmed.eq_ignore_ascii_case("region") {
                opts.initial_job = Some(HotkeyType::RectangleRegion);
            } else if let Some(job) = parse_job_flag(trimmed) {
                opts.initial_job = Some(job);
            }
        }
        opts
    }
}

pub fn parse_job_flag(name: &str) -> Option<HotkeyType> {
    if name.eq_ignore_ascii_case("RectangleRegion") {
        Some(HotkeyType::RectangleRegion)
    } else if name.eq_ignore_ascii_case("ScrollingCapture") {
        Some(HotkeyType::ScrollingCapture)
    } else if name.eq_ignore_ascii_case("ScreenRecorder") {
        Some(HotkeyType::ScreenRecorder)
    } else if name.eq_ignore_ascii_case("ScreenRecorderGIF") {
        Some(HotkeyType::ScreenRecorderGIF)
    } else if name.eq_ignore_ascii_case("PrintScreen") {
        Some(HotkeyType::PrintScreen)
    } else if name.eq_ignore_ascii_case("ActiveWindow") {
        Some(HotkeyType::ActiveWindow)
    } else if name.eq_ignore_ascii_case("OpenMainWindow") {
        Some(HotkeyType::OpenMainWindow)
    } else if name.eq_ignore_ascii_case("ExitShareX") {
        Some(HotkeyType::ExitShareX)
    } else {
        None
    }
}

/// Core non-UI state stored behind a thread-safe mutex so background workers and NSH signals stay in sync.
pub struct CoreState {
    pub launch: LaunchOptions,
    pub paths: AppPaths,
    pub config: ApplicationConfig,
    pub hotkeys: HotkeysConfig,
    pub uploaders: UploadersConfig,
    pub routes: RouteStore,
    pub secrets: Arc<PlatformSecretStore>,
    pub timeline: UnifiedTimeline,
    pub history_loaded: bool,
    pub last_region: Option<sharex_capture::PixelRect>,
}

impl CoreState {
    pub fn load(launch: LaunchOptions) -> Self {
        let startup = AppPaths::detect_startup(&launch.args);
        let paths = startup.paths;
        let backup = paths.backup_folder();
        let upload_disabled = sharex_core::sys::disable_upload_policy();

        let config_path = paths.application_config_file();
        let mut config: ApplicationConfig = settings::load(&config_path, Some(&backup));
        settings::compat::application_config(&mut config, upload_disabled);

        let hotkeys_path = paths.hotkeys_config_file(config.custom_hotkeys_config_path.as_deref().unwrap_or(""));
        let hotkeys_existed = hotkeys_path.exists();
        let mut hotkeys: HotkeysConfig = settings::load(&hotkeys_path, Some(&backup));
        settings::compat::hotkeys_config(&mut hotkeys, &config.application_version, upload_disabled);
        if !hotkeys_existed || !hotkeys.hotkeys.iter().any(|h| crate::hotkeys::is_lite_hotkey_job(h.task_settings.job)) {
            crate::hotkeys::ensure_lite_hotkey_slots(&mut hotkeys.hotkeys);
        }

        let uploaders_path = paths.uploaders_config_file_for(&config);
        let mut uploaders = UploadersConfig::load(&uploaders_path, Some(&backup));
        uploaders.backward_compatibility();

        let custom_uploaders_dir = config.custom_uploaders_config_path.as_deref().unwrap_or("");
        let routes = RouteStore::load(paths.file_type_routes_file(custom_uploaders_dir), paths.sandbox);
        let secrets = Arc::new(PlatformSecretStore::for_personal_folder(&paths.personal_folder));

        Self {
            launch,
            paths,
            config,
            hotkeys,
            uploaders,
            routes,
            secrets,
            timeline: UnifiedTimeline::new(60),
            history_loaded: false,
            last_region: None,
        }
    }

    pub fn save_all(&mut self) {
        if self.paths.sandbox {
            return;
        }
        let backup = self.paths.backup_folder();
        self.config.application_version = settings::SHAREX_VERSION.into();
        if let Err(e) = settings::save_private(&self.config, &self.paths.application_config_file(), Some(&backup)) {
            log::error!("failed to save ApplicationConfig.json: {e:#}");
        }
        let mut hotkeys = self.hotkeys.clone();
        hotkeys.application_version = settings::SHAREX_VERSION.into();
        for h in &mut hotkeys.hotkeys {
            h.task_settings.cleanup();
        }
        let hk_path = self.paths.hotkeys_config_file(self.config.custom_hotkeys_config_path.as_deref().unwrap_or(""));
        if let Err(e) = settings::save_private(&hotkeys, &hk_path, Some(&backup)) {
            log::error!("failed to save HotkeysConfig.json: {e:#}");
        }
        self.save_uploaders();
    }

    pub fn save_uploaders(&mut self) {
        if self.paths.sandbox {
            return;
        }
        let backup = self.paths.backup_folder();
        let path = self.paths.uploaders_config_file_for(&self.config);
        if let Err(e) = self.uploaders.save(&path, Some(&backup)) {
            log::error!("failed to save UploadersConfig.json: {e:#}");
        }
    }

    pub fn resolve_task(&self, task: Option<&TaskSettings>, job: HotkeyType) -> TaskSettings {
        match task {
            Some(t) => t.resolved(&self.config.default_task_settings),
            None => {
                let mut t = self.config.default_task_settings.clone();
                t.job = job;
                t
            }
        }
    }

    pub fn screenshots_parent_folder(&self) -> PathBuf {
        self.paths.screenshots_parent_folder(&self.config)
    }

    pub fn open_history(&self) -> anyhow::Result<History> {
        History::open(&self.paths.history_file())
    }
}

/// Reactive UI state shared across all NSH windows.
#[derive(Clone, Copy)]
pub struct UiSignals {
    pub main_open: Signal<bool>,
    pub settings_open: Signal<bool>,
    pub hotkeys_open: Signal<bool>,
    pub about_open: Signal<bool>,
    pub view_mode: Signal<ViewMode>,
    pub entries: Signal<Vec<TimelineEntry>>,
    pub total_persisted: Signal<usize>,
    pub has_more: Signal<bool>,
    pub loading_history: Signal<bool>,
    pub selected_id: Signal<Option<TimelineId>>,
    pub search_query: Signal<String>,
    pub media_filter: Signal<MediaFilter>,
    pub favorites_only: Signal<bool>,
    pub thumb_tick: Signal<u64>,
    pub status_banner: Signal<Option<String>>,
    pub toast: Signal<Option<ToastItem>>,
    pub settings_tab: Signal<usize>,
    pub config_rev: Signal<u64>,
    // Hotkey capture & status signals
    pub hotkey_capture_idx: Signal<Option<usize>>,
    pub hotkey_capture_preview: Signal<Option<HotkeyInfo>>,
    pub hotkey_statuses: Signal<HashMap<usize, HotkeyRegStatus>>,
    pub hotkey_conflict_reasons: Signal<HashMap<usize, String>>,
    pub hotkey_manual_text: Signal<String>,
    pub hotkey_manual_error: Signal<Option<String>>,
    pub hotkey_snippet_open: Signal<bool>,
    pub hotkey_snippet_copied: Signal<bool>,
    // Stage 3 UI signals
    pub region_open: Signal<bool>,
    pub region_tick: Signal<u64>,
    pub scroll_open: Signal<bool>,
    pub scroll_status: Signal<String>,
    pub scroll_dims: Signal<String>,
    pub scroll_preview: Signal<Option<ImageSrc>>,
    pub scroll_done: Signal<bool>,
    pub rec_open: Signal<bool>,
    pub rec_paused: Signal<bool>,
    pub rec_is_gif: Signal<bool>,
    pub rec_elapsed_ms: Signal<u64>,
    pub rec_rect: Signal<Option<PixelRect>>,
    pub rec_status: Signal<String>,
    pub editor_open: Signal<bool>,
    pub editor_tick: Signal<u64>,
    pub editor_tool: Signal<EditorTool>,
    pub editor_status: Signal<String>,
    pub editor_text_open: Signal<bool>,
    pub editor_text_value: Signal<String>,
}

impl UiSignals {
    pub fn create(start_open: bool) -> Self {
        Self {
            main_open: signal(start_open),
            settings_open: signal(false),
            hotkeys_open: signal(false),
            about_open: signal(false),
            view_mode: signal(ViewMode::ThumbnailGrid),
            entries: signal(Vec::new()),
            total_persisted: signal(0),
            has_more: signal(false),
            loading_history: signal(false),
            selected_id: signal(None),
            search_query: signal(String::new()),
            media_filter: signal(MediaFilter::All),
            favorites_only: signal(false),
            thumb_tick: signal(0),
            status_banner: signal(None),
            toast: signal(None),
            settings_tab: signal(0),
            config_rev: signal(0),
            hotkey_capture_idx: signal(None),
            hotkey_capture_preview: signal(None),
            hotkey_statuses: signal(HashMap::new()),
            hotkey_conflict_reasons: signal(HashMap::new()),
            hotkey_manual_text: signal(String::new()),
            hotkey_manual_error: signal(None),
            hotkey_snippet_open: signal(false),
            hotkey_snippet_copied: signal(false),
            region_open: signal(false),
            region_tick: signal(0),
            scroll_open: signal(false),
            scroll_status: signal(String::new()),
            scroll_dims: signal(String::new()),
            scroll_preview: signal(None),
            scroll_done: signal(false),
            rec_open: signal(false),
            rec_paused: signal(false),
            rec_is_gif: signal(false),
            rec_elapsed_ms: signal(0),
            rec_rect: signal(None),
            rec_status: signal(String::new()),
            editor_open: signal(false),
            editor_tick: signal(0),
            editor_tool: signal(EditorTool::Rectangle),
            editor_status: signal(String::new()),
            editor_text_open: signal(false),
            editor_text_value: signal(String::new()),
        }
    }
}

type UiTask = Box<dyn FnOnce(&AppController) + Send>;

#[derive(Default)]
struct UiQueue {
    pending: VecDeque<UiTask>,
    waker: Option<Waker>,
}

#[derive(Clone)]
pub struct AppController {
    pub core: Arc<Mutex<CoreState>>,
    pub thumbs: ThumbStore,
    start_open: bool,
    ui_slot: Arc<OnceLock<UiSignals>>,
    ui_queue: Arc<Mutex<UiQueue>>,
    pump_started: Arc<std::sync::atomic::AtomicBool>,
}

static LAUNCH_OPTIONS: OnceLock<LaunchOptions> = OnceLock::new();
static CONTROLLER: OnceLock<AppController> = OnceLock::new();

pub fn set_launch_options(opts: LaunchOptions) {
    let _ = LAUNCH_OPTIONS.set(opts);
}

pub fn launch_options() -> LaunchOptions {
    LAUNCH_OPTIONS
        .get()
        .cloned()
        .unwrap_or_else(|| LaunchOptions::parse_process_args(std::env::args().collect()))
}

pub fn init_controller() -> AppController {
    CONTROLLER
        .get_or_init(|| {
            let launch = launch_options();
            let start_open = !launch.silent && launch.initial_job.is_none() && launch.editor_only.is_none();
            let core = CoreState::load(launch);
            let start_open = start_open && !core.config.silent_run;
            AppController {
                core: Arc::new(Mutex::new(core)),
                thumbs: ThumbStore::new(),
                start_open,
                ui_slot: Arc::new(OnceLock::new()),
                ui_queue: Arc::new(Mutex::new(UiQueue::default())),
                pump_started: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            }
        })
        .clone()
}

pub fn controller() -> AppController {
    init_controller()
}

impl AppController {
    /// Initializes reactive UI signals on the active NSH engine thread.
    pub fn init_ui(&self) -> UiSignals {
        *self.ui_slot.get_or_init(|| UiSignals::create(self.start_open))
    }

    pub fn try_ui(&self) -> Option<UiSignals> {
        self.ui_slot.get().copied()
    }

    pub fn ui(&self) -> UiSignals {
        *self.ui_slot.get().expect("UiSignals initialized inside App()")
    }

    /// Queues work to run on the NSH engine thread where reactive signals live.
    pub fn on_ui<F>(&self, f: F)
    where
        F: FnOnce(&AppController) + Send + 'static,
    {
        let waker = {
            let mut q = self.ui_queue.lock().unwrap();
            q.pending.push_back(Box::new(f));
            q.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Starts the reactive engine-thread task that drains background UI updates.
    pub fn start_ui_pump(&self) {
        if self.pump_started.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let ctrl = self.clone();
        spawn(async move {
            loop {
                let task = std::future::poll_fn(|cx| {
                    let mut q = ctrl.ui_queue.lock().unwrap();
                    if let Some(task) = q.pending.pop_front() {
                        Poll::Ready(task)
                    } else {
                        q.waker = Some(cx.waker().clone());
                        Poll::Pending
                    }
                })
                .await;
                task(&ctrl);
            }
        });
    }

    /// Copies the current `UnifiedTimeline` snapshot into reactive NSH signals on the engine thread.
    pub fn publish_timeline(&self) {
        if self.try_ui().is_none() {
            return;
        }
        let (snapshot, total, has_more) = {
            let guard = self.core.lock().unwrap();
            let entries = guard.timeline.entries().into_iter().cloned().collect::<Vec<_>>();
            (entries, guard.timeline.total_persisted(), guard.timeline.has_more())
        };
        self.on_ui(move |ctrl| {
            let Some(ui) = ctrl.try_ui() else {
                return;
            };
            let current_selected = ui.selected_id.get_untracked();
            if current_selected.is_none() || current_selected.is_some_and(|id| !snapshot.iter().any(|e| e.id == id)) {
                ui.selected_id.set(snapshot.first().map(|e| e.id));
            }
            ui.entries.set(snapshot);
            ui.total_persisted.set(total);
            ui.has_more.set(has_more);
        });
    }

    pub fn bump_thumbs(&self) {
        if self.try_ui().is_none() {
            return;
        }
        self.on_ui(|ctrl| {
            if let Some(ui) = ctrl.try_ui() {
                ui.thumb_tick.update(|n| *n = n.wrapping_add(1));
            }
        });
    }

    pub fn set_status(&self, msg: Option<String>) {
        if self.try_ui().is_none() {
            return;
        }
        self.on_ui(move |ctrl| {
            if let Some(ui) = ctrl.try_ui() {
                ui.status_banner.set(msg);
            }
        });
    }

    /// Loads the first page of `History.db` asynchronously off the UI thread (no startup TTIO block).
    pub fn load_history_async(&self, reset_query: Option<HistoryQuery>) {
        let ctrl = self.clone();
        if let Some(ui) = self.try_ui() {
            ui.loading_history.set(true);
        }
        std::thread::Builder::new()
            .name("sharex-history-load".into())
            .spawn(move || {
                let res = {
                    let mut guard = ctrl.core.lock().unwrap();
                    let db_path = guard.paths.history_file();
                    match History::open(&db_path) {
                        Ok(history) => {
                            let r = match reset_query {
                                Some(q) => guard.timeline.set_query(q, &history),
                                None => guard.timeline.load_first_page(&history),
                            };
                            guard.history_loaded = r.is_ok();
                            r
                        }
                        Err(e) => Err(e),
                    }
                };
                match res {
                    Ok(()) => {
                        ctrl.publish_timeline();
                        ctrl.set_status(None);
                    }
                    Err(e) => {
                        log::error!("history load failed: {e:#}");
                        ctrl.set_status(Some(format!("History load failed: {e}")));
                    }
                }
                ctrl.on_ui(|c| {
                    if let Some(ui) = c.try_ui() {
                        ui.loading_history.set(false);
                    }
                });
            })
            .ok();
    }

    /// Loads the next page from `History.db` asynchronously when scrolling near the end.
    pub fn load_next_page_async(&self) {
        let Some(ui) = self.try_ui() else {
            return;
        };
        if ui.loading_history.get_untracked() || !ui.has_more.get_untracked() {
            return;
        }
        let ctrl = self.clone();
        ui.loading_history.set(true);
        std::thread::Builder::new()
            .name("sharex-history-page".into())
            .spawn(move || {
                let res = {
                    let mut guard = ctrl.core.lock().unwrap();
                    match guard.open_history() {
                        Ok(history) => guard.timeline.load_next_page(&history),
                        Err(e) => Err(e),
                    }
                };
                match res {
                    Ok(added) if added > 0 => ctrl.publish_timeline(),
                    Ok(_) => {
                        let has_more = ctrl.core.lock().unwrap().timeline.has_more();
                        ctrl.on_ui(move |c| {
                            if let Some(ui) = c.try_ui() {
                                ui.has_more.set(has_more);
                            }
                        });
                    }
                    Err(e) => log::error!("history next page failed: {e:#}"),
                }
                ctrl.on_ui(|c| {
                    if let Some(ui) = c.try_ui() {
                        ui.loading_history.set(false);
                    }
                });
            })
            .ok();
    }

    pub fn apply_filters(&self) {
        let Some(ui) = self.try_ui() else {
            return;
        };
        let query = HistoryQuery {
            search: ui.search_query.get_untracked(),
            media: ui.media_filter.get_untracked(),
            favorites_only: ui.favorites_only.get_untracked(),
            limit: 60,
            offset: 0,
        };
        self.load_history_async(Some(query));
    }

    pub fn open_main_window(&self) {
        if let Some(ui) = self.try_ui() {
            ui.main_open.set(true);
        }
        if !self.core.lock().unwrap().history_loaded {
            self.load_history_async(None);
        }
    }
}
