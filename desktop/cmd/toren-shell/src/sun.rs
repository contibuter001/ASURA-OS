use crate::timeutil::{parse_iso_time, LocalTime};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub struct SunState {
    inner: Mutex<SunInner>,
}

struct SunInner {
    sunrise: LocalTime,
    sunset: LocalTime,
    observed: bool,
}

impl SunState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(SunInner {
                sunrise: LocalTime::default(),
                sunset: LocalTime::default(),
                observed: false,
            }),
        }
    }

    pub fn window_observed(&self) -> bool {
        self.window().2
    }

    pub fn observe(&self, sunrise_iso: &str, sunset_iso: &str) {
        let (Some(sr), Some(ss)) = (parse_iso_time(sunrise_iso), parse_iso_time(sunset_iso)) else {
            return;
        };
        let mut g = self.inner.lock().unwrap();
        g.sunrise = sr;
        g.sunset = ss;
        g.observed = true;
        drop(g);
        // The theme pipeline's sun mode keeps its own copy of the window.
        let at = |t: LocalTime| {
            std::time::UNIX_EPOCH + Duration::from_secs(t.unix_secs().max(0) as u64)
        };
        toren_shell_p2b_core::matugen::observe_sun_window(at(sr), at(ss));
    }

    pub fn window(&self) -> (LocalTime, LocalTime, bool) {
        let g = self.inner.lock().unwrap();
        (g.sunrise, g.sunset, g.observed)
    }

    #[cfg(test)]
    pub fn reset(&self) {
        let mut g = self.inner.lock().unwrap();
        g.observed = false;
        g.sunrise = LocalTime::default();
        g.sunset = LocalTime::default();
    }
}

pub fn day_sun() -> &'static SunState {
    static DAY_SUN: OnceLock<SunState> = OnceLock::new();
    DAY_SUN.get_or_init(SunState::new)
}

pub fn is_daytime(now: LocalTime, sunrise: LocalTime, sunset: LocalTime) -> bool {
    !now.before(sunrise) && now.before(sunset)
}

pub fn in_nocturnal_window(
    now: LocalTime,
    sunrise_today: LocalTime,
    sunset_today: LocalTime,
    margin: Duration,
) -> bool {
    let day = |d: i32| -> (LocalTime, LocalTime) {
        let base = now.add_days(d);
        let sr = base.with_hms(sunrise_today.hour, sunrise_today.min, 0);
        let ss = base.with_hms(sunset_today.hour, sunset_today.min, 0);
        (sr, ss)
    };
    let (_, sunset_y) = day(-1);
    let (sunrise_t, _) = day(0);
    let start = sunset_y.add_duration(margin);
    let end = sunrise_t.sub_duration(margin);
    if !end.before(start) && !now.before(start) && now.before(end) {
        return true;
    }
    let (sunrise_t, sunset_t) = day(0);
    let (sunrise_n, _) = day(1);
    let start = sunset_t.add_duration(margin);
    let end = sunrise_n.sub_duration(margin);
    if !end.before(start) && !now.before(start) && now.before(end) {
        return true;
    }
    let _ = sunrise_t;
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeutil::{format_iso_minute, parse_iso_time};

    fn day_window() -> (String, String) {
        let now = LocalTime::now();
        let sr = now.with_hms(6, 30, 0);
        let ss = now.with_hms(19, 30, 0);
        (format_iso_minute(sr), format_iso_minute(ss))
    }

    #[test]
    fn is_daytime_cases() {
        let (sunrise_iso, sunset_iso) = day_window();
        let sr = parse_iso_time(&sunrise_iso).expect("sunrise");
        let ss = parse_iso_time(&sunset_iso).expect("sunset");
        let now = LocalTime::now();
        let cases = [
            ("before sunrise is night", 5, false),
            ("mid-morning is day", 9, true),
            ("midday is day", 12, true),
            ("mid-afternoon is day", 16, true),
            ("an hour before sunset is day", 18, true),
            ("an hour after sunset is night", 20, false),
            ("midnight is night", 0, false),
        ];
        for (name, hour, want) in cases {
            let at = now.with_hms(hour, 45, 0);
            assert_eq!(is_daytime(at, sr, ss), want, "{name}");
        }
    }

    #[test]
    fn nocturnal_window_spans_midnight() {
        let (sunrise_iso, sunset_iso) = day_window();
        let sr = parse_iso_time(&sunrise_iso).unwrap();
        let ss = parse_iso_time(&sunset_iso).unwrap();
        let now = LocalTime::now();
        let at = |hour: u32| now.with_hms(hour, 45, 0);
        let cases = [
            ("evening after the margin opens the window", at(20), Duration::from_secs(3600), true),
            ("evening inside the margin stays off", at(20), Duration::from_secs(90 * 60), false),
            ("deep night is on", at(2), Duration::from_secs(3600), true),
            ("morning before the margin-close stays on", at(4), Duration::from_secs(3600), true),
            ("morning inside the margin turns off", at(5), Duration::from_secs(3600), false),
            ("daytime is off", at(12), Duration::from_secs(3600), false),
            ("a margin longer than the night collapses it", at(2), Duration::from_secs(13 * 3600), false),
        ];
        for (name, when, margin, want) in cases {
            assert_eq!(
                in_nocturnal_window(when, sr, ss, margin),
                want,
                "{name}"
            );
        }
    }
}
