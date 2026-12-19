//! `toren channel` — get or set the channel updates follow.

use std::fs;
use std::path::Path;

use crate::flags::{new_flags, parse_flags};
use crate::helpers::{write_file, xbps_channel, EXIT_FAIL, EXIT_OK, EXIT_USAGE};
use crate::sys::run_privileged;

pub const CHANNEL_USAGE: &str = r#"Usage: toren channel get [--root DIR]
       toren channel set stable|unstable [--root DIR]

get prints the channel this machine follows. set chooses it:

  stable     follow main, where releases are cut
  unstable   follow dev-unstable, which every merged change reaches first

Either way, toren update only installs commits that passed CI.
"#;

const CHANNEL_FILE: &str = "/etc/toren/channel";

pub fn pinned_channel(root: &str) -> String {
    let path = if root.is_empty() {
        Path::new(CHANNEL_FILE).to_path_buf()
    } else {
        Path::new(root).join(CHANNEL_FILE.trim_start_matches('/'))
    };
    let Ok(body) = fs::read_to_string(path) else {
        return String::new();
    };
    let ch = body.trim();
    if ch == "stable" || ch == "unstable" {
        ch.to_string()
    } else {
        String::new()
    }
}

pub fn channel_set(root: &str, ch: &str) -> i32 {
    let branch = match ch {
        "stable" => "main",
        "unstable" => "dev-unstable",
        _ => {
            eprintln!("toren channel set: {ch:?} is not a channel (stable or unstable)");
            return EXIT_USAGE;
        }
    };
    let path = if root.is_empty() {
        Path::new(CHANNEL_FILE).to_path_buf()
    } else {
        Path::new(root).join(CHANNEL_FILE.trim_start_matches('/'))
    };
    if root.is_empty() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = std::env::temp_dir().join("toren-channel");
        if write_file(&tmp, format!("{ch}\n").as_bytes(), 0o644).is_err()
            || run_privileged(&["cp", tmp.to_str().unwrap_or(""), path.to_str().unwrap_or("")]).is_err()
        {
            eprintln!("toren channel set: cannot write {}", path.display());
            return EXIT_FAIL;
        }
    } else if let Err(err) = write_file(&path, format!("{ch}\n").as_bytes(), 0o644) {
        eprintln!("toren channel set: {err}");
        return EXIT_FAIL;
    }
    println!("channel: {ch} (updates follow {branch}; only commits that passed CI)");
    EXIT_OK
}

pub fn toren_channel(args: &[String]) -> i32 {
    let mut set = new_flags();
    set.string("root", "");
    let positional = match parse_flags(&mut set, args) {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let root = set.get_string("root");
    if positional.len() == 2 && positional[0] == "set" {
        return channel_set(&root, &positional[1]);
    }
    if positional.len() != 1 || positional[0] != "get" {
        eprint!("{CHANNEL_USAGE}");
        return EXIT_USAGE;
    }
    let pinned = pinned_channel(&root);
    if !pinned.is_empty() {
        println!("{pinned}");
        return EXIT_OK;
    }
    match xbps_channel(&root) {
        Ok(channel) => {
            println!("{channel}");
            EXIT_OK
        }
        Err(err) => {
            eprintln!("toren channel: {err}");
            EXIT_FAIL
        }
    }
}
