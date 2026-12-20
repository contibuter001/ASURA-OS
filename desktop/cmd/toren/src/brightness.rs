//! `toren brightness` — screen and keyboard backlight.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use toren_backlight::{
    default_chain, parse_request, short_label, system, Chain, Ddc, Device, Request, Sysfs,
    WritableBy, CLASS_DDC, KIND_KEYBOARD,
};

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::usage::BRIGHTNESS_USAGE;

pub struct BrightnessEnv {
    pub sys: Sysfs,
    pub chain: Chain,
    pub ddc: Ddc,
    pub state: String,
}

impl BrightnessEnv {
    pub fn live() -> Self {
        let mut sys = system();
        if let Ok(root) = env::var("ASURA_SYSFS_ROOT") {
            if !root.is_empty() {
                sys = Sysfs { root };
            }
        }
        let mut state = env::temp_dir()
            .join(format!("toren-{}", unsafe { libc::getuid() }))
            .to_string_lossy()
            .into_owned();
        if let Ok(rt) = env::var("XDG_RUNTIME_DIR") {
            if !rt.is_empty() {
                state = Path::new(&rt).join("toren").to_string_lossy().into();
            }
        }
        Self {
            sys,
            chain: default_chain(),
            ddc: Ddc::default(),
            state,
        }
    }
}

pub fn toren_brightness(args: &[String]) -> i32 {
    let env = BrightnessEnv::live();
    run_brightness(args, &env, &mut io::stdout(), &mut io::stderr())
}

pub fn run_brightness(
    args: &[String],
    e: &BrightnessEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut verb = String::new();
    let mut device = String::new();
    let mut values = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" || arg == "help" {
            let _ = write!(out, "{BRIGHTNESS_USAGE}");
            return EXIT_OK;
        } else if arg == "--device" || arg == "-d" {
            i += 1;
            if i >= args.len() {
                let _ = writeln!(err, "toren brightness: --device needs a name");
                return EXIT_USAGE;
            }
            device = args[i].clone();
        } else if let Some(rest) = arg.strip_prefix("--device=") {
            device = rest.to_string();
        } else if arg.starts_with("--") {
            let _ = writeln!(err, "toren brightness: unknown flag {arg}");
            return EXIT_USAGE;
        } else if verb.is_empty() {
            verb = arg.clone();
        } else {
            values.push(arg.clone());
        }
        i += 1;
    }
    if device == "keyboard" {
        device = "kbd".into();
    }

    match verb.as_str() {
        "get" | "name" => {
            let Some(d) = pick(e, &device, err) else {
                return EXIT_FAIL;
            };
            if verb == "name" {
                let _ = writeln!(out, "{}", d.name);
            } else {
                let _ = writeln!(out, "{}", percent_label(&d));
            }
            EXIT_OK
        }
        "list" => list(e, out, err),
        "set" => {
            if values.len() != 1 {
                let _ = writeln!(err, "toren brightness set: needs one value, such as 40% or +5");
                return EXIT_USAGE;
            }
            match parse_request(&values[0]) {
                Ok(req) => change(e, &device, req, false, out, err),
                Err(ex) => {
                    let _ = writeln!(err, "toren brightness set: {ex}");
                    EXIT_USAGE
                }
            }
        }
        "up" | "down" => {
            let sign = if verb == "down" { -1.0 } else { 1.0 };
            match values.len() {
                0 => change(
                    e,
                    &device,
                    Request {
                        relative: true,
                        value: sign,
                    },
                    true,
                    out,
                    err,
                ),
                1 => {
                    let n = values[0].trim_end_matches('%').parse::<f64>().ok();
                    if let Some(n) = n {
                        if n > 0.0 && n <= 100.0 {
                            return change(
                                e,
                                &device,
                                Request {
                                    relative: true,
                                    value: sign * n,
                                },
                                false,
                                out,
                                err,
                            );
                        }
                    }
                    let _ = writeln!(err, "toren brightness {verb}: takes one step size, such as 10");
                    EXIT_USAGE
                }
                _ => {
                    let _ = writeln!(err, "toren brightness {verb}: takes one step size, such as 10");
                    EXIT_USAGE
                }
            }
        }
        "" => {
            let _ = write!(err, "{BRIGHTNESS_USAGE}");
            EXIT_USAGE
        }
        other => {
            let _ = writeln!(err, "toren brightness: unknown command {other:?}\n\n{BRIGHTNESS_USAGE}");
            EXIT_USAGE
        }
    }
}

fn pick(e: &BrightnessEnv, name: &str, err: &mut dyn Write) -> Option<Device> {
    let mut what = "no screen backlight on this machine";
    let mut found: Option<Device> = None;
    match name {
        "" | "panel" => {
            found = e.sys.panel();
            if found.is_none() {
                if let Ok(ext) = detect_externals(e) {
                    if let Some(first) = ext.first() {
                        found = Some(refresh_ddc(e, first.clone()));
                    }
                }
            }
            if found.is_none() {
                what = "no screen backlight or DDC/CI monitor on this machine";
            }
        }
        "kbd" => {
            found = e.sys.keyboard();
            what = "no keyboard backlight on this machine";
        }
        "external" | "ddc" => match detect_externals(e) {
            Err(ex) => {
                let _ = writeln!(err, "toren brightness: external displays: {ex}");
                return None;
            }
            Ok(ext) if ext.is_empty() => {
                what = "no external DDC/CI monitor on this machine";
            }
            Ok(ext) => {
                found = Some(refresh_ddc(e, ext[0].clone()));
            }
        },
        other => {
            found = e.sys.find(other);
            if found.is_none() {
                if let Ok(ext) = detect_externals(e) {
                    if let Some(matched) = match_ddc(&ext, other) {
                        found = Some(refresh_ddc(e, matched));
                    }
                }
            }
            what = "no backlight named";
            if found.is_none() {
                let _ = writeln!(
                    err,
                    "toren brightness: no backlight named {other:?} and no DDC/CI monitor with that name (`toren brightness list` shows them)"
                );
                return None;
            }
        }
    }
    if found.is_none() {
        let _ = writeln!(err, "toren brightness: {what}");
    }
    found
}

fn detect_externals(e: &BrightnessEnv) -> Result<Vec<Device>, toren_backlight::Error> {
    if e.sys.externals().is_empty() {
        return Ok(Vec::new());
    }
    e.ddc.detect()
}

fn refresh_ddc(e: &BrightnessEnv, d: Device) -> Device {
    if d.class != CLASS_DDC {
        return d;
    }
    e.ddc.read(d.clone()).unwrap_or(d)
}

pub fn match_ddc(devices: &[Device], name: &str) -> Option<Device> {
    for d in devices {
        let candidates = [
            d.name.clone(),
            d.label.clone(),
            short_label(&d.label),
            format!("ddc-{}", d.bus),
            d.bus.to_string(),
        ];
        if candidates
            .iter()
            .any(|c| !c.is_empty() && c.eq_ignore_ascii_case(name))
        {
            return Some(d.clone());
        }
    }
    None
}

fn percent_label(d: &Device) -> String {
    (d.percent().round() as i32).to_string()
}

fn change(
    e: &BrightnessEnv,
    device: &str,
    mut req: Request,
    by_default: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let _unlock = serialise(&e.state);
    let Some(mut d) = pick(e, device, err) else {
        return EXIT_FAIL;
    };
    if by_default {
        let step: f64 = if d.kind == KIND_KEYBOARD { 1.0 } else { 5.0 };
        req.value = step.copysign(req.value);
    }
    if req.relative && d.class == CLASS_DDC && d.unread {
        match e.ddc.read(d.clone()) {
            Ok(fresh) => d = fresh,
            Err(ex) => {
                report(
                    e,
                    &d.name,
                    &format!("could not read {} before stepping: {ex}", d.name),
                    err,
                );
                return EXIT_FAIL;
            }
        }
    }
    let raw = d.target(req);
    if let Err(ex) = e.chain.write(&d, raw) {
        report(
            e,
            &d.name,
            &format!(
                "could not set {} to {} of {}: {ex}\n  `toren brightness list` shows which route each device has",
                d.name, raw, d.max
            ),
            err,
        );
        return EXIT_FAIL;
    }
    if d.class == CLASS_DDC {
        d.brightness = raw;
        let _ = writeln!(out, "{}", percent_label(&d));
        return EXIT_OK;
    }
    if let Some(fresh) = e.sys.find(&format!("{}/{}", d.class, d.name)) {
        d = fresh;
    }
    let _ = writeln!(out, "{}", percent_label(&d));
    EXIT_OK
}

fn list(e: &BrightnessEnv, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut devices = e.sys.devices();
    match detect_externals(e) {
        Err(ex) => {
            let _ = writeln!(err, "toren brightness: external displays: {ex}");
        }
        Ok(mut externals) => {
            for d in &mut externals {
                *d = refresh_ddc(e, d.clone());
            }
            devices.extend(externals);
        }
    }
    if devices.is_empty() {
        let _ = writeln!(out, "no backlight on this machine");
        return EXIT_OK;
    }
    let panel = e.sys.panel().unwrap_or_default();
    let kbd = e.sys.keyboard().unwrap_or_default();
    let _ = writeln!(out, "\tNAME\tKIND\tLEVEL\tWRITE");
    for d in devices {
        let mark = if d.name == panel.name || d.name == kbd.name {
            "*"
        } else {
            " "
        };
        let mut level = format!("{}%", d.percent().round() as i32);
        if d.kind == KIND_KEYBOARD {
            level = format!("{} of {}", d.brightness, d.max);
        }
        if d.unread {
            level = "?".into();
        }
        let mut route = WritableBy(&d, &e.chain);
        if route.is_empty() {
            route = "no route: not in a login session, and the sysfs file is not writable".into();
            if d.class == CLASS_DDC {
                route = "no route: ddcutil is not installed".into();
            }
        }
        let mut name = d.name.clone();
        if d.class == CLASS_DDC && !d.label.is_empty() {
            name = format!("{} ({})", d.name, short_label(&d.label));
        }
        let _ = writeln!(out, "{mark}\t{name}\t{}\t{level}\t{route}", d.kind);
    }
    EXIT_OK
}

fn serialise(state: &str) -> Box<dyn FnOnce()> {
    if state.is_empty() || fs::create_dir_all(state).is_err() {
        return Box::new(|| {});
    }
    let path = Path::new(state).join("brightness.lock");
    let Ok(file) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
    else {
        return Box::new(|| {});
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            break;
        }
        if Instant::now() > deadline {
            return Box::new(|| {});
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Box::new(move || {
        drop(file);
    })
}

fn report(e: &BrightnessEnv, device: &str, message: &str, err: &mut dyn Write) {
    if !e.state.is_empty() && fs::create_dir_all(&e.state).is_ok() {
        let stamp_name = format!(
            "brightness-{}.stamp",
            device.replace('/', "_").replace(':', "_")
        );
        let stamp = Path::new(&e.state).join(stamp_name);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if let Ok(raw) = fs::read_to_string(&stamp) {
            if let Ok(last) = raw.trim().parse::<i64>() {
                if now - last < 30 {
                    return;
                }
            }
        }
        let _ = fs::write(&stamp, now.to_string());
    }
    let _ = writeln!(err, "toren brightness: {message}");
}
