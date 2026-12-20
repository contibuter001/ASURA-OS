use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const HELP: &str = "Usage: tpm [-flatpak] [-mise] [-repo URL] install|remove|search|update|upgrade [package...]\n\napm is `toren pkg`: the same verbs and flags, shorter to type.\n";
const NOT_FOUND: &str = "exec: \"toren\": executable file not found in $PATH";

fn find_toren_on_path() -> Result<PathBuf, String> {
    let Some(path) = env::var_os("PATH") else {
        return Err(NOT_FOUND.to_owned());
    };

    for directory in env::split_paths(&path) {
        let candidate = if directory.as_os_str().is_empty() {
            PathBuf::from("toren")
        } else {
            directory.join("toren")
        };
        if is_executable_file(&candidate) {
            return Ok(candidate);
        }
    }

    Err(NOT_FOUND.to_owned())
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn forward(toren_path: &Path, argv: &[OsString]) -> i32 {
    let mut command = Command::new(toren_path);
    command.arg("pkg").args(argv);

    match command.status() {
        Ok(status) => status.code().unwrap_or(-1),
        Err(error) => {
            eprintln!("tpm: {error}");
            1
        }
    }
}

fn run() -> i32 {
    let argv: Vec<OsString> = env::args_os().skip(1).collect();
    if argv.len() == 1 && (argv[0] == OsStr::new("-h") || argv[0] == OsStr::new("--help")) {
        print!("{HELP}");
        return 0;
    }

    let toren_path = match find_toren_on_path() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("tpm: the toren control tool is not installed: {error}");
            return 1;
        }
    };

    forward(&toren_path, &argv)
}

fn main() {
    process::exit(run());
}
