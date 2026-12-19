//! `toren doctor --json` — one object with every check as a section.

use std::io::Write;

use serde::Serialize;
use toren_overlay::{doctor as overlay_doctor, Paths};

use crate::doctor::session_checks;
use crate::helpers::{EXIT_FAIL, EXIT_OK};
use crate::status::overlay_paths;
use crate::sys::capture_stdout;

#[derive(Clone, Debug, Serialize)]
pub struct DoctorSection {
    pub section: String,
    pub ok: bool,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub sections: Vec<DoctorSection>,
}

pub fn section_from_text(text: &str, code: i32, fallback: &str) -> DoctorSection {
    let mut s = DoctorSection {
        section: fallback.to_string(),
        ok: code == EXIT_OK,
        lines: Vec::new(),
    };
    let mut titled = false;
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        if !titled && !line.starts_with(' ') {
            s.section = line.trim().to_string();
            titled = true;
            continue;
        }
        s.lines.push(line.trim().to_string());
    }
    s
}

pub fn doctor_json(root: &str, fix: bool, out: &mut dyn Write) -> i32 {
    let mut report = DoctorReport {
        ok: true,
        sections: Vec::new(),
    };
    let mut code = EXIT_OK;
    let add = |s: DoctorSection, c: i32, report: &mut DoctorReport, code: &mut i32| {
        report.sections.push(s);
        if c != EXIT_OK {
            report.ok = false;
            *code = c;
        }
    };

    let mut drift = DoctorSection {
        section: "Config drift".into(),
        ok: true,
        lines: Vec::new(),
    };
    let paths = overlay_paths(root).unwrap_or_else(|_| Paths {
        home: String::new(),
        base: String::new(),
        etc: String::new(),
        config: String::new(),
        edits: String::new(),
        state: String::new(),
    });
    match overlay_paths(root).and_then(|p| overlay_doctor(&p).map_err(|e| e.to_string())) {
        Ok(findings) => {
            for f in findings {
                drift.lines.push(format!("{} {}", f.reason, f.path));
            }
            if drift.lines.is_empty() {
                drift
                    .lines
                    .push("no drift: the config tree matches the base".into());
            }
            add(drift, EXIT_OK, &mut report, &mut code);
        }
        Err(err) => {
            drift.ok = false;
            drift.lines.push(err);
            add(drift, EXIT_FAIL, &mut report, &mut code);
        }
    }

    for (i, check) in session_checks(root, &paths, fix).into_iter().enumerate() {
        let (text, c) = capture_stdout(check);
        add(
            section_from_text(&text, c, &format!("check {}", i + 1)),
            c,
            &mut report,
            &mut code,
        );
    }

    match serde_json::to_string_pretty(&report) {
        Ok(body) => {
            let _ = writeln!(out, "{body}");
            code
        }
        Err(err) => {
            eprintln!("toren doctor: {err}");
            EXIT_FAIL
        }
    }
}
