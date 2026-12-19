use crate::daemonclient::daemon_call;
use crate::error::{err, Result};
use crate::gputune::Tunable;
use crate::util::{first_non_empty, look_path, print_json, tty_run, unavailable};
use serde::Deserialize;
use std::process::Command;

const TOREN_POWER_BIN: &str = "toren-power";

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CpuCaps {
    #[serde(default, rename = "activeProfile")]
    pub active_profile: String,
    #[serde(default)]
    pub profiles: Vec<String>,
    #[serde(default)]
    pub cpu: CpuKnobCaps,
    #[serde(default)]
    pub battery: Option<BatteryCaps>,
    #[serde(default)]
    pub aspm: Option<SegmentCap>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BatteryCaps {
    #[serde(default, rename = "chargeLimit")]
    pub charge_limit: Option<SliderCap>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CpuKnobCaps {
    #[serde(default)]
    pub governor: Option<SegmentCap>,
    #[serde(default)]
    pub epp: Option<SegmentCap>,
    #[serde(default, rename = "maxFreqPct")]
    pub max_freq_pct: Option<SliderCap>,
    #[serde(default, rename = "platformProfile")]
    pub platform_profile: Option<SegmentCap>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SegmentCap {
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub current: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SliderCap {
    #[serde(default)]
    pub min: f64,
    #[serde(default)]
    pub max: f64,
    #[serde(default)]
    pub current: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ProfileDef {
    #[serde(default)]
    pub governor: String,
    #[serde(default)]
    pub epp: String,
    #[serde(default, rename = "maxFreqPct")]
    pub max_freq_pct: Option<i32>,
    #[serde(default, rename = "platformProfile")]
    pub platform_profile: String,
}

pub fn run_cpu(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("cpu needs caps|active|switch|set"));
    }
    if args[0] == "switch" {
        if args.len() < 2 {
            return Err(err("cpu switch needs <profile>"));
        }
        return cpu_switch(&args[1]);
    }
    if look_path(TOREN_POWER_BIN).is_none() {
        return unavailable(
            &format!("cpu {}", args[0]),
            &format!("{TOREN_POWER_BIN} is not installed"),
            &args[1..],
        );
    }
    match args[0].as_str() {
        "caps" => {
            let profile = args.get(1).map(|s| s.as_str()).unwrap_or("");
            cpu_caps_report(profile)
        }
        "active" => cpu_active_report(),
        "set" => {
            if args.len() < 4 {
                return Err(err("cpu set needs <scope> <id> <value>"));
            }
            cpu_set(&args[1], &args[2], &args[3])
        }
        _ => Err(err("cpu needs caps|active|switch|set")),
    }
}

fn cpu_switch(profile: &str) -> Result<()> {
    daemon_call::<serde_json::Value>(
        "powerprofiles.setProfile",
        Some(&serde_json::json!({"profile": profile})),
        None,
    )
}

fn cpu_caps_report(profile: &str) -> Result<()> {
    let caps = read_capabilities()?;
    let profile = if profile.is_empty() {
        caps.active_profile.as_str()
    } else {
        profile
    };
    print_json(&cpu_tunables(&caps, &read_profile_def(profile)))
}

fn cpu_active_report() -> Result<()> {
    let caps = read_capabilities()?;
    print_json(&serde_json::json!({
        "activeProfile": caps.active_profile,
        "profiles": caps.profiles,
    }))
}

fn read_capabilities() -> Result<CpuCaps> {
    let out = Command::new(TOREN_POWER_BIN)
        .args(["capabilities", "--json"])
        .output()
        .map_err(|e| err(format!("toren-power capabilities: {e}")))?;
    if !out.status.success() {
        return Err(err(format!("toren-power capabilities: {}", out.status)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| err(format!("parse capabilities: {e}")))
}

fn read_profile_def(profile: &str) -> ProfileDef {
    if profile.is_empty() {
        return ProfileDef::default();
    }
    let Ok(out) = Command::new(TOREN_POWER_BIN)
        .args(["profile", "get", profile])
        .output()
    else {
        return ProfileDef::default();
    };
    if !out.status.success() {
        return ProfileDef::default();
    }
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

pub fn cpu_tunables(caps: &CpuCaps, def: &ProfileDef) -> Vec<Tunable> {
    const CPU_DESC: &str = "Persists · re-applies on profile switch";
    const BAT_DESC: &str = "Persists · re-applies at login";
    let mut out = Vec::new();
    if let Some(c) = &caps.cpu.governor {
        out.push(Tunable {
            gpu: "cpu".into(),
            id: "governor".into(),
            label: "Governor".into(),
            kind: "segment".into(),
            options: c.options.clone(),
            value: first_non_empty(&[&def.governor, &c.current]),
            risk: "safe".into(),
            src: "scaling_governor".into(),
            desc: CPU_DESC.into(),
            ..Default::default()
        });
    }
    if let Some(c) = &caps.cpu.epp {
        out.push(Tunable {
            gpu: "cpu".into(),
            id: "epp".into(),
            label: "Energy preference".into(),
            kind: "segment".into(),
            options: c.options.clone(),
            value: first_non_empty(&[&def.epp, &c.current]),
            risk: "safe".into(),
            src: "energy_performance_preference".into(),
            desc: CPU_DESC.into(),
            ..Default::default()
        });
    }
    if let Some(c) = &caps.cpu.max_freq_pct {
        let mut cur = c.current;
        if let Some(p) = def.max_freq_pct {
            cur = p as f64;
        }
        out.push(Tunable {
            gpu: "cpu".into(),
            id: "maxFreqPct".into(),
            label: "Max frequency".into(),
            kind: "slider".into(),
            unit: "%".into(),
            min: c.min,
            max: c.max,
            current: cur,
            risk: "safe".into(),
            src: "scaling_max_freq".into(),
            desc: CPU_DESC.into(),
            ..Default::default()
        });
    }
    if let Some(c) = &caps.cpu.platform_profile {
        out.push(Tunable {
            gpu: "cpu".into(),
            id: "platformProfile".into(),
            label: "Thermal profile".into(),
            kind: "segment".into(),
            options: c.options.clone(),
            value: first_non_empty(&[&def.platform_profile, &c.current]),
            risk: "safe".into(),
            src: "platform_profile".into(),
            desc: CPU_DESC.into(),
            ..Default::default()
        });
    }
    if let Some(bat) = &caps.battery {
        if let Some(cl) = &bat.charge_limit {
            out.push(Tunable {
                gpu: "battery".into(),
                id: "chargeLimit".into(),
                label: "Charge limit".into(),
                kind: "slider".into(),
                unit: "%".into(),
                min: cl.min,
                max: cl.max,
                current: cl.current,
                risk: "safe".into(),
                src: "charge_control_end_threshold".into(),
                desc: BAT_DESC.into(),
                ..Default::default()
            });
        }
    }
    if let Some(aspm) = &caps.aspm {
        out.push(Tunable {
            gpu: "battery".into(),
            id: "aspm".into(),
            label: "PCIe ASPM".into(),
            kind: "segment".into(),
            options: aspm.options.clone(),
            value: aspm.current.clone(),
            risk: "safe".into(),
            src: "pcie_aspm/parameters/policy".into(),
            desc: BAT_DESC.into(),
            ..Default::default()
        });
    }
    out
}

pub fn cpu_set(scope: &str, id: &str, value: &str) -> Result<()> {
    match scope {
        "battery" => match id {
            "chargeLimit" => tty_run(TOREN_POWER_BIN, &["charge-limit", "set", value]),
            "aspm" => tty_run(TOREN_POWER_BIN, &["aspm", "set", value]),
            _ => Err(err(format!("unknown battery knob: {id}"))),
        },
        "idle" => Err(err(
            "idle timeouts are the org.toren.desktop idle keys; hypridle reads them, not this verb",
        )),
        _ => tty_run(TOREN_POWER_BIN, &["profile", "set", scope, id, value]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_CAPS: &str = r#"{
  "activeProfile": "power-saver",
  "profiles": ["power-saver","balanced","performance"],
  "cpu": {
    "governor":        {"options":["performance","powersave"],"current":"powersave"},
    "epp":             {"options":["default","performance","balance_performance","balance_power","power"],"current":"power"},
    "maxFreqPct":      {"min":20,"max":100,"current":76},
    "platformProfile": {"options":["quiet","balanced","performance"],"current":"quiet"}
  },
  "battery": {"chargeLimit":{"min":50,"max":100,"current":80}},
  "aspm":    {"options":["default","performance","powersave","powersupersave"],"current":"default"}
}"#;
    const NO_PLATFORM: &str = r#"{
  "activeProfile": "balanced",
  "profiles": ["power-saver","balanced","performance"],
  "cpu": {
    "governor":   {"options":["performance","powersave"],"current":"powersave"},
    "epp":        {"options":["default","power"],"current":"power"},
    "maxFreqPct": {"min":20,"max":100,"current":100}
  },
  "battery": {"chargeLimit":{"min":50,"max":100,"current":80}},
  "aspm":    {"options":["default","powersave"],"current":"default"}
}"#;
    const NO_BATTERY: &str = r#"{
  "activeProfile": "performance",
  "cpu": {
    "governor":   {"options":["performance","powersave"],"current":"performance"},
    "epp":        {"options":["performance","power"],"current":"performance"},
    "maxFreqPct": {"min":20,"max":100,"current":100}
  },
  "aspm": {"options":["default","powersave"],"current":"default"}
}"#;
    const NO_ASPM: &str = r#"{
  "activeProfile": "balanced",
  "cpu": {
    "governor":   {"options":["performance","powersave"],"current":"powersave"},
    "epp":        {"options":["default","power"],"current":"power"},
    "maxFreqPct": {"min":20,"max":100,"current":85}
  },
  "battery": {"chargeLimit":{"min":50,"max":100,"current":60}}
}"#;

    fn must_caps(s: &str) -> CpuCaps {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn test_cpu_tunables_shape() {
        let cases = [
            (
                FULL_CAPS,
                vec![
                    "governor",
                    "epp",
                    "maxFreqPct",
                    "platformProfile",
                    "chargeLimit",
                    "aspm",
                ],
            ),
            (
                NO_PLATFORM,
                vec!["governor", "epp", "maxFreqPct", "chargeLimit", "aspm"],
            ),
            (NO_BATTERY, vec!["governor", "epp", "maxFreqPct", "aspm"]),
            (
                NO_ASPM,
                vec!["governor", "epp", "maxFreqPct", "chargeLimit"],
            ),
        ];
        for (caps, want) in cases {
            let got = cpu_tunables(&must_caps(caps), &ProfileDef::default());
            assert_eq!(got.len(), want.len());
            for (i, id) in want.iter().enumerate() {
                assert_eq!(got[i].id, *id);
            }
        }
    }

    #[test]
    fn test_cpu_tunables_kinds_units_slots() {
        let got = cpu_tunables(&must_caps(FULL_CAPS), &ProfileDef::default());
        let m: std::collections::HashMap<_, _> = got.into_iter().map(|t| (t.id.clone(), t)).collect();
        let want = [
            ("governor", "cpu", "segment", ""),
            ("epp", "cpu", "segment", ""),
            ("maxFreqPct", "cpu", "slider", "%"),
            ("platformProfile", "cpu", "segment", ""),
            ("chargeLimit", "battery", "slider", "%"),
            ("aspm", "battery", "segment", ""),
        ];
        for (id, gpu, kind, unit) in want {
            let tu = m.get(id).unwrap();
            assert_eq!(tu.gpu, gpu);
            assert_eq!(tu.kind, kind);
            assert_eq!(tu.unit, unit);
            assert_eq!(tu.risk, "safe");
            assert!(!tu.desc.is_empty() && !tu.src.is_empty());
        }
        assert_eq!(m["governor"].options, vec!["performance", "powersave"]);
        assert_eq!(m["aspm"].options[0], "default");
        assert_eq!(m["maxFreqPct"].min, 20.0);
        assert_eq!(m["chargeLimit"].min, 50.0);
    }

    #[test]
    fn test_stored_value_overrides_live() {
        let def = ProfileDef {
            governor: "performance".into(),
            max_freq_pct: Some(60),
            ..Default::default()
        };
        let got = cpu_tunables(&must_caps(FULL_CAPS), &def);
        let m: std::collections::HashMap<_, _> = got.into_iter().map(|t| (t.id.clone(), t)).collect();
        assert_eq!(m["governor"].value, "performance");
        assert_eq!(m["maxFreqPct"].current, 60.0);
        assert_eq!(m["epp"].value, "power");
        assert_eq!(m["platformProfile"].value, "quiet");
    }

    #[test]
    fn test_battery_knobs_ignore_profile_def() {
        let def = ProfileDef {
            governor: "performance".into(),
            max_freq_pct: Some(55),
            ..Default::default()
        };
        let got = cpu_tunables(&must_caps(FULL_CAPS), &def);
        let m: std::collections::HashMap<_, _> = got.into_iter().map(|t| (t.id.clone(), t)).collect();
        assert_eq!(m["chargeLimit"].current, 80.0);
        assert_eq!(m["aspm"].value, "default");
    }

    #[test]
    fn test_cpu_tunables_never_idle() {
        let caps = must_caps(
            r#"{
  "profiles": ["balanced"],
  "cpu": {"governor": {"options": ["powersave"], "current": "powersave"}},
  "idle": {"enabled": true, "battery": {"dimSec": 120}, "ac": {"dimSec": 300}}
}"#,
        );
        let got = cpu_tunables(&caps, &ProfileDef::default());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "governor");
        assert!(got.iter().all(|t| t.gpu != "idle"));
        assert!(cpu_set("idle", "enabled", "on").is_err());
    }
}
