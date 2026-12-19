use crate::binds::numpad_aliases;
use crate::plugins::plugin_blocks;
use crate::settings::{
    base_curves, border_angle_hypr_speed, current_anim_preset, gen_anim_block, gen_app_override,
    gen_layer_rule, gen_motion, gen_tame_maximize_on_open, gen_window_rule, hl_num, hl_rgb,
    lua_only_gone, preset_lines, HlOpts,
};
use crate::store::{default_overrides, Keybind, Overrides};
use regex::Regex;
use std::sync::LazyLock;
use toren_hypr::{keyword_to_lua, quote_lua};

pub fn gen_settings_lua_extra(o: &Overrides) -> String {
    let mut b = String::new();
    for part in [
        gen_apps_lua(o),
        gen_animations_lua(o),
        gen_rules_lua(o),
        gen_keybinds_lua(o),
        gen_plugins_lua(o),
        gen_start_hook_lua(o),
    ] {
        if !part.is_empty() {
            b.push_str(&part);
            b.push('\n');
        }
    }
    b
}

fn lua_q(s: &str) -> String {
    quote_lua(s)
}

fn gen_apps_lua(o: &Overrides) -> String {
    let apps = o.apps_map();
    let mut b = String::new();
    if let Some(v) = apps.get("browser") {
        let v = v.trim();
        if !v.is_empty() {
            b.push_str(&format!("hl.env(\"BROWSER\", {})\n", lua_q(v)));
        }
    }
    if let Some(v) = apps.get("terminal") {
        let v = v.trim();
        if !v.is_empty() {
            b.push_str(&format!("hl.env(\"TERMINAL\", {})\n", lua_q(v)));
        }
    }
    b
}

pub fn gen_animations_lua(o: &Overrides) -> String {
    let preset = preset_lines(&current_anim_preset());
    let motion = gen_motion(o, false);
    let needs_base = !preset.is_empty()
        || !motion.is_empty()
        || !o.anim.curves.is_empty()
        || !o.anim.items.is_empty()
        || o.appearance.animated_border;
    if !needs_base {
        return String::new();
    }
    let mut b = String::new();
    for src in [
        base_curves(),
        preset,
        motion,
        gen_anim_block(o),
    ] {
        b.push_str(&anim_lines_to_lua(&src));
    }
    if o.appearance.animated_border {
        let a = &o.appearance;
        let d = default_overrides().appearance;
        b.push_str(&format!(
            "hl.config({{ general = {{ col = {{ active_border = {{ colors = {{ {}, {} }}, angle = 45 }} }} }} }})\n",
            lua_q(&hl_rgb(&a.active_border, &d.active_border)),
            lua_q(&hl_rgb(&a.inactive_border, &d.inactive_border))
        ));
        b.push_str(&format!(
            "pcall(hl.animation, {{ leaf = \"borderangle\", enabled = true, speed = {}, bezier = \"linear\", style = \"loop\" }})\n",
            hl_num(border_angle_hypr_speed(a.border_angle_speed))
        ));
    }
    b
}

pub fn anim_lines_to_lua(src: &str) -> String {
    let mut b = String::new();
    for line in src.split('\n') {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let parts: Vec<String> = val.split(',').map(|p| p.trim().to_string()).collect();
        match key.trim() {
            "bezier" => {
                if parts.len() != 5 || !all_numbers(&parts[1..]) {
                    continue;
                }
                b.push_str(&format!(
                    "pcall(hl.curve, {}, {{ type = \"bezier\", points = {{ {{{}, {}}}, {{{}, {}}} }} }})\n",
                    lua_q(&parts[0]),
                    parts[1],
                    parts[2],
                    parts[3],
                    parts[4]
                ));
            }
            "animation" => {
                if parts.len() < 2 || parts[0].is_empty() {
                    continue;
                }
                if parts[1] == "0" {
                    b.push_str(&format!(
                        "pcall(hl.animation, {{ leaf = {}, enabled = false }})\n",
                        lua_q(&parts[0])
                    ));
                    continue;
                }
                if parts.len() < 3 || !all_numbers(&parts[2..3]) {
                    continue;
                }
                let mut fields = vec![
                    format!("leaf = {}", lua_q(&parts[0])),
                    "enabled = true".into(),
                    format!("speed = {}", parts[2]),
                ];
                if parts.len() >= 4 && !parts[3].is_empty() {
                    fields.push(format!("bezier = {}", lua_q(&parts[3])));
                }
                if parts.len() >= 5 {
                    let style = parts[4..].join(",");
                    let style = style.trim();
                    if !style.is_empty() {
                        fields.push(format!("style = {}", lua_q(style)));
                    }
                }
                b.push_str(&format!(
                    "pcall(hl.animation, {{ {} }})\n",
                    fields.join(", ")
                ));
            }
            _ => {}
        }
    }
    b
}

fn all_numbers(xs: &[String]) -> bool {
    xs.iter().all(|x| x.parse::<f64>().is_ok())
}

fn gen_rules_lua(o: &Overrides) -> String {
    let mut blocks = Vec::new();
    blocks.push(gen_tame_maximize_on_open(o));
    for (i, r) in o.window_rules.iter().enumerate() {
        blocks.push(gen_window_rule(i, r));
    }
    for (i, r) in o.layer_rules.iter().enumerate() {
        blocks.push(gen_layer_rule(i, r));
    }
    for (i, a) in o.app_overrides.iter().enumerate() {
        blocks.push(gen_app_override(i, a));
    }
    let mut b = String::new();
    for blk in blocks {
        b.push_str(&rule_block_to_lua(&blk));
    }
    b
}

fn rule_string_field(k: &str) -> bool {
    matches!(
        k,
        "opacity"
            | "size"
            | "move"
            | "workspace"
            | "monitor"
            | "idle_inhibit"
            | "suppress_event"
            | "fullscreen_state"
            | "tag"
            | "animation"
            | "content"
            | "group"
            | "max_size"
            | "min_size"
    )
}

static RULE_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(windowrule|layerrule)\s*\{$").unwrap());

pub fn rule_block_to_lua(block: &str) -> String {
    let lines: Vec<&str> = block.trim().split('\n').collect();
    if lines.len() < 2 {
        return String::new();
    }
    let Some(m) = RULE_HEADER.captures(lines[0].trim()) else {
        return String::new();
    };
    let fn_name = if &m[1] == "layerrule" {
        "hl.layer_rule"
    } else {
        "hl.window_rule"
    };
    let mut fields = Vec::new();
    let mut matches = Vec::new();
    for l in &lines[1..] {
        let l = l.trim();
        if l == "}" || l.is_empty() {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if let Some(mk) = k.strip_prefix("match:") {
            matches.push(format!("{mk} = {}", lua_q(v)));
            continue;
        }
        fields.push(format!("{k} = {}", rule_value_lua(k, v)));
    }
    if matches.is_empty() || fields.len() < 2 {
        return String::new();
    }
    format!(
        "{fn_name}({{ {}, match = {{ {} }} }})\n",
        fields.join(", "),
        matches.join(", ")
    )
}

fn rule_value_lua(k: &str, v: &str) -> String {
    if k == "name" || rule_string_field(k) {
        return lua_q(v);
    }
    if k == "above_lock" {
        match v {
            "on" | "true" => return "1".into(),
            "off" | "false" => return "0".into(),
            _ => {}
        }
    }
    match v {
        "on" | "true" => return "true".into(),
        "off" | "false" => return "false".into(),
        _ => {}
    }
    if v.parse::<f64>().is_ok() {
        return v.to_string();
    }
    lua_q(v)
}

fn gen_keybinds_lua(o: &Overrides) -> String {
    let mut b = String::new();
    for c in o.unbind_list() {
        let c = c.trim();
        if !c.is_empty() {
            b.push_str(&format!("pcall(hl.unbind, {})\n", lua_q(c)));
        }
    }
    for k in &o.keybinds {
        b.push_str(&keybind_lua(k));
    }
    b
}

fn keybind_lua(k: &Keybind) -> String {
    let chord = k.keys.trim();
    if chord.is_empty() {
        return String::new();
    }
    let dsp = match k.action.as_str() {
        "exec" | "" => {
            let v = k.value.trim();
            if v.is_empty() {
                return String::new();
            }
            format!("hl.dsp.exec_cmd({})", lua_q(v))
        }
        "close" => "hl.dsp.window.close()".into(),
        "fullscreen" => "hl.dsp.window.fullscreen(0)".into(),
        "togglefloating" => "hl.dsp.window.float()".into(),
        _ => return String::new(),
    };
    let opts = if k.release {
        ", { release = true }"
    } else {
        ""
    };
    let mut b = String::new();
    let mut chords = vec![chord.to_string()];
    chords.extend(numpad_aliases(chord));
    for c in chords {
        b.push_str(&format!("pcall(hl.bind, {}, {dsp}{opts})\n", lua_q(&c)));
    }
    b
}

fn gen_plugins_lua(o: &Overrides) -> String {
    let mut b = String::new();
    let mut opts = HlOpts::default();
    for pb in plugin_blocks(o) {
        if pb.so.is_empty() {
            b.push_str(&format!("-- {}: not installed\n", pb.id));
            continue;
        }
        b.push_str(&format!("pcall(hl.plugin.load, {})\n", lua_q(&pb.so)));
        opts.extend(pb.opts);
    }
    if !opts.is_empty() {
        b.push_str(&opts.lua_blocks());
    }
    b
}

fn gen_start_hook_lua(o: &Overrides) -> String {
    let mut cmds = Vec::new();
    let d = default_overrides().cursor;
    if o.cursor.theme != d.theme || o.cursor.size != d.size {
        cmds.push(format!(
            "hyprctl setcursor {} {}",
            crate::settings::hl_str(&o.cursor.theme),
            o.cursor.size
        ));
    }
    for a in &o.autostart {
        let c = a.command.trim();
        if !c.is_empty() {
            cmds.push(c.to_string());
        }
    }
    if cmds.is_empty() {
        return String::new();
    }
    let mut b = String::from("hl.on(\"hyprland.start\", function()\n");
    for c in cmds {
        b.push_str(&format!("    hl.exec_cmd({})\n", lua_q(&c)));
    }
    b.push_str("end)\n");
    b
}

pub fn keywords_to_lua(cmds: &[String]) -> String {
    let mut b = String::new();
    for c in cmds {
        let c = c.trim();
        let Some(rest) = c.strip_prefix("keyword ") else {
            continue;
        };
        let rest = rest.trim();
        let Some((key, val)) = rest.split_once(' ') else {
            continue;
        };
        let val = val.trim();
        match key {
            "animation" | "bezier" => {
                b.push_str(&anim_lines_to_lua(&format!(
                    "{key} = {}",
                    val.replace(',', ", ")
                )));
            }
            "general:col.active_border" | "general:col.inactive_border" => {
                b.push_str(&border_colour_lua(key, val));
            }
            _ => {
                if lua_only_gone(key) {
                    continue;
                }
                b.push_str(&keyword_to_lua(key, val));
                b.push('\n');
            }
        }
    }
    b
}

static GRADIENT_ANGLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)deg$").unwrap());

fn border_colour_lua(key: &str, val: &str) -> String {
    let leaf = key.strip_prefix("general:col.").unwrap_or(key);
    let mut colours = Vec::new();
    let mut angle = String::new();
    for f in val.split_whitespace() {
        if let Some(m) = GRADIENT_ANGLE.captures(f) {
            angle = m[1].to_string();
            continue;
        }
        colours.push(lua_q(f));
    }
    if colours.is_empty() {
        return String::new();
    }
    let mut v = colours[0].clone();
    if colours.len() > 1 || !angle.is_empty() {
        v = format!("{{ colors = {{ {} }}", colours.join(", "));
        if !angle.is_empty() {
            v.push_str(&format!(", angle = {angle}"));
        }
        v.push_str(" }");
    }
    format!("hl.config({{ general = {{ col = {{ {leaf} = {v} }} }} }})\n")
}
