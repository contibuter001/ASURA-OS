//! Weather forecast fetched from Open-Meteo and streamed on the `weather` topic.
//! Tests inject a fake fetch; production uses `crate::http`.

use crate::daemon::Daemon;
use crate::statestream::StateTopic;
use crate::sun::{day_sun, SunState};
use crate::timeutil::{parse_iso_time, LocalTime};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WX_FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
const WX_GEOCODING_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";
const WX_IP_URL: &str = "https://ipwho.is/";
const WX_AIR_URL: &str = "https://air-quality-api.open-meteo.com/v1/air-quality";

const WX_HOURLY_PARAMS: &str = "temperature_2m,relative_humidity_2m,apparent_temperature,precipitation_probability,precipitation,weather_code,cloud_cover,pressure_msl,visibility,wind_speed_10m,wind_direction_10m,wind_gusts_10m,dew_point_2m,uv_index,is_day";
const WX_DAILY_PARAMS: &str = "weather_code,temperature_2m_max,temperature_2m_min,relative_humidity_2m_mean,sunrise,sunset,uv_index_max,precipitation_sum,precipitation_probability_max,wind_speed_10m_max";
const WX_AIR_PARAMS: &str = "pm10,pm2_5,ozone,european_aqi";

const WX_POLL_INTERVAL: Duration = Duration::from_secs(15 * 60);
const WX_RECOVER_INTERVAL: Duration = Duration::from_secs(30);
const WX_MAX_RETRIES: u32 = 3;
const WX_RETRY_BASE: Duration = Duration::from_secs(5);
const WX_RATE_WAIT: Duration = Duration::from_secs(60);
const WX_HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const WX_DAILY_ROWS: usize = 3;
const WX_BODY_LIMIT: usize = 2_000_000;

const COND_CLEAR: &str = "Clear";
const COND_PARTLY_CLOUDY: &str = "PartlyCloudy";
const COND_CLOUDY: &str = "Cloudy";
const COND_OVERCAST: &str = "Overcast";
const COND_MIST: &str = "Mist";
const COND_FOG: &str = "Fog";
const COND_LIGHT_RAIN: &str = "LightRain";
const COND_RAIN: &str = "Rain";
const COND_HEAVY_RAIN: &str = "HeavyRain";
const COND_DRIZZLE: &str = "Drizzle";
const COND_LIGHT_SNOW: &str = "LightSnow";
const COND_SNOW: &str = "Snow";
const COND_HEAVY_SNOW: &str = "HeavySnow";
const COND_SLEET: &str = "Sleet";
const COND_THUNDERSTORM: &str = "Thunderstorm";
const COND_WINDY: &str = "Windy";
const COND_HAIL: &str = "Hail";
const COND_UNKNOWN: &str = "Unknown";

const WX_STATUS_NO_LOCATION: &str = "noLocation";
const WX_LOCATION_AUTO: &str = "auto";

const WX_ERR_NETWORK: &str = "network";
const WX_ERR_API_KEY_MISSING: &str = "apiKeyMissing";
const WX_ERR_LOCATION_NOT_FOUND: &str = "locationNotFound";
const WX_ERR_RATE_LIMITED: &str = "rateLimited";
const WX_ERR_OTHER: &str = "other";

const MOON_REF_UNIX: i64 = 947_182_440; // 2000-01-06 18:14:00 UTC

pub type WxFetch = Arc<dyn Fn(&str) -> Result<(u16, Vec<u8>), String> + Send + Sync>;

fn weather_error_message(kind: &str) -> &'static str {
    match kind {
        WX_ERR_NETWORK => "Error loading weather. Check network.",
        WX_ERR_API_KEY_MISSING => "Error loading weather. Api key missing.",
        WX_ERR_LOCATION_NOT_FOUND => "Error loading weather. Location not found.",
        WX_ERR_RATE_LIMITED => "Error loading weather. Too many requests.",
        _ => "Error loading weather.",
    }
}

fn wmo_condition(code: i32) -> &'static str {
    match code {
        0 => COND_CLEAR,
        1 | 2 => COND_PARTLY_CLOUDY,
        3 => COND_OVERCAST,
        45 | 48 => COND_FOG,
        51 | 53 | 55 => COND_DRIZZLE,
        56 | 57 => COND_SLEET,
        61 => COND_LIGHT_RAIN,
        63 => COND_RAIN,
        65 => COND_HEAVY_RAIN,
        66 | 67 => COND_SLEET,
        71 => COND_LIGHT_SNOW,
        73 => COND_SNOW,
        75 => COND_HEAVY_SNOW,
        77 => COND_SNOW,
        80 | 81 | 82 => COND_RAIN,
        85 | 86 => COND_SNOW,
        95 | 96 | 99 => COND_THUNDERSTORM,
        _ => COND_UNKNOWN,
    }
}

fn condition_label(code: i32) -> &'static str {
    if code == 0 {
        "Clear"
    } else if code <= 3 {
        "Cloudy"
    } else if code == 45 || code == 48 {
        "Fog"
    } else if code >= 95 {
        "Thunder"
    } else if (71..=77).contains(&code) || code == 85 || code == 86 {
        "Snow"
    } else if (51..=67).contains(&code) || (80..=82).contains(&code) {
        "Rain"
    } else {
        "Cloudy"
    }
}

fn weather_icon(condition: &str, is_day: bool) -> &'static str {
    match condition {
        COND_CLEAR => {
            if is_day {
                "wx-clear-day"
            } else {
                "wx-clear-night"
            }
        }
        COND_PARTLY_CLOUDY => {
            if is_day {
                "wx-partly-cloudy-day"
            } else {
                "wx-partly-cloudy-night"
            }
        }
        COND_CLOUDY => "wx-cloudy",
        COND_OVERCAST => "wx-overcast",
        COND_MIST => "wx-mist",
        COND_FOG => "wx-fog",
        COND_LIGHT_RAIN => "wx-rain-light",
        COND_RAIN => "wx-rain",
        COND_HEAVY_RAIN => "wx-rain-heavy",
        COND_DRIZZLE => "wx-drizzle",
        COND_LIGHT_SNOW => "wx-snow-light",
        COND_SNOW => "wx-snow",
        COND_HEAVY_SNOW => "wx-snow-heavy",
        COND_SLEET => "wx-sleet",
        COND_THUNDERSTORM => "wx-thunderstorm",
        COND_WINDY => "wx-windy",
        COND_HAIL => "wx-hail",
        _ => "wx-unknown",
    }
}

fn is_sep(c: char) -> bool {
    matches!(c, '_' | '.' | '@' | '-')
}

fn imperial_locale(env: &str) -> bool {
    let bytes: Vec<char> = env.chars().collect();
    let n = bytes.len();
    let mut i = 0;
    while i + 1 < n {
        let tag = [bytes[i], bytes[i + 1]];
        let is_tag = tag == ['U', 'S'] || tag == ['L', 'R'] || tag == ['M', 'M'];
        if is_tag {
            let before_ok = i == 0 || is_sep(bytes[i - 1]);
            let after_ok = i + 2 == n || is_sep(bytes[i + 2]);
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn resolve_unit(unit: &str) -> String {
    match unit {
        "celsius" | "fahrenheit" => unit.to_string(),
        _ => {
            let mut env = std::env::var("LC_MEASUREMENT").unwrap_or_default();
            if env.is_empty() {
                env = std::env::var("LANG").unwrap_or_default();
            }
            if imperial_locale(&env) {
                "fahrenheit".into()
            } else {
                "celsius".into()
            }
        }
    }
}

fn wx_short(v: f64) -> String {
    format!("{}", v.round() as i64)
}

fn fmt_temp(celsius: f64, unit: &str) -> String {
    if unit == "fahrenheit" {
        format!("{}\u{00b0}F", wx_short(celsius * 9.0 / 5.0 + 32.0))
    } else {
        format!("{}\u{00b0}C", wx_short(celsius))
    }
}

fn wind_value(kmh: f64, unit: &str) -> String {
    if unit == "fahrenheit" {
        wx_short(kmh * 0.621371)
    } else {
        wx_short(kmh)
    }
}

fn wind_units(unit: &str) -> &'static str {
    if unit == "fahrenheit" {
        " mph winds"
    } else {
        " kmh winds"
    }
}

fn wind_cardinal(deg: f64) -> &'static str {
    const DIRS: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    let mut i = ((deg / 22.5).round() as i32).rem_euclid(16) as usize;
    if i >= 16 {
        i = 0;
    }
    DIRS[i]
}

fn fmt_visibility(meters: f64, unit: &str) -> String {
    if unit == "fahrenheit" {
        format!("{} mi", (meters / 1609.344).round() as i64)
    } else {
        format!("{} km", (meters / 1000.0).round() as i64)
    }
}

fn fmt_pressure(hpa: f64) -> String {
    format!("{} hPa", hpa.round() as i64)
}

fn trim_float(v: f64) -> String {
    let s = format!("{v}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn fmt_precip(mm: f64, unit: &str) -> String {
    if unit == "fahrenheit" {
        format!("{} in", trim_float((mm / 25.4 * 100.0).round() / 100.0))
    } else {
        format!("{} mm", trim_float((mm * 10.0).round() / 10.0))
    }
}

fn temp_int(celsius: f64, unit: &str) -> i32 {
    if unit == "fahrenheit" {
        (celsius * 9.0 / 5.0 + 32.0).round() as i32
    } else {
        celsius.round() as i32
    }
}

fn fmt_clock(iso: &str, clock24: bool) -> String {
    parse_iso_time(iso)
        .map(|t| fmt_clock_time(t, clock24))
        .unwrap_or_default()
}

fn fmt_clock_time(t: LocalTime, clock24: bool) -> String {
    if clock24 {
        format!("{:02}:{:02}", t.hour, t.min)
    } else {
        let ampm = if t.hour < 12 { "AM" } else { "PM" };
        let mut h = t.hour % 12;
        if h == 0 {
            h = 12;
        }
        format!("{h}:{:02} {ampm}", t.min)
    }
}

fn fmt_hour(iso: &str, clock24: bool) -> String {
    let Some(t) = parse_iso_time(iso) else {
        return String::new();
    };
    if clock24 {
        format!("{:02}", t.hour)
    } else {
        let ampm = if t.hour < 12 { "AM" } else { "PM" };
        let mut h = t.hour % 12;
        if h == 0 {
            h = 12;
        }
        format!("{h:02} {ampm}")
    }
}

fn fmt_weekday(iso: &str) -> String {
    let Some(t) = parse_iso_time(&format!("{iso}T12:00")) else {
        return String::new();
    };
    if t.year == 0 {
        return String::new();
    }
    unsafe {
        let unix = t.unix_secs() as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&unix, &mut tm).is_null() {
            return String::new();
        }
        match tm.tm_wday {
            0 => "Sun",
            1 => "Mon",
            2 => "Tue",
            3 => "Wed",
            4 => "Thu",
            5 => "Fri",
            6 => "Sat",
            _ => "",
        }
        .into()
    }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn query_url(base: &str, pairs: &[(&str, String)]) -> String {
    let mut url = base.to_string();
    url.push('?');
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            url.push('&');
        }
        url.push_str(&percent_encode(k));
        url.push('=');
        url.push_str(&percent_encode(v));
    }
    url
}

fn default_fetch(url: &str) -> Result<(u16, Vec<u8>), String> {
    let resp = crate::http::get(url, WX_HTTP_TIMEOUT, WX_BODY_LIMIT)?;
    Ok((resp.status, resp.body))
}

#[derive(Clone, Debug, Default)]
struct WxHourlyData {
    time: Vec<String>,
    temperature_2m: Vec<f64>,
    relative_humidity_2m: Vec<f64>,
    apparent_temperature: Vec<f64>,
    precipitation_probability: Vec<f64>,
    weather_code: Vec<f64>,
    wind_speed_10m: Vec<f64>,
    uv_index: Vec<f64>,
    wind_direction_10m: Vec<f64>,
    precipitation: Vec<f64>,
    pressure_msl: Vec<f64>,
    visibility: Vec<f64>,
    is_day: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
struct WxDailyData {
    time: Vec<String>,
    weather_code: Vec<f64>,
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    sunrise: Vec<String>,
    sunset: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct WxForecastResponse {
    hourly: WxHourlyData,
    daily: WxDailyData,
}

#[derive(Clone, Debug, Default)]
struct WxAirData {
    time: Vec<String>,
    pm10: Vec<f64>,
    pm25: Vec<f64>,
    ozone: Vec<f64>,
    european_aqi: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
struct WxAirResponse {
    hourly: WxAirData,
}

fn f64s(v: &Value, key: &str) -> Vec<f64> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().map(|n| n.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .map(|n| n.as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_forecast(v: &Value) -> WxForecastResponse {
    let h = v.get("hourly").cloned().unwrap_or(Value::Null);
    let d = v.get("daily").cloned().unwrap_or(Value::Null);
    WxForecastResponse {
        hourly: WxHourlyData {
            time: strs(&h, "time"),
            temperature_2m: f64s(&h, "temperature_2m"),
            relative_humidity_2m: f64s(&h, "relative_humidity_2m"),
            apparent_temperature: f64s(&h, "apparent_temperature"),
            precipitation_probability: f64s(&h, "precipitation_probability"),
            weather_code: f64s(&h, "weather_code"),
            wind_speed_10m: f64s(&h, "wind_speed_10m"),
            uv_index: f64s(&h, "uv_index"),
            wind_direction_10m: f64s(&h, "wind_direction_10m"),
            precipitation: f64s(&h, "precipitation"),
            pressure_msl: f64s(&h, "pressure_msl"),
            visibility: f64s(&h, "visibility"),
            is_day: f64s(&h, "is_day"),
        },
        daily: WxDailyData {
            time: strs(&d, "time"),
            weather_code: f64s(&d, "weather_code"),
            temperature_2m_max: f64s(&d, "temperature_2m_max"),
            temperature_2m_min: f64s(&d, "temperature_2m_min"),
            sunrise: strs(&d, "sunrise"),
            sunset: strs(&d, "sunset"),
        },
    }
}

fn parse_air(v: &Value) -> WxAirResponse {
    let h = v.get("hourly").cloned().unwrap_or(Value::Null);
    WxAirResponse {
        hourly: WxAirData {
            time: strs(&h, "time"),
            pm10: f64s(&h, "pm10"),
            pm25: f64s(&h, "pm2_5"),
            ozone: f64s(&h, "ozone"),
            european_aqi: f64s(&h, "european_aqi"),
        },
    }
}

#[derive(Clone, Debug, Default)]
struct WxLocation {
    city: String,
    region: String,
    country: String,
    lat: f64,
    lon: f64,
}

impl WxLocation {
    fn location_line(&self) -> String {
        if self.city.is_empty() {
            return format!("{}, {}", trim_float(self.lat), trim_float(self.lon));
        }
        let tail = if !self.region.is_empty() {
            self.region.as_str()
        } else {
            self.country.as_str()
        };
        if tail.is_empty() {
            self.city.clone()
        } else {
            format!("{}, {tail}", self.city)
        }
    }
}

#[derive(Clone, Debug, Serialize)]
struct WxCurrent {
    icon: String,
    code: i32,
    condition: String,
    #[serde(rename = "isDay")]
    is_day: bool,
    temperature: String,
    #[serde(rename = "feelsLike")]
    feels_like: String,
    humidity: i32,
    #[serde(rename = "uvIndex")]
    uv_index: i32,
    wind: String,
    #[serde(rename = "windUnits")]
    wind_units: String,
    sunrise: String,
    sunset: String,
    #[serde(rename = "windDir")]
    wind_dir: String,
    #[serde(rename = "windDeg")]
    wind_deg: i32,
    precip: String,
    #[serde(rename = "precipProb")]
    precip_prob: i32,
    visibility: String,
    pressure: String,
    hi: i32,
    lo: i32,
    high: String,
    low: String,
    temp: i32,
    feels: i32,
    #[serde(rename = "windValue")]
    wind_value: i32,
}

#[derive(Clone, Debug, Serialize)]
struct WxHour {
    time: String,
    hour: String,
    icon: String,
    code: i32,
    #[serde(rename = "isDay")]
    is_day: bool,
    temp: i32,
    temperature: String,
    uv: String,
    precip: i32,
}

#[derive(Clone, Debug, Serialize)]
struct WxDay {
    weekday: String,
    day: String,
    icon: String,
    code: i32,
    hi: i32,
    lo: i32,
    high: String,
    low: String,
    #[serde(rename = "loFrac")]
    lo_frac: f64,
    #[serde(rename = "hiFrac")]
    hi_frac: f64,
}

#[derive(Clone, Debug, Serialize)]
struct WxMoon {
    phase: i32,
    name: String,
    illumination: i32,
    fraction: f64,
    waxing: bool,
}

#[derive(Clone, Debug, Serialize)]
struct WxAir {
    available: bool,
    eaqi: i32,
    verdict: String,
    frac: f64,
    pm25: String,
    pm10: String,
    ozone: String,
}

#[derive(Clone, Debug, Serialize)]
struct WxFrame {
    status: String,
    #[serde(rename = "errorKind")]
    error_kind: String,
    error: String,
    location: String,
    city: String,
    #[serde(rename = "hasData")]
    has_data: bool,
    current: Option<WxCurrent>,
    hourly: Vec<WxHour>,
    daily: Vec<WxDay>,
    moon: Option<WxMoon>,
    air: Option<WxAir>,
    #[serde(rename = "updatedAt")]
    updated_at: String,
}

impl Default for WxFrame {
    fn default() -> Self {
        Self {
            status: String::new(),
            error_kind: String::new(),
            error: String::new(),
            location: String::new(),
            city: String::new(),
            has_data: false,
            current: None,
            hourly: Vec::new(),
            daily: Vec::new(),
            moon: None,
            air: None,
            updated_at: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct WxConfig {
    query: String,
    lat: f64,
    lon: f64,
    unit: String,
    clock24: bool,
}

impl Default for WxConfig {
    fn default() -> Self {
        Self {
            query: String::new(),
            lat: 0.0,
            lon: 0.0,
            unit: "auto".into(),
            clock24: true,
        }
    }
}

pub struct WxState {
    topic: Arc<StateTopic>,
    fetch: WxFetch,
    sun: &'static SunState,
    quit: Arc<AtomicBool>,
    mu: Mutex<WxInner>,
    wake: Mutex<bool>,
    wake_cv: std::sync::Condvar,
}

struct WxInner {
    cfg: WxConfig,
    configured: bool,
    loc: Option<WxLocation>,
}

impl WxState {
    fn new(topic: Arc<StateTopic>, fetch: WxFetch, quit: Arc<AtomicBool>) -> Self {
        Self {
            topic,
            fetch,
            sun: day_sun(),
            quit,
            mu: Mutex::new(WxInner {
                cfg: WxConfig::default(),
                configured: false,
                loc: None,
            }),
            wake: Mutex::new(false),
            wake_cv: std::sync::Condvar::new(),
        }
    }

    fn configure(&self, next: WxConfig) {
        let mut g = self.mu.lock().unwrap();
        let changed = next != g.cfg || !g.configured;
        let loc_changed =
            next.query != g.cfg.query || next.lat != g.cfg.lat || next.lon != g.cfg.lon;
        g.cfg = next;
        g.configured = true;
        if loc_changed {
            g.loc = None;
        }
        drop(g);
        if changed {
            self.signal_wake();
        }
    }

    fn signal_wake(&self) {
        *self.wake.lock().unwrap() = true;
        self.wake_cv.notify_all();
    }

    #[cfg(test)]
    fn take_wake(&self) -> bool {
        let mut g = self.wake.lock().unwrap();
        let woke = *g;
        *g = false;
        woke
    }

    fn wait_wake_or_timeout(&self, timeout: Duration) -> WaitKind {
        let mut g = self.wake.lock().unwrap();
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if self.quit.load(Ordering::SeqCst) {
                return WaitKind::Quit;
            }
            if *g {
                *g = false;
                return WaitKind::Wake;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return WaitKind::Timeout;
            }
            let (gg, _) = self.wake_cv.wait_timeout(g, deadline - now).unwrap();
            g = gg;
        }
    }

    fn run(self: &Arc<Self>) {
        match self.wait_wake_or_timeout(Duration::from_secs(365 * 24 * 3600)) {
            WaitKind::Quit => return,
            WaitKind::Wake | WaitKind::Timeout => {}
        }
        let mut loaded = self.fetch_once();
        let mut last_poll = std::time::Instant::now();
        let mut last_heal = std::time::Instant::now();
        loop {
            if self.quit.load(Ordering::SeqCst) {
                return;
            }
            let wait = if loaded {
                WX_POLL_INTERVAL
                    .checked_sub(last_poll.elapsed())
                    .unwrap_or(Duration::from_millis(50))
            } else {
                WX_RECOVER_INTERVAL
                    .checked_sub(last_heal.elapsed())
                    .unwrap_or(Duration::from_millis(50))
            };
            match self.wait_wake_or_timeout(wait.max(Duration::from_millis(20))) {
                WaitKind::Quit => return,
                WaitKind::Wake => {
                    loaded = self.fetch_once();
                    last_poll = std::time::Instant::now();
                    last_heal = last_poll;
                }
                WaitKind::Timeout => {
                    if loaded {
                        if last_poll.elapsed() >= WX_POLL_INTERVAL {
                            if self.topic.has_subscribers() {
                                loaded = self.fetch_once();
                            }
                            last_poll = std::time::Instant::now();
                        }
                    } else if last_heal.elapsed() >= WX_RECOVER_INTERVAL {
                        loaded = self.fetch_once();
                        last_heal = std::time::Instant::now();
                    }
                }
            }
        }
    }

    fn fetch_once(&self) -> bool {
        let (cfg, loc, configured) = {
            let g = self.mu.lock().unwrap();
            (g.cfg.clone(), g.loc.clone(), g.configured)
        };
        if !configured {
            return true;
        }
        let unit = resolve_unit(&cfg.unit);
        let loc = if let Some(loc) = loc {
            loc
        } else {
            match self.resolve_location(&cfg) {
                Ok(None) => {
                    self.publish_frame(WxFrame {
                        status: WX_STATUS_NO_LOCATION.into(),
                        hourly: Vec::new(),
                        daily: Vec::new(),
                        ..WxFrame::default()
                    });
                    return true;
                }
                Ok(Some(resolved)) => {
                    self.mu.lock().unwrap().loc = Some(resolved.clone());
                    resolved
                }
                Err((kind, _)) => {
                    self.publish_error(&kind);
                    return false;
                }
            }
        };

        for attempt in 1..=WX_MAX_RETRIES {
            match self.fetch_forecast(loc.lat, loc.lon) {
                Ok(data) => {
                    let air = self.fetch_air(loc.lat, loc.lon).ok();
                    self.publish_frame(build_frame(&data, air.as_ref(), &loc, &unit, cfg.clock24));
                    if !data.daily.sunrise.is_empty() && !data.daily.sunset.is_empty() {
                        self.sun.observe(&data.daily.sunrise[0], &data.daily.sunset[0]);
                    }
                    return true;
                }
                Err((kind, _)) => {
                    if !wx_retryable(&kind) || attempt == WX_MAX_RETRIES {
                        self.publish_error(&kind);
                        return false;
                    }
                    let delay = if kind == WX_ERR_RATE_LIMITED {
                        WX_RATE_WAIT
                    } else {
                        WX_RETRY_BASE * (1 << (attempt - 1))
                    };
                    match self.wait_wake_or_timeout(delay) {
                        WaitKind::Quit => return false,
                        WaitKind::Wake => {
                            self.signal_wake();
                            return false;
                        }
                        WaitKind::Timeout => {}
                    }
                }
            }
        }
        false
    }

    fn resolve_location(&self, cfg: &WxConfig) -> Result<Option<WxLocation>, (String, String)> {
        if cfg.query.eq_ignore_ascii_case(WX_LOCATION_AUTO) {
            return self.ip_locate().map(Some);
        }
        if !cfg.query.is_empty() {
            return self.geocode(&cfg.query).map(Some);
        }
        if cfg.lat != 0.0 || cfg.lon != 0.0 {
            return Ok(Some(WxLocation {
                lat: cfg.lat,
                lon: cfg.lon,
                ..WxLocation::default()
            }));
        }
        Ok(None)
    }

    fn geocode(&self, name: &str) -> Result<WxLocation, (String, String)> {
        let url = query_url(
            WX_GEOCODING_URL,
            &[("name", name.to_string()), ("count", "1".into())],
        );
        let v = self.get_json(&url)?;
        let results = v
            .get("results")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let Some(r) = results.first() else {
            return Err((
                WX_ERR_LOCATION_NOT_FOUND.into(),
                format!("location not found: {name}"),
            ));
        };
        Ok(WxLocation {
            city: r.get("name").and_then(|x| x.as_str()).unwrap_or("").into(),
            region: r.get("admin1").and_then(|x| x.as_str()).unwrap_or("").into(),
            country: r
                .get("country")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .into(),
            lat: r.get("latitude").and_then(|x| x.as_f64()).unwrap_or(0.0),
            lon: r.get("longitude").and_then(|x| x.as_f64()).unwrap_or(0.0),
        })
    }

    fn ip_locate(&self) -> Result<WxLocation, (String, String)> {
        let v = self.get_json(WX_IP_URL)?;
        if !v.get("success").and_then(|x| x.as_bool()).unwrap_or(false) {
            return Err((WX_ERR_NETWORK.into(), "ip lookup failed".into()));
        }
        Ok(WxLocation {
            city: v.get("city").and_then(|x| x.as_str()).unwrap_or("").into(),
            region: v.get("region").and_then(|x| x.as_str()).unwrap_or("").into(),
            country: v
                .get("country")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .into(),
            lat: v.get("latitude").and_then(|x| x.as_f64()).unwrap_or(0.0),
            lon: v.get("longitude").and_then(|x| x.as_f64()).unwrap_or(0.0),
        })
    }

    fn fetch_forecast(&self, lat: f64, lon: f64) -> Result<WxForecastResponse, (String, String)> {
        let url = query_url(
            WX_FORECAST_URL,
            &[
                ("latitude", trim_float(lat)),
                ("longitude", trim_float(lon)),
                ("hourly", WX_HOURLY_PARAMS.into()),
                ("daily", WX_DAILY_PARAMS.into()),
                ("temperature_unit", "celsius".into()),
                ("wind_speed_unit", "kmh".into()),
                ("timezone", "auto".into()),
                ("forecast_days", "7".into()),
            ],
        );
        let v = self.get_json(&url)?;
        Ok(parse_forecast(&v))
    }

    fn fetch_air(&self, lat: f64, lon: f64) -> Result<WxAirResponse, (String, String)> {
        let url = query_url(
            WX_AIR_URL,
            &[
                ("latitude", trim_float(lat)),
                ("longitude", trim_float(lon)),
                ("hourly", WX_AIR_PARAMS.into()),
                ("timezone", "auto".into()),
                ("forecast_days", "1".into()),
            ],
        );
        let v = self.get_json(&url)?;
        Ok(parse_air(&v))
    }

    fn get_json(&self, url: &str) -> Result<Value, (String, String)> {
        let (status, body) = (self.fetch)(url).map_err(|e| (WX_ERR_NETWORK.into(), e))?;
        if status == 429 {
            return Err((WX_ERR_RATE_LIMITED.into(), "rate limited".into()));
        }
        if !(200..300).contains(&status) {
            return Err((WX_ERR_OTHER.into(), format!("provider status {status}")));
        }
        serde_json::from_slice(&body).map_err(|e| (WX_ERR_OTHER.into(), e.to_string()))
    }

    fn publish_frame(&self, mut frame: WxFrame) {
        if frame.hourly.is_empty() {
            frame.hourly = Vec::new();
        }
        if let Ok(b) = serde_json::to_vec(&frame) {
            self.topic.publish(b);
        }
    }

    fn publish_error(&self, kind: &str) {
        self.publish_frame(WxFrame {
            status: "error".into(),
            error_kind: kind.into(),
            error: weather_error_message(kind).into(),
            hourly: Vec::new(),
            daily: Vec::new(),
            ..WxFrame::default()
        });
    }
}

enum WaitKind {
    Quit,
    Wake,
    Timeout,
}

fn wx_retryable(kind: &str) -> bool {
    kind == WX_ERR_NETWORK || kind == WX_ERR_RATE_LIMITED
}

fn current_hour_index(times: &[String]) -> usize {
    let now = LocalTime::now();
    for (i, t) in times.iter().enumerate() {
        if let Some(parsed) = parse_iso_time(t) {
            if parsed.unix_secs() > now.unix_secs() {
                return if i == 0 { 0 } else { i - 1 };
            }
        }
    }
    0
}

fn at(arr: &[f64], i: usize) -> f64 {
    arr.get(i).copied().unwrap_or(0.0)
}

fn clamp_int(v: f64, lo: i32, hi: i32) -> i32 {
    let n = v.round() as i32;
    n.clamp(lo, hi)
}

const WX_MOON_NAMES: [&str; 8] = [
    "New Moon",
    "Waxing Crescent",
    "First Quarter",
    "Waxing Gibbous",
    "Full Moon",
    "Waning Gibbous",
    "Last Quarter",
    "Waning Crescent",
];

fn moon_phase_unix(unix: i64) -> (i32, f64, f64) {
    const SYNODIC: f64 = 29.53058867;
    let days = (unix - MOON_REF_UNIX) as f64 / 86400.0;
    let mut phase = (days % SYNODIC) / SYNODIC;
    if phase < 0.0 {
        phase += 1.0;
    }
    let illum = (1.0 - (2.0 * std::f64::consts::PI * phase).cos()) / 2.0;
    let idx = ((phase * 8.0).round() as i32).rem_euclid(8);
    (idx, phase, illum)
}

fn now_unix_utc() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn build_moon_unix(unix: i64) -> WxMoon {
    let (idx, phase, illum) = moon_phase_unix(unix);
    WxMoon {
        phase: idx,
        name: WX_MOON_NAMES[idx as usize].into(),
        illumination: (illum * 100.0).round() as i32,
        fraction: illum,
        waxing: phase < 0.5,
    }
}

fn aqi_verdict(eaqi: f64) -> (&'static str, f64) {
    let frac = clamp_frac(eaqi / 100.0);
    if eaqi < 20.0 {
        ("Good", frac)
    } else if eaqi < 40.0 {
        ("Fair", frac)
    } else if eaqi < 60.0 {
        ("Moderate", frac)
    } else if eaqi < 80.0 {
        ("Poor", frac)
    } else if eaqi < 100.0 {
        ("Very Poor", frac)
    } else {
        ("Extremely Poor", frac)
    }
}

fn aqi_val(v: f64) -> String {
    format!("{}", v.round() as i64)
}

fn clamp_frac(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn daily_range(d: &WxDailyData, n: usize, unit: &str) -> (i32, i32, bool) {
    let rows = WX_DAILY_ROWS.min(n);
    if rows == 0 {
        return (0, 0, false);
    }
    let mut lo = temp_int(at(&d.temperature_2m_min, 0), unit);
    let mut hi = temp_int(at(&d.temperature_2m_max, 0), unit);
    for i in 1..rows {
        let v = temp_int(at(&d.temperature_2m_min, i), unit);
        if v < lo {
            lo = v;
        }
        let v = temp_int(at(&d.temperature_2m_max, i), unit);
        if v > hi {
            hi = v;
        }
    }
    (lo, hi, true)
}

fn wind_kmh_in_unit(kmh: f64, unit: &str) -> f64 {
    if unit == "fahrenheit" {
        kmh * 0.621371
    } else {
        kmh
    }
}

fn hour_field(iso: &str) -> String {
    if iso.len() >= 13 {
        iso[11..13].to_string()
    } else {
        String::new()
    }
}

fn build_air(air: Option<&WxAirResponse>) -> WxAir {
    let Some(air) = air else {
        return WxAir {
            available: false,
            eaqi: 0,
            verdict: String::new(),
            frac: 0.0,
            pm25: String::new(),
            pm10: String::new(),
            ozone: String::new(),
        };
    };
    if air.hourly.time.is_empty() {
        return WxAir {
            available: false,
            eaqi: 0,
            verdict: String::new(),
            frac: 0.0,
            pm25: String::new(),
            pm10: String::new(),
            ozone: String::new(),
        };
    }
    let idx = current_hour_index(&air.hourly.time);
    let eaqi = at(&air.hourly.european_aqi, idx);
    let (verdict, frac) = aqi_verdict(eaqi);
    WxAir {
        available: true,
        eaqi: eaqi.round() as i32,
        verdict: verdict.into(),
        frac,
        pm25: aqi_val(at(&air.hourly.pm25, idx)),
        pm10: aqi_val(at(&air.hourly.pm10, idx)),
        ozone: aqi_val(at(&air.hourly.ozone, idx)),
    }
}

fn build_frame(
    data: &WxForecastResponse,
    air: Option<&WxAirResponse>,
    loc: &WxLocation,
    unit: &str,
    clock24: bool,
) -> WxFrame {
    let h = &data.hourly;
    let idx = current_hour_index(&h.time);
    let now = LocalTime::now();
    let mut frame = WxFrame {
        status: "loaded".into(),
        location: loc.location_line(),
        city: loc.city.clone(),
        has_data: true,
        hourly: Vec::new(),
        daily: Vec::new(),
        updated_at: fmt_clock_time(now, clock24),
        moon: Some(build_moon_unix(now_unix_utc())),
        air: Some(build_air(air)),
        ..WxFrame::default()
    };

    let sunrise = data
        .daily
        .sunrise
        .first()
        .map(|s| fmt_clock(s, clock24))
        .unwrap_or_default();
    let sunset = data
        .daily
        .sunset
        .first()
        .map(|s| fmt_clock(s, clock24))
        .unwrap_or_default();

    let mut today_hi = 0;
    let mut today_lo = 0;
    let mut today_high = String::new();
    let mut today_low = String::new();
    if !data.daily.temperature_2m_max.is_empty() {
        today_hi = temp_int(data.daily.temperature_2m_max[0], unit);
        today_high = fmt_temp(data.daily.temperature_2m_max[0], unit);
    }
    if !data.daily.temperature_2m_min.is_empty() {
        today_lo = temp_int(data.daily.temperature_2m_min[0], unit);
        today_low = fmt_temp(data.daily.temperature_2m_min[0], unit);
    }

    if idx < h.time.len() && !h.time.is_empty() {
        let code = at(&h.weather_code, idx) as i32;
        let is_day = at(&h.is_day, idx) > 0.5;
        let cond = wmo_condition(code);
        let celsius = at(&h.temperature_2m, idx);
        let feels = at(&h.apparent_temperature, idx);
        let wind_kmh = at(&h.wind_speed_10m, idx);
        let wind_deg = at(&h.wind_direction_10m, idx);
        frame.current = Some(WxCurrent {
            icon: weather_icon(cond, is_day).into(),
            condition: condition_label(code).into(),
            code,
            is_day,
            temperature: fmt_temp(celsius, unit),
            feels_like: fmt_temp(feels, unit),
            humidity: clamp_int(at(&h.relative_humidity_2m, idx), 0, 100),
            uv_index: clamp_int(at(&h.uv_index, idx), 0, 15),
            wind: wind_value(wind_kmh, unit),
            wind_units: wind_units(unit).into(),
            wind_dir: wind_cardinal(wind_deg).into(),
            wind_deg: clamp_int(wind_deg, 0, 360),
            precip: fmt_precip(at(&h.precipitation, idx), unit),
            precip_prob: clamp_int(at(&h.precipitation_probability, idx), 0, 100),
            visibility: fmt_visibility(at(&h.visibility, idx), unit),
            pressure: fmt_pressure(at(&h.pressure_msl, idx)),
            sunrise,
            sunset,
            hi: today_hi,
            lo: today_lo,
            high: today_high,
            low: today_low,
            temp: temp_int(celsius, unit),
            feels: temp_int(feels, unit),
            wind_value: wind_kmh_in_unit(wind_kmh, unit).round() as i32,
        });
    }

    let end = (idx + 24).min(h.time.len());
    for i in idx..end {
        let code = at(&h.weather_code, i) as i32;
        let is_day = at(&h.is_day, i) > 0.5;
        let cond = wmo_condition(code);
        let celsius = at(&h.temperature_2m, i);
        frame.hourly.push(WxHour {
            time: fmt_hour(&h.time[i], clock24),
            hour: hour_field(&h.time[i]),
            icon: weather_icon(cond, is_day).into(),
            code,
            is_day,
            temp: temp_int(celsius, unit),
            temperature: fmt_temp(celsius, unit),
            uv: format!("{} UV", clamp_int(at(&h.uv_index, i), 0, 15)),
            precip: clamp_int(at(&h.precipitation_probability, i), 0, 100),
        });
    }

    let d = &data.daily;
    let dend = 7.min(d.time.len());
    let (range_lo, range_hi, have_range) = daily_range(d, dend, unit);
    for i in 0..dend {
        let code = at(&d.weather_code, i) as i32;
        let cond = wmo_condition(code);
        let hi = at(&d.temperature_2m_max, i);
        let lo = at(&d.temperature_2m_min, i);
        let hi_i = temp_int(hi, unit);
        let lo_i = temp_int(lo, unit);
        let weekday = fmt_weekday(&d.time[i]);
        let mut lo_frac = 0.0;
        let mut hi_frac = 1.0;
        if have_range && range_hi > range_lo {
            let span = (range_hi - range_lo) as f64;
            lo_frac = clamp_frac((lo_i - range_lo) as f64 / span);
            hi_frac = clamp_frac((hi_i - range_lo) as f64 / span);
        }
        frame.daily.push(WxDay {
            weekday: weekday.clone(),
            day: weekday,
            icon: weather_icon(cond, true).into(),
            code,
            hi: hi_i,
            lo: lo_i,
            high: fmt_temp(hi, unit),
            low: fmt_temp(lo, unit),
            lo_frac,
            hi_frac,
        });
    }
    frame
}

pub fn start(d: &Arc<Daemon>) {
    start_with_fetch(d, Arc::new(|url| default_fetch(url)));
}

pub fn start_with_fetch(d: &Arc<Daemon>, fetch: WxFetch) {
    let topic = d.register_topic("weather");
    let s = Arc::new(WxState::new(topic, fetch, d.quit.clone()));
    s.publish_frame(WxFrame {
        status: "loading".into(),
        hourly: Vec::new(),
        daily: Vec::new(),
        ..WxFrame::default()
    });
    let sc = s.clone();
    d.register_call(
        "weather.configure",
        Arc::new(move |raw| {
            let location = raw
                .get("location")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let mut next = WxConfig {
                query: location,
                unit: raw
                    .get("unit")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                clock24: true,
                ..WxConfig::default()
            };
            if let Some(lat) = raw.get("lat").and_then(|v| v.as_f64()) {
                next.lat = lat;
            }
            if let Some(lon) = raw.get("lon").and_then(|v| v.as_f64()) {
                next.lon = lon;
            }
            if next.unit.is_empty() {
                next.unit = "auto".into();
            }
            if let Some(c) = raw.get("clock24").and_then(|v| v.as_bool()) {
                next.clock24 = c;
            }
            sc.configure(next);
            Ok(json!({"ok": true}))
        }),
    );
    let sr = s.clone();
    d.register_call(
        "weather.retry",
        Arc::new(move |_| {
            sr.signal_wake();
            Ok(json!({"ok": true}))
        }),
    );
    thread::spawn(move || s.run());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statestream::StateTopic;
    use crate::testutil::test_lock;
    use std::collections::HashMap;
    use std::sync::Mutex as StdMutex;

    fn url_host(url: &str) -> String {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .unwrap_or(url);
        rest.split('/').next().unwrap_or(rest).to_string()
    }

    #[test]
    fn wmo_condition_cases() {
        let cases = [
            (0, COND_CLEAR),
            (1, COND_PARTLY_CLOUDY),
            (2, COND_PARTLY_CLOUDY),
            (3, COND_OVERCAST),
            (45, COND_FOG),
            (48, COND_FOG),
            (51, COND_DRIZZLE),
            (53, COND_DRIZZLE),
            (55, COND_DRIZZLE),
            (56, COND_SLEET),
            (57, COND_SLEET),
            (61, COND_LIGHT_RAIN),
            (63, COND_RAIN),
            (65, COND_HEAVY_RAIN),
            (66, COND_SLEET),
            (67, COND_SLEET),
            (71, COND_LIGHT_SNOW),
            (73, COND_SNOW),
            (75, COND_HEAVY_SNOW),
            (77, COND_SNOW),
            (80, COND_RAIN),
            (81, COND_RAIN),
            (82, COND_RAIN),
            (85, COND_SNOW),
            (86, COND_SNOW),
            (95, COND_THUNDERSTORM),
            (96, COND_THUNDERSTORM),
            (99, COND_THUNDERSTORM),
            (4, COND_UNKNOWN),
            (78, COND_UNKNOWN),
            (100, COND_UNKNOWN),
            (-1, COND_UNKNOWN),
        ];
        for (code, want) in cases {
            assert_eq!(wmo_condition(code), want, "wmoCondition({code})");
        }
    }

    #[test]
    fn weather_icon_table() {
        let table = [
            (COND_CLEAR, "wx-clear-day", "wx-clear-night"),
            (COND_PARTLY_CLOUDY, "wx-partly-cloudy-day", "wx-partly-cloudy-night"),
            (COND_CLOUDY, "wx-cloudy", "wx-cloudy"),
            (COND_OVERCAST, "wx-overcast", "wx-overcast"),
            (COND_MIST, "wx-mist", "wx-mist"),
            (COND_FOG, "wx-fog", "wx-fog"),
            (COND_LIGHT_RAIN, "wx-rain-light", "wx-rain-light"),
            (COND_RAIN, "wx-rain", "wx-rain"),
            (COND_HEAVY_RAIN, "wx-rain-heavy", "wx-rain-heavy"),
            (COND_DRIZZLE, "wx-drizzle", "wx-drizzle"),
            (COND_LIGHT_SNOW, "wx-snow-light", "wx-snow-light"),
            (COND_SNOW, "wx-snow", "wx-snow"),
            (COND_HEAVY_SNOW, "wx-snow-heavy", "wx-snow-heavy"),
            (COND_SLEET, "wx-sleet", "wx-sleet"),
            (COND_THUNDERSTORM, "wx-thunderstorm", "wx-thunderstorm"),
            (COND_WINDY, "wx-windy", "wx-windy"),
            (COND_HAIL, "wx-hail", "wx-hail"),
            (COND_UNKNOWN, "wx-unknown", "wx-unknown"),
        ];
        assert_eq!(table.len(), 18);
        for (cond, day, night) in table {
            assert_eq!(weather_icon(cond, true), day);
            assert_eq!(weather_icon(cond, false), night);
        }
    }

    #[test]
    fn unit_conversions() {
        assert_eq!(fmt_temp(0.0, "celsius"), "0\u{00b0}C");
        assert_eq!(fmt_temp(0.0, "fahrenheit"), "32\u{00b0}F");
        assert_eq!(fmt_temp(100.0, "fahrenheit"), "212\u{00b0}F");
        assert_eq!(fmt_temp(20.0, "celsius"), "20\u{00b0}C");
        assert_eq!(wind_value(100.0, "fahrenheit"), "62");
        assert_eq!(wind_value(10.0, "celsius"), "10");
        assert_eq!(wind_units("celsius"), " kmh winds");
        assert_eq!(wind_units("fahrenheit"), " mph winds");
        assert_eq!(temp_int(23.4, "celsius"), 23);
        assert_eq!(temp_int(23.4, "fahrenheit"), 74);
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            weather_error_message(WX_ERR_NETWORK),
            "Error loading weather. Check network."
        );
        assert_eq!(
            weather_error_message(WX_ERR_API_KEY_MISSING),
            "Error loading weather. Api key missing."
        );
        assert_eq!(
            weather_error_message(WX_ERR_LOCATION_NOT_FOUND),
            "Error loading weather. Location not found."
        );
        assert_eq!(
            weather_error_message(WX_ERR_RATE_LIMITED),
            "Error loading weather. Too many requests."
        );
        assert_eq!(weather_error_message(WX_ERR_OTHER), "Error loading weather.");
    }

    #[test]
    fn retryable_kinds() {
        assert!(wx_retryable(WX_ERR_NETWORK));
        assert!(wx_retryable(WX_ERR_RATE_LIMITED));
        assert!(!wx_retryable(WX_ERR_LOCATION_NOT_FOUND));
        assert!(!wx_retryable(WX_ERR_API_KEY_MISSING));
        assert!(!wx_retryable(WX_ERR_OTHER));
    }

    #[test]
    fn location_line_cases() {
        assert_eq!(
            WxLocation {
                city: "Berlin".into(),
                region: "Berlin".into(),
                country: "Germany".into(),
                ..WxLocation::default()
            }
            .location_line(),
            "Berlin, Berlin"
        );
        assert_eq!(
            WxLocation {
                city: "Berlin".into(),
                country: "Germany".into(),
                ..WxLocation::default()
            }
            .location_line(),
            "Berlin, Germany"
        );
        assert_eq!(
            WxLocation {
                lat: 52.5,
                lon: 13.4,
                ..WxLocation::default()
            }
            .location_line(),
            "52.5, 13.4"
        );
    }

    fn hour_offset(h: i32) -> String {
        let now = LocalTime::now();
        let unix = now.unix_secs() + i64::from(h) * 3600;
        let t = crate::timeutil::unix_to_local(unix);
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}",
            t.year, t.month, t.day, t.hour, t.min
        )
    }

    #[test]
    fn current_hour_index_cases() {
        let times = vec![
            hour_offset(-2),
            hour_offset(-1),
            hour_offset(1),
            hour_offset(2),
        ];
        assert_eq!(current_hour_index(&times), 1);
        assert_eq!(current_hour_index(&[hour_offset(-3), hour_offset(-2)]), 0);
    }

    fn hour_time_trunc(h: i32) -> String {
        let now = LocalTime::now();
        let unix = now.unix_secs() - i64::from(now.min) * 60 - i64::from(now.sec) + i64::from(h) * 3600;
        let t = crate::timeutil::unix_to_local(unix);
        format!(
            "{:04}-{:02}-{:02}T{:02}:00",
            t.year, t.month, t.day, t.hour
        )
    }

    #[test]
    fn build_frame_synthetic() {
        let mut htime = Vec::new();
        let mut temp = Vec::new();
        let mut code = Vec::new();
        let mut isday = Vec::new();
        let mut uv = Vec::new();
        let mut hum = Vec::new();
        let mut feels = Vec::new();
        let mut wind = Vec::new();
        let mut precip = Vec::new();
        let mut winddir = Vec::new();
        let mut vis = Vec::new();
        let mut pres = Vec::new();
        let mut pmm = Vec::new();
        let mut eaqi = Vec::new();
        let mut pm25 = Vec::new();
        let mut pm10 = Vec::new();
        let mut ozone = Vec::new();
        for i in 0..30 {
            htime.push(hour_time_trunc(i - 5));
            temp.push(20.0);
            code.push(0.0);
            let hour = ((i - 5) % 24 + 24) % 24;
            isday.push(if hour >= 6 && hour < 18 { 1.0 } else { 0.0 });
            uv.push(3.0);
            hum.push(55.0);
            feels.push(19.0);
            wind.push(10.0);
            precip.push(40.0);
            winddir.push(270.0);
            vis.push(24000.0);
            pres.push(1013.0);
            pmm.push(0.2);
            eaqi.push(42.0);
            pm25.push(8.0);
            pm10.push(15.0);
            ozone.push(60.0);
        }
        let mut dtime = Vec::new();
        let mut sunrise = Vec::new();
        let mut sunset = Vec::new();
        let mut dcode = Vec::new();
        let mut dmax = Vec::new();
        let mut dmin = Vec::new();
        for i in 0..10 {
            let now = LocalTime::now();
            let unix = now.unix_secs() + i64::from(i) * 86400;
            let t = crate::timeutil::unix_to_local(unix);
            let day = format!("{:04}-{:02}-{:02}", t.year, t.month, t.day);
            sunrise.push(format!("{day}T05:30"));
            sunset.push(format!("{day}T21:15"));
            dtime.push(day);
            dcode.push(0.0);
            dmax.push(25.0);
            dmin.push(12.0);
        }
        let data = WxForecastResponse {
            hourly: WxHourlyData {
                time: htime.clone(),
                temperature_2m: temp,
                weather_code: code,
                is_day: isday,
                uv_index: uv,
                relative_humidity_2m: hum,
                apparent_temperature: feels,
                wind_speed_10m: wind,
                precipitation_probability: precip,
                wind_direction_10m: winddir,
                visibility: vis,
                pressure_msl: pres,
                precipitation: pmm,
            },
            daily: WxDailyData {
                time: dtime,
                weather_code: dcode,
                temperature_2m_max: dmax,
                temperature_2m_min: dmin,
                sunrise,
                sunset,
            },
        };
        let loc = WxLocation {
            city: "Testville".into(),
            region: "Testshire".into(),
            lat: 1.0,
            lon: 2.0,
            ..WxLocation::default()
        };
        let air = WxAirResponse {
            hourly: WxAirData {
                time: htime,
                european_aqi: eaqi,
                pm25,
                pm10,
                ozone,
            },
        };
        let frame = build_frame(&data, Some(&air), &loc, "celsius", true);
        assert_eq!(frame.status, "loaded");
        assert!(frame.has_data);
        assert_eq!(frame.location, "Testville, Testshire");
        let current = frame.current.as_ref().expect("current");
        assert_eq!(current.temperature, "20\u{00b0}C");
        assert_eq!(current.humidity, 55);
        assert_eq!(current.uv_index, 3);
        assert_eq!(current.wind, "10");
        assert_eq!(current.wind_units, " kmh winds");
        assert_eq!(current.sunrise, "05:30");
        assert_eq!(current.sunset, "21:15");
        assert_eq!(frame.hourly.len(), 24);
        assert_eq!(frame.daily.len(), 7);
        assert_eq!(frame.daily[0].icon, "wx-clear-day");
        assert_eq!(frame.daily[0].high, "25\u{00b0}C");
        assert_eq!(frame.daily[0].low, "12\u{00b0}C");
        assert_eq!(frame.hourly[0].uv, "3 UV");
        assert_eq!(current.condition, "Clear");
        assert_eq!(current.wind_dir, "W");
        assert_eq!(current.wind_deg, 270);
        assert_eq!(current.visibility, "24 km");
        assert_eq!(current.pressure, "1013 hPa");
        assert_eq!(current.precip, "0.2 mm");
        assert_eq!(current.precip_prob, 40);
        assert_eq!(current.hi, 25);
        assert_eq!(current.lo, 12);
        assert_eq!(current.high, "25\u{00b0}C");
        assert_eq!(current.low, "12\u{00b0}C");
        assert_eq!(frame.daily[0].lo_frac, 0.0);
        assert_eq!(frame.daily[0].hi_frac, 1.0);
        let moon = frame.moon.as_ref().expect("moon");
        assert!(!moon.name.is_empty());
        assert!(moon.illumination >= 0 && moon.illumination <= 100);
        let airf = frame.air.as_ref().expect("air");
        assert!(airf.available);
        assert_eq!(airf.eaqi, 42);
        assert_eq!(airf.verdict, "Moderate");
        assert_eq!(airf.pm25, "8");
        assert_eq!(airf.pm10, "15");
        assert_eq!(airf.ozone, "60");
        assert!(!frame.updated_at.is_empty());
        let b = serde_json::to_vec(&frame).unwrap();
        let _: Value = serde_json::from_slice(&b).unwrap();
    }

    #[test]
    fn condition_label_cases() {
        let cases = [
            (0, "Clear"),
            (2, "Cloudy"),
            (3, "Cloudy"),
            (45, "Fog"),
            (48, "Fog"),
            (61, "Rain"),
            (80, "Rain"),
            (71, "Snow"),
            (86, "Snow"),
            (95, "Thunder"),
            (99, "Thunder"),
        ];
        for (code, want) in cases {
            assert_eq!(condition_label(code), want);
        }
    }

    #[test]
    fn wind_cardinal_cases() {
        let cases = [
            (0.0, "N"),
            (45.0, "NE"),
            (90.0, "E"),
            (135.0, "SE"),
            (180.0, "S"),
            (225.0, "SW"),
            (270.0, "W"),
            (315.0, "NW"),
            (359.0, "N"),
        ];
        for (deg, want) in cases {
            assert_eq!(wind_cardinal(deg), want, "{deg}");
        }
    }

    #[test]
    fn aqi_verdict_cases() {
        assert_eq!(aqi_verdict(10.0).0, "Good");
        assert_eq!(aqi_verdict(30.0).0, "Fair");
        assert_eq!(aqi_verdict(50.0).0, "Moderate");
        assert_eq!(aqi_verdict(70.0).0, "Poor");
        assert_eq!(aqi_verdict(90.0).0, "Very Poor");
        assert_eq!(aqi_verdict(120.0).0, "Extremely Poor");
        assert_eq!(aqi_verdict(50.0).1, 0.5);
        assert_eq!(aqi_verdict(150.0).1, 1.0);
        assert_eq!(aqi_verdict(-5.0).1, 0.0);
    }

    #[test]
    fn moon_phase_cases() {
        const SYNODIC: f64 = 29.53058867;
        let quarter = (SYNODIC / 4.0 * 86400.0) as i64;
        let rows = [
            (MOON_REF_UNIX, 0, 0.0, 0.02),
            (MOON_REF_UNIX + quarter, 2, 0.45, 0.55),
            (MOON_REF_UNIX + 2 * quarter, 4, 0.98, 1.0),
            (MOON_REF_UNIX + 3 * quarter, 6, 0.45, 0.55),
        ];
        for (at, idx, lo, hi) in rows {
            let (got, _, illum) = moon_phase_unix(at);
            assert_eq!(got, idx, "moon idx at {at}");
            assert!(illum >= lo && illum <= hi, "illum {illum} at {at}");
        }
        let first = build_moon_unix(MOON_REF_UNIX + quarter);
        assert!(first.waxing);
        assert_eq!(first.name, "First Quarter");
        let last = build_moon_unix(MOON_REF_UNIX + 3 * quarter);
        assert!(!last.waxing);
        assert_eq!(last.name, "Last Quarter");
    }

    #[test]
    fn resolve_unit_cases() {
        let _g = test_lock();
        let old_m = std::env::var_os("LC_MEASUREMENT");
        let old_l = std::env::var_os("LANG");
        std::env::set_var("LC_MEASUREMENT", "");
        std::env::set_var("LANG", "en_US.UTF-8");
        assert_eq!(resolve_unit("auto"), "fahrenheit");
        std::env::set_var("LANG", "de_DE.UTF-8");
        assert_eq!(resolve_unit("auto"), "celsius");
        assert_eq!(resolve_unit("fahrenheit"), "fahrenheit");
        match old_m {
            Some(v) => std::env::set_var("LC_MEASUREMENT", v),
            None => std::env::remove_var("LC_MEASUREMENT"),
        }
        match old_l {
            Some(v) => std::env::set_var("LANG", v),
            None => std::env::remove_var("LANG"),
        }
    }

    struct FakeNet {
        bodies: HashMap<String, String>,
        seen: StdMutex<Vec<String>>,
    }

    impl FakeNet {
        fn fetch(self: &Arc<Self>) -> WxFetch {
            let me = self.clone();
            Arc::new(move |url: &str| {
                let host = url_host(url);
                me.seen.lock().unwrap().push(host.clone());
                match me.bodies.get(&host) {
                    Some(body) => Ok((200, body.as_bytes().to_vec())),
                    None => Err(format!("no network in this test: {url}")),
                }
            })
        }
    }

    fn new_test_weather(bodies: HashMap<String, String>) -> (Arc<WxState>, Arc<FakeNet>) {
        let net = Arc::new(FakeNet {
            bodies,
            seen: StdMutex::new(Vec::new()),
        });
        let s = Arc::new(WxState::new(
            StateTopic::new_state(),
            net.fetch(),
            Arc::new(AtomicBool::new(false)),
        ));
        (s, net)
    }

    #[test]
    fn resolve_location_makes_no_request_unless_asked() {
        let mut bodies = HashMap::new();
        bodies.insert(
            "ipwho.is".into(),
            r#"{"success":true,"city":"Pune","region":"MH","country":"India","latitude":18.5,"longitude":73.8}"#.into(),
        );
        bodies.insert(
            "geocoding-api.open-meteo.com".into(),
            r#"{"results":[{"name":"Berlin","admin1":"Berlin","country":"Germany","latitude":52.5,"longitude":13.4}]}"#.into(),
        );
        let (s, net) = new_test_weather(bodies);
        for unset in [
            WxConfig::default(),
            WxConfig {
                query: String::new(),
                ..WxConfig::default()
            },
            WxConfig {
                unit: "celsius".into(),
                clock24: true,
                ..WxConfig::default()
            },
        ] {
            let got = s.resolve_location(&unset).unwrap();
            assert!(got.is_none(), "unset location should stay empty");
        }
        let coords = s
            .resolve_location(&WxConfig {
                lat: 48.1,
                lon: 11.6,
                ..WxConfig::default()
            })
            .unwrap()
            .unwrap();
        assert_eq!(coords.lat, 48.1);
        assert!(net.seen.lock().unwrap().is_empty());

        let auto = s
            .resolve_location(&WxConfig {
                query: "auto".into(),
                ..WxConfig::default()
            })
            .unwrap()
            .unwrap();
        assert_eq!(auto.city, "Pune");
        let auto_up = s
            .resolve_location(&WxConfig {
                query: "AUTO".into(),
                ..WxConfig::default()
            })
            .unwrap()
            .unwrap();
        assert_eq!(auto_up.city, "Pune");
        let berlin = s
            .resolve_location(&WxConfig {
                query: "Berlin".into(),
                ..WxConfig::default()
            })
            .unwrap()
            .unwrap();
        assert_eq!(berlin.city, "Berlin");
        assert_eq!(
            *net.seen.lock().unwrap(),
            vec![
                "ipwho.is".to_string(),
                "ipwho.is".to_string(),
                "geocoding-api.open-meteo.com".to_string()
            ]
        );
    }

    #[test]
    fn fetch_once_with_no_location_publishes_the_quiet_state() {
        let (s, net) = new_test_weather(HashMap::new());
        let sub = s.topic.subscribe();
        assert!(s.fetch_once());
        assert!(sub.try_recv().is_none());

        s.configure(WxConfig {
            unit: "auto".into(),
            clock24: true,
            ..WxConfig::default()
        });
        assert!(s.take_wake(), "first configure must wake the poller");
        assert!(s.fetch_once());
        let frame: Value = serde_json::from_slice(&sub.try_recv().expect("frame")).unwrap();
        assert_eq!(frame["status"], "noLocation");
        assert_eq!(frame["error"], "");
        assert_eq!(frame["errorKind"], "");
        assert_eq!(frame["hasData"], false);
        assert!(net.seen.lock().unwrap().is_empty());
        s.topic.unsubscribe(&sub);
    }
}
