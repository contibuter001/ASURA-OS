use crate::act::{hyprland_caps, run_act};
use crate::action::action_capability;
use crate::apply::{apply_store, defaults_json, unhonored, ApplyReport};
use crate::binds::{load_catalogue, BindRow};
use crate::caps::Caps;
use crate::error::{WmError, WmResult};
use crate::legend::{build_bind_rows, live_binds};
use crate::live::{detect, Detection, PROVIDER_HYPRLAND};
use crate::outputs::apply_outputs_file;
use crate::paths::desktop_store_path;
use crate::plugins::run_plugins;
use crate::schema::SCHEMA_ROWS;
use crate::state::Snapshot;
use crate::state_read::read_state;
use crate::store::load_store;
use std::sync::Mutex;

pub struct Client {
    detection: Detection,
    caps: Mutex<Option<Caps>>,
}

impl Client {
    pub fn open() -> Self {
        Self {
            detection: detect(),
            caps: Mutex::new(None),
        }
    }

    pub fn open_named(name: &str) -> Self {
        Self {
            detection: Detection {
                name: name.into(),
                live: false,
                source: "explicit".into(),
            },
            caps: Mutex::new(None),
        }
    }

    pub fn detection(&self) -> &Detection {
        &self.detection
    }

    pub fn available(&self) -> bool {
        self.detection.name == PROVIDER_HYPRLAND
    }

    pub fn caps(&self) -> WmResult<Caps> {
        let mut guard = self.caps.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = guard.as_ref() {
            return Ok(c.clone());
        }
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        let c = hyprland_caps();
        *guard = Some(c.clone());
        Ok(c)
    }

    pub fn can(&self, want: &str) -> bool {
        self.caps().map(|c| c.has(want)).unwrap_or(false)
    }

    pub fn act(&self, a: &str, args: &[String]) -> WmResult<()> {
        self.act_output(a, args).map(|_| ())
    }

    pub fn act_output(&self, a: &str, args: &[String]) -> WmResult<String> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        let need = action_capability(a);
        if !need.is_empty() {
            let caps = self.caps()?;
            if !caps.has(need) {
                return Err(WmError::Unsupported(a.to_string()));
            }
        }
        run_act(a, args)
    }

    pub fn apply(&self, store_path: &str) -> WmResult<ApplyReport> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        apply_store(store_path, false)
    }

    pub fn dry_run(&self, store_path: &str) -> WmResult<ApplyReport> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        Ok(ApplyReport {
            provider: PROVIDER_HYPRLAND.into(),
            unhonored: unhonored(store_path),
            ..Default::default()
        })
    }

    pub fn preview(&self, store_path: &str) -> WmResult<ApplyReport> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        apply_store(store_path, true)
    }

    pub fn state(&self) -> WmResult<Snapshot> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        read_state()
    }

    pub fn defaults(&self) -> WmResult<Vec<u8>> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        defaults_json()
    }

    pub fn schema(&self) -> WmResult<Vec<serde_json::Value>> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        serde_json::from_slice(SCHEMA_ROWS).map_err(|e| WmError::msg(format!("schema: {e}")))
    }

    pub fn binds(&self) -> WmResult<Vec<BindRow>> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        let cat = load_catalogue().map_err(WmError::msg)?;
        Ok(build_bind_rows(
            &cat,
            &load_store(desktop_store_path()),
            live_binds().as_deref(),
        ))
    }

    pub fn plugins(&self, args: &[String]) -> WmResult<Vec<u8>> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        if args.is_empty() {
            return Err(WmError::msg("plugins needs list|sync|rebuild|add|remove"));
        }
        run_plugins(args)
    }

    pub fn apply_outputs(&self, layout_path: &str) -> WmResult<ApplyReport> {
        if !self.available() {
            return Err(WmError::NoProvider);
        }
        if !self.can(crate::caps::CAP_MONITOR_CONFIG) {
            return Err(WmError::Unsupported("output layout".into()));
        }
        apply_outputs_file(layout_path)
    }
}

pub fn compact_json<T: serde::Serialize>(v: &T) -> WmResult<Vec<u8>> {
    Ok(serde_json::to_vec(v)?)
}
