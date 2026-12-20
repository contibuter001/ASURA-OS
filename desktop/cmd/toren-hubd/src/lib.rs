//! toren-hubd: Settings GUI backend.

pub mod apps;
pub mod aura;
pub mod autostart;
pub mod clipboard;
pub mod config;
pub mod cputune;
pub mod daemonclient;
pub mod desktop;
pub mod desktop_enum;
pub mod env;
pub mod error;
pub mod fastfetch;
pub mod gpu;
pub mod gpumode;
pub mod gpumux;
pub mod gpupreset;
pub mod gputune;
pub mod hwcaps;
pub mod import;
pub mod import_apply;
pub mod import_parse;
pub mod import_types;
pub mod import_undo;
pub mod keybinds;
pub mod lighting;
pub mod lightingfx;
pub mod lock;
pub mod look;
pub mod matugen;
pub mod openrgb;
pub mod outputs;
pub mod palettebridge;
pub mod profile;
pub mod reloadcover;
pub mod rice;
pub mod ricecompat;
pub mod rules;
pub mod schemes;
pub mod sharestatus;
pub mod shellpref;
pub mod updates;
pub mod util;
pub mod wm;

#[cfg(test)]
pub mod testutil;

use error::Result;

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        usage();
        return 2;
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            usage();
            0
        }
        "keybinds" => finish(keybinds::run_keybinds(&args[1..])),
        "apps" => {
            if let Err(e) = apps::print_apps() {
                eprintln!("toren-hubd: {e}");
                return 1;
            }
            util::write_stdout(b"\n");
            0
        }
        "config" => finish(config::run_config(&args[1..])),
        "shell" => finish(shellpref::run_shell_pref(&args[1..])),
        "desktop" => finish(desktop::run_desktop(&args[1..])),
        "wm" => finish(wm::run_wm(&args[1..])),
        "outputs" => finish(outputs::run_outputs(&args[1..])),
        "lock" => finish(lock::run_lock(&args[1..])),
        "gpu" => finish(gpu::run_gpu(&args[1..])),
        "cpu" => finish(cputune::run_cpu(&args[1..])),
        "lighting" => finish(lighting::run_lighting(&args[1..])),
        "voxtype" => finish(util::unavailable(
            "voxtype",
            "dictation needs the voxtype engine, which Toren does not ship",
            &args[1..],
        )),
        "rice" => finish(rice::run_rice(&args[1..])),
        "fastfetch" => finish(fastfetch::run_fastfetch(&args[1..])),
        "profile" => finish(profile::run_profile(&args[1..])),
        "reload-cover" => finish(reloadcover::run_reload_cover(&args[1..])),
        "import" => finish(import::run_import(&args[1..])),
        "palette-bridge" => finish(palettebridge::run_palette_bridge(&args[1..])),
        "share" => finish(sharestatus::run_share(&args[1..])),
        "clipboard" => finish(clipboard::run_clipboard(&args[1..])),
        "rules" => finish(rules::run_rules(&args[1..])),
        "autostart" => finish(autostart::run_autostart(&args[1..])),
        "env" => finish(env::run_env(&args[1..])),
        "look" => finish(look::run_look(&args[1..])),
        "updates" => finish(updates::run_updates(&args[1..])),
        _ => {
            usage();
            2
        }
    }
}

fn finish(r: Result<()>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("toren-hubd: {e}");
            1
        }
    }
}

fn usage() {
    eprintln!("usage:");
    eprintln!("  toren-hubd keybinds");
    eprintln!("  toren-hubd config get <key>");
    eprintln!("  toren-hubd config set <key> <value>");
    eprintln!("  toren-hubd shell get|set <fish|bash|zsh>");
    eprintln!("  toren-hubd desktop get|defaults|cursors|layouts");
    eprintln!("  toren-hubd desktop variants <layout>");
    eprintln!("  toren-hubd desktop save|preview <json>");
    eprintln!("  toren-hubd desktop restore");
    eprintln!("  toren-hubd desktop set-rebind <default> <chosen>");
    eprintln!("  toren-hubd desktop plugins list");
    eprintln!("  toren-hubd desktop plugins rebuild [--all|--stale] [--checkout <dir>] [<id>...]");
    eprintln!("  toren-hubd desktop plugins add [--inspect] <git-url> [<plugin>...]");
    eprintln!("  toren-hubd desktop plugins remove <id>");
    eprintln!("  toren-hubd wm list");
    eprintln!("  toren-hubd wm preview <name>");
    eprintln!("  toren-hubd outputs [list]");
    eprintln!("  toren-hubd outputs apply <json>");
    eprintln!("  toren-hubd outputs profiles");
    eprintln!("  toren-hubd outputs save <name> <json>");
    eprintln!("  toren-hubd outputs load|rm <name>");
    eprintln!("  toren-hubd lock list|set <slug>");
    eprintln!("  toren-hubd gpu caps|mode get|set <mode>");
    eprintln!("  toren-hubd gpu tune caps|get");
    eprintln!("  toren-hubd gpu tune set <gpu> <id> <value>");
    eprintln!("  toren-hubd gpu tune reset [<gpu>]");
    eprintln!("  toren-hubd cpu caps [<profile>]");
    eprintln!("  toren-hubd cpu active");
    eprintln!("  toren-hubd cpu set <scope> <id> <value>");
    eprintln!("  toren-hubd lighting state|scan|enable|disable|apply");
    eprintln!("  toren-hubd lighting set <device> <json>");
    eprintln!("  toren-hubd lighting accent [#RRGGBB]");
    eprintln!("  toren-hubd lighting save|release <device>");
    eprintln!("  toren-hubd voxtype ...   (answers \"unavailable\": no dictation engine on Toren)");
    eprintln!("  toren-hubd palette-bridge status|install|service|integration|doctor [<source>]");
    eprintln!("  toren-hubd share status");
    eprintln!("  toren-hubd rice list|preflight|capture|apply|restore|save|fork|delete|import|setwall|files|export");
    eprintln!("  toren-hubd fastfetch get|preview <json>");
    eprintln!("  toren-hubd fastfetch save <json>");
    eprintln!("  toren-hubd fastfetch import-logo <path>");
    eprintln!("  toren-hubd reload-cover import <path>");
    eprintln!("  toren-hubd reload-cover prune [<managed-path>]");
    eprintln!("  toren-hubd clipboard stats|prune");
    eprintln!("  toren-hubd rules [list|add|remove]");
    eprintln!("  toren-hubd autostart [list|add|remove]");
    eprintln!("  toren-hubd env [list|check|set|remove]");
    eprintln!("  toren-hubd look [list|set|remove|mode|wallpapers]");
    eprintln!("  toren-hubd updates [status|check|channel|snapshots]");
    eprintln!("  toren-hubd import scan <path|url>");
    eprintln!("  toren-hubd import apply <decisions.json|->");
    eprintln!("  toren-hubd import undo [<ts>]");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase2_commands_are_wired() {
        for cmd in ["lighting", "rice", "fastfetch", "import"] {
            let code = run(&[cmd.into(), "bogus-subcommand".into()]);
            assert_eq!(code, 1, "{cmd} should reject bogus subcommand");
        }
        // `gpu` and `cpu` report missing optional helpers (0) or reject bogus subcommands (1).
        for cmd in ["gpu", "cpu"] {
            let code = run(&[cmd.into(), "bogus-subcommand".into()]);
            assert!(code == 0 || code == 1, "unexpected {cmd} exit {code}");
        }
    }
}
