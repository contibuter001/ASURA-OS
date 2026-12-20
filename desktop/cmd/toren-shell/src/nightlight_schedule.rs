use crate::sun::{day_sun, in_nocturnal_window};
use crate::timeutil::LocalTime;
use serde::{Deserialize, Serialize};
use std::fs;
use std::time::Duration;

pub use crate::nightlight::{NightlightState, ERR_NIGHTLIGHT_UNAVAILABLE};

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

pub(crate) struct SchedInner {
    pub(crate) mode: String,
    pub(crate) margin_min: i32,
    pub(crate) last_desire: bool,
}

impl Default for SchedInner {
    fn default() -> Self {
        Self {
            mode: NL_SCHED_OFF.into(),
            margin_min: NL_DEFAULT_MARGIN_MIN,
            last_desire: false,
        }
    }
}

impl NightlightState {
    /// Report the live schedule mode under the lock.
    pub fn schedule_mode(&self) -> String {
        self.sched.lock().unwrap().mode.clone()
    }

    pub fn sched_margin_min(&self) -> i32 {
        self.sched.lock().unwrap().margin_min
    }

    /// Restore the persisted schedule mode at daemon start. A missing or
    /// unreadable file is the default: schedule off.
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

    /// Move the mode and margin, persisting the pair. Unknown modes are
    /// refused by name so a UI bug cannot silently disable the schedule.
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

    /// Tick the follow-the-sun edge check for the life of the daemon: once
    /// immediately, then every five minutes.
    pub fn run_schedule(&self) {
        self.tick_schedule();
        loop {
            if self.wait_for_stop(NL_TICK_EVERY) {
                return;
            }
            self.tick_schedule();
        }
    }

    /// Apply the schedule when it is on and the desired state moved. Fails safe
    /// without sun data, never repeats a successful desire, and only records a
    /// desired state after the intent succeeded.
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statestream::StateTopic;
    use crate::sun::day_sun;
    use crate::testutil::{temp_dir, test_lock};
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn nightlight_schedule_round_trip() {
        let _g = test_lock();
        let dir = temp_dir();
        let sched = dir.join("toren-nightlight-schedule.json");
        let n = NightlightState::new_with(
            None,
            None,
            dir.clone(),
            PathBuf::new(),
            sched.clone(),
        );
        assert_eq!(n.schedule_mode(), NL_SCHED_OFF);
        n.set_schedule(NL_SCHED_SUN, Some(30)).unwrap();
        assert_eq!(n.schedule_mode(), NL_SCHED_SUN);
        let m = NightlightState::new_with(None, None, dir.clone(), PathBuf::new(), sched);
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
        let _g = test_lock();
        if day_sun().window_observed() {
            return;
        }
        let dir = temp_dir();
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = NightlightState::new_with(
            Some(topic.clone()),
            None,
            dir.clone(),
            PathBuf::new(),
            dir.join("toren-nightlight-schedule.json"),
        );
        n.set_schedule(NL_SCHED_SUN, Some(0)).unwrap();
        n.tick_schedule();
        assert!(sub.recv_timeout(Duration::from_millis(50)).is_none());
        topic.unsubscribe(&sub);
    }

    #[test]
    fn nightlight_schedule_frame_shape() {
        let _g = test_lock();
        let dir = temp_dir();
        let topic = StateTopic::new_state();
        let sub = topic.subscribe();
        let n = NightlightState::new_with(
            Some(topic.clone()),
            None,
            dir.clone(),
            dir.join("toren-nightlight"),
            dir.join("toren-nightlight-schedule.json"),
        );
        n.set_schedule(NL_SCHED_SUN, Some(45)).unwrap();
        n.publish(true);
        let frame = sub.recv_timeout(Duration::from_secs(1)).unwrap();
        let got: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(got["on"], true);
        assert_eq!(got["temperature"], NL_DEFAULT_TEMP);
        assert_eq!(got["schedule"], "sun");
        assert_eq!(got["marginMin"], 45);
        topic.unsubscribe(&sub);
    }
}
