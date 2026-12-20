use crate::desktop::desktop_client;
use crate::error::{err, Result};
use crate::util::{atomic_write, print_json, toren_config_dir};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use toren_hubd_wm::{
    monitors_user_conf_path, user_edits_hypr_dir, OutputLayout, ACTION_CONFIG_RELOAD,
};

#[derive(Serialize)]
struct OutputRow {
    name: String,
    focused: bool,
    disabled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    make: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    model: String,
    width: i32,
    height: i32,
    refresh: i32,
    #[serde(rename = "physicalWidth")]
    physical_width: i32,
    scale: f64,
    x: i32,
    y: i32,
    transform: i32,
    vrr: bool,
    mode: String,
    modes: Vec<String>,
    mirror: String,
    #[serde(rename = "colorMode")]
    color_mode: String,
    #[serde(rename = "sdrBrightness")]
    sdr_brightness: f64,
}

pub fn run_outputs(args: &[String]) -> Result<()> {
    match args.first().map(|s| s.as_str()) {
        None | Some("list") => list_outputs(),
        Some("apply") => {
            if args.len() < 2 {
                return Err(err("outputs apply needs a layout JSON"));
            }
            apply_outputs(&args[1])
        }
        Some("apply-test") | Some("test") => {
            if args.len() < 2 {
                return Err(err("outputs apply-test needs a layout JSON"));
            }
            apply_outputs_test(&args[1])
        }
        Some("confirm") => confirm_outputs(),
        Some("revert") => revert_outputs(),
        Some("profiles") => list_profiles(),
        Some("save") => {
            if args.len() < 3 {
                return Err(err("outputs save needs a name and a layout JSON"));
            }
            save_profile(&args[1], &args[2])
        }
        Some("load") => {
            if args.len() < 2 {
                return Err(err("outputs load needs a name"));
            }
            load_profile(&args[1])
        }
        Some("rm") => {
            if args.len() < 2 {
                return Err(err("outputs rm needs a name"));
            }
            rm_profile(&args[1])
        }
        Some(other) => Err(err(format!("outputs: unknown subcommand {other:?}"))),
    }
}

fn list_outputs() -> Result<()> {
    let snap = desktop_client().state()?;
    let mut rows = Vec::new();
    for o in snap.outputs {
        let (w, h, refresh) = parse_mode_dims(&o.mode);
        rows.push(OutputRow {
            name: o.name,
            focused: o.focused,
            disabled: o.disabled,
            make: o.make,
            model: o.model,
            width: w,
            height: h,
            refresh,
            physical_width: o.physical_width,
            scale: o.scale,
            x: o.x,
            y: o.y,
            transform: o.transform,
            vrr: o.vrr,
            mode: o.mode,
            modes: o.modes,
            mirror: o.mirror,
            color_mode: o.color_mode,
            sdr_brightness: o.sdr_brightness,
        });
    }
    print_json(&rows)
}

fn apply_outputs(raw: &str) -> Result<()> {
    apply_layout(&parse_layout(raw)?)
}

pub fn apply_layout(layout: &[OutputLayout]) -> Result<()> {
    let body = serde_json::to_vec(layout)?;
    let tmp = std::env::temp_dir().join(format!(
        "toren-outputs-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::write(&tmp, body)?;
    let rep = desktop_client().apply_outputs(tmp.to_str().unwrap_or(""));
    let _ = fs::remove_file(&tmp);
    let rep = rep?;
    publish_greeter_primary(layout);
    print_json(&rep)
}

fn revert_file_path() -> PathBuf {
    let mut p = monitors_user_conf_path();
    p.as_mut_os_string().push(".revert");
    p
}

pub fn apply_outputs_test(raw: &str) -> Result<()> {
    let conf_path = monitors_user_conf_path();
    if let Ok(data) = fs::read(&conf_path) {
        let _ = atomic_write(revert_file_path(), &data, 0o644);
    } else {
        let _ = atomic_write(revert_file_path(), b"# NONE\n", 0o644);
    }
    let layout = parse_layout(raw)?;
    if let Err(e) = apply_layout(&layout) {
        let _ = revert_outputs();
        return Err(e);
    }
    if let Err(e) = toren_hubd_wm::check_config_errors() {
        let _ = revert_outputs();
        return Err(err(format!("displays mode test failed: {e} (reverted)")));
    }
    print_json(&serde_json::json!({
        "status": "testing",
        "timeout": 15,
        "message": "Display configuration applied for 15-second test. Confirm to keep.",
    }))
}

fn confirm_outputs() -> Result<()> {
    let _ = fs::remove_file(revert_file_path());
    print_json(&serde_json::json!({
        "status": "confirmed",
        "message": "Display settings kept successfully.",
    }))
}

pub fn revert_outputs() -> Result<()> {
    let rev_path = revert_file_path();
    let conf_path = monitors_user_conf_path();
    if let Ok(data) = fs::read(&rev_path) {
        if data == b"# NONE\n" {
            let _ = fs::remove_file(&conf_path);
            let _ = fs::remove_file(user_edits_hypr_dir().join("monitors-user.conf"));
        } else {
            let _ = atomic_write(&conf_path, &data, 0o644);
            let _ = atomic_write(user_edits_hypr_dir().join("monitors-user.conf"), &data, 0o644);
        }
        let _ = fs::remove_file(&rev_path);
    }
    let _ = desktop_client().act(ACTION_CONFIG_RELOAD, &[]);
    print_json(&serde_json::json!({
        "status": "reverted",
        "message": "Display settings reverted.",
    }))
}

pub fn publish_greeter_primary(layout: &[OutputLayout]) {
    let mut main: Option<&OutputLayout> = None;
    for o in layout {
        if !o.enabled {
            continue;
        }
        if o.x == 0 && o.y == 0 {
            main = Some(o);
            break;
        }
        match main {
            None => main = Some(o),
            Some(m) if o.x < m.x || (o.x == m.x && o.y < m.y) => main = Some(o),
            _ => {}
        }
    }
    let Some(main) = main else { return };
    let _ = fs::write(greeter_primary_path(), format!("{}\n", main.name));
}

fn greeter_primary_path() -> PathBuf {
    if let Ok(p) = std::env::var("ASURA_GREETER_PRIMARY_FILE") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    PathBuf::from("/var/lib/toren/greeter-primary")
}

pub fn parse_layout(raw: &str) -> Result<Vec<OutputLayout>> {
    serde_json::from_str(raw).map_err(|e| err(format!("outputs: {e}")))
}

#[derive(Serialize)]
struct OutputProfile {
    name: String,
    matches: bool,
}

fn profiles_dir() -> PathBuf {
    toren_config_dir().join("output-profiles")
}

fn profile_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(err("profile name is empty"));
    }
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err(err(format!("invalid profile name {name:?}")));
    }
    Ok(name.to_string())
}

fn save_profile(name: &str, raw: &str) -> Result<()> {
    let n = profile_name(name)?;
    let layout = parse_layout(raw)?;
    let body = serde_json::to_vec(&layout)?;
    fs::create_dir_all(profiles_dir())?;
    atomic_write(profiles_dir().join(format!("{n}.json")), &body, 0o644)?;
    apply_layout(&layout)
}

fn load_profile(name: &str) -> Result<()> {
    apply_layout(&read_profile(name)?)
}

fn rm_profile(name: &str) -> Result<()> {
    let n = profile_name(name)?;
    let path = profiles_dir().join(format!("{n}.json"));
    if let Err(e) = fs::remove_file(&path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(e.into());
        }
    }
    print_json(&serde_json::json!({"removed": true}))
}

fn read_profile(name: &str) -> Result<Vec<OutputLayout>> {
    let n = profile_name(name)?;
    let raw = fs::read(profiles_dir().join(format!("{n}.json")))?;
    Ok(serde_json::from_slice(&raw)?)
}

fn list_profiles() -> Result<()> {
    let connected = connected_outputs();
    let ents = match fs::read_dir(profiles_dir()) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return print_json(&Vec::<OutputProfile>::new());
        }
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for e in ents.flatten() {
        if e.path().is_dir() || !e.file_name().to_string_lossy().ends_with(".json") {
            continue;
        }
        let name = e.file_name().to_string_lossy().trim_end_matches(".json").to_string();
        let Ok(layout) = read_profile(&name) else {
            continue;
        };
        out.push(OutputProfile {
            matches: profile_matches(&layout, connected.as_ref()),
            name,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    print_json(&out)
}

fn connected_outputs() -> Option<std::collections::HashSet<String>> {
    let snap = desktop_client().state().ok()?;
    Some(snap.outputs.into_iter().map(|o| o.name).collect())
}

fn profile_matches(
    layout: &[OutputLayout],
    connected: Option<&std::collections::HashSet<String>>,
) -> bool {
    let Some(connected) = connected else {
        return false;
    };
    if layout.is_empty() || connected.is_empty() {
        return false;
    }
    layout.iter().all(|o| connected.contains(&o.name))
}

pub fn parse_mode_dims(s: &str) -> (i32, i32, i32) {
    if s.is_empty() {
        return (0, 0, 0);
    }
    let mut refresh = 0;
    let dims = if let Some(at) = s.find('@') {
        if let Ok(f) = s[at + 1..].parse::<f64>() {
            refresh = (f + 0.5) as i32;
        }
        &s[..at]
    } else {
        s
    };
    let mut w = 0;
    let mut h = 0;
    if let Some(x) = dims.find('x') {
        w = dims[..x].parse().unwrap_or(0);
        h = dims[x + 1..].parse().unwrap_or(0);
    }
    (w, h, refresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;

    #[test]
    fn test_publish_greeter_primary() {
        let mut env = TestEnv::new();
        let file = env.root.join("greeter-primary");
        env.set("ASURA_GREETER_PRIMARY_FILE", file.to_str().unwrap());
        let read = || {
            fs::read_to_string(&file)
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let cases: Vec<(&str, Vec<OutputLayout>, &str)> = vec![
            (
                "origin is main",
                vec![
                    OutputLayout {
                        name: "HDMI-A-1".into(),
                        enabled: true,
                        x: 0,
                        y: 0,
                        ..Default::default()
                    },
                    OutputLayout {
                        name: "eDP-1".into(),
                        enabled: true,
                        x: 1920,
                        y: 0,
                        ..Default::default()
                    },
                ],
                "HDMI-A-1",
            ),
            (
                "top-left without an origin",
                vec![
                    OutputLayout {
                        name: "DP-2".into(),
                        enabled: true,
                        x: 2560,
                        y: 0,
                        ..Default::default()
                    },
                    OutputLayout {
                        name: "DP-1".into(),
                        enabled: true,
                        x: 1280,
                        y: 0,
                        ..Default::default()
                    },
                ],
                "DP-1",
            ),
            (
                "a disabled output at the origin is skipped",
                vec![
                    OutputLayout {
                        name: "DP-9".into(),
                        enabled: false,
                        x: 0,
                        y: 0,
                        ..Default::default()
                    },
                    OutputLayout {
                        name: "eDP-1".into(),
                        enabled: true,
                        x: 0,
                        y: 0,
                        ..Default::default()
                    },
                ],
                "eDP-1",
            ),
            (
                "nothing enabled publishes nothing",
                vec![OutputLayout {
                    name: "DP-1".into(),
                    enabled: false,
                    ..Default::default()
                }],
                "",
            ),
        ];
        for (name, layout, want) in cases {
            let _ = fs::remove_file(&file);
            publish_greeter_primary(&layout);
            assert_eq!(read(), want, "{name}");
        }
    }

    #[test]
    fn test_outputs_user_conf_and_revert() {
        let mut env = TestEnv::new();
        let greeter = env.root.join("greeter-primary");
        env.set("ASURA_GREETER_PRIMARY_FILE", greeter.to_str().unwrap());
        let conf_path = monitors_user_conf_path();
        let initial = b"# Pre-existing user monitor config\nmonitor = eDP-1, 1920x1080@60, 0x0, 1.0\n";
        fs::create_dir_all(conf_path.parent().unwrap()).unwrap();
        fs::write(&conf_path, initial).unwrap();
        let new_layout =
            r#"[{"name":"eDP-1","enabled":true,"mode":"2560x1440@165","scale":1.25,"x":0,"y":0}]"#;
        apply_outputs_test(new_layout).unwrap();
        let written = fs::read_to_string(&conf_path).unwrap();
        assert!(written.contains("2560x1440@165"), "{written}");
        revert_outputs().unwrap();
        let restored = fs::read(&conf_path).unwrap();
        assert_eq!(restored, initial);
    }
}
