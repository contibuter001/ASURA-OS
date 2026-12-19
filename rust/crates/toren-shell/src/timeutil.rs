use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Local civil time, matching Go's `time.Local` wall clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
}

impl LocalTime {
    pub fn now() -> Self {
        unix_to_local(now_unix())
    }

    pub fn unix_secs(self) -> i64 {
        local_to_unix(self)
    }

    pub fn before(self, other: Self) -> bool {
        self.unix_secs() < other.unix_secs()
    }

    pub fn add_days(self, days: i32) -> Self {
        unix_to_local(self.unix_secs() + i64::from(days) * 86400)
    }

    pub fn add_duration(self, d: Duration) -> Self {
        unix_to_local(self.unix_secs() + d.as_secs() as i64)
    }

    pub fn sub_duration(self, d: Duration) -> Self {
        unix_to_local(self.unix_secs() - d.as_secs() as i64)
    }

    pub fn with_hms(self, hour: u32, min: u32, sec: u32) -> Self {
        Self {
            hour,
            min,
            sec,
            ..self
        }
    }
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn unix_to_local(secs: i64) -> LocalTime {
    unsafe {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return LocalTime::default();
        }
        LocalTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            min: tm.tm_min as u32,
            sec: tm.tm_sec as u32,
        }
    }
}

pub fn local_to_unix(t: LocalTime) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = t.year - 1900;
        tm.tm_mon = t.month as i32 - 1;
        tm.tm_mday = t.day as i32;
        tm.tm_hour = t.hour as i32;
        tm.tm_min = t.min as i32;
        tm.tm_sec = t.sec as i32;
        tm.tm_isdst = -1;
        libc::mktime(&mut tm) as i64
    }
}

/// Parse `2006-01-02T15:04` or `15:04` in local time, matching Go's weather helper.
pub fn parse_iso_time(iso: &str) -> Option<LocalTime> {
    if let Some((date, time)) = iso.split_once('T') {
        let mut d = date.split('-');
        let year: i32 = d.next()?.parse().ok()?;
        let month: u32 = d.next()?.parse().ok()?;
        let day: u32 = d.next()?.parse().ok()?;
        let (hour, min) = parse_hm(time)?;
        return Some(LocalTime {
            year,
            month,
            day,
            hour,
            min,
            sec: 0,
        });
    }
    let (hour, min) = parse_hm(iso)?;
    Some(LocalTime {
        year: 0,
        month: 1,
        day: 1,
        hour,
        min,
        sec: 0,
    })
}

fn parse_hm(s: &str) -> Option<(u32, u32)> {
    let (h, rest) = s.split_once(':')?;
    let hour: u32 = h.parse().ok()?;
    let min: u32 = rest.get(..2).unwrap_or(rest).parse().ok()?;
    Some((hour, min))
}

pub fn format_iso_minute(t: LocalTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.min
    )
}
