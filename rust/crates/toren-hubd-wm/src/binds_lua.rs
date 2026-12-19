use crate::binds::chord_key;
use crate::binds_gen::ConfBind;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use toren_hypr::{dispatch_to_lua, quote_lua};

#[derive(Clone, Debug, Default)]
pub struct LuaBind {
    pub expr: String,
    pub opts: String,
}

/// The binds.lua beside the packaged configuration.
pub fn packaged_binds_lua_path() -> PathBuf {
    crate::binds_gen::packaged_config_path()
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("binds.lua")
}

/// Reads every top-level hl.bind("CHORD", ACTION[, OPTS]) call of a binds.lua.
pub fn parse_lua_binds(path: impl AsRef<std::path::Path>) -> HashMap<String, Vec<LuaBind>> {
    let mut out: HashMap<String, Vec<LuaBind>> = HashMap::new();
    let Ok(data) = fs::read(path) else {
        return out;
    };
    let src = String::from_utf8_lossy(&data);
    let src = src.as_ref();
    let mut i = 0;
    loop {
        let Some(j) = src[i..].find("hl.bind(") else {
            break;
        };
        let start = i + j;
        if start > 0 && src.as_bytes()[start - 1] != b'\n' {
            i = start + "hl.bind(".len();
            continue;
        }
        let (args, end) = call_args(src, start + "hl.bind(".len());
        i = end;
        if args.len() < 2 {
            continue;
        }
        let chord = args[0].trim();
        if chord.len() < 2 || !chord.starts_with('"') || !chord.ends_with('"') {
            continue;
        }
        let mut b = LuaBind {
            expr: args[1].trim().to_string(),
            opts: String::new(),
        };
        if args.len() > 2 {
            b.opts = args[2].trim().to_string();
        }
        let k = chord_key(&chord[1..chord.len() - 1]);
        out.entry(k).or_default().push(b);
    }
    out
}

/// Splits the argument list that starts at src[from] on its top-level commas.
pub fn call_args(src: &str, from: usize) -> (Vec<String>, usize) {
    let bytes = src.as_bytes();
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut last = from;
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'-' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
            }
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => {
                if depth == 0 {
                    args.push(src[last..i].to_string());
                    return (args, i + 1);
                }
                depth -= 1;
            }
            b',' if depth == 0 => {
                args.push(src[last..i].to_string());
                last = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    (Vec::new(), src.len())
}

/// A hyprlang bind's action in the Lua form.
pub fn conf_bind_lua(cb: &ConfBind) -> LuaBind {
    let (disp, args) = match cb.rest.split_once(',') {
        Some((d, a)) => (d, a),
        None => (cb.rest.as_str(), ""),
    };
    let disp = disp.trim();
    let args = args.trim();
    let expr = if args.is_empty() {
        dispatch_to_lua(disp, &[])
    } else {
        dispatch_to_lua(disp, &[args])
    };
    let mut b = LuaBind {
        expr,
        opts: String::new(),
    };
    let mut opts = Vec::new();
    for (flag, name) in [('r', "release"), ('l', "locked"), ('e', "repeating")] {
        if cb.flags.contains(flag) {
            opts.push(format!("{name} = true"));
        }
    }
    if !opts.is_empty() {
        b.opts = format!("{{ {} }}", opts.join(", "));
    }
    b
}

pub fn write_lua_bind(b: &mut String, chord: &str, lb: &LuaBind) {
    if !lb.opts.is_empty() {
        b.push_str(&format!(
            "hl.bind({}, {}, {})\n",
            quote_lua(chord),
            lb.expr,
            lb.opts
        ));
        return;
    }
    b.push_str(&format!("hl.bind({}, {})\n", quote_lua(chord), lb.expr));
}
