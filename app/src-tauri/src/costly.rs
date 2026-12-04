//! Tells when the connection is costly (Personal Hotspot, cellular or Low Data Mode), as macOS's
//! Network framework reports it for the current network path.

use std::ffi::{c_char, c_void};

use block2::{Block, RcBlock};

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
    fn nw_path_monitor_set_update_handler(
        monitor: *mut c_void,
        handler: &Block<dyn Fn(*mut c_void)>,
    );
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_is_expensive(path: *mut c_void) -> bool;
    fn nw_path_is_constrained(path: *mut c_void) -> bool;
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> *mut c_void;
}

/// Why a path is costly, or `None` when it is not.
fn reason(constrained: bool, expensive: bool) -> Option<&'static str> {
    if constrained {
        Some("Low Data Mode")
    } else if expensive {
        Some("Personal Hotspot or cellular")
    } else {
        None
    }
}

/// Calls `on_change` from a background queue with the current path's cost, now and whenever the
/// network changes, for as long as the app runs.
pub fn watch(on_change: impl Fn(Option<&'static str>) + Send + 'static) {
    let handler = RcBlock::new(move |path: *mut c_void| {
        // SAFETY: the monitor passes its handler a valid path object.
        let (constrained, expensive) =
            unsafe { (nw_path_is_constrained(path), nw_path_is_expensive(path)) };
        on_change(reason(constrained, expensive));
    });
    // SAFETY: the label is NUL-terminated and a null attribute makes a serial queue. The monitor
    // copies the handler and retains the queue; the monitor itself is never released, so it keeps
    // watching until the app exits.
    unsafe {
        let monitor = nw_path_monitor_create();
        nw_path_monitor_set_queue(
            monitor,
            dispatch_queue_create(c"bandwise.path".as_ptr(), std::ptr::null()),
        );
        nw_path_monitor_set_update_handler(monitor, &handler);
        nw_path_monitor_start(monitor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn low_data_mode_is_named_before_an_expensive_path() {
        assert_eq!(reason(false, false), None);
        assert_eq!(reason(false, true), Some("Personal Hotspot or cellular"));
        assert_eq!(reason(true, false), Some("Low Data Mode"));
        assert_eq!(reason(true, true), Some("Low Data Mode"));
    }

    #[test]
    fn the_monitor_reports_the_current_path_at_once() {
        let (sender, receiver) = mpsc::channel();
        watch(move |reason| {
            let _ = sender.send(reason);
        });
        let first = receiver.recv_timeout(Duration::from_secs(5));
        assert!(first.is_ok(), "no path update within 5 seconds");
    }
}
