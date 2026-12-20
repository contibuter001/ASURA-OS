use crate::binds::chord_key;
use crate::binds_gen::render_rebinds;
use crate::binds_lua::{conf_bind_lua, parse_lua_binds, write_lua_bind};
use crate::binds_gen::ConfBind;
use crate::live::{reset_alive_check, set_alive_check};
use crate::outputs::{monitor_spec_lua, snap_scale};
use crate::settings::{anim_preset_path, gen_settings, gen_settings_lua};
use crate::settings_lua::keywords_to_lua;
use crate::store::{
    Anim, AnimCurve, AnimItem, AppOverride, Autostart, EnvVar, Keybind, LayerRule, Overrides,
    WindowRule,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

static TEST_LOCK: Mutex<()> = Mutex::new(());
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn never_alive(_: &str) -> bool {
    false
}

struct Sandbox {
    dir: PathBuf,
    _guard: MutexGuard<'static, ()>,
    old_config: Option<std::ffi::OsString>,
    old_runtime: Option<std::ffi::OsString>,
    old_sig: Option<std::ffi::OsString>,
    old_binds: Option<std::ffi::OsString>,
    old_hypr: Option<std::ffi::OsString>,
}

impl Sandbox {
    fn new() -> Self {
        let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "toren-hubd-wm-{}-{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old_config = std::env::var_os("XDG_CONFIG_HOME");
        let old_runtime = std::env::var_os("XDG_RUNTIME_DIR");
        let old_sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE");
        let old_binds = std::env::var_os("ASURA_BINDS_JSON");
        let old_hypr = std::env::var_os("ASURA_HYPRLAND_CONFIG");
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", &dir);
            std::env::set_var("XDG_RUNTIME_DIR", &dir);
            std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", "");
        }
        set_alive_check(never_alive);
        Self {
            dir,
            _guard: guard,
            old_config,
            old_runtime,
            old_sig,
            old_binds,
            old_hypr,
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        reset_alive_check();
        restore("XDG_CONFIG_HOME", self.old_config.take());
        restore("XDG_RUNTIME_DIR", self.old_runtime.take());
        restore("HYPRLAND_INSTANCE_SIGNATURE", self.old_sig.take());
        restore("ASURA_BINDS_JSON", self.old_binds.take());
        restore("ASURA_HYPRLAND_CONFIG", self.old_hypr.take());
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn restore(k: &str, v: Option<std::ffi::OsString>) {
    unsafe {
        if let Some(v) = v {
            std::env::set_var(k, v);
        } else {
            std::env::remove_var(k);
        }
    }
}

fn verify(path: &Path) {
    let Some(bin) = which("Hyprland") else {
        return;
    };
    let out = Command::new(bin)
        .args(["--verify-config", "-c", &path.to_string_lossy()])
        .output();
    let Ok(out) = out else { return };
    let text = String::from_utf8_lossy(&out.stdout).into_owned()
        + &String::from_utf8_lossy(&out.stderr);
    if !text.contains("config ok") {
        let body = fs::read_to_string(path).unwrap_or_default();
        panic!("Hyprland rejected {}:\n{}\n--- file ---\n{}", path.display(), text, body);
    }
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn perturb_overrides(o: &mut Overrides) {
    let a = &mut o.appearance;
    a.gaps_in += 1;
    a.gaps_out += 1;
    a.border_size += 1;
    a.rounding += 1;
    a.rounding_power += 0.1;
    a.active_opacity += 0.1;
    a.inactive_opacity += 0.1;
    a.dim_inactive = !a.dim_inactive;
    a.dim_strength += 0.1;
    a.blur_enabled = !a.blur_enabled;
    a.blur_size += 1;
    a.blur_passes += 1;
    a.blur_xray = !a.blur_xray;
    a.blur_vibrancy += 0.1;
    a.blur_noise += 0.1;
    a.shadow_enabled = !a.shadow_enabled;
    a.shadow_range += 1;
    a.shadow_power += 1;
    a.glow_enabled = !a.glow_enabled;
    a.glow_range += 1;
    a.animations = !a.animations;
    a.border_follows_palette = !a.border_follows_palette;
    a.resize_on_border = !a.resize_on_border;
    a.snap_enabled = !a.snap_enabled;
    a.wobbly_windows = !a.wobbly_windows;
    a.animated_border = !a.animated_border;
    a.border_angle_speed += 0.1;
    a.fullscreen_opacity += 0.1;
    a.dim_special += 0.1;
    a.dim_around += 0.1;
    a.dim_modal = !a.dim_modal;
    a.border_part_of_window = !a.border_part_of_window;
    a.blur_contrast += 0.1;
    a.blur_brightness += 0.1;
    a.blur_special = !a.blur_special;
    a.blur_popups = !a.blur_popups;
    a.blur_ignore_opacity = !a.blur_ignore_opacity;
    a.blur_new_optimizations = !a.blur_new_optimizations;
    a.blur_vibrancy_darkness += 0.1;
    a.shadow_sharp = !a.shadow_sharp;
    a.shadow_scale += 0.1;
    a.extend_border_grab += 1;
    a.hover_icon_on_border = !a.hover_icon_on_border;
    a.no_focus_fallback = !a.no_focus_fallback;
    a.resize_corner += 1;
    a.gaps_workspaces += 1;

    let d = &mut o.dwindle;
    d.preserve_split = !d.preserve_split;
    d.smart_split = !d.smart_split;
    d.smart_resizing = !d.smart_resizing;
    d.default_split_ratio += 0.1;
    d.use_active_for_splits = !d.use_active_for_splits;

    let m = &mut o.master;
    m.mfact += 0.1;
    m.new_on_top = !m.new_on_top;
    m.smart_resizing = !m.smart_resizing;

    let i = &mut o.input;
    i.numlock_by_default = !i.numlock_by_default;
    i.follow_mouse += 1;
    i.sensitivity += 0.1;
    i.left_handed = !i.left_handed;
    i.mouse_natural_scroll = !i.mouse_natural_scroll;
    i.mouse_scroll_factor += 0.1;
    i.middle_click_paste = !i.middle_click_paste;
    i.natural_scroll = !i.natural_scroll;
    i.tap_to_click = !i.tap_to_click;
    i.tap_and_drag = !i.tap_and_drag;
    i.clickfinger = !i.clickfinger;
    i.middle_emulation = !i.middle_emulation;
    i.touch_scroll_factor += 0.1;
    i.disable_while_typing = !i.disable_while_typing;
    i.repeat_rate += 1;
    i.repeat_delay += 1;
    i.workspace_swipe = !i.workspace_swipe;
    i.swipe_fingers += 1;
    i.swipe_invert = !i.swipe_invert;
    i.swipe_create_new = !i.swipe_create_new;
    i.swipe_distance += 1;

    o.cursor.size += 1;
    o.cursor.inactive_timeout += 1;
    o.cursor.hide_on_key_press = !o.cursor.hide_on_key_press;
}

fn everything() -> Overrides {
    let mut o = crate::store::default_overrides();
    perturb_overrides(&mut o);
    o.input_saved = true;
    o.appearance.layout = "master".into();
    o.appearance.glow_enabled = false;
    o.appearance.window_style = "slide".into();
    o.appearance.wobbly_windows = true;
    o.appearance.animated_border = true;
    o.appearance.border_follows_palette = false;
    o.dwindle.force_split = "left/top".into();
    o.master.new_status = "master".into();
    o.master.orientation = "top".into();
    o.input.accel_profile = "flat".into();
    o.input.kb_layout = "de".into();
    o.input.kb_options = "caps:escape".into();
    o.input.workspace_swipe = true;
    o.cursor.theme = "DMZ-White".into();
    o.env = vec![
        EnvVar {
            key: "FOO".into(),
            value: "a#b".into(),
        },
        EnvVar {
            key: "BAD KEY".into(),
            value: "x".into(),
        },
    ];
    let mut apps = std::collections::HashMap::new();
    apps.insert("browser".into(), "firefox".into());
    apps.insert("terminal".into(), "ghostty".into());
    o.apps = Some(apps);
    o.autostart = vec![Autostart {
        command: "nm-applet --indicator".into(),
    }];
    o.window_rules = vec![
        WindowRule {
            class: "^(a|b){1,2}$".into(),
            title: "^(x, y)$".into(),
            action: "float".into(),
            value: String::new(),
        },
        WindowRule {
            class: "mpv".into(),
            action: "idleinhibit".into(),
            value: "fullscreen".into(),
            title: String::new(),
        },
        WindowRule {
            class: "kitty".into(),
            action: "size".into(),
            value: "800x600".into(),
            title: String::new(),
        },
        WindowRule {
            class: "kitty".into(),
            action: "opacity".into(),
            value: "0.9".into(),
            title: String::new(),
        },
        WindowRule {
            class: "kitty".into(),
            action: "norounding".into(),
            value: String::new(),
            title: String::new(),
        },
        WindowRule {
            class: "kitty".into(),
            action: "noblur".into(),
            value: String::new(),
            title: String::new(),
        },
        WindowRule {
            class: "kitty".into(),
            action: "workspace".into(),
            value: "3".into(),
            title: String::new(),
        },
    ];
    o.layer_rules = vec![
        LayerRule {
            namespace: "quickshell:overview".into(),
            action: "blur".into(),
            value: String::new(),
        },
        LayerRule {
            namespace: "x".into(),
            action: "ignorealpha".into(),
            value: "0.3".into(),
        },
    ];
    o.app_overrides = vec![AppOverride {
        class: "firefox".into(),
        opacity: 0.95,
        rounding: 6,
        border_size: -1,
        blur: "off".into(),
        title: String::new(),
        shadow: String::new(),
        dim: String::new(),
        anim: String::new(),
        opaque: String::new(),
    }];
    o.keybinds = vec![
        Keybind {
            keys: "SUPER + SHIFT + X".into(),
            action: "exec".into(),
            value: "notify-send, hi".into(),
            release: false,
        },
        Keybind {
            keys: "SUPER + KP_1".into(),
            action: "close".into(),
            value: String::new(),
            release: false,
        },
        Keybind {
            keys: "SUPER + Y".into(),
            action: "exec".into(),
            value: "true".into(),
            release: true,
        },
    ];
    o.unbinds = Some(vec!["SUPER + Z".into()]);
    o.anim = Anim {
        curves: vec![AnimCurve {
            name: "mine".into(),
            x0: 0.1,
            y0: 0.2,
            x1: 0.3,
            y1: 0.4,
        }],
        items: vec![
            AnimItem {
                leaf: "windows".into(),
                enabled: true,
                speed: 4.0,
                bezier: "mine".into(),
                style: "popin 80%".into(),
            },
            AnimItem {
                leaf: "fade".into(),
                enabled: false,
                speed: 0.0,
                bezier: String::new(),
                style: String::new(),
            },
        ],
    };
    o
}

#[test]
fn generated_settings_are_valid_hyprlang() {
    let sb = Sandbox::new();
    fs::create_dir_all(sb.dir.join("toren")).unwrap();
    fs::write(anim_preset_path(), b"bounce\n").unwrap();
    let layout = r#"[{"name":"eDP-1","enabled":true,"mode":"1920x1080@144","scale":1.25,"x":0,"y":0,"vrr":true},
	            {"name":"HDMI-A-1","enabled":true,"scale":1,"x":1920,"y":0,"mirror":"eDP-1","colorMode":"hdr","sdrBrightness":1.2},
	            {"name":"DP-1","enabled":false}]"#;
    fs::write(crate::outputs::applied_layout_path(), layout).unwrap();

    let o = everything();
    let got = gen_settings(&o, false);
    let file = sb.dir.join("settings.conf");
    fs::write(&file, &got).unwrap();
    for want in [
        "gaps_in = 13",
        "tap-to-click",
        "env = FOO,a##b",
        "windowrule {",
        "name = toren-user-1",
        "match:title = ^(x, y)$",
        "layerrule {",
        "bezier = mine, 0.1, 0.2, 0.3, 0.4",
        "bindr = SUPER, Y, exec, true",
        "bind = SUPER, KP_End, killactive,",
        "unbind = SUPER, Z",
        "exec-once = nm-applet --indicator",
        "monitor = eDP-1, 1920x1080@144, 0x0, 1.25, vrr, 1",
        "monitor = DP-1, disable",
        "animation = windowsIn, 1, 6, jelly, popin 60%",
    ] {
        assert!(got.contains(want), "settings.conf lacks {want:?}\n{got}");
    }
    assert!(
        !got.contains("glow") && !got.contains("BAD KEY"),
        "settings.conf carries a line Hyprland 0.53 rejects:\n{got}"
    );
    verify(&file);
}

#[test]
fn scale_snaps_to_what_hyprland_accepts() {
    let _sb = Sandbox::new();
    assert_eq!(snap_scale(1920, 1080, 1.3), 1.3333);
    assert_eq!(snap_scale(1920, 1080, 1.25), 1.25);
}

#[test]
fn rebinds_unbind_and_rebind() {
    let sb = Sandbox::new();
    let base = sb.dir.join("hyprland.conf");
    let mut conf = String::from(
        "$mod = SUPER\nbind = $mod, Q, killactive,\nbind = SUPER, Tab, exec, toren ipc call toren advanceSwitcher\nbindr = SUPER, Tab, exec, toren ipc call toren closeSwitcher\nsource = ~/.config/toren/hyprland/rebinds.conf\n",
    );
    for n in 1..=10 {
        conf.push_str(&format!(
            "bind = SUPER, {}, workspace, {}\n",
            n % 10,
            n
        ));
    }
    fs::write(&base, conf).unwrap();
    let cat = sb.dir.join("binds.json");
    let catalogue = r#"{"categories":[{"id":"w","label":"Windows"}],"binds":[
	 {"id":"close","category":"w","label":"Close","chord":"SUPER + Q","kind":"wm","action":"killactive"},
	 {"id":"switcher","category":"w","label":"Switch","chord":"SUPER + Tab","kind":"shell","action":"advanceSwitcher","releaseAction":"closeSwitcher"},
	 {"id":"ws","category":"w","label":"Workspace","chord":"SUPER + {n}","kind":"wm","action":"workspace"}]}"#;
    fs::write(&cat, catalogue).unwrap();
    unsafe {
        std::env::set_var("ASURA_BINDS_JSON", &cat);
        std::env::set_var("ASURA_HYPRLAND_CONFIG", &base);
    }

    let mut o = crate::store::default_overrides();
    let mut rebinds = std::collections::HashMap::new();
    rebinds.insert("SUPER + Q".into(), "SUPER + W".into());
    rebinds.insert("SUPER + Tab".into(), "ALT + Tab".into());
    rebinds.insert("SUPER + {n}".into(), "SUPER + CTRL + {n}".into());
    o.keybind_rebinds = Some(rebinds);
    let got = String::from_utf8(render_rebinds(&o)).unwrap();
    for want in [
        "unbind = SUPER, Q\nbind = SUPER, W, killactive,",
        "unbind = SUPER, Tab\nbind = ALT, Tab, exec, toren ipc call toren advanceSwitcher\nbindr = ALT, Tab, exec, toren ipc call toren closeSwitcher",
        "unbind = SUPER, 0\nbind = SUPER CTRL, 0, workspace, 10",
    ] {
        assert!(got.contains(want), "rebinds.conf lacks:\n{want}\n--- got ---\n{got}");
    }
    assert_eq!(
        got.matches("unbind = SUPER, ").count(),
        12,
        "want 12 unbinds (Q, Tab, ten workspaces)"
    );
    let file = sb.dir.join("rebinds.conf");
    fs::write(&file, &got).unwrap();
    verify(&file);
}

#[test]
fn settings_lua_nests_dotted_options() {
    let _sb = Sandbox::new();
    let mut o = crate::store::default_overrides();
    o.appearance.active_border = "#ff0000".into();
    let got = gen_settings_lua(&o, false);
    assert!(
        !got.contains("col.active_border =") && !got.contains("col.inactive_border ="),
        "settings.lua has a dotted key in a table:\n{got}"
    );
    assert!(
        got.contains("col = {") && got.contains("active_border = \"rgb(ff0000)\""),
        "border colour not nested under col:\n{got}"
    );
}

#[test]
fn settings_lua_carries_rules_binds_animations_and_apps() {
    let _sb = Sandbox::new();
    let mut o = crate::store::default_overrides();
    let mut apps = std::collections::HashMap::new();
    apps.insert("browser".into(), "firefox".into());
    o.apps = Some(apps);
    o.window_rules = vec![
        WindowRule {
            class: "mpv".into(),
            action: "size".into(),
            value: "800x600".into(),
            title: String::new(),
        },
        WindowRule {
            class: "pavucontrol".into(),
            action: "float".into(),
            value: String::new(),
            title: String::new(),
        },
    ];
    o.layer_rules = vec![LayerRule {
        namespace: "x".into(),
        action: "abovelock".into(),
        value: String::new(),
    }];
    o.app_overrides = vec![AppOverride {
        class: "kitty".into(),
        opacity: 0.9,
        rounding: -1,
        border_size: -1,
        blur: "off".into(),
        title: String::new(),
        shadow: String::new(),
        dim: String::new(),
        anim: String::new(),
        opaque: String::new(),
    }];
    o.keybinds = vec![
        Keybind {
            keys: "SUPER + KP_1".into(),
            action: "exec".into(),
            value: "foot".into(),
            release: false,
        },
        Keybind {
            keys: "SUPER + X".into(),
            action: "close".into(),
            value: String::new(),
            release: true,
        },
    ];
    o.unbinds = Some(vec!["SUPER + Q".into()]);
    o.anim.items = vec![
        AnimItem {
            leaf: "windowsIn".into(),
            enabled: true,
            speed: 3.0,
            bezier: "default".into(),
            style: "popin 80%".into(),
        },
        AnimItem {
            leaf: "fade".into(),
            enabled: false,
            speed: 0.0,
            bezier: String::new(),
            style: String::new(),
        },
    ];
    o.autostart = vec![Autostart {
        command: "nm-applet".into(),
    }];
    let got = gen_settings_lua(&o, false);
    for want in [
        r#"hl.env("BROWSER", "firefox")"#,
        r#"hl.window_rule({ name = "toren-user-1", size = "800 600", match = { class = "mpv" } })"#,
        r#"hl.window_rule({ name = "toren-user-2", float = true, match = { class = "pavucontrol" } })"#,
        r#"hl.layer_rule({ name = "toren-layer-1", above_lock = 1, match = { namespace = "x" } })"#,
        r#"hl.window_rule({ name = "toren-app-1", opacity = "0.9", no_blur = true, match = { class = "kitty" } })"#,
        r#"pcall(hl.unbind, "SUPER + Q")"#,
        r#"pcall(hl.bind, "SUPER + KP_1", hl.dsp.exec_cmd("foot"))"#,
        r#"pcall(hl.bind, "SUPER + KP_End", hl.dsp.exec_cmd("foot"))"#,
        r#"pcall(hl.bind, "SUPER + X", hl.dsp.window.close(), { release = true })"#,
        r#"pcall(hl.animation, { leaf = "windowsIn", enabled = true, speed = 3, bezier = "default", style = "popin 80%" })"#,
        r#"pcall(hl.animation, { leaf = "fade", enabled = false })"#,
        r#"hl.exec_cmd("nm-applet")"#,
    ] {
        assert!(got.contains(want), "settings.lua lacks {want}\n{got}");
    }
}

#[test]
fn settings_lua_workspace_swipe() {
    let _sb = Sandbox::new();
    let mut o = crate::store::default_overrides();
    o.input.workspace_swipe = false;
    o.input.swipe_fingers = 4;
    let got = gen_settings_lua(&o, false);
    assert!(
        !got.contains("workspace_swipe =") && !got.contains("workspace_swipe_fingers"),
        "settings.lua writes a removed option:\n{got}"
    );
    for want in ["TOREN_WORKSPACE_SWIPE = false", "TOREN_WORKSPACE_SWIPE_FINGERS = 4"] {
        assert!(got.contains(want), "settings.lua lacks {want}\n{got}");
    }
}

#[test]
fn keywords_to_lua_preview() {
    let _sb = Sandbox::new();
    let got = keywords_to_lua(&[
        "keyword general:gaps_in 9".into(),
        "keyword general:col.active_border rgb(ff0000) rgb(3a3a3a) 45deg".into(),
        "keyword animation windowsIn,1,2,default,popin 78%".into(),
        "keyword gestures:workspace_swipe true".into(),
        "dispatch nothing".into(),
    ]);
    for want in [
        "hl.config({ general = { gaps_in = 9 } })",
        r#"hl.config({ general = { col = { active_border = { colors = { "rgb(ff0000)", "rgb(3a3a3a)" }, angle = 45 } } } })"#,
        r#"pcall(hl.animation, { leaf = "windowsIn", enabled = true, speed = 2, bezier = "default", style = "popin 78%" })"#,
    ] {
        assert!(got.contains(want), "preview lacks {want}\n{got}");
    }
    assert!(
        !got.contains("workspace_swipe") && !got.contains("nothing"),
        "preview carries what it should drop:\n{got}"
    );
}

#[test]
fn monitor_spec_lua_cases() {
    let _sb = Sandbox::new();
    assert_eq!(
        monitor_spec_lua("DP-1, disable"),
        "hl.monitor({ output = \"DP-1\", disabled = true })\n"
    );
    let got = monitor_spec_lua("eDP-1, 1920x1080@60, 0x0, 1.25, transform, 1, vrr, 1, mirror, DP-2");
    for want in [
        r#"output = "eDP-1""#,
        r#"scale = "1.25""#,
        "transform = 1,",
        "vrr = 1,",
        r#"mirror = "DP-2""#,
    ] {
        assert!(got.contains(want), "monitor lacks {want}:\n{got}");
    }
}

#[test]
fn parse_lua_binds_reads_multiline_and_options() {
    let sb = Sandbox::new();
    let p = sb.dir.join("binds.lua");
    let src = r#"-- comment, hl.bind("NOT + THIS", x)
hl.bind("SUPER + Q", hl.dsp.window.kill())
hl.bind("ALT + Tab", hl.dsp.exec_cmd("toren ipc call toren closeSwitcher, now"), { release = true })
hl.bind("SUPER + A", function()
    hl.dispatch(hl.dsp.window.float())
    hl.dispatch(hl.dsp.window.resize({ x = 1000, y = 660 }))
end)
"#;
    fs::write(&p, src).unwrap();
    let got = parse_lua_binds(&p);
    assert_eq!(got.len(), 3, "parsed {} chords, want 3: {got:?}", got.len());
    let q = got.get(&chord_key("SUPER + Q")).cloned().unwrap_or_default();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].expr, "hl.dsp.window.kill()");
    let tab = got.get(&chord_key("ALT + Tab")).cloned().unwrap_or_default();
    assert_eq!(tab.len(), 1);
    assert_eq!(tab[0].opts, "{ release = true }");
    assert!(tab[0].expr.contains("closeSwitcher, now"));
    let a = got.get(&chord_key("SUPER + A")).cloned().unwrap_or_default();
    assert_eq!(a.len(), 1);
    assert!(a[0].expr.starts_with("function()"));
    assert!(a[0].expr.ends_with("end"));
    let mut sbld = String::new();
    write_lua_bind(&mut sbld, "SUPER + CTRL + Tab", &tab[0]);
    assert_eq!(
        sbld.trim(),
        r#"hl.bind("SUPER + CTRL + Tab", hl.dsp.exec_cmd("toren ipc call toren closeSwitcher, now"), { release = true })"#
    );
}

#[test]
fn conf_bind_lua_keeps_flags() {
    let got = conf_bind_lua(&ConfBind {
        flags: "r".into(),
        rest: "togglefloating,".into(),
        chord: String::new(),
    });
    assert!(!got.expr.contains("hl.dispatch("));
    assert_eq!(got.opts, "{ release = true }");
}
