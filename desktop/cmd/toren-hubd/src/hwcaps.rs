use crate::error::{err, Result};
use crate::util::{file_exists, look_path};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub level: String,
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Gpu {
    pub slot: String,
    pub model: String,
    pub driver: String,
    pub class: String,
    #[serde(rename = "vramMb")]
    pub vram_mb: i32,
    #[serde(rename = "iommuGroup")]
    pub iommu_group: i32,
    #[serde(rename = "drivesDisplay")]
    pub drives_display: bool,
    #[serde(rename = "groupIsolated")]
    pub group_isolated: bool,
    pub functions: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Capability {
    pub chassis: String,
    pub mux: String,
    pub cpu: String,
    pub host: Option<Gpu>,
    pub passthrough: Option<Gpu>,
    pub enabled: bool,
    pub strategy: String,
    pub verdict: String,
    pub checks: Vec<Check>,
    #[serde(rename = "ramTotalMb")]
    pub ram_total_mb: i32,
    #[serde(rename = "ramFreeMb")]
    pub ram_free_mb: i32,
    #[serde(rename = "vmReady")]
    pub vm_ready: bool,
    pub qemu: bool,
    pub kvm: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GpuRecord {
    #[serde(default)]
    pub slot: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub card: String,
    #[serde(default)]
    pub driver: String,
    #[serde(default)]
    pub vram: i64,
    #[serde(default)]
    pub connected: i32,
    #[serde(default)]
    pub model: String,
}

#[derive(Clone, Debug, Default)]
pub struct Tooling {
    pub qemu: bool,
    pub libvirt: bool,
    pub ovmf: bool,
    pub swtpm: bool,
    pub looking_glass: bool,
    pub kvmfr: bool,
    pub hook: bool,
}

#[derive(Clone, Debug, Default)]
pub struct CapInputs {
    pub records: Vec<GpuRecord>,
    pub cpu_vendor: String,
    pub cpu_virt: bool,
    pub kvm: bool,
    pub iommu_on: bool,
    pub group_of: HashMap<String, i32>,
    pub group_members: HashMap<i32, Vec<String>>,
    pub chassis: String,
    pub ram_total_mb: i32,
    pub ram_free_mb: i32,
    pub tooling: Tooling,
    pub in_libvirt_group: bool,
}

pub static GPU_DETECT_TIMEOUT: Mutex<Duration> = Mutex::new(Duration::from_secs(12));

pub fn gpu_detect_timeout() -> Duration {
    *GPU_DETECT_TIMEOUT.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_gpu_detect_timeout(d: Duration) {
    *GPU_DETECT_TIMEOUT.lock().unwrap_or_else(|e| e.into_inner()) = d;
}

pub fn sysfs_root() -> String {
    match std::env::var("ASURA_SYSFS_ROOT") {
        Ok(r) if !r.is_empty() => r,
        _ => "/".into(),
    }
}

pub fn build_capability(input: &CapInputs) -> Capability {
    let mut c = Capability {
        chassis: input.chassis.clone(),
        cpu: input.cpu_vendor.clone(),
        ram_total_mb: input.ram_total_mb,
        ram_free_mb: input.ram_free_mb,
        mux: "none".into(),
        ..Default::default()
    };
    let mut igpu = Vec::new();
    let mut dgpu = Vec::new();
    for r in &input.records {
        let g = gpu_from_record(r, input);
        if g.class == "discrete" || g.class == "egpu" {
            dgpu.push(g);
        } else {
            igpu.push(g);
        }
    }
    if !dgpu.is_empty() {
        c.passthrough = Some(dgpu[0].clone());
    }
    if !igpu.is_empty() {
        c.host = Some(igpu[0].clone());
    } else if dgpu.len() > 1 {
        c.host = Some(dgpu[1].clone());
    }
    if input.chassis == "laptop" {
        if let Some(pass) = &c.passthrough {
            c.mux = if pass.drives_display {
                "present-dgpu".into()
            } else if c.host.as_ref().map(|h| h.drives_display).unwrap_or(false) {
                "present-igpu".into()
            } else {
                "unknown".into()
            };
        }
    }
    let (checks, hard_fail) = build_checks(input, c.host.as_ref(), c.passthrough.as_ref());
    c.checks = checks;
    c.enabled = tooling_missing(&input.tooling).is_empty() && input.iommu_on;
    c.vm_ready = input.tooling.qemu && input.kvm;
    c.qemu = input.tooling.qemu;
    c.kvm = input.kvm;
    let (strategy, verdict) = decide(input, c.host.as_ref(), c.passthrough.as_ref(), hard_fail);
    c.strategy = strategy;
    c.verdict = verdict;
    c
}

fn gpu_from_record(r: &GpuRecord, input: &CapInputs) -> Gpu {
    let mut g = Gpu {
        slot: r.slot.clone(),
        model: pretty_model(&r.model),
        driver: r.driver.clone(),
        class: r.class.clone(),
        vram_mb: (r.vram / 1024 / 1024) as i32,
        drives_display: r.connected == 1,
        iommu_group: -1,
        ..Default::default()
    };
    if let Some(&grp) = input.group_of.get(&r.slot) {
        g.iommu_group = grp;
        let prefix = pci_prefix(&r.slot);
        let mut others = false;
        if let Some(members) = input.group_members.get(&grp) {
            for m in members {
                if pci_prefix(m) == prefix {
                    g.functions.push(m.clone());
                } else {
                    others = true;
                }
            }
        }
        g.functions.sort();
        g.group_isolated = !others;
    }
    g
}

pub fn pretty_model(s: &str) -> String {
    let orig = s.trim().to_string();
    let mut out = orig.clone();
    let re_bracket = Regex::new(r"\[([^\]]*(?:GeForce|Radeon|RX|RTX|GTX|Arc|Iris|UHD|HD Graphics)[^\]]*)\]").unwrap();
    let re_vendor = Regex::new(r"(?i)(NVIDIA Corporation|Advanced Micro Devices, Inc\.|Intel Corporation|\[AMD/ATI\])\s*").unwrap();
    let re_rev = Regex::new(r"\s*\(rev [^)]*\)").unwrap();
    let re_suffix = Regex::new(r"(?i)\s*(Max-Q|Mobile|/ ?Mobile|/ ?Max-Q).*$").unwrap();
    if let Some(c) = re_bracket.captures(&out) {
        out = c[1].to_string();
    } else {
        out = re_vendor.replace_all(&out, "").into_owned();
    }
    out = re_rev.replace_all(&out, "").into_owned();
    out = re_suffix.replace_all(&out, "").into_owned();
    out = out.trim().to_string();
    if out.is_empty() {
        orig
    } else {
        out
    }
}

fn pci_prefix(slot: &str) -> String {
    match slot.rfind('.') {
        Some(i) => slot[..i].to_string(),
        None => slot.to_string(),
    }
}

fn build_checks(input: &CapInputs, host: Option<&Gpu>, pass: Option<&Gpu>) -> (Vec<Check>, bool) {
    let mut checks = Vec::new();
    let mut hard_fail = false;
    if input.cpu_virt {
        checks.push(Check {
            id: "cpu-virt".into(),
            level: "ok".into(),
            label: "CPU virtualization".into(),
            value: format!("{} enabled", input.cpu_vendor),
            hint: String::new(),
        });
    } else {
        hard_fail = true;
        checks.push(Check {
            id: "cpu-virt".into(),
            level: "fail".into(),
            label: "CPU virtualization".into(),
            value: "unavailable".into(),
            hint: "Enable SVM (AMD) or VT-x (Intel) in firmware.".into(),
        });
    }
    if input.kvm {
        checks.push(Check {
            id: "kvm".into(),
            level: "ok".into(),
            label: "KVM".into(),
            value: "/dev/kvm present".into(),
            hint: String::new(),
        });
    } else {
        hard_fail = true;
        checks.push(Check {
            id: "kvm".into(),
            level: "fail".into(),
            label: "KVM".into(),
            value: "/dev/kvm missing".into(),
            hint: "Enable virtualization in firmware; load the kvm modules.".into(),
        });
    }
    if input.iommu_on {
        checks.push(Check {
            id: "iommu".into(),
            level: "ok".into(),
            label: "IOMMU".into(),
            value: "enabled".into(),
            hint: String::new(),
        });
    } else {
        hard_fail = true;
        checks.push(Check {
            id: "iommu".into(),
            level: "fail".into(),
            label: "IOMMU".into(),
            value: "off".into(),
            hint: "Enable IOMMU / VT-d / AMD-Vi in firmware.".into(),
        });
    }
    if let (Some(h), Some(p)) = (host, pass) {
        checks.push(Check {
            id: "two-gpus".into(),
            level: "ok".into(),
            label: "Two GPUs".into(),
            value: format!("{} + {}", h.class, p.class),
            hint: String::new(),
        });
    } else {
        hard_fail = true;
        checks.push(Check {
            id: "two-gpus".into(),
            level: "fail".into(),
            label: "Two GPUs".into(),
            value: "single GPU".into(),
            hint: "Passthrough needs a second GPU to keep the host alive; single-GPU is not supported.".into(),
        });
    }
    if let Some(p) = pass {
        if p.group_isolated {
            checks.push(Check {
                id: "iommu-isolation".into(),
                level: "ok".into(),
                label: "dGPU isolation".into(),
                value: format!("group {} isolated", p.iommu_group),
                hint: String::new(),
            });
        } else {
            checks.push(Check {
                id: "iommu-isolation".into(),
                level: "warn".into(),
                label: "dGPU isolation".into(),
                value: format!("group {} shared", p.iommu_group),
                hint: "Other devices share the dGPU's IOMMU group; they would be pulled into the VM.".into(),
            });
        }
        match () {
            _ if !p.drives_display => checks.push(Check {
                id: "display-owner".into(),
                level: "ok".into(),
                label: "Display".into(),
                value: format!("host runs on {}", host_label(host)),
                hint: String::new(),
            }),
            _ if input.chassis == "laptop" => checks.push(Check {
                id: "display-owner".into(),
                level: "warn".into(),
                label: "Display".into(),
                value: "dGPU drives the panel".into(),
                hint: "Your screen is wired to the discrete GPU. Switch to Hybrid GPU mode in the BIOS/firmware (look for GPU Mode, MUX, or Hybrid/Optimus) and reboot, so the built-in GPU drives it.".into(),
            }),
            _ if host.map(|h| h.drives_display).unwrap_or(false) => checks.push(Check {
                id: "display-owner".into(),
                level: "warn".into(),
                label: "Display".into(),
                value: "dGPU drives a monitor".into(),
                hint: "Toren moves to the other GPU on the next login.".into(),
            }),
            _ => {
                hard_fail = true;
                checks.push(Check {
                    id: "display-owner".into(),
                    level: "fail".into(),
                    label: "Display".into(),
                    value: "only display is on the dGPU".into(),
                    hint: "Connect a monitor to the other GPU, or the host would go headless.".into(),
                });
            }
        }
    }
    if input.ram_total_mb >= 8192 && input.ram_free_mb >= 4096 {
        checks.push(Check {
            id: "ram".into(),
            level: "ok".into(),
            label: "Memory".into(),
            value: format!("{} MB free", input.ram_free_mb),
            hint: String::new(),
        });
    } else {
        checks.push(Check {
            id: "ram".into(),
            level: "warn".into(),
            label: "Memory".into(),
            value: format!("{} MB free", input.ram_free_mb),
            hint: "A VM wants 8 GB+; close apps or lower the VM's RAM.".into(),
        });
    }
    let miss = tooling_missing(&input.tooling);
    if miss.is_empty() {
        checks.push(Check {
            id: "tooling".into(),
            level: "ok".into(),
            label: "Virtualization stack".into(),
            value: "installed".into(),
            hint: String::new(),
        });
    } else if !input.tooling.qemu {
        checks.push(Check {
            id: "tooling".into(),
            level: "warn".into(),
            label: "Virtualization stack".into(),
            value: "QEMU not installed".into(),
            hint: "A plain VM needs QEMU: apt install qemu-system-x86.".into(),
        });
    } else {
        checks.push(Check {
            id: "tooling".into(),
            level: "warn".into(),
            label: "Passthrough stack".into(),
            value: format!("missing: {} (passthrough only)", miss.join(", ")),
            hint: "Only for the GPU-passthrough VM; plain VMs need none of it. Looking Glass and the kvmfr module are not in the Ubuntu archive.".into(),
        });
    }
    if input.tooling.libvirt {
        if input.in_libvirt_group {
            checks.push(Check {
                id: "session".into(),
                level: "ok".into(),
                label: "libvirt access".into(),
                value: "active".into(),
                hint: String::new(),
            });
        } else {
            checks.push(Check {
                id: "session".into(),
                level: "warn".into(),
                label: "libvirt access".into(),
                value: "log in again".into(),
                hint: "You were added to the libvirt group; log out and back in before launching the VM.".into(),
            });
        }
    }
    (checks, hard_fail)
}

fn decide(input: &CapInputs, host: Option<&Gpu>, pass: Option<&Gpu>, hard_fail: bool) -> (String, String) {
    if hard_fail || host.is_none() || pass.is_none() {
        return ("none".into(), "incapable".into());
    }
    let host = host.unwrap();
    let pass = pass.unwrap();
    let strategy = if !pass.drives_display {
        "live-bind"
    } else if input.chassis == "laptop" {
        "mux-reboot"
    } else if host.drives_display {
        "relogin-then-bind"
    } else {
        return ("none".into(), "incapable".into());
    };
    if !tooling_missing(&input.tooling).is_empty() || !input.iommu_on {
        return (strategy.into(), "needs-setup".into());
    }
    match strategy {
        "live-bind" => {
            if !input.in_libvirt_group {
                (strategy.into(), "needs-relogin".into())
            } else {
                (strategy.into(), "ready".into())
            }
        }
        "relogin-then-bind" => (strategy.into(), "needs-relogin".into()),
        "mux-reboot" => (strategy.into(), "needs-reboot".into()),
        _ => (strategy.into(), "needs-setup".into()),
    }
}

fn tooling_missing(t: &Tooling) -> Vec<String> {
    let mut m = Vec::new();
    if !t.qemu {
        m.push("qemu".into());
    }
    if !t.libvirt {
        m.push("libvirt".into());
    }
    if !t.ovmf {
        m.push("ovmf".into());
    }
    if !t.swtpm {
        m.push("swtpm".into());
    }
    if !t.looking_glass {
        m.push("looking-glass".into());
    }
    if !t.kvmfr {
        m.push("kvmfr".into());
    }
    if !t.hook {
        m.push("libvirt-hook".into());
    }
    m
}

fn host_label(host: Option<&Gpu>) -> String {
    match host {
        None => "the other GPU".into(),
        Some(h) if h.class == "integrated" => "the iGPU".into(),
        Some(h) => h.model.clone(),
    }
}

pub fn detect_capability() -> Result<Capability> {
    let root = sysfs_root();
    let mut input = CapInputs {
        group_of: HashMap::new(),
        group_members: HashMap::new(),
        ..Default::default()
    };
    let recs = gpu_records_from_tool()?;
    input.records = recs.clone();
    let (vendor, virt) = read_cpu_virt(&root);
    input.cpu_vendor = vendor;
    input.cpu_virt = virt;
    input.kvm = file_exists(Path::new(&root).join("dev/kvm"));
    input.iommu_on = dir_has_entries(Path::new(&root).join("sys/kernel/iommu_groups"));
    input.chassis = read_chassis(&root);
    let (tot, free) = read_meminfo(&root);
    input.ram_total_mb = tot;
    input.ram_free_mb = free;
    for r in &recs {
        if let Some(grp) = read_iommu_group(&root, &r.slot) {
            input.group_of.insert(r.slot.clone(), grp);
            input
                .group_members
                .entry(grp)
                .or_insert_with(|| read_group_members(&root, grp));
        }
    }
    input.tooling = detect_tooling(&root);
    input.in_libvirt_group = user_in_group("libvirt");
    Ok(build_capability(&input))
}

fn user_in_group(name: &str) -> bool {
    let Ok(c_name) = std::ffi::CString::new(name) else {
        return false;
    };
    let grp = unsafe { libc::getgrnam(c_name.as_ptr()) };
    if grp.is_null() {
        return false;
    }
    let want = unsafe { (*grp).gr_gid };
    let n = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if n <= 0 {
        return false;
    }
    let mut gids = vec![0 as libc::gid_t; n as usize];
    let got = unsafe { libc::getgroups(n, gids.as_mut_ptr()) };
    if got < 0 {
        return false;
    }
    gids.iter().any(|&g| g == want)
}

pub fn gpu_records_from_tool() -> Result<Vec<GpuRecord>> {
    let bin = std::env::var("ASURA_GPU_BIN").unwrap_or_else(|_| "toren-gpu".into());
    let timeout = gpu_detect_timeout();
    let mut cmd = Command::new(&bin);
    cmd.args(["detect", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| err(e.to_string()))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let pid = child.id() as i32;
                    unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    }
                    let _ = child.wait();
                    return Err(err(format!("{bin} detect timed out after {timeout:?}")));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(err(e.to_string())),
        }
    }
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut stdout);
    }
    if let Some(mut err_pipe) = child.stderr.take() {
        let _ = err_pipe.read_to_end(&mut stderr);
    }
    let status = child.wait().map_err(|e| err(e.to_string()))?;
    if !status.success() {
        return Err(err(format!("{bin} detect failed")));
    }
    let s = String::from_utf8_lossy(&stdout);
    let trimmed = s.trim();
    if trimmed.is_empty() || !trimmed.starts_with('[') {
        let head: String = trimmed.chars().take(80).collect();
        return Err(err(format!(
            "{bin} detect --json did not return JSON (out-of-date {bin}?): {head:?}"
        )));
    }
    let _ = stderr;
    serde_json::from_slice(&stdout).map_err(|e| err(e.to_string()))
}

pub fn read_cpu_virt(root: &str) -> (String, bool) {
    let path = Path::new(root).join("proc/cpuinfo");
    let Ok(f) = fs::File::open(path) else {
        return (String::new(), false);
    };
    let mut vendor = String::new();
    let mut virt = false;
    for line in BufReader::new(f).lines().flatten() {
        if vendor.is_empty() && line.starts_with("vendor_id") {
            if line.contains("AuthenticAMD") {
                vendor = "AMD".into();
            } else if line.contains("GenuineIntel") {
                vendor = "Intel".into();
            }
        }
        if !virt && line.starts_with("flags") && (line.contains(" svm") || line.contains(" vmx")) {
            virt = true;
        }
    }
    (vendor, virt)
}

pub fn read_chassis(root: &str) -> String {
    if let Ok(b) = fs::read(Path::new(root).join("sys/class/dmi/id/chassis_type")) {
        match String::from_utf8_lossy(&b).trim() {
            "8" | "9" | "10" | "11" | "14" | "30" | "31" | "32" => return "laptop".into(),
            "3" | "4" | "5" | "6" | "7" | "13" | "23" | "24" | "25" => return "desktop".into(),
            _ => {}
        }
    }
    let ps = Path::new(root).join("sys/class/power_supply");
    if dir_has_entries(&ps) {
        if let Ok(entries) = fs::read_dir(&ps) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().starts_with("BAT") {
                    return "laptop".into();
                }
            }
        }
    }
    "desktop".into()
}

pub fn read_meminfo(root: &str) -> (i32, i32) {
    let path = Path::new(root).join("proc/meminfo");
    let Ok(f) = fs::File::open(path) else {
        return (0, 0);
    };
    let mut total = 0;
    let mut free = 0;
    for line in BufReader::new(f).lines().flatten() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }
        let kb: i32 = fields[1].parse().unwrap_or(0);
        match fields[0] {
            "MemTotal:" => total = kb / 1024,
            "MemAvailable:" => free = kb / 1024,
            _ => {}
        }
    }
    (total, free)
}

pub fn read_iommu_group(root: &str, slot: &str) -> Option<i32> {
    let link = Path::new(root).join("sys/bus/pci/devices").join(slot).join("iommu_group");
    let target = fs::read_link(link).ok()?;
    target.file_name()?.to_str()?.parse().ok()
}

pub fn read_group_members(root: &str, group: i32) -> Vec<String> {
    let dir = Path::new(root)
        .join("sys/kernel/iommu_groups")
        .join(group.to_string())
        .join("devices");
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut members: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    members.sort();
    members
}

fn detect_tooling(root: &str) -> Tooling {
    Tooling {
        qemu: look_path("qemu-system-x86_64").is_some(),
        libvirt: look_path("virsh").is_some(),
        ovmf: ovmf_present(root),
        swtpm: look_path("swtpm").is_some(),
        looking_glass: look_path("looking-glass-client").is_some(),
        kvmfr: kvmfr_present(root),
        hook: hook_installed(root),
    }
}

fn ovmf_present(root: &str) -> bool {
    [
        "usr/share/edk2/x64/OVMF_CODE.4m.fd",
        "usr/share/edk2/x64/OVMF_CODE.fd",
        "usr/share/edk2-ovmf/x64/OVMF_CODE.fd",
        "usr/share/OVMF/OVMF_CODE.fd",
    ]
    .iter()
    .any(|p| file_exists(Path::new(root).join(p)))
}

fn kvmfr_present(root: &str) -> bool {
    if file_exists(Path::new(root).join("dev/kvmfr0"))
        || dir_has_entries(Path::new(root).join("sys/module/kvmfr"))
    {
        return true;
    }
    look_path("looking-glass-client").is_some()
        && Command::new("modinfo")
            .arg("kvmfr")
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
}

fn hook_installed(root: &str) -> bool {
    fs::read_to_string(Path::new(root).join("etc/libvirt/hooks/qemu"))
        .map(|s| s.contains("toren"))
        .unwrap_or(false)
}

fn dir_has_entries(p: impl AsRef<Path>) -> bool {
    fs::read_dir(p).map(|mut d| d.next().is_some()).unwrap_or(false)
}

pub fn run_hwcaps(_args: &[String]) -> Result<()> {
    crate::util::print_json(&detect_capability()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    fn base_inputs() -> CapInputs {
        let mut input = CapInputs {
            cpu_vendor: "AMD".into(),
            cpu_virt: true,
            kvm: true,
            iommu_on: true,
            chassis: "desktop".into(),
            ram_total_mb: 32000,
            ram_free_mb: 16000,
            in_libvirt_group: true,
            tooling: Tooling {
                qemu: true,
                libvirt: true,
                ovmf: true,
                swtpm: true,
                looking_glass: true,
                kvmfr: true,
                hook: true,
            },
            ..Default::default()
        };
        input.records = vec![
            GpuRecord {
                slot: "0000:01:00.0".into(),
                class: "discrete".into(),
                driver: "nvidia".into(),
                vram: 8 << 30,
                connected: 0,
                model: "RTX 4060".into(),
                ..Default::default()
            },
            GpuRecord {
                slot: "0000:00:02.0".into(),
                class: "integrated".into(),
                driver: "amdgpu".into(),
                vram: 512 << 20,
                connected: 1,
                model: "Radeon 780M".into(),
                ..Default::default()
            },
        ];
        input.group_of.insert("0000:01:00.0".into(), 14);
        input
            .group_members
            .insert(14, vec!["0000:01:00.0".into(), "0000:01:00.1".into()]);
        input
    }

    fn level_of(checks: &[Check], id: &str) -> String {
        checks
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.level.clone())
            .unwrap_or_default()
    }

    #[test]
    fn test_build_capability_verdicts() {
        let cases: Vec<(&str, fn(&mut CapInputs), &str, &str)> = vec![
            ("desktop dgpu free, stack ready", |_| {}, "live-bind", "ready"),
            (
                "laptop hybrid, dgpu free",
                |input| input.chassis = "laptop".into(),
                "live-bind",
                "ready",
            ),
            (
                "laptop mux on dgpu",
                |input| {
                    input.chassis = "laptop".into();
                    input.records[0].connected = 1;
                    input.records[1].connected = 0;
                },
                "mux-reboot",
                "needs-reboot",
            ),
            (
                "desktop dgpu drives a monitor",
                |input| {
                    input.records[0].connected = 1;
                    input.records[1].connected = 1;
                },
                "relogin-then-bind",
                "needs-relogin",
            ),
            (
                "desktop only display on dgpu",
                |input| {
                    input.records[0].connected = 1;
                    input.records[1].connected = 0;
                },
                "none",
                "incapable",
            ),
            (
                "single gpu",
                |input| {
                    input.records.truncate(1);
                },
                "none",
                "incapable",
            ),
            (
                "no cpu virtualization",
                |input| input.cpu_virt = false,
                "none",
                "incapable",
            ),
            (
                "intel iommu off",
                |input| {
                    input.cpu_vendor = "Intel".into();
                    input.iommu_on = false;
                },
                "none",
                "incapable",
            ),
            (
                "stack not installed",
                |input| {
                    input.tooling.qemu = false;
                    input.tooling.looking_glass = false;
                },
                "live-bind",
                "needs-setup",
            ),
            (
                "not yet in libvirt group",
                |input| input.in_libvirt_group = false,
                "live-bind",
                "needs-relogin",
            ),
        ];
        for (name, mutate, want_strategy, want_verdict) in cases {
            let mut input = base_inputs();
            mutate(&mut input);
            let got = build_capability(&input);
            assert_eq!(got.strategy, want_strategy, "{name} strategy");
            assert_eq!(got.verdict, want_verdict, "{name} verdict");
        }
    }

    #[test]
    fn test_iommu_isolation_and_functions() {
        let mut input = base_inputs();
        input.group_members.insert(
            14,
            vec![
                "0000:01:00.0".into(),
                "0000:01:00.1".into(),
                "0000:02:00.0".into(),
            ],
        );
        let got = build_capability(&input);
        let pass = got.passthrough.expect("passthrough");
        assert!(!pass.group_isolated);
        assert_eq!(pass.functions.len(), 2);
        assert_eq!(got.verdict, "ready");
        assert_eq!(level_of(&got.checks, "iommu-isolation"), "warn");
    }

    #[test]
    fn test_host_and_passthrough_selection() {
        let got = build_capability(&base_inputs());
        assert_eq!(got.host.unwrap().slot, "0000:00:02.0");
        assert_eq!(got.passthrough.unwrap().slot, "0000:01:00.0");
    }

    #[test]
    fn test_sysfs_readers() {
        let env = TestEnv::new();
        let root = env.root.join("sysroot");
        let write = |rel: &str, content: &str| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, content).unwrap();
        };
        write("proc/cpuinfo", "vendor_id\t: AuthenticAMD\nflags\t\t: fpu vme svm lahf_lm\n");
        write("proc/meminfo", "MemTotal:       32000000 kB\nMemAvailable:   16000000 kB\n");
        write("sys/class/dmi/id/chassis_type", "10\n");
        write("sys/kernel/iommu_groups/14/devices/0000:01:00.0", "");
        write("sys/kernel/iommu_groups/14/devices/0000:01:00.1", "");
        fs::create_dir_all(root.join("sys/bus/pci/devices/0000:01:00.0")).unwrap();
        std::os::unix::fs::symlink(
            "/x/kernel/iommu_groups/14",
            root.join("sys/bus/pci/devices/0000:01:00.0/iommu_group"),
        )
        .unwrap();
        write("dev/kvm", "");
        let root_s = root.to_str().unwrap();
        assert_eq!(read_cpu_virt(root_s), ("AMD".into(), true));
        assert_eq!(read_meminfo(root_s), (31250, 15625));
        assert_eq!(read_chassis(root_s), "laptop");
        assert_eq!(read_iommu_group(root_s, "0000:01:00.0"), Some(14));
        assert_eq!(read_group_members(root_s, 14).len(), 2);
        assert!(file_exists(root.join("dev/kvm")));
    }

    #[test]
    fn test_pretty_model() {
        let cases = [
            (
                "NVIDIA Corporation AD107M [GeForce RTX 4060 Max-Q / Mobile]",
                "GeForce RTX 4060",
            ),
            ("Advanced Micro Devices, Inc. [AMD/ATI] Phoenix1", "Phoenix1"),
            (
                "Intel Corporation Raptor Lake-S GT1 [UHD Graphics 770]",
                "UHD Graphics 770",
            ),
            (
                "Advanced Micro Devices, Inc. [AMD/ATI] Navi 31 [Radeon RX 7900 XTX]",
                "Radeon RX 7900 XTX",
            ),
            ("GeForce RTX 4060", "GeForce RTX 4060"),
            ("", ""),
        ];
        for (input, want) in cases {
            assert_eq!(pretty_model(input), want, "{input}");
        }
    }

    #[test]
    fn test_gpu_records_from_tool_timeout() {
        let mut env = TestEnv::new();
        let bin = env.root.join("toren-gpu");
        fs::write(&bin, "#!/bin/sh\nsleep 30\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        env.set("ASURA_GPU_BIN", bin.to_str().unwrap());
        let old = gpu_detect_timeout();
        set_gpu_detect_timeout(Duration::from_millis(150));
        let start = Instant::now();
        let err = gpu_records_from_tool().unwrap_err();
        set_gpu_detect_timeout(old);
        assert!(start.elapsed() < Duration::from_secs(5), "{err}");
    }

    #[test]
    fn test_gpu_records_from_tool_rejects_non_json() {
        let mut env = TestEnv::new();
        let bin = env.root.join("toren-gpu");
        fs::write(&bin, "#!/bin/sh\necho 'CARD    PCI    CLASS'\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        env.set("ASURA_GPU_BIN", bin.to_str().unwrap());
        let err = gpu_records_from_tool().unwrap_err().to_string();
        assert!(err.contains("did not return JSON"), "{err}");
    }
}
