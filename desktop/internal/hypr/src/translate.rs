use std::fmt::Write;

/// Returns `s` as a Go `strconv.Quote` compatible double-quoted literal.
pub fn quote_lua(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            c if c.is_control() && (c as u32) <= 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if c.is_control() => {
                let n = c as u32;
                if n <= 0xffff { let _ = write!(out, "\\u{:04x}", n); }
                else { let _ = write!(out, "\\U{:08x}", n); }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fixed_shortest(f: f64) -> String {
    let raw = f.to_string();
    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
        None => (raw.as_str(), 0),
    };
    let negative = mantissa.starts_with('-');
    let unsigned = mantissa.trim_start_matches(['-', '+']);
    let decimal_at = unsigned.find('.').unwrap_or(unsigned.len()) as i32 + exponent;
    let digits: String = unsigned.chars().filter(|c| *c != '.').collect();
    let mut out = String::new();
    if negative { out.push('-'); }
    if decimal_at <= 0 { out.push_str("0."); out.extend(std::iter::repeat('0').take((-decimal_at) as usize)); out.push_str(&digits); }
    else if decimal_at as usize >= digits.len() { out.push_str(&digits); out.extend(std::iter::repeat('0').take(decimal_at as usize - digits.len())); }
    else { let n=decimal_at as usize; out.push_str(&digits[..n]); out.push('.'); out.push_str(&digits[n..]); }
    while out.contains('.') && out.ends_with('0') { out.pop(); }
    if out.ends_with('.') { out.pop(); }
    out
}

fn format_lua_key(k: &str) -> String {
    let mut chars = k.chars();
    let Some(first) = chars.next() else { return "[\"\"]".into() };
    if !(first.is_alphabetic() || first == '_') || chars.any(|c| !(c.is_alphabetic() || c.is_ascii_digit() || c == '_')) {
        format!("[{}]", quote_lua(k))
    } else { k.to_owned() }
}

fn format_lua_val(v: &str) -> String {
    let trimmed = v.trim();
    match trimmed { "true" | "on" | "yes" => return "true".into(), "false" | "off" | "no" => return "false".into(), _ => {} }
    if let Ok(n) = trimmed.parse::<i64>() { return n.to_string(); }
    if trimmed.contains('.') {
        if let Ok(f) = trimmed.parse::<f64>() {
            if f.is_finite() { return fixed_shortest(f); }
        }
    }
    quote_lua(v)
}

fn parse_ws_win(arg: &str) -> (String, String) {
    match arg.split_once(',') {
        Some((ws, win)) => (ws.trim().into(), win.trim().into()),
        None => (arg.trim().into(), String::new()),
    }
}

fn parse_resize_active(arg: &str) -> String {
    let p: Vec<_> = arg.split_whitespace().collect();
    if p.len() >= 3 && p[0] == "exact" { format!("hl.dsp.window.resize({{ x = {}, y = {} }})", p[1], p[2]) }
    else if p.len() >= 2 { format!("hl.dsp.window.resize({{ x = {}, y = {}, relative = true }})", p[0], p[1]) }
    else { "hl.dsp.window.resize()".into() }
}

fn parse_move_window_pixel(arg: &str) -> String {
    let (main, win) = match arg.split_once(',') { Some((m,w)) => (m.trim(), w.trim()), None => (arg, "") };
    let p: Vec<_> = main.split_whitespace().collect();
    let (x, y) = if p.len() >= 3 && p[0] == "exact" { (p[1], p[2]) } else if p.len() >= 2 { (p[0], p[1]) } else { ("", "") };
    if !x.is_empty() && !y.is_empty() {
        if !win.is_empty() { format!("hl.dsp.window.move({{ x = {x}, y = {y}, window = {} }})", quote_lua(win)) }
        else { format!("hl.dsp.window.move({{ x = {x}, y = {y} }})") }
    } else if !win.is_empty() { format!("hl.dsp.window.move({{ window = {} }})", quote_lua(win)) }
    else { "hl.dsp.window.move()".into() }
}

/// Translates a legacy Hyprland dispatch name and arguments to the shipped Lua dialect.
pub fn dispatch_to_lua(name: &str, args: &[&str]) -> String {
    let arg_str = args.join(" ").trim().to_owned();
    if name.starts_with("hl.") { return if arg_str.is_empty() { name.into() } else { format!("{name} {arg_str}") }; }
    match name {
        "workspace" => format!("hl.dsp.focus({{ workspace = {} }})", quote_lua(&arg_str)),
        "movetoworkspace" | "movetoworkspacesilent" => {
            let (ws, win) = parse_ws_win(&arg_str);
            let silent = name == "movetoworkspacesilent";
            if win.is_empty() {
                if silent { format!("hl.dsp.window.move({{ workspace = {}, follow = false }})", quote_lua(&ws)) }
                else { format!("hl.dsp.window.move({{ workspace = {} }})", quote_lua(&ws)) }
            } else if silent { format!("hl.dsp.window.move({{ workspace = {}, follow = false, window = {} }})", quote_lua(&ws), quote_lua(&win)) }
            else { format!("hl.dsp.window.move({{ workspace = {}, window = {} }})", quote_lua(&ws), quote_lua(&win)) }
        }
        "focuswindow" => format!("hl.dsp.focus({{ window = {} }})", quote_lua(&arg_str)),
        "closewindow" => if arg_str.is_empty() { "hl.dsp.window.close()".into() } else { format!("hl.dsp.window.close({{ window = {} }})", quote_lua(&arg_str)) },
        "killactive" => "hl.dsp.window.close()".into(),
        "pin" => if arg_str.is_empty() { "hl.dsp.window.pin()".into() } else { format!("hl.dsp.window.pin({{ window = {} }})", quote_lua(&arg_str)) },
        "togglefloating" => {
            if arg_str.is_empty() { "hl.dsp.window.float()".into() }
            else if ["enable", "disable", "toggle"].contains(&arg_str.as_str()) { format!("hl.dsp.window.float({{ action = {} }})", quote_lua(&arg_str)) }
            else if arg_str.starts_with("address:") { format!("hl.dsp.window.float({{ window = {} }})", quote_lua(&arg_str)) }
            else { let p: Vec<_> = arg_str.split(',').collect(); if p.len() == 2 { format!("hl.dsp.window.float({{ action = {}, window = {} }})", quote_lua(p[0]), quote_lua(p[1])) } else { format!("hl.dsp.window.float({{ window = {} }})", quote_lua(&arg_str)) } }
        }
        "movewindowpixel" => parse_move_window_pixel(&arg_str),
        "resizeactive" => parse_resize_active(&arg_str),
        "centerwindow" => "hl.dsp.window.center()".into(),
        "bringactivetotop" => "hl.dsp.window.bring_to_top()".into(),
        "cyclenext" => if arg_str.trim() == "prev" { "hl.dsp.window.cycle_next({ next = false })".into() } else { "hl.dsp.window.cycle_next()".into() },
        "exec" => format!("hl.dsp.exec_cmd({})", quote_lua(&arg_str)),
        "global" => format!("hl.dsp.global({})", quote_lua(&arg_str)),
        "submap" => format!("hl.dsp.submap({})", quote_lua(&arg_str)),
        "dpms" => { let p: Vec<_> = arg_str.split_whitespace().collect(); match p.as_slice() { [a,b,..] => format!("hl.dsp.dpms({{ action = {}, monitor = {} }})", quote_lua(a), quote_lua(b)), [a] => format!("hl.dsp.dpms({{ action = {} }})", quote_lua(a)), _ => "hl.dsp.dpms()".into() } },
        "fullscreen" => match arg_str.as_str() { "1" | "maximized" => "hl.dsp.window.fullscreen({ mode = \"1\" })".into(), "0" | "fullscreen" | "" => "hl.dsp.window.fullscreen()".into(), _ => format!("hl.dsp.window.fullscreen({{ mode = {} }})", quote_lua(&arg_str)) },
        "exit" => "hl.dsp.exit()".into(),
        "togglespecialworkspace" => if arg_str.is_empty() { "hl.dsp.workspace.toggle_special()".into() } else { format!("hl.dsp.workspace.toggle_special({})", quote_lua(&arg_str)) },
        "moveworkspacetomonitor" => { let p: Vec<_> = arg_str.split_whitespace().collect(); match p.as_slice() { [ws,mon,..] => format!("hl.dsp.workspace.move({{ workspace = {}, monitor = {} }})", quote_lua(ws), quote_lua(mon)), [mon] => format!("hl.dsp.workspace.move({{ monitor = {} }})", quote_lua(mon)), _ => "hl.dsp.workspace.move()".into() } },
        _ => if arg_str.is_empty() { format!("hl.dsp.{name}()") } else { format!("hl.dsp.{name}({})", quote_lua(&arg_str)) },
    }
}

/// Translates a legacy `hyprctl keyword` pair to a Hyprland Lua expression.
pub fn keyword_to_lua(key: &str, value: &str) -> String {
    if key == "workspace" { if let Some((ws, layout)) = value.split_once(",layout:") { return format!("hl.workspace_rule({{ workspace = {}, layout = {} }})", quote_lua(ws.trim()), quote_lua(layout.trim())); } }
    if key == "monitor" {
        let p: Vec<_> = value.split(',').collect();
        if p.len() >= 2 && p[1].trim() == "disable" { return format!("hl.monitor({{ output = {}, disabled = true }})", quote_lua(p[0].trim())); }
        if p.len() >= 4 { return format!("hl.monitor({{ output = {}, mode = {}, position = {}, scale = {} }})", quote_lua(p[0].trim()), quote_lua(p[1].trim()), quote_lua(p[2].trim()), quote_lua(p[3].trim())); }
    }
    let sections: Vec<_> = key.split(':').collect();
    let mut out = String::from("hl.config({ ");
    for (i, sec) in sections.iter().enumerate() { if i > 0 { out.push_str("{ "); } out.push_str(&format_lua_key(sec)); out.push_str(" = "); }
    out.push_str(&format_lua_val(value));
    for _ in sections.iter().rev() { out.push_str(" }"); }
    out.push(')');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dispatch_cases() {
        let cases = [
            ("workspace", vec!["3"], r#"hl.dsp.focus({ workspace = "3" })"#),
            ("workspace", vec!["r+1"], r#"hl.dsp.focus({ workspace = "r+1" })"#),
            ("movetoworkspace", vec!["3,address:0xdeadbeef"], r#"hl.dsp.window.move({ workspace = "3", window = "address:0xdeadbeef" })"#),
            ("movetoworkspacesilent", vec!["5,address:0xdeadbeef"], r#"hl.dsp.window.move({ workspace = "5", follow = false, window = "address:0xdeadbeef" })"#),
            ("focuswindow", vec![r#"title:Alice's "Notes""#], r#"hl.dsp.focus({ window = "title:Alice's \"Notes\"" })"#),
            ("closewindow", vec![], "hl.dsp.window.close()"), ("killactive", vec![], "hl.dsp.window.close()"),
            ("togglefloating", vec!["enable"], r#"hl.dsp.window.float({ action = "enable" })"#),
            ("movewindowpixel", vec!["exact 100 200,address:0xdeadbeef"], r#"hl.dsp.window.move({ x = 100, y = 200, window = "address:0xdeadbeef" })"#),
            ("resizeactive", vec!["10 -10"], "hl.dsp.window.resize({ x = 10, y = -10, relative = true })"),
            ("cyclenext", vec!["prev"], "hl.dsp.window.cycle_next({ next = false })"), ("exec", vec!["kitty"], r#"hl.dsp.exec_cmd("kitty")"#),
            ("dpms", vec!["off", "eDP-2"], r#"hl.dsp.dpms({ action = "off", monitor = "eDP-2" })"#),
            ("fullscreen", vec!["1"], "hl.dsp.window.fullscreen({ mode = \"1\" })"),
            ("togglespecialworkspace", vec!["sharebar"], r#"hl.dsp.workspace.toggle_special("sharebar")"#),
            ("moveworkspacetomonitor", vec!["9", "eDP-2"], r#"hl.dsp.workspace.move({ workspace = "9", monitor = "eDP-2" })"#),
        ];
        for (name,args,want) in cases { assert_eq!(dispatch_to_lua(name, &args), want, "{name} {args:?}"); }
    }
    #[test]
    fn dispatch_edge_cases() {
        let cases: &[(&str, &[&str], &str)] = &[
            ("workspace", &["name:foo"], r#"hl.dsp.focus({ workspace = "name:foo" })"#),
            ("workspace", &["special:x"], r#"hl.dsp.focus({ workspace = "special:x" })"#),
            ("movetoworkspace", &["3"], r#"hl.dsp.window.move({ workspace = "3" })"#),
            ("movetoworkspacesilent", &["5"], r#"hl.dsp.window.move({ workspace = "5", follow = false })"#),
            ("focuswindow", &["address:0xdeadbeef"], r#"hl.dsp.focus({ window = "address:0xdeadbeef" })"#),
            ("closewindow", &["address:x"], r#"hl.dsp.window.close({ window = "address:x" })"#),
            ("pin", &[], "hl.dsp.window.pin()"),
            ("pin", &["address:x"], r#"hl.dsp.window.pin({ window = "address:x" })"#),
            ("togglefloating", &[], "hl.dsp.window.float()"),
            ("togglefloating", &["disable"], r#"hl.dsp.window.float({ action = "disable" })"#),
            ("togglefloating", &["toggle,address:x"], r#"hl.dsp.window.float({ action = "toggle", window = "address:x" })"#),
            ("togglefloating", &["address:x"], r#"hl.dsp.window.float({ window = "address:x" })"#),
            ("movewindowpixel", &["10 20"], "hl.dsp.window.move({ x = 10, y = 20 })"),
            ("movewindowpixel", &["address:x"], "hl.dsp.window.move()"),
            ("movewindowpixel", &[",address:x"], r#"hl.dsp.window.move({ window = "address:x" })"#),
            ("movewindowpixel", &[], "hl.dsp.window.move()"),
            ("resizeactive", &["exact 1 2"], "hl.dsp.window.resize({ x = 1, y = 2 })"),
            ("resizeactive", &[], "hl.dsp.window.resize()"),
            ("centerwindow", &[], "hl.dsp.window.center()"),
            ("bringactivetotop", &[], "hl.dsp.window.bring_to_top()"),
            ("cyclenext", &[], "hl.dsp.window.cycle_next()"),
            ("global", &["quickshell:toggle"], r#"hl.dsp.global("quickshell:toggle")"#),
            ("submap", &["reset"], r#"hl.dsp.submap("reset")"#),
            ("dpms", &[], "hl.dsp.dpms()"),
            ("dpms", &["on"], r#"hl.dsp.dpms({ action = "on" })"#),
            ("fullscreen", &["0"], "hl.dsp.window.fullscreen()"),
            ("fullscreen", &["maximized"], "hl.dsp.window.fullscreen({ mode = \"1\" })"),
            ("fullscreen", &["other"], r#"hl.dsp.window.fullscreen({ mode = "other" })"#),
            ("exit", &[], "hl.dsp.exit()"),
            ("togglespecialworkspace", &[], "hl.dsp.workspace.toggle_special()"),
            ("moveworkspacetomonitor", &["9"], r#"hl.dsp.workspace.move({ monitor = "9" })"#),
            ("moveworkspacetomonitor", &[], "hl.dsp.workspace.move()"),
            ("unknown", &["x"], r#"hl.dsp.unknown("x")"#),
            ("unknown", &[], "hl.dsp.unknown()"),
            ("hl.dsp.foo", &["1"], "hl.dsp.foo 1"),
            ("hl.dsp.foo", &[], "hl.dsp.foo"),
        ];
        for (name, args, want) in cases { assert_eq!(dispatch_to_lua(name, args), *want, "{name} {args:?}"); }
    }

    #[test]
    fn keyword_cases() {
        for (key,val,want) in [
            ("misc:disable_autoreload","true","hl.config({ misc = { disable_autoreload = true } })"),
            ("general:gaps_in","5","hl.config({ general = { gaps_in = 5 } })"),
            ("decoration:screen_shader","/path/to/shader.glsl",r#"hl.config({ decoration = { screen_shader = "/path/to/shader.glsl" } })"#),
            ("general:col.active_border","rgb(f3701e)",r#"hl.config({ general = { ["col.active_border"] = "rgb(f3701e)" } })"#),
            ("workspace","9,layout:master",r#"hl.workspace_rule({ workspace = "9", layout = "master" })"#),
            ("monitor","DP-1,disable",r#"hl.monitor({ output = "DP-1", disabled = true })"#),
            ("monitor","DP-1,2560x1440@143.91,1920x0,1.25",r#"hl.monitor({ output = "DP-1", mode = "2560x1440@143.91", position = "1920x0", scale = "1.25" })"#),
        ] { assert_eq!(keyword_to_lua(key,val), want); }
    }
    #[test]
    fn keyword_scalar_and_key_formatting_edges() {
        for (v, want) in [(" yes ","true"),("off","false"),("-42","-42"),("+7","7"),("1.25","1.25"),("-0.0","-0"),("not-a-number",r#""not-a-number""#)] {
            assert_eq!(format_lua_val(v), want);
        }
        assert_eq!(format_lua_key(""), r#"[""]"#);
        assert_eq!(format_lua_key("1abc"), r#"["1abc"]"#);
        assert_eq!(format_lua_key("col.active"), r#"["col.active"]"#);
        assert_eq!(format_lua_key("éclair"), "éclair");
        assert_eq!(keyword_to_lua("monitor", "DP-1,disable,extra"), r#"hl.monitor({ output = "DP-1", disabled = true })"#);
        assert_eq!(keyword_to_lua("monitor", "DP-1,mode,pos,scale,extra"), r#"hl.monitor({ output = "DP-1", mode = "mode", position = "pos", scale = "scale" })"#);
        assert_eq!(keyword_to_lua("x:y:z", "value"), r#"hl.config({ x = { y = { z = "value" } } })"#);
    }

    #[test] fn quote_escapes() { assert_eq!(quote_lua("a\n\"b"), r#""a\n\"b""#); }
}
