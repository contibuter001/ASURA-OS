use crate::daemon::Daemon;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use toren_wm::{all_capabilities, action_by_name, Caps, Client, Context, Frame, FrameKind};

#[derive(Serialize)]
struct WmTopicFrame {
    provider: String,
    #[serde(rename = "workspaceModel")]
    workspace_model: String,
    ready: bool,
    caps: BTreeMap<String, bool>,
    #[serde(rename = "focusedOutput")]
    focused_output: String,
    outputs: Vec<toren_wm::Output>,
    workspaces: Vec<toren_wm::Workspace>,
    windows: Vec<toren_wm::Window>,
    #[serde(rename = "configFiles")]
    config_files: Vec<String>,
    #[serde(rename = "overviewOpen")]
    overview_open: bool,
    #[serde(rename = "keyboardLayout")]
    keyboard_layout: String,
    #[serde(rename = "keyboardLayouts")]
    keyboard_layouts: Vec<String>,
    versions: BTreeMap<String, i32>,
}

pub fn start_wm(d: &Arc<Daemon>) {
    d.wm_topic.lock().unwrap().replace(d.register_topic("wm"));
    d.publish_wm();
    let d2 = d.clone();
    d.register_call(
        "wm.act",
        Arc::new(move |raw: Value| {
            let action = raw
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let args: Vec<String> = raw
                .get("args")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let Some(act) = action_by_name(&action) else {
                return Err(format!("unknown action: {action}"));
            };
            let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            if let Some(wmc) = &d2.wmc {
                wmc.act(act, &arg_refs).map_err(|e| e.to_string())?;
            } else {
                return Err("no window manager provider available".into());
            }
            Ok(serde_json::json!({"ok": true}))
        }),
    );
    let d3 = d.clone();
    thread::spawn(move || watch_window_manager(d3));
}

impl Daemon {
    pub fn on_wm_frame(&self, f: Frame) {
        {
            let mut g = self.wm.lock().unwrap();
            match f.kind {
                FrameKind::Focus => g.active_mon = f.focused_output,
                FrameKind::Outputs => g.outputs = f.outputs,
                FrameKind::Workspaces => g.workspaces = f.workspaces,
                FrameKind::Windows => g.windows = f.windows,
                FrameKind::Keyboard => {
                    g.kbd_layout = f.keyboard_layout;
                    g.kbd_list = f.keyboard_layouts;
                }
                FrameKind::Overview => g.overview = f.overview_open,
                FrameKind::Ready => g.ready = true,
            }
            *g.versions.entry(f.kind.as_str().to_string()).or_insert(0) += 1;
        }
        self.publish_wm();
    }

    pub fn publish_wm(&self) {
        let topic = self.wm_topic.lock().unwrap().clone();
        let Some(topic) = topic else {
            return;
        };
        let caps = self
            .wmc
            .as_ref()
            .and_then(|c| c.caps().ok())
            .unwrap_or_default();
        let mut frame = WmTopicFrame {
            provider: caps.name.clone(),
            workspace_model: match caps.workspace_model {
                toren_wm::WorkspaceModel::Fixed => "fixed".into(),
                toren_wm::WorkspaceModel::Dynamic => "dynamic".into(),
            },
            ready: false,
            caps: BTreeMap::new(),
            focused_output: String::new(),
            outputs: vec![],
            workspaces: vec![],
            windows: vec![],
            config_files: caps.config_files.clone(),
            overview_open: false,
            keyboard_layout: String::new(),
            keyboard_layouts: vec![],
            versions: BTreeMap::new(),
        };
        for c in all_capabilities() {
            frame.caps.insert(c.0.to_string(), caps.has(c));
        }
        {
            let g = self.wm.lock().unwrap();
            frame.ready = g.ready;
            frame.focused_output = g.active_mon.clone();
            frame.overview_open = g.overview;
            frame.keyboard_layout = g.kbd_layout.clone();
            frame.keyboard_layouts = g.kbd_list.clone();
            frame.outputs = g.outputs.clone();
            frame.workspaces = g.workspaces.clone();
            frame.windows = g.windows.clone();
            frame.versions = g.versions.iter().map(|(k, v)| (k.clone(), *v)).collect();
        }
        if let Ok(b) = serde_json::to_vec(&frame) {
            topic.publish(b);
        }
    }
}

fn watch_window_manager(d: Arc<Daemon>) {
    let min_backoff = Duration::from_millis(150);
    let max_backoff = Duration::from_secs(5);
    let mut backoff = min_backoff;
    loop {
        if d.quit_flag() {
            return;
        }
        let mut got_frame = false;
        if let Some(wmc) = &d.wmc {
            let ctx = Context::background();
            let d2 = d.clone();
            let _ = wmc.watch(&ctx, |f| {
                got_frame = true;
                d2.on_wm_frame(f);
            });
        }
        if d.quit_flag() {
            return;
        }
        if got_frame {
            backoff = min_backoff;
        }
        thread::sleep(backoff);
        backoff = std::cmp::min(backoff * 2, max_backoff);
    }
}

pub fn caps_instance(wmc: &Option<Arc<Client>>) -> String {
    wmc.as_ref()
        .and_then(|c| c.caps().ok())
        .map(|c: Caps| c.instance)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::Daemon;
    use std::time::Duration;
    use toren_wm::{Client, Frame, FrameKind};

    #[test]
    fn focus_frame_updates_cache() {
        let d = Daemon::new_for_test();
        d.on_wm_frame(Frame {
            kind: FrameKind::Focus,
            focused_output: "DP-1".into(),
            ..Default::default()
        });
        assert_eq!(d.active_monitor(), "DP-1");
        d.on_wm_frame(Frame {
            kind: FrameKind::Focus,
            ..Default::default()
        });
        assert_eq!(d.active_monitor(), "");
    }

    #[test]
    fn active_monitor_cold_cache_empty() {
        let d = Daemon::new_for_test();
        assert_eq!(d.active_monitor(), "");
    }

    #[test]
    fn monitor_concurrent() {
        let d = Arc::new(Daemon::new_for_test());
        let d2 = d.clone();
        let done = thread::spawn(move || {
            for _ in 0..2000 {
                d2.on_wm_frame(Frame {
                    kind: FrameKind::Focus,
                    focused_output: "DP-1".into(),
                    ..Default::default()
                });
                d2.on_wm_frame(Frame {
                    kind: FrameKind::Focus,
                    ..Default::default()
                });
            }
        });
        for _ in 0..2000 {
            let _ = d.active_monitor();
        }
        done.join().unwrap();
    }

    #[test]
    fn overview_frame_updates_cache() {
        let d = Daemon::new_for_test();
        d.on_wm_frame(Frame {
            kind: FrameKind::Overview,
            overview_open: true,
            ..Default::default()
        });
        assert!(d.wm.lock().unwrap().overview);
        d.on_wm_frame(Frame {
            kind: FrameKind::Overview,
            overview_open: false,
            ..Default::default()
        });
        assert!(!d.wm.lock().unwrap().overview);
    }

    #[test]
    fn publish_carries_keyboard_and_versions() {
        let mut d = Daemon::new_for_test();
        d.wmc = Some(Arc::new(Client::open_named("does-not-exist")));
        let topic = crate::statestream::StateTopic::new_state();
        *d.wm_topic.lock().unwrap() = Some(topic.clone());
        let sub = topic.subscribe();
        d.on_wm_frame(Frame {
            kind: FrameKind::Keyboard,
            keyboard_layout: "English (US)".into(),
            keyboard_layouts: vec!["us".into(), "dvorak".into()],
            ..Default::default()
        });
        let frame = sub
            .recv_timeout(Duration::from_secs(2))
            .expect("no frame published");
        let out: Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(out["keyboardLayout"], "English (US)");
        assert_eq!(out["keyboardLayouts"].as_array().unwrap().len(), 2);
        assert_eq!(out["versions"]["keyboard"], 1);
        assert!(out["versions"].get("windows").is_none() || out["versions"]["windows"] == 0);
        topic.unsubscribe(&sub);
    }
}
