use crate::daemon::Daemon;
use crate::perf::perf_flag_default;
use crate::powersounds::{read_power_state, POWER_POLL};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub const PP_SAVER: &str = "power-saver";

#[derive(Default)]
pub struct AutoProfile {
    saved: String,
    active: bool,
}

impl AutoProfile {
    pub fn step(&mut self, enabled: bool, on_battery: bool, current: &str, avail: &[String]) -> String {
        let has_saver = avail.iter().any(|p| p == PP_SAVER);
        if enabled && has_saver && on_battery {
            if self.active {
                return String::new();
            }
            self.active = true;
            if current != PP_SAVER {
                self.saved = current.to_string();
                return PP_SAVER.to_string();
            }
            self.saved.clear();
            return String::new();
        }
        if self.active {
            self.active = false;
            let restore = std::mem::take(&mut self.saved);
            if !restore.is_empty() && current == PP_SAVER {
                return restore;
            }
        }
        String::new()
    }
}

pub fn watch_auto_power_saver(d: Arc<Daemon>) {
    let mut a = AutoProfile::default();
    let mut prev_ac = true;
    let mut first = true;
    loop {
        if let Some(pp) = d.power_profiles() {
            let st = read_power_state();
            let on_battery = st.present && st.discharging;
            let on_ac = !on_battery;
            let active = pp.active_profile();
            if !first && on_ac != prev_ac {
                pp.note_ac_flip();
            }
            let mut to = a.step(
                perf_flag_default("autoPowerSaverOnBattery", true),
                on_battery,
                &active,
                &pp.profiles(),
            );
            if to.is_empty() && !first && on_ac && !prev_ac {
                let saved = crate::deferred::read_persisted_profile();
                if !saved.is_empty() && saved != active {
                    to = saved;
                }
            }
            if crate::deferred::game_mode_active() {
                to.clear();
            }
            if !to.is_empty() {
                if let Err(e) = pp.set_profile(&to) {
                    eprintln!("toren-shell: auto power profile: set {to:?} failed: {e}");
                }
            }
            prev_ac = on_ac;
            first = false;
        }
        if d.quit_flag() {
            return;
        }
        thread::sleep(POWER_POLL);
        if d.quit_flag() {
            return;
        }
        let _ = Duration::from_secs(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_profile_step_lifecycle() {
        let saver = vec![
            "performance".into(),
            "balanced".into(),
            "power-saver".into(),
        ];
        let seq = [
            ("boot on AC: no switch", true, false, "balanced", ""),
            ("unplug: switch to saver, save balanced", true, true, "balanced", "power-saver"),
            ("still on battery: no re-switch", true, true, "power-saver", ""),
            ("manual perf on battery: left alone", true, true, "performance", ""),
            ("plug in after manual change: do not restore", true, false, "performance", ""),
            ("unplug again: switch, save balanced", true, true, "balanced", "power-saver"),
            ("plug in, still saver: restore balanced", true, false, "power-saver", "balanced"),
            ("on AC idle: nothing", true, false, "balanced", ""),
        ];
        let mut a = AutoProfile::default();
        for (name, enabled, on_battery, current, want) in seq {
            let got = a.step(enabled, on_battery, current, &saver);
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn auto_profile_guards() {
        let saver = vec!["balanced".into(), "power-saver".into()];
        let mut off = AutoProfile::default();
        assert_eq!(off.step(true, true, "balanced", &saver), "power-saver");
        assert_eq!(off.step(false, true, "power-saver", &saver), "balanced");

        let mut no_saver = AutoProfile::default();
        assert_eq!(
            no_saver.step(true, true, "balanced", &["balanced".into(), "performance".into()]),
            ""
        );

        let mut disabled = AutoProfile::default();
        assert_eq!(disabled.step(false, true, "balanced", &saver), "");
    }
}
