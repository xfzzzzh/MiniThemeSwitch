use std::env;
use std::fs;
use std::path::PathBuf;

use chrono::{Duration, Local, NaiveDateTime, Timelike};

use crate::util::format_hhmm;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Minutes since midnight.
    pub light: u16,
    pub dark: u16,
    pub autostart: bool,
    pub paused: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            light: 7 * 60,
            dark: 18 * 60,
            autostart: true,
            paused: false,
        }
    }
}

pub fn folder_path() -> PathBuf {
    match env::var_os("APPDATA") {
        Some(dir) => PathBuf::from(dir).join("MiniThemeSwitch"),
        None => PathBuf::from("MiniThemeSwitch"),
    }
}

pub fn config_path() -> PathBuf {
    folder_path().join("settings.ini")
}

fn parse_time(value: &str) -> Option<u16> {
    let mut parts = value.split(':');
    let h: u16 = parts.next()?.trim().parse().ok()?;
    let m: u16 = parts.next()?.trim().parse().ok()?;
    let s: Option<u16> = match parts.next() {
        Some(s) => Some(s.trim().parse().ok()?),
        None => None,
    };
    if parts.next().is_some() || h > 23 || m > 59 || s.unwrap_or(0) > 59 {
        return None;
    }
    Some(h * 60 + m)
}

pub fn load() -> Settings {
    let mut settings = Settings::default();
    let Ok(text) = fs::read_to_string(config_path()) else {
        return settings;
    };

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "light" => {
                if let Some(v) = parse_time(value) {
                    settings.light = v;
                }
            }
            "dark" => {
                if let Some(v) = parse_time(value) {
                    settings.dark = v;
                }
            }
            "autostart" => settings.autostart = value == "1",
            "paused" => settings.paused = value == "1",
            _ => {}
        }
    }
    settings
}

impl Settings {
    pub fn save(&self) {
        let folder = folder_path();
        let _ = fs::create_dir_all(&folder);
        let text = format!(
            "light={}\r\ndark={}\r\nautostart={}\r\npaused={}\r\n",
            format_hhmm(self.light),
            format_hhmm(self.dark),
            if self.autostart { 1 } else { 0 },
            if self.paused { 1 } else { 0 }
        );
        if let Err(err) = fs::write(config_path(), text) {
            crate::logging::write(&format!("save config failed: {err}"));
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "浅色 {} → 深色 {}",
            format_hhmm(self.light),
            format_hhmm(self.dark)
        )
    }

    /// One-line preview of the next scheduled change, for the tray menu and
    /// the settings dialog.
    pub fn next_switch_text(&self, now: NaiveDateTime) -> String {
        if self.paused {
            return "下次切换：自动切换已关闭".to_string();
        }
        if self.light == self.dark {
            return "下次切换：两个时间相同，不自动切换".to_string();
        }

        let next = self.next_boundary(now);
        let minutes = (next.time().hour() * 60 + next.time().minute()) as u16;
        let target = if minutes == self.light {
            "浅色"
        } else {
            "深色"
        };
        let day = if next.date() == now.date() {
            "今天"
        } else {
            "明天"
        };
        format!("下次切换：{} {} → {}", day, format_hhmm(minutes), target)
    }

    fn boundary_seconds(&self) -> [u32; 2] {
        [self.light as u32 * 60, self.dark as u32 * 60]
    }

    /// The original scheduler returns None when both times are equal.
    pub fn desired(&self, now: NaiveDateTime) -> Option<bool> {
        if self.light == self.dark {
            return None;
        }
        let t = now.time().num_seconds_from_midnight();
        let [light, dark] = self.boundary_seconds();
        if light < dark {
            Some(t >= light && t < dark)
        } else {
            Some(t >= light || t < dark)
        }
    }

    /// First upcoming boundary, searched today and tomorrow.
    pub fn next_boundary(&self, now: NaiveDateTime) -> NaiveDateTime {
        let date = now.date();
        let mut best: Option<NaiveDateTime> = None;
        for minutes in [self.light, self.dark] {
            let h = (minutes / 60) as u32;
            let m = (minutes % 60) as u32;
            for add_days in 0..=1 {
                let Some(t) = date.and_hms_opt(h, m, 0) else {
                    continue;
                };
                let candidate = t + Duration::days(add_days);
                if candidate > now && best.is_none_or(|b| candidate < b) {
                    best = Some(candidate);
                }
            }
        }
        best.unwrap_or_else(|| now + Duration::hours(1))
    }

    pub fn now() -> NaiveDateTime {
        Local::now().naive_local()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 24)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn normal_schedule() {
        let s = Settings::default();
        assert_eq!(s.desired(at(6, 59)), Some(false));
        assert_eq!(s.desired(at(7, 0)), Some(true));
        assert_eq!(s.desired(at(17, 59)), Some(true));
        assert_eq!(s.desired(at(18, 0)), Some(false));
        assert_eq!(s.next_boundary(at(6, 0)), at(7, 0));
        assert_eq!(s.next_boundary(at(12, 0)), at(18, 0));
        assert_eq!(
            s.next_boundary(at(19, 0)),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 25)
                .unwrap()
                .and_hms_opt(7, 0, 0)
                .unwrap()
        );
    }

    #[test]
    fn cross_midnight_schedule() {
        let s = Settings {
            light: 18 * 60,
            dark: 7 * 60,
            ..Default::default()
        };
        assert_eq!(s.desired(at(20, 0)), Some(true));
        assert_eq!(s.desired(at(6, 0)), Some(true));
        assert_eq!(s.desired(at(7, 0)), Some(false));
        assert_eq!(s.desired(at(12, 0)), Some(false));
    }

    #[test]
    fn equal_times_disable_schedule() {
        let s = Settings {
            light: 8 * 60,
            dark: 8 * 60,
            ..Default::default()
        };
        assert_eq!(s.desired(at(12, 0)), None);
        assert_eq!(
            s.next_switch_text(at(12, 0)),
            "下次切换：两个时间相同，不自动切换"
        );
    }

    #[test]
    fn next_switch_preview() {
        let s = Settings::default();
        assert_eq!(s.next_switch_text(at(12, 0)), "下次切换：今天 18:00 → 深色");
        assert_eq!(s.next_switch_text(at(19, 0)), "下次切换：明天 07:00 → 浅色");
        let paused = Settings {
            paused: true,
            ..Default::default()
        };
        assert_eq!(
            paused.next_switch_text(at(12, 0)),
            "下次切换：自动切换已关闭"
        );
    }

    #[test]
    fn parse_time_formats() {
        assert_eq!(parse_time("07:00"), Some(420));
        assert_eq!(parse_time("7:05"), Some(425));
        assert_eq!(parse_time("23:59"), Some(1439));
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("hello"), None);
    }
}
