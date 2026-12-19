//! Sysfs capture allowlist used by hardware capture.

use std::fs;
use std::path::Path;

use toren_hardware::probe::{DmiClass, DMI_POLICY};
use walkdir::WalkDir;

const CAPTURE_ALLOW: &[&str] = &[
    "class/dmi/id/{sys_vendor,product_name,product_version,product_family,product_sku,board_vendor,board_name,board_version,chassis_type,bios_vendor,bios_version,bios_date,bios_release,ec_firmware_release,product_uuid}",
    "firmware/devicetree/base/{model,compatible}",
    "bus/pci/devices/*/{vendor,device,class,subsystem_vendor,subsystem_device,revision,modalias,boot_vga,driver,virtfn}",
    "bus/usb/devices/*/{idVendor,idProduct,bcdDevice,manufacturer,product,busnum,devnum,speed,version,driver,authorized}",
    "power/{state,mem_sleep}",
    "firmware/acpi/{platform_profile,platform_profile_choices,pm_profile,bgrt}",
    "firmware/acpi/tables/{APIC,APM,BDAT,BOOT,CSRT,DMAR,DSDT,ECAP,EINJ,ERST,FACP,FPDT,GTDT,HEST,HPET,IBFT,IORT,IVRS,LPIT,MCFG,MSDM,NHLT,PCCT,PMTT,RGRT,SBST,SDEI,SLIC,SLIT,SPCR,STAO,TCPA,TPML,UEFI,VIOT,WAET,WDAT,WDDT,WDRT,WSMT,XENV}",
    "class/backlight/*/max_brightness",
    "class/drm/*/{edid,status,modes,enabled,dpms,connector_id}",
    "modules.alias",
];

pub fn capture_allowed(relative: &str) -> bool {
    if relative.starts_with("class/dmi/id/") {
        return false;
    }
    CAPTURE_ALLOW.iter().any(|pattern| glob_match(pattern, relative))
}

pub fn dmi_capturable(name: &str) -> bool {
    match DMI_POLICY.iter().find(|(n, _)| *n == name).map(|(_, c)| *c) {
        Some(DmiClass::Kept) | Some(DmiClass::Mapped) => true,
        _ => false,
    }
}

pub fn glob_match(pattern: &str, value: &str) -> bool {
    let mut alternatives = vec![pattern.to_string()];
    if let Some(open) = pattern.find('{') {
        let Some(close_rel) = pattern[open..].find('}') else {
            return false;
        };
        let close = open + close_rel;
        let prefix = &pattern[..open];
        let suffix = &pattern[close + 1..];
        alternatives = pattern[open + 1..close]
            .split(',')
            .map(|choice| format!("{prefix}{choice}{suffix}"))
            .collect();
    }
    alternatives.iter().any(|alt| {
        let p: Vec<&str> = alt.split('/').collect();
        let v: Vec<&str> = value.split('/').collect();
        segments_match(&p, &v)
    })
}

fn segments_match(pattern: &[&str], value: &[&str]) -> bool {
    if pattern.len() != value.len() {
        return false;
    }
    pattern
        .iter()
        .zip(value.iter())
        .all(|(p, v)| *p == "*" || p == v)
}

pub fn capture(root: &str, out: &str) -> Result<(usize, usize), String> {
    let mut captured = 0usize;
    let mut skipped = 0usize;
    for entry in WalkDir::new(root).into_iter() {
        let Ok(entry) = entry else {
            continue;
        };
        if entry.file_type().is_dir() {
            continue;
        }
        let relative = match entry.path().strip_prefix(root) {
            Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };
        if relative.starts_with("class/dmi/id/") {
            let name = Path::new(&relative)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !dmi_capturable(&name) {
                skipped += 1;
                continue;
            }
        } else if !capture_allowed(&relative) {
            skipped += 1;
            continue;
        }
        let Ok(data) = fs::read(entry.path()) else {
            continue;
        };
        let target = Path::new(out).join(&relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target, data).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o444));
        }
        captured += 1;
    }
    Ok((captured, skipped))
}
