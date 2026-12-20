use std::env;
use std::io::{self, Write};

fn main() {
    toren_store::scrub_quickshell_crash_env();
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(err) = toren_store::dispatch(&args) {
        let stderr = io::stderr();
        let mut lock = stderr.lock();
        let _ = writeln!(lock, "toren-store: {}", err);
        std::process::exit(1);
    }
}
