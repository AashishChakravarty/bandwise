//! Bandwise's Tauri shell: opens the usage database and the settings, runs the sampler, the device
//! scan and speed tests, keeps the menu bar item and its popover current, sends usage and budget
//! alerts and answers the interface's commands.

mod activity;
mod alerts;
#[cfg(target_os = "macos")]
mod appkit;
mod apps;
mod charts;
#[cfg(target_os = "macos")]
mod costly;
mod database;
mod devices;
#[cfg(target_os = "macos")]
mod notify;
mod overview;
#[cfg(target_os = "macos")]
mod popover;
mod sampler;
mod settings;
mod speed_test;
#[cfg(target_os = "macos")]
mod system;
#[cfg(desktop)]
mod updates;

use std::collections::VecDeque;
use std::fs::File;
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
use crate::devices::{Devices, Network};
use crate::overview::Overview;
use crate::sampler::{Reading, Sampler};
#[cfg(desktop)]
use crate::settings::Appearance;
use crate::settings::{Choices, Settings};
use crate::speed_test::{Runner, SpeedTests};

#[cfg(desktop)]
const TRAY_ID: &str = "main";
/// The argument a start at login passes, so the app stays in the menu bar or the notification area.
#[cfg(desktop)]
const LOGIN_ARGUMENT: &str = "--login";
#[cfg(target_os = "macos")]
const SCAN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(300);
/// macOS places a new menu bar item a moment after launch; its place is asked for this often, this
/// many times.
#[cfg(target_os = "macos")]
const ITEM_PLACED_WAIT: std::time::Duration = std::time::Duration::from_millis(100);
#[cfg(target_os = "macos")]
const ITEM_PLACED_TRIES: u32 = 50;
/// How long the Dock holds the active role before the dashboard takes it back with working menus.
#[cfg(target_os = "macos")]
const MENU_BAR_WAKE: std::time::Duration = std::time::Duration::from_millis(200);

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
    /// What the menu bar item shows now, so it is only redrawn when that changes.
    #[cfg(target_os = "macos")]
    menu_bar: Mutex<Option<(settings::MenuBarLabel, bool)>>,
    /// The text shown on hovering over the menu bar item, so it is only set when it changes.
    #[cfg(desktop)]
    menu_bar_tooltip: Mutex<String>,
    /// The last five minutes of live speed, oldest first.
    history: Mutex<VecDeque<Sample>>,
    problem: Mutex<Option<String>>,
    revision: AtomicU64,
    /// Why the current connection is costly, if it is.
    costly: Mutex<Option<&'static str>>,
    network: Mutex<Network>,
    speed_tests: Runner,
    /// Held for as long as the app runs, so a second copy cannot sample into the same database.
    _instance: Option<File>,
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
        let instance = path.as_ref().ok().and_then(|path| {
            database::claim(path).unwrap_or_else(|| {
                eprintln!("Bandwise is already running on {}.", path.display());
                std::process::exit(0)
            })
        });
        let store = path
            .and_then(|path| Store::open(path).map_err(|error| error.to_string()))
            .map(Mutex::new)
            .map_err(|error| format!("History is off: {error}"));
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut settings = settings_path
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default();
        #[cfg(target_os = "macos")]
        settings.forget_stale_throttle(system::boot_time());
        AppState {
            app: app.clone(),
            store,
            settings: Mutex::new(settings),
            settings_path,
            #[cfg(target_os = "macos")]
            menu_bar: Mutex::new(None),
            #[cfg(desktop)]
            menu_bar_tooltip: Mutex::new(String::new()),
            history: Mutex::new(VecDeque::with_capacity(LIVE_SAMPLES)),
            problem: Mutex::new(None),
            revision: AtomicU64::new(0),
            costly: Mutex::new(None),
            network: Mutex::new(Network::default()),
            speed_tests: Runner::default(),
            _instance: instance,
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

    /// Why the current connection is costly (hotspot, cellular, Low Data Mode), or `None`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn costly(&self) -> Option<&'static str> {
        *lock(&self.costly)
    }

    /// Takes a change of the connection's cost: the menu bar item and the popover follow it.
    #[cfg(target_os = "macos")]
    fn set_costly(&self, reason: Option<&'static str>) {
        if std::mem::replace(&mut *lock(&self.costly), reason) == reason {
            return;
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.update_menu_bar();
    }

    /// Looks for devices on the local network and records the ones that answer. Does nothing while
    /// another scan runs.
    #[cfg(target_os = "macos")]
    fn scan_devices(&self) {
        if std::mem::replace(&mut lock(&self.network).scanning, true) {
            return;
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
        let scan = devices::scan();
        let now = Local::now().timestamp_millis() as f64 / 1000.0;
        let saved = self
            .store()
            .and_then(|store| store.record_devices(&scan.found, now).map_err(charts::text));
        *lock(&self.network) = Network {
            scanning: false,
            last_scan: Some(now),
            // With a router present the table is never empty, unless macOS hides it for lack of permission.
            blocked: scan.found.is_empty() && scan.gateway.is_some(),
            gateway: scan.gateway,
            own_ip: scan.own_ip,
        };
        self.revision.fetch_add(1, Ordering::Relaxed);
        if let Err(problem) = saved {
            self.set_problem(problem);
        }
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
        let shown = due.and_then(|alerts| {
            alerts.iter().try_for_each(|alert| {
                #[cfg(target_os = "macos")]
                if notify::available() {
                    notify::send(&alert.text, alert.app.as_deref());
                    return Ok(());
                }
                self.app
                    .notification()
                    .builder()
                    .title("Bandwise")
                    .body(&alert.text)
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

    /// Draws the menu bar item from the latest reading, in the style chosen in Settings, with the
    /// hotspot mark while the connection is costly, and puts the current rates in its tooltip.
    #[cfg(target_os = "macos")]
    fn update_menu_bar(&self) {
        let (down, up) = self.show_rates_on_hover();
        let label = lock(&self.settings).menu_bar_label(down, up, || {
            self.store()
                .and_then(|store| overview::today_text(&store, Local::now().date_naive()))
                .unwrap_or_else(|_| "–".to_string())
        });
        let shown = (label, self.costly().is_some());
        {
            let mut current = lock(&self.menu_bar);
            if current.as_ref() == Some(&shown) {
                return;
            }
            *current = Some(shown.clone());
        }
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || {
            let (Some(tray), Some((rgba, width, height))) = (
                app.tray_by_id(TRAY_ID),
                appkit::menu_bar_image(&shown.0, shown.1),
            ) else {
                return;
            };
            let image = tauri::image::Image::new_owned(rgba, width, height);
            let _ = tray.set_icon_templated(Some(image));
        });
    }

    /// Windows shows no text beside its notification-area icon: the current rates are its tooltip.
    #[cfg(windows)]
    fn update_menu_bar(&self) {
        self.show_rates_on_hover();
    }

    #[cfg(not(desktop))]
    fn update_menu_bar(&self) {}

    /// Puts the current rates in the tooltip of the menu bar item or notification-area icon, and
    /// returns them as download and upload in bytes per second.
    #[cfg(desktop)]
    fn show_rates_on_hover(&self) -> (i64, i64) {
        let (down, up) = lock(&self.history)
            .back()
            .map_or((0, 0), |sample| (sample.down, sample.up));
        let tooltip = lock(&self.settings).menu_bar_tooltip(down, up);
        let changed = {
            let mut current = lock(&self.menu_bar_tooltip);
            let changed = *current != tooltip;
            if changed {
                current.clone_from(&tooltip);
            }
            changed
        };
        if changed && let Some(tray) = self.app.tray_by_id(TRAY_ID) {
            let _ = tray.set_tooltip(Some(&tooltip));
        }
        (down, up)
    }

    /// Gives every window the look chosen in Settings: the system's, light or dark.
    #[cfg(desktop)]
    fn show_appearance(&self) {
        self.app.set_theme(match lock(&self.settings).appearance {
            Appearance::System => None,
            Appearance::Light => Some(tauri::Theme::Light),
            Appearance::Dark => Some(tauri::Theme::Dark),
        });
    }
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
    throttle_on: bool,
    open_at_login: bool,
}

/// What the interface needs to know about the device it runs on.
#[derive(Serialize)]
struct Device {
    phone: bool,
    /// A Windows PC, which lacks the features that need macOS and its pictures.
    windows: bool,
}

type State<'a> = tauri::State<'a, Arc<AppState>>;

/// Describes the device. The interface asks at start and whenever it returns to the foreground.
#[tauri::command(async)]
fn device() -> Device {
    Device {
        phone: cfg!(mobile),
        windows: cfg!(windows),
    }
}

/// The Overview screen's history data.
#[tauri::command(async)]
fn overview(state: State<'_>) -> Result<Overview, String> {
    let (monthly_limit_gb, bits) = {
        let settings = lock(&state.settings);
        (settings.monthly_limit_gb, settings.speed_in_bits)
    };
    overview::load(&*state.store()?, &Local::now(), monthly_limit_gb, bits)
}

/// The menu bar popover's history data: totals, the period's top apps and the speed limit's state.
#[tauri::command(async)]
fn popover(state: State<'_>, period: Span) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "macos")]
    {
        let settings = lock(&state.settings).clone();
        let shown = popover::load(
            &*state.store()?,
            Local::now().date_naive(),
            period,
            &settings,
            state.costly(),
        )?;
        serde_json::to_value(shown).map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state, period);
        Err("The popover belongs to the Mac's menu bar.".to_string())
    }
}

/// Fits the popover's window to its content, `height` points tall.
#[tauri::command(async)]
fn popover_height(app: AppHandle, height: f64) {
    #[cfg(target_os = "macos")]
    popover::set_height(&app, height);
    #[cfg(not(target_os = "macos"))]
    let _ = (app, height);
}

/// Where the arrow that points at the menu bar item sits in the popover's panel, in points from the
/// panel's left edge.
#[tauri::command(async)]
fn popover_arrow(app: AppHandle) -> f64 {
    #[cfg(target_os = "macos")]
    {
        popover::arrow(&app)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        0.0
    }
}

/// The app's version, such as `1.0.0`.
#[tauri::command(async)]
fn version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Closes the popover.
#[tauri::command(async)]
fn hide_popover(app: AppHandle) {
    #[cfg(target_os = "macos")]
    popover::hide(&app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Closes the popover and shows the dashboard window, on the screen named by `section` if any.
#[tauri::command(async)]
fn open_dashboard(app: AppHandle, section: Option<String>) {
    #[cfg(target_os = "macos")]
    show_dashboard(&app, section);
    #[cfg(not(target_os = "macos"))]
    let _ = (app, section);
}

/// Closes the popover and shows the dashboard window, at the address `section` if one is given.
#[cfg(target_os = "macos")]
fn show_dashboard(app: &AppHandle, section: Option<String>) {
    popover::hide(app);
    if let Some(section) = section {
        let _ = app.emit_to("main", "navigate", section);
    }
    show_main_window(app);
}

/// The newer version of the app on offer, if there is one.
#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    #[cfg(desktop)]
    {
        updates::available(&app).await
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Ok(None)
    }
}

/// Installs the newer version and restarts into it.
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    if updates::install(&app).await?.is_some() {
        app.restart();
    }
    let _ = app;
    Ok(())
}

/// Quits the app.
#[tauri::command(async)]
fn quit(app: AppHandle) {
    app.exit(0);
}

/// A picture for the interface as PNG data: the SF Symbol called `name` (`kind` "symbol"), or the
/// icon of the app called `name` (`kind` "app").
#[tauri::command(async)]
fn picture(state: State<'_>, kind: String, name: String) -> Result<tauri::ipc::Response, String> {
    #[cfg(target_os = "macos")]
    {
        let png = match kind.as_str() {
            "symbol" => appkit::symbol_png(&name),
            "app" => {
                let paths = state
                    .store()
                    .and_then(|store| store.app_paths().map_err(charts::text))
                    .unwrap_or_default();
                appkit::app_icon_png(paths.get(&name).map(String::as_str))
            }
            _ => None,
        };
        png.map(tauri::ipc::Response::new)
            .ok_or_else(|| format!("There is no {kind} picture called {name}."))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state, kind, name);
        Err("Pictures come from macOS.".to_string())
    }
}

/// Live speed over the last five minutes.
#[tauri::command(async)]
fn live_chart(state: State<'_>) -> Chart {
    let bits = state.speed_in_bits();
    charts::live(lock(&state.history).iter(), bits)
}

/// Live speed over the last minute, for the menu bar popover.
#[tauri::command(async)]
fn recent_chart(state: State<'_>) -> Chart {
    let bits = state.speed_in_bits();
    charts::recent(lock(&state.history).iter(), bits)
}

/// Every app's usage over a period, in the chosen order; optionally only what costly connections carried.
#[tauri::command(async, rename_all = "snake_case")]
fn apps(state: State<'_>, period: Span, sort: Sort, costly_only: bool) -> Result<AppList, String> {
    apps::list(
        &*state.store()?,
        Local::now().date_naive(),
        period,
        sort,
        costly_only,
    )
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

/// The devices seen on the local network.
#[tauri::command(async)]
fn devices(state: State<'_>) -> Result<Devices, String> {
    let network = lock(&state.network).clone();
    devices::load(&*state.store()?, &network, &Local::now())
}

/// Scans the local network now; returns when the scan is done, or at once if one is already running.
#[tauri::command(async)]
fn scan_devices(state: State<'_>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        state.scan_devices();
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        Err("Devices are found on a Mac only.".to_string())
    }
}

/// Opens the Local Network page of System Settings, where the user lets Bandwise see devices.
#[tauri::command(async)]
fn open_local_network_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        const PAGE: &str =
            "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork";
        std::process::Command::new("/usr/bin/open")
            .arg(PAGE)
            .status()
            .map(|_| ())
            .map_err(|error| format!("Could not open System Settings: {error}"))
    }
    #[cfg(not(target_os = "macos"))]
    Err("Local Network access is a Mac setting.".to_string())
}

/// Sets the user's name for a device; a blank name clears it.
#[tauri::command(async)]
fn rename_device(state: State<'_>, mac: String, label: String) -> Result<(), String> {
    devices::rename(&*state.store()?, &mac, &label)?;
    state.revision.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// The speed tests run so far.
#[tauri::command(async)]
fn speed_tests(state: State<'_>) -> Result<SpeedTests, String> {
    speed_test::load(
        &*state.store()?,
        &Local::now(),
        state.speed_tests.is_running(),
    )
}

/// Runs a speed test (about 20 seconds and 80 MB) and saves its result.
#[tauri::command(async)]
fn run_speed_test(state: State<'_>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let (program, arguments) = speed_test::NETWORK_QUALITY;
        let now = Local::now().timestamp_millis() as f64 / 1000.0;
        let result = state.speed_tests.run(program, arguments, now);
        let saved = result.and_then(|test| {
            state
                .store()?
                .add_speed_test(&test)
                .map_err(|error| format!("Could not save the speed test: {error}"))
        });
        state.revision.fetch_add(1, Ordering::Relaxed);
        saved
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        Err("The speed test runs on a Mac only.".to_string())
    }
}

/// Turns the speed limit on or off with the caps in the settings. macOS asks for the administrator
/// password each time; dismissing that prompt leaves the speed limit as it was.
#[tauri::command(async)]
fn set_throttle(state: State<'_>, on: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let interface = system::default_route().map_or_else(String::new, |route| route.interface);
        let script = lock(&state.settings).throttle_script(on, &interface)?;
        match system::run_apple_script(&script) {
            Ok(()) => {}
            Err(error) if system::prompt_cancelled(&error) => return Ok(()),
            Err(error) => return Err(format!("Speed limit not changed: {error}")),
        }
        let mut settings = lock(&state.settings);
        settings.set_throttle(on, system::boot_time());
        state.save_settings(&settings)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state, on);
        Err("The speed limit works on a Mac only.".to_string())
    }
}

/// Makes the app start when the user logs in, or stops that.
#[tauri::command(async)]
fn set_open_at_login(app: AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let login = app.autolaunch();
        if enabled {
            login.enable()
        } else {
            login.disable()
        }
        .map_err(|error| format!("Could not change Open at login: {error}"))
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, enabled);
        Err("Open at login is set on a computer only.".to_string())
    }
}

/// The current settings and the app budgets.
#[tauri::command(async)]
fn settings(app: AppHandle, state: State<'_>) -> SettingsView {
    #[cfg(desktop)]
    let open_at_login = {
        use tauri_plugin_autostart::ManagerExt;
        app.autolaunch().is_enabled().unwrap_or(false)
    };
    #[cfg(not(desktop))]
    let open_at_login = {
        let _ = app;
        false
    };
    let (choices, throttle_on) = {
        let settings = lock(&state.settings);
        (settings.choices(), settings.throttle_on)
    };
    SettingsView {
        choices,
        // Settings stay usable when history is off; there are then no budgets to list.
        budgets: state
            .store()
            .and_then(|store| apps::budget_lines(&store))
            .unwrap_or_default(),
        throttle_on,
        open_at_login,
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
    #[cfg(desktop)]
    state.show_appearance();
    state.check_alerts();
    Ok(())
}

/// Shows the dashboard window. While it is open the app is in the Dock and the app switcher, with
/// its menus in the menu bar.
#[cfg(target_os = "macos")]
fn show_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let was_open = window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false);
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    if !was_open {
        // The menus of an app that has just left the menu bar stay dead until it is activated afresh.
        let _ = app.run_on_main_thread(appkit::yield_to_dock);
        std::thread::spawn(move || {
            std::thread::sleep(MENU_BAR_WAKE);
            let _ = window.set_focus();
        });
    }
}

/// The app's menus in the menu bar: About, the update check, Settings and Quit under its name, a
/// Window menu, and an Edit menu with only what its few text fields use. Without those Edit items
/// macOS gives the fields no cut, copy or paste shortcuts.
#[cfg(target_os = "macos")]
fn build_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem as Item, Submenu};

    let about = AboutMetadata {
        name: Some("Bandwise".to_string()),
        version: Some(app.package_info().version.to_string()),
        comments: Some("See where your internet goes.".to_string()),
        copyright: Some("Free and open source under the MIT licence.".to_string()),
        ..Default::default()
    };
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, Some("Cmd+,"))?;
    let updates = MenuItem::with_id(app, "updates", "Check for Updates…", true, None::<&str>)?;
    let app_menu = Submenu::with_items(
        app,
        "Bandwise",
        true,
        &[
            &Item::about(app, Some("About Bandwise"), Some(about))?,
            &updates,
            &Item::separator(app)?,
            &settings,
            &Item::separator(app)?,
            &Item::hide(app, Some("Hide Bandwise"))?,
            &Item::hide_others(app, None)?,
            &Item::show_all(app, None)?,
            &Item::separator(app)?,
            &Item::quit(app, Some("Quit Bandwise"))?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &Item::cut(app, None)?,
            &Item::copy(app, None)?,
            &Item::paste(app, None)?,
            &Item::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[&Item::minimize(app, None)?, &Item::close_window(app, None)?],
    )?;
    Menu::with_items(app, &[&app_menu, &edit, &window])
}

/// Shows the dashboard window and brings it to the front.
#[cfg(windows)]
fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Adds the notification-area icon: a click shows the dashboard, and its menu opens it or quits.
#[cfg(windows)]
fn build_tray(app: &AppHandle) -> tauri::Result<tauri::tray::TrayIcon> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open = MenuItem::with_id(app, "open", "Open Bandwise", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Bandwise")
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
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)
}

/// Shows the popover under the menu bar item without a click, once macOS has placed the item.
#[cfg(target_os = "macos")]
fn show_popover(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        for _ in 0..ITEM_PLACED_TRIES {
            let placed = app
                .tray_by_id(TRAY_ID)
                .and_then(|tray| tray.rect().ok().flatten())
                .filter(|item| item.size.to_physical::<f64>(1.0).height > 0.0);
            if let Some(item) = placed {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || popover::show(&handle, item));
                return;
            }
            std::thread::sleep(ITEM_PLACED_WAIT);
        }
    });
}

/// Brings the dashboard forward when it is open, and otherwise shows the popover: what opening the
/// app does while it is already running.
#[cfg(target_os = "macos")]
fn reopen(app: &AppHandle) {
    let dashboard_open = app.get_webview_window("main").is_some_and(|window| {
        window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false)
    });
    if dashboard_open {
        show_main_window(app);
    } else {
        show_popover(app);
    }
}

/// Adds the menu bar item; a click opens or closes the popover under it.
#[cfg(target_os = "macos")]
fn build_tray(app: &AppHandle) -> tauri::Result<tauri::tray::TrayIcon> {
    use tauri::tray::{MouseButtonState, TrayIconBuilder, TrayIconEvent};

    TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Bandwise: download and upload speed")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                popover::toggle(tray.app_handle(), rect);
            }
        })
        .build(app)
}

fn setup(app: &AppHandle) -> tauri::Result<()> {
    let state = Arc::new(AppState::open(app));
    app.manage(state.clone());
    #[cfg(target_os = "macos")]
    {
        // A menu bar app: no Dock icon. Opening it shows the popover, which leads to the dashboard;
        // a start at login shows nothing.
        app.set_activation_policy(tauri::ActivationPolicy::Accessory)?;
        build_tray(app)?;
        popover::build(app)?;
        if !std::env::args().any(|argument| argument == LOGIN_ARGUMENT) {
            show_popover(app);
        }
        if notify::available() {
            // A clicked alert opens the Apps screen, on the app the alert was about if it was about one.
            let handle = app.clone();
            notify::start(move |about| {
                let section = about.map_or_else(|| "apps".to_string(), |name| apps::address(&name));
                show_dashboard(&handle, Some(section));
            });
        }
        let watcher = state.clone();
        costly::watch(move |reason| watcher.set_costly(reason));
        let scanner = state.clone();
        std::thread::spawn(move || {
            loop {
                if lock(&scanner.settings).scan_devices {
                    scanner.scan_devices();
                }
                std::thread::sleep(SCAN_INTERVAL);
            }
        });
    }
    #[cfg(windows)]
    {
        // The app lives in the notification area. Opening it shows the dashboard; a start at login
        // shows nothing.
        build_tray(app)?;
        if !std::env::args().any(|argument| argument == LOGIN_ARGUMENT) {
            show_main_window(app);
        }
    }
    state.update_menu_bar();
    #[cfg(desktop)]
    state.show_appearance();
    // A debug build is not what the releases replace.
    #[cfg(desktop)]
    if !cfg!(debug_assertions) {
        updates::watch(app.clone(), state.clone());
    }

    let shared = state.clone();
    let sampler = Sampler::start(state, move |reading: Reading| shared.publish(reading));
    app.manage(sampler);
    Ok(())
}

/// Builds and runs the app until it quits.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Registered first, as the plugin asks: opening the app while it runs shows the running copy.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        show_main_window(app);
    }));
    let builder = builder.plugin(tauri_plugin_notification::init());
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec![LOGIN_ARGUMENT]),
    ));
    let builder = builder
        .setup(|app| Ok(setup(app.handle())?))
        .invoke_handler(tauri::generate_handler![
            device,
            overview,
            popover,
            popover_height,
            popover_arrow,
            version,
            hide_popover,
            open_dashboard,
            check_update,
            install_update,
            quit,
            picture,
            live_chart,
            recent_chart,
            apps,
            app_detail,
            set_budget,
            remove_budget,
            activity,
            devices,
            scan_devices,
            open_local_network_settings,
            rename_device,
            speed_tests,
            run_speed_test,
            settings,
            set_settings,
            set_throttle,
            set_open_at_login
        ]);
    // Both menu items lead to the Settings screen; the update check also starts there at once.
    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(build_menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "settings" => show_dashboard(app, Some("settings".to_string())),
            "updates" => show_dashboard(app, Some("settings/update".to_string())),
            _ => {}
        });
    #[cfg(desktop)]
    let builder = builder.on_window_event(|window, event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = window.hide();
            #[cfg(target_os = "macos")]
            if window.label() == "main" {
                let _ = window
                    .app_handle()
                    .set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
        }
        #[cfg(target_os = "macos")]
        tauri::WindowEvent::Focused(false) if window.label() == popover::LABEL => {
            popover::hide(window.app_handle());
        }
        _ => {}
    });
    match builder.build(tauri::generate_context!()) {
        Ok(app) => app.run(|app, event| match event {
            RunEvent::Exit => {
                if let Some(sampler) = app.try_state::<Sampler>() {
                    sampler.stop();
                }
                if let Some(state) = app.try_state::<Arc<AppState>>() {
                    state.speed_tests.stop();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => reopen(app),
            _ => {}
        }),
        Err(error) => {
            eprintln!("Bandwise could not start: {error}");
            std::process::exit(1);
        }
    }
}
