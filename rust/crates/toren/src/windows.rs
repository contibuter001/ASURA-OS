//! `toren windows` — switchable windows as JSON.

use serde::Serialize;

use crate::helpers::{EXIT_FAIL, EXIT_OK, EXIT_USAGE};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceOut {
    id: i64,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowOut {
    address: String,
    class: String,
    title: String,
    mapped: bool,
    monitor: i64,
    #[serde(rename = "focusHistoryID")]
    focus_history_id: i64,
    workspace: WorkspaceOut,
}

pub fn toren_windows(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("toren windows: takes no arguments");
        return EXIT_USAGE;
    }
    let windows: Vec<WindowOut> = toren_hypr::clients()
        .into_iter()
        .map(|w| WindowOut {
            address: w.address,
            class: w.class,
            title: w.title,
            mapped: w.mapped,
            monitor: w.monitor,
            focus_history_id: w.focus_history_id,
            workspace: WorkspaceOut {
                id: w.workspace.id,
                name: w.workspace.name,
            },
        })
        .collect();
    match serde_json::to_string_pretty(&windows) {
        Ok(body) => {
            println!("{body}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren windows: {err}");
            EXIT_FAIL
        }
    }
}
