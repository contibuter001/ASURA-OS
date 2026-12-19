use crate::daemon::Daemon;
use crate::http;
use crate::paths::cache_home;
use crate::statestream::StateTopic;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

pub const CALENDAR_API: &str = "https://nagerholidays.com/api/v4/Holidays";

#[derive(Clone, Debug, Default, Deserialize)]
pub struct NagerHoliday {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "countryCode")]
    pub country_code: String,
    #[serde(default, rename = "subdivisionCodes")]
    pub subdivision_codes: Vec<String>,
    #[serde(default, rename = "nationalHoliday")]
    pub national_holiday: bool,
    #[serde(default, rename = "holidayTypes")]
    pub holiday_types: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CalendarHoliday {
    pub date: String,
    pub name: String,
    pub types: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CalendarFrame {
    pub status: String,
    pub region: String,
    pub source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    pub days: Vec<CalendarHoliday>,
}

pub struct CalendarState {
    pub topic: Arc<StateTopic>,
    pub base_url: String,
    pub cache_dir: PathBuf,
    pub now: Arc<dyn Fn() -> SystemTime + Send + Sync>,
    generation: Mutex<u64>,
}

impl Clone for CalendarState {
    fn clone(&self) -> Self {
        Self {
            topic: self.topic.clone(),
            base_url: self.base_url.clone(),
            cache_dir: self.cache_dir.clone(),
            now: self.now.clone(),
            generation: Mutex::new(*self.generation.lock().unwrap()),
        }
    }
}

fn region_ok(value: &str) -> bool {
    let b = value.as_bytes();
    if b.len() == 2 {
        return b.iter().all(|c| c.is_ascii_alphabetic());
    }
    if let Some((a, rest)) = value.split_once('-') {
        return a.len() == 2
            && a.bytes().all(|c| c.is_ascii_alphabetic())
            && (1..=8).contains(&rest.len())
            && rest.bytes().all(|c| c.is_ascii_alphanumeric());
    }
    false
}

pub fn resolve_calendar_region(override_region: &str) -> Option<(String, String)> {
    let value = override_region.trim();
    if !value.is_empty() {
        if !region_ok(value) {
            return None;
        }
        let upper = value.to_ascii_uppercase();
        if let Some((c, sub)) = upper.split_once('-') {
            return Some((c.to_string(), format!("{c}-{sub}")));
        }
        return Some((upper, String::new()));
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        let env = std::env::var(key).unwrap_or_default();
        let locale = env.split(['.', '@']).next().unwrap_or("");
        if locale.is_empty() {
            continue;
        }
        if let Some(cut) = locale.find(['_', '-']) {
            let region = &locale[cut + 1..];
            if region.len() == 2 && region_ok(region) {
                return Some((region.to_ascii_uppercase(), String::new()));
            }
        }
    }
    None
}

pub fn filter_calendar_holidays(raw: &[NagerHoliday], subdivision: &str) -> Vec<CalendarHoliday> {
    let mut out = Vec::new();
    for holiday in raw {
        let mut include = holiday.national_holiday || holiday.subdivision_codes.is_empty();
        if !include && !subdivision.is_empty() {
            include = holiday
                .subdivision_codes
                .iter()
                .any(|c| c.eq_ignore_ascii_case(subdivision));
        }
        if include && !holiday.date.is_empty() && !holiday.name.is_empty() {
            out.push(CalendarHoliday {
                date: holiday.date.clone(),
                name: holiday.name.clone(),
                types: holiday.holiday_types.clone(),
            });
        }
    }
    out.sort_by(|a, b| a.date.cmp(&b.date).then(a.name.cmp(&b.name)));
    out
}

pub fn calendar_cache_dir() -> PathBuf {
    cache_home().join("toren").join("holidays")
}

impl CalendarState {
    fn cache_path(&self, country: &str, year: i32) -> PathBuf {
        self.cache_dir.join(country).join(format!("{year}.json"))
    }

    pub fn load_year(
        &self,
        country: &str,
        subdivision: &str,
        year: i32,
    ) -> (Vec<CalendarHoliday>, String, Option<String>) {
        let path = self.cache_path(country, year);
        let cached_body = fs::read(&path).ok();
        let cached = cached_body
            .as_ref()
            .and_then(|b| serde_json::from_slice::<Vec<NagerHoliday>>(b).ok());
        if let (Some(body), Some(parsed)) = (&cached_body, &cached) {
            let _ = body;
            if let Ok(info) = fs::metadata(&path) {
                if let Ok(mtime) = info.modified() {
                    if (self.now)()
                        .duration_since(mtime)
                        .unwrap_or(Duration::from_secs(0))
                        < Duration::from_secs(24 * 3600)
                    {
                        return (
                            filter_calendar_holidays(parsed, subdivision),
                            "cache".into(),
                            None,
                        );
                    }
                }
            }
        }

        let request_url = format!(
            "{}/{}/{}",
            self.base_url.trim_end_matches('/'),
            country,
            year
        );
        let mut err: Option<String>;
        match http::get(&request_url, Duration::from_secs(10), 2 << 20) {
            Ok(resp) => {
                if resp.status != 200 {
                    err = Some(format!(
                        "holiday service returned {} {}",
                        resp.status, resp.reason
                    ));
                } else {
                    match serde_json::from_slice::<Vec<NagerHoliday>>(&resp.body) {
                        Ok(parsed) => {
                            if fs::create_dir_all(path.parent().unwrap()).is_ok() {
                                let tmp = path.with_extension("json.tmp");
                                if fs::write(&tmp, &resp.body).is_ok() {
                                    let _ = fs::rename(&tmp, &path);
                                }
                            }
                            return (
                                filter_calendar_holidays(&parsed, subdivision),
                                "network".into(),
                                None,
                            );
                        }
                        Err(e) => err = Some(e.to_string()),
                    }
                }
            }
            Err(e) => err = Some(e),
        }
        if err.is_none() {
            err = Some("holiday service unavailable".into());
        }
        if let Some(parsed) = cached {
            return (
                filter_calendar_holidays(&parsed, subdivision),
                "stale-cache".into(),
                err,
            );
        }
        (Vec::new(), "unavailable".into(), err)
    }

    pub fn publish(&self, frame: CalendarFrame) {
        if let Ok(b) = serde_json::to_vec(&frame) {
            self.topic.publish(b);
        }
    }

    pub fn configure(&self, region: &str, years: &[i32]) {
        let mut validation_error = String::new();
        let resolved = match resolve_calendar_region(region) {
            Some(v) => Some(v),
            None if !region.trim().is_empty() => {
                validation_error = "Invalid holiday region; using system locale".into();
                resolve_calendar_region("")
            }
            None => None,
        };
        let Some((country, subdivision)) = resolved else {
            self.publish(CalendarFrame {
                status: "unavailable".into(),
                region: String::new(),
                source: String::new(),
                error: "No supported system locale".into(),
                days: vec![],
            });
            return;
        };
        let mut unique = HashSet::new();
        for year in years {
            if (1970..=2200).contains(year) {
                unique.insert(*year);
            }
        }
        let mut ordered: Vec<i32> = unique.into_iter().collect();
        ordered.sort();
        let generation = {
            let mut g = self.generation.lock().unwrap();
            *g += 1;
            *g
        };
        let topic = self.topic.clone();
        let base_url = self.base_url.clone();
        let cache_dir = self.cache_dir.clone();
        let now = self.now.clone();
        thread::spawn(move || {
            let s = CalendarState {
                topic,
                base_url,
                cache_dir,
                now,
                generation: Mutex::new(generation),
            };
            let mut days = Vec::new();
            let mut source = "cache".to_string();
            let mut last_error = validation_error;
            for year in ordered {
                let (loaded, loaded_source, err) = s.load_year(&country, &subdivision, year);
                days.extend(loaded);
                if loaded_source == "network" || source == "cache" {
                    source = loaded_source;
                }
                if let Some(e) = err {
                    last_error = e;
                }
            }
            let mut status = "loaded".to_string();
            if days.is_empty() && !last_error.is_empty() {
                status = "unavailable".into();
            }
            let resolved = if subdivision.is_empty() {
                country
            } else {
                subdivision
            };
            s.publish(CalendarFrame {
                status,
                region: resolved,
                source,
                error: last_error,
                days,
            });
        });
    }

    pub fn configure_shared(self: &Arc<Self>, region: &str, years: &[i32]) {
        let mut validation_error = String::new();
        let resolved = match resolve_calendar_region(region) {
            Some(v) => Some(v),
            None if !region.trim().is_empty() => {
                validation_error = "Invalid holiday region; using system locale".into();
                resolve_calendar_region("")
            }
            None => None,
        };
        let Some((country, subdivision)) = resolved else {
            self.publish(CalendarFrame {
                status: "unavailable".into(),
                region: String::new(),
                source: String::new(),
                error: "No supported system locale".into(),
                days: vec![],
            });
            return;
        };
        let mut unique = HashSet::new();
        for year in years {
            if (1970..=2200).contains(year) {
                unique.insert(*year);
            }
        }
        let mut ordered: Vec<i32> = unique.into_iter().collect();
        ordered.sort();
        let generation = {
            let mut g = self.generation.lock().unwrap();
            *g += 1;
            *g
        };
        let s = self.clone();
        thread::spawn(move || {
            let mut days = Vec::new();
            let mut source = "cache".to_string();
            let mut last_error = validation_error;
            for year in ordered {
                let (loaded, loaded_source, err) = s.load_year(&country, &subdivision, year);
                days.extend(loaded);
                if loaded_source == "network" || source == "cache" {
                    source = loaded_source;
                }
                if let Some(e) = err {
                    last_error = e;
                }
            }
            if *s.generation.lock().unwrap() != generation {
                return;
            }
            let mut status = "loaded".to_string();
            if days.is_empty() && !last_error.is_empty() {
                status = "unavailable".into();
            }
            let resolved = if subdivision.is_empty() {
                country
            } else {
                subdivision
            };
            s.publish(CalendarFrame {
                status,
                region: resolved,
                source,
                error: last_error,
                days,
            });
        });
    }
}

pub fn start_calendar(d: &Daemon) {
    let topic = d.register_topic("calendar");
    let s = Arc::new(CalendarState {
        topic,
        base_url: CALENDAR_API.into(),
        cache_dir: calendar_cache_dir(),
        now: Arc::new(SystemTime::now),
        generation: Mutex::new(0),
    });
    s.publish(CalendarFrame {
        status: "loading".into(),
        region: String::new(),
        source: String::new(),
        error: String::new(),
        days: vec![],
    });
    d.register_call(
        "calendar.configure",
        Arc::new(move |raw: Value| {
            let region = raw
                .get("region")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let years = raw
                .get("years")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_i64().map(|n| n as i32))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            s.configure_shared(&region, &years);
            Ok(json!({"ok": true}))
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    fn start_server(status: u16, body: &'static str, calls: Arc<AtomicUsize>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                calls.fetch_add(1, Ordering::SeqCst);
                let mut stream = stream;
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let reason = if status == 200 { "OK" } else { "ERR" };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn calendar_region_uses_locale_and_override() {
        let _g = test_lock();
        std::env::set_var("LC_ALL", "");
        std::env::set_var("LC_MESSAGES", "");
        std::env::set_var("LANG", "en_US.UTF-8");
        let (country, subdivision) = resolve_calendar_region("").unwrap();
        assert_eq!(country, "US");
        assert_eq!(subdivision, "");
        let (country, subdivision) = resolve_calendar_region("us-ca").unwrap();
        assert_eq!(country, "US");
        assert_eq!(subdivision, "US-CA");
    }

    #[test]
    fn calendar_region_rejects_malformed_override() {
        assert!(resolve_calendar_region("california").is_none());
    }

    #[test]
    fn calendar_holiday_filtering() {
        let raw = vec![
            NagerHoliday {
                date: "2026-01-01".into(),
                name: "National".into(),
                national_holiday: true,
                holiday_types: vec!["Public".into()],
                ..Default::default()
            },
            NagerHoliday {
                date: "2026-03-31".into(),
                name: "California".into(),
                subdivision_codes: vec!["US-CA".into()],
                ..Default::default()
            },
            NagerHoliday {
                date: "2026-03-31".into(),
                name: "Nevada".into(),
                subdivision_codes: vec!["US-NV".into()],
                ..Default::default()
            },
        ];
        let got = filter_calendar_holidays(&raw, "US-CA");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "National");
        assert_eq!(got[1].name, "California");
    }

    #[test]
    fn calendar_year_fetch_caches_and_reuses_response() {
        let calls = Arc::new(AtomicUsize::new(0));
        let url = start_server(
            200,
            r#"[{"date":"2026-01-01","name":"New Year","countryCode":"US","nationalHoliday":true,"holidayTypes":["Public"]}]"#,
            calls.clone(),
        );
        let s = CalendarState {
            topic: StateTopic::new_state(),
            base_url: url,
            cache_dir: temp_dir(),
            now: Arc::new(SystemTime::now),
            generation: Mutex::new(0),
        };
        let (first, source, err) = s.load_year("US", "", 2026);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(source, "network");
        assert_eq!(first.len(), 1);
        let (second, source, err) = s.load_year("US", "", 2026);
        assert!(err.is_none());
        assert_eq!(source, "cache");
        assert_eq!(second.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn calendar_failed_refresh_keeps_stale_cache() {
        let dir = temp_dir();
        let path = dir.join("US").join("2026.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = r#"[{"date":"2026-01-01","name":"Cached","countryCode":"US","nationalHoliday":true,"holidayTypes":["Public"]}]"#;
        fs::write(&path, body).unwrap();
        let old = SystemTime::now() - Duration::from_secs(48 * 3600);
        let f = fs::File::open(&path).unwrap();
        f.set_modified(old).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let url = start_server(503, "down", calls);
        let s = CalendarState {
            topic: StateTopic::new_state(),
            base_url: url,
            cache_dir: dir,
            now: Arc::new(SystemTime::now),
            generation: Mutex::new(0),
        };
        let (got, source, err) = s.load_year("US", "", 2026);
        assert!(err.is_some());
        assert_eq!(source, "stale-cache");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "Cached");
    }
}
