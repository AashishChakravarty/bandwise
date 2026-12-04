//! Results of macOS's built-in `networkQuality` speed test.

/// One speed test run; `date` is in seconds since the Unix epoch, as the store keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedTest {
    pub date: f64,
    pub down_bps: f64,
    pub up_bps: f64,
    pub latency_ms: f64,
    pub rpm: f64,
}

/// Reads `networkQuality -c` JSON; `None` when the run produced no throughput figures.
pub fn parse_speed_test(json: &[u8], date: f64) -> Option<SpeedTest> {
    let object: serde_json::Value = serde_json::from_slice(json).ok()?;
    let number = |key: &str| object.get(key).and_then(serde_json::Value::as_f64);
    Some(SpeedTest {
        date,
        down_bps: number("dl_throughput")?,
        up_bps: number("ul_throughput")?,
        latency_ms: number("base_rtt").unwrap_or(0.0),
        rpm: number("responsiveness").unwrap_or(0.0),
    })
}
