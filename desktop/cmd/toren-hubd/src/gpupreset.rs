use crate::error::{err, Result};
use crate::gputune::{
    apply_knob, build_tunables, clampf, detect_tune, in_list, trim_trailing_zero, Tunable,
};
use crate::util::{config_home, print_json};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PresetEntry {
    #[serde(default)]
    pub gpu: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Preset {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub entries: Vec<PresetEntry>,
}

fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            name: "Quiet".into(),
            builtin: true,
            entries: vec![
                PresetEntry {
                    gpu: "platform".into(),
                    id: "thermal".into(),
                    value: "quiet".into(),
                },
                PresetEntry {
                    gpu: String::new(),
                    id: "perf_level".into(),
                    value: "low".into(),
                },
            ],
        },
        Preset {
            name: "Balanced".into(),
            builtin: true,
            entries: vec![
                PresetEntry {
                    gpu: "platform".into(),
                    id: "thermal".into(),
                    value: "balanced".into(),
                },
                PresetEntry {
                    gpu: String::new(),
                    id: "perf_level".into(),
                    value: "auto".into(),
                },
            ],
        },
        Preset {
            name: "Performance".into(),
            builtin: true,
            entries: vec![
                PresetEntry {
                    gpu: "platform".into(),
                    id: "thermal".into(),
                    value: "performance".into(),
                },
                PresetEntry {
                    gpu: String::new(),
                    id: "perf_level".into(),
                    value: "high".into(),
                },
                PresetEntry {
                    gpu: String::new(),
                    id: "power_limit".into(),
                    value: "max".into(),
                },
                PresetEntry {
                    gpu: String::new(),
                    id: "sclk_od".into(),
                    value: "max".into(),
                },
            ],
        },
    ]
}

pub fn run_gpu_preset(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("gpu tune preset needs list|apply|save|delete"));
    }
    match args[0].as_str() {
        "list" => print_json(&all_presets()),
        "apply" => {
            if args.len() < 2 {
                return Err(err("preset apply needs a name"));
            }
            preset_apply(&args[1])
        }
        "save" => {
            if args.len() < 2 {
                return Err(err("preset save needs a name"));
            }
            preset_save(&args[1])
        }
        "delete" => {
            if args.len() < 2 {
                return Err(err("preset delete needs a name"));
            }
            preset_delete(&args[1])
        }
        _ => Err(err("gpu tune preset needs list|apply|save|delete")),
    }
}

pub fn all_presets() -> Vec<Preset> {
    let mut out = builtin_presets();
    out.extend(load_custom_presets());
    out
}

fn find_preset(name: &str) -> Option<Preset> {
    all_presets().into_iter().find(|p| p.name == name)
}

pub fn resolve_jobs(p: &Preset, tunables: &[Tunable]) -> Vec<PresetEntry> {
    let mut jobs = Vec::new();
    for e in &p.entries {
        for t in tunables {
            if t.id != e.id {
                continue;
            }
            if !e.gpu.is_empty() && t.gpu != e.gpu {
                continue;
            }
            let v = resolve_preset_value(t, &e.value);
            if v.is_empty() {
                continue;
            }
            jobs.push(PresetEntry {
                gpu: t.gpu.clone(),
                id: t.id.clone(),
                value: v,
            });
        }
    }
    jobs
}

pub fn resolve_preset_value(t: &Tunable, sym: &str) -> String {
    match t.kind.as_str() {
        "segment" | "toggle" => {
            if in_list(&t.options, sym) {
                return sym.to_string();
            }
            if t.kind == "toggle" && (sym == "on" || sym == "off") {
                return sym.to_string();
            }
            String::new()
        }
        "slider" => match sym {
            "min" => trim_trailing_zero(t.min),
            "max" => trim_trailing_zero(t.max),
            _ => {
                if let Ok(v) = sym.parse::<f64>() {
                    trim_trailing_zero(clampf(v, t.min, t.max))
                } else {
                    String::new()
                }
            }
        },
        _ => String::new(),
    }
}

fn preset_apply(name: &str) -> Result<()> {
    let Some(p) = find_preset(name) else {
        return Err(err(format!("no preset {name:?}")));
    };
    let input = detect_tune();
    let jobs = resolve_jobs(&p, &build_tunables(&input));
    if jobs.is_empty() {
        return Err(err(format!(
            "preset {name:?} touches nothing this hardware exposes"
        )));
    }
    if unsafe { libc::geteuid() } != 0 {
        return crate::util::escalate_self(&["gpu", "tune", "preset", "apply", name]);
    }
    for j in &jobs {
        apply_knob(&input, &j.gpu, &j.id, &j.value)
            .map_err(|e| err(format!("preset {name:?}: {} {}: {e}", j.gpu, j.id)))?;
    }
    print_json(&serde_json::json!({"applied": name, "jobs": jobs}))
}

fn preset_save(name: &str) -> Result<()> {
    if is_builtin(name) {
        return Err(err(format!("{name:?} is a built-in preset name; pick another")));
    }
    let tunables = build_tunables(&detect_tune());
    let mut entries = Vec::new();
    for t in tunables {
        entries.push(PresetEntry {
            gpu: t.gpu.clone(),
            id: t.id.clone(),
            value: current_value(&t),
        });
    }
    let mut customs = load_custom_presets();
    let mut replaced = false;
    for c in &mut customs {
        if c.name == name {
            c.entries = entries.clone();
            replaced = true;
        }
    }
    if !replaced {
        customs.push(Preset {
            name: name.to_string(),
            entries,
            builtin: false,
        });
    }
    save_custom_presets(&customs)?;
    print_json(&serde_json::json!({"saved": name}))
}

fn preset_delete(name: &str) -> Result<()> {
    let customs: Vec<Preset> = load_custom_presets()
        .into_iter()
        .filter(|p| p.name != name)
        .collect();
    save_custom_presets(&customs)?;
    print_json(&serde_json::json!({"deleted": name}))
}

fn current_value(t: &Tunable) -> String {
    if t.kind == "slider" {
        trim_trailing_zero(t.current)
    } else {
        t.value.clone()
    }
}

pub fn is_builtin(name: &str) -> bool {
    builtin_presets().iter().any(|p| p.name == name)
}

#[derive(Serialize, Deserialize)]
struct PresetFile {
    #[serde(default)]
    presets: Vec<Preset>,
}

fn presets_path() -> PathBuf {
    config_home().join("toren").join("gpu-presets.json")
}

pub fn load_custom_presets() -> Vec<Preset> {
    let Ok(b) = fs::read(presets_path()) else {
        return Vec::new();
    };
    let Ok(mut f) = serde_json::from_slice::<PresetFile>(&b) else {
        return Vec::new();
    };
    for p in &mut f.presets {
        p.builtin = false;
    }
    f.presets
}

pub fn save_custom_presets(ps: &[Preset]) -> Result<()> {
    let p = presets_path();
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir)?;
    }
    let b = serde_json::to_vec_pretty(&PresetFile {
        presets: ps.to_vec(),
    })?;
    fs::write(p, b)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;

    fn find_builtin(name: &str) -> Option<Preset> {
        builtin_presets().into_iter().find(|p| p.name == name)
    }

    #[test]
    fn test_resolve_preset_value() {
        let seg = Tunable {
            kind: "segment".into(),
            options: vec!["auto".into(), "low".into(), "high".into()],
            ..Default::default()
        };
        assert_eq!(resolve_preset_value(&seg, "low"), "low");
        assert_eq!(resolve_preset_value(&seg, "turbo"), "");
        let sl = Tunable {
            kind: "slider".into(),
            min: 5.0,
            max: 125.0,
            ..Default::default()
        };
        assert_eq!(resolve_preset_value(&sl, "max"), "125");
        assert_eq!(resolve_preset_value(&sl, "min"), "5");
        assert_eq!(resolve_preset_value(&sl, "70"), "70");
        assert_eq!(resolve_preset_value(&sl, "quiet"), "");
    }

    #[test]
    fn test_resolve_jobs_generic() {
        let perf = find_builtin("Performance").unwrap();
        let amd = vec![
            Tunable {
                gpu: "0000:65:00.0".into(),
                id: "perf_level".into(),
                kind: "segment".into(),
                options: vec!["auto".into(), "low".into(), "high".into()],
                ..Default::default()
            },
            Tunable {
                gpu: "0000:65:00.0".into(),
                id: "sclk_od".into(),
                kind: "slider".into(),
                min: 800.0,
                max: 2799.0,
                ..Default::default()
            },
        ];
        let jobs = resolve_jobs(&perf, &amd);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].id, "perf_level");
        assert_eq!(jobs[1].id, "sclk_od");
        assert_eq!(jobs[1].value, "2799");
        assert!(resolve_jobs(
            &perf,
            &[Tunable {
                gpu: "x".into(),
                id: "gt_freq".into(),
                kind: "slider".into(),
                min: 300.0,
                max: 1900.0,
                ..Default::default()
            }]
        )
        .is_empty());
    }

    #[test]
    fn test_preset_save_list_delete() {
        let _env = TestEnv::new();
        assert_eq!(all_presets().len(), 3);
        save_custom_presets(&[Preset {
            name: "My OC".into(),
            entries: vec![PresetEntry {
                gpu: "0000:65:00.0".into(),
                id: "sclk_od".into(),
                value: "2700".into(),
            }],
            builtin: false,
        }])
        .unwrap();
        let all = all_presets();
        assert_eq!(all.len(), 4);
        assert_eq!(all[3].name, "My OC");
        assert!(!all[3].builtin);
        assert!(!is_builtin("My OC"));
        let customs: Vec<Preset> = load_custom_presets()
            .into_iter()
            .filter(|p| p.name != "My OC")
            .collect();
        save_custom_presets(&customs).unwrap();
        assert_eq!(all_presets().len(), 3);
    }
}
