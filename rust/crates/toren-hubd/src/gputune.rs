use crate::error::{err, Result};
use crate::gpumode::toren_gpu_bin;
use crate::hwcaps::{gpu_records_from_tool, pretty_model, sysfs_root};
use crate::util::{file_exists, print_json, run_best_effort};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tunable {
    pub gpu: String,
    pub id: String,
    pub label: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub current: f64,
    #[serde(default, skip_serializing_if = "is_zero", rename = "stepBy")]
    pub step_by: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    pub risk: String,
    pub src: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub desc: String,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Clone, Debug, Default)]
pub struct OdRange {
    pub min_mhz: i32,
    pub max_mhz: i32,
    pub cur_min: i32,
    pub cur_max: i32,
}

#[derive(Clone, Debug, Default)]
pub struct AmdCap {
    pub cur_uw: i32,
    pub max_uw: i32,
    pub def_uw: i32,
}

#[derive(Clone, Debug, Default)]
pub struct NvInfo {
    pub power_supported: bool,
    pub power_min_w: f64,
    pub power_max_w: f64,
    pub power_cur_w: f64,
    pub power_def_w: f64,
    pub persistence: bool,
    pub clock_max_gr: i32,
    pub clock_cur_gr: i32,
}

#[derive(Clone, Debug, Default)]
pub struct GpuProbe {
    pub slot: String,
    pub card: String,
    pub driver: String,
    pub model: String,
    pub class: String,
    pub amd_perf_level: String,
    pub amd_cap: Option<AmdCap>,
    pub amd_od: Option<OdRange>,
    pub amd_fan: bool,
    pub intel_min_mhz: i32,
    pub intel_max_mhz: i32,
    pub intel_rp0: i32,
    pub nv: Option<NvInfo>,
}

#[derive(Clone, Debug, Default)]
pub struct PlatformProfile {
    pub choices: Vec<String>,
    pub current: String,
}

#[derive(Clone, Debug, Default)]
pub struct TuneInputs {
    pub gpus: Vec<GpuProbe>,
    pub platform: Option<PlatformProfile>,
}

pub fn run_gpu_tune(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("gpu tune needs caps|get|set|reset"));
    }
    match args[0].as_str() {
        "caps" | "get" => print_json(&build_tunables(&detect_tune())),
        "set" => {
            if args.len() < 4 {
                return Err(err("gpu tune set needs <gpu> <id> <value>"));
            }
            tune_set(&args[1], &args[2], args[3].clone())
        }
        "reset" => {
            let gpu = args.get(1).map(|s| s.as_str()).unwrap_or("");
            tune_reset(gpu)
        }
        "preset" => crate::gpupreset::run_gpu_preset(&args[1..]),
        _ => Err(err("gpu tune needs caps|get|set|reset|preset")),
    }
}

pub fn build_tunables(input: &TuneInputs) -> Vec<Tunable> {
    let mut out = Vec::new();
    for g in &input.gpus {
        if g.nv.is_some() {
            out.extend(nvidia_tunables(g));
        }
        if g.driver == "amdgpu" {
            out.extend(amd_tunables(g));
        }
        if g.driver == "i915" || g.driver == "xe" {
            out.extend(intel_tunables(g));
        }
    }
    for t in &mut out {
        t.desc = if t.risk == "advanced" {
            "Advanced · per session, can misbehave".into()
        } else {
            "Applies now, resets on reboot".into()
        };
    }
    out
}

fn nvidia_tunables(g: &GpuProbe) -> Vec<Tunable> {
    let nv = g.nv.as_ref().unwrap();
    let mut out = Vec::new();
    if nv.power_supported && nv.power_max_w > nv.power_min_w {
        out.push(Tunable {
            gpu: g.slot.clone(),
            id: "power_limit".into(),
            label: "Power limit".into(),
            kind: "slider".into(),
            unit: "W".into(),
            min: nv.power_min_w,
            max: nv.power_max_w,
            current: nv.power_cur_w,
            risk: "safe".into(),
            src: "nvidia-smi -pl".into(),
            ..Default::default()
        });
    }
    out.push(Tunable {
        gpu: g.slot.clone(),
        id: "persistence".into(),
        label: "Persistence mode".into(),
        kind: "toggle".into(),
        value: bool_str(nv.persistence),
        risk: "safe".into(),
        src: "nvidia-smi -pm".into(),
        ..Default::default()
    });
    if nv.clock_max_gr > 0 {
        out.push(Tunable {
            gpu: g.slot.clone(),
            id: "clock_lock".into(),
            label: "Max core clock".into(),
            kind: "slider".into(),
            unit: "MHz".into(),
            min: 300.0,
            max: nv.clock_max_gr as f64,
            current: nv.clock_cur_gr as f64,
            risk: "advanced".into(),
            src: "nvidia-smi -lgc".into(),
            ..Default::default()
        });
    }
    out
}

fn amd_tunables(g: &GpuProbe) -> Vec<Tunable> {
    let mut out = Vec::new();
    if !g.amd_perf_level.is_empty() {
        out.push(Tunable {
            gpu: g.slot.clone(),
            id: "perf_level".into(),
            label: "Performance level".into(),
            kind: "segment".into(),
            options: vec!["auto".into(), "low".into(), "high".into()],
            value: normalize_perf(&g.amd_perf_level),
            risk: "safe".into(),
            src: "power_dpm_force_performance_level".into(),
            ..Default::default()
        });
    }
    if let Some(cap) = &g.amd_cap {
        if cap.max_uw > 0 {
            out.push(Tunable {
                gpu: g.slot.clone(),
                id: "power_cap".into(),
                label: "Power cap".into(),
                kind: "slider".into(),
                unit: "W".into(),
                min: 1.0,
                max: cap.max_uw as f64 / 1e6,
                current: cap.cur_uw as f64 / 1e6,
                risk: "safe".into(),
                src: "hwmon/power1_cap".into(),
                ..Default::default()
            });
        }
    }
    if let Some(od) = &g.amd_od {
        if od.max_mhz > od.min_mhz {
            out.push(Tunable {
                gpu: g.slot.clone(),
                id: "sclk_od".into(),
                label: "Max GPU clock".into(),
                kind: "slider".into(),
                unit: "MHz".into(),
                min: od.min_mhz as f64,
                max: od.max_mhz as f64,
                current: od.cur_max as f64,
                risk: "advanced".into(),
                src: "pp_od_clk_voltage".into(),
                ..Default::default()
            });
        }
    }
    if g.amd_fan {
        out.push(Tunable {
            gpu: g.slot.clone(),
            id: "fan_pct".into(),
            label: "Fan speed".into(),
            kind: "slider".into(),
            unit: "%".into(),
            min: 0.0,
            max: 100.0,
            current: 0.0,
            risk: "advanced".into(),
            src: "hwmon/pwm1".into(),
            ..Default::default()
        });
    }
    out
}

fn intel_tunables(g: &GpuProbe) -> Vec<Tunable> {
    if g.intel_max_mhz <= 0 {
        return Vec::new();
    }
    let top = if g.intel_rp0 > 0 {
        g.intel_rp0
    } else {
        g.intel_max_mhz
    };
    vec![Tunable {
        gpu: g.slot.clone(),
        id: "gt_freq".into(),
        label: "Max GPU clock".into(),
        kind: "slider".into(),
        unit: "MHz".into(),
        min: g.intel_min_mhz as f64,
        max: top as f64,
        current: g.intel_max_mhz as f64,
        risk: "advanced".into(),
        src: "gt_max_freq_mhz".into(),
        ..Default::default()
    }]
}

pub fn detect_tune() -> TuneInputs {
    let root = sysfs_root();
    let mut input = TuneInputs::default();
    if let Ok(recs) = gpu_records_from_tool() {
        for r in recs {
            let mut g = GpuProbe {
                slot: r.slot,
                card: r.card,
                driver: r.driver.clone(),
                model: pretty_model(&r.model),
                class: r.class,
                ..Default::default()
            };
            match r.driver.as_str() {
                "amdgpu" => read_amd(&root, &mut g),
                "i915" | "xe" => read_intel(&root, &mut g),
                "nvidia" => g.nv = Some(read_nvidia(&g.slot)),
                _ => {}
            }
            input.gpus.push(g);
        }
    }
    input.platform = read_platform(&root);
    input
}

fn amd_dev_dir(root: &str, card: &str) -> PathBuf {
    Path::new(root).join("sys/class/drm").join(card).join("device")
}

fn read_amd(root: &str, g: &mut GpuProbe) {
    let dev = amd_dev_dir(root, &g.card);
    g.amd_perf_level = read_trim(dev.join("power_dpm_force_performance_level"));
    if let Some(od) = parse_od(&read_file(dev.join("pp_od_clk_voltage"))) {
        g.amd_od = Some(od);
    }
    let hw = first_hwmon(&dev);
    if !hw.as_os_str().is_empty() {
        let cur = atoi_trim(&read_trim(hw.join("power1_cap")));
        let max = atoi_trim(&read_trim(hw.join("power1_cap_max")));
        let def = atoi_trim(&read_trim(hw.join("power1_cap_default")));
        if max > 0 {
            g.amd_cap = Some(AmdCap {
                cur_uw: cur,
                max_uw: max,
                def_uw: def,
            });
        }
        if file_exists(hw.join("pwm1_enable")) {
            g.amd_fan = true;
        }
    }
}

fn read_intel(root: &str, g: &mut GpuProbe) {
    let dev = amd_dev_dir(root, &g.card);
    g.intel_min_mhz = atoi_trim(&read_trim(dev.join("gt_min_freq_mhz")));
    g.intel_max_mhz = atoi_trim(&read_trim(dev.join("gt_max_freq_mhz")));
    g.intel_rp0 = atoi_trim(&read_trim(dev.join("gt_RP0_freq_mhz")));
}

fn read_nvidia(slot: &str) -> NvInfo {
    let mut nv = NvInfo::default();
    let Ok(out) = Command::new("nvidia-smi")
        .args([
            "-i",
            slot,
            "--query-gpu=power.management,power.limit,power.min_limit,power.max_limit,power.default_limit,persistence_mode,clocks.current.graphics,clocks.max.graphics",
            "--format=csv,noheader,nounits",
        ])
        .output()
    else {
        return nv;
    };
    if !out.status.success() {
        return nv;
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let f: Vec<String> = line
        .trim()
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();
    if f.len() < 8 {
        return nv;
    }
    nv.power_supported = f[0].eq_ignore_ascii_case("Supported");
    nv.power_cur_w = atof_trim(&f[1]);
    nv.power_min_w = atof_trim(&f[2]);
    nv.power_max_w = atof_trim(&f[3]);
    nv.power_def_w = atof_trim(&f[4]);
    nv.persistence = f[5].eq_ignore_ascii_case("Enabled");
    nv.clock_cur_gr = atoi_trim(&f[6]);
    nv.clock_max_gr = atoi_trim(&f[7]);
    nv
}

fn read_platform(root: &str) -> Option<PlatformProfile> {
    let choices: Vec<String> = read_trim(Path::new(root).join("sys/firmware/acpi/platform_profile_choices"))
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let current = read_trim(Path::new(root).join("sys/firmware/acpi/platform_profile"));
    if choices.is_empty() {
        None
    } else {
        Some(PlatformProfile { choices, current })
    }
}

fn tune_set(gpu: &str, id: &str, mut value: String) -> Result<()> {
    let input = detect_tune();
    let tunables = build_tunables(&input);
    let Some(t) = find_tunable(&tunables, gpu, id) else {
        return Err(err(format!(
            "no tunable {id:?} on {gpu} (this hardware does not expose it)"
        )));
    };
    match t.kind.as_str() {
        "segment" => {
            if !in_list(&t.options, &value) {
                return Err(err(format!("{id} must be one of {}", t.options.join("|"))));
            }
        }
        "toggle" => {
            if value != "on" && value != "off" {
                return Err(err(format!("{id} must be one of [on off]")));
            }
        }
        _ => {
            let v: f64 = value.parse().map_err(|_| err(format!("{id} needs a number")))?;
            value = trim_trailing_zero(clampf(v, t.min, t.max));
        }
    }
    if unsafe { libc::geteuid() } != 0 {
        return crate::util::escalate_self(&["gpu", "tune", "set", gpu, id, &value]);
    }
    apply_knob(&input, gpu, id, &value)?;
    print_json(&serde_json::json!({"gpu": gpu, "id": id, "value": value}))
}

fn tune_reset(gpu: &str) -> Result<()> {
    if unsafe { libc::geteuid() } != 0 {
        if gpu.is_empty() {
            return crate::util::escalate_self(&["gpu", "tune", "reset"]);
        }
        return crate::util::escalate_self(&["gpu", "tune", "reset", gpu]);
    }
    let input = detect_tune();
    for g in &input.gpus {
        if !gpu.is_empty() && g.slot != gpu {
            continue;
        }
        reset_gpu(g);
    }
    print_json(&serde_json::json!({"reset": or_all(gpu)}))
}

pub fn apply_knob(input: &TuneInputs, gpu: &str, id: &str, value: &str) -> Result<()> {
    if gpu == "platform" {
        return write_sysfs(
            Path::new(&sysfs_root()).join("sys/firmware/acpi/platform_profile"),
            value,
        );
    }
    let Some(g) = find_gpu(&input.gpus, gpu) else {
        return Err(err(format!("unknown gpu {gpu}")));
    };
    let dev = amd_dev_dir(&sysfs_root(), &g.card);
    match id {
        "power_limit" => run_err("nvidia-smi", &["-i", &g.slot, "-pl", &trim_dot(value)]),
        "persistence" => run_err("nvidia-smi", &["-pm", &bool_num(value)]),
        "clock_lock" => run_err(
            "nvidia-smi",
            &["-i", &g.slot, "-lgc", &format!("0,{}", trim_dot(value))],
        ),
        "perf_level" => write_sysfs(dev.join("power_dpm_force_performance_level"), value),
        "power_cap" => {
            let uw = (atof_trim(value) * 1e6) as i32;
            write_sysfs(first_hwmon(&dev).join("power1_cap"), &uw.to_string())
        }
        "sclk_od" => amd_set_max_sclk(&dev, &trim_dot(value)),
        "fan_pct" => amd_set_fan(&dev, atoi_trim(&trim_dot(value))),
        _ => Err(err(format!("cannot apply {id}"))),
    }
}

fn reset_gpu(g: &GpuProbe) {
    let dev = amd_dev_dir(&sysfs_root(), &g.card);
    match g.driver.as_str() {
        "nvidia" => {
            if let Some(nv) = &g.nv {
                if nv.power_def_w > 0.0 {
                    run_best_effort("nvidia-smi", &["-i", &g.slot, "-pl", &(nv.power_def_w as i32).to_string()]);
                }
            }
            run_best_effort("nvidia-smi", &["-i", &g.slot, "-rgc"]);
            run_best_effort("nvidia-smi", &["-i", &g.slot, "-rmc"]);
            run_best_effort("nvidia-smi", &["-pm", "0"]);
        }
        "amdgpu" => {
            if g.amd_od.is_some() {
                let _ = write_sysfs(dev.join("pp_od_clk_voltage"), "r");
                let _ = write_sysfs(dev.join("pp_od_clk_voltage"), "c");
            }
            if g.amd_fan {
                let _ = write_sysfs(first_hwmon(&dev).join("pwm1_enable"), "2");
            }
            if let Some(cap) = &g.amd_cap {
                if cap.def_uw > 0 {
                    let _ = write_sysfs(first_hwmon(&dev).join("power1_cap"), &cap.def_uw.to_string());
                }
            }
            let _ = write_sysfs(dev.join("power_dpm_force_performance_level"), "auto");
        }
        _ => {}
    }
}

fn amd_set_max_sclk(dev: &Path, mhz: &str) -> Result<()> {
    write_sysfs(dev.join("power_dpm_force_performance_level"), "manual")?;
    let od = dev.join("pp_od_clk_voltage");
    write_sysfs(&od, &format!("s 1 {mhz}"))?;
    write_sysfs(od, "c")
}

fn amd_set_fan(dev: &Path, pct: i32) -> Result<()> {
    let hw = first_hwmon(dev);
    if hw.as_os_str().is_empty() {
        return Err(err("no hwmon fan on this GPU"));
    }
    write_sysfs(hw.join("pwm1_enable"), "1")?;
    let duty = clamp_int(pct * 255 / 100, 0, 255);
    write_sysfs(hw.join("pwm1"), &duty.to_string())
}

pub fn parse_od(s: &str) -> Option<OdRange> {
    if s.is_empty() {
        return None;
    }
    let mut od = OdRange::default();
    let mut seen = false;
    let mut section = "";
    for line in s.split('\n') {
        let line = line.trim();
        if line.starts_with("OD_SCLK") {
            section = "sclk";
        } else if line.starts_with("OD_RANGE") {
            section = "range";
        } else if section == "sclk" && line.starts_with("0:") {
            od.cur_min = mhz_of(line);
        } else if section == "sclk" && line.starts_with("1:") {
            od.cur_max = mhz_of(line);
        } else if section == "range" && line.starts_with("SCLK:") {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 3 {
                od.min_mhz = mhz_word(f[1]);
                od.max_mhz = mhz_word(f[2]);
                seen = true;
            }
        }
    }
    if seen {
        Some(od)
    } else {
        None
    }
}

fn mhz_of(line: &str) -> i32 {
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 2 {
        0
    } else {
        mhz_word(f[1])
    }
}

fn mhz_word(w: &str) -> i32 {
    let w = w.trim().trim_end_matches("Mhz").trim_end_matches("MHz").trim_end_matches("mhz");
    let digits: String = w.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

fn first_hwmon(dev: &Path) -> PathBuf {
    let Ok(entries) = fs::read_dir(dev.join("hwmon")) else {
        return PathBuf::new();
    };
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().starts_with("hwmon") {
            return dev.join("hwmon").join(e.file_name());
        }
    }
    PathBuf::new()
}

fn write_sysfs(path: impl AsRef<Path>, content: &str) -> Result<()> {
    fs::write(path.as_ref(), content).map_err(|e| err(format!("write {}: {e}", path.as_ref().display())))
}

fn run_err(name: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(name)
        .args(args)
        .output()
        .map_err(|e| err(format!("{name}: {e}")))?;
    if out.status.success() {
        Ok(())
    } else {
        let mut combined = out.stdout;
        combined.extend_from_slice(&out.stderr);
        Err(err(format!(
            "{name}: {}: {}",
            out.status,
            String::from_utf8_lossy(&combined).trim()
        )))
    }
}

pub fn read_file(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

pub fn read_trim(path: impl AsRef<Path>) -> String {
    read_file(path).trim().to_string()
}

pub fn atoi_trim(s: &str) -> i32 {
    s.trim().parse().unwrap_or(0)
}

pub fn atof_trim(s: &str) -> f64 {
    s.trim().parse().unwrap_or(0.0)
}

pub fn clampf(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn clamp_int(v: i32, lo: i32, hi: i32) -> i32 {
    v.max(lo).min(hi)
}

pub fn normalize_perf(s: &str) -> String {
    match s.trim() {
        "auto" | "low" | "high" => s.trim().to_string(),
        _ => "auto".into(),
    }
}

fn bool_str(b: bool) -> String {
    if b {
        "on".into()
    } else {
        "off".into()
    }
}

fn bool_num(v: &str) -> String {
    if v == "on" || v == "1" || v == "true" {
        "1".into()
    } else {
        "0".into()
    }
}

fn trim_dot(v: &str) -> String {
    match v.find('.') {
        Some(i) => v[..i].to_string(),
        None => v.to_string(),
    }
}

pub fn find_tunable<'a>(ts: &'a [Tunable], gpu: &str, id: &str) -> Option<&'a Tunable> {
    ts.iter().find(|t| t.gpu == gpu && t.id == id)
}

fn find_gpu<'a>(gs: &'a [GpuProbe], slot: &str) -> Option<&'a GpuProbe> {
    gs.iter().find(|g| g.slot == slot)
}

pub fn in_list(ss: &[String], s: &str) -> bool {
    ss.iter().any(|x| x == s)
}

fn or_all(s: &str) -> &str {
    if s.is_empty() {
        "all"
    } else {
        s
    }
}

pub fn trim_trailing_zero(f: f64) -> String {
    let s = format!("{f}");
    s
}

#[allow(dead_code)]
fn _bin() -> String {
    toren_gpu_bin()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;

    fn has<'a>(ts: &'a [Tunable], gpu: &str, id: &str) -> Option<&'a Tunable> {
        find_tunable(ts, gpu, id)
    }

    #[test]
    fn test_build_tunables_nvidia() {
        let input = TuneInputs {
            gpus: vec![GpuProbe {
                slot: "0000:01:00.0".into(),
                driver: "nvidia".into(),
                nv: Some(NvInfo {
                    power_supported: true,
                    power_min_w: 5.0,
                    power_max_w: 125.0,
                    power_cur_w: 80.0,
                    power_def_w: 80.0,
                    persistence: false,
                    clock_max_gr: 3105,
                    clock_cur_gr: 675,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ts = build_tunables(&input);
        let pl = has(&ts, "0000:01:00.0", "power_limit").unwrap();
        assert_eq!(pl.max, 125.0);
        assert_eq!(pl.kind, "slider");
        assert!(has(&ts, "0000:01:00.0", "persistence").is_some());
        assert_eq!(has(&ts, "0000:01:00.0", "clock_lock").unwrap().risk, "advanced");
    }

    #[test]
    fn test_build_tunables_nvidia_no_power() {
        let input = TuneInputs {
            gpus: vec![GpuProbe {
                slot: "0000:01:00.0".into(),
                driver: "nvidia".into(),
                nv: Some(NvInfo {
                    power_supported: false,
                    clock_max_gr: 0,
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ts = build_tunables(&input);
        assert!(has(&ts, "0000:01:00.0", "power_limit").is_none());
        assert!(has(&ts, "0000:01:00.0", "clock_lock").is_none());
    }

    #[test]
    fn test_build_tunables_amd() {
        let input = TuneInputs {
            gpus: vec![GpuProbe {
                slot: "0000:65:00.0".into(),
                driver: "amdgpu".into(),
                amd_perf_level: "auto".into(),
                amd_od: Some(OdRange {
                    min_mhz: 800,
                    max_mhz: 2799,
                    cur_min: 800,
                    cur_max: 2799,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ts = build_tunables(&input);
        assert_eq!(has(&ts, "0000:65:00.0", "perf_level").unwrap().kind, "segment");
        let od = has(&ts, "0000:65:00.0", "sclk_od").unwrap();
        assert_eq!(od.min, 800.0);
        assert_eq!(od.max, 2799.0);
        assert_eq!(od.risk, "advanced");
        assert!(has(&ts, "0000:65:00.0", "power_cap").is_none());
        assert!(has(&ts, "0000:65:00.0", "fan_pct").is_none());
    }

    #[test]
    fn test_build_tunables_platform_not_offered() {
        let input = TuneInputs {
            platform: Some(PlatformProfile {
                choices: vec!["quiet".into(), "balanced".into(), "performance".into()],
                current: "balanced".into(),
            }),
            ..Default::default()
        };
        let ts = build_tunables(&input);
        assert!(has(&ts, "platform", "thermal").is_none());
        assert!(ts.is_empty());
    }

    #[test]
    fn test_build_tunables_empty() {
        let ts = build_tunables(&TuneInputs {
            gpus: vec![GpuProbe {
                slot: "x".into(),
                driver: "nouveau".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(ts.is_empty());
    }

    #[test]
    fn test_parse_od() {
        let s = "OD_SCLK:\n0:        800Mhz\n1:       2799Mhz\nOD_RANGE:\nSCLK:     800Mhz       2799Mhz\n";
        let od = parse_od(s).unwrap();
        assert_eq!(od.min_mhz, 800);
        assert_eq!(od.max_mhz, 2799);
        assert_eq!(od.cur_max, 2799);
        assert!(parse_od("").is_none());
        assert!(parse_od("OD_SCLK:\n0: 800Mhz\n").is_none());
    }

    #[test]
    fn test_clamp_and_validate() {
        assert_eq!(clampf(200.0, 5.0, 125.0), 125.0);
        assert_eq!(clampf(1.0, 5.0, 125.0), 5.0);
        assert!(in_list(&["auto".into(), "low".into(), "high".into()], "low"));
        assert!(!in_list(&["auto".into(), "low".into(), "high".into()], "turbo"));
    }

    #[test]
    fn test_apply_knob_fake_sysfs() {
        let mut env = TestEnv::new();
        let root = env.root.join("sysroot");
        env.set("ASURA_SYSFS_ROOT", root.to_str().unwrap());
        let dev = root.join("sys/class/drm/card0/device");
        let hw = dev.join("hwmon/hwmon3");
        fs::create_dir_all(&hw).unwrap();
        let seed = |p: &Path, c: &str| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        };
        seed(&dev.join("power_dpm_force_performance_level"), "auto");
        seed(
            &dev.join("pp_od_clk_voltage"),
            "OD_SCLK:\n0: 800Mhz\n1: 2799Mhz\nOD_RANGE:\nSCLK: 800Mhz 2799Mhz\n",
        );
        seed(&hw.join("power1_cap"), "15000000");
        seed(&hw.join("pwm1_enable"), "2");
        seed(&hw.join("pwm1"), "0");
        seed(&root.join("sys/firmware/acpi/platform_profile"), "balanced");
        let input = TuneInputs {
            gpus: vec![GpuProbe {
                slot: "0000:65:00.0".into(),
                card: "card0".into(),
                driver: "amdgpu".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        apply_knob(&input, "0000:65:00.0", "perf_level", "high").unwrap();
        assert_eq!(read_trim(dev.join("power_dpm_force_performance_level")), "high");
        apply_knob(&input, "0000:65:00.0", "power_cap", "12").unwrap();
        assert_eq!(read_trim(hw.join("power1_cap")), "12000000");
        apply_knob(&input, "0000:65:00.0", "fan_pct", "50").unwrap();
        assert_eq!(read_trim(hw.join("pwm1_enable")), "1");
        assert_eq!(read_trim(hw.join("pwm1")), "127");
        apply_knob(&input, "0000:65:00.0", "sclk_od", "2600").unwrap();
        assert_eq!(read_trim(dev.join("pp_od_clk_voltage")), "c");
        assert_eq!(read_trim(dev.join("power_dpm_force_performance_level")), "manual");
        apply_knob(&input, "platform", "thermal", "quiet").unwrap();
        assert_eq!(read_trim(root.join("sys/firmware/acpi/platform_profile")), "quiet");
    }

    #[test]
    fn test_normalize_perf() {
        for (input, want) in [
            ("auto", "auto"),
            ("low", "low"),
            ("high", "high"),
            ("manual", "auto"),
            ("profile_peak", "auto"),
        ] {
            assert_eq!(normalize_perf(input), want);
        }
    }
}
