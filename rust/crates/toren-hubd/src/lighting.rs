//! Lighting control plane: OpenRGB SDK + native Aura, fail-closed.

use crate::aura::{
    aura_effect_from_mode, aura_installed, aura_mode_for_effect, aura_mode_for_legacy_mode,
    aura_restore, aura_server_up, aura_write, combine_lighting_devices, read_aura_devices,
    AURA_PROVIDER,
};
use crate::error::{err, Result};
use crate::lightingfx::{can_paint, ensure_animator, fx_by_id, fx_frame, paint_mode, FX_EFFECTS};
use crate::openrgb::{
    orgb_dial, OrgbConn, OrgbDevice, OrgbMode, ORGB_ADDR, ORGB_DIRECTIONS, MODE_HAS_BRIGHTNESS,
    MODE_HAS_PER_LED_COLOR, MODE_HAS_SPEED,
};
use crate::schemes::toren_cache_dir;
use crate::util::{config_home, look_path, print_json};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::io::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const LIGHTING_UNIT: &str = "toren-openrgb";
pub const LIGHTING_FALLBACK: &str = "#E6E6E6";
const LIGHTING_MIN_CHANNEL: i32 = 96;
const LIGHTING_WASH_MAX: i32 = 180;
const LIGHTING_WASH_SPREAD: i32 = 70;
const LIGHTING_WASH_GAIN: i32 = 2;

const LIGHTING_OPENRGB: u8 = 1 << 0;
const LIGHTING_AURA: u8 = 1 << 1;
const LIGHTING_ALL: u8 = LIGHTING_OPENRGB | LIGHTING_AURA;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LightingSettings {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub managed: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<String>,
    #[serde(default, rename = "zoneColors", skip_serializing_if = "HashMap::is_empty")]
    pub zone_colors: HashMap<String, String>,
    #[serde(default)]
    pub brightness: i32,
    #[serde(default)]
    pub speed: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub direction: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub restore: String,
}

impl Default for LightingSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            managed: false,
            mode: String::new(),
            effect: String::new(),
            source: String::new(),
            colors: Vec::new(),
            zone_colors: HashMap::new(),
            brightness: 0,
            speed: 0,
            direction: String::new(),
            restore: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LightingState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub devices: HashMap<String, LightingSettings>,
}

pub fn lighting_path() -> PathBuf {
    config_home().join("toren").join("lighting.json")
}

pub fn load_lighting() -> LightingState {
    let Ok(b) = fs::read(lighting_path()) else {
        return LightingState::default();
    };
    match serde_json::from_slice::<LightingState>(&b) {
        Ok(s) => s,
        Err(_) => LightingState::default(),
    }
}

pub fn save_lighting(s: &LightingState) -> Result<()> {
    let p = lighting_path();
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut b = serde_json::to_vec_pretty(s)?;
    b.push(b'\n');
    crate::util::atomic_write(p, &b, 0o644)
}

pub fn device_key(d: &OrgbDevice) -> String {
    if !d.serial.is_empty() {
        format!("{}#{}", d.name, d.serial)
    } else {
        d.name.clone()
    }
}

#[derive(Clone, Debug, Default, Serialize)]
struct LightMode {
    name: String,
    speed: bool,
    brightness: bool,
    colors: i32,
    #[serde(rename = "perLed")]
    per_led: bool,
    #[serde(rename = "canSave")]
    can_save: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    directions: Vec<String>,
    #[serde(rename = "speedPct")]
    speed_pct: i32,
    #[serde(rename = "briPct")]
    bri_pct: i32,
}

#[derive(Clone, Debug, Default, Serialize)]
struct LightZone {
    name: String,
    leds: i32,
}

#[derive(Clone, Debug, Default, Serialize)]
struct LightFx {
    id: String,
    label: String,
    speed: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
struct LightDevice {
    key: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    vendor: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    type_: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    location: String,
    online: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    active: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modes: Vec<LightMode>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    effects: Vec<LightFx>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    zones: Vec<LightZone>,
    managed: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    effect: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    source: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    colors: Vec<String>,
    #[serde(rename = "zoneColors", skip_serializing_if = "HashMap::is_empty")]
    zone_colors: HashMap<String, String>,
    brightness: i32,
    speed: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    direction: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    restore: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LightReport {
    pub available: bool,
    pub enabled: bool,
    pub server: bool,
    pub accent: String,
    #[serde(default)]
    pub devices: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn openrgb_installed() -> bool {
    look_path("openrgb").is_some()
}

fn lighting_available() -> bool {
    openrgb_installed() || aura_installed()
}

pub fn run_lighting(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err(
            "lighting needs a subcommand: state|scan|enable|disable|set|apply|accent|save|release|animate",
        ));
    }
    match args[0].as_str() {
        "state" => print_json(&lighting_state_report()),
        "scan" => print_json(&lighting_scan()),
        "enable" => lighting_enable(true),
        "disable" => lighting_enable(false),
        "set" => {
            if args.len() < 3 {
                return Err(err("lighting set needs <key> <json>"));
            }
            lighting_set(&args[1], &args[2])
        }
        "apply" => lighting_apply(""),
        "accent" => {
            let accent = args.get(1).map(|s| s.as_str()).unwrap_or("");
            lighting_apply(accent)
        }
        "save" => {
            if args.len() < 2 {
                return Err(err("lighting save needs <key>"));
            }
            lighting_save_to_device(&args[1])
        }
        "release" => {
            if args.len() < 2 {
                return Err(err("lighting release needs <key>"));
            }
            lighting_release(&args[1])
        }
        "animate" => crate::lightingfx::run_animate(),
        other => Err(err(format!("unknown lighting subcommand: {other}"))),
    }
}

fn lighting_state_report() -> serde_json::Value {
    let st = load_lighting();
    let mut devices: Vec<LightDevice> = st
        .devices
        .iter()
        .map(|(k, s)| saved_view(k, s))
        .collect();
    sort_devices(&mut devices);
    serde_json::json!({
        "available": lighting_available(),
        "enabled": st.enabled,
        "server": (aura_installed() && aura_server_up()) || server_up(),
        "accent": accent_color(),
        "devices": devices,
    })
}

fn lighting_scan() -> serde_json::Value {
    let mut rep = lighting_state_report();
    if !rep.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false) {
        return rep;
    }
    if !rep.get("available").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Some(obj) = rep.as_object_mut() {
            obj.insert(
                "error".into(),
                serde_json::Value::String("No supported lighting provider is installed.".into()),
            );
        }
        return rep;
    }
    match access(true, true, LIGHTING_ALL, |_o, live| {
        let st = remember_first_sight(&live);
        Ok(live_report(&st, &live))
    }) {
        Ok(v) => v,
        Err(e) => {
            if let Some(obj) = rep.as_object_mut() {
                obj.insert("error".into(), serde_json::Value::String(e.to_string()));
            }
            rep
        }
    }
}

pub fn remember_first_sight(live: &[OrgbDevice]) -> LightingState {
    let mut st = load_lighting();
    let mut dirty = false;
    for d in live {
        let key = device_key(d);
        let mut s = st.devices.get(&key).cloned();
        for alias in &d.aliases {
            let Some(mut old) = st.devices.get(alias).cloned() else {
                continue;
            };
            if s.is_none() || first_sight_defaults(s.as_ref().unwrap()) {
                old.name = d.name.clone();
                st.devices.insert(key.clone(), old.clone());
                s = Some(old.clone());
                if d.provider == AURA_PROVIDER {
                    let entry = st.devices.get_mut(&key).unwrap();
                    if !old.effect.is_empty() {
                        entry.mode = aura_mode_for_effect(&old.effect, d);
                        entry.effect.clear();
                    } else {
                        entry.mode = aura_mode_for_legacy_mode(&old.mode, d);
                    }
                    s = st.devices.get(&key).cloned();
                }
            }
            st.devices.remove(alias);
            dirty = true;
        }
        if s.is_none() {
            st.devices.insert(
                key.clone(),
                LightingSettings {
                    name: d.name.clone(),
                    brightness: -1,
                    speed: -1,
                    source: "accent".into(),
                    ..Default::default()
                },
            );
            dirty = true;
        }
        if let Some(entry) = st.devices.get_mut(&key) {
            let restore_ok = d.mode(&entry.restore).is_some();
            if !restore_ok && !d.modes.is_empty() {
                let idx = d.active_mode.max(0) as usize;
                if idx < d.modes.len() {
                    entry.restore = d.modes[idx].name.clone();
                    dirty = true;
                }
            }
        }
    }
    if dirty {
        let _ = save_lighting(&st);
    }
    st
}

fn first_sight_defaults(s: &LightingSettings) -> bool {
    !s.managed
        && s.mode.is_empty()
        && s.effect.is_empty()
        && (s.source.is_empty() || s.source == "accent")
        && s.colors.is_empty()
        && s.zone_colors.is_empty()
        && s.brightness < 0
        && s.speed < 0
        && s.direction.is_empty()
}

fn live_report(st: &LightingState, live: &[OrgbDevice]) -> serde_json::Value {
    serde_json::json!({
        "available": true,
        "enabled": st.enabled,
        "server": true,
        "accent": accent_color(),
        "devices": merge_views(live, st),
    })
}

fn after_write(o: Option<&mut OrgbConn>, live: Vec<OrgbDevice>) -> Vec<OrgbDevice> {
    let mut openrgb = Vec::new();
    if let Some(conn) = o {
        if let Ok(devs) = conn.devices() {
            openrgb = devs;
        }
    }
    let aura = read_aura_devices().unwrap_or_default();
    let fresh = combine_lighting_devices(openrgb, aura);
    if !fresh.is_empty() {
        fresh
    } else {
        live
    }
}

fn merge_views(live: &[OrgbDevice], st: &LightingState) -> Vec<LightDevice> {
    let mut seen = HashMap::new();
    let mut out = Vec::new();
    for d in live {
        let key = device_key(d);
        seen.insert(key.clone(), true);
        let fallback = LightingSettings {
            brightness: -1,
            speed: -1,
            ..Default::default()
        };
        let s = st.devices.get(&key).unwrap_or(&fallback);
        let mut v = saved_view(&key, s);
        v.name = d.name.clone();
        v.vendor = d.vendor.clone();
        v.type_ = d.type_.clone();
        v.description = d.description.clone();
        v.location = d.location.clone();
        v.online = true;
        if !d.modes.is_empty() {
            let idx = d.active_mode.max(0) as usize;
            if idx < d.modes.len() {
                v.active = d.modes[idx].name.clone();
            }
        }
        if v.mode.is_empty() {
            v.mode = v.active.clone();
        }
        for m in &d.modes {
            v.modes.push(LightMode {
                name: m.name.clone(),
                speed: m.has(MODE_HAS_SPEED),
                brightness: m.has(MODE_HAS_BRIGHTNESS),
                colors: m.colors_max as i32,
                per_led: m.has(MODE_HAS_PER_LED_COLOR),
                can_save: m.can_save(),
                directions: m.directions(),
                speed_pct: as_percent(m.speed, m.speed_min, m.speed_max),
                bri_pct: as_percent(m.bri, m.bri_min, m.bri_max),
            });
        }
        for z in &d.zones {
            v.zones.push(LightZone {
                name: z.name.clone(),
                leds: z.leds as i32,
            });
        }
        if can_paint(d) {
            for e in FX_EFFECTS {
                v.effects.push(LightFx {
                    id: e.id.into(),
                    label: e.label.into(),
                    speed: e.speed,
                });
            }
        }
        out.push(v);
    }
    for (key, s) in &st.devices {
        if !seen.contains_key(key) {
            out.push(saved_view(key, s));
        }
    }
    sort_devices(&mut out);
    out
}

fn saved_view(key: &str, s: &LightingSettings) -> LightDevice {
    let mut name = s.name.clone();
    if name.is_empty() {
        name = key.split('#').next().unwrap_or(key).to_string();
    }
    let src = if s.source.is_empty() {
        "accent".into()
    } else {
        s.source.clone()
    };
    LightDevice {
        key: key.into(),
        name,
        managed: s.managed,
        mode: s.mode.clone(),
        effect: s.effect.clone(),
        source: src,
        colors: s.colors.clone(),
        zone_colors: s.zone_colors.clone(),
        brightness: s.brightness,
        speed: s.speed,
        direction: s.direction.clone(),
        restore: s.restore.clone(),
        ..Default::default()
    }
}

fn sort_devices(ds: &mut [LightDevice]) {
    ds.sort_by(|a, b| {
        if a.online != b.online {
            b.online.cmp(&a.online)
        } else {
            a.name.cmp(&b.name)
        }
    });
}

fn lighting_enable(on: bool) -> Result<()> {
    let mut st = load_lighting();
    if st.enabled == on {
        if on {
            return print_json(&lighting_scan());
        }
        return print_json(&lighting_state_report());
    }
    if !on {
        release_all(&st);
        stop_server();
    }
    st.enabled = on;
    save_lighting(&st)?;
    if on {
        print_json(&lighting_scan())
    } else {
        print_json(&lighting_state_report())
    }
}

pub fn lighting_set(key: &str, patch: &str) -> Result<()> {
    #[derive(Deserialize)]
    struct Patch {
        managed: Option<bool>,
        mode: Option<String>,
        effect: Option<String>,
        source: Option<String>,
        colors: Option<Vec<String>>,
        #[serde(rename = "zoneColors")]
        zone_colors: Option<HashMap<String, String>>,
        brightness: Option<i32>,
        speed: Option<i32>,
        direction: Option<String>,
    }
    let p: Patch = serde_json::from_str(patch).map_err(|e| err(format!("lighting set: {e}")))?;
    if p.managed == Some(false) {
        return lighting_release(key);
    }
    let mut st = load_lighting();
    let s = st.devices.entry(key.to_string()).or_insert_with(|| LightingSettings {
        brightness: -1,
        speed: -1,
        source: "accent".into(),
        ..Default::default()
    });
    if s.name.is_empty() {
        s.name = key.split('#').next().unwrap_or(key).to_string();
    }
    if let Some(m) = p.managed {
        s.managed = m;
    }
    if let Some(mode) = p.mode {
        s.mode = mode;
        s.effect.clear();
    }
    if let Some(effect) = p.effect {
        if fx_by_id(&effect).is_some() || effect.is_empty() {
            s.effect = effect;
        }
    }
    if let Some(src) = p.source {
        if src == "accent" || src == "fixed" {
            s.source = src;
        }
    }
    if let Some(colors) = p.colors {
        s.colors = normalize_hexes(&colors);
    }
    if let Some(zc) = p.zone_colors {
        s.zone_colors.clear();
        for (z, c) in zc {
            if let Some(h) = normalize_hex(&c) {
                s.zone_colors.insert(z, h);
            }
        }
    }
    if let Some(b) = p.brightness {
        s.brightness = clamp_percent(b);
    }
    if let Some(sp) = p.speed {
        s.speed = clamp_percent(sp);
    }
    if let Some(d) = p.direction {
        s.direction = d;
    }
    save_lighting(&st)?;
    ensure_animator(&st);
    if !st.enabled {
        return print_json(&lighting_state_report());
    }
    let managed = st.devices.get(key).map(|s| s.managed).unwrap_or(false);
    let settings = st.devices.get(key).cloned();
    match access(true, false, providers_for_key(key), |mut o, mut live| {
        if managed {
            if let Some(ref s) = settings {
                apply_one(o.as_deref_mut(), &live, key, s, &accent_color())?;
                live = after_write(o, live);
            }
        }
        Ok(live_report(&st, &live))
    }) {
        Ok(v) => print_json(&v),
        Err(e) => {
            let mut rep = lighting_state_report();
            if let Some(obj) = rep.as_object_mut() {
                obj.insert("error".into(), serde_json::Value::String(e.to_string()));
            }
            print_json(&rep)
        }
    }
}

pub fn lighting_apply(accent: &str) -> Result<()> {
    let st = load_lighting();
    if !st.enabled || !any_managed(&st) || !lighting_available() {
        return Ok(());
    }
    let accent = if accent.is_empty() {
        accent_color()
    } else if let Some(h) = normalize_hex(accent) {
        punch_color(&lift_color(&h))
    } else {
        accent_color()
    };
    let providers = providers_for_state(&st);
    let mut latest = st.clone();
    let err = access(false, true, providers, |o, live| {
        latest = apply_live_settings(o, live, &accent);
        Ok(serde_json::Value::Null)
    });
    ensure_animator(&latest);
    match err {
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn apply_live_settings(
    o: Option<&mut OrgbConn>,
    live: Vec<OrgbDevice>,
    accent: &str,
) -> LightingState {
    let st = remember_first_sight(&live);
    if !st.enabled {
        return st;
    }
    let mut o = o;
    let keys: Vec<String> = st.devices.keys().cloned().collect();
    for key in keys {
        if let Some(s) = st.devices.get(&key) {
            if s.managed {
                let _ = apply_one(o.as_deref_mut(), &live, &key, s, accent);
            }
        }
    }
    st
}

fn lighting_save_to_device(key: &str) -> Result<()> {
    let st = load_lighting();
    let Some(s) = st.devices.get(key) else {
        return print_json(&failed(
            lighting_state_report(),
            Some(format!("{key} is not under Toren control")),
        ));
    };
    if !s.managed {
        return print_json(&failed(
            lighting_state_report(),
            Some(format!("{key} is not under Toren control")),
        ));
    }
    let settings = s.clone();
    match access(true, false, providers_for_key(key), |o, live| {
        let Some(d) = find_live(&live, key) else {
            return Err(err(format!("{key} is not connected")));
        };
        let Some((idx, m)) = resolve_mode(&d, &settings.mode) else {
            return Err(err(format!("{key} cannot store a mode")));
        };
        if !m.can_save() {
            return Err(err(format!(
                "{} does not offer saving {} to the device",
                d.name, m.name
            )));
        }
        let Some(conn) = o else {
            return Err(err("OpenRGB is not running"));
        };
        let tuned = tune_mode(&m, &settings, &accent_color());
        conn.set_mode(d.index, idx, &tuned)?;
        conn.save_mode(d.index, idx, &tuned)?;
        let live = after_write(Some(conn), live);
        Ok(live_report(&st, &live))
    }) {
        Ok(v) => print_json(&v),
        Err(e) => print_json(&failed(lighting_state_report(), Some(e.to_string()))),
    }
}

fn failed(mut rep: serde_json::Value, cause: Option<String>) -> serde_json::Value {
    if let Some(c) = cause {
        if let Some(obj) = rep.as_object_mut() {
            if obj
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .is_empty()
            {
                obj.insert("error".into(), serde_json::Value::String(c));
            }
        }
    }
    rep
}

pub fn lighting_release(key: &str) -> Result<()> {
    let mut st = load_lighting();
    let Some(s) = st.devices.get(key).cloned() else {
        return print_json(&lighting_state_report());
    };
    if !s.managed {
        return print_json(&lighting_state_report());
    }
    if !st.enabled {
        if let Some(entry) = st.devices.get_mut(key) {
            entry.managed = false;
        }
        save_lighting(&st)?;
        return print_json(&lighting_state_report());
    }
    match access(true, false, providers_for_key(key), |mut o, live| {
        restore_device(o.as_deref_mut(), &live, key, &s)?;
        if let Some(entry) = st.devices.get_mut(key) {
            entry.managed = false;
        }
        if let Err(e) = save_lighting(&st) {
            if let Some(entry) = st.devices.get_mut(key) {
                entry.managed = true;
            }
            return Err(e);
        }
        let live = after_write(o, live);
        Ok(live_report(&st, &live))
    }) {
        Ok(v) => print_json(&v),
        Err(e) => print_json(&failed(lighting_state_report(), Some(e.to_string()))),
    }
}

fn release_all(st: &LightingState) {
    let providers = providers_for_state(st);
    let mut reachable = providers & LIGHTING_AURA != 0 && aura_installed() && aura_server_up();
    if !reachable && providers & LIGHTING_OPENRGB != 0 {
        reachable = server_up();
    }
    if !reachable {
        return;
    }
    let _ = access(true, false, providers, |mut o, live| {
        for (key, s) in &st.devices {
            if s.managed {
                let _ = restore_device(o.as_deref_mut(), &live, key, s);
            }
        }
        Ok(serde_json::Value::Null)
    });
}

fn restore_device(
    o: Option<&mut OrgbConn>,
    live: &[OrgbDevice],
    key: &str,
    s: &LightingSettings,
) -> Result<()> {
    let Some(d) = find_live(live, key) else {
        return Err(err(format!("{key} is not connected")));
    };
    if s.restore.is_empty() {
        return Err(err(format!("{} has no previous mode to restore", d.name)));
    }
    let Some((idx, m)) = d.mode(&s.restore) else {
        return Err(err(format!("{} no longer offers {}", d.name, s.restore)));
    };
    if d.provider == AURA_PROVIDER {
        return aura_restore(&d.provider_path, m.value as u32);
    }
    let Some(conn) = o else {
        return Err(err("OpenRGB is not running"));
    };
    conn.set_mode(d.index, idx, &m)
}

fn any_managed(st: &LightingState) -> bool {
    st.devices.values().any(|s| s.managed)
}

fn providers_for_key(key: &str) -> u8 {
    if key.contains(&format!("#{AURA_PROVIDER}:")) {
        LIGHTING_AURA
    } else {
        LIGHTING_ALL
    }
}

fn providers_for_state(st: &LightingState) -> u8 {
    let mut providers = 0u8;
    for (key, s) in &st.devices {
        if s.managed {
            providers |= providers_for_key(key);
        }
    }
    providers
}

fn find_live(live: &[OrgbDevice], key: &str) -> Option<OrgbDevice> {
    live.iter().find(|d| device_key(d) == key).cloned()
}

pub fn apply_one(
    o: Option<&mut OrgbConn>,
    live: &[OrgbDevice],
    key: &str,
    s: &LightingSettings,
    accent: &str,
) -> Result<()> {
    let Some(d) = find_live(live, key) else {
        return Err(err(format!("{key} is not connected")));
    };
    if d.provider == AURA_PROVIDER {
        if !s.effect.is_empty() {
            return Err(err(format!(
                "{} offers its firmware effects, not Toren per-key effects",
                d.name
            )));
        }
        let Some((_, mode)) = resolve_mode(&d, &s.mode) else {
            return Err(err(format!("{} reports no modes", d.name)));
        };
        return aura_write(
            &d.provider_path,
            aura_effect_from_mode(&tune_mode(&mode, s, accent)),
            s.brightness,
        );
    }
    let Some(conn) = o else {
        return Err(err("OpenRGB is not running"));
    };
    if !s.effect.is_empty() {
        let Some((idx, mut m)) = paint_mode(&d) else {
            return Err(err(format!(
                "{} cannot be painted by Toren; pick one of its own effects",
                d.name
            )));
        };
        if m.has(MODE_HAS_BRIGHTNESS) {
            m.bri = m.bri_max;
        }
        conn.set_mode(d.index, idx, &m)?;
        if s.effect != "solid" {
            return Ok(());
        }
        let mut base = 0xFFFFFFu32;
        let cols = color_values(s, accent, 1);
        if !cols.is_empty() {
            base = cols[0];
        }
        let mut bri = 1.0;
        if s.brightness >= 0 {
            bri = s.brightness as f64 / 100.0;
        }
        let n = d.led_count.max(0) as usize;
        return conn.set_leds(d.index, &fx_frame("solid", &vec![0.0; n], 0.0, 0.0, bri, base));
    }
    let Some((idx, m)) = resolve_mode(&d, &s.mode) else {
        return Err(err(format!("{} reports no modes", d.name)));
    };
    let tuned = tune_mode(&m, s, accent);
    conn.set_mode(d.index, idx, &tuned)?;
    if !m.has(MODE_HAS_PER_LED_COLOR) {
        return Ok(());
    }
    paint_leds(conn, &d, s, accent)
}

fn resolve_mode(d: &OrgbDevice, name: &str) -> Option<(usize, OrgbMode)> {
    if d.modes.is_empty() {
        return None;
    }
    if !name.is_empty() {
        if let Some(found) = d.mode(name) {
            return Some(found);
        }
    }
    let idx = d.active_mode.max(0) as usize;
    d.modes.get(idx).cloned().map(|m| (idx, m))
}

pub fn tune_mode(m: &OrgbMode, s: &LightingSettings, accent: &str) -> OrgbMode {
    let mut out = m.clone();
    if m.colors_max > 0 {
        let cols = color_values(s, accent, m.colors_max as usize);
        if cols.len() >= m.colors_min as usize {
            out.colors = cols;
            out.color_mode = 2;
        }
    }
    if m.has(MODE_HAS_BRIGHTNESS) && s.brightness >= 0 {
        out.bri = scale_to(s.brightness, m.bri_min, m.bri_max);
    }
    if m.has(MODE_HAS_SPEED) && s.speed >= 0 {
        out.speed = scale_to(s.speed, m.speed_min, m.speed_max);
    }
    if let Some(v) = direction_value(m, &s.direction) {
        out.direction = v;
    }
    out
}

fn paint_leds(o: &mut OrgbConn, d: &OrgbDevice, s: &LightingSettings, accent: &str) -> Result<()> {
    let base = color_values(s, accent, 1);
    if base.is_empty() {
        return Ok(());
    }
    if d.zones.len() > 1 && !s.zone_colors.is_empty() {
        for (i, z) in d.zones.iter().enumerate() {
            let mut c = base[0];
            if let Some(hex) = s.zone_colors.get(&z.name) {
                if let Some(v) = color_value(hex) {
                    c = v;
                }
            }
            o.set_zone_leds(d.index, i, &repeat(c, z.leds as usize))?;
        }
        return Ok(());
    }
    if d.led_count == 0 {
        return Ok(());
    }
    o.set_leds(d.index, &repeat(base[0], d.led_count as usize))
}

fn repeat(c: u32, n: usize) -> Vec<u32> {
    vec![c; n]
}

pub fn color_values(s: &LightingSettings, accent: &str, want: usize) -> Vec<u32> {
    let hexes = if s.source == "fixed" && !s.colors.is_empty() {
        s.colors.clone()
    } else if s.source == "fixed" {
        vec![LIGHTING_FALLBACK.to_string()]
    } else {
        let mut h = vec![accent.to_string()];
        h.extend(s.colors.clone());
        h
    };
    let mut out = Vec::new();
    for h in hexes {
        if out.len() == want {
            break;
        }
        if let Some(v) = color_value(&h) {
            out.push(v);
        }
    }
    while out.len() < want && !out.is_empty() {
        out.push(*out.last().unwrap());
    }
    out
}

pub fn color_value(hex: &str) -> Option<u32> {
    let h = normalize_hex(hex)?;
    let n = u32::from_str_radix(&h[1..], 16).ok()?;
    let r = (n >> 16) & 0xFF;
    let g = (n >> 8) & 0xFF;
    let b = n & 0xFF;
    Some(r | g << 8 | b << 16)
}

fn direction_value(m: &OrgbMode, name: &str) -> Option<u32> {
    for d in ORGB_DIRECTIONS {
        if d.name == name && m.has(d.flag) {
            return Some(d.val);
        }
    }
    None
}

pub fn scale_to(pct: i32, min: u32, max: u32) -> u32 {
    let pct = clamp_percent(pct);
    let lo = min as f64;
    let hi = max as f64;
    (lo + (hi - lo) * pct as f64 / 100.0 + 0.5) as u32
}

pub fn as_percent(raw: u32, min: u32, max: u32) -> i32 {
    if min == max {
        return 100;
    }
    let p = (raw as f64 - min as f64) / (max as f64 - min as f64) * 100.0;
    clamp_percent((p + 0.5) as i32)
}

pub fn clamp_percent(v: i32) -> i32 {
    v.clamp(0, 100)
}

fn normalize_hexes(input: &[String]) -> Vec<String> {
    input.iter().filter_map(|h| normalize_hex(h)).collect()
}

pub fn normalize_hex(s: &str) -> Option<String> {
    let re = Regex::new(r"^#?([0-9a-fA-F]{6})$").ok()?;
    let caps = re.captures(s.trim())?;
    Some(format!("#{}", caps[1].to_uppercase()))
}

pub fn palette_path() -> PathBuf {
    toren_cache_dir().join("colors.json")
}

pub fn accent_color() -> String {
    let Ok(b) = fs::read(palette_path()) else {
        return LIGHTING_FALLBACK.into();
    };
    let Ok(pal) = serde_json::from_slice::<HashMap<String, String>>(&b) else {
        return LIGHTING_FALLBACK.into();
    };
    let Some(hex) = pal.get("color4").and_then(|h| normalize_hex(h)) else {
        return LIGHTING_FALLBACK.into();
    };
    punch_color(&lift_color(&hex))
}

pub fn lift_color(hex: &str) -> String {
    let Some(h) = normalize_hex(hex) else {
        return LIGHTING_FALLBACK.into();
    };
    let Ok(n) = u32::from_str_radix(&h[1..], 16) else {
        return LIGHTING_FALLBACK.into();
    };
    let mut r = ((n >> 16) & 0xFF) as i32;
    let mut g = ((n >> 8) & 0xFF) as i32;
    let mut b = (n & 0xFF) as i32;
    let max = r.max(g).max(b);
    if max == 0 {
        return LIGHTING_FALLBACK.into();
    }
    if max < LIGHTING_MIN_CHANNEL {
        r = r * LIGHTING_MIN_CHANNEL / max;
        g = g * LIGHTING_MIN_CHANNEL / max;
        b = b * LIGHTING_MIN_CHANNEL / max;
    }
    format!(
        "#{:02X}{:02X}{:02X}",
        r.min(255),
        g.min(255),
        b.min(255)
    )
}

pub fn punch_color(hex: &str) -> String {
    let Some(h) = normalize_hex(hex) else {
        return LIGHTING_FALLBACK.into();
    };
    let Ok(n) = u32::from_str_radix(&h[1..], 16) else {
        return LIGHTING_FALLBACK.into();
    };
    let mut r = ((n >> 16) & 0xFF) as i32;
    let mut g = ((n >> 8) & 0xFF) as i32;
    let mut b = (n & 0xFF) as i32;
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    if hi > LIGHTING_WASH_MAX && hi - lo < LIGHTING_WASH_SPREAD {
        r = (hi - (hi - r) * LIGHTING_WASH_GAIN).clamp(0, 255);
        g = (hi - (hi - g) * LIGHTING_WASH_GAIN).clamp(0, 255);
        b = (hi - (hi - b) * LIGHTING_WASH_GAIN).clamp(0, 255);
    }
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn server_up() -> bool {
    let Ok(addr) = ORGB_ADDR.to_socket_addrs().map(|mut i| i.next()) else {
        return false;
    };
    let Some(addr) = addr else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

type DialFn = Box<dyn Fn(Duration) -> Result<OrgbConn> + Send>;
static OPENRGB_DIAL: Mutex<Option<DialFn>> = Mutex::new(None);

pub fn set_openrgb_dial(f: Option<DialFn>) {
    *OPENRGB_DIAL.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn dial_now(timeout: Duration) -> Result<OrgbConn> {
    let hook = OPENRGB_DIAL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = hook.as_ref() {
        return f(timeout);
    }
    drop(hook);
    orgb_dial(timeout)
}

fn connect_server() -> Result<(OrgbConn, bool)> {
    if let Ok(o) = dial_now(Duration::from_secs(2)) {
        return Ok((o, false));
    }
    start_server()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(o) = dial_now(Duration::from_secs(2)) {
            return Ok((o, true));
        }
        if Instant::now() > deadline {
            return Err(err(format!("OpenRGB did not answer on {ORGB_ADDR}")));
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

fn start_server() -> Result<()> {
    if look_path("systemd-run").is_none() {
        let mut cmd = Command::new("openrgb");
        cmd.args(["--server", "--server-host", "127.0.0.1"]);
        cmd.env("QT_QPA_PLATFORM", "offscreen");
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        cmd.spawn()?;
        return Ok(());
    }
    let out = Command::new("systemd-run")
        .args([
            "--user",
            "--collect",
            &format!("--unit={LIGHTING_UNIT}"),
            "--description=OpenRGB SDK server for Toren lighting",
            "--setenv=QT_QPA_PLATFORM=offscreen",
            "openrgb",
            "--server",
            "--server-host",
            "127.0.0.1",
        ])
        .output()?;
    if !out.status.success() {
        return Err(err(format!(
            "could not start OpenRGB: {}",
            String::from_utf8_lossy(&out.stdout).trim().to_string()
                + String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

fn stop_server() {
    let _ = Command::new("systemctl")
        .args(["--user", "stop", &format!("{LIGHTING_UNIT}.service")])
        .status();
}

fn access<F>(wait: bool, may_start: bool, providers: u8, mut f: F) -> Result<serde_json::Value>
where
    F: FnMut(Option<&mut OrgbConn>, Vec<OrgbDevice>) -> Result<serde_json::Value>,
{
    let unlock = match lighting_lock(wait) {
        Ok(u) => u,
        Err(e) => {
            if !wait {
                return Ok(serde_json::Value::Null);
            }
            return Err(e);
        }
    };
    let mut conn: Option<OrgbConn> = None;
    let mut openrgb = Vec::new();
    let mut openrgb_err: Option<crate::error::HubdError> = None;
    if providers & LIGHTING_OPENRGB != 0 && openrgb_installed() {
        let mut started = false;
        if may_start {
            match connect_server() {
                Ok((o, s)) => {
                    conn = Some(o);
                    started = s;
                }
                Err(e) => openrgb_err = Some(e),
            }
        } else {
            match dial_now(Duration::from_secs(2)) {
                Ok(o) => conn = Some(o),
                Err(_) => {
                    openrgb_err = Some(err(
                        "OpenRGB is not running. Press Rescan devices to start it",
                    ))
                }
            }
        }
        if openrgb_err.is_none() {
            if let Some(o) = conn.as_mut() {
                match o.devices() {
                    Ok(d) => openrgb = d,
                    Err(e) => openrgb_err = Some(e),
                }
                if openrgb_err.is_none() && started && openrgb.is_empty() {
                    let deadline = Instant::now() + Duration::from_secs(25);
                    while openrgb.is_empty() && !o.list_changed && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(500));
                        match o.devices() {
                            Ok(d) => openrgb = d,
                            Err(e) => {
                                openrgb_err = Some(e);
                                break;
                            }
                        }
                    }
                    if openrgb_err.is_none() && openrgb.is_empty() && o.list_changed {
                        match o.devices() {
                            Ok(d) => openrgb = d,
                            Err(e) => openrgb_err = Some(e),
                        }
                    }
                }
            }
        }
    }
    let mut aura = Vec::new();
    let mut aura_err = None;
    if providers & LIGHTING_AURA != 0 {
        match read_aura_devices() {
            Ok(d) => aura = d,
            Err(e) => aura_err = Some(e),
        }
    }
    let live = combine_lighting_devices(openrgb, aura);
    let result = if live.is_empty() {
        if let Some(e) = openrgb_err {
            Err(e)
        } else if let Some(e) = aura_err {
            Err(e)
        } else {
            f(conn.as_mut(), live)
        }
    } else {
        f(conn.as_mut(), live)
    };
    drop(unlock);
    result
}

struct LightingLock {
    file: fs::File,
}

impl Drop for LightingLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn lighting_lock(wait: bool) -> Result<LightingLock> {
    let dir = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(dir.join("toren-lighting.lock"))?;
    let mut how = libc::LOCK_EX;
    if !wait {
        how |= libc::LOCK_NB;
    }
    let rc = unsafe { libc::flock(file.as_raw_fd(), how) };
    if rc != 0 {
        return Err(err("another lighting change is in flight"));
    }
    Ok(LightingLock { file })
}

#[allow(dead_code)]
fn _read_marker(r: &mut dyn Read) {
    let _ = r;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aura::{
        aura_device_view, aura_mode_view, set_aura_read, set_aura_restore, set_aura_write,
        AuraColour, AuraEffect, AuraState, AURA_BREATHE, AURA_COMET, AURA_FLASH, AURA_HIGHLIGHT,
        AURA_LASER, AURA_PULSE, AURA_RAIN, AURA_RAINBOW_CYCLE, AURA_RAINBOW_WAVE, AURA_RIPPLE,
        AURA_STARS, AURA_STATIC,
    };
    use crate::openrgb::{
        mode_payload, orgb_string, parse_device, u16_bytes, u32_bytes, OrgbMode, Reader,
        MODE_HAS_BRIGHTNESS, MODE_HAS_DIR_LR, MODE_HAS_DIR_UD, MODE_HAS_MODE_COLOR,
        MODE_HAS_PER_LED_COLOR, MODE_HAS_SPEED, MODE_MANUAL_SAVE,
    };
    use crate::testutil::{capture_stdout, TestEnv};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn fixture_device() -> OrgbDevice {
        let mut b = Vec::new();
        let add = |dst: &mut Vec<u8>, parts: Vec<Vec<u8>>| {
            for p in parts {
                dst.extend(p);
            }
        };
        add(&mut b, vec![u32_bytes(5)]);
        add(
            &mut b,
            vec![
                orgb_string("Test Board"),
                orgb_string("Vendor"),
                orgb_string("A test board"),
                orgb_string("1.0"),
                orgb_string("SN123"),
                orgb_string("HID: /dev/hidraw9"),
            ],
        );
        add(&mut b, vec![u16_bytes(3), u32_bytes(0)]);
        let modes = [
            OrgbMode {
                name: "Direct".into(),
                value: 255,
                flags: MODE_HAS_PER_LED_COLOR | MODE_HAS_BRIGHTNESS,
                bri_max: 3,
                bri: 3,
                color_mode: 1,
                ..Default::default()
            },
            OrgbMode {
                name: "Static".into(),
                value: 0,
                flags: MODE_HAS_MODE_COLOR | MODE_HAS_BRIGHTNESS | MODE_MANUAL_SAVE,
                bri_max: 3,
                bri: 2,
                colors_min: 1,
                colors_max: 1,
                color_mode: 2,
                colors: vec![0],
                ..Default::default()
            },
            OrgbMode {
                name: "Wave".into(),
                value: 3,
                flags: MODE_HAS_SPEED | MODE_HAS_DIR_LR | MODE_HAS_DIR_UD,
                speed_min: 245,
                speed_max: 225,
                speed: 235,
                ..Default::default()
            },
        ];
        for m in &modes {
            add(
                &mut b,
                vec![
                    orgb_string(&m.name),
                    u32_bytes(m.value as u32),
                    u32_bytes(m.flags),
                    u32_bytes(m.speed_min),
                    u32_bytes(m.speed_max),
                    u32_bytes(m.bri_min),
                    u32_bytes(m.bri_max),
                    u32_bytes(m.colors_min),
                    u32_bytes(m.colors_max),
                    u32_bytes(m.speed),
                    u32_bytes(m.bri),
                    u32_bytes(m.direction),
                    u32_bytes(m.color_mode),
                    u16_bytes(m.colors.len() as u16),
                ],
            );
            for c in &m.colors {
                b.extend(u32_bytes(*c));
            }
        }
        add(&mut b, vec![u16_bytes(2)]);
        add(
            &mut b,
            vec![
                orgb_string("Keys"),
                u32_bytes(2),
                u32_bytes(4),
                u32_bytes(4),
                u32_bytes(4),
                u16_bytes(0),
                u16_bytes(0),
                u32_bytes(0),
            ],
        );
        add(
            &mut b,
            vec![
                orgb_string("Logo"),
                u32_bytes(0),
                u32_bytes(1),
                u32_bytes(1),
                u32_bytes(1),
                u16_bytes(0),
                u16_bytes(0),
                u32_bytes(0),
            ],
        );
        add(&mut b, vec![u16_bytes(5)]);
        for n in ["A", "B", "C", "D", "Logo"] {
            add(&mut b, vec![orgb_string(n), u32_bytes(0)]);
        }
        add(&mut b, vec![u16_bytes(0), u16_bytes(0), u32_bytes(1)]);
        let mut full = u32_bytes((b.len() + 4) as u32);
        full.extend(b);
        parse_device(&full).expect("parseDevice")
    }

    #[test]
    fn parse_device_reads_capabilities() {
        let d = fixture_device();
        assert_eq!(d.name, "Test Board");
        assert_eq!(d.vendor, "Vendor");
        assert_eq!(d.serial, "SN123");
        assert_eq!(d.type_, "Keyboard");
        assert_eq!(d.modes.len(), 3);
        assert_eq!(d.zones.len(), 2);
        assert_eq!(d.led_count, 5);
        assert_eq!(d.zones[1].start, 4);
        assert_eq!(d.zones[1].leds, 1);
        let (_, direct) = d.mode("Direct").unwrap();
        assert!(direct.has(MODE_HAS_PER_LED_COLOR));
        assert!(!direct.can_save());
        let (_, stat) = d.mode("Static").unwrap();
        assert!(stat.can_save());
        assert_eq!(stat.colors_max, 1);
        let (_, wave) = d.mode("Wave").unwrap();
        let dirs = wave.directions();
        assert_eq!(dirs, vec!["Left", "Right", "Up", "Down"]);
        assert!(stat.directions().is_empty());
    }

    #[test]
    fn parse_device_rejects_truncated() {
        assert!(parse_device(&u32_bytes(4)).is_err());
        let mut full = u32_bytes(64);
        full.extend(vec![0u8; 8]);
        assert!(parse_device(&full).is_err());
    }

    #[test]
    fn mode_payload_round_trips() {
        let d = fixture_device();
        let (idx, mut m) = d.mode("Static").unwrap();
        m.colors = vec![0x0056F2];
        m.bri = 1;
        let p = mode_payload(idx, &m);
        let mut r = Reader {
            b: &p,
            i: 0,
            err: None,
        };
        assert_eq!(r.u32() as usize, p.len());
        assert_eq!(r.u32() as usize, idx);
        assert_eq!(r.str(), "Static");
        assert_eq!(r.i32(), m.value);
        for want in [
            m.flags,
            m.speed_min,
            m.speed_max,
            m.bri_min,
            m.bri_max,
            m.colors_min,
            m.colors_max,
            m.speed,
            m.bri,
            m.direction,
            m.color_mode,
        ] {
            assert_eq!(r.u32(), want);
        }
        assert_eq!(r.u16(), 1);
        assert_eq!(r.u32(), 0x0056F2);
        assert!(r.err.is_none());
        assert_eq!(r.i, p.len());
    }

    #[test]
    fn color_value_packs_red_low() {
        assert_eq!(color_value("#F25623"), Some(0x2356F2));
        assert!(color_value("nope").is_none());
    }

    #[test]
    fn tune_mode_only_touches_what_the_mode_offers() {
        let d = fixture_device();
        let s = LightingSettings {
            source: "fixed".into(),
            colors: vec!["#F25623".into()],
            brightness: 100,
            speed: 0,
            ..Default::default()
        };
        let (_, stat) = d.mode("Static").unwrap();
        let got = tune_mode(&stat, &s, "#000000");
        assert_eq!(got.colors, vec![0x2356F2]);
        assert_eq!(got.bri, stat.bri_max);
        assert_eq!(got.speed, stat.speed);
        let (_, wave) = d.mode("Wave").unwrap();
        let got = tune_mode(&wave, &s, "#000000");
        assert!(got.colors.is_empty());
        assert_eq!(got.speed, wave.speed_min);
        assert_eq!(got.bri, wave.bri);
        let unset = LightingSettings {
            source: "fixed".into(),
            colors: vec!["#F25623".into()],
            brightness: -1,
            speed: -1,
            ..Default::default()
        };
        assert_eq!(tune_mode(&stat, &unset, "#000000").bri, stat.bri);
    }

    #[test]
    fn tune_mode_direction_must_be_offered() {
        let d = fixture_device();
        let (_, wave) = d.mode("Wave").unwrap();
        let (_, stat) = d.mode("Static").unwrap();
        let s = LightingSettings {
            direction: "Down".into(),
            brightness: -1,
            speed: -1,
            ..Default::default()
        };
        assert_eq!(tune_mode(&wave, &s, "").direction, 3);
        let s = LightingSettings {
            direction: "Horizontal".into(),
            brightness: -1,
            speed: -1,
            ..Default::default()
        };
        assert_eq!(tune_mode(&wave, &s, "").direction, wave.direction);
        let s = LightingSettings {
            direction: "Left".into(),
            brightness: -1,
            speed: -1,
            ..Default::default()
        };
        assert_eq!(tune_mode(&stat, &s, "").direction, stat.direction);
    }

    #[test]
    fn accent_source_follows_the_palette() {
        let mut s = LightingSettings {
            source: "accent".into(),
            brightness: -1,
            speed: -1,
            ..Default::default()
        };
        assert_eq!(color_values(&s, "#112233", 1), vec![0x332211]);
        s.source = "fixed".into();
        s.colors = vec!["#F25623".into()];
        assert_eq!(color_values(&s, "#112233", 1)[0], 0x2356F2);
        let padded = color_values(&s, "#112233", 2);
        assert_eq!(padded.len(), 2);
        assert_eq!(padded[1], padded[0]);
    }

    #[test]
    fn scale_to_handles_inverted_ranges() {
        assert_eq!(scale_to(100, 0, 3), 3);
        assert_eq!(scale_to(50, 0, 100), 50);
        assert_eq!(scale_to(100, 245, 225), 225);
        assert_eq!(as_percent(225, 245, 225), 100);
        assert_eq!(as_percent(2, 0, 3), 67);
    }

    #[test]
    fn lift_color_keeps_dark_palettes_visible() {
        assert_eq!(lift_color("#0A0806"), "#604C39");
        assert_eq!(lift_color("#DEC2A2"), "#DEC2A2");
        assert_eq!(lift_color("#000000"), LIGHTING_FALLBACK);
        assert_eq!(lift_color("garbage"), LIGHTING_FALLBACK);
    }

    #[test]
    fn punch_color_restores_washed_out_accents() {
        assert_eq!(punch_color("#E6D2C8"), "#E6BEAA");
        assert_eq!(punch_color("#F25623"), "#F25623");
        assert_eq!(punch_color("#C8C8C8"), "#C8C8C8");
        assert_eq!(punch_color("#303030"), "#303030");
        assert_eq!(punch_color("garbage"), LIGHTING_FALLBACK);
    }

    #[test]
    fn device_key_ignores_the_port() {
        let a = OrgbDevice {
            name: "Board".into(),
            serial: "SN1".into(),
            location: "HID: /dev/hidraw0".into(),
            ..Default::default()
        };
        let b = OrgbDevice {
            name: "Board".into(),
            serial: "SN1".into(),
            location: "HID: /dev/hidraw3".into(),
            ..Default::default()
        };
        assert_eq!(device_key(&a), device_key(&b));
        assert_ne!(
            device_key(&OrgbDevice {
                name: "Board".into(),
                ..Default::default()
            }),
            device_key(&a)
        );
    }

    #[test]
    fn state_defaults_to_off_and_survives_garbage() {
        let env = TestEnv::new();
        let st = load_lighting();
        assert!(!st.enabled);
        assert!(st.devices.is_empty());
        let mut want = LightingState {
            enabled: true,
            devices: HashMap::new(),
        };
        want.devices.insert(
            "Board#SN1".into(),
            LightingSettings {
                name: "Board".into(),
                managed: true,
                mode: "Static".into(),
                source: "fixed".into(),
                colors: vec!["#F25623".into()],
                brightness: 80,
                speed: -1,
                restore: "Direct".into(),
                ..Default::default()
            },
        );
        save_lighting(&want).unwrap();
        let got = load_lighting();
        assert!(got.enabled);
        assert_eq!(got.devices["Board#SN1"].mode, "Static");
        assert_eq!(got.devices["Board#SN1"].restore, "Direct");
        fs::create_dir_all(env.config.join("toren")).unwrap();
        fs::write(env.config.join("toren").join("lighting.json"), b"{{{").unwrap();
        let st = load_lighting();
        assert!(!st.enabled);
        assert!(st.devices.is_empty());
    }

    #[test]
    fn set_merges_without_clobbering() {
        let mut env = TestEnv::new();
        let path = env.root.to_string_lossy().into_owned();
        env.set("PATH", &path);
        let mut st = LightingState::default();
        st.devices.insert(
            "Board#SN1".into(),
            LightingSettings {
                name: "Board".into(),
                mode: "Static".into(),
                source: "accent".into(),
                brightness: -1,
                speed: -1,
                restore: "Direct".into(),
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        let out = capture_stdout(|| {
            lighting_set(
                "Board#SN1",
                r#"{"colors":["f25623"],"source":"fixed","brightness":40}"#,
            )
            .unwrap();
        });
        let _: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        let got = load_lighting().devices["Board#SN1"].clone();
        assert_eq!(got.source, "fixed");
        assert_eq!(got.colors, vec!["#F25623"]);
        assert_eq!(got.brightness, 40);
        assert_eq!(got.speed, -1);
        assert_eq!(got.mode, "Static");
        assert_eq!(got.restore, "Direct");
        assert_eq!(got.name, "Board");
        assert!(!got.managed);
    }

    #[test]
    fn release_keeps_settings_and_drops_control() {
        let mut env = TestEnv::new();
        let path = env.root.to_string_lossy().into_owned();
        env.set("PATH", &path);
        let mut st = LightingState::default();
        st.devices.insert(
            "Board#SN1".into(),
            LightingSettings {
                name: "Board".into(),
                managed: true,
                mode: "Static".into(),
                source: "fixed".into(),
                colors: vec!["#F25623".into()],
                brightness: 80,
                speed: -1,
                restore: "Direct".into(),
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        capture_stdout(|| {
            lighting_set("Board#SN1", r#"{"managed":false}"#).unwrap();
        });
        let got = load_lighting().devices["Board#SN1"].clone();
        assert!(!got.managed);
        assert_eq!(got.mode, "Static");
        assert_eq!(got.brightness, 80);
        assert_eq!(got.colors.len(), 1);
    }

    fn write_stub(dir: &std::path::Path, name: &str) {
        let p = dir.join(name);
        fs::write(&p, b"#!/bin/sh\n").unwrap();
        let mut perm = fs::metadata(&p).unwrap().permissions();
        perm.set_mode(0o755);
        fs::set_permissions(&p, perm).unwrap();
    }

    #[test]
    fn aura_release_failure_keeps_device_managed() {
        let mut env = TestEnv::new();
        let bin = env.root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        write_stub(&bin, "asusd");
        write_stub(&bin, "openrgb");
        env.set("PATH", bin.to_str().unwrap());
        let state = AuraState {
            path: "/xyz/ljones/aura/keyboard".into(),
            name: "Keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC],
            brightness: 3,
            ..Default::default()
        };
        let device = aura_device_view(state.clone());
        let key = device_key(&device);
        let mut st = LightingState {
            enabled: true,
            devices: HashMap::new(),
        };
        st.devices.insert(
            key.clone(),
            LightingSettings {
                name: device.name.clone(),
                managed: true,
                mode: "Static".into(),
                source: "accent".into(),
                brightness: 90,
                speed: -1,
                restore: "Static".into(),
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        let state2 = state.clone();
        set_aura_read(Some(Box::new(move || Ok(vec![state2.clone()]))));
        set_aura_restore(Some(Box::new(|_, _| Err(err("restore failed")))));
        let out = capture_stdout(|| {
            lighting_release(&key).unwrap();
        });
        set_aura_read(None);
        set_aura_restore(None);
        let rep: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(rep["error"], "restore failed");
        assert!(load_lighting().devices[&key].managed);
    }

    #[test]
    fn apply_is_a_noop_until_the_user_opts_in() {
        let _env = TestEnv::new();
        let mut st = LightingState::default();
        st.devices.insert(
            "Board#SN1".into(),
            LightingSettings {
                name: "Board".into(),
                managed: true,
                mode: "Static".into(),
                brightness: -1,
                speed: -1,
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        lighting_apply("").unwrap();
        st.enabled = true;
        st.devices.get_mut("Board#SN1").unwrap().managed = false;
        save_lighting(&st).unwrap();
        lighting_apply("").unwrap();
    }

    #[test]
    fn state_report_does_not_touch_hardware() {
        let mut env = TestEnv::new();
        let path = env.root.to_string_lossy().into_owned();
        env.set("PATH", &path);
        fs::create_dir_all(env.config.join("toren")).unwrap();
        fs::create_dir_all(env.cache.join("toren")).unwrap();
        fs::write(
            env.cache.join("toren").join("colors.json"),
            br##"{"background":"#101010","color4":"#dec2a2"}"##,
        )
        .unwrap();
        let mut st = LightingState::default();
        st.devices.insert(
            "Board#SN1".into(),
            LightingSettings {
                name: "Board".into(),
                mode: "Static".into(),
                brightness: -1,
                speed: -1,
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        let rep = lighting_state_report();
        assert_eq!(rep["available"], false);
        assert_eq!(rep["enabled"], false);
        assert_eq!(rep["accent"], "#DEA666");
        let devices = rep["devices"].as_array().unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0]["key"], "Board#SN1");
        assert_eq!(devices[0]["online"], false);
        assert!(devices[0].get("modes").is_none() || devices[0]["modes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn aura_only_apply_skips_openrgb() {
        let mut env = TestEnv::new();
        let bin = env.root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        write_stub(&bin, "asusd");
        write_stub(&bin, "openrgb");
        env.set("PATH", bin.to_str().unwrap());
        let state = AuraState {
            path: "/xyz/ljones/aura/keyboard".into(),
            name: "Keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC],
            brightness: 3,
            ..Default::default()
        };
        let device = aura_device_view(state.clone());
        let mut st = LightingState {
            enabled: true,
            devices: HashMap::new(),
        };
        st.devices.insert(
            device_key(&device),
            LightingSettings {
                name: device.name.clone(),
                managed: true,
                mode: "Static".into(),
                source: "accent".into(),
                brightness: 90,
                speed: -1,
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        set_openrgb_dial(Some(Box::new(|_| {
            panic!("Aura-only apply dialed OpenRGB");
        })));
        let state2 = state.clone();
        set_aura_read(Some(Box::new(move || Ok(vec![state2.clone()]))));
        let wrote = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let wrote2 = wrote.clone();
        set_aura_write(Some(Box::new(move |_, _, _| {
            wrote2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })));
        lighting_apply("#112233").unwrap();
        set_openrgb_dial(None);
        set_aura_read(None);
        set_aura_write(None);
        assert!(wrote.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn aura_device_joins_openrgb_controllers() {
        let motherboard = OrgbDevice {
            name: "G533ZM".into(),
            type_: "Motherboard".into(),
            serial: "mb".into(),
            ..Default::default()
        };
        let aura = aura_device_view(AuraState {
            name: "ROG Zephyrus G14 keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC, AURA_BREATHE, AURA_RAINBOW_WAVE],
            brightness: 3,
            ..Default::default()
        });
        let got = combine_lighting_devices(vec![motherboard], vec![aura]);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "G533ZM");
        assert_eq!(got[1].type_, "Keyboard");
        assert_eq!(got[1].provider, AURA_PROVIDER);
    }

    #[test]
    fn aura_keyboard_identity_ignores_dbus_child_path() {
        let first = aura_device_view(AuraState {
            path: "/xyz/ljones/aura/19b6_2_3".into(),
            name: "ROG Zephyrus G14 keyboard".into(),
            device_type: 0,
            modes: vec![AURA_STATIC],
            ..Default::default()
        });
        let moved = aura_device_view(AuraState {
            path: "/xyz/ljones/aura/19b6_4_7".into(),
            name: first.name.clone(),
            device_type: 0,
            modes: vec![AURA_STATIC],
            ..Default::default()
        });
        assert_eq!(device_key(&first), device_key(&moved));
    }

    #[test]
    fn aura_replaces_openrgb_asus_laptop_alias() {
        let alias = OrgbDevice {
            name: "G533ZM".into(),
            type_: "Laptop".into(),
            vendor: "Asus".into(),
            description: "ASUSTek Computer Inc. N-KEY Device".into(),
            ..Default::default()
        };
        let aura = aura_device_view(AuraState {
            name: "ROG Zephyrus G14 keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC],
            ..Default::default()
        });
        let got = combine_lighting_devices(vec![alias], vec![aura]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].provider, AURA_PROVIDER);
    }

    #[test]
    fn aura_carries_openrgb_alias_settings_forward() {
        let _env = TestEnv::new();
        let alias = OrgbDevice {
            name: "G533ZM".into(),
            type_: "Laptop".into(),
            vendor: "Asus".into(),
            description: "ASUSTek Computer Inc. N-KEY Device".into(),
            ..Default::default()
        };
        let aura = aura_device_view(AuraState {
            name: "ROG Zephyrus G14 keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC, AURA_BREATHE],
            ..Default::default()
        });
        let old_key = device_key(&alias);
        let mut st = LightingState {
            enabled: true,
            devices: HashMap::new(),
        };
        st.devices.insert(
            old_key.clone(),
            LightingSettings {
                name: alias.name.clone(),
                managed: true,
                mode: "Breathing".into(),
                source: "accent".into(),
                brightness: 90,
                speed: 60,
                restore: "Static".into(),
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        let live = combine_lighting_devices(vec![alias], vec![aura.clone()]);
        let got = remember_first_sight(&live);
        let settings = got.devices.get(&device_key(&aura)).unwrap();
        assert!(settings.managed);
        assert_eq!(settings.source, "accent");
        assert_eq!(settings.brightness, 90);
        assert_eq!(settings.name, aura.name);
        assert_eq!(settings.mode, "Breathe");
        assert!(!got.devices.contains_key(&old_key));
    }

    #[test]
    fn palette_apply_migrates_openrgb_alias_before_writing() {
        let _env = TestEnv::new();
        let alias = OrgbDevice {
            name: "G533ZM".into(),
            type_: "Laptop".into(),
            vendor: "Asus".into(),
            description: "ASUSTek Computer Inc. N-KEY Device".into(),
            ..Default::default()
        };
        let aura = aura_device_view(AuraState {
            path: "/xyz/ljones/aura/19b6_2_3".into(),
            name: "ROG Zephyrus G14 keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC],
            brightness: 3,
            ..Default::default()
        });
        let old_key = device_key(&alias);
        let mut st = LightingState {
            enabled: true,
            devices: HashMap::new(),
        };
        st.devices.insert(
            old_key.clone(),
            LightingSettings {
                name: alias.name.clone(),
                managed: true,
                mode: "Direct".into(),
                effect: "solid".into(),
                source: "accent".into(),
                brightness: 90,
                speed: -1,
                restore: "Direct".into(),
                ..Default::default()
            },
        );
        save_lighting(&st).unwrap();
        let got_path = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let gp = got_path.clone();
        set_aura_write(Some(Box::new(move |path, _, _| {
            *gp.lock().unwrap() = path.to_string();
            Ok(())
        })));
        let got = apply_live_settings(
            None,
            combine_lighting_devices(vec![alias], vec![aura.clone()]),
            "#112233",
        );
        set_aura_write(None);
        assert_eq!(*got_path.lock().unwrap(), aura.provider_path);
        let settings = got.devices.get(&device_key(&aura)).unwrap();
        assert!(settings.effect.is_empty());
        assert_eq!(settings.mode, "Static");
        assert_eq!(settings.restore, "Static");
        assert!(!got.devices.contains_key(&old_key));
    }

    #[test]
    fn aura_painted_effects_choose_firmware_modes() {
        let device = aura_device_view(AuraState {
            modes: vec![
                AURA_STATIC,
                AURA_BREATHE,
                AURA_RAINBOW_CYCLE,
                AURA_RAINBOW_WAVE,
                AURA_PULSE,
                AURA_COMET,
                AURA_LASER,
            ],
            ..Default::default()
        });
        for (effect, want) in [
            ("solid", "Static"),
            ("breathe", "Breathe"),
            ("pulse", "Pulse"),
            ("spectrum", "RainbowCycle"),
            ("wave", "RainbowWave"),
            ("comet", "Comet"),
            ("scanner", "Laser"),
            ("unknown", "Static"),
        ] {
            assert_eq!(aura_mode_for_effect(effect, &device), want);
        }
    }

    #[test]
    fn openrgb_firmware_modes_map_to_aura() {
        let device = aura_device_view(AuraState {
            modes: vec![
                AURA_STATIC,
                AURA_BREATHE,
                AURA_RAINBOW_CYCLE,
                AURA_RAINBOW_WAVE,
                AURA_STARS,
                AURA_RAIN,
                AURA_HIGHLIGHT,
                AURA_LASER,
                AURA_RIPPLE,
                AURA_PULSE,
                AURA_COMET,
                AURA_FLASH,
            ],
            ..Default::default()
        });
        for (legacy, want) in [
            ("Direct", "Static"),
            ("Static", "Static"),
            ("Breathing", "Breathe"),
            ("Flashing", "Pulse"),
            ("Spectrum Cycle", "RainbowCycle"),
            ("Rainbow Wave", "RainbowWave"),
            ("Starry Night", "Stars"),
            ("Rain", "Rain"),
            ("Reactive - Fade", "Highlight"),
            ("Reactive - Laser", "Laser"),
            ("Reactive - Ripple", "Ripple"),
            ("Comet", "Comet"),
            ("Flash N Dash", "Flash"),
            ("Keystone", "Static"),
            ("Off", "Static"),
        ] {
            assert_eq!(aura_mode_for_legacy_mode(legacy, &device), want);
        }
    }

    #[test]
    fn aura_accent_mode_uses_wallpaper_colour() {
        let d = aura_device_view(AuraState {
            name: "ROG Zephyrus G14 keyboard".into(),
            mode: AURA_STATIC,
            modes: vec![AURA_STATIC],
            brightness: 3,
            ..Default::default()
        });
        let key = device_key(&d);
        let settings = LightingSettings {
            managed: true,
            mode: "Static".into(),
            source: "accent".into(),
            brightness: 67,
            speed: -1,
            ..Default::default()
        };
        let got = std::sync::Arc::new(std::sync::Mutex::new((
            String::new(),
            AuraEffect::default(),
            -1,
        )));
        let g = got.clone();
        set_aura_write(Some(Box::new(move |path, effect, brightness| {
            *g.lock().unwrap() = (path.to_string(), effect, brightness);
            Ok(())
        })));
        apply_one(None, &[d.clone()], &key, &settings, "#F25623").unwrap();
        set_aura_write(None);
        let (path, effect, bri) = got.lock().unwrap().clone();
        assert_eq!(path, d.provider_path);
        assert_eq!(effect.mode, AURA_STATIC);
        assert_eq!(
            effect.colour1,
            AuraColour {
                r: 0xF2,
                g: 0x56,
                b: 0x23
            }
        );
        assert_eq!(bri, 67);
    }

    #[test]
    fn aura_mode_uses_its_stored_tunables() {
        let mut mode_data = HashMap::new();
        mode_data.insert(
            AURA_RAINBOW_WAVE,
            AuraEffect {
                mode: AURA_RAINBOW_WAVE,
                colour1: AuraColour {
                    r: 0x44,
                    g: 0x55,
                    b: 0x66,
                },
                speed: "High".into(),
                direction: "Left".into(),
                ..Default::default()
            },
        );
        let state = AuraState {
            mode: AURA_STATIC,
            mode_data,
            ..Default::default()
        };
        let got = aura_mode_view(AURA_RAINBOW_WAVE, &state);
        assert_eq!(got.speed, 100);
        assert_eq!(crate::aura::aura_direction_name(got.direction), "Left");
        assert_eq!(got.colors, vec![0x665544]);
    }
}
