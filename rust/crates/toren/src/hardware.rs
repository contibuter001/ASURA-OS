//! `toren hardware` — report, match, lint-profiles, capture. `quirks` stays deferred.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use toren_hardware::lint::{self, Severity};
use toren_hardware::probe::{
    alias_rules, dmi, device_tree, edid, pci, usb, acpi, Fields, Fs, ROOT_DEFAULT,
};
use toren_hardware::redact::{self, Context};
use toren_hardware::report::{self, Format, Input, Options};

use crate::capture::capture;
use crate::flags::{new_flags, parse_flags};
use crate::helpers::{or_none, EXIT_FAIL, EXIT_NO_MATCH, EXIT_OK, EXIT_USAGE};

pub const HARDWARE_USAGE: &str = r#"Usage: toren hardware <subcommand> [flags]

  report           this machine, redacted; safe to paste into an issue
  match            which profile claims this machine, and at what tier
  lint-profiles    check the profile database against the schema rules
  capture          write this machine's raw sysfs tree to a directory
  quirks           model-specific hardware fixes and device tuning

Run a subcommand with --help for its own flags.

Exit codes:
  0  success
  1  the command failed
  2  bad usage
  3  no profile matches this machine, or two profiles conflict
"#;

const REPORT_USAGE: &str = r#"Usage: toren hardware report [flags]

Prints this machine's hardware, redacted. The output is safe to paste into an
issue: serials appear as stable tokens, never in the clear.

  --format text|json|profile   output shape (default text)
  --profile                    shorthand for --format profile
  --deep                       include ACPI-derived facts
  --submit                     prepare redacted report and open prefilled GitHub issue in browser
  --raw                        unredacted dump, local only; refuses under CI
  --out FILE                   write to a file instead of stdout
  --root DIR                   read this sysfs tree instead of /sys
  --profiles DIR               profile database directory
"#;

const MATCH_USAGE: &str = r#"Usage: toren hardware match [flags]

Reports the profile that claims this machine, its support tier, and the
candidates that matched but lost. Exit code 3 means no profile matches, or two
profiles tie and disagree — an answer, not a failure.

  --root DIR        read this sysfs tree instead of /sys
  --profiles DIR    profile database directory
"#;

const LINT_USAGE: &str = r#"Usage: toren hardware lint-profiles [flags]

Checks every profile against the schema rules in system/hardware/README.md, and
warns about pairs of profiles that can select the same machine — the shape that
becomes a conflict once a third arrives.

  --strict          exit non-zero on a warning as well as an error
  --profiles DIR    profile database directory
"#;

const CAPTURE_USAGE: &str = r#"Usage: toren hardware capture --out DIR [flags]

Runs the same readers a live machine does and writes the files they consume, so
a fixture is a machine. Captures are redacted as they are written, so a committed
fixture cannot contain a serial.

  --out DIR     required; the directory to write
  --root DIR    read this sysfs tree instead of /sys
"#;

static PROFILES_OVERRIDE: Mutex<String> = Mutex::new(String::new());
static OPEN_BROWSER: Mutex<Option<fn(&str) -> Result<(), String>>> = Mutex::new(None);

pub fn set_profiles_dir_override(dir: &str) {
    *PROFILES_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = dir.to_string();
}

pub fn set_open_browser(f: Option<fn(&str) -> Result<(), String>>) {
    *OPEN_BROWSER.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn open_browser(url: &str) -> Result<(), String> {
    if let Some(f) = *OPEN_BROWSER.lock().unwrap_or_else(|e| e.into_inner()) {
        return f(url);
    }
    Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn profile_candidates() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Match Go filepath.Join(Dir(exe), "..", share/...), which cleans the hop.
            let installed = dir
                .parent()
                .map(|p| p.join("share/toren/hardware/profiles"))
                .unwrap_or_else(|| dir.join("share/toren/hardware/profiles"));
            candidates.push(installed.to_string_lossy().into());
        }
    }
    candidates.push("/usr/share/toren/hardware/profiles".into());
    candidates.push("system/hardware/profiles".into());
    candidates
}

pub fn resolve_profiles_dir() -> String {
    let over = PROFILES_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !over.is_empty() {
        return over;
    }
    let candidates = profile_candidates();
    for candidate in &candidates {
        if Path::new(candidate).is_dir() {
            return candidate.clone();
        }
    }
    candidates.last().cloned().unwrap_or_else(|| "system/hardware/profiles".into())
}

fn salt_path() -> String {
    if let Ok(base) = env::var("XDG_STATE_HOME") {
        if !base.is_empty() {
            return Path::new(&base)
                .join("toren/hardware/report-salt")
                .to_string_lossy()
                .into();
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return Path::new(&home)
                .join(".local/state/toren/hardware/report-salt")
                .to_string_lossy()
                .into();
        }
    }
    env::temp_dir()
        .join("toren-report-salt")
        .to_string_lossy()
        .into()
}

fn host_context(raw_dmi: &BTreeMap<String, String>, identifiers: Vec<String>) -> Context {
    let mut context = Context {
        raw_dmi: raw_dmi.clone(),
        allowed_identifiers: identifiers,
        ..Context::default()
    };
    if let Ok(hostname) = hostname() {
        context.hostname = hostname;
    }
    context.user = env::var("USER").unwrap_or_default();
    context.logname = env::var("LOGNAME").unwrap_or_default();
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(data) = fs::read_to_string(path) {
            context.machine_ids.push(data.trim().to_string());
        }
    }
    context
}

fn hostname() -> Result<String, String> {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc != 0 {
        return Err("hostname".into());
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
}

fn raw_dmi(root: &str) -> BTreeMap<String, String> {
    let mut raw = BTreeMap::new();
    let dir = Path::new(root).join("class/dmi/id");
    let Ok(entries) = fs::read_dir(dir) else {
        return raw;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            continue;
        }
        if let Ok(data) = fs::read_to_string(entry.path()) {
            raw.insert(
                entry.file_name().to_string_lossy().into_owned(),
                data.trim_end_matches('\n').to_string(),
            );
        }
    }
    raw
}

fn identifiers(devices: &[toren_hardware::probe::Device], usb_devices: &[toren_hardware::probe::UsbDevice]) -> Vec<String> {
    let mut found = Vec::new();
    for device in devices {
        found.push(format!("{}:{}", device.vendor, device.device));
    }
    for device in usb_devices {
        found.push(format!("{}:{}", device.id_vendor, device.id_product));
    }
    found
}

fn merge_device_tree(fields: &mut Fields, tree: &toren_hardware::probe::Tree) {
    for (key, value) in tree.identity_fields() {
        match key.as_str() {
            "product_name" if fields.product_name.is_empty() => fields.product_name = value,
            "sys_vendor" if fields.sys_vendor.is_empty() => fields.sys_vendor = value,
            _ => {}
        }
    }
    if !fields.product_name.is_empty() || !fields.sys_vendor.is_empty() {
        fields.present = true;
    }
}

fn current_kernel_flavour(root: &str) -> String {
    if Path::new(root) != Path::new(ROOT_DEFAULT) {
        return String::new();
    }
    let Ok(data) = fs::read_to_string("/proc/sys/kernel/osrelease") else {
        return String::new();
    };
    let release = data.trim();
    let Some(index) = release.rfind('-') else {
        return String::new();
    };
    if index == 0 {
        return String::new();
    }
    let candidate = &release[index + 1..];
    if candidate.is_empty() || candidate.chars().any(|c| c.is_ascii_digit()) {
        return String::new();
    }
    candidate.to_string()
}

fn detect(root: &str) -> Result<Input, String> {
    let fs = Fs::new(root).map_err(|e| e.to_string())?;
    let mut input = Input {
        kernel_flavour: current_kernel_flavour(root),
        ..Input::default()
    };
    input.dmi = dmi(&fs).map_err(|e| format!("reading DMI: {e}"))?;
    if let Ok(tree) = device_tree(&fs) {
        if tree.present {
            merge_device_tree(&mut input.dmi, &tree);
        }
    }
    let rules = alias_rules(fs.root().join("modules.alias")).map_err(|e| format!("reading modules.alias: {e}"))?;
    input.pci = pci(&fs, &rules).map_err(|e| format!("reading PCI: {e}"))?;
    input.usb = usb(&fs).map_err(|e| format!("reading USB: {e}"))?;
    input.acpi = acpi(&fs).map_err(|e| format!("reading ACPI: {e}"))?;
    input.edid = edid(&fs).map_err(|e| format!("reading EDID: {e}"))?;
    input.raw_dmi = raw_dmi(root);
    input.salt = redact::load_or_create_salt(salt_path()).map_err(|e| e.to_string())?;
    input.host = host_context(&input.raw_dmi, identifiers(&input.pci, &input.usb));
    Ok(input)
}

fn machine_fields(fields: &Fields) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("sys_vendor".into(), fields.sys_vendor.clone());
    m.insert("product_name".into(), fields.product_name.clone());
    m.insert("product_version".into(), fields.product_version.clone());
    m.insert("product_family".into(), fields.product_family.clone());
    m.insert("product_sku".into(), fields.product_sku.clone());
    m.insert("board_vendor".into(), fields.board_vendor.clone());
    m.insert("board_name".into(), fields.board_name.clone());
    m.insert("board_version".into(), fields.board_version.clone());
    m.insert("chassis_type".into(), fields.chassis_type.clone());
    m.insert("bios_vendor".into(), fields.bios_vendor.clone());
    m.insert("bios_version".into(), fields.bios_version.clone());
    m.insert("bios_date".into(), fields.bios_date.clone());
    m
}

fn merge_missing(fields: BTreeMap<String, String>, input: &Input) -> BTreeMap<String, String> {
    let mut merged = fields;
    for (key, value) in machine_fields(&input.dmi) {
        if merged.get(&key).map(|v| v.is_empty()).unwrap_or(true) {
            merged.insert(key, value);
        }
    }
    merged
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn write_rendered(rendered: &[u8], path: &str) -> i32 {
    if path.is_empty() {
        use std::io::Write;
        let _ = std::io::stdout().write_all(rendered);
        return EXIT_OK;
    }
    if let Err(err) = fs::write(path, rendered) {
        eprintln!("toren: writing {path}: {err}");
        return EXIT_FAIL;
    }
    eprintln!("wrote {path}");
    EXIT_OK
}

fn write_raw(root: &str, out_path: &str) -> i32 {
    let mut out_path = out_path.to_string();
    if out_path.is_empty() {
        out_path = "toren.hardware.raw.yaml".into();
    }
    if !out_path.ends_with(".yaml") {
        out_path.push_str(".hardware.raw.yaml");
    }
    let raw = raw_dmi(root);
    if raw.is_empty() {
        eprintln!("toren hardware report --raw: no DMI at {root}");
        return EXIT_FAIL;
    }
    let mut b = String::new();
    b.push_str("# UNREDACTED local dump. Contains serials and asset tags.\n");
    b.push_str(&format!("# {}\n", report::RAW_PATH_WARNING));
    b.push_str("dmi:\n");
    for name in raw.keys() {
        b.push_str(&format!("  {name}: {:?}\n", raw[name]));
    }
    let absolute = fs::canonicalize(".")
        .ok()
        .map(|cwd| {
            if Path::new(&out_path).is_absolute() {
                PathBuf::from(&out_path)
            } else {
                cwd.join(&out_path)
            }
        })
        .unwrap_or_else(|| PathBuf::from(&out_path));
    if let Err(err) = fs::write(&absolute, b.as_bytes()) {
        eprintln!("toren: writing {}: {err}", absolute.display());
        return EXIT_FAIL;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&absolute, fs::Permissions::from_mode(0o600));
    }
    eprintln!("{}", absolute.display());
    eprintln!("{}", report::RAW_PATH_WARNING);
    EXIT_OK
}

pub fn hardware_report(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("format", "text");
    set.bool("deep", false);
    set.bool("profile", false);
    set.bool("submit", false);
    set.bool("raw", false);
    set.string("out", "");
    set.string("root", ROOT_DEFAULT);
    set.string("profiles", "");
    if parse_flags(&mut set, args).is_err() {
        eprint!("{REPORT_USAGE}");
        return EXIT_USAGE;
    }
    set_profiles_dir_override(&set.get_string("profiles"));
    if set.get_bool("raw") {
        if report::raw_path_refuses_under_ci(&env::var("CI").unwrap_or_default()) {
            eprintln!(
                "toren hardware report --raw refuses to run when CI is set: the output contains serials and is for local debugging only."
            );
            return EXIT_USAGE;
        }
        return write_raw(&set.get_string("root"), &set.get_string("out"));
    }
    let mut shape = match set.get_string("format").as_str() {
        "json" => Format::Json,
        "profile" => Format::Profile,
        "text" => Format::Text,
        other => {
            eprintln!("toren hardware report: unknown format {other:?}");
            return EXIT_FAIL;
        }
    };
    if set.get_bool("profile") {
        shape = Format::Profile;
    }
    let input = match detect(&set.get_string("root")) {
        Ok(i) => i,
        Err(err) => {
            eprintln!("toren hardware report: {err}");
            return EXIT_FAIL;
        }
    };
    if set.get_bool("submit") {
        let rendered = match report::render(
            &input,
            Options {
                format: Format::Text,
                deep: true,
            },
        ) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("toren hardware report: {err}");
                return EXIT_FAIL;
            }
        };
        let mut vendor = input.dmi.sys_vendor.clone();
        if vendor.is_empty() {
            vendor = "Unknown".into();
        }
        let mut model = input.dmi.product_name.clone();
        if model.is_empty() {
            model = input.dmi.product_family.clone();
        }
        if model.is_empty() {
            model = "Laptop".into();
        }
        let title = format!("[hardware]: {vendor} {model}");
        let body = format!(
            "### Manufacturer\n{vendor}\n\n### Model\n{model}\n\n### toren hardware report output\n```yaml\n{}\n```",
            String::from_utf8_lossy(&rendered)
        );
        let issue_url = format!(
            "https://github.com/mohitjoer/Toren-Linux/issues/new?template={}&title={}&body={}",
            percent_encode("hardware-support.yml"),
            percent_encode(&title),
            percent_encode(&body)
        );
        println!("Redacted hardware report prepared (no serial numbers or personal data).");
        println!("Opening prefilled GitHub issue in your browser...");
        println!("Issue URL: {issue_url}");
        if let Err(err) = open_browser(&issue_url) {
            eprintln!("Note: could not launch browser ({err}). Please open the URL above manually.");
        }
        return EXIT_OK;
    }
    match report::render(
        &input,
        Options {
            format: shape,
            deep: set.get_bool("deep"),
        },
    ) {
        Ok(rendered) => write_rendered(&rendered, &set.get_string("out")),
        Err(err) => {
            eprintln!("toren hardware report: {err}");
            EXIT_FAIL
        }
    }
}

fn print_resolution(resolution: &toren_hardware::r#match::Resolution) {
    println!("profile:  {}", or_none(&resolution.profile_id));
    println!("tier:     {}", resolution.tier as i32);
    println!("kernel:   {}", or_none(&resolution.kernel));
    if let Some(conflict) = &resolution.conflict {
        println!(
            "conflict: {} disagree on {}",
            conflict.profiles.join(" and "),
            conflict.keys.join(", ")
        );
    }
    if resolution.no_dmi {
        println!(
            "note:     this machine has no SMBIOS table and no device tree, so no profile can claim it"
        );
    }
    if !resolution.matched_fields.is_empty() {
        println!("matched:  {}", resolution.matched_fields.join(", "));
    }
    if !resolution.also_matched.is_empty() {
        println!("also matched, not selected:");
        for candidate in &resolution.also_matched {
            println!(
                "  {} (tier {}, specificity {}/{}/{})",
                candidate.id,
                candidate.tier as i32,
                candidate.specificity.identity,
                candidate.specificity.narrowing,
                candidate.specificity.comparator
            );
        }
    }
    if !resolution.reason.is_empty() {
        println!("reason:   {}", resolution.reason);
    }
}

pub fn hardware_match(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", ROOT_DEFAULT);
    set.string("profiles", "");
    if parse_flags(&mut set, args).is_err() {
        eprint!("{MATCH_USAGE}");
        return EXIT_USAGE;
    }
    set_profiles_dir_override(&set.get_string("profiles"));
    let dir = resolve_profiles_dir();
    let profiles = match lint::load_dir(&dir) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren hardware match: {err}");
            return EXIT_FAIL;
        }
    };
    if profiles.is_empty() {
        eprintln!("toren hardware match: no profiles in {dir}");
        return EXIT_NO_MATCH;
    }
    let input = match detect(&set.get_string("root")) {
        Ok(i) => i,
        Err(err) => {
            eprintln!("toren hardware match: {err}");
            return EXIT_FAIL;
        }
    };
    let mut fields = machine_fields(&input.dmi);
    if input.dmi.present {
        fields = merge_missing(fields, &input);
    }
    let resolution = toren_hardware::r#match::resolve(
        &toren_hardware::r#match::Machine::new(fields),
        &lint::to_match_profiles(&profiles),
    );
    print_resolution(&resolution);
    if resolution.profile_id.is_empty() {
        EXIT_NO_MATCH
    } else {
        EXIT_OK
    }
}

pub fn hardware_lint_profiles(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.bool("strict", false);
    set.string("profiles", "");
    if parse_flags(&mut set, args).is_err() {
        eprint!("{LINT_USAGE}");
        return EXIT_USAGE;
    }
    set_profiles_dir_override(&set.get_string("profiles"));
    let dir = resolve_profiles_dir();
    let profiles = match lint::load_dir(&dir) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("toren hardware lint-profiles: {err}");
            return EXIT_FAIL;
        }
    };
    let findings = match lint::run(&profiles) {
        Ok(f) => f,
        Err(err) => {
            eprintln!("toren hardware lint-profiles: {err}");
            return EXIT_FAIL;
        }
    };
    if findings.is_empty() {
        println!("{} profile(s) in {dir}: no findings", profiles.len());
        return EXIT_OK;
    }
    let mut errors = 0;
    let mut warnings = 0;
    for finding in &findings {
        eprintln!("{finding}");
        if finding.severity == Severity::Error {
            errors += 1;
        } else {
            warnings += 1;
        }
    }
    eprintln!("\n{errors} error(s), {warnings} warning(s)");
    if errors > 0 || (warnings > 0 && set.get_bool("strict")) {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

pub fn hardware_capture(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("out", "");
    set.string("root", ROOT_DEFAULT);
    if parse_flags(&mut set, args).is_err() {
        eprint!("{CAPTURE_USAGE}");
        return EXIT_USAGE;
    }
    let out = set.get_string("out");
    if out.is_empty() {
        eprintln!("toren hardware capture: --out is required");
        return EXIT_USAGE;
    }
    match capture(&set.get_string("root"), &out) {
        Ok((captured, skipped)) => {
            println!("wrote {captured} file(s) to {out}");
            if skipped > 0 {
                println!(
                    "skipped {skipped} identifying value(s); a capture cannot contain a serial, so a fixture is not the raw machine"
                );
            }
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren hardware capture: {err}");
            EXIT_FAIL
        }
    }
}

pub fn toren_hardware(args: &[String]) -> i32 {
    if args.is_empty() {
        eprint!("{HARDWARE_USAGE}");
        return EXIT_USAGE;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print!("{HARDWARE_USAGE}");
            EXIT_OK
        }
        "report" => hardware_report(&args[1..]),
        "match" => hardware_match(&args[1..]),
        "lint-profiles" => hardware_lint_profiles(&args[1..]),
        "capture" => hardware_capture(&args[1..]),
        "quirks" => {
            eprintln!("toren hardware quirks: not implemented yet (deferred to Phase 2)");
            EXIT_FAIL
        }
        other => {
            eprint!("toren hardware: unknown subcommand {other:?}\n\n{HARDWARE_USAGE}");
            EXIT_USAGE
        }
    }
}
