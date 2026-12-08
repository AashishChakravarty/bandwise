//! Windows's sampler. Windows keeps per-app network history itself (what its Data usage settings
//! show), so nothing has to watch each app: while Bandwise runs, those records are copied into the
//! store at start and every minute. Live speed comes from the byte counters of the PC's network
//! adapters. Neither needs administrator rights.

use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bandwise_core::{
    NO_END, counter_growth, hour_key, hourly_usage, program_name, reading_times, records_between,
    sync_start,
};
use chrono::Local;
use windows::Foundation::DateTime;
use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkInformation, NetworkUsageStates,
};
use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_WWANPP,
    IF_TYPE_WWANPP2, MIB_IF_ROW2, MIB_IF_TABLE2,
};

use super::{INTERVAL_SECS, Reading};
use crate::AppState;

/// The bits of `InterfaceAndOperStatusFlags` set for a physical adapter and for a filter layer.
const HARDWARE_INTERFACE: u8 = 1;
const FILTER_INTERFACE: u8 = 2;
const SYNC_INTERVAL: Duration = Duration::from_secs(60);
/// Seconds from the start of 1601, where Windows counts time from, to the start of 1970.
const WINDOWS_EPOCH_SECS: i64 = 11_644_473_600;
const TICKS_PER_SEC: i64 = 10_000_000;

/// Bytes received and sent so far by each adapter, by adapter index.
type Counters = HashMap<u32, (u64, u64)>;

/// The running sampler.
pub struct Sampler;

impl Sampler {
    /// Starts the sync loop and the speed loop. `on_reading` is called every `INTERVAL_SECS` from a
    /// background thread; failures are reported through `state`.
    pub fn start(state: Arc<AppState>, on_reading: impl Fn(Reading) + Send + 'static) -> Sampler {
        let syncing = state.clone();
        thread::spawn(move || {
            loop {
                if let Err(problem) = sync(&syncing) {
                    syncing.set_problem(problem);
                }
                thread::sleep(SYNC_INTERVAL);
            }
        });
        thread::spawn(move || watch_speed(&state, on_reading));
        Sampler
    }

    /// Nothing to stop: the threads end with the process.
    pub fn stop(&self) {}
}

/// Copies Windows's per-app records since the last sync into the store, replacing the hours it reads
/// again. Windows answers with totals over a span, on each network the PC has used, so every network
/// with any usage is read at a row of moments and the growth between them becomes the history. A
/// network Windows will not answer for is left out; if it answers for none, nothing is replaced.
fn sync(state: &AppState) -> Result<(), String> {
    let cannot_read = |error: windows::core::Error| {
        format!("Windows did not give per-app usage: {}", error.message())
    };
    let cannot_save = |error| format!("Could not save usage: {error}");
    let now = Local::now();
    let latest = state.store()?.latest_usage_hour().map_err(cannot_save)?;
    let from = sync_start(latest.as_deref(), &now);
    let times = reading_times(from.timestamp(), now.timestamp());

    let mut records = Vec::new();
    let mut answered = false;
    let mut refusal = None;
    for network in NetworkInformation::GetConnectionProfiles().map_err(cannot_read)? {
        match usage_between(&network, from.timestamp(), now.timestamp()) {
            Ok(used) => {
                answered = true;
                if used.is_empty() {
                    continue;
                }
            }
            Err(error) => {
                refusal = Some(error);
                continue;
            }
        }
        let totals = times[1..]
            .iter()
            .map(|&until| usage_between(&network, from.timestamp(), until))
            .collect::<windows::core::Result<Vec<_>>>()
            .map_err(cannot_read)?;
        records.extend(records_between(&times, &totals));
    }
    if let (false, Some(error)) = (answered, refusal) {
        return Err(cannot_read(error));
    }
    let (rows, refused) = hourly_usage(&records, &now);
    state
        .store()?
        .replace_usage(&hour_key(&from), NO_END, &rows, &[])
        .map_err(cannot_save)?;
    state.usage_saved();
    if refused > 0 {
        return Err(format!(
            "Skipped {refused} usage records from Windows that could not be right."
        ));
    }
    if rows.is_empty() && latest.is_none() {
        return Err("Windows has not recorded any app's network usage yet.".to_string());
    }
    Ok(())
}

/// Bytes each app received and sent on `network` between two moments, in seconds since the Unix epoch.
fn usage_between(
    network: &ConnectionProfile,
    from: i64,
    until: i64,
) -> windows::core::Result<HashMap<String, (i64, i64)>> {
    let moment = |seconds: i64| DateTime {
        UniversalTime: (seconds + WINDOWS_EPOCH_SECS) * TICKS_PER_SEC,
    };
    let usages = network
        .GetAttributedNetworkUsageAsync(moment(from), moment(until), NetworkUsageStates::default())?
        .join()?;
    let mut apps: HashMap<String, (i64, i64)> = HashMap::new();
    for usage in usages {
        let bytes = apps
            .entry(program_name(
                &usage.AttributionName()?.to_string_lossy(),
                &usage.AttributionId()?.to_string_lossy(),
            ))
            .or_default();
        bytes.0 = bytes
            .0
            .saturating_add(i64::try_from(usage.BytesReceived()?).unwrap_or(i64::MAX));
        bytes.1 = bytes
            .1
            .saturating_add(i64::try_from(usage.BytesSent()?).unwrap_or(i64::MAX));
    }
    Ok(apps)
}

/// Reads the adapters' counters every interval, records the hour's peak and reports the reading.
fn watch_speed(state: &AppState, on_reading: impl Fn(Reading)) {
    let mut last: Option<(Counters, Instant)> = None;
    let mut peak_hour = String::new();
    let mut peak = (0i64, 0i64);
    loop {
        thread::sleep(Duration::from_secs(INTERVAL_SECS));
        let Some(now) = adapter_counters() else {
            continue;
        };
        let at = Instant::now();
        let growth = last.as_ref().map(|(before, since)| {
            (
                counter_growth(before, &now),
                at.duration_since(*since).as_secs_f64(),
            )
        });
        last = Some((now, at));
        let Some(((received, sent), seconds)) = growth else {
            continue;
        };
        let (down, up) = (
            (received as f64 / seconds) as i64,
            (sent as f64 / seconds) as i64,
        );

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
        // No apps: Windows's records say what each app used, not what it is using this second.
        on_reading(Reading {
            down,
            up,
            apps: Vec::new(),
        });
    }
}

/// The counters of each physical Ethernet, Wi-Fi and mobile broadband adapter, or `None` if Windows
/// will not list them. Virtual adapters (VPNs, virtual machines) and the filter layers Windows lists
/// beside each adapter carry the same bytes again, so they are left out.
fn adapter_counters() -> Option<Counters> {
    const COUNTED: [u32; 4] = [
        IF_TYPE_ETHERNET_CSMACD,
        IF_TYPE_IEEE80211,
        IF_TYPE_WWANPP,
        IF_TYPE_WWANPP2,
    ];
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: GetIfTable2 writes the address of a table it allocates, valid until FreeMibTable.
    if unsafe { GetIfTable2(&mut table) } != NO_ERROR || table.is_null() {
        return None;
    }
    // SAFETY: the table holds `NumEntries` rows in a row, the first of them at `Table`.
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let counters = rows
        .iter()
        .filter(|row| {
            COUNTED.contains(&row.Type)
                && row.InterfaceAndOperStatusFlags._bitfield
                    & (HARDWARE_INTERFACE | FILTER_INTERFACE)
                    == HARDWARE_INTERFACE
        })
        .map(|row| (row.InterfaceIndex, (row.InOctets, row.OutOctets)))
        .collect();
    // SAFETY: `table` came from GetIfTable2 and `rows`, which points into it, is not used again.
    unsafe { FreeMibTable(table.cast()) };
    Some(counters)
}
