use crate::error::{WmError, WmResult};
use crate::live::{ctl, live};
use crate::state::{Output, Snapshot};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HyprMonitor {
    #[serde(default)]
    #[allow(dead_code)]
    pub id: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub scale: f64,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub make: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub physical_width: i32,
    #[serde(default)]
    #[allow(dead_code)]
    pub disabled: bool,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub refresh_rate: f64,
    #[serde(default)]
    pub transform: i32,
    #[serde(default)]
    pub vrr: bool,
    #[serde(default)]
    pub available_modes: Vec<String>,
    #[serde(default)]
    pub mirror_of: String,
    #[serde(default)]
    pub color_management_preset: String,
    #[serde(default)]
    pub sdr_brightness: f64,
    #[serde(default)]
    pub active_workspace: ActiveWorkspace,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ActiveWorkspace {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub name: String,
}

pub fn read_monitors() -> WmResult<Vec<HyprMonitor>> {
    if !live() {
        return Err(WmError::msg("no live Hyprland session"));
    }
    let out = ctl(&["monitors", "all", "-j"])?;
    Ok(serde_json::from_slice(&out)?)
}

pub fn read_state() -> WmResult<Snapshot> {
    let mons = read_monitors()?;
    Ok(Snapshot {
        focused_output: focused_name(&mons),
        outputs: monitor_outputs(&mons),
        ..Default::default()
    })
}

pub fn monitor_outputs(mons: &[HyprMonitor]) -> Vec<Output> {
    let mut outputs = Vec::with_capacity(mons.len());
    for m in mons {
        let modes: Vec<String> = m.available_modes.iter().map(|am| hypr_mode_string(am)).collect();
        outputs.push(Output {
            name: m.name.clone(),
            width: m.width,
            height: m.height,
            scale: m.scale,
            focused: m.focused,
            active_workspace: workspace_key(m.active_workspace.id, &m.active_workspace.name),
            make: m.make.clone(),
            model: m.model.clone(),
            physical_width: m.physical_width,
            disabled: m.width <= 0 || m.height <= 0,
            x: m.x,
            y: m.y,
            transform: m.transform,
            vrr: m.vrr,
            modes: modes.clone(),
            mode: current_hypr_mode(m, &modes),
            mirror: mirror_name(&m.mirror_of),
            color_mode: hypr_color_mode(&m.color_management_preset),
            sdr_brightness: m.sdr_brightness,
        });
    }
    outputs
}

pub fn hypr_mode_string(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s[s.len() - 2..].eq_ignore_ascii_case("Hz") {
        return s[..s.len() - 2].trim().to_string();
    }
    s.to_string()
}

pub fn current_hypr_mode(m: &HyprMonitor, modes: &[String]) -> String {
    let prefix = format!("{}x{}@", m.width, m.height);
    let want = (m.refresh_rate + 0.5) as i32;
    for s in modes {
        if !s.starts_with(&prefix) {
            continue;
        }
        if let Ok(f) = s[prefix.len()..].parse::<f64>() {
            if (f + 0.5) as i32 == want {
                return s.clone();
            }
        }
    }
    format!("{}x{}@{}", m.width, m.height, want)
}

pub fn mirror_name(s: &str) -> String {
    if s.is_empty() || s == "none" {
        String::new()
    } else {
        s.to_string()
    }
}

pub fn hypr_color_mode(preset: &str) -> String {
    match preset {
        "hdr" | "hdredid" => "hdr".into(),
        "" | "srgb" | "auto" => "srgb".into(),
        _ => "wide".into(),
    }
}

pub fn focused_name(mons: &[HyprMonitor]) -> String {
    for m in mons {
        if m.focused {
            return m.name.clone();
        }
    }
    String::new()
}

pub fn workspace_key(id: i32, name: &str) -> String {
    if !name.is_empty() {
        return name.to_string();
    }
    if id == 0 {
        return String::new();
    }
    id.to_string()
}
