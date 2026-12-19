//! `toren menu` — open the ASURA "do everything" menu.

use crate::helpers::{EXIT_OK, EXIT_USAGE};
use crate::ipc::toren_ipc;

pub const MENU_USAGE: &str = r#"Usage: toren menu

Opens the ASURA "do everything" menu in the desktop shell over IPC.
"#;

pub fn toren_menu(args: &[String]) -> i32 {
    if !args.is_empty() && matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{MENU_USAGE}");
        return EXIT_OK;
    }
    if !args.is_empty() {
        eprint!("{MENU_USAGE}");
        return EXIT_USAGE;
    }
    toren_ipc(&[
        "call".into(),
        "toren".into(),
        "togglePopover".into(),
        "menu".into(),
    ])
}
