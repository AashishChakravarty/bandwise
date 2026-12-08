//! Turns a system's own traffic records into the store's hourly rows. Some systems keep per-app
//! history in buckets that do not line up with local hours. Windows answers with each app's total over
//! a span of time, so its totals are read at a row of moments and their growth becomes records.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Timelike};

use crate::core::hour_key;
use crate::store::HourUsage;

/// The most bytes one record may carry in a direction; anything above it is treated as corrupt.
pub const MAX_RECORD_BYTES: i64 = 1 << 50;

/// How far back the first sync reads.
pub const SYNC_DAYS: i64 = 30;

const MAX_RECORD_SECS: i64 = 86_400;
// Running totals are read a day apart for older history and an hour apart for these last hours.
const HOURLY_READING_SECS: i64 = 48 * 3_600;
const MAX_APP_NAME_BYTES: usize = 255;
// Covers the bucket still being filled and the one before it, which the system may still be writing.
const SYNC_OVERLAP_HOURS: i64 = 6;

/// Bytes one app received and sent between `start` and `end`, in seconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageRecord {
    pub app: String,
    pub start: i64,
    pub end: i64,
    pub rx: i64,
    pub tx: i64,
}

/// Spreads each record's bytes over the local hours it covers, in proportion to time, and adds them up
/// per hour and app. A record still open at `now` is spread over its elapsed part only, so nothing lands
/// in the future. Returns the rows in hour and app order, without empty ones, and how many records were
/// refused: no name or one over 255 bytes, negative or absurd byte counts, or a span that is empty,
/// longer than a day or not yet started.
pub fn hourly_usage<Tz: TimeZone>(
    records: &[UsageRecord],
    now: &DateTime<Tz>,
) -> (Vec<HourUsage>, usize) {
    let zone = now.timezone();
    let mut sums: BTreeMap<(String, &str), (i64, i64)> = BTreeMap::new();
    let mut refused = 0;
    for record in records {
        let app = record.app.trim();
        let end = record.end.min(now.timestamp());
        let bytes_ok = |bytes: i64| (0..=MAX_RECORD_BYTES).contains(&bytes);
        let valid = !app.is_empty()
            && app.len() <= MAX_APP_NAME_BYTES
            && record.start > 0
            && record.start < end
            && record.end.saturating_sub(record.start) <= MAX_RECORD_SECS
            && bytes_ok(record.rx)
            && bytes_ok(record.tx);
        if !valid {
            refused += 1;
            continue;
        }
        let span = i128::from(end - record.start);
        // Bytes used up to a moment; differences of this never lose a byte to rounding.
        let until =
            |bytes: i64, at: i64| (i128::from(bytes) * i128::from(at - record.start) / span) as i64;
        let mut from = record.start;
        while from < end {
            let Some(local) = zone.timestamp_opt(from, 0).single() else {
                break;
            };
            let into_hour = i64::from(local.minute() * 60 + local.second());
            let to = (from + 3600 - into_hour).min(end);
            let sum = sums.entry((hour_key(&local), app)).or_default();
            sum.0 = sum
                .0
                .saturating_add(until(record.rx, to) - until(record.rx, from));
            sum.1 = sum
                .1
                .saturating_add(until(record.tx, to) - until(record.tx, from));
            from = to;
        }
    }
    let rows = sums
        .into_iter()
        .filter(|(_, (rx, tx))| *rx > 0 || *tx > 0)
        .map(|((hour, app), (rx, tx))| HourUsage {
            hour,
            app: app.to_string(),
            rx,
            tx,
        })
        .collect();
    (rows, refused)
}

/// The start of the first local hour a sync should read again: a few hours before the latest stored
/// hour (`yyyy-MM-dd HH`), because the system's newest records still change, and never more than
/// `SYNC_DAYS` back. Without a readable latest hour it is `SYNC_DAYS` back.
pub fn sync_start<Tz: TimeZone>(latest_hour: Option<&str>, now: &DateTime<Tz>) -> DateTime<Tz> {
    let oldest = now.clone() - Duration::days(SYNC_DAYS);
    let start = latest_hour
        .and_then(|hour| {
            NaiveDateTime::parse_from_str(&format!("{hour}:00"), "%Y-%m-%d %H:%M").ok()
        })
        .and_then(|hour| now.timezone().from_local_datetime(&hour).earliest())
        .map(|hour| hour - Duration::hours(SYNC_OVERLAP_HOURS))
        .map_or(oldest.clone(), |start| start.clamp(oldest, now.clone()));
    let into_hour = i64::from(start.minute() * 60 + start.second());
    start.with_nanosecond(0).unwrap_or(start.clone()) - Duration::seconds(into_hour)
}

/// The moments, in seconds since the Unix epoch, at which to read a system's running totals so that
/// their growth gives history from `from` to `now`: `from` itself, then a day apart while more than
/// two days remain, then an hour apart, ending at `now`. Only `from` when it is not before `now`.
pub fn reading_times(from: i64, now: i64) -> Vec<i64> {
    let mut times = vec![from];
    let mut at = from;
    while at < now {
        let step = if now - at > HOURLY_READING_SECS {
            MAX_RECORD_SECS
        } else {
            3_600
        };
        at = (at + step).min(now);
        times.push(at);
    }
    times
}

/// Records from running totals: `totals[i]` holds each app's received and sent bytes from `times[0]`
/// to `times[i + 1]`, and each record is an app's growth over one step. A total that shrinks or goes
/// missing adds nothing, and growth is measured from the highest total seen, so no byte counts twice.
pub fn records_between(times: &[i64], totals: &[HashMap<String, (i64, i64)>]) -> Vec<UsageRecord> {
    let mut highest: HashMap<&str, (i64, i64)> = HashMap::new();
    let mut records = Vec::new();
    for (span, reading) in times.windows(2).zip(totals) {
        for (app, &(rx, tx)) in reading {
            let seen = highest.entry(app.as_str()).or_default();
            let grown = ((rx - seen.0).max(0), (tx - seen.1).max(0));
            *seen = (seen.0.max(rx), seen.1.max(tx));
            if grown != (0, 0) {
                records.push(UsageRecord {
                    app: app.clone(),
                    start: span[0],
                    end: span[1],
                    rx: grown.0,
                    tx: grown.1,
                });
            }
        }
    }
    records
}
