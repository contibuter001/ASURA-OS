//! Fastfetch JSONC editor, logo import, and 1-bit dither bake.

use crate::error::{err, Result};
use crate::util::{atomic_write, config_home, file_exists, look_path, print_json, write_stdout};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const FF_TAN: &str = "143;135;112";
const FF_BRIGHT: &str = "243;237;225";
const FF_DIM: &str = "58;46;36";
const FF_ACCENT: &str = "230;230;230";
const FF_DITHER_SUFFIX: &str = ".1bit.png";
const FF_BONE: [u8; 4] = [0xe8, 0xd8, 0xc9, 0xff];
const FF_BAYER4: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

fn ff_ansi_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("\u{1b}\\[[0-9;]*m").unwrap())
}
fn ff_tan_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!("\u{1b}\\[38;2;{}m(.*?)\u{1b}\\[0m", regex::escape(FF_TAN))).unwrap())
}
fn ff_label_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            "\u{1b}\\[1;38;2;{}m(.*?)\u{1b}\\[0m",
            regex::escape(FF_BRIGHT)
        ))
        .unwrap()
    })
}
fn ff_keys_color() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:38;2;)?([0-9]+;[0-9]+;[0-9]+)").unwrap())
}

pub fn fastfetch_dir() -> PathBuf {
    config_home().join("fastfetch")
}
pub fn fastfetch_config_path() -> PathBuf {
    fastfetch_dir().join("config.jsonc")
}

pub fn strip_jsonc(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut in_str = false;
    let mut esc = false;
    let mut in_line = false;
    let mut in_block = false;
    let mut skip = false;
    for i in 0..b.len() {
        if skip {
            skip = false;
            continue;
        }
        let c = b[i];
        let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
        if in_line {
            if c == b'\n' {
                in_line = false;
                out.push(c);
            }
        } else if in_block {
            if c == b'*' && next == b'/' {
                in_block = false;
                skip = true;
            }
        } else if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
            out.push(c);
        } else if c == b'/' && next == b'/' {
            in_line = true;
            skip = true;
        } else if c == b'/' && next == b'*' {
            in_block = true;
            skip = true;
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FfLogo {
    pub kind: String,
    #[serde(default)]
    pub source: String,
    pub width: i32,
    pub height: i32,
    pub padding: i32,
    #[serde(rename = "paddingRight")]
    pub padding_right: i32,
    #[serde(rename = "paddingTop")]
    pub padding_top: i32,
    #[serde(default)]
    pub dither: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FfRow {
    pub kind: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub module: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FfModel {
    pub logo: FfLogo,
    pub accent: String,
    pub rows: Vec<FfRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<Value>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub schema: String,
}

pub fn run_fastfetch(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err(
            "fastfetch needs get|save|reset|preview|import-logo|remove-logo|dither-logo",
        ));
    }
    match args[0].as_str() {
        "get" => print_json(&load_fastfetch()?),
        "save" => {
            if args.len() < 2 {
                return Err(err("fastfetch save needs a JSON argument"));
            }
            let m: FfModel = serde_json::from_str(&args[1])?;
            let b = build_fastfetch(&m)?;
            atomic_write(fastfetch_config_path(), &b, 0o644)
        }
        "preview" => {
            if args.len() < 2 {
                return Err(err("fastfetch preview needs a JSON argument"));
            }
            let m: FfModel = serde_json::from_str(&args[1])?;
            preview_fastfetch(&m)
        }
        "import-logo" => {
            if args.len() < 2 {
                return Err(err("fastfetch import-logo needs a path"));
            }
            let p = import_fastfetch_logo(&args[1])?;
            write_stdout(format!("{p}\n").as_bytes());
            Ok(())
        }
        "remove-logo" => {
            let removed = remove_fastfetch_logo()?;
            if !removed.is_empty() {
                write_stdout(format!("{removed}\n").as_bytes());
            }
            Ok(())
        }
        "dither-logo" => {
            if args.len() < 3 {
                return Err(err("fastfetch dither-logo needs <on|off> and a source path"));
            }
            let p = dither_fastfetch_logo(&args[1], &args[2])?;
            write_stdout(format!("{p}\n").as_bytes());
            Ok(())
        }
        "reset" => {
            let b = build_fastfetch(&default_fastfetch_model())?;
            atomic_write(fastfetch_config_path(), &b, 0o644)
        }
        other => Err(err(format!("unknown fastfetch subcommand: {other}"))),
    }
}

pub fn load_fastfetch() -> Result<FfModel> {
    let Ok(raw) = fs::read(fastfetch_config_path()) else {
        return Ok(default_fastfetch_model());
    };
    let stripped = strip_jsonc(&raw);
    let doc: Value = serde_json::from_slice(&stripped).map_err(|e| err(format!("parse config.jsonc: {e}")))?;
    let schema = doc
        .get("$schema")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let display = doc.get("display").cloned();
    let logo = ff_normalize_logo(doc.get("logo"));
    let accent = ff_display_accent(display.as_ref());
    let mut rows = Vec::new();
    if let Some(Value::Array(mods)) = doc.get("modules") {
        for rm in mods {
            rows.push(ff_normalize_module(rm));
        }
    }
    Ok(FfModel {
        logo,
        accent,
        rows,
        display,
        schema,
    })
}

fn json_num(v: &Value) -> Option<i32> {
    v.as_i64()
        .map(|n| n as i32)
        .or_else(|| v.as_f64().map(|n| n as i32))
}

fn ff_normalize_logo(l: Option<&Value>) -> FfLogo {
    let mut out = FfLogo {
        kind: "none".into(),
        width: 28,
        height: 14,
        padding: 3,
        padding_right: 5,
        padding_top: 5,
        ..Default::default()
    };
    let Some(Value::Object(map)) = l else {
        return out;
    };
    let t = map.get("type").and_then(|v| v.as_str()).unwrap_or("");
    out.kind = match t {
        "kitty" | "kitty-direct" | "kitty-icat" | "chafa" | "sixel" | "iterm" | "raw" => "image",
        "file" | "file-raw" | "data" | "data-raw" => "ascii",
        "builtin" | "small" => "builtin",
        _ => "none",
    }
    .into();
    if let Some(s) = map.get("source").and_then(|v| v.as_str()) {
        out.source = s.to_string();
    }
    if out.kind == "ascii" && is_shipped_toren_logo(&out.source) {
        out.kind = "builtin".into();
    }
    if let Some(w) = map.get("width").and_then(json_num) {
        out.width = w;
    }
    if let Some(h) = map.get("height").and_then(json_num) {
        out.height = h;
    }
    match map.get("padding") {
        Some(Value::Number(_)) => {
            if let Some(p) = map.get("padding").and_then(json_num) {
                out.padding = p;
            }
        }
        Some(Value::Object(p)) => {
            if let Some(v) = p.get("left").and_then(json_num) {
                out.padding = v;
            }
            if let Some(v) = p.get("right").and_then(json_num) {
                out.padding_right = v;
            }
            if let Some(v) = p.get("top").and_then(json_num) {
                out.padding_top = v;
            }
        }
        _ => {}
    }
    out.dither = ff_is_dithered(&out.source);
    out
}

fn ff_normalize_module(rm: &Value) -> FfRow {
    if let Some(s) = rm.as_str() {
        return FfRow {
            kind: "break".into(),
            enabled: true,
            label: "Spacer".into(),
            raw: Some(Value::String(s.to_string())),
            ..Default::default()
        };
    }
    let obj_type = rm.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let key = rm.get("key").and_then(|v| v.as_str()).unwrap_or("");
    let format = rm.get("format").and_then(|v| v.as_str()).unwrap_or("");
    match obj_type {
        "title" => FfRow {
            kind: "title".into(),
            enabled: true,
            label: "Host / user".into(),
            raw: Some(rm.clone()),
            ..Default::default()
        },
        "custom" => {
            if ff_strip_ansi(format).contains('─') {
                FfRow {
                    kind: "header".into(),
                    enabled: true,
                    text: ff_header_label(format),
                    label: "Section header".into(),
                    raw: Some(rm.clone()),
                    ..Default::default()
                }
            } else {
                FfRow {
                    kind: "tagline".into(),
                    enabled: true,
                    text: ff_tagline_text(format),
                    label: "Tagline".into(),
                    raw: Some(rm.clone()),
                    ..Default::default()
                }
            }
        }
        "colors" => FfRow {
            kind: "colors".into(),
            enabled: true,
            label: "Colour swatches".into(),
            raw: Some(rm.clone()),
            ..Default::default()
        },
        _ => {
            let label = if key.is_empty() {
                ff_title_case(obj_type)
            } else {
                key.to_string()
            };
            FfRow {
                kind: "module".into(),
                enabled: true,
                module: obj_type.to_string(),
                key: key.to_string(),
                label,
                raw: Some(rm.clone()),
                ..Default::default()
            }
        }
    }
}

fn ff_strip_ansi(s: &str) -> String {
    ff_ansi_re().replace_all(s, "").into_owned()
}

fn ff_tagline_text(format: &str) -> String {
    if let Some(c) = ff_tan_re().captures(format) {
        return c[1].to_string();
    }
    ff_strip_ansi(format)
        .trim()
        .trim_start_matches('■')
        .trim()
        .to_string()
}

fn ff_header_label(format: &str) -> String {
    if let Some(c) = ff_label_re().captures(format) {
        return c[1].to_string();
    }
    ff_strip_ansi(format).trim_matches(|c| c == '─' || c == ' ').to_string()
}

fn ff_display_accent(display: Option<&Value>) -> String {
    let Some(d) = display else {
        return FF_ACCENT.into();
    };
    let color = d.get("color");
    let keys = match color {
        Some(Value::Object(c)) => c.get("keys").and_then(|v| v.as_str()).unwrap_or(""),
        Some(Value::String(s)) => s.as_str(),
        _ => "",
    };
    if let Some(c) = ff_keys_color().captures(keys) {
        return c[1].to_string();
    }
    FF_ACCENT.into()
}

pub fn build_fastfetch(m: &FfModel) -> Result<Vec<u8>> {
    let mut accent = m.accent.clone();
    if ff_keys_color().captures(&accent).is_none() {
        accent = FF_ACCENT.into();
    }
    let mut mods = Vec::new();
    for r in &m.rows {
        if !r.enabled {
            continue;
        }
        if let Some(rm) = ff_build_row(r, &accent)? {
            mods.push(rm);
        }
    }
    let out = json!({
        "$schema": if m.schema.is_empty() { Value::Null } else { Value::String(m.schema.clone()) },
        "logo": ff_build_logo(&m.logo),
        "display": ff_apply_accent_to_display(m.display.as_ref(), &accent),
        "modules": mods,
    });
    let mut v = out;
    if m.schema.is_empty() {
        if let Some(obj) = v.as_object_mut() {
            obj.remove("$schema");
        }
    }
    let mut b = serde_json::to_vec_pretty(&v)?;
    b.push(b'\n');
    Ok(b)
}

fn ff_apply_accent_to_display(display: Option<&Value>, accent: &str) -> Value {
    let mut d = match display {
        Some(Value::Object(m)) => m.clone(),
        _ => serde_json::Map::new(),
    };
    let mut color = match d.get("color") {
        Some(Value::Object(c)) => c.clone(),
        _ => serde_json::Map::new(),
    };
    color.insert("keys".into(), Value::String(format!("38;2;{accent}")));
    d.insert("color".into(), Value::Object(color));
    Value::Object(d)
}

fn ff_build_logo(l: &FfLogo) -> Value {
    let mut out = serde_json::Map::new();
    match l.kind.as_str() {
        "image" => {
            out.insert("type".into(), json!("kitty"));
            if !l.source.is_empty() {
                out.insert("source".into(), json!(l.source));
            }
            out.insert("width".into(), json!(l.width));
            out.insert("height".into(), json!(l.height));
        }
        "ascii" => {
            out.insert("type".into(), json!("file"));
            if !l.source.is_empty() {
                out.insert("source".into(), json!(l.source));
            }
            out.insert("width".into(), json!(l.width));
            out.insert("height".into(), json!(l.height));
        }
        "builtin" => {
            let src = toren_builtin_logo_source();
            if !src.is_empty() {
                if src.ends_with(".txt") {
                    out.insert("type".into(), json!("file"));
                } else {
                    out.insert("type".into(), json!("kitty"));
                }
                out.insert("source".into(), json!(src));
            } else {
                out.insert("type".into(), json!("builtin"));
            }
        }
        _ => {
            out.insert("type".into(), json!("none"));
        }
    }
    if out.get("type").and_then(|v| v.as_str()) != Some("none")
        && out.get("type").and_then(|v| v.as_str()) != Some("builtin")
        || l.kind == "builtin" && out.get("source").is_some()
    {
        if l.kind != "builtin" || !toren_builtin_logo_source().is_empty() {
            if out.get("type").and_then(|v| v.as_str()) != Some("none") {
                out.insert(
                    "padding".into(),
                    json!({"top": l.padding_top, "right": l.padding_right, "left": l.padding}),
                );
            }
        }
    }
    if l.kind == "image" || l.kind == "ascii" {
        out.insert("width".into(), json!(l.width));
        out.insert("height".into(), json!(l.height));
    }
    Value::Object(out)
}

fn ff_build_row(r: &FfRow, accent: &str) -> Result<Option<Value>> {
    match r.kind.as_str() {
        "break" => {
            if let Some(raw) = &r.raw {
                Ok(Some(raw.clone()))
            } else {
                Ok(Some(Value::String("break".into())))
            }
        }
        "tagline" => Ok(Some(ff_custom_module(&ff_tagline_format(accent, &r.text)))),
        "header" => Ok(Some(ff_custom_module(&ff_header_format(accent, &r.text)))),
        "module" => {
            let mut obj = match &r.raw {
                Some(Value::Object(m)) => m.clone(),
                _ => serde_json::Map::new(),
            };
            if obj.get("type").is_none() {
                obj.insert("type".into(), json!(r.module));
            }
            if !r.key.is_empty() {
                obj.insert("key".into(), json!(r.key));
            }
            Ok(Some(Value::Object(obj)))
        }
        _ => Ok(r.raw.clone()),
    }
}

fn ff_custom_module(format: &str) -> Value {
    json!({"type": "custom", "format": format})
}

pub fn ff_tagline_format(accent: &str, text: &str) -> String {
    format!("\u{1b}[38;2;{accent}m■\u{1b}[0m \u{1b}[38;2;{FF_TAN}m{text}\u{1b}[0m")
}

fn ff_header_format(accent: &str, label: &str) -> String {
    let mut n = 32i32 - label.chars().count() as i32;
    if n < 4 {
        n = 4;
    }
    let rule = "─".repeat(n as usize);
    format!("\u{1b}[38;2;{accent}m──\u{1b}[0m \u{1b}[1;38;2;{FF_BRIGHT}m{label}\u{1b}[0m \u{1b}[38;2;{FF_DIM}m{rule}\u{1b}[0m")
}

fn preview_fastfetch(m: &FfModel) -> Result<()> {
    let b = build_fastfetch(m)?;
    let tmp = std::env::temp_dir().join(format!(
        "toren-ff-{}-{}.jsonc",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::write(&tmp, &b)?;
    if look_path("fastfetch").is_some() {
        if let Ok(out) = Command::new("fastfetch")
            .args([
                "--config",
                tmp.to_str().unwrap_or(""),
                "--logo",
                "none",
                "--pipe",
                "false",
            ])
            .output()
        {
            write_stdout(&out.stdout);
        }
    }
    let _ = fs::remove_file(&tmp);
    Ok(())
}

pub fn import_fastfetch_logo(src: &str) -> Result<String> {
    let src = ff_expand_tilde(src.strip_prefix("file://").unwrap_or(src));
    if !file_exists(&src) {
        return Err(err(format!("logo not found: {src}")));
    }
    let dir = fastfetch_dir();
    fs::create_dir_all(&dir)?;
    if Path::new(&src)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.eq_ignore_ascii_case("svg"))
        .unwrap_or(false)
    {
        let out = dir.join("toren-logo.png");
        ff_rasterize_svg(&src, out.to_str().unwrap())?;
        return Ok(out.to_string_lossy().into_owned());
    }
    let ext = Path::new(&src)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let dst = dir.join(format!("toren-logo.{ext}"));
    ff_copy_file(&src, dst.to_str().unwrap())?;
    Ok(dst.to_string_lossy().into_owned())
}

fn ff_is_dithered(source: &str) -> bool {
    source.ends_with(FF_DITHER_SUFFIX)
}

pub fn dither_fastfetch_logo(mode: &str, source: &str) -> Result<String> {
    match mode {
        "on" => {
            if ff_is_dithered(source) {
                return Ok(source.to_string());
            }
            let expanded = ff_expand_tilde(source);
            ff_bake_dither(&expanded, &format!("{expanded}{FF_DITHER_SUFFIX}"))?;
            Ok(format!("{source}{FF_DITHER_SUFFIX}"))
        }
        "off" => Ok(source.trim_end_matches(FF_DITHER_SUFFIX).to_string()),
        other => Err(err(format!("dither-logo mode must be on or off, got {other:?}"))),
    }
}

fn ff_bake_dither(src: &str, dst: &str) -> Result<()> {
    let bytes = fs::read(src).map_err(|_| err(format!("emblem not found: {src}")))?;
    let img = decode_png(&bytes).map_err(|e| err(format!("cannot read emblem image {src}: {e}")))?;
    let mut indices = vec![0u8; img.w * img.h];
    for y in 0..img.h {
        for x in 0..img.w {
            let i = (y * img.w + x) * 4;
            let a = img.px[i + 3];
            if a == 0 {
                continue;
            }
            let r = img.px[i] as u32;
            let g = img.px[i + 1] as u32;
            let b = img.px[i + 2] as u32;
            let luma = (299 * r + 587 * g + 114 * b) / 1000;
            let thr = (FF_BAYER4[y & 3][x & 3] * 2 + 1) * 255 / 32;
            if luma > thr {
                indices[y * img.w + x] = 1;
            }
        }
    }
    let png = encode_paletted_1bit(img.w, img.h, &indices)?;
    fs::write(dst, png)?;
    Ok(())
}

fn remove_fastfetch_logo() -> Result<String> {
    let dir = fastfetch_dir();
    let mut removed = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("toren-logo.") {
                let p = e.path();
                if p.parent() == Some(dir.as_path()) {
                    let _ = fs::remove_file(&p);
                    removed.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    if removed.is_empty() {
        return Ok(String::new());
    }
    ff_repoint_after_removal(&dir, &removed);
    Ok(removed.join("\n"))
}

pub fn apply_fastfetch_emblem(src: &str) -> Result<String> {
    let p = import_fastfetch_logo(src)?;
    let mut m = load_fastfetch().unwrap_or_else(|_| default_fastfetch_model());
    m.logo.kind = "image".into();
    m.logo.source = p.clone();
    m.logo.dither = false;
    let b = build_fastfetch(&m)?;
    atomic_write(fastfetch_config_path(), &b, 0o644)?;
    Ok(p)
}

pub fn fastfetch_on_shipped_emblem() -> bool {
    let Ok(m) = load_fastfetch() else {
        return true;
    };
    if m.logo.kind != "image" || m.logo.source.is_empty() {
        return true;
    }
    Path::new(&ff_expand_tilde(&m.logo.source))
        .file_name()
        .and_then(|s| s.to_str())
        == Some("fastfetch-emblem.png")
}

fn ff_repoint_after_removal(dir: &Path, removed: &[String]) {
    let Ok(mut m) = load_fastfetch() else {
        return;
    };
    let src = ff_expand_tilde(&m.logo.source);
    if !removed.iter().any(|r| r == &src) {
        return;
    }
    let shipped = dir.join("fastfetch-emblem.png");
    if file_exists(&shipped) {
        m.logo.kind = "image".into();
        m.logo.source = shipped.to_string_lossy().into_owned();
    } else {
        m.logo.kind = "builtin".into();
        m.logo.source.clear();
    }
    m.logo.dither = false;
    if let Ok(b) = build_fastfetch(&m) {
        let _ = atomic_write(fastfetch_config_path(), &b, 0o644);
    }
}

fn ff_rasterize_svg(src: &str, out: &str) -> Result<()> {
    if look_path("rsvg-convert").is_some() {
        let st = Command::new("rsvg-convert")
            .args(["-w", "512", "-h", "512", "-o", out, src])
            .status()?;
        if st.success() {
            return Ok(());
        }
    }
    if look_path("magick").is_some() {
        let st = Command::new("magick")
            .args([
                "-background",
                "none",
                "-density",
                "384",
                src,
                "-resize",
                "512x512",
                out,
            ])
            .status()?;
        if st.success() {
            return Ok(());
        }
    }
    if look_path("convert").is_some() {
        let st = Command::new("convert")
            .args([
                "-background",
                "none",
                "-density",
                "384",
                src,
                "-resize",
                "512x512",
                out,
            ])
            .status()?;
        if st.success() {
            return Ok(());
        }
    }
    Err(err("no SVG rasterizer found (install librsvg or imagemagick)"))
}

fn ff_copy_file(src: &str, dst: &str) -> Result<()> {
    let b = fs::read(src)?;
    atomic_write(dst, &b, 0o644)
}

pub fn ff_expand_tilde(p: &str) -> String {
    if p == "~" {
        return std::env::var("HOME").unwrap_or_default();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join(rest)
            .to_string_lossy()
            .into_owned();
    }
    p.to_string()
}

fn ff_title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

fn is_shipped_toren_logo(src: &str) -> bool {
    let base = Path::new(src)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    base == "toren-logo.txt"
        || base == "fastfetch-ascii.txt"
        || src == "/usr/share/toren/branding/toren-logo.txt"
        || src == "/usr/share/toren/branding/fastfetch-ascii.txt"
}

fn toren_builtin_logo_source() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    for c in [
        "/usr/share/toren/branding/toren-logo.txt".to_string(),
        "/usr/share/toren/branding/fastfetch-ascii.txt".to_string(),
        format!("{home}/.config/toren/branding/toren-logo.txt"),
        "/usr/share/toren/branding/fastfetch-emblem.png".to_string(),
        format!("{home}/.config/toren/branding/fastfetch-emblem.png"),
        format!("{home}/.local/share/toren/assets/brand/fastfetch-emblem.png"),
        "public/branding/toren-logo.txt".to_string(),
        "public/branding/fastfetch-emblem.png".to_string(),
    ] {
        if file_exists(&c) {
            return c;
        }
    }
    String::new()
}

fn mk_row(t: &str, k: &str) -> FfRow {
    FfRow {
        kind: "module".into(),
        enabled: true,
        module: t.into(),
        key: k.into(),
        label: k.into(),
        raw: Some(json!({"type": t, "key": k})),
        ..Default::default()
    }
}

pub fn default_fastfetch_model() -> FfModel {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut logo_kind = "builtin".to_string();
    let mut logo_src = String::new();
    for c in [
        format!("{home}/.config/toren/branding/fastfetch-emblem.png"),
        format!("{home}/.local/share/toren/assets/brand/fastfetch-emblem.png"),
        "/usr/share/toren/branding/fastfetch-emblem.png".into(),
        "public/branding/fastfetch-emblem.png".into(),
    ] {
        if file_exists(&c) {
            logo_kind = "image".into();
            logo_src = c;
            break;
        }
    }
    if logo_kind != "image" {
        for c in [
            "/usr/share/toren/branding/toren-logo.txt".to_string(),
            "/usr/share/toren/branding/fastfetch-ascii.txt".to_string(),
            format!("{home}/.config/toren/branding/toren-logo.txt"),
            "public/branding/toren-logo.txt".into(),
        ] {
            if file_exists(&c) {
                logo_kind = "builtin".into();
                logo_src = c;
                break;
            }
        }
    }
    FfModel {
        accent: FF_ACCENT.into(),
        logo: FfLogo {
            kind: logo_kind,
            source: logo_src,
            width: 28,
            height: 14,
            padding: 3,
            padding_right: 5,
            padding_top: 2,
            dither: false,
        },
        rows: vec![
            FfRow {
                kind: "tagline".into(),
                enabled: true,
                text: "TOREN LINUX".into(),
                label: "Tagline".into(),
                ..Default::default()
            },
            FfRow {
                kind: "break".into(),
                enabled: true,
                label: "Spacer".into(),
                ..Default::default()
            },
            FfRow {
                kind: "header".into(),
                enabled: true,
                text: "SYSTEM".into(),
                label: "Section header".into(),
                ..Default::default()
            },
            mk_row("os", "OS"),
            mk_row("kernel", "KERNEL"),
            mk_row("uptime", "UPTIME"),
            FfRow {
                kind: "module".into(),
                enabled: true,
                module: "disk".into(),
                key: "OS AGE".into(),
                label: "OS AGE".into(),
                raw: Some(json!({
                    "type": "disk",
                    "key": "OS AGE",
                    "folders": "/",
                    "format": "{?years}{years}y {?}{?days-of-year}{days-of-year}d {?}{?hours}{hours}h {?}{minutes}m"
                })),
                ..Default::default()
            },
            mk_row("packages", "PACKAGES"),
            mk_row("shell", "SHELL"),
            mk_row("wm", "WM"),
            FfRow {
                kind: "break".into(),
                enabled: true,
                label: "Spacer".into(),
                ..Default::default()
            },
            FfRow {
                kind: "header".into(),
                enabled: true,
                text: "HARDWARE".into(),
                label: "Section header".into(),
                ..Default::default()
            },
            mk_row("host", "HOST"),
            mk_row("cpu", "CPU"),
            mk_row("gpu", "GPU"),
            mk_row("memory", "MEMORY"),
            mk_row("display", "DISPLAY"),
            FfRow {
                kind: "break".into(),
                enabled: true,
                label: "Spacer".into(),
                ..Default::default()
            },
            FfRow {
                kind: "colors".into(),
                enabled: true,
                label: "Colour swatches".into(),
                raw: Some(json!({"type": "colors", "symbol": "circle"})),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

// ---- minimal PNG -----------------------------------------------------------

struct RgbaImage {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

fn decode_png(data: &[u8]) -> std::result::Result<RgbaImage, String> {
    if data.len() < 8 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("not a PNG".into());
    }
    let mut i = 8usize;
    let mut w = 0usize;
    let mut h = 0usize;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    while i + 12 <= data.len() {
        let len = u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize;
        let typ = &data[i + 4..i + 8];
        if i + 12 + len > data.len() {
            return Err("truncated PNG".into());
        }
        let chunk = &data[i + 8..i + 8 + len];
        match typ {
            b"IHDR" => {
                if chunk.len() < 13 {
                    return Err("bad IHDR".into());
                }
                w = u32::from_be_bytes(chunk[0..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(chunk[4..8].try_into().unwrap()) as usize;
                bit_depth = chunk[8];
                color_type = chunk[9];
            }
            b"PLTE" => {
                palette = chunk.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
            }
            b"tRNS" => trns = chunk.to_vec(),
            b"IDAT" => idat.extend_from_slice(chunk),
            b"IEND" => break,
            _ => {}
        }
        i += 12 + len;
    }
    if w == 0 || h == 0 {
        return Err("missing IHDR".into());
    }
    let raw = zlib_decompress(&idat)?;
    let bpp = match (color_type, bit_depth) {
        (6, 8) => 4,
        (2, 8) => 3,
        (0, 8) => 1,
        (4, 8) => 2,
        (3, 8) | (3, 1) | (3, 2) | (3, 4) => 1,
        _ => return Err(format!("unsupported PNG type {color_type}/{bit_depth}")),
    };
    let stride = if color_type == 3 && bit_depth < 8 {
        (w * bit_depth as usize + 7) / 8
    } else {
        w * bpp
    };
    let expected = h * (stride + 1);
    if raw.len() < expected {
        return Err("short IDAT".into());
    }
    let mut recon = vec![0u8; h * stride];
    for y in 0..h {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..y * (stride + 1) + 1 + stride];
        for x in 0..stride {
            let a = if x >= bpp { recon[y * stride + x - bpp] } else { 0 };
            let b = if y > 0 { recon[(y - 1) * stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp {
                recon[(y - 1) * stride + x - bpp]
            } else {
                0
            };
            let v = src[x];
            recon[y * stride + x] = match filter {
                0 => v,
                1 => v.wrapping_add(a),
                2 => v.wrapping_add(b),
                3 => v.wrapping_add(((a as u16 + b as u16) / 2) as u8),
                4 => v.wrapping_add(paeth(a, b, c)),
                _ => return Err("bad filter".into()),
            };
        }
    }
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 4;
            match color_type {
                6 => {
                    let s = y * stride + x * 4;
                    px[o..o + 4].copy_from_slice(&recon[s..s + 4]);
                }
                2 => {
                    let s = y * stride + x * 3;
                    px[o] = recon[s];
                    px[o + 1] = recon[s + 1];
                    px[o + 2] = recon[s + 2];
                    px[o + 3] = 255;
                }
                0 => {
                    let v = recon[y * stride + x];
                    px[o] = v;
                    px[o + 1] = v;
                    px[o + 2] = v;
                    px[o + 3] = 255;
                }
                4 => {
                    let s = y * stride + x * 2;
                    px[o] = recon[s];
                    px[o + 1] = recon[s];
                    px[o + 2] = recon[s];
                    px[o + 3] = recon[s + 1];
                }
                3 => {
                    let idx = if bit_depth == 8 {
                        recon[y * stride + x] as usize
                    } else {
                        let bit = x * bit_depth as usize;
                        let byte = recon[y * stride + bit / 8];
                        let shift = 8 - bit_depth as usize - (bit % 8);
                        ((byte >> shift) & ((1 << bit_depth) - 1)) as usize
                    };
                    if idx < palette.len() {
                        px[o] = palette[idx][0];
                        px[o + 1] = palette[idx][1];
                        px[o + 2] = palette[idx][2];
                    }
                    px[o + 3] = if idx < trns.len() { trns[idx] } else { 255 };
                }
                _ => {}
            }
        }
    }
    Ok(RgbaImage { w, h, px })
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let pa = (p - a as i16).abs();
    let pb = (p - b as i16).abs();
    let pc = (p - c as i16).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn zlib_decompress(data: &[u8]) -> std::result::Result<Vec<u8>, String> {
    if data.len() < 6 {
        return Err("short zlib".into());
    }
    inflate(&data[2..data.len() - 4])
}

fn inflate(input: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let mut br = BitReader { data: input, bit: 0 };
    let mut out = Vec::new();
    loop {
        let bfinal = br.bits(1)?;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                br.align();
                let len = br.bits(16)? as usize;
                let nlen = br.bits(16)? as usize;
                if len ^ 0xFFFF != nlen {
                    return Err("bad stored block".into());
                }
                for _ in 0..len {
                    out.push(br.bits(8)? as u8);
                }
            }
            1 => inflate_block(&mut br, &mut out, &fixed_lit(), &fixed_dist())?,
            2 => {
                let hlit = br.bits(5)? as usize + 257;
                let hdist = br.bits(5)? as usize + 1;
                let hclen = br.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut cl_lens = [0u8; 19];
                for i in 0..hclen {
                    cl_lens[ORDER[i]] = br.bits(3)? as u8;
                }
                let cl_tree = Huff::from_lens(&cl_lens);
                let mut lens = vec![0u8; hlit + hdist];
                let mut i = 0;
                while i < lens.len() {
                    let sym = cl_tree.decode(&mut br)?;
                    match sym {
                        0..=15 => {
                            lens[i] = sym as u8;
                            i += 1;
                        }
                        16 => {
                            let rep = br.bits(2)? as usize + 3;
                            let prev = if i == 0 { 0 } else { lens[i - 1] };
                            for _ in 0..rep {
                                if i < lens.len() {
                                    lens[i] = prev;
                                    i += 1;
                                }
                            }
                        }
                        17 => {
                            let rep = br.bits(3)? as usize + 3;
                            for _ in 0..rep {
                                if i < lens.len() {
                                    lens[i] = 0;
                                    i += 1;
                                }
                            }
                        }
                        18 => {
                            let rep = br.bits(7)? as usize + 11;
                            for _ in 0..rep {
                                if i < lens.len() {
                                    lens[i] = 0;
                                    i += 1;
                                }
                            }
                        }
                        _ => return Err("bad code length".into()),
                    }
                }
                let lit = Huff::from_lens(&lens[..hlit]);
                let dist = Huff::from_lens(&lens[hlit..]);
                inflate_block(&mut br, &mut out, &lit, &dist)?;
            }
            _ => return Err("bad block type".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

fn inflate_block(
    br: &mut BitReader,
    out: &mut Vec<u8>,
    lit: &Huff,
    dist: &Huff,
) -> std::result::Result<(), String> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    loop {
        let sym = lit.decode(br)?;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let li = (sym - 257) as usize;
            if li >= LEN_BASE.len() {
                return Err("bad length".into());
            }
            let len = LEN_BASE[li] as usize + br.bits(LEN_EXTRA[li] as u32)? as usize;
            let ds = dist.decode(br)? as usize;
            if ds >= DIST_BASE.len() {
                return Err("bad dist".into());
            }
            let d = DIST_BASE[ds] as usize + br.bits(DIST_EXTRA[ds] as u32)? as usize;
            if d == 0 || d > out.len() {
                return Err("bad distance".into());
            }
            for _ in 0..len {
                let v = out[out.len() - d];
                out.push(v);
            }
        }
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}
impl<'a> BitReader<'a> {
    fn bits(&mut self, n: u32) -> std::result::Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            let byte = self.bit / 8;
            if byte >= self.data.len() {
                return Err("eof".into());
            }
            let b = (self.data[byte] >> (self.bit % 8)) & 1;
            v |= (b as u32) << i;
            self.bit += 1;
        }
        Ok(v)
    }
    fn align(&mut self) {
        self.bit = (self.bit + 7) & !7;
    }
}

struct Huff {
    // map (len, code) -> symbol; decode bit by bit
    max: u8,
    table: Vec<i32>,
}
impl Huff {
    fn from_lens(lens: &[u8]) -> Self {
        let max = *lens.iter().max().unwrap_or(&0);
        let mut bl_count = vec![0u32; max as usize + 1];
        for &l in lens {
            if l > 0 {
                bl_count[l as usize] += 1;
            }
        }
        let mut next_code = vec![0u32; max as usize + 1];
        let mut code = 0u32;
        for bits in 1..=max as usize {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }
        let size = 1usize << max.max(1);
        let mut table = vec![-1i32; size];
        for (sym, &len) in lens.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let c = next_code[len as usize];
            next_code[len as usize] += 1;
            // reverse bits because inflate reads LSB first
            let mut rev = 0u32;
            for i in 0..len {
                if (c >> i) & 1 == 1 {
                    rev |= 1 << (len - 1 - i);
                }
            }
            let step = 1usize << len;
            let mut idx = rev as usize;
            while idx < size {
                table[idx] = ((len as i32) << 16) | sym as i32;
                idx += step;
            }
        }
        Huff { max: max.max(1), table }
    }
    fn decode(&self, br: &mut BitReader) -> std::result::Result<u16, String> {
        let mut idx = 0usize;
        for i in 0..self.max {
            idx |= (br.bits(1)? as usize) << i;
            let v = self.table[idx];
            if v >= 0 {
                let len = (v >> 16) as u8;
                if len == i + 1 {
                    return Ok((v & 0xFFFF) as u16);
                }
            }
        }
        Err("bad huffman".into())
    }
}

fn fixed_lit() -> Huff {
    let mut lens = [0u8; 288];
    for i in 0..=143 {
        lens[i] = 8;
    }
    for i in 144..=255 {
        lens[i] = 9;
    }
    for i in 256..=279 {
        lens[i] = 7;
    }
    for i in 280..=287 {
        lens[i] = 8;
    }
    Huff::from_lens(&lens)
}
fn fixed_dist() -> Huff {
    Huff::from_lens(&[5u8; 32])
}

fn encode_paletted_1bit(w: usize, h: usize, indices: &[u8]) -> Result<Vec<u8>> {
    let mut raw = Vec::new();
    let stride = (w + 7) / 8;
    for y in 0..h {
        raw.push(0); // filter none
        for xb in 0..stride {
            let mut byte = 0u8;
            for bit in 0..8 {
                let x = xb * 8 + bit;
                if x < w && indices[y * w + x] != 0 {
                    byte |= 1 << (7 - bit);
                }
            }
            raw.push(byte);
        }
    }
    let z = zlib_store(&raw);
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[1, 3, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"PLTE", &[0, 0, 0, FF_BONE[0], FF_BONE[1], FF_BONE[2]]);
    write_chunk(&mut out, b"tRNS", &[0, 255]);
    write_chunk(&mut out, b"IDAT", &z);
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut i = 0;
    while i < data.len() || data.is_empty() {
        let remaining = data.len() - i;
        let chunk = remaining.min(65535);
        let last = i + chunk >= data.len();
        out.push(if last { 1 } else { 0 });
        out.extend_from_slice(&(chunk as u16).to_le_bytes());
        out.extend_from_slice(&(!(chunk as u16)).to_le_bytes());
        out.extend_from_slice(&data[i..i + chunk]);
        i += chunk;
        if data.is_empty() {
            break;
        }
    }
    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn write_chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    let mut crc_src = Vec::from(*typ);
    crc_src.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_src).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn encode_rgba_png(w: usize, h: usize, px: &[u8]) -> Result<Vec<u8>> {
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&px[y * w * 4..(y + 1) * w * 4]);
    }
    let z = zlib_store(&raw);
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &z);
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;

    const SAMPLE_FF: &str = r##"{
  // editorial dossier
  "$schema": "https://example.com/schema.json",
  "logo": { "type": "kitty-direct", "source": "~/.config/fastfetch/emblem.png", "width": 28, "height": 14, "padding": { "top": 5, "right": 5, "left": 3 } },
  "display": { "color": { "keys": "38;2;226;52;42" }, "separator": "  " },
  "modules": [
    "break",
    { "type": "title", "format": "{user-name}@{host-name}" },
    { "type": "custom", "format": "\u001b[38;2;226;52;42m■\u001b[0m \u001b[38;2;143;135;112mASURA · A · a hand-built Arch desktop\u001b[0m" },
    "break",
    { "type": "custom", "format": "\u001b[38;2;226;52;42m──\u001b[0m \u001b[1;38;2;243;237;225mVITALS\u001b[0m \u001b[38;2;58;46;36m──────────\u001b[0m" },
    { "type": "cpu", "key": "CPU" },
    { "type": "gpu", "key": "GPU", "detectionMethod": "pci" },
    { "type": "command", "key": "OS", "text": "echo hi" },
    { "type": "colors", "symbol": "circle" }
  ]
}"##;

    fn load_sample(env: &TestEnv) -> FfModel {
        fs::create_dir_all(env.config.join("fastfetch")).unwrap();
        fs::write(env.config.join("fastfetch").join("config.jsonc"), SAMPLE_FF).unwrap();
        load_fastfetch().unwrap()
    }

    fn row_by_kind<'a>(rows: &'a [FfRow], kind: &str) -> Option<&'a FfRow> {
        rows.iter().find(|r| r.kind == kind)
    }

    #[test]
    fn test_strip_jsonc() {
        let input = r#"{ "$schema": "https://x/y.json", // trailing
  "a": 1, /* block */ "b": "//not a comment" }"#;
        let out = String::from_utf8(strip_jsonc(input.as_bytes())).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["$schema"], "https://x/y.json");
        assert_eq!(v["b"], "//not a comment");
    }

    #[test]
    fn test_load_fastfetch_model() {
        let env = TestEnv::new();
        let m = load_sample(&env);
        assert_eq!(m.logo.kind, "image");
        assert_eq!(m.logo.width, 28);
        assert_eq!(m.logo.padding, 3);
        assert_eq!(m.accent, "226;52;42");
        let tag = row_by_kind(&m.rows, "tagline").unwrap();
        assert_eq!(tag.text, "ASURA · A · a hand-built Arch desktop");
        let header = row_by_kind(&m.rows, "header").unwrap();
        assert_eq!(header.text, "VITALS");
        let cpu = row_by_kind(&m.rows, "module").unwrap();
        assert_eq!(cpu.module, "cpu");
        assert_eq!(cpu.key, "CPU");
    }

    #[test]
    fn test_build_round_trip_stable() {
        let env = TestEnv::new();
        let m = load_sample(&env);
        let b = build_fastfetch(&m).unwrap();
        fs::write(env.config.join("fastfetch").join("config.jsonc"), &b).unwrap();
        let m2 = load_fastfetch().unwrap();
        assert_eq!(m2.rows.len(), m.rows.len());
        assert_eq!(
            row_by_kind(&m2.rows, "tagline").unwrap().text,
            "ASURA · A · a hand-built Arch desktop"
        );
        assert_eq!(row_by_kind(&m2.rows, "header").unwrap().text, "VITALS");
        let s = String::from_utf8(b).unwrap();
        assert!(s.contains("detectionMethod"));
        assert!(s.contains("echo hi"));
    }

    #[test]
    fn test_build_tagline_format_matches_shipped() {
        let got = ff_tagline_format("226;52;42", "ASURA · A · a hand-built Arch desktop");
        let want = "\u{1b}[38;2;226;52;42m■\u{1b}[0m \u{1b}[38;2;143;135;112mASURA · A · a hand-built Arch desktop\u{1b}[0m";
        assert_eq!(got, want);
    }

    #[test]
    fn test_toggle_module_drops_it() {
        let env = TestEnv::new();
        let mut m = load_sample(&env);
        for r in &mut m.rows {
            if r.kind == "module" && r.module == "cpu" {
                r.enabled = false;
            }
        }
        let b = build_fastfetch(&m).unwrap();
        let doc: Value = serde_json::from_slice(&b).unwrap();
        for rm in doc["modules"].as_array().unwrap() {
            assert!(!rm.to_string().contains("\"cpu\""));
        }
    }

    #[test]
    fn test_accent_drives_templates() {
        let env = TestEnv::new();
        let mut m = load_sample(&env);
        m.accent = "10;20;30".into();
        let b = build_fastfetch(&m).unwrap();
        assert!(String::from_utf8_lossy(&b).contains("38;2;10;20;30"));
        fs::write(env.config.join("fastfetch").join("config.jsonc"), &b).unwrap();
        let m2 = load_fastfetch().unwrap();
        assert_eq!(m2.accent, "10;20;30");
    }

    #[test]
    fn test_fastfetch_logo_padding_round_trips() {
        let env = TestEnv::new();
        let mut m = load_sample(&env);
        assert_eq!((m.logo.padding, m.logo.padding_right, m.logo.padding_top), (3, 5, 5));
        m.logo.padding = 2;
        m.logo.padding_right = 4;
        m.logo.padding_top = 0;
        let built = build_fastfetch(&m).unwrap();
        let out: Value = serde_json::from_slice(&built).unwrap();
        assert_eq!(out["logo"]["padding"]["left"], 2);
        assert_eq!(out["logo"]["padding"]["right"], 4);
        assert_eq!(out["logo"]["padding"]["top"], 0);
    }

    fn write_test_emblem(path: &Path) {
        let mut px = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 0..16 {
                let i = (y * 16 + x) * 4;
                if x < 8 {
                    px[i] = 0xff;
                    px[i + 1] = 0xff;
                    px[i + 2] = 0xff;
                    px[i + 3] = 0xff;
                } else {
                    px[i + 3] = 0xff;
                }
            }
        }
        fs::write(path, encode_rgba_png(16, 16, &px).unwrap()).unwrap();
    }

    #[test]
    fn test_dither_logo_bakes_two_colour_then_is_idempotent() {
        let env = TestEnv::new();
        let src = env.root.join("toren-logo.png");
        write_test_emblem(&src);
        let src_s = src.to_str().unwrap();
        let baked = dither_fastfetch_logo("on", src_s).unwrap();
        assert_eq!(baked, format!("{src_s}{FF_DITHER_SUFFIX}"));
        let decoded = decode_png(&fs::read(&baked).unwrap()).unwrap();
        // palette check via pixels: only transparent or bone
        let mut saw_ground = false;
        let mut saw_bone = false;
        for i in (0..decoded.px.len()).step_by(4) {
            let a = decoded.px[i + 3];
            if a == 0 {
                saw_ground = true;
            } else {
                assert_eq!(&decoded.px[i..i + 4], &FF_BONE);
                saw_bone = true;
            }
        }
        assert!(saw_ground && saw_bone);
        let again = dither_fastfetch_logo("on", &baked).unwrap();
        assert_eq!(again, baked);
        assert!(!Path::new(&format!("{baked}{FF_DITHER_SUFFIX}")).exists());
        let restored = dither_fastfetch_logo("off", &baked).unwrap();
        assert_eq!(restored, src_s);
    }
}
