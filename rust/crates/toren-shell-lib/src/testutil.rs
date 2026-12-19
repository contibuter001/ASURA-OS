use crate::path::join;
use crate::shell::Finding;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(crate) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "toren-shell-lib-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    pub(crate) fn path_string(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn write_tree_file(root: &str, relative: &str, body: &str) {
    let path = join(&[root, relative]);
    if let Some(parent) = Path::new(&path).parent() {
        fs::create_dir_all(parent).expect("create fixture directory");
    }
    fs::write(path, body).expect("write fixture file");
}

pub(crate) fn repo_root() -> String {
    crate::path::clean(&format!("{}/../../..", env!("CARGO_MANIFEST_DIR")))
}

pub(crate) fn rules(findings: &[Finding]) -> Vec<String> {
    findings.iter().map(|finding| finding.rule.clone()).collect()
}

pub(crate) fn has_rule(findings: &[Finding], rule: &str) -> bool {
    findings.iter().any(|finding| finding.rule == rule)
}
