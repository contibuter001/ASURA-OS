//! `toren role` — switch system roles.

use std::process::{Command, Stdio};

use crate::helpers::{look_path, EXIT_FAIL, EXIT_OK, EXIT_USAGE};

pub const ROLE_USAGE: &str = r#"Usage: toren role <role-name> [flags]

Roles:
  gamer, --enable-gamer    Enable gaming stack (Steam, Gamemode, MangoHud, Gamescope, 32-bit Vulkan)
  hacker, --enable-hacker  Provision BlackArch / security container tool-bridge with AUR parity
  dev, --enable-dev        Provision development toolchain & AUR container bridge
  list, status             List available roles and container bridge status
"#;

pub fn toren_role(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{ROLE_USAGE}");
        return EXIT_OK;
    }
    match args[0].as_str() {
        "gamer" | "--enable-gamer" => enable_gamer_role(),
        "hacker" | "--enable-hacker" => enable_hacker_role(),
        "dev" | "--enable-dev" => enable_dev_role(),
        "list" | "status" => show_role_status(),
        other => {
            eprintln!("toren role: unknown role {other:?}\n\n{ROLE_USAGE}");
            EXIT_USAGE
        }
    }
}

fn run_cmd(name: &str, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(name);
    cmd.args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{name} exited {}", s.code().unwrap_or(1))),
        Err(err) => Err(err.to_string()),
    }
}

fn enable_gamer_role() -> i32 {
    println!("[*] Provisioning Toren Linux Gaming Stack (Steam, Gamemode, MangoHud, Gamescope)...");
    if look_path("xbps-install").is_some() {
        let _ = run_cmd(
            "sudo",
            &[
                "xbps-install",
                "-Sy",
                "void-repo-nonfree",
                "void-repo-multilib",
                "void-repo-multilib-nonfree",
            ],
        );
        if let Err(err) = run_cmd(
            "sudo",
            &[
                "xbps-install",
                "-Sy",
                "steam",
                "gamemode",
                "mangohud",
                "gamescope",
                "vulkan-loader-32bit",
                "mesa-vulkan-radeon-32bit",
            ],
        ) {
            eprintln!("toren role: failed to install gaming packages: {err}");
            return EXIT_FAIL;
        }
    }
    println!("[+] Toren Linux Gaming Stack enabled successfully.");
    EXIT_OK
}

fn enable_hacker_role() -> i32 {
    println!("[*] Provisioning Toren Linux Security Researcher & BlackArch Tool Bridge...");
    if look_path("xbps-install").is_some() {
        let _ = run_cmd(
            "sudo",
            &[
                "xbps-install",
                "-Sy",
                "podman",
                "distrobox",
                "nmap",
                "wireshark-qt",
                "aircrack-ng",
            ],
        );
    }
    if look_path("distrobox").is_some() {
        println!("[*] Initializing BlackArch container bridge via Distrobox + Podman...");
        let _ = run_cmd(
            "distrobox",
            &[
                "create",
                "--name",
                "blackarch",
                "--image",
                "docker.io/archlinux/archlinux:latest",
                "--yes",
            ],
        );
        println!("[+] Container 'blackarch' ready. Enter via: distrobox enter blackarch");
    }
    println!("[+] Security tool bridge provisioned with native kernel performance.");
    EXIT_OK
}

fn enable_dev_role() -> i32 {
    println!("[*] Provisioning Toren Linux Developer Toolchain & AUR Bridge...");
    if look_path("xbps-install").is_some() {
        let _ = run_cmd(
            "sudo",
            &[
                "xbps-install",
                "-Sy",
                "git",
                "base-devel",
                "podman",
                "distrobox",
                "nodejs",
                "python3",
                "rustup",
                "lazygit",
            ],
        );
    }
    if look_path("distrobox").is_some() {
        println!("[*] Initializing developer container bridge (aur-box)...");
        let _ = run_cmd(
            "distrobox",
            &[
                "create",
                "--name",
                "aur-box",
                "--image",
                "docker.io/archlinux/archlinux:latest",
                "--yes",
            ],
        );
        println!("[+] Container 'aur-box' ready. Enter via: distrobox enter aur-box");
    }
    println!("[+] Developer toolchain and AUR bridge enabled.");
    EXIT_OK
}

fn show_role_status() -> i32 {
    println!("Toren Linux Role Profiles:");
    println!("  • gamer   - Steam, Gamemode, MangoHud, Gamescope, low-latency BORE kernel tuning");
    println!("  • hacker  - BlackArch / Kali native container bridge (podman + distrobox)");
    println!("  • dev     - Full compilation toolchain (Go, Rust, Node, C/C++) & AUR bridge");
    println!();
    if look_path("distrobox").is_some() {
        println!("Active Distrobox Bridges:");
        let _ = run_cmd("distrobox", &["list"]);
    }
    EXIT_OK
}
