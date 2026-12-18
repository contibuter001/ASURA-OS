use serde::Deserialize;
use std::{process::{Command, Stdio}, io::Read, thread, time::{Duration, Instant}};

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Workspace {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Window {
    pub address: String,
    pub class: String,
    pub title: String,
    pub mapped: bool,
    pub monitor: i64,
    #[serde(rename = "focusHistoryID")]
    pub focus_history_id: i64,
    pub workspace: Workspace,
}

/// Returns switchable clients, ordered most-recently-focused first. A probe or
/// parse failure is deliberately represented as an empty list.
pub fn clients() -> Vec<Window> {
    let Ok(out) = run("hyprctl", &["-j", "clients"]) else { return Vec::new() };
    let Ok(clients) = serde_json::from_slice::<Vec<Window>>(&out) else { return Vec::new() };
    select_mru(&clients)
}

/// Selects mapped, non-scratchpad windows while preserving input order for ties.
pub fn select_mru(clients: &[Window]) -> Vec<Window> {
    let mut windows: Vec<_> = clients.iter().filter(|w| w.mapped && !is_special(w.workspace.id)).cloned().collect();
    windows.sort_by_key(|w| rank(w.focus_history_id));
    windows
}

fn rank(id: i64) -> i64 { if id < 0 { 1_i64 << 30 } else { id } }
fn is_special(id: i64) -> bool { (-99..=-2).contains(&id) }

fn run(name: &str, args: &[&str]) -> std::io::Result<Vec<u8>> {
    let mut command = Command::new(name);
    command.args(args).env("LC_ALL", "C").stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let out_thread = thread::spawn(move || { let mut v=Vec::new(); let _=stdout.read_to_end(&mut v); v });
    let err_thread = thread::spawn(move || { let mut v=Vec::new(); let _=stderr.read_to_end(&mut v); v });
    let started = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? { break s; }
        if started.elapsed() >= PROBE_TIMEOUT { let _ = child.kill(); let _ = child.wait(); return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "hyprctl probe timed out")); }
        thread::sleep(Duration::from_millis(5));
    };
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    if status.success() { Ok(out) } else {
        let msg = String::from_utf8_lossy(&err).trim().to_owned();
        Err(std::io::Error::new(std::io::ErrorKind::Other, if msg.is_empty() { format!("hyprctl failed: {status}") } else { format!("hyprctl failed: {status}: {msg}") }))
    }
}

/// Focuses a client by address. The address is a single argv value.
pub fn focus(address: &str) -> std::io::Result<()> {
    let expr = super::dispatch_to_lua("focuswindow", &[&format!("address:{address}")]);
    run("hyprctl", &["dispatch", &expr]).map(|_| ())
}

/// Returns the class, falling back to a whitespace-trimmed title.
pub fn label(window: &Window) -> String {
    if !window.class.is_empty() { window.class.clone() } else { window.title.trim().to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<Window> {
        serde_json::from_str(r#"[
          {"address":"0x55aaa","class":"firefox","title":"Wiki","mapped":true,"monitor":0,"focusHistoryID":3,"workspace":{"id":2,"name":"2"}},
          {"address":"0x55bbb","class":"foot","title":"IRC","mapped":true,"monitor":0,"focusHistoryID":0,"workspace":{"id":1,"name":"1"}},
          {"address":"0x55ccc","class":"ghost","title":"never focused","mapped":true,"monitor":0,"focusHistoryID":-1,"workspace":{"id":1,"name":"1"}},
          {"address":"0x55ddd","class":"mpv","title":"Video","mapped":true,"monitor":1,"focusHistoryID":1,"workspace":{"id":-99,"name":"special:magic"}},
          {"address":"0x55eee","class":"named-ws","title":"Named","mapped":true,"monitor":0,"focusHistoryID":2,"workspace":{"id":-1340,"name":"web"}},
          {"address":"0x55fff","class":"unmapped","title":"Hidden","mapped":false,"monitor":0,"focusHistoryID":4,"workspace":{"id":1,"name":"1"}}
        ]"#).unwrap()
    }
    #[test] fn clients_order_and_filter() {
        let w = select_mru(&fixture());
        assert_eq!(w.iter().map(|x| x.address.as_str()).collect::<Vec<_>>(), ["0x55bbb","0x55eee","0x55aaa","0x55ccc"]);
        assert!(w.iter().all(|x| x.class != "mpv" && x.class != "unmapped"));
    }
    #[test] fn special_range_keeps_named_workspaces() {
        for id in [-99,-50,-2] { assert!(is_special(id)); }
        for id in [1,2,99,-1,-100,-1340] { assert!(!is_special(id)); }
        assert!(rank(-1) > rank(0));
    }
    #[test] fn label_prefers_class_then_trimmed_title() {
        assert_eq!(label(&Window { class:"foot".into(), ..Default::default() }), "foot");
        assert_eq!(label(&Window { title:"  IRC  ".into(), ..Default::default() }), "IRC");
    }
}
