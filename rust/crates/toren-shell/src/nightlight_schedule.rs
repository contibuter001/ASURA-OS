use crate::statestream::StateTopic;
use crate::sun::{day_sun, in_nocturnal_window};
use crate::timeutil::LocalTime;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const NL_SCHED_OFF: &str = "off";
pub const NL_SCHED_SUN: &str = "sun";
pub const NL_TICK_EVERY: Duration = Duration::from_secs(5 * 60);
pub const NL_DEFAULT_MARGIN_MIN: i32 = 60;
pub const NL_DEFAULT_TEMP: i32 = 4000;
pub const ERR_NIGHTLIGHT_SCHEDULE: &str = "night light schedule mode must be off or sun";

#[derive(Serialize, Deserialize)]
struct NightlightSchedule {
    mode: String,
    #[serde(rename = "marginMin")]
    margin_min: i32,
}

pub struct NightlightState {
    pub topic: Option<Arc<StateTopic>>,
    pub state_dir: PathBuf,
    pub temp_file: PathBuf,
    pub sched_file: PathBuf,
    sched: Mutex<SchedInner>,
}

struct SchedInner {
    mode: String,
    margin_min: i32,
    last_desire: bool,
}

impl NightlightState {
    pub fn new() -> Self {
        Self {
            topic: None,
            state_dir: PathBuf::new(),
            temp_file: PathBuf::new(),
            sched_file: PathBuf::new(),
            sched: Mutex::new(SchedInner {
                mode: NL_SCHED_OFF.into(),
                margin_min: NL_DEFAULT_MARGIN_MIN,
                last_desire: false,
            }),
        }
    }

    pub fn schedule_mode(&self) -> String {
        self.sched.lock().unwrap().mode.clone()
    }

    pub fn sched_margin_min(&self) -> i32 {
        self.sched.lock().unwrap().margin_min
    }

    pub fn load_schedule(&self) {
        if self.sched_file.as_os_str().is_empty() {
            return;
        }
        let Ok(b) = fs::read(&self.sched_file) else {
            return;
        };
        let Ok(mut s) = serde_json::from_slice::<NightlightSchedule>(&b) else {
            return;
        };
        if s.mode != NL_SCHED_SUN {
            s.mode = NL_SCHED_OFF.into();
        }
        if s.margin_min < 0 {
            s.margin_min = 0;
        }
        let mut g = self.sched.lock().unwrap();
        g.mode = s.mode;
        g.margin_min = s.margin_min;
        g.last_desire = false;
    }

    pub fn set_schedule(&self, mode: &str, margin_min: Option<i32>) -> Result<(), String> {
        if mode != NL_SCHED_OFF && mode != NL_SCHED_SUN {
            return Err(ERR_NIGHTLIGHT_SCHEDULE.into());
        }
        let out = {
            let mut g = self.sched.lock().unwrap();
            if mode == NL_SCHED_SUN {
                g.last_desire = false;
            }
            g.mode = mode.to_string();
            if let Some(m) = margin_min {
                if m >= 0 {
                    g.margin_min = m;
                }
            }
            NightlightSchedule {
                mode: g.mode.clone(),
                margin_min: g.margin_min,
            }
        };
        if self.sched_file.as_os_str().is_empty() {
            return Ok(());
        }
        let b = serde_json::to_vec(&out).map_err(|e| e.to_string())?;
        fs::write(&self.sched_file, b).map_err(|e| e.to_string())
    }

    pub fn tick_schedule(&self) {
        let (mode, margin, last) = {
            let g = self.sched.lock().unwrap();
            (g.mode.clone(), g.margin_min, g.last_desire)
        };
        if mode != NL_SCHED_SUN {
            return;
        }
        let (sunrise, sunset, ok) = day_sun().window();
        if !ok {
            return;
        }
        let want = in_nocturnal_window(
            LocalTime::now(),
            sunrise,
            sunset,
            Duration::from_secs((margin.max(0) as u64) * 60),
        );
        if want == last {
            return;
        }
        let err = if want {
            self.intent("on")
        } else {
            self.intent("off")
        };
        if let Err(e) = err {
            eprintln!("toren-shell: night light schedule tick failed: {e}");
            return;
        }
        self.sched.lock().unwrap().last_desire = want;
    }

    /// Phase 2 owns the live night-light backend. Schedule ticks call this hook.
    pub fn intent(&self, _verb: &str) -> Result<(), String> {
        Err("nightlight: not implemented yet".into())
    }

    pub fn saved_temp(&self) -> i32 {
        let Ok(b) = fs::read_to_string(&self.temp_file) else {
            return NL_DEFAULT_TEMP;
        };
        match b.trim().parse::<i32>() {
            Ok(v) if v > 0 => v,
            _ => NL_DEFAULT_TEMP,
        }
    }

    pub fn publish(&self, on: bool) {
        let Some(topic) = &self.topic else {
            return;
        };
        let frame = serde_json::json!({
            "on": on,
            "temperature": self.saved_temp(),
            "schedule": self.schedule_mode(),
            "marginMin": self.sched_margin_min(),
        });
        if let Ok(b) = serde_json::to_vec(&frame) {
            topic.publish(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statestream::StateTopic;
    use crate::sun::day_sun;
    use crate::testutil::temp_dir;
    use std::time::Duration;

    #[test]
    fn nightlight_schedule_round_trip() {
        let dir = temp_dir();
        let n = NightlightState {
            topic: None,
            state_dir: dir.clone(),
            temp_file: PathBuf::new(),
            sched_file: dir.join("toren-nightlight-schedule.json"),
            sched: Mutex::new(SchedInner {
                mode: NL_SCHED_OFF.into(),
                margin_min: NL_DEFAULT_MARGIN_MIN,
                last_desire: false,
            }),
        };
        assert_eq!(n.schedule_mode(), NL_SCHED_OFF);
        n.set_schedule(NL_SCHED_SUN, Some(30)).unwrap();
        assert_eq!(n.schedule_mode(), NL_SCHED_SUN);
        let m = NightlightState {
            topic: None,
            state_dir: dir.clone(),
            temp_file: PathBuf::new(),
            sched_file: n.sched_file.clone(),
            sched: Mutex::new(SchedInner {
                mode: NL_SCHED_OFF.into(),
                margin_min: NL_DEFAULT_MARGIN_MIN,
                last_desire: false,
            }),
        };
        m.load_schedule();
        assert_eq!(m.schedule_mode(), NL_SCHED_SUN);
        assert_eq!(m.sched_margin_min(), 30);
        assert_eq!(
            n.set_schedule("eclipse", None).unwrap_err(),
            ERR_NIGHTLIGHT_SCHEDULE
        );
    }

    #[test]
    fn nightlight_tick_fails_safe_without_sun() {
        if day_sun().window_observed() {
            return;
        }
        let dir = temp_dir();
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = NightlightState {
            topic: Some(topic.clone()),
            state_dir: dir.clone(),
            temp_file: PathBuf::new(),
            sched_file: dir.join("toren-nightlight-schedule.json"),
            sched: Mutex::new(SchedInner {
                mode: NL_SCHED_SUN.into(),
                margin_min: 0,
                last_desire: false,
            }),
        };
        n.tick_schedule();
        assert!(sub.recv_timeout(Duration::from_millis(50)).is_none());
        topic.unsubscribe(&sub);
    }

    #[test]
    fn nightlight_schedule_frame_shape() {
        let dir = temp_dir();
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = NightlightState {
            topic: Some(topic.clone()),
            state_dir: dir.clone(),
            temp_file: dir.join("toren-nightlight"),
            sched_file: dir.join("toren-nightlight-schedule.json"),
            sched: Mutex::new(SchedInner {
                mode: NL_SCHED_SUN.into(),
                margin_min: 45,
                last_desire: false,
            }),
        };
        n.publish(true);
        let frame = sub.recv_timeout(Duration::from_secs(1)).unwrap();
        let got: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(got["on"], true);
        assert_eq!(got["schedule"], "sun");
        assert_eq!(got["marginMin"], 45);
        topic.unsubscribe(&sub);
    }
}
