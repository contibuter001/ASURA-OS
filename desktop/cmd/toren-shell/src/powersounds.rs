use crate::sounds::{
    read_trim, play_sound, SOUND_BATTERY_LOW, SOUND_POWER_PLUG, SOUND_POWER_UNPLUG,
};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const POWER_SUPPLY_ROOT: &str = "/sys/class/power_supply";
pub const BATTERY_LOW_PERCENT: i32 = 4;
pub const BATTERY_LOW_REPEAT: Duration = Duration::from_secs(60);
pub const POWER_POLL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub have_ac: bool,
    pub online: bool,
    pub present: bool,
    pub discharging: bool,
    pub percent: i32,
}

pub fn read_power_state() -> PowerState {
    read_power_state_from(Path::new(POWER_SUPPLY_ROOT))
}

pub fn read_power_state_from(root: &Path) -> PowerState {
    let mut st = PowerState::default();
    let Ok(entries) = std::fs::read_dir(root) else {
        return st;
    };
    for e in entries.flatten() {
        let base = root.join(e.file_name());
        match read_trim(&base.join("type")).as_str() {
            "Mains" | "USB" | "USB_C" | "USB_PD" | "USB_PD_DRP" => {
                st.have_ac = true;
                if read_trim(&base.join("online")) == "1" {
                    st.online = true;
                }
            }
            "Battery" => {
                if read_trim(&base.join("scope")).eq_ignore_ascii_case("Device") {
                    continue;
                }
                if read_trim(&base.join("present")) == "1" {
                    st.present = true;
                }
                if read_trim(&base.join("status")).eq_ignore_ascii_case("Discharging") {
                    st.discharging = true;
                }
                if let Ok(n) = read_trim(&base.join("capacity")).parse::<i32>() {
                    st.percent = n;
                }
            }
            _ => {}
        }
    }
    st
}

#[derive(Default)]
pub struct PowerCue {
    ac_seen: bool,
    last_ac: bool,
    low_active: bool,
    last_low: Option<Instant>,
}

impl PowerCue {
    pub fn step(&mut self, st: PowerState, now: Instant) -> Vec<&'static str> {
        let mut cues = Vec::new();
        if st.have_ac {
            if !self.ac_seen {
                self.ac_seen = true;
                self.last_ac = st.online;
            } else if st.online != self.last_ac {
                self.last_ac = st.online;
                cues.push(if st.online {
                    SOUND_POWER_PLUG
                } else {
                    SOUND_POWER_UNPLUG
                });
            }
        }
        let low = st.present && st.discharging && st.percent < BATTERY_LOW_PERCENT;
        if low {
            let due = !self.low_active
                || self
                    .last_low
                    .map(|t| now.duration_since(t) >= BATTERY_LOW_REPEAT)
                    .unwrap_or(true);
            if due {
                cues.push(SOUND_BATTERY_LOW);
                self.last_low = Some(now);
            }
            self.low_active = true;
        } else {
            self.low_active = false;
        }
        cues
    }
}

pub fn watch_power_sounds(quit: Arc<std::sync::atomic::AtomicBool>) {
    let mut c = PowerCue::default();
    loop {
        for cue in c.step(read_power_state(), Instant::now()) {
            play_sound(cue);
        }
        if quit.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        thread::sleep(POWER_POLL);
        if quit.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::known_sound;
    use crate::testutil::temp_dir;
    use std::fs;
    use std::time::Instant;

    #[test]
    fn known_sound_table() {
        for ev in [
            crate::sounds::SOUND_SHUTTER,
            crate::sounds::SOUND_VOLUME_CHANGE,
            crate::sounds::SOUND_BATTERY_LOW,
            crate::sounds::SOUND_POWER_PLUG,
            crate::sounds::SOUND_POWER_UNPLUG,
        ] {
            assert!(known_sound(ev), "{ev}");
        }
        for ev in ["", "timer", "shutter ", "unknown"] {
            assert!(!known_sound(ev), "{ev}");
        }
    }

    #[test]
    fn power_cue_skips_first_ac() {
        let mut c = PowerCue::default();
        let now = Instant::now();
        assert!(c
            .step(
                PowerState {
                    have_ac: true,
                    online: true,
                    ..Default::default()
                },
                now
            )
            .is_empty());
        let cues = c.step(
            PowerState {
                have_ac: true,
                online: false,
                ..Default::default()
            },
            now,
        );
        assert_eq!(cues, vec![SOUND_POWER_UNPLUG]);
        let cues = c.step(
            PowerState {
                have_ac: true,
                online: true,
                ..Default::default()
            },
            now,
        );
        assert_eq!(cues, vec![SOUND_POWER_PLUG]);
        assert!(c
            .step(
                PowerState {
                    have_ac: true,
                    online: true,
                    ..Default::default()
                },
                now
            )
            .is_empty());
    }

    #[test]
    fn power_cue_battery_low() {
        let mut c = PowerCue::default();
        let t0 = Instant::now();
        let low = PowerState {
            present: true,
            discharging: true,
            percent: 3,
            ..Default::default()
        };
        assert_eq!(c.step(low, t0), vec![SOUND_BATTERY_LOW]);
        assert!(c.step(low, t0 + Duration::from_secs(59)).is_empty());
        assert_eq!(
            c.step(low, t0 + Duration::from_secs(60)),
            vec![SOUND_BATTERY_LOW]
        );
        assert!(c
            .step(
                PowerState {
                    present: true,
                    discharging: true,
                    percent: 4,
                    ..Default::default()
                },
                t0 + Duration::from_secs(120)
            )
            .is_empty());
        assert_eq!(
            c.step(low, t0 + Duration::from_secs(121)),
            vec![SOUND_BATTERY_LOW]
        );
    }

    #[test]
    fn power_cue_charging_silent() {
        let mut c = PowerCue::default();
        let now = Instant::now();
        assert!(c
            .step(
                PowerState {
                    present: true,
                    discharging: false,
                    percent: 1,
                    ..Default::default()
                },
                now
            )
            .is_empty());
        assert!(c
            .step(
                PowerState {
                    present: false,
                    discharging: true,
                    percent: 1,
                    ..Default::default()
                },
                now
            )
            .is_empty());
    }

    fn write_supply(root: &Path, name: &str, attrs: &[(&str, &str)]) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        for (k, v) in attrs {
            fs::write(dir.join(k), format!("{v}\n")).unwrap();
        }
    }

    #[test]
    fn read_power_state_skips_peripheral_battery() {
        let root = temp_dir();
        write_supply(&root, "ADP0", &[("type", "Mains"), ("online", "0")]);
        write_supply(
            &root,
            "BAT0",
            &[
                ("type", "Battery"),
                ("present", "1"),
                ("status", "Discharging"),
                ("capacity", "70"),
            ],
        );
        write_supply(
            &root,
            "hid-0003:05AC:029C.000D-battery-144",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("present", "1"),
                ("status", "Discharging"),
                ("capacity", "2"),
            ],
        );
        let st = read_power_state_from(&root);
        assert_eq!(
            st,
            PowerState {
                have_ac: true,
                online: false,
                present: true,
                discharging: true,
                percent: 70
            }
        );
        assert!(PowerCue::default().step(st, Instant::now()).is_empty());
    }

    #[test]
    fn read_power_state_usbc_charging() {
        let root = temp_dir();
        write_supply(
            &root,
            "ucsi-source-psy-USBC000:001",
            &[("type", "USB"), ("online", "1")],
        );
        write_supply(
            &root,
            "BAT0",
            &[
                ("type", "Battery"),
                ("present", "1"),
                ("status", "Charging"),
                ("capacity", "50"),
            ],
        );
        let st = read_power_state_from(&root);
        assert_eq!(
            st,
            PowerState {
                have_ac: true,
                online: true,
                present: true,
                discharging: false,
                percent: 50
            }
        );
    }
}
