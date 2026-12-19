use crate::action::*;
use crate::apply::generated_files;
use crate::caps::*;
use crate::error::{WmError, WmResult};
use crate::live::{ctl, live, PROVIDER_HYPRLAND};
use crate::paths::{desktop_store_path, getenv};
use crate::plugins::compositor_version;
use crate::store::load_store;
use toren_hypr::{dispatch_to_lua, keyword_to_lua};

const CAPS_MANIFEST: &[&str] = &[
    CAP_WINDOW_RULES,
    CAP_LAYER_RULES,
    CAP_SUBMAP,
    CAP_PLUGINS,
    CAP_LIVE_CONFIG_EVAL,
    CAP_CONFIG_RELOAD,
    CAP_ANIMATIONS,
    CAP_CURSOR_SET,
    CAP_OUTPUT_POWER,
    CAP_KEYBOARD_LAYOUT_SWITCH,
    CAP_MONITOR_CONFIG,
    CAP_OUTPUT_MIRROR,
    CAP_OUTPUT_HDR,
    CAP_WINDOW_FLOAT,
    CAP_TILED_LAYOUT,
];

const WINDOW_RULE_ACTIONS: &[&str] = &[
    "float",
    "tile",
    "pin",
    "fullscreen",
    "maximize",
    "center",
    "immediate",
    "pseudo",
    "norounding",
    "noborder",
    "opacity",
    "size",
    "move",
    "workspace",
    "idleinhibit",
    "suppressevent",
    "noanim",
    "nodim",
    "noblur",
    "noshadow",
    "nofocus",
    "stayfocused",
    "keepaspectratio",
];

pub fn hyprland_caps() -> Caps {
    let (version, _) = compositor_version();
    Caps {
        name: PROVIDER_HYPRLAND.into(),
        version,
        instance: instance_handle(),
        supports: CAPS_MANIFEST.iter().map(|s| s.to_string()).collect(),
        workspace_model: WORKSPACE_MODEL_FIXED.into(),
        setting_domains: vec!["desktop".into(), format!("wm.{PROVIDER_HYPRLAND}")],
        config_files: vec!["toren/hyprland/user.conf".into()],
        generated_files: generated_files(),
        portal_backend: "hyprland".into(),
        night_light_process: String::new(),
        window_rule_actions: WINDOW_RULE_ACTIONS.iter().map(|s| s.to_string()).collect(),
    }
}

fn instance_handle() -> String {
    if !live() {
        return String::new();
    }
    getenv("HYPRLAND_INSTANCE_SIGNATURE").trim().to_string()
}

fn arg<'a>(a: &str, rest: &'a [String], i: usize, what: &str) -> WmResult<&'a str> {
    if i >= rest.len() || rest[i].trim().is_empty() {
        return Err(WmError::msg(format!("act {a}: missing {what}")));
    }
    Ok(&rest[i])
}

pub fn run_act(a: &str, rest: &[String]) -> WmResult<String> {
    match a {
        ACTION_CONFIG_RELOAD => {
            if !rest.is_empty() && rest[0] == "config-only" {
                ctl(&["reload", "config-only"])?;
                return Ok(String::new());
            }
            ctl(&["reload"])?;
            Ok(String::new())
        }
        ACTION_CONFIG_AUTORELOAD => {
            let state = arg(a, rest, 0, "on|off")?;
            let disable = if state == "on" { "false" } else { "true" };
            let expr = keyword_to_lua("misc:disable_autoreload", disable);
            ctl(&["eval", &expr])?;
            Ok(String::new())
        }
        ACTION_CURSOR_SET => {
            let theme = arg(a, rest, 0, "cursor theme")?;
            let size = arg(a, rest, 1, "cursor size")?;
            ctl(&["setcursor", theme, size])?;
            Ok(String::new())
        }
        ACTION_CURSOR_REASSERT => {
            let o = load_store(desktop_store_path());
            let size = o.cursor.size.to_string();
            ctl(&["setcursor", &o.cursor.theme, &size])?;
            Ok(String::new())
        }
        ACTION_SUBMAP_ENTER => {
            let name = arg(a, rest, 0, "submap name")?;
            let expr = dispatch_to_lua("submap", &[name]);
            ctl(&["dispatch", &expr])?;
            Ok(String::new())
        }
        ACTION_SUBMAP_RESET => {
            let expr = dispatch_to_lua("submap", &["reset"]);
            ctl(&["dispatch", &expr])?;
            Ok(String::new())
        }
        ACTION_KEYBOARD_CYCLE_LAYOUT => {
            ctl(&["switchxkblayout", "all", "next"])?;
            Ok(String::new())
        }
        ACTION_OUTPUT_POWER => {
            let state = arg(a, rest, 0, "on|off")?;
            if state != "on" && state != "off" {
                return Err(WmError::msg(format!(
                    "act {a}: expected on or off, got {state:?}"
                )));
            }
            let expr = dispatch_to_lua("dpms", &[state]);
            ctl(&["dispatch", &expr])?;
            Ok(String::new())
        }
        _ => Err(WmError::Unsupported(a.to_string())),
    }
}
