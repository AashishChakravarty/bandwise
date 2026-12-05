//! The menu bar popover: its data, and the small window that opens under the menu bar item and
//! closes when it loses focus.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use bandwise_core::{Store, date_key, format_bytes};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, Rect, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::apps::Span;
use crate::charts::{next_day, text};
use crate::overview::{self, AppRow, LimitUse, TOP_APPS, app_rows};
use crate::settings::Settings;

pub const LABEL: &str = "popover";
/// The panel's width in points, as in the interface's styles.
const WIDTH: f64 = 360.0;
/// Clear space around the panel inside the window, where the interface draws the panel's shadow.
const MARGIN: f64 = 24.0;
const START_HEIGHT: f64 = 480.0;
const MAX_HEIGHT: f64 = 900.0;
/// A click on the menu bar item while the popover is open first takes its focus away, which closes
/// it; a click this soon after that must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(300);

const COSTLY_APPS: usize = 3;

/// Shown while the connection is costly: what such connections carried today, and for which apps.
#[derive(Debug, Serialize)]
pub struct Costly {
    pub detail: String,
    pub apps: Vec<AppRow>,
}

/// Everything the popover shows from stored history and the settings.
#[derive(Debug, Serialize)]
pub struct Popover {
    pub today_text: String,
    pub month_text: String,
    pub month_limit: Option<LimitUse>,
    pub costly: Option<Costly>,
    /// The period's top apps.
    pub apps: Vec<AppRow>,
    pub throttle_on: bool,
    pub throttle_text: String,
}

/// Reads the popover's data as of `today`. `costly_reason` says why the current connection is
/// costly, if it is.
pub fn load(
    store: &Store,
    today: NaiveDate,
    span: Span,
    settings: &Settings,
    costly_reason: Option<&str>,
) -> Result<Popover, String> {
    let month = overview::total(store, today.with_day(1).unwrap_or(today), today)?;
    let tomorrow = date_key(next_day(today));
    let costly = costly_reason
        .map(|reason| {
            let apps = store
                .usage_by_app(&date_key(today), &tomorrow, true)
                .map_err(text)?;
            let used = apps
                .iter()
                .fold(0i64, |sum, app| sum.saturating_add(app.total()));
            Ok::<_, String>(Costly {
                detail: format!(
                    "{reason} · {} used on costly connections today",
                    format_bytes(used)
                ),
                apps: app_rows(&apps, COSTLY_APPS),
            })
        })
        .transpose()?;
    let apps = store
        .usage_by_app(&span.range(today).0, &tomorrow, false)
        .map_err(text)?;
    Ok(Popover {
        today_text: overview::total(store, today, today)?.total_text,
        month_limit: overview::limit_use(
            month.rx.saturating_add(month.tx),
            settings.monthly_limit_gb,
        ),
        month_text: month.total_text,
        costly,
        apps: app_rows(&apps, TOP_APPS),
        throttle_on: settings.throttle_on,
        throttle_text: format!(
            "{} Mbps down, {} Mbps up",
            settings.throttle_down_mbps, settings.throttle_up_mbps
        ),
    })
}

/// When the popover was last hidden.
#[derive(Default)]
pub struct Hidden(Mutex<Option<Instant>>);

/// Makes the popover's window, hidden until the menu bar item is clicked.
pub fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    app.manage(Hidden::default());
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html?popover=1".into()))
        .title("Bandwise")
        .inner_size(WIDTH + 2.0 * MARGIN, START_HEIGHT)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .visible(false)
        .build()
}

/// Where the window's top left goes for a menu bar item at `item` on a screen spanning
/// `screen_left..screen_right`, all in physical pixels: the panel's left edge under the item's, moved
/// left as far as needed to stay on the screen.
fn origin(item: &PhysicalRect, screen_left: f64, screen_right: f64, scale: f64) -> (f64, f64) {
    let margin = MARGIN * scale;
    let panel = WIDTH * scale;
    let left = item
        .x
        .min(screen_right - panel - margin / 2.0)
        .max(screen_left);
    (left - margin, item.y + item.height)
}

struct PhysicalRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// A screen's top-left corner in physical pixels and its scale factor.
#[derive(Clone, Copy, PartialEq)]
struct Screen {
    x: f64,
    y: f64,
    scale: f64,
}

/// The item's rectangle on the screen that was clicked. macOS shows the item on every screen but
/// reports the rectangle of one copy, so on another screen the item is taken to be centred on the click.
fn item_on(clicked: Screen, reported: Screen, item: PhysicalRect, click_x: f64) -> PhysicalRect {
    if clicked == reported {
        return item;
    }
    let ratio = clicked.scale / reported.scale;
    let width = item.width * ratio;
    PhysicalRect {
        x: click_x - width / 2.0,
        y: clicked.y + (item.y - reported.y) * ratio,
        width,
        height: item.height * ratio,
    }
}

/// Shows the popover under the menu bar item at `item` on the screen that was clicked at `click`, or
/// hides it when it is showing.
pub fn toggle(app: &AppHandle, item: Rect, click: PhysicalPosition<f64>) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        hide(app);
        return;
    }
    let just_hidden = app
        .state::<Hidden>()
        .0
        .lock()
        .ok()
        .and_then(|hidden| *hidden)
        .is_some_and(|at| at.elapsed() < REOPEN_GUARD);
    if just_hidden {
        return;
    }
    let position = item.position.to_physical::<f64>(1.0);
    let size = item.size.to_physical::<f64>(1.0);
    let item = PhysicalRect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let screen = |monitor: &tauri::Monitor| Screen {
        x: f64::from(monitor.position().x),
        y: f64::from(monitor.position().y),
        scale: monitor.scale_factor(),
    };
    let reported = app.monitor_from_point(item.x, item.y).ok().flatten();
    let monitor = app
        .monitor_from_point(click.x, click.y)
        .ok()
        .flatten()
        .or_else(|| reported.clone());
    let item = match (&monitor, &reported) {
        (Some(clicked), Some(reported)) => {
            item_on(screen(clicked), screen(reported), item, click.x)
        }
        _ => item,
    };
    let (scale, screen_left, screen_right) = monitor.map_or((1.0, 0.0, f64::MAX), |monitor| {
        let left = f64::from(monitor.position().x);
        (
            monitor.scale_factor(),
            left,
            left + f64::from(monitor.size().width),
        )
    });
    let (x, y) = origin(&item, screen_left, screen_right, scale);
    let _ = window.set_position(PhysicalPosition::new(x, y));
    let _ = window.show();
    let _ = window.set_focus();
}

/// Hides the popover and notes when, for the guard against an immediate reopen.
pub fn hide(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let _ = window.hide();
    if let Ok(mut hidden) = app.state::<Hidden>().0.lock() {
        *hidden = Some(Instant::now());
    }
}

/// Fits the window to the panel's height in points, as the interface measured it.
pub fn set_height(app: &AppHandle, height: f64) {
    if let Some(window) = app.get_webview_window(LABEL)
        && height.is_finite()
    {
        let height = height.clamp(1.0, MAX_HEIGHT) + MARGIN;
        let _ = window.set_size(LogicalSize::new(WIDTH + 2.0 * MARGIN, height));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_moves_to_the_screen_that_was_clicked() {
        let main = Screen {
            x: 0.0,
            y: 0.0,
            scale: 2.0,
        };
        let second = Screen {
            x: 3024.0,
            y: -200.0,
            scale: 1.0,
        };
        let item = || PhysicalRect {
            x: 2000.0,
            y: 0.0,
            width: 300.0,
            height: 48.0,
        };

        let same = item_on(main, main, item(), 2100.0);
        assert_eq!((same.x, same.y, same.height), (2000.0, 0.0, 48.0));

        let moved = item_on(second, main, item(), 4000.0);
        assert_eq!(
            (moved.x, moved.y, moved.width, moved.height),
            (3925.0, -200.0, 150.0, 24.0)
        );
    }

    #[test]
    fn the_panel_opens_under_the_item_and_stays_on_screen() {
        let item = |x| PhysicalRect {
            x,
            y: 0.0,
            width: 300.0,
            height: 48.0,
        };
        // 2x screen 3000 px wide: the panel is 720 px and the margin 48 px.
        assert_eq!(origin(&item(1000.0), 0.0, 3000.0, 2.0), (952.0, 48.0));
        assert_eq!(origin(&item(2900.0), 0.0, 3000.0, 2.0), (2208.0, 48.0));
        // A second screen to the left of the main one.
        assert_eq!(origin(&item(-1900.0), -1920.0, 0.0, 1.0), (-1924.0, 48.0));
        assert_eq!(origin(&item(-100.0), -1920.0, 0.0, 1.0), (-396.0, 48.0));
    }

    #[test]
    fn the_popover_sums_today_the_month_and_the_chosen_period() {
        let path = std::env::temp_dir().join(format!(
            "bandwise-app-{}-popover.sqlite",
            std::process::id()
        ));
        let remove = || {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
        };
        remove();
        let store = Store::open(&path).expect("store");
        let add = |hour: &str, app: &str, rx: i64, costly: bool| {
            store
                .add_usage(hour, &[(app, rx, 0)], costly)
                .expect("usage");
        };
        add("2026-12-04 09", "Safari", 2048, false);
        add("2026-12-04 10", "Zoom", 1024, true);
        add("2026-12-01 10", "Mail", 4096, false);
        add("2026-11-29 10", "Music", 8192, false);
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).expect("date");
        let settings = Settings {
            monthly_limit_gb: 2.0,
            ..Settings::default()
        };

        let shown = load(&store, today, Span::Today, &settings, None).expect("popover");
        assert_eq!(shown.today_text, "3.0 KB");
        assert_eq!(shown.month_text, "7.0 KB");
        assert_eq!(shown.month_limit.expect("limit").limit_text, "2 GB");
        assert!(shown.costly.is_none());
        assert_eq!(shown.apps.len(), 2);
        assert_eq!(shown.throttle_text, "10 Mbps down, 5 Mbps up");

        let week =
            load(&store, today, Span::Week, &settings, Some("Low Data Mode")).expect("popover");
        let apps: Vec<&str> = week.apps.iter().map(|app| app.app.as_str()).collect();
        assert_eq!(apps, ["Music", "Mail", "Safari", "Zoom"]);
        let costly = week.costly.expect("costly");
        assert_eq!(
            costly.detail,
            "Low Data Mode · 1.0 KB used on costly connections today"
        );
        assert_eq!(costly.apps[0].app, "Zoom");
        drop(store);
        remove();
    }
}
