//! Bandwise's Tauri shell: opens the usage database, runs the sampler, keeps the menu bar item's
//! speed text current and answers the interface's commands.

mod database;
mod overview;
mod sampler;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bandwise_core::{Store, format_rate};
use chrono::Local;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent};

use crate::overview::Overview;
use crate::sampler::{Reading, Sampler};

const ACTIVE_APPS: usize = 5;

/// Locks a mutex, carrying on with the data if another thread panicked while holding it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// State shared by the sampler threads and the commands.
pub struct AppState {
    store: Result<Mutex<Store>, String>,
    problem: Mutex<Option<String>>,
    revision: AtomicU64,
}

impl AppState {
    fn open(app: &AppHandle) -> AppState {
        let store = app
            .path()
            .data_dir()
            .map_err(|error| error.to_string())
            .and_then(|data_dir| {
                database::database_path(
                    std::env::var_os(database::OVERRIDE_VARIABLE),
                    &data_dir,
                    cfg!(debug_assertions),
                )
            })
            .and_then(|path| Store::open(path).map_err(|error| error.to_string()))
            .map(Mutex::new)
            .map_err(|error| format!("History is off: {error}"));
        AppState {
            store,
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

    /// Marks stored history as changed and clears an earlier save problem.
    pub(crate) fn usage_saved(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
        *lock(&self.problem) = None;
    }
}

/// The `live` event's payload, sent with every reading.
#[derive(Clone, Serialize)]
struct Live {
    down_text: String,
    up_text: String,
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

/// The Overview screen's history data.
#[tauri::command(async)]
fn overview(state: tauri::State<'_, Arc<AppState>>) -> Result<Overview, String> {
    overview::load(&*state.store()?, &Local::now())
}

fn rate(bytes_per_second: i64) -> String {
    format_rate(bytes_per_second, true)
}

#[cfg(target_os = "macos")]
fn tray_title(down: i64, up: i64) -> String {
    format!("↓ {} ↑ {}", rate(down), rate(up))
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
    TrayIconBuilder::new()
        .title(tray_title(0, 0))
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
    let tray = build_tray(app)?;

    let handle = app.clone();
    let shared = state.clone();
    let sampler = Sampler::start(state, move |reading: Reading| {
        #[cfg(target_os = "macos")]
        let _ = tray.set_title(Some(tray_title(reading.down, reading.up)));
        let live = Live {
            down_text: rate(reading.down),
            up_text: rate(reading.up),
            apps: reading
                .apps
                .iter()
                .take(ACTIVE_APPS)
                .map(|app| LiveApp {
                    app: app.app.clone(),
                    down_text: rate(app.down),
                    up_text: rate(app.up),
                })
                .collect(),
            revision: shared.revision.load(Ordering::Relaxed),
            problem: lock(&shared.problem).clone(),
        };
        let _ = handle.emit("live", live);
    });
    app.manage(sampler);
    Ok(())
}

/// Builds and runs the app until it quits.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .setup(|app| Ok(setup(app.handle())?))
        .invoke_handler(tauri::generate_handler![overview]);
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
