//! The user's settings: menu bar style, speed unit, usage alert limits, device scanning and the speed
//! limit, kept with the period each usage alert was last sent for in a small JSON file beside the
//! database.

use std::path::{Path, PathBuf};

use bandwise_core::{format_rate, throttle};
use serde::{Deserialize, Serialize};

/// The largest limit a usage alert or an app budget accepts, in gigabytes.
pub const MAX_LIMIT_GB: f64 = 1_000_000.0;

const THROTTLE_MBPS: std::ops::RangeInclusive<u32> = 1..=10_000;

/// What the menu bar item shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuBarStyle {
    #[default]
    Stacked,
    Inline,
    Download,
    Today,
    Icon,
}

/// The unit the Settings screen shows a usage limit in; the limit itself is kept in gigabytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitUnit {
    #[default]
    Gb,
    Mb,
}

/// The look of the app's windows: the system's, or always light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// Everything in the settings file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub menu_bar_style: MenuBarStyle,
    /// Speeds in bits per second (Mbps) rather than bytes per second (MB/s).
    pub speed_in_bits: bool,
    /// Gigabytes a day before a usage alert; 0 turns the alert off.
    pub daily_limit_gb: f64,
    /// Gigabytes a month before a usage alert; 0 turns the alert off.
    pub monthly_limit_gb: f64,
    pub daily_limit_unit: LimitUnit,
    pub monthly_limit_unit: LimitUnit,
    pub appearance: Appearance,
    /// Install newer versions as they come out, without being asked.
    pub auto_update: bool,
    /// The day (`yyyy-MM-dd`) the daily alert was last sent for.
    pub daily_alerted: String,
    /// The month (`yyyy-MM`) the monthly alert was last sent for.
    pub monthly_alerted: String,
    /// Look for devices on the local network every five minutes.
    pub scan_devices: bool,
    /// The speed limit's download and upload caps in megabits per second.
    pub throttle_down_mbps: u32,
    pub throttle_up_mbps: u32,
    /// The speed limit was turned on during the boot that started at `throttle_boot` (Unix seconds).
    pub throttle_on: bool,
    pub throttle_boot: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            menu_bar_style: MenuBarStyle::default(),
            speed_in_bits: false,
            daily_limit_gb: 0.0,
            monthly_limit_gb: 0.0,
            daily_limit_unit: LimitUnit::default(),
            monthly_limit_unit: LimitUnit::default(),
            appearance: Appearance::default(),
            auto_update: true,
            daily_alerted: String::new(),
            monthly_alerted: String::new(),
            scan_devices: true,
            throttle_down_mbps: 10,
            throttle_up_mbps: 5,
            throttle_on: false,
            throttle_boot: 0,
        }
    }
}

/// The settings the interface may change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    pub menu_bar_style: MenuBarStyle,
    pub speed_in_bits: bool,
    pub daily_limit_gb: f64,
    pub monthly_limit_gb: f64,
    pub daily_limit_unit: LimitUnit,
    pub monthly_limit_unit: LimitUnit,
    pub appearance: Appearance,
    pub auto_update: bool,
    pub scan_devices: bool,
    pub throttle_down_mbps: u32,
    pub throttle_up_mbps: u32,
}

fn limit_in_range(limit_gb: f64) -> bool {
    (0.0..=MAX_LIMIT_GB).contains(&limit_gb)
}

impl Settings {
    /// The settings file that belongs to the database at `database`; debug builds keep their own.
    pub fn path_beside(database: &Path, debug: bool) -> PathBuf {
        database.with_file_name(if debug {
            "settings-dev.json"
        } else {
            "settings.json"
        })
    }

    /// Reads the file. A missing or unreadable file gives the defaults, a limit out of range is off
    /// and a speed cap out of range is the default.
    pub fn load(path: &Path) -> Settings {
        let mut settings: Settings = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for limit in [&mut settings.daily_limit_gb, &mut settings.monthly_limit_gb] {
            if !limit_in_range(*limit) {
                *limit = 0.0;
            }
        }
        let defaults = Settings::default();
        if !THROTTLE_MBPS.contains(&settings.throttle_down_mbps) {
            settings.throttle_down_mbps = defaults.throttle_down_mbps;
        }
        if !THROTTLE_MBPS.contains(&settings.throttle_up_mbps) {
            settings.throttle_up_mbps = defaults.throttle_up_mbps;
        }
        settings
    }

    /// Writes the file through a temporary one, so a crash never leaves it half written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("Could not save settings: {error}");
        let json = serde_json::to_vec_pretty(self)
            .map_err(|error| format!("Could not save settings: {error}"))?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, json).map_err(failed)?;
        std::fs::rename(&temporary, path).map_err(failed)
    }

    /// The part of the settings the interface may change.
    pub fn choices(&self) -> Choices {
        Choices {
            menu_bar_style: self.menu_bar_style,
            speed_in_bits: self.speed_in_bits,
            daily_limit_gb: self.daily_limit_gb,
            monthly_limit_gb: self.monthly_limit_gb,
            daily_limit_unit: self.daily_limit_unit,
            monthly_limit_unit: self.monthly_limit_unit,
            appearance: self.appearance,
            auto_update: self.auto_update,
            scan_devices: self.scan_devices,
            throttle_down_mbps: self.throttle_down_mbps,
            throttle_up_mbps: self.throttle_up_mbps,
        }
    }

    /// Takes over the interface's choices after checking the limits. A changed limit can alert again
    /// in the current period. The speed caps can only change while the speed limit is off.
    pub fn apply(&mut self, choices: Choices) -> Result<(), String> {
        if !limit_in_range(choices.daily_limit_gb) || !limit_in_range(choices.monthly_limit_gb) {
            return Err("Alert limits must be between 0 and 1,000,000 GB.".to_string());
        }
        let caps = (choices.throttle_down_mbps, choices.throttle_up_mbps);
        if !THROTTLE_MBPS.contains(&caps.0) || !THROTTLE_MBPS.contains(&caps.1) {
            return Err("Speed limits must be between 1 and 10000 Mbps.".to_string());
        }
        if self.throttle_on && caps != (self.throttle_down_mbps, self.throttle_up_mbps) {
            return Err("Turn the speed limit off before changing its numbers.".to_string());
        }
        if choices.daily_limit_gb != self.daily_limit_gb {
            self.daily_alerted.clear();
        }
        if choices.monthly_limit_gb != self.monthly_limit_gb {
            self.monthly_alerted.clear();
        }
        self.menu_bar_style = choices.menu_bar_style;
        self.speed_in_bits = choices.speed_in_bits;
        self.daily_limit_gb = choices.daily_limit_gb;
        self.monthly_limit_gb = choices.monthly_limit_gb;
        self.daily_limit_unit = choices.daily_limit_unit;
        self.monthly_limit_unit = choices.monthly_limit_unit;
        self.appearance = choices.appearance;
        self.auto_update = choices.auto_update;
        self.scan_devices = choices.scan_devices;
        (self.throttle_down_mbps, self.throttle_up_mbps) = caps;
        Ok(())
    }

    /// Turns a remembered speed limit off when the Mac has restarted since: pf and dummynet rules
    /// do not survive a reboot.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn forget_stale_throttle(&mut self, boot: i64) {
        self.throttle_on = self.throttle_on && self.throttle_boot == boot;
    }

    /// The AppleScript that turns the speed limit on for `interface`, or off, as root after asking
    /// for the administrator password.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn throttle_script(&self, on: bool, interface: &str) -> Result<String, String> {
        let shell = if on {
            throttle::on_script(interface, self.throttle_down_mbps, self.throttle_up_mbps)
                .ok_or("The speed limit needs a network connection.")?
        } else {
            throttle::OFF_SCRIPT.to_string()
        };
        Ok(throttle::apple_script(&shell))
    }

    /// Remembers that the speed limit was turned on or off during the boot that started at `boot`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn set_throttle(&mut self, on: bool, boot: i64) {
        self.throttle_on = on;
        self.throttle_boot = boot;
    }

    /// What hovering over the menu bar item shows: the current rates, whatever the item's style.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn menu_bar_tooltip(&self, down: i64, up: i64) -> String {
        format!(
            "Download {} · Upload {}",
            format_rate(down, self.speed_in_bits),
            format_rate(up, self.speed_in_bits)
        )
    }

    /// What the menu bar item shows for the current rates in bytes per second. `today` gives the text
    /// of today's usage and is only asked for by the style that shows it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn menu_bar_label(
        &self,
        down: i64,
        up: i64,
        today: impl FnOnce() -> String,
    ) -> MenuBarLabel {
        let widest_rate = if self.speed_in_bits {
            "99.9 Mbps"
        } else {
            "1023 KB/s"
        };
        let rate = |arrow: &str, bytes_per_second: i64| LabelLine {
            text: format!(
                "{arrow} {}",
                format_rate(bytes_per_second, self.speed_in_bits)
            ),
            widest: format!("{arrow} {widest_rate}"),
        };
        let lines = match self.menu_bar_style {
            MenuBarStyle::Stacked => vec![rate("↑", up), rate("↓", down)],
            MenuBarStyle::Inline => vec![rate("↓", down), rate("↑", up)],
            MenuBarStyle::Download => vec![rate("↓", down)],
            MenuBarStyle::Today => vec![LabelLine {
                text: today(),
                widest: "999.9 MB".to_string(),
            }],
            MenuBarStyle::Icon => Vec::new(),
        };
        MenuBarLabel {
            lines,
            stacked: self.menu_bar_style == MenuBarStyle::Stacked,
        }
    }
}

/// One text of the menu bar item, and the widest text it is expected to show, which sets its width.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelLine {
    pub text: String,
    pub widest: String,
}

/// The menu bar item's texts: one above the other when `stacked`, otherwise side by side. With no
/// text the item is an icon.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuBarLabel {
    pub lines: Vec<LabelLine>,
    pub stacked: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bandwise-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Settings::path_beside(&dir.join("usage.sqlite"), true)
    }

    fn choices(daily: f64, monthly: f64) -> Choices {
        Choices {
            menu_bar_style: MenuBarStyle::Today,
            speed_in_bits: false,
            daily_limit_gb: daily,
            monthly_limit_gb: monthly,
            daily_limit_unit: LimitUnit::Mb,
            monthly_limit_unit: LimitUnit::Gb,
            appearance: Appearance::Light,
            auto_update: false,
            scan_devices: false,
            throttle_down_mbps: 10,
            throttle_up_mbps: 5,
        }
    }

    #[test]
    fn settings_survive_a_save_and_bad_files_give_defaults() {
        let path = temp_file("settings");
        assert!(path.ends_with("settings-dev.json"));
        assert_eq!(Settings::load(&path), Settings::default());

        let mut settings = Settings::default();
        settings.apply(choices(2.5, 100.0)).expect("valid");
        settings.daily_alerted = "2026-12-04".to_string();
        settings.save(&path).expect("save");
        assert_eq!(Settings::load(&path), settings);
        assert!(!path.with_extension("json.tmp").exists());

        std::fs::write(
            &path,
            r#"{"daily_limit_gb": -4, "monthly_limit_gb": 1e9, "throttle_down_mbps": 0, "throttle_up_mbps": 10001}"#,
        )
        .expect("write");
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::write(&path, "not json").expect("write");
        assert_eq!(Settings::load(&path), Settings::default());
        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn limits_out_of_range_are_refused_and_a_changed_limit_can_alert_again() {
        let mut settings = Settings {
            daily_alerted: "2026-12-04".to_string(),
            monthly_alerted: "2026-12".to_string(),
            ..Settings::default()
        };
        for (daily, monthly) in [
            (-0.1, 0.0),
            (0.0, 1_000_000.5),
            (f64::NAN, 0.0),
            (0.0, f64::INFINITY),
        ] {
            assert!(settings.apply(choices(daily, monthly)).is_err());
        }
        assert_eq!(settings.menu_bar_style, MenuBarStyle::Stacked);

        settings.apply(choices(5.0, 0.0)).expect("valid");
        assert_eq!(settings.daily_alerted, "");
        assert_eq!(settings.monthly_alerted, "2026-12");
        assert_eq!(settings.choices(), choices(5.0, 0.0));
    }

    #[test]
    fn unknown_styles_are_refused() {
        let bad = r#"{"menu_bar_style":"huge","speed_in_bits":true,"daily_limit_gb":0,"monthly_limit_gb":0,
            "daily_limit_unit":"mb","monthly_limit_unit":"gb","appearance":"dark","auto_update":true,
            "scan_devices":true,"throttle_down_mbps":10,"throttle_up_mbps":5}"#;
        assert!(serde_json::from_str::<Choices>(bad).is_err());
        let good = bad.replace("huge", "icon");
        let choices = serde_json::from_str::<Choices>(&good).expect("valid");
        assert_eq!(choices.daily_limit_unit, LimitUnit::Mb);
        assert!(serde_json::from_str::<Choices>(&good.replace("\"mb\"", "\"tb\"")).is_err());
        assert_eq!(choices.appearance, Appearance::Dark);
        assert!(serde_json::from_str::<Choices>(&good.replace("dark", "sepia")).is_err());
    }

    #[test]
    fn the_appearance_follows_the_system_until_one_is_chosen() {
        assert_eq!(Settings::default().appearance, Appearance::System);
        let older_file: Settings =
            serde_json::from_str(r#"{"speed_in_bits":true}"#).expect("valid");
        assert_eq!(older_file.appearance, Appearance::System);

        let mut settings = Settings::default();
        settings.apply(choices(0.0, 0.0)).expect("valid");
        assert_eq!(settings.appearance, Appearance::Light);
        assert_eq!(settings.choices().appearance, Appearance::Light);
    }

    #[test]
    fn updates_install_themselves_until_that_is_turned_off() {
        assert!(Settings::default().auto_update);
        let older_file: Settings =
            serde_json::from_str(r#"{"speed_in_bits":true}"#).expect("valid");
        assert!(older_file.auto_update);

        let mut settings = Settings::default();
        settings.apply(choices(0.0, 0.0)).expect("valid");
        assert!(!settings.auto_update);
    }

    #[test]
    fn menu_bar_label_follows_the_style_and_unit() {
        assert!(!Settings::default().speed_in_bits);
        let mut settings = Settings {
            speed_in_bits: true,
            ..Settings::default()
        };
        let texts = |settings: &Settings| {
            let label = settings.menu_bar_label(250_000, 1_000, || "1.5 GB".to_string());
            let texts: Vec<String> = label.lines.into_iter().map(|line| line.text).collect();
            (texts.join("|"), label.stacked)
        };
        assert_eq!(
            texts(&settings),
            ("↑ 8.0 Kbps|↓ 2.0 Mbps".to_string(), true)
        );
        settings.menu_bar_style = MenuBarStyle::Inline;
        assert_eq!(
            texts(&settings),
            ("↓ 2.0 Mbps|↑ 8.0 Kbps".to_string(), false)
        );
        settings.speed_in_bits = false;
        settings.menu_bar_style = MenuBarStyle::Download;
        assert_eq!(texts(&settings), ("↓ 244 KB/s".to_string(), false));
        let label = settings.menu_bar_label(0, 0, String::new);
        assert_eq!(label.lines[0].widest, "↓ 1023 KB/s");
        settings.menu_bar_style = MenuBarStyle::Today;
        assert_eq!(texts(&settings), ("1.5 GB".to_string(), false));
        settings.menu_bar_style = MenuBarStyle::Icon;
        assert_eq!(texts(&settings), (String::new(), false));
        assert_eq!(
            settings.menu_bar_tooltip(250_000, 1_000),
            "Download 244 KB/s · Upload 1000 B/s"
        );
    }

    #[test]
    fn speed_caps_are_checked_and_locked_while_the_limit_is_on() {
        let mut settings = Settings::default();
        let caps = |down, up| Choices {
            throttle_down_mbps: down,
            throttle_up_mbps: up,
            ..Settings::default().choices()
        };
        for (down, up) in [(0, 5), (10, 0), (10_001, 5)] {
            assert!(settings.apply(caps(down, up)).is_err());
        }
        settings.apply(caps(50, 20)).expect("valid");
        settings.set_throttle(true, 1_700_000_000);
        assert!(settings.apply(caps(60, 20)).is_err());
        settings.apply(caps(50, 20)).expect("unchanged caps");

        settings.forget_stale_throttle(1_700_000_000);
        assert!(settings.throttle_on);
        settings.forget_stale_throttle(1_700_000_999);
        assert!(!settings.throttle_on);
        settings.apply(caps(60, 20)).expect("off again");
    }

    #[test]
    fn the_speed_limit_runs_the_engine_commands_as_administrator() {
        let settings = Settings {
            throttle_down_mbps: 25,
            throttle_up_mbps: 8,
            ..Settings::default()
        };
        let on = settings.throttle_script(true, "en0").expect("script");
        assert!(on.starts_with("do shell script \""), "{on}");
        assert!(on.ends_with("\" with administrator privileges"), "{on}");
        for part in [
            "dnctl pipe 4711 config bw 25Mbit/s",
            "dnctl pipe 4712 config bw 8Mbit/s",
            "dummynet-anchor \\\"bandwise\\\"",
            "dummynet in on en0 all pipe 4711",
            "dummynet out on en0 all pipe 4712",
            "pfctl -q -a bandwise -f -",
        ] {
            assert!(on.contains(part), "{part} missing from {on}");
        }
        assert_eq!(
            settings.throttle_script(false, ""),
            Ok(throttle::apple_script(throttle::OFF_SCRIPT))
        );
        for interface in ["", "en0; rm -rf /", "utun 3"] {
            assert!(settings.throttle_script(true, interface).is_err());
        }
    }
}
