mod diagnose;
mod handoff;
mod keys;
mod vault;
mod wire;

use std::process;

const USAGE: &str = r#"toren-agent: Toren Linux local coding agent harness integration

Usage:
  toren-agent wire [agent]     Symlink the Toren skill suite into all or specified agent
  toren-agent unwire [agent]   Remove the Toren skill symlink from all or specified agent
  toren-agent status [--json]  Report detection in PATH and wiring status of local agents
  toren-agent keys [--json]    Where AI API keys are set (file and line, never the value)
  toren-agent wire --installed Wire every supported agent that is installed (run at login)
  toren-agent ask QUESTION     Ask Toren's assistant (opens OpenCode in a terminal)
  toren-agent chat MESSAGE     The same, for the shell's chat panel (JSON lines)
  toren-agent diagnose         First-boot / crash triage: doctor report + recent logs, to the agent
  toren-agent diagnose-crash  Hand an app crash dump to the default agent for diagnosis
  toren-agent vault            Write the missing knowledge vault documents and engine config

Supported agents:
  opencode    OpenCode CLI (~/.config/opencode/skills/toren)
  pi          Pi coding agent (~/.pi/agent/skills/toren)
  claude      Claude Code (~/.claude/skills/toren)
  gemini      Gemini CLI / Antigravity (~/.gemini/skills/toren)
"#;

fn arg_string(arg: Option<&String>) -> &str {
    arg.map(String::as_str).unwrap_or("")
}

fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        print!("{USAGE}");
        return 2;
    }

    match args[0].as_str() {
        "wire" => {
            let agent = arg_string(args.get(1));
            let result = if agent == "--installed" {
                wire::wire_installed().map(|_| ())
            } else {
                wire::wire(agent).map(|_| ())
            };
            if let Err(err) = result {
                eprintln!("toren-agent wire: {err}");
                1
            } else {
                0
            }
        }
        "unwire" => {
            if let Err(err) = wire::unwire(arg_string(args.get(1))) {
                eprintln!("toren-agent unwire: {err}");
                1
            } else {
                0
            }
        }
        "status" => {
            let as_json = args[1..].iter().any(|arg| arg == "--json");
            if let Err(err) = wire::status(as_json) {
                eprintln!("toren-agent status: {err}");
                1
            } else {
                0
            }
        }
        "keys" => keys::keys_main(&args[1..], &mut std::io::stdout()),
        "ask" => handoff::ask(&args[1..], &mut std::io::stdout()),
        "chat" => handoff::chat(&args[1..], &mut std::io::stdout()),
        "diagnose" => diagnose::diagnose(&args[1..], &mut std::io::stdout()),
        "diagnose-crash" => handoff::diagnose_crash(&args[1..], &mut std::io::stdout()),
        "vault" => {
            let home = wire::get_home();
            match vault::generate_resident(&home) {
                Err(err) => {
                    eprintln!("toren-agent vault: {err}");
                    1
                }
                Ok(paths) => {
                    for path in paths {
                        println!("generated {}", wire::tilde_abbrev(&path.to_string_lossy()));
                    }
                    println!(
                        "engine config {}",
                        wire::tilde_abbrev(&vault::acp_config_path(&home).to_string_lossy())
                    );
                    0
                }
            }
        }
        "_run-prompt" => handoff::run_prompt_file(&args[1..]),
        "agent" => 0,
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            0
        }
        other => {
            eprintln!("unknown command: {other}\n");
            print!("{USAGE}");
            2
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = run(&args);
    if code != 0 {
        process::exit(code);
    }
}

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
