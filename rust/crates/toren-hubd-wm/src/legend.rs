use crate::binds::{
    chord_key, display_keys, expand_chord, family_rebind, numpad_aliases, numpad_off_names,
    CatalogBind, BIND_CUSTOM, BIND_WM,
};
use crate::live::{ctl, live};
use crate::store::{Keybind, Overrides};
use serde::Deserialize;

const MASK_SHIFT: i32 = 1 << 0;
const MASK_CTRL: i32 = 1 << 2;
const MASK_ALT: i32 = 1 << 3;
const MASK_SUPER: i32 = 1 << 6;

#[derive(Clone, Debug, Default)]
pub struct LiveBind {
    pub chord: String,
    pub display: String,
    pub dispatcher: String,
    pub arg: String,
    pub description: String,
    #[allow(dead_code)]
    pub mouse: bool,
}

/// Reads the compositor's global bind table, empty when there is no session.
pub fn live_binds() -> Option<Vec<LiveBind>> {
    if !live() {
        return None;
    }
    let Ok(out) = ctl(&["binds", "-j"]) else {
        return None;
    };
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        mouse: bool,
        #[serde(default)]
        modmask: i32,
        #[serde(default)]
        submap: String,
        #[serde(default)]
        key: String,
        #[serde(default)]
        catch_all: bool,
        #[serde(default)]
        description: String,
        #[serde(default)]
        dispatcher: String,
        #[serde(default)]
        arg: String,
    }
    let Ok(raw) = serde_json::from_slice::<Vec<Raw>>(&out) else {
        return None;
    };
    let mut binds = Vec::with_capacity(raw.len());
    for r in raw {
        if !r.submap.is_empty() || r.catch_all || r.key.is_empty() {
            continue;
        }
        let mut parts = Vec::new();
        if r.modmask & MASK_SUPER != 0 {
            parts.push("SUPER".to_string());
        }
        if r.modmask & MASK_CTRL != 0 {
            parts.push("CTRL".to_string());
        }
        if r.modmask & MASK_ALT != 0 {
            parts.push("ALT".to_string());
        }
        if r.modmask & MASK_SHIFT != 0 {
            parts.push("SHIFT".to_string());
        }
        parts.push(r.key);
        let display = parts.join(" + ");
        binds.push(LiveBind {
            chord: chord_key(&display),
            display,
            dispatcher: r.dispatcher,
            arg: r.arg,
            description: r.description,
            mouse: r.mouse,
        });
    }
    Some(binds)
}

pub fn build_bind_rows(
    cat: &[CatalogBind],
    o: &Overrides,
    live: Option<&[LiveBind]>,
) -> Vec<crate::binds::BindRow> {
    let have_live = live.is_some();
    let live = live.unwrap_or(&[]);
    let mut live_set = std::collections::HashMap::new();
    for lb in live {
        live_set.insert(lb.chord.clone(), true);
    }
    let mut claimed = std::collections::HashMap::new();
    let rebinds = o.rebinds();
    let mut rows = Vec::new();
    for c in cat {
        let (mut row, chords) = catalog_row(c, &rebinds);
        let mut bound = true;
        for ch in &chords {
            let k = chord_key(ch);
            claimed.insert(k.clone(), true);
            for al in numpad_aliases(ch) {
                claimed.insert(chord_key(&al), true);
            }
            if c.family {
                let kp = numpad_twin(ch);
                if !kp.is_empty() {
                    claimed.insert(chord_key(&kp), true);
                    for al in numpad_aliases(&kp) {
                        claimed.insert(chord_key(&al), true);
                    }
                }
            }
            if !live_set.get(&k).copied().unwrap_or(false) {
                bound = false;
            }
        }
        if have_live && !bound {
            row.unhonored = "Not bound in the running session.".into();
        }
        rows.push(row);
    }

    for k in &o.keybinds {
        if custom_row(0, k).is_none() {
            continue;
        }
        claimed.insert(chord_key(&k.keys), true);
        for tw in numpad_aliases(&k.keys) {
            claimed.insert(chord_key(&tw), true);
        }
    }

    let mut exclusive = Vec::new();
    for lb in live {
        if claimed.get(&lb.chord).copied().unwrap_or(false) {
            continue;
        }
        claimed.insert(lb.chord.clone(), true);
        exclusive.push(exclusive_row(lb));
    }
    rows.extend(exclusive);
    rows.extend(custom_rows(o));
    rows
}

fn custom_rows(o: &Overrides) -> Vec<crate::binds::BindRow> {
    let mut out = Vec::new();
    for (i, k) in o.keybinds.iter().enumerate() {
        if let Some(row) = custom_row(i, k) {
            out.push(row);
        }
    }
    out
}

fn catalog_row(
    c: &CatalogBind,
    rebinds: &std::collections::HashMap<String, String>,
) -> (crate::binds::BindRow, Vec<String>) {
    let mut chord = c.chord.clone();
    if c.family {
        chord = family_rebind(&c.chord, rebinds).0;
    } else if let Some(to) = rebinds.get(&c.chord) {
        let t = to.trim();
        if !t.is_empty() {
            chord = t.to_string();
        }
    }
    let mut row = crate::binds::BindRow {
        id: c.id.clone(),
        category: c.category.clone(),
        label: c.label.clone(),
        hint: c.hint.clone(),
        keys: display_keys(&chord),
        default: c.chord.clone(),
        chord: chord.clone(),
        kind: c.kind.clone(),
        rebindable: rebindable_combo(&c.chord) && !c.locked,
        locked: c.locked,
        unhonored: String::new(),
    };
    if !c.family {
        let note = numpad_rebind_hint(&chord);
        if !note.is_empty() {
            if !row.hint.is_empty() {
                row.hint = format!("{}. {note}", row.hint);
            } else {
                row.hint = note;
            }
        }
    }
    let mut chords = vec![chord.clone()];
    if c.family {
        chords.clear();
        for n in 1..=10 {
            chords.push(expand_chord(&chord, n));
        }
    }
    (row, chords)
}

fn numpad_rebind_hint(chord: &str) -> String {
    if !numpad_aliases(chord).is_empty() {
        return "Works with NumLock on".into();
    }
    let off = numpad_off_names();
    for tok in chord.split(" + ") {
        if off.get(tok).copied().unwrap_or(false) {
            return "Works with NumLock off".into();
        }
    }
    String::new()
}

fn rebindable_combo(combo: &str) -> bool {
    if combo.trim().is_empty() {
        return false;
    }
    for tok in combo.split(" + ") {
        if tok.starts_with("mouse") || tok.starts_with("XF86") {
            return false;
        }
    }
    true
}

fn exclusive_row(lb: &LiveBind) -> crate::binds::BindRow {
    let mut label = lb.description.trim().to_string();
    if label.is_empty() {
        label = describe_dispatcher(&lb.dispatcher, &lb.arg);
    }
    crate::binds::BindRow {
        id: format!("hyprland.{}", chord_slug(&lb.display)),
        category: "Hyprland".into(),
        label: capitalize(&label),
        hint: String::new(),
        keys: display_keys(&lb.display),
        default: lb.display.clone(),
        chord: lb.display.clone(),
        kind: BIND_WM.into(),
        rebindable: false,
        locked: false,
        unhonored: String::new(),
    }
}

fn custom_row(i: usize, k: &Keybind) -> Option<crate::binds::BindRow> {
    if (k.action == "exec" || k.action.is_empty()) && k.value.trim().is_empty() {
        return None;
    }
    let mut row = crate::binds::BindRow {
        id: format!("custom.{i}"),
        category: "Custom".into(),
        label: custom_label(k),
        hint: String::new(),
        keys: display_keys(&k.keys),
        default: k.keys.clone(),
        chord: k.keys.clone(),
        kind: BIND_CUSTOM.into(),
        rebindable: false,
        locked: false,
        unhonored: String::new(),
    };
    if let Some(reason) = custom_unhonored(k) {
        row.unhonored = reason;
    }
    Some(row)
}

fn custom_label(k: &Keybind) -> String {
    match k.action.as_str() {
        "exec" | "" => format!("Run: {}", k.value.trim()),
        "close" => "Close window".into(),
        "fullscreen" => "Fullscreen".into(),
        "togglefloating" => "Float or tile".into(),
        "workspace" => format!("Focus workspace {}", k.value.trim()),
        "movetoworkspace" => format!("Send to workspace {}", k.value.trim()),
        "movetoworkspacesilent" => format!("Send to workspace {} quietly", k.value.trim()),
        other => capitalize(other),
    }
}

fn custom_unhonored(k: &Keybind) -> Option<String> {
    match k.action.as_str() {
        "exec" | "" | "close" | "fullscreen" | "togglefloating" => None,
        _ => Some(format!("Hyprland has no bind action for {:?}.", k.action)),
    }
}

pub fn numpad_twin(chord: &str) -> String {
    let mut parts: Vec<&str> = chord.split(" + ").collect();
    let last = *parts.last().unwrap_or(&"");
    if last.len() != 1 || !last.as_bytes()[0].is_ascii_digit() {
        return String::new();
    }
    let kp = format!("KP_{last}");
    let last_i = parts.len() - 1;
    parts[last_i] = &kp;
    // kp lives until join; parts holds a reference to kp which is still in scope.
    parts.join(" + ")
}

fn lua_dispatcher_name(dispatcher: &str) -> String {
    const PRE: &str = "HL.Dispatcher(";
    if dispatcher.starts_with(PRE) && dispatcher.ends_with(')') {
        dispatcher[PRE.len()..dispatcher.len() - 1].to_string()
    } else {
        String::new()
    }
}

pub fn describe_dispatcher(dispatcher: &str, arg: &str) -> String {
    let arg = arg.trim();
    let name = lua_dispatcher_name(dispatcher);
    if !name.is_empty() {
        return match name.as_str() {
            "exec_cmd" => "Run a command".into(),
            "window.close" => "Close window".into(),
            "window.float" => "Float or tile".into(),
            "window.fullscreen" => "Fullscreen".into(),
            "focus" => "Move focus".into(),
            "window.move" => "Move window".into(),
            "submap" => "Enter a key mode".into(),
            _ => name.replace('.', " ").replace('_', " "),
        };
    }
    match dispatcher {
        "exec" => format!("Run: {arg}"),
        "killactive" => "Close window".into(),
        "togglefloating" => "Float or tile".into(),
        "fullscreen" => "Fullscreen".into(),
        "workspace" => format!("Focus workspace {arg}"),
        "movetoworkspace" => format!("Send to workspace {arg}"),
        "movetoworkspacesilent" => format!("Send to workspace {arg} quietly"),
        _ => {
            if arg.is_empty() {
                dispatcher.to_string()
            } else {
                format!("{dispatcher} {arg}")
            }
        }
    }
}

fn capitalize(s: &str) -> String {
    if s.is_empty() {
        return s.to_string();
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap();
    first.to_uppercase().collect::<String>() + chars.as_str()
}

fn chord_slug(chord: &str) -> String {
    let mut b = String::new();
    for r in chord.to_lowercase().chars() {
        match r {
            'a'..='z' | '0'..='9' => b.push(r),
            '+' | ' ' => b.push('-'),
            _ => b.push_str(&format!("{:x}", r as u32)),
        }
    }
    b.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Overrides;

    #[test]
    fn build_bind_rows_folds_numpad_twins_into_family() {
        let cat = vec![CatalogBind {
            id: "workspace-movesilent".into(),
            category: "workspaces".into(),
            label: "Send the window to a workspace".into(),
            chord: "SUPER + SHIFT + {n}".into(),
            family: true,
            ..Default::default()
        }];
        let mut live = Vec::new();
        for c in [
            "SUPER + SHIFT + 1",
            "SUPER + SHIFT + KP_1",
            "SUPER + SHIFT + KP_End",
            "SUPER + F12",
        ] {
            live.push(LiveBind {
                chord: chord_key(c),
                display: c.into(),
                dispatcher: "HL.Dispatcher(exec_cmd)".into(),
                arg: "440".into(),
                ..Default::default()
            });
        }
        let rows = build_bind_rows(&cat, &Overrides::default(), Some(&live));
        let extra: Vec<_> = rows[1..].iter().map(|r| r.chord.clone()).collect();
        assert_eq!(extra, vec!["SUPER + F12".to_string()]);
        assert_eq!(rows[1].label, "Run a command");
    }

    #[test]
    fn numpad_twin_cases() {
        for (input, want) in [
            ("SUPER + 3", "SUPER + KP_3"),
            ("SUPER + SHIFT + 0", "SUPER + SHIFT + KP_0"),
            ("SUPER + KP_3", ""),
            ("SUPER + Q", ""),
        ] {
            assert_eq!(numpad_twin(input), want, "numpadTwin({input:?})");
        }
    }

    #[test]
    fn describe_lua_dispatcher_cases() {
        for (d, want) in [
            ("HL.Dispatcher(exec_cmd)", "Run a command"),
            ("HL.Dispatcher(window.close)", "Close window"),
            ("HL.Dispatcher(layout.swap)", "layout swap"),
            ("killactive", "Close window"),
        ] {
            assert_eq!(describe_dispatcher(d, "440"), want, "describeDispatcher({d:?})");
        }
    }
}
