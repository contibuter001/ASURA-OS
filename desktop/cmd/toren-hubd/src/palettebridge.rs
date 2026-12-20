use crate::error::{err, Result};
use crate::util::{file_exists, look_path, print_json, state_home};
use serde::Serialize;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

const PALETTE_BRIDGE_UNIT: &str = "toren-palette-bridge.service";

type RunFn = fn(&str, &[&str]) -> std::result::Result<Vec<u8>, (Vec<u8>, String)>;

fn default_run(name: &str, args: &[&str]) -> std::result::Result<Vec<u8>, (Vec<u8>, String)> {
    match Command::new(name).args(args).output() {
        Ok(out) => {
            let mut combined = out.stdout;
            combined.extend_from_slice(&out.stderr);
            if out.status.success() {
                Ok(combined)
            } else {
                Err((combined, format!("{}", out.status)))
            }
        }
        Err(e) => Err((Vec::new(), e.to_string())),
    }
}

static PALETTE_BRIDGE_RUN: Mutex<RunFn> = Mutex::new(default_run);

pub fn set_palette_bridge_run(f: RunFn) {
    *PALETTE_BRIDGE_RUN.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

pub fn reset_palette_bridge_run() {
    set_palette_bridge_run(default_run);
}

fn palette_bridge_run(name: &str, args: &[&str]) -> std::result::Result<Vec<u8>, (Vec<u8>, String)> {
    let f = *PALETTE_BRIDGE_RUN.lock().unwrap_or_else(|e| e.into_inner());
    f(name, args)
}

#[derive(Serialize)]
struct PaletteBridgeIntegration {
    id: String,
    name: String,
    installed: bool,
    managed: bool,
}

#[derive(Serialize)]
struct PaletteBridgeStatus {
    contract: i32,
    available: bool,
    #[serde(rename = "sourceReady")]
    source_ready: bool,
    installed: bool,
    enabled: bool,
    active: bool,
    healthy: bool,
    endpoint: String,
    version: String,
    integrations: Vec<PaletteBridgeIntegration>,
}

fn palette_bridge_home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

fn palette_bridge_config_root() -> PathBuf {
    crate::util::config_home()
}

pub fn palette_bridge_source(source: &str, files: &[&str]) -> Result<PathBuf> {
    let source = if source.is_empty() {
        "/usr/share/toren/palette-bridge"
    } else {
        source
    };
    let abs = fs::canonicalize(source).unwrap_or_else(|_| PathBuf::from(source));
    let abs = if abs.is_absolute() {
        abs
    } else {
        std::env::current_dir().unwrap_or_default().join(abs)
    };
    if !abs.is_dir() {
        return Err(err(format!(
            "palette bridge source is not a directory: {}",
            abs.display()
        )));
    }
    for file in files {
        let p = abs.join(file);
        if !p.is_file() {
            return Err(err(format!("palette bridge source is missing {file}")));
        }
    }
    Ok(abs)
}

pub fn palette_bridge_command(path: &str, args: &[&str]) -> Result<()> {
    match palette_bridge_run(path, args) {
        Ok(out) => {
            if !out.is_empty() {
                crate::util::write_stdout(&out);
            }
            Ok(())
        }
        Err((out, e)) => {
            let mut msg = String::from_utf8_lossy(&out).trim().to_string();
            if msg.is_empty() {
                msg = e;
            }
            Err(err(msg))
        }
    }
}

fn palette_bridge_unit_state(verb: &str) -> bool {
    palette_bridge_run("systemctl", &["--user", verb, "--quiet", PALETTE_BRIDGE_UNIT]).is_ok()
}

fn palette_bridge_managed_files() -> std::collections::HashMap<String, bool> {
    let path = state_home().join("toren").join("palette-bridge").join("owned-files.tsv");
    let Ok(b) = fs::read_to_string(path) else {
        return std::collections::HashMap::new();
    };
    let mut managed = std::collections::HashMap::new();
    for line in b.lines() {
        if let Some((a, b)) = line.split_once('\t') {
            managed.insert(format!("{a}\t{}", Path::new(b).to_string_lossy()), true);
        }
    }
    managed
}

fn healthz() -> bool {
    let addr: SocketAddr = "127.0.0.1:47616".parse().unwrap();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(350)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(350)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
    if stream
        .write_all(b"GET /healthz HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buf = [0u8; 128];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    let text = String::from_utf8_lossy(&buf[..n]);
    if let Some(rest) = text.split_whitespace().nth(1) {
        if let Ok(code) = rest.parse::<u16>() {
            return (200..300).contains(&code);
        }
    }
    false
}

fn palette_bridge_status_for(source: &str) -> PaletteBridgeStatus {
    let config = palette_bridge_config_root();
    let managed = palette_bridge_managed_files();
    let spotify = config.join("spicetify/Extensions/toren-wallpaper-colors.js");
    let vesktop = config.join("vesktop/themes/midnight-toren.theme.css");
    let zen = config.join("toren/user_edits/matugen/templates/zen.css");
    let bin_ok = look_path("toren-palette-bridge").is_some();
    let source_ok = palette_bridge_source(source, &["install.sh", "install-integrations.sh"]).is_ok();
    PaletteBridgeStatus {
        contract: 1,
        available: bin_ok || source_ok,
        source_ready: source_ok,
        installed: bin_ok,
        enabled: palette_bridge_unit_state("is-enabled"),
        active: palette_bridge_unit_state("is-active"),
        healthy: healthz(),
        endpoint: "http://127.0.0.1:47616".into(),
        version: "1".into(),
        integrations: vec![
            PaletteBridgeIntegration {
                id: "spotify".into(),
                name: "Spotify".into(),
                installed: file_exists(&spotify),
                managed: managed.contains_key(&format!("spotify\t{}", spotify.display())),
            },
            PaletteBridgeIntegration {
                id: "vesktop".into(),
                name: "Vesktop".into(),
                installed: file_exists(&vesktop),
                managed: managed.contains_key(&format!("vesktop\t{}", vesktop.display())),
            },
            PaletteBridgeIntegration {
                id: "zen".into(),
                name: "Zen Browser".into(),
                installed: file_exists(&zen),
                managed: palette_bridge_zen_managed(&managed),
            },
        ],
    }
}

fn palette_bridge_zen_managed(managed: &std::collections::HashMap<String, bool>) -> bool {
    managed.keys().any(|k| k.starts_with("zen\t"))
}

fn palette_bridge_integration_id(id: &str) -> bool {
    id == "spotify" || id == "vesktop" || id == "zen"
}

pub fn run_palette_bridge(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "status" {
        let source = args.get(1).cloned().unwrap_or_default();
        return print_json(&palette_bridge_status_for(&source));
    }
    match args[0].as_str() {
        "install" => {
            if args.len() != 2 {
                return Err(err("palette-bridge install requires a source directory"));
            }
            let source = palette_bridge_source(&args[1], &["install.sh"])?;
            palette_bridge_command(source.join("install.sh").to_str().unwrap_or(""), &[])
        }
        "service" => {
            if args.len() != 2
                || (args[1] != "enable" && args[1] != "disable" && args[1] != "restart")
            {
                return Err(err(
                    "palette-bridge service requires enable, disable, or restart",
                ));
            }
            if args[1] == "enable" || args[1] == "disable" {
                palette_bridge_command(
                    "systemctl",
                    &["--user", &args[1], "--now", PALETTE_BRIDGE_UNIT],
                )
            } else {
                palette_bridge_command("systemctl", &["--user", "restart", PALETTE_BRIDGE_UNIT])
            }
        }
        "doctor" => {
            let doctor = if let Some(p) = look_path("toren-palette-bridge-doctor") {
                p
            } else {
                let source = args.get(1).cloned().unwrap_or_default();
                palette_bridge_source(&source, &["doctor.sh"])?.join("doctor.sh")
            };
            palette_bridge_command(doctor.to_str().unwrap_or(""), &[])
        }
        "integration" => {
            if args.len() != 4
                || (args[1] != "install" && args[1] != "remove")
                || !palette_bridge_integration_id(&args[2])
            {
                return Err(err(
                    "palette-bridge integration requires install|remove <spotify|vesktop|zen> <source>",
                ));
            }
            let script = if args[1] == "remove" {
                "remove-integrations.sh"
            } else {
                "install-integrations.sh"
            };
            let source = palette_bridge_source(&args[3], &[script])?;
            let flag = format!("--{}", args[2]);
            palette_bridge_command(source.join(script).to_str().unwrap_or(""), &[&flag])
        }
        other => Err(err(format!("unknown palette-bridge subcommand: {other}"))),
    }
}

#[allow(dead_code)]
fn _home() -> String {
    palette_bridge_home()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;
    use std::sync::Mutex;

    static GOT: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn make_source(names: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pb-src-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        for name in names {
            fs::write(dir.join(name), b"#!/bin/sh\n").unwrap();
        }
        dir
    }

    fn stub_ok(name: &str, args: &[&str]) -> std::result::Result<Vec<u8>, (Vec<u8>, String)> {
        let mut got = vec![name.to_string()];
        got.extend(args.iter().map(|s| (*s).to_string()));
        *GOT.lock().unwrap() = got;
        Ok(Vec::new())
    }

    fn stub_fail(_name: &str, _args: &[&str]) -> std::result::Result<Vec<u8>, (Vec<u8>, String)> {
        Err((b"specific failure\n".to_vec(), "exit status 1".into()))
    }

    #[test]
    fn test_palette_bridge_source_requires_recipe() {
        let _env = TestEnv::new();
        let dir = make_source(&["install.sh"]);
        palette_bridge_source(dir.to_str().unwrap(), &["install.sh"]).unwrap();
        assert!(palette_bridge_source(dir.to_str().unwrap(), &["remove-integrations.sh"]).is_err());
    }

    #[test]
    fn test_palette_bridge_install_uses_typed_command() {
        let _env = TestEnv::new();
        let source = make_source(&["install.sh"]);
        set_palette_bridge_run(stub_ok);
        let res = run_palette_bridge(&["install".into(), source.to_string_lossy().into_owned()]);
        reset_palette_bridge_run();
        res.unwrap();
        let got = GOT.lock().unwrap().clone();
        let want_install = source.join("install.sh");
        assert_eq!(got, vec![want_install.to_string_lossy().into_owned()]);
    }

    #[test]
    fn test_palette_bridge_rejects_unknown_integration() {
        let _env = TestEnv::new();
        let dir = make_source(&[]);
        assert!(run_palette_bridge(&[
            "integration".into(),
            "install".into(),
            "browser".into(),
            dir.to_string_lossy().into_owned()
        ])
        .is_err());
    }

    #[test]
    fn test_palette_bridge_command_returns_output() {
        let _env = TestEnv::new();
        set_palette_bridge_run(stub_fail);
        let e = palette_bridge_command("helper", &[]).unwrap_err();
        reset_palette_bridge_run();
        assert_eq!(e.to_string(), "specific failure");
    }
}
