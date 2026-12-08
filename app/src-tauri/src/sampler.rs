//! Samples live speed and per-app traffic and saves it to the store. macOS reads the interface byte
//! counters and runs `nettop`; Windows copies the system's own records and reads its adapters'
//! counters (`windows.rs`); other platforms get a sampler that reports nothing.

use serde::Serialize;

/// Seconds between live readings, and between nettop's per-app blocks.
pub const INTERVAL_SECS: u64 = 2;

/// An app's current download and upload rate in bytes per second.
#[derive(Debug, Clone, Serialize)]
pub struct AppRate {
    pub app: String,
    pub down: i64,
    pub up: i64,
}

/// One live reading: this device's rates in bytes per second and the active apps, fastest first.
#[derive(Debug, Clone)]
pub struct Reading {
    pub down: i64,
    pub up: i64,
    pub apps: Vec<AppRate>,
}

pub use platform::Sampler;

#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

#[cfg(target_os = "macos")]
mod platform {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::process::{ChildStdin, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use bandwise_core::{NettopStream, ProcSample, app_bundle_path, app_name, hour_key};
    use chrono::Local;

    use super::{AppRate, INTERVAL_SECS, Reading};
    use crate::{AppState, lock};

    // nettop busy-loops at full CPU once its stdin hits end-of-file, and it outlives a crashed app.
    // The shell watches our pipe instead: when the app exits for any reason `cat` returns and nettop is killed.
    const WATCHDOG: &str = "exec 3<&0; /usr/bin/nettop \"$@\" <&3 & n=$!; cat >/dev/null; kill $n";

    /// The running sampler; `stop` ends nettop.
    pub struct Sampler {
        nettop_stdin: Mutex<Option<ChildStdin>>,
    }

    impl Sampler {
        /// Starts nettop and the speed loop. `on_reading` is called every `INTERVAL_SECS` from a
        /// background thread. A failure to start is reported through `state` and leaves live speed running.
        pub fn start(
            state: Arc<AppState>,
            on_reading: impl Fn(Reading) + Send + 'static,
        ) -> Sampler {
            let rates = Arc::new(Mutex::new(Vec::new()));
            let nettop_stdin = start_nettop(state.clone(), rates.clone())
                .map_err(|error| {
                    state.set_problem(format!("Could not start per-app tracking: {error}"));
                })
                .ok();
            thread::spawn(move || watch_speed(&state, &rates, on_reading));
            Sampler {
                nettop_stdin: Mutex::new(nettop_stdin),
            }
        }

        /// Closes the watchdog's pipe, which makes the shell kill nettop.
        pub fn stop(&self) {
            lock(&self.nettop_stdin).take();
        }
    }

    fn start_nettop(
        state: Arc<AppState>,
        rates: Arc<Mutex<Vec<AppRate>>>,
    ) -> io::Result<ChildStdin> {
        // nettop buffers its output when writing to a pipe, so it gets a pseudo-terminal instead.
        let (primary, replica) = open_pty()?;
        let mut child = Command::new("/bin/sh")
            .args(["-c", WATCHDOG, "sh", "-P", "-x", "-d", "-L", "0", "-s"])
            .arg(INTERVAL_SECS.to_string())
            .args(["-t", "wifi", "-t", "wired", "-J", "bytes_in,bytes_out"])
            .stdin(Stdio::piped())
            .stdout(replica)
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("nettop has no input pipe"))?;
        thread::spawn(move || {
            read_nettop(File::from(primary), &state, &rates);
            let _ = child.wait();
        });
        Ok(stdin)
    }

    fn open_pty() -> io::Result<(OwnedFd, OwnedFd)> {
        let (mut primary, mut replica) = (0, 0);
        // SAFETY: openpty writes only the two descriptors; its name, termios and size may be null.
        let status = unsafe {
            libc::openpty(
                &mut primary,
                &mut replica,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: openpty succeeded, so both descriptors are open and nothing else owns them.
        let pair = unsafe { (OwnedFd::from_raw_fd(primary), OwnedFd::from_raw_fd(replica)) };
        for fd in [&pair.0, &pair.1] {
            // SAFETY: the descriptor is open; the flag keeps the child from inheriting a spare copy.
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        Ok(pair)
    }

    /// Feeds nettop's output to the parser until the pseudo-terminal closes.
    fn read_nettop(mut output: File, state: &AppState, rates: &Mutex<Vec<AppRate>>) {
        let mut stream = NettopStream::new();
        let mut known_paths = state
            .store()
            .ok()
            .and_then(|store| store.app_paths().ok())
            .unwrap_or_default();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match output.read(&mut chunk) {
                Ok(0) => break,
                Ok(length) => {
                    for block in stream.feed(&chunk[..length]) {
                        ingest(block, state, rates, &mut known_paths);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        lock(rates).clear();
        state.set_problem("Per-app tracking stopped; quit and reopen the app.".to_string());
    }

    /// Publishes one block's per-app rates and adds its bytes to the current hour.
    fn ingest(
        block: Vec<ProcSample>,
        state: &AppState,
        rates: &Mutex<Vec<AppRate>>,
        known_paths: &mut HashMap<String, String>,
    ) {
        let mut per_app: HashMap<String, (i64, i64)> = HashMap::new();
        let mut new_paths = Vec::new();
        for sample in block {
            let path = process_path(sample.pid);
            let name = app_name(path.as_deref(), &sample.name);
            let bytes = per_app.entry(name.clone()).or_default();
            bytes.0 = bytes.0.saturating_add(sample.rx);
            bytes.1 = bytes.1.saturating_add(sample.tx);
            if let Some(icon_path) = app_bundle_path(path.as_deref()).or(path)
                && known_paths.get(&name) != Some(&icon_path)
            {
                known_paths.insert(name.clone(), icon_path.clone());
                new_paths.push((name, icon_path));
            }
        }

        let interval = INTERVAL_SECS as i64;
        let mut current: Vec<AppRate> = per_app
            .iter()
            .map(|(app, bytes)| AppRate {
                app: app.clone(),
                down: bytes.0 / interval,
                up: bytes.1 / interval,
            })
            .collect();
        current.sort_by_key(|rate| std::cmp::Reverse(rate.down.saturating_add(rate.up)));
        *lock(rates) = current;

        if per_app.is_empty() {
            return;
        }
        let Ok(store) = state.store() else { return };
        let rows: Vec<(&str, i64, i64)> = per_app
            .iter()
            .map(|(app, bytes)| (app.as_str(), bytes.0, bytes.1))
            .collect();
        let saved = store
            .add_usage(&hour_key(&Local::now()), &rows, state.costly().is_some())
            .and_then(|()| {
                new_paths
                    .iter()
                    .try_for_each(|(app, path)| store.set_app_path(app, path))
            });
        drop(store);
        match saved {
            Ok(()) => state.usage_saved(),
            Err(error) => state.set_problem(format!("Could not save usage: {error}")),
        }
    }

    /// Reads the interface counters every interval, records the hour's peak and reports the reading.
    fn watch_speed(state: &AppState, rates: &Mutex<Vec<AppRate>>, on_reading: impl Fn(Reading)) {
        let mut last: Option<((u32, u32), Instant)> = None;
        let mut peak_hour = String::new();
        let mut peak = (0i64, 0i64);
        loop {
            thread::sleep(Duration::from_secs(INTERVAL_SECS));
            let Some(now) = interface_counters() else {
                continue;
            };
            let at = Instant::now();
            let Some((before, since)) = last.replace((now, at)) else {
                continue;
            };
            let seconds = at.duration_since(since).as_secs_f64();
            // Wrapping subtraction: the kernel's interface counters are 32-bit and roll over at 4 GB.
            let down = (f64::from(now.0.wrapping_sub(before.0)) / seconds) as i64;
            let up = (f64::from(now.1.wrapping_sub(before.1)) / seconds) as i64;

            let hour = hour_key(&Local::now());
            if hour != peak_hour {
                peak_hour = hour;
                peak = (0, 0);
            }
            if down > peak.0 || up > peak.1 {
                peak = (peak.0.max(down), peak.1.max(up));
                if let Ok(store) = state.store()
                    && let Err(error) = store.record_peak(&peak_hour, peak.0, peak.1)
                {
                    drop(store);
                    state.set_problem(format!("Could not save usage: {error}"));
                }
            }
            on_reading(Reading {
                down,
                up,
                apps: lock(rates).clone(),
            });
        }
    }

    /// Received and sent bytes summed over the Ethernet and Wi-Fi interfaces, or `None` if they cannot be read.
    // shortcut: counts every `en*` interface, upgrade to the default-route interface if a VPN or bridge skews it.
    fn interface_counters() -> Option<(u32, u32)> {
        let mut list = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `list` with a linked list that stays valid until freeifaddrs.
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return None;
        }
        let (mut rx, mut tx) = (0u32, 0u32);
        let mut cursor = list;
        while !cursor.is_null() {
            // SAFETY: `cursor` is a non-null node of the list, whose pointers are null or valid.
            unsafe {
                let entry = &*cursor;
                if !entry.ifa_addr.is_null()
                    && !entry.ifa_data.is_null()
                    && i32::from((*entry.ifa_addr).sa_family) == libc::AF_LINK
                    && CStr::from_ptr(entry.ifa_name).to_bytes().starts_with(b"en")
                {
                    let data = &*entry.ifa_data.cast::<libc::if_data>();
                    rx = rx.wrapping_add(data.ifi_ibytes);
                    tx = tx.wrapping_add(data.ifi_obytes);
                }
                cursor = entry.ifa_next;
            }
        }
        // SAFETY: `list` came from getifaddrs and is not used again.
        unsafe { libc::freeifaddrs(list) };
        Some((rx, tx))
    }

    /// The executable path of a running process, if it is still alive and visible to us.
    fn process_path(pid: i32) -> Option<String> {
        let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the kernel writes at most `buffer.len()` bytes into the buffer.
        let length =
            unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        let length = usize::try_from(length).ok().filter(|&length| length > 0)?;
        Some(String::from_utf8_lossy(buffer.get(..length)?).into_owned())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn reads_counters_and_this_process_path() {
            assert!(interface_counters().is_some());
            let path = process_path(std::process::id() as i32).expect("own path");
            assert!(path.starts_with('/'), "{path}");
            assert_eq!(process_path(-1), None);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use std::sync::Arc;

    use super::Reading;
    use crate::AppState;

    /// A sampler for platforms without one yet: it reports nothing.
    pub struct Sampler;

    impl Sampler {
        /// Starts nothing; `on_reading` is never called.
        pub fn start(
            _state: Arc<AppState>,
            _on_reading: impl Fn(Reading) + Send + 'static,
        ) -> Sampler {
            Sampler
        }

        /// Nothing to stop.
        pub fn stop(&self) {}
    }
}
