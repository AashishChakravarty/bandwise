//! The menu bar popover: its data, and the small window that opens under the menu bar item and
//! closes when it loses focus.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use bandwise_core::{Store, date_key, format_bytes, format_rate};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::appkit::PointerScreen;
use crate::apps::Span;
use crate::charts::{next_day, text};
use crate::lock;
use crate::overview::{self, AppRow, LimitUse, TOP_APPS, Total, app_rows};
use crate::settings::Settings;

pub const LABEL: &str = "popover";
/// The panel's width in points, as in the interface's styles.
const WIDTH: f64 = 360.0;
/// Clear space around the panel inside the window, where the interface draws the panel's shadow.
const MARGIN: f64 = 24.0;
/// The height of the arrow that points at the menu bar item, drawn in clear space above the panel.
const ARROW: f64 = 11.0;
/// The nearest the arrow's centre comes to the panel's left or right edge.
const ARROW_INSET: f64 = 28.0;
/// The nearest the panel comes to a screen's left or right edge.
const EDGE: f64 = 12.0;
const START_HEIGHT: f64 = 480.0;
const MAX_HEIGHT: f64 = 900.0;
/// A click on the menu bar item while the popover is open first takes its focus away, which closes
/// it; a click this soon after that must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(300);
/// The event that tells the interface the window was shown (`true`) or is about to hide (`false`).
const SHOWN_EVENT: &str = "popover";
/// How long the window stays up after `SHOWN_EVENT` says it is closing, so the panel can fade out.
const CLOSE_FADE: Duration = Duration::from_millis(150);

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
    pub today: Total,
    pub month: Total,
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
    let (from, to) = span.range(today);
    let apps = store.usage_by_app(&from, &to, false).map_err(text)?;
    Ok(Popover {
        today: overview::total(store, today, today)?,
        month_limit: overview::limit_use(
            month.rx.saturating_add(month.tx),
            settings.monthly_limit_gb,
        ),
        month,
        costly,
        apps: app_rows(&apps, TOP_APPS),
        throttle_on: settings.throttle_on,
        throttle_text: format!(
            "↓ {}  ↑ {}",
            cap_text(settings.throttle_down_mbps, settings.speed_in_bits),
            cap_text(settings.throttle_up_mbps, settings.speed_in_bits)
        ),
    })
}

/// When the popover last began to close.
#[derive(Default)]
pub struct Hidden(Mutex<Option<Instant>>);

/// Where the arrow was put when the popover last opened; see `arrow`.
struct Arrow(Mutex<f64>);

/// Makes the popover's window, hidden until the menu bar item is clicked.
pub fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    app.manage(Hidden::default());
    app.manage(Arrow(Mutex::new(WIDTH / 2.0)));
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

/// Where the window's left edge goes and where the arrow's centre sits in the panel, for a menu bar
/// item centred at `centre` on a screen spanning `screen_left..screen_right`, all in points: the
/// panel is centred under the item and moved as far as needed to stay on the screen.
fn layout(centre: f64, screen_left: f64, screen_right: f64) -> (f64, f64) {
    let panel_left = (centre - WIDTH / 2.0)
        .min(screen_right - WIDTH - EDGE)
        .max(screen_left + EDGE);
    let arrow = (centre - panel_left).clamp(ARROW_INSET, WIDTH - ARROW_INSET);
    (panel_left - MARGIN, arrow)
}

/// The item's centre in points on the screen: the reported item's when `pointer_x` is inside it,
/// otherwise the pointer itself.
fn item_centre(reported_x: f64, reported_width: f64, screen: &PointerScreen) -> f64 {
    let left = reported_x / screen.scale;
    let width = reported_width / screen.scale;
    if (left..=left + width).contains(&screen.pointer_x) {
        left + width / 2.0
    } else {
        screen.pointer_x
    }
}

/// Shows the popover under the menu bar item at `item`, or hides it when it is showing.
pub fn toggle(app: &AppHandle, item: Rect) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if closed_just_now(*lock(&app.state::<Hidden>().0)) {
        return;
    }
    if window.is_visible().unwrap_or(false) {
        hide(app);
        return;
    }
    // The reported rectangle belongs to one screen's copy of the item, in that screen's pixels, so the
    // screen that was clicked comes from the pointer.
    open(app, &window, item, crate::appkit::pointer_screen());
}

/// Shows the popover under the menu bar item at `item` when nothing was clicked, as when the app
/// is opened.
pub fn show(app: &AppHandle, item: Rect) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        return;
    }
    let left = item.position.to_physical::<f64>(1.0).x;
    let width = item.size.to_physical::<f64>(1.0).width;
    open(app, &window, item, crate::appkit::item_screen(left, width));
}

/// Places the window under the item on `screen`, laid out in points, and shows it. Without a screen
/// the item's own rectangle and its monitor are used.
fn open(app: &AppHandle, window: &WebviewWindow, item: Rect, screen: Option<PointerScreen>) {
    let position = item.position.to_physical::<f64>(1.0);
    let size = item.size.to_physical::<f64>(1.0);
    let (centre, left, right, menu_bar_bottom) = match screen {
        Some(screen) => (
            item_centre(position.x, size.width, &screen),
            screen.left,
            screen.right,
            screen.menu_bar_bottom,
        ),
        None => {
            let monitor = app
                .monitor_from_point(position.x, position.y)
                .ok()
                .flatten();
            let (scale, left, right) = monitor.map_or((1.0, 0.0, f64::MAX), |monitor| {
                let scale = monitor.scale_factor();
                let left = f64::from(monitor.position().x) / scale;
                (scale, left, left + f64::from(monitor.size().width) / scale)
            });
            (
                (position.x + size.width / 2.0) / scale,
                left,
                right,
                (position.y + size.height) / scale,
            )
        }
    };
    let (x, arrow) = layout(centre, left, right);
    *lock(&app.state::<Arrow>().0) = arrow;
    let _ = window.set_position(LogicalPosition::new(x, menu_bar_bottom));
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit_to(LABEL, SHOWN_EVENT, true);
}

/// Where the arrow's centre is in the panel, in points from the panel's left edge.
pub fn arrow(app: &AppHandle) -> f64 {
    *lock(&app.state::<Arrow>().0)
}

/// Whether a close that began at `closed` is still fading out, or so recent that the click which
/// caused it may still be arriving.
fn closed_just_now(closed: Option<Instant>) -> bool {
    closed.is_some_and(|at| at.elapsed() < CLOSE_FADE + REOPEN_GUARD)
}

/// Closes the popover: the interface fades the panel out, then the window hides.
pub fn hide(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    {
        let state = app.state::<Hidden>();
        let mut closed = lock(&state.0);
        if closed_just_now(*closed) {
            return;
        }
        *closed = Some(Instant::now());
    }
    let _ = app.emit_to(LABEL, SHOWN_EVENT, false);
    thread::spawn(move || {
        thread::sleep(CLOSE_FADE);
        let _ = window.hide();
    });
}

/// Fits the window to the panel's height in points, as the interface measured it.
pub fn set_height(app: &AppHandle, height: f64) {
    if let Some(window) = app.get_webview_window(LABEL)
        && height.is_finite()
    {
        let height = ARROW + height.clamp(1.0, MAX_HEIGHT) + MARGIN;
        let _ = window.set_size(LogicalSize::new(WIDTH + 2.0 * MARGIN, height));
    }
}

/// A speed limit, which is kept in megabits per second, in the unit chosen in Settings.
fn cap_text(megabits_per_second: u32, bits: bool) -> String {
    const BYTES_PER_MEGABIT: i64 = 125_000;
    format_rate(i64::from(megabits_per_second) * BYTES_PER_MEGABIT, bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_is_found_on_the_screen_that_was_clicked() {
        let screen = |pointer_x| PointerScreen {
            left: 1512.0,
            right: 3432.0,
            menu_bar_bottom: 25.0,
            scale: 2.0,
            pointer_x,
        };
        assert_eq!(item_centre(3200.0, 300.0, &screen(1650.0)), 1675.0);
        assert_eq!(item_centre(3200.0, 300.0, &screen(2500.0)), 2500.0);
    }

    #[test]
    fn a_close_blocks_another_until_the_fade_and_the_guard_have_passed() {
        let now = Instant::now();
        assert!(!closed_just_now(None));
        assert!(closed_just_now(Some(now)));
        assert!(!closed_just_now(now.checked_sub(CLOSE_FADE + REOPEN_GUARD)));
    }

    #[test]
    fn the_panel_opens_under_the_item_and_stays_on_screen() {
        // Centred under the item, with the arrow in the middle of the 360-point panel.
        assert_eq!(layout(1000.0, 0.0, 1440.0), (796.0, 180.0));
        // Near the right edge the panel stops 12 points short and the arrow follows the item.
        assert_eq!(layout(1380.0, 0.0, 1440.0), (1044.0, 312.0));
        assert_eq!(layout(1436.0, 0.0, 1440.0), (1044.0, 332.0));
        // A second screen to the left of the main one.
        assert_eq!(layout(-1900.0, -1920.0, 0.0), (-1932.0, 28.0));
        assert_eq!(layout(-525.0, -1920.0, 0.0), (-729.0, 180.0));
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
                .add_usage(hour, &[(app, rx, rx / 2)], costly)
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
        assert_eq!(shown.today.total_text, "4.5 KB");
        assert_eq!(shown.today.rx_text, "3.0 KB");
        assert_eq!(shown.today.tx_text, "1.5 KB");
        assert_eq!(shown.month.total_text, "10.5 KB");
        assert_eq!((shown.apps[0].rx, shown.apps[0].tx), (2048, 1024));
        assert_eq!(
            (
                shown.apps[0].rx_text.as_str(),
                shown.apps[0].tx_text.as_str()
            ),
            ("2.0 KB", "1.0 KB")
        );
        assert_eq!(shown.month_limit.expect("limit").limit_text, "2 GB");
        assert!(shown.costly.is_none());
        assert_eq!(shown.apps.len(), 2);
        assert_eq!(shown.throttle_text, "↓ 1.2 MB/s  ↑ 610 KB/s");
        assert!(cap_text(10, true).ends_with("Mbps"));

        let week =
            load(&store, today, Span::Week, &settings, Some("Low Data Mode")).expect("popover");
        let apps: Vec<&str> = week.apps.iter().map(|app| app.app.as_str()).collect();
        assert_eq!(apps, ["Music", "Mail", "Safari", "Zoom"]);
        let costly = week.costly.expect("costly");
        assert_eq!(
            costly.detail,
            "Low Data Mode · 1.5 KB used on costly connections today"
        );
        assert_eq!(costly.apps[0].app, "Zoom");
        drop(store);
        remove();
    }
}
