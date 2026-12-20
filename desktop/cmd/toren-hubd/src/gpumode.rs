use crate::error::{err, Result};
use crate::hwcaps::{detect_capability, Capability};
use crate::util::{config_home, print_json};
use regex::Regex;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

fn aq_devices_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*env\s*=\s*AQ_DRM_DEVICES\s*,\s*(\S+)").unwrap())
}

pub fn run_gpu_mode(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("gpu mode needs get|set"));
    }
    match args[0].as_str() {
        "get" => print_json(&serde_json::json!({"mode": current_gpu_mode()})),
        "set" => {
            if args.len() < 2 {
                return Err(err("gpu mode set needs hybrid|performance|passthrough"));
            }
            set_gpu_mode(&args[1])
        }
        _ => Err(err("gpu mode needs get|set")),
    }
}

fn set_gpu_mode(mode: &str) -> Result<()> {
    match mode {
        "hybrid" | "performance" | "passthrough" => {}
        _ => return Err(err("mode must be hybrid|performance|passthrough")),
    }
    let report = detect_capability().map_err(|e| err(format!("gpu mode set: capability detection failed: {e}")))?;
    if mode == "passthrough" && would_strand_display(&report) {
        return Err(err("passthrough needs the discrete GPU free, but it is driving your screen right now. Switch the laptop to Hybrid GPU mode in the BIOS/firmware setup (often labelled GPU Mode, MUX, or Hybrid/Optimus) and reboot first, so the built-in GPU drives the display"));
    }
    let out = Command::new(toren_gpu_bin())
        .args(["mode", mode])
        .output()
        .map_err(|e| err(format!("toren-gpu mode {mode}: {e}")))?;
    if !out.status.success() {
        let mut combined = out.stdout;
        combined.extend_from_slice(&out.stderr);
        return Err(err(format!(
            "toren-gpu mode {mode}: {}: {}",
            out.status,
            String::from_utf8_lossy(&combined).trim()
        )));
    }
    print_json(&serde_json::json!({"mode": mode, "cost": gpu_mode_cost(mode, &report)}))
}

pub fn would_strand_display(c: &Capability) -> bool {
    match &c.passthrough {
        Some(p) if p.drives_display => c.host.as_ref().map(|h| !h.drives_display).unwrap_or(true),
        _ => false,
    }
}

pub fn current_gpu_mode() -> String {
    let value = read_aq_value(&gpu_conf_path());
    if value.is_empty() {
        return "hybrid".into();
    }
    let Ok(report) = detect_capability() else {
        return "hybrid".into();
    };
    let dgpu = report
        .passthrough
        .as_ref()
        .map(|g| g.slot.clone())
        .unwrap_or_default();
    let igpu = report.host.as_ref().map(|g| g.slot.clone()).unwrap_or_default();
    classify_mode(&value, &dgpu, &igpu)
}

pub fn classify_mode(value: &str, dgpu_slot: &str, igpu_slot: &str) -> String {
    if value.trim().is_empty() {
        return "hybrid".into();
    }
    let segs: Vec<&str> = value.split(':').collect();
    let primary = segs[0];
    if !dgpu_slot.is_empty() && primary.contains(&slot_token(dgpu_slot)) {
        return "performance".into();
    }
    if !igpu_slot.is_empty() && segs.len() == 1 && primary.contains(&slot_token(igpu_slot)) {
        return "passthrough".into();
    }
    "hybrid".into()
}

pub fn gpu_mode_cost(mode: &str, report: &Capability) -> String {
    if mode == "passthrough" && report.strategy == "mux-reboot" {
        "reboot".into()
    } else {
        "relogin".into()
    }
}

pub fn slot_token(slot: &str) -> String {
    slot.replace([':', '.'], "-")
}

pub fn read_aq_value(path: impl AsRef<std::path::Path>) -> String {
    let Ok(b) = fs::read(path) else {
        return String::new();
    };
    aq_devices_re()
        .captures(&String::from_utf8_lossy(&b))
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
        .unwrap_or_default()
}

pub fn gpu_conf_path() -> PathBuf {
    if let Ok(p) = std::env::var("ASURA_GPU_CONF") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    config_home().join("toren").join("hyprland").join("gpu.conf")
}

pub fn toren_gpu_bin() -> String {
    match std::env::var("ASURA_GPU_BIN") {
        Ok(b) if !b.is_empty() => b,
        _ => "toren-gpu".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwcaps::Gpu;
    use crate::testutil::TestEnv;
    use std::fs;

    #[test]
    fn test_classify_mode() {
        let dgpu = "0000:01:00.0";
        let igpu = "0000:65:00.0";
        let cases = [
            ("", "hybrid"),
            (
                "/dev/dri/toren-gpu-0000-01-00-0:/dev/dri/toren-gpu-0000-65-00-0",
                "performance",
            ),
            ("/dev/dri/toren-gpu-0000-65-00-0", "passthrough"),
            (
                "/dev/dri/toren-gpu-0000-65-00-0:/dev/dri/toren-gpu-0000-01-00-0",
                "hybrid",
            ),
            ("/dev/dri/card1:/dev/dri/card0", "hybrid"),
        ];
        for (value, want) in cases {
            assert_eq!(classify_mode(value, dgpu, igpu), want, "{value}");
        }
    }

    #[test]
    fn test_slot_token() {
        assert_eq!(slot_token("0000:01:00.0"), "0000-01-00-0");
    }

    #[test]
    fn test_gpu_mode_cost() {
        let mux = Capability {
            strategy: "mux-reboot".into(),
            ..Default::default()
        };
        let live = Capability {
            strategy: "live-bind".into(),
            ..Default::default()
        };
        assert_eq!(gpu_mode_cost("passthrough", &mux), "reboot");
        assert_eq!(gpu_mode_cost("passthrough", &live), "relogin");
        assert_eq!(gpu_mode_cost("performance", &mux), "relogin");
    }

    #[test]
    fn test_read_aq_value() {
        let env = TestEnv::new();
        let p = env.root.join("gpu.conf");
        fs::write(
            &p,
            "# managed\nenv = AQ_DRM_DEVICES,/dev/dri/toren-gpu-0000-01-00-0\n",
        )
        .unwrap();
        assert_eq!(read_aq_value(&p), "/dev/dri/toren-gpu-0000-01-00-0");
        assert_eq!(read_aq_value(env.root.join("missing.conf")), "");
    }

    #[test]
    fn test_would_strand_display() {
        let dgpu_drives = Capability {
            passthrough: Some(Gpu {
                slot: "0000:01:00.0".into(),
                drives_display: true,
                ..Default::default()
            }),
            host: Some(Gpu {
                slot: "0000:65:00.0".into(),
                drives_display: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(would_strand_display(&dgpu_drives));
        let dgpu_free = Capability {
            passthrough: Some(Gpu {
                slot: "0000:01:00.0".into(),
                drives_display: false,
                ..Default::default()
            }),
            host: Some(Gpu {
                slot: "0000:65:00.0".into(),
                drives_display: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!would_strand_display(&dgpu_free));
        let both = Capability {
            passthrough: Some(Gpu {
                slot: "0000:01:00.0".into(),
                drives_display: true,
                ..Default::default()
            }),
            host: Some(Gpu {
                slot: "0000:65:00.0".into(),
                drives_display: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!would_strand_display(&both));
    }
}
