//! `toren wm` — compositor seam.

use std::io::Write;
use std::time::Duration;

use toren_wm::{action_by_name, Action, Client, Context, WmErrorKind};

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::usage::WM_USAGE;

pub fn toren_wm(args: &[String]) -> i32 {
    wm_main(args, &Client::open(), &mut std::io::stdout(), &mut std::io::stderr())
}

pub fn wm_main(
    args: &[String],
    client: &Client,
    out: &mut dyn Write,
    err_out: &mut dyn Write,
) -> i32 {
    if args.is_empty() {
        let _ = write!(err_out, "{WM_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "status" => wm_status(client, out),
        "caps" => wm_caps(client, out, err_out),
        "act" => wm_act(client, &args[1..], out, err_out),
        "-h" | "--help" | "help" => {
            let _ = write!(out, "{WM_USAGE}");
            EXIT_OK
        }
        other => {
            let _ = writeln!(err_out, "toren wm: unknown command {other:?}\n\n{WM_USAGE}");
            EXIT_USAGE
        }
    }
}

fn wm_status(client: &Client, out: &mut dyn Write) -> i32 {
    let d = client.detection();
    let name = if d.name.is_empty() { "(none)" } else { d.name.as_str() };
    let _ = writeln!(out, "Provider: {name}");
    let _ = writeln!(out, "Live: {}", d.live);
    let _ = writeln!(out, "Source: {}", d.source);
    match client.caps() {
        Err(err) => {
            let _ = writeln!(out, "Capabilities: unavailable ({err})");
            EXIT_OK
        }
        Ok(caps) => {
            if !caps.version.is_empty() {
                let _ = writeln!(out, "Version: {}", caps.version);
            }
            let _ = writeln!(out, "Workspace model: {}", workspace_model_name(&caps));
            let mut supports = caps.supports.clone();
            supports.sort();
            let _ = writeln!(out, "Capabilities: {}", supports.join(", "));
            let _ = writeln!(out, "Setting domains: {}", caps.setting_domains.join(", "));
            EXIT_OK
        }
    }
}

fn workspace_model_name(caps: &toren_wm::Caps) -> String {
    match caps.workspace_model {
        toren_wm::WorkspaceModel::Fixed => "fixed".into(),
        toren_wm::WorkspaceModel::Dynamic => "dynamic".into(),
    }
}

fn wm_caps(client: &Client, out: &mut dyn Write, err_out: &mut dyn Write) -> i32 {
    match client.caps() {
        Err(err) => {
            let _ = writeln!(err_out, "toren wm: {err}");
            EXIT_FAIL
        }
        Ok(caps) => match serde_json::to_string_pretty(&caps) {
            Ok(body) => {
                let _ = writeln!(out, "{body}");
                EXIT_OK
            }
            Err(err) => {
                let _ = writeln!(err_out, "toren wm: {err}");
                EXIT_FAIL
            }
        },
    }
}

fn wm_call_context() -> Result<Context, String> {
    let raw = std::env::var("ASURA_WM_CALL_TIMEOUT").unwrap_or_default();
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(Context::background());
    }
    match parse_go_duration(raw) {
        Some(limit) if !limit.is_zero() => Ok(Context::with_timeout(limit).0),
        _ => Err(format!("invalid ASURA_WM_CALL_TIMEOUT {raw:?}")),
    }
}

fn parse_go_duration(raw: &str) -> Option<Duration> {
    if let Some(num) = raw.strip_suffix("ms") {
        return num.parse::<u64>().ok().map(Duration::from_millis);
    }
    if let Some(num) = raw.strip_suffix('s') {
        return num.parse::<u64>().ok().map(Duration::from_secs);
    }
    if let Some(num) = raw.strip_suffix('m') {
        return num.parse::<u64>().ok().map(|n| Duration::from_secs(n * 60));
    }
    None
}

fn wm_act(client: &Client, args: &[String], out: &mut dyn Write, err_out: &mut dyn Write) -> i32 {
    if args.is_empty() {
        let _ = writeln!(err_out, "usage: toren wm act <action> [args...]");
        return EXIT_USAGE;
    }
    let ctx = match wm_call_context() {
        Ok(ctx) => ctx,
        Err(err) => {
            let _ = writeln!(err_out, "toren wm: {err}");
            return EXIT_USAGE;
        }
    };
    let action = action_from_name(&args[0]);
    let rest: Vec<&str> = args[1..].iter().map(|s| s.as_str()).collect();
    match client.act_output_context(&ctx, action, &rest) {
        Ok(result) => {
            if !result.is_empty() {
                let _ = writeln!(out, "{result}");
            }
            EXIT_OK
        }
        Err(err) => {
            let _ = writeln!(err_out, "toren: {err}");
            match err.kind {
                WmErrorKind::NoProvider => 3,
                WmErrorKind::Unsupported => 4,
                _ => EXIT_FAIL,
            }
        }
    }
}

fn action_from_name(name: &str) -> Action {
    if let Some(action) = action_by_name(name) {
        return action;
    }
    Action(Box::leak(name.to_string().into_boxed_str()))
}
