//! Sizes, durations and dates, the French way.

use chrono::{DateTime, Local, TimeZone};
use std::path::Path;

pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "o";
    for next in ["Ko", "Mo", "Go", "To"] {
        if value < 1000.0 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    let decimals = usize::from(unit != "o" && value < 10.0);
    format!("{value:.decimals$} {unit}").replace('.', ",")
}

pub fn duration(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s:02}"),
        (h, m, _) => format!("{h} h {m:02}"),
    }
}

/// Position in a video: `12:05`, `1:02:05`.
pub fn position(seconds: f64) -> String {
    let seconds = seconds as u64;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, m, s) => format!("{m:02}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// A path, with `~` for the home folder.
pub fn path(path: &Path) -> String {
    let inside = dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned));
    match inside {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

pub fn date(milliseconds: i64) -> String {
    match Local.timestamp_millis_opt(milliseconds).single() {
        Some(date) => date_from(date, Local::now()),
        None => String::new(),
    }
}

/// `11:08`
pub fn time(milliseconds: i64) -> String {
    let date = Local.timestamp_millis_opt(milliseconds).single();
    date.map_or(String::new(), |date| date.format("%H:%M").to_string())
}

/// `23/12/2026`
pub fn day(milliseconds: i64) -> String {
    let date = Local.timestamp_millis_opt(milliseconds).single();
    date.map_or(String::new(), |date| date.format("%d/%m/%Y").to_string())
}

fn date_from(date: DateTime<Local>, now: DateTime<Local>) -> String {
    match (now.date_naive() - date.date_naive()).num_days() {
        0 => format!("aujourd'hui {}", date.format("%H:%M")),
        1 => format!("hier {}", date.format("%H:%M")),
        _ => date.format("%d/%m/%Y %H:%M").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_french_units() {
        assert_eq!(size(0), "0 o");
        assert_eq!(size(999), "999 o");
        assert_eq!(size(4_100_000), "4,1 Mo");
        assert_eq!(size(312_400_000), "312 Mo");
        assert_eq!(size(1_500_000_000), "1,5 Go");
    }

    #[test]
    fn durations_and_positions_are_readable() {
        assert_eq!(duration(5), "5 s");
        assert_eq!(duration(80), "1 min 20");
        assert_eq!(duration(3725), "1 h 02");
        assert_eq!(position(725.9), "12:05");
        assert_eq!(position(3725.0), "1:02:05");
    }

    #[test]
    fn dates_are_relative_when_recent() {
        let at = |d, h| Local.with_ymd_and_hms(2026, 12, d, h, 2, 0).unwrap();
        assert_eq!(date_from(at(22, 14), at(22, 23)), "aujourd'hui 14:02");
        assert_eq!(date_from(at(21, 23), at(22, 1)), "hier 23:02");
        assert_eq!(date_from(at(2, 9), at(22, 1)), "02/12/2026 09:02");
    }
}
