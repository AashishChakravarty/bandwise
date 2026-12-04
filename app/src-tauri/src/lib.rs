//! Bandwise's Tauri shell: opens the usage database and the settings, runs the sampler, keeps the menu
//! bar item current, sends usage and budget alerts and answers the interface's commands.

mod activity;
mod alerts;
mod apps;
mod charts;
mod database;
mod overview;
mod sampler;
mod settings;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bandwise_core::{Store, format_rate};
use chrono::Local;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent};
use tauri_plugin_notification::NotificationExt;

use crate::activity::Activity;
use crate::apps::{AppList, BudgetLine, Detail, Sort, Span};
use crate::charts::{Chart, LIVE_SAMPLES, Sample};
use crate::overview::Overview;
use crate::sampler::{Reading, Sampler};
use crate::settings::{Choices, Settings};

#[cfg(target_os = "macos")]
const TRAY_ID: &str = "main";

/// Locks a mutex, carrying on with the data if another thread panicked while holding it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// State shared by the sampler threads and the commands. A thread that needs both the store and the
/// settings locks the store first.
pub struct AppState {
    app: AppHandle,
    store: Result<Mutex<Store>, String>,
    settings: Mutex<Settings>,
    settings_path: Option<PathBuf>,
    /// The last five minutes of live speed, oldest first.
    history: Mutex<VecDeque<Sample>>,
    problem: Mutex<Option<String>>,
    revision: AtomicU64,
}

impl AppState {
    fn open(app: &AppHandle) -> AppState {
        let path = app
            .path()
            .data_dir()
            .map_err(|error| error.to_string())
            .and_then(|data_dir| {
                database::database_path(
                    std::env::var_os(database::OVERRIDE_VARIABLE),
                    &data_dir,
                    cfg!(debug_assertions),
                )
            });
        let settings_path = path
            .as_ref()
            .ok()
            .map(|path| Settings::path_beside(path, cfg!(debug_assertions)));
        let store = path
            .and_then(|path| Store::open(path).map_err(|error| error.to_string()))
            .map(Mutex::new)
            .map_err(|error| format!("History is off: {error}"));
        AppState {
            app: app.clone(),
            store,
            settings: Mutex::new(
                settings_path
                    .as_deref()
                    .map(Settings::load)
                    .unwrap_or_default(),
            ),
            settings_path,
            history: Mutex::new(VecDeque::with_capacity(LIVE_SAMPLES)),
            problem: Mutex::new(None),
            revision: AtomicU64::new(0),
        }
    }

    /// The usage database, or why there is none.
    pub(crate) fn store(&self) -> Result<MutexGuard<'_, Store>, String> {
        self.store.as_ref().map(lock).map_err(Clone::clone)
    }

    /// Records a sampling problem for the interface to show.
    pub(crate) fn set_problem(&self, problem: String) {
        *lock(&self.problem) = Some(problem);
    }

    /// Marks stored history as changed, clears an earlier save problem and sends any alert now due.
    pub(crate) fn usage_saved(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
        *lock(&self.problem) = None;
        self.check_alerts();
    }

    fn speed_in_bits(&self) -> bool {
        lock(&self.settings).speed_in_bits
    }

    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        match &self.settings_path {
            Some(path) => settings.save(path),
            None => Err("Settings cannot be saved: there is no data folder.".to_string()),
        }
    }

    /// Sends the usage and budget notifications that are due, each once per period.
    fn check_alerts(&self) {
        let Ok(store) = self.store() else { return };
        let mut settings = lock(&self.settings);
        let before = settings.clone();
        let due = alerts::due(&store, &mut settings, Local::now().date_naive());
        drop(store);
        let saved = if *settings == before {
            Ok(())
        } else {
            self.save_settings(&settings)
        };
        drop(settings);
        let shown = due.and_then(|messages| {
            messages.iter().try_for_each(|body| {
                self.app
                    .notification()
                    .builder()
                    .title("Bandwise")
                    .body(body)
                    .show()
                    .map_err(|error| format!("Could not show an alert: {error}"))
            })
        });
        if let Err(problem) = saved.and(shown) {
            self.set_problem(problem);
        }
    }

    /// Takes a live reading: remembers it for the speed chart, updates the menu bar item and tells
    /// the interface.
    fn publish(&self, reading: Reading) {
        {
            let mut history = lock(&self.history);
            if history.len() == LIVE_SAMPLES {
                history.pop_front();
            }
            history.push_back(Sample {
                at: Local::now(),
                down: reading.down,
                up: reading.up,
            });
        }
        self.update_menu_bar();
        let bits = self.speed_in_bits();
        let live = Live {
            down_text: format_rate(reading.down, bits),
            up_text: format_rate(reading.up, bits),
            apps: reading
                .apps
                .iter()
                .map(|app| LiveApp {
                    app: app.app.clone(),
                    down_text: format_rate(app.down, bits),
                    up_text: format_rate(app.up, bits),
                })
                .collect(),
            revision: self.revision.load(Ordering::Relaxed),
            problem: lock(&self.problem).clone(),
        };
        let _ = self.app.emit("live", live);
    }

    /// Sets the menu bar item's text from the latest reading, in the style chosen in Settings.
    #[cfg(target_os = "macos")]
    fn update_menu_bar(&self) {
        let Some(tray) = self.app.tray_by_id(TRAY_ID) else {
            return;
        };
        let (down, up) = lock(&self.history)
            .back()
            .map_or((0, 0), |sample| (sample.down, sample.up));
        let settings = lock(&self.settings).clone();
        let title = settings.menu_bar_title(down, up, || {
            self.store()
                .and_then(|store| overview::today_text(&store, Local::now().date_naive()))
                .unwrap_or_else(|_| "–".to_string())
        });
        let _ = tray.set_title(Some(title));
    }

    #[cfg(not(target_os = "macos"))]
    fn update_menu_bar(&self) {}
}

/// The `live` event's payload, sent with every reading.
#[derive(Clone, Serialize)]
struct Live {
    down_text: String,
    up_text: String,
    /// Every app using the network now, fastest first.
    apps: Vec<LiveApp>,
    /// Changes whenever stored history changes, so the interface knows to reload it.
    revision: u64,
    problem: Option<String>,
}

#[derive(Clone, Serialize)]
struct LiveApp {
    app: String,
    down_text: String,
    up_text: String,
}

/// The Settings screen's data.
#[derive(Serialize)]
struct SettingsView {
    choices: Choices,
    budgets: Vec<BudgetLine>,
}

/// What the interface needs to know about the device it runs on.
#[derive(Serialize)]
struct Device {
    phone: bool,
}

type State<'a> = tauri::State<'a, Arc<AppState>>;

/// Describes the device. The interface asks at start and whenever it returns to the foreground.
#[tauri::command(async)]
fn device() -> Device {
    Device {
        phone: cfg!(mobile),
    }
}

/// The Overview screen's history data.
#[tauri::command(async)]
fn overview(state: State<'_>) -> Result<Overview, String> {
    let monthly_limit_gb = lock(&state.settings).monthly_limit_gb;
    overview::load(&*state.store()?, &Local::now(), monthly_limit_gb)
}

/// Live speed over the last five minutes.
#[tauri::command(async)]
fn live_chart(state: State<'_>) -> Chart {
    let bits = state.speed_in_bits();
    charts::live(lock(&state.history).iter(), bits)
}

/// Every app's usage over a period, in the chosen order.
#[tauri::command(async)]
fn apps(state: State<'_>, period: Span, sort: Sort) -> Result<AppList, String> {
    apps::list(&*state.store()?, Local::now().date_naive(), period, sort)
}

/// One app's totals, history and budget.
#[tauri::command(async)]
fn app_detail(state: State<'_>, app: String, period: Span) -> Result<Detail, String> {
    apps::detail(&*state.store()?, Local::now().date_naive(), &app, period)
}

/// Sets or changes an app's data budget and alerts at once if it is already passed.
#[tauri::command(async, rename_all = "snake_case")]
fn set_budget(state: State<'_>, app: String, period: String, limit_gb: f64) -> Result<(), String> {
    apps::set_budget(&*state.store()?, &app, &period, limit_gb)?;
    state.revision.fetch_add(1, Ordering::Relaxed);
    state.check_alerts();
    Ok(())
}

/// Removes an app's data budget.
#[tauri::command(async)]
fn remove_budget(state: State<'_>, app: String) -> Result<(), String> {
    apps::remove_budget(&*state.store()?, &app)?;
    state.revision.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// One day's usage and peaks by hour, and the weekly pattern.
#[tauri::command(async)]
fn activity(state: State<'_>, day: Option<String>) -> Result<Activity, String> {
    let bits = state.speed_in_bits();
    activity::load(
        &*state.store()?,
        Local::now().date_naive(),
        day.as_deref(),
        bits,
    )
}

/// The current settings and the app budgets.
#[tauri::command(async)]
fn settings(state: State<'_>) -> SettingsView {
    SettingsView {
        choices: lock(&state.settings).choices(),
        // Settings stay usable when history is off; there are then no budgets to list.
        budgets: state
            .store()
            .and_then(|store| apps::budget_lines(&store))
            .unwrap_or_default(),
    }
}

/// Checks and saves the settings; they apply at once.
#[tauri::command(async)]
fn set_settings(state: State<'_>, choices: Choices) -> Result<(), String> {
    {
        let mut settings = lock(&state.settings);
        let mut changed = settings.clone();
        changed.apply(choices)?;
        state.save_settings(&changed)?;
        *settings = changed;
    }
    state.revision.fetch_add(1, Ordering::Relaxed);
    state.update_menu_bar();
    state.check_alerts();
    Ok(())
}

#[cfg(target_os = "macos")]
fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Adds the menu bar item: its title shows live speed, a click opens the window, and its menu can quit.
#[cfg(target_os = "macos")]
fn build_tray(app: &AppHandle) -> tauri::Result<tauri::tray::TrayIcon> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open = MenuItem::with_id(app, "open", "Open Bandwise", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Bandwise", true, None::<&str>)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Bandwise: download and upload speed")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)
}

fn setup(app: &AppHandle) -> tauri::Result<()> {
    let state = Arc::new(AppState::open(app));
    app.manage(state.clone());
    #[cfg(target_os = "macos")]
    build_tray(app)?;
    state.update_menu_bar();

    let shared = state.clone();
    let sampler = Sampler::start(state, move |reading: Reading| shared.publish(reading));
    app.manage(sampler);
    Ok(())
}

/// Builds and runs the app until it quits.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    let builder = builder.plugin(tauri_plugin_notification::init());
    let builder = builder
        .setup(|app| Ok(setup(app.handle())?))
        .invoke_handler(tauri::generate_handler![
            device,
            overview,
            live_chart,
            apps,
            app_detail,
            set_budget,
            remove_budget,
            activity,
            settings,
            set_settings
        ]);
    #[cfg(desktop)]
    let builder = builder.on_window_event(|window, event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = window.hide();
        }
    });
    match builder.build(tauri::generate_context!()) {
        Ok(app) => app.run(|app, event| match event {
            RunEvent::Exit => {
                if let Some(sampler) = app.try_state::<Sampler>() {
                    sampler.stop();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_main_window(app),
            _ => {}
        }),
        Err(error) => {
            eprintln!("Bandwise could not start: {error}");
            std::process::exit(1);
        }
    }
}
