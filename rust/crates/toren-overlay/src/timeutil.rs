//! UTC timestamps without an external crate.

use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UtcTime {
    pub secs: i64,
    pub nanos: u32,
}

impl UtcTime {
    pub fn now() -> Self {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => Self {
                secs: d.as_secs() as i64,
                nanos: d.subsec_nanos(),
            },
            Err(_) => Self { secs: 0, nanos: 0 },
        }
    }

    pub fn zero() -> Self {
        // Go's zero time.Time is 0001-01-01T00:00:00Z.
        Self {
            secs: unix_from_civil(1, 1, 1, 0, 0, 0),
            nanos: 0,
        }
    }

    pub fn revision_id(self) -> String {
        let (y, mo, d, h, mi, s) = civil_from_unix(self.secs);
        format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}.{:09}Z",
            y, mo, d, h, mi, s, self.nanos
        )
    }

    pub fn rfc3339(self) -> String {
        let (y, mo, d, h, mi, s) = civil_from_unix(self.secs);
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, mo, d, h, mi, s)
    }

    pub fn parse_rfc3339(value: &str) -> Option<Self> {
        // Accept the UTC form Go writes, and a numeric offset.
        let value = value.trim();
        if value.len() < 20 {
            return None;
        }
        let year: i32 = value.get(0..4)?.parse().ok()?;
        if value.as_bytes().get(4) != Some(&b'-') {
            return None;
        }
        let month: u32 = value.get(5..7)?.parse().ok()?;
        if value.as_bytes().get(7) != Some(&b'-') {
            return None;
        }
        let day: u32 = value.get(8..10)?.parse().ok()?;
        if value.as_bytes().get(10) != Some(&b'T') {
            return None;
        }
        let hour: u32 = value.get(11..13)?.parse().ok()?;
        if value.as_bytes().get(13) != Some(&b':') {
            return None;
        }
        let min: u32 = value.get(14..16)?.parse().ok()?;
        if value.as_bytes().get(16) != Some(&b':') {
            return None;
        }
        let sec: u32 = value.get(17..19)?.parse().ok()?;
        let rest = &value[19..];
        let rest = if let Some(stripped) = rest.strip_prefix('.') {
            let end = stripped
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(stripped.len());
            &stripped[end..]
        } else {
            rest
        };
        let offset_secs = if rest == "Z" || rest == "z" {
            0
        } else if rest.len() == 6
            && (rest.starts_with('+') || rest.starts_with('-'))
            && rest.as_bytes()[3] == b':'
        {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            let oh: i64 = rest.get(1..3)?.parse().ok()?;
            let om: i64 = rest.get(4..6)?.parse().ok()?;
            sign * (oh * 3600 + om * 60)
        } else {
            return None;
        };
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        Some(Self {
            secs: unix_from_civil(year, month, day, hour, min, sec) - offset_secs,
            nanos: 0,
        })
    }
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn unix_from_civil(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
    days_from_civil(year, month, day) * 86400
        + hour as i64 * 3600
        + min as i64 * 60
        + sec as i64
}

fn civil_from_unix(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let tod = secs.rem_euclid(86400) as u32;
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;

    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32, d as u32, hour, min, sec)
}
