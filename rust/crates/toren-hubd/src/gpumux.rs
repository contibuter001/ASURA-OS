use crate::error::{err, Result};
use crate::gpumode::toren_gpu_bin;
use crate::util::{look_path, print_json, write_stdout};
use std::process::Command;

pub fn run_gpu_mux(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("gpu mux needs get|set"));
    }
    let bin = toren_gpu_bin();
    match args[0].as_str() {
        "get" => {
            match Command::new(&bin).args(["mux", "get"]).output() {
                Ok(out) if out.status.success() => {
                    write_stdout(&out.stdout);
                    Ok(())
                }
                _ => print_json(&serde_json::json!({
                    "capable": false,
                    "mode": "hybrid",
                    "reboot_pending": false
                })),
            }
        }
        "set" => {
            if args.len() < 2 {
                return Err(err("gpu mux set needs hybrid|discrete"));
            }
            let (prog, argv) = mux_set_command(&bin, &args[1]);
            let status = Command::new(&prog)
                .args(&argv)
                .status()
                .map_err(|e| err(e.to_string()))?;
            if status.success() {
                Ok(())
            } else {
                Err(err(format!("{prog} exited {status}")))
            }
        }
        other => Err(err(format!("unknown gpu mux command: {other}"))),
    }
}

pub fn mux_set_command(bin: &str, mode: &str) -> (String, Vec<String>) {
    let args = vec!["mux".into(), "set".into(), mode.to_string()];
    if unsafe { libc::geteuid() } == 0 || std::env::var("ASURA_GPU_BIN").map(|s| !s.is_empty()).unwrap_or(false)
    {
        return (bin.to_string(), args);
    }
    let Some(pkexec) = look_path("pkexec") else {
        return (bin.to_string(), args);
    };
    let abs = look_path(bin)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| bin.to_string());
    let mut full = vec![abs];
    full.extend(args);
    (pkexec.to_string_lossy().into_owned(), full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    #[test]
    fn test_gpu_mux_needs_subcommand() {
        assert!(run_gpu_mux(&[]).is_err());
    }

    #[test]
    fn test_gpu_mux_set_requires_mode() {
        assert!(run_gpu_mux(&["set".into()]).is_err());
    }

    #[test]
    fn test_gpu_mux_mock_get() {
        let mut env = TestEnv::new();
        let bin = env.root.join("toren-gpu");
        fs::write(
            &bin,
            "#!/bin/sh\nif [ \"$1\" = \"mux\" ] && [ \"$2\" = \"get\" ]; then\n    echo '{\"capable\":true,\"mode\":\"hybrid\",\"reboot_pending\":false}'\n    exit 0\nfi\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        env.set("ASURA_GPU_BIN", bin.to_str().unwrap());
        let path = format!("{}:{}", env.root.display(), std::env::var("PATH").unwrap_or_default());
        env.set("PATH", &path);
        run_gpu_mux(&["get".into()]).unwrap();
    }

    #[test]
    fn test_gpu_mux_set_goes_through_pkexec_for_a_user() {
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let mut env = TestEnv::new();
        for name in ["pkexec", "toren-gpu"] {
            let p = env.root.join(name);
            fs::write(&p, "#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = env.root.to_string_lossy().into_owned();
        env.set("PATH", &path);
        env.set("ASURA_GPU_BIN", "");
        env.unset("ASURA_GPU_BIN");
        let (prog, args) = mux_set_command("toren-gpu", "discrete");
        let want_prog = env.root.join("pkexec");
        assert_eq!(PathBuf::from(&prog), want_prog);
        assert_eq!(args[0], env.root.join("toren-gpu").to_string_lossy());
        assert_eq!(&args[1..], ["mux", "set", "discrete"]);

        env.set("ASURA_GPU_BIN", env.root.join("toren-gpu").to_str().unwrap());
        let (prog, _) = mux_set_command(env.root.join("toren-gpu").to_str().unwrap(), "hybrid");
        assert_eq!(prog, env.root.join("toren-gpu").to_string_lossy());
    }
}
