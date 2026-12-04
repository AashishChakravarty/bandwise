//! The user's settings: menu bar style, speed unit and usage alert limits, kept with the period each
//! usage alert was last sent for in a small JSON file beside the database.

use std::path::{Path, PathBuf};

use bandwise_core::format_rate;
use serde::{Deserialize, Serialize};

/// The largest limit a usage alert or an app budget accepts, in gigabytes.
pub const MAX_LIMIT_GB: f64 = 1_000_000.0;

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
    /// The day (`yyyy-MM-dd`) the daily alert was last sent for.
    pub daily_alerted: String,
    /// The month (`yyyy-MM`) the monthly alert was last sent for.
    pub monthly_alerted: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            menu_bar_style: MenuBarStyle::default(),
            speed_in_bits: true,
            daily_limit_gb: 0.0,
            monthly_limit_gb: 0.0,
            daily_alerted: String::new(),
            monthly_alerted: String::new(),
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

    /// Reads the file. A missing or unreadable file gives the defaults, and a limit out of range is off.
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
        }
    }

    /// Takes over the interface's choices after checking the limits. A changed limit can alert again
    /// in the current period.
    pub fn apply(&mut self, choices: Choices) -> Result<(), String> {
        if !limit_in_range(choices.daily_limit_gb) || !limit_in_range(choices.monthly_limit_gb) {
            return Err("Alert limits must be between 0 and 1,000,000 GB.".to_string());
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
        Ok(())
    }

    /// The menu bar item's text for the current rates in bytes per second. `today` gives the text of
    /// today's usage and is only asked for by the style that shows it. The item is a single line, so
    /// the stacked style puts upload before download instead of above it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn menu_bar_title(&self, down: i64, up: i64, today: impl FnOnce() -> String) -> String {
        let down = format!("↓ {}", format_rate(down, self.speed_in_bits));
        let up = format!("↑ {}", format_rate(up, self.speed_in_bits));
        match self.menu_bar_style {
            MenuBarStyle::Stacked => format!("{up} {down}"),
            MenuBarStyle::Inline => format!("{down} {up}"),
            MenuBarStyle::Download => down,
            MenuBarStyle::Today => today(),
            MenuBarStyle::Icon => "⇅".to_string(),
        }
    }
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

        std::fs::write(&path, r#"{"daily_limit_gb": -4, "monthly_limit_gb": 1e9}"#).expect("write");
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
        let bad = r#"{"menu_bar_style":"huge","speed_in_bits":true,"daily_limit_gb":0,"monthly_limit_gb":0}"#;
        assert!(serde_json::from_str::<Choices>(bad).is_err());
        let good = bad.replace("huge", "icon");
        assert!(serde_json::from_str::<Choices>(&good).is_ok());
    }

    #[test]
    fn menu_bar_title_follows_the_style_and_unit() {
        let mut settings = Settings::default();
        let title =
            |settings: &Settings| settings.menu_bar_title(250_000, 1_000, || "1.5 GB".to_string());
        assert_eq!(title(&settings), "↑ 8.0 Kbps ↓ 2.0 Mbps");
        settings.menu_bar_style = MenuBarStyle::Inline;
        assert_eq!(title(&settings), "↓ 2.0 Mbps ↑ 8.0 Kbps");
        settings.speed_in_bits = false;
        settings.menu_bar_style = MenuBarStyle::Download;
        assert_eq!(title(&settings), "↓ 244 KB/s");
        settings.menu_bar_style = MenuBarStyle::Today;
        assert_eq!(title(&settings), "1.5 GB");
        settings.menu_bar_style = MenuBarStyle::Icon;
        assert_eq!(title(&settings), "⇅");
    }
}
