//! How `toren update` follows its branch. Ported for Phase 2A tests; update itself stays deferred.

use std::env;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::Deserialize;

use crate::sys::{git_out, http_get, is_update_cache, repo_git, short};

static CI_API_BASE: Mutex<String> = Mutex::new(String::new());
static UPDATE_WAIT: Mutex<bool> = Mutex::new(false);

pub fn set_ci_api_base(base: &str) {
    *CI_API_BASE.lock().unwrap_or_else(|e| e.into_inner()) = base.to_string();
}

pub fn set_update_wait(wait: bool) {
    *UPDATE_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = wait;
}

fn ci_api_base() -> String {
    let v = CI_API_BASE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v.is_empty() {
        "https://api.github.com".into()
    } else {
        v
    }
}

fn update_wait() -> bool {
    *UPDATE_WAIT.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn fetch_channel(repo_dir: &str, branch: &str) -> Result<String, String> {
    let r#ref = format!("refs/remotes/origin/{branch}");
    let mut args = vec![
        "fetch".into(),
        "--quiet".into(),
        "--no-tags".into(),
        "origin".into(),
        format!("+refs/heads/{branch}:{ref}", ref = r#ref),
    ];
    if git_out(repo_dir, &["rev-parse", "--is-shallow-repository"]) == "true" {
        args.insert(1, "--depth".into());
        args.insert(2, "50".into());
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut cmd = repo_git(repo_dir, &arg_refs);
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .stderr(Stdio::inherit());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break Err("timed out".to_string());
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(err) => break Err(err.to_string()),
        }
    };
    match status {
        Ok(s) if s.success() => Ok(r#ref),
        other => {
            if !git_out(repo_dir, &["rev-parse", "--verify", "--quiet", &r#ref]).is_empty() {
                println!(
                    "    could not reach origin ({}); using the copy of {branch} fetched before",
                    other.err().unwrap_or_else(|| "git fetch failed".into())
                );
                return Ok(r#ref);
            }
            Err(format!(
                "git fetch origin {branch} (is the network up?): {}",
                other.err().unwrap_or_else(|| "git fetch failed".into())
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiState {
    Unchecked,
    Running,
    Failed,
    Passed,
}

impl CiState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unchecked => "unchecked",
            Self::Running => "running",
            Self::Failed => "failed",
            Self::Passed => "passed",
        }
    }
}

pub fn github_repo_of(repo_dir: &str) -> Option<String> {
    let re = Regex::new(r"github\.com[:/]+([^/]+)/([^/]+?)(?:\.git)?/?$").ok()?;
    let url = git_out(repo_dir, &["remote", "get-url", "origin"]);
    let caps = re.captures(&url)?;
    Some(format!("{}/{}", &caps[1], &caps[2]))
}

#[derive(Deserialize)]
struct CheckRunsBody {
    #[serde(default)]
    check_runs: Vec<CheckRun>,
}

#[derive(Deserialize)]
struct CheckRun {
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
}

pub fn commit_checks(repo: &str, sha: &str) -> Result<CiState, String> {
    let url = format!(
        "{}/repos/{repo}/commits/{sha}/check-runs?per_page=100",
        ci_api_base()
    );
    let mut headers = vec![
        ("Accept", "application/vnd.github+json".to_string()),
        ("User-Agent", "toren-update".to_string()),
    ];
    if let Ok(token) = env::var("GITHUB_TOKEN") {
        if !token.is_empty() {
            headers.push(("Authorization", format!("Bearer {token}")));
        }
    }
    let (status, body) = http_get(&url, &headers)?;
    if status != 200 {
        return Err(format!("GitHub answered {status}"));
    }
    let parsed: CheckRunsBody = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let runs: Vec<(String, String)> = parsed
        .check_runs
        .into_iter()
        .filter(|r| !publishing_check(&r.name))
        .map(|r| (r.status, r.conclusion.unwrap_or_default()))
        .collect();
    Ok(ci_verdict(runs.len(), &runs))
}

pub fn publishing_check(name: &str) -> bool {
    name.starts_with("Packages")
}

pub fn ci_verdict(total: usize, runs: &[(String, String)]) -> CiState {
    if total == 0 {
        return CiState::Unchecked;
    }
    let mut state = CiState::Passed;
    for (status, conclusion) in runs {
        if status != "completed" {
            if state == CiState::Passed {
                state = CiState::Running;
            }
        } else if conclusion == "success" || conclusion == "neutral" || conclusion == "skipped" {
        } else {
            state = CiState::Failed;
        }
    }
    state
}

pub fn gated_target(repo_dir: &str, repo: &str, r#ref: &str) -> Result<(String, String), String> {
    let commits: Vec<String> = git_out(
        repo_dir,
        &["rev-list", "--first-parent", "-n", "20", r#ref],
    )
    .split_whitespace()
    .map(str::to_string)
    .collect();
    if commits.is_empty() {
        return Err(format!("{ref} has no commits"));
    }
    let mut tip_state = CiState::Unchecked;
    for (i, sha) in commits.iter().enumerate() {
        let mut state = commit_checks(repo, sha)?;
        if i == 0 {
            tip_state = state;
            if state == CiState::Running && update_wait() {
                state = wait_for_checks(repo, sha)?;
                tip_state = state;
            }
        }
        if state != CiState::Passed {
            continue;
        }
        if i == 0 {
            return Ok((sha.clone(), String::new()));
        }
        let tip = short(&commits[0]);
        let note = match tip_state {
            CiState::Running => format!(
                "checks for the newest commit {tip} are still running; taking the last commit that passed, {} (--wait waits for them)",
                short(sha)
            ),
            CiState::Failed => format!(
                "the newest commit {tip} failed CI; taking the last commit that passed, {}",
                short(sha)
            ),
            _ => format!(
                "the newest commit {tip} has no CI result of its own; taking the last commit that passed, {}",
                short(sha)
            ),
        };
        return Ok((sha.clone(), note));
    }
    Ok((
        String::new(),
        format!(
            "none of the last {} commits on {} passed CI",
            commits.len(),
            r#ref.trim_start_matches("refs/remotes/origin/")
        ),
    ))
}

fn wait_for_checks(repo: &str, sha: &str) -> Result<CiState, String> {
    let deadline = Instant::now() + Duration::from_secs(25 * 60);
    while Instant::now() < deadline {
        println!("    waiting for the checks on {}...", short(sha));
        thread::sleep(Duration::from_secs(20));
        let state = commit_checks(repo, sha)?;
        if state != CiState::Running {
            return Ok(state);
        }
    }
    Ok(CiState::Running)
}

pub fn is_ancestor_in(repo_dir: &str, a: &str, b: &str) -> bool {
    repo_git(repo_dir, &["merge-base", "--is-ancestor", a, b])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn sync_to_target(repo_dir: &str, branch: &str, target: &str) -> Result<(String, String), String> {
    let run = |args: &[&str]| -> Result<(), String> {
        let mut cmd = repo_git(repo_dir, args);
        cmd.stdout(Stdio::inherit()).stderr(Stdio::inherit());
        match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(_) => Err("git failed".into()),
            Err(e) => Err(e.to_string()),
        }
    };
    if is_update_cache(repo_dir) {
        run(&["checkout", "--quiet", "-B", branch, target]).map_err(|e| format!("git checkout: {e}"))?;
        run(&["reset", "--quiet", "--hard", target]).map_err(|e| format!("git reset: {e}"))?;
        return Ok((git_out(repo_dir, &["rev-parse", "HEAD"]), String::new()));
    }
    let head = git_out(repo_dir, &["rev-parse", "HEAD"]);
    if !git_out(repo_dir, &["status", "--porcelain", "--untracked-files=no"]).is_empty() {
        return Ok((
            head.clone(),
            format!(
                "{repo_dir} has uncommitted changes; staying on {} (commit or stash them to follow {branch})",
                short(&head)
            ),
        ));
    }
    if is_ancestor_in(repo_dir, target, "HEAD") {
        return Ok((head, String::new()));
    }
    if is_ancestor_in(repo_dir, "HEAD", target) {
        run(&["merge", "--ff-only", "--quiet", target])
            .map_err(|e| format!("fast-forward to {}: {e}", short(target)))?;
        return Ok((git_out(repo_dir, &["rev-parse", "HEAD"]), String::new()));
    }
    Ok((
        head.clone(),
        format!(
            "{repo_dir} has commits of its own that {branch} does not; staying on {}",
            short(&head)
        ),
    ))
}

#[allow(dead_code)]
fn _unused_command() {
    let _ = Command::new("true");
}
