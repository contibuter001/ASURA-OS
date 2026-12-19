//! `toren state` — live desktop state as JSON.

use crate::helpers::{EXIT_OK, EXIT_USAGE};

pub fn toren_state(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("toren state: takes no arguments");
        return EXIT_USAGE;
    }
    match serde_json::to_string_pretty(&toren_desktopstate::collect()) {
        Ok(body) => {
            println!("{body}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren state: {err}");
            crate::helpers::EXIT_FAIL
        }
    }
}
