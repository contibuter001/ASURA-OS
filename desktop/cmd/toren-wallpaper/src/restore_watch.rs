use crate::daemon::Daemon;
use serde_json::{Map,Value};
use std::collections::HashMap;
use std::thread;
use std::time::Duration;
impl Daemon{pub fn retry_restore(&self){for _ in 0..30{thread::sleep(Duration::from_secs(1));let(want,applied)=self.restore_outputs();if want==0||applied>0{return;}}self.restore_fallback();}pub fn restore_fallback(&self){let(want,applied)=self.restore_outputs();if want==0||applied>0{return;}let src=self.default_wallpaper();if !src.exists(){return;}let mut state:HashMap<String,Map<String,Value>>=self.outputs_state_raw();if state.is_empty(){return;}for e in state.values_mut(){e.insert("path".into(),Value::String(src.display().to_string()));}self.save_outputs_raw(&state);let(_,applied)=self.restore_outputs();if applied>0{eprintln!("toren-wallpaper: recorded wallpaper never arrived; painted {}",src.file_name().unwrap_or_default().to_string_lossy());}}}
