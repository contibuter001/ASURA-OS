use crate::daemon::Daemon;
use crate::paths::state_dir;
use crate::sounds::look_path;
use serde_json::json;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;

pub fn backlight_level_path() -> PathBuf {
    state_dir().join("toren").join("backlight")
}

pub fn save_backlight(level: i32) {
    let dir = state_dir().join("toren");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = fs::write(backlight_level_path(), level.to_string());
}

pub fn restore_backlight(dev: &Path, max: i32) {
    if max <= 0 {
        return;
    }
    let Ok(b) = fs::read_to_string(backlight_level_path()) else {
        return;
    };
    let Ok(want) = b.trim().parse::<i32>() else {
        return;
    };
    if want < 1 || want > max {
        return;
    }
    if let Some(cur) = read_sys_int(&dev.join("brightness")) {
        if cur == want {
            return;
        }
    }
    let _ = fs::write(dev.join("brightness"), want.to_string());
}

pub fn backlight_device() -> Option<PathBuf> {
    let base = Path::new("/sys/class/backlight");
    if look_path("toren-hw-backlight").is_some() {
        if let Ok(out) = Command::new("toren-hw-backlight").output() {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !name.is_empty() {
                let p = base.join(&name);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    let ents = fs::read_dir(base).ok()?;
    ents.flatten().next().map(|e| base.join(e.file_name()))
}

pub fn read_sys_int(path: &Path) -> Option<i32> {
    let b = fs::read_to_string(path).ok()?;
    b.trim().parse().ok()
}

pub fn read_brightness_fraction(dev: &Path, maxb: i32) -> Option<(f64, i32)> {
    if maxb <= 0 {
        return None;
    }
    let raw = read_sys_int(&dev.join("brightness"))?;
    Some((raw as f64 / maxb as f64, raw))
}

pub struct OsdState {
    pub topic: Arc<crate::statestream::StateTopic>,
    pub seq: std::sync::atomic::AtomicI32,
}

impl OsdState {
    pub fn publish(&self, value: f64) {
        let seq = self.seq.load(std::sync::atomic::Ordering::SeqCst);
        let frame = json!({"brightness": {"seq": seq, "value": value}});
        if let Ok(b) = serde_json::to_vec(&frame) {
            self.topic.publish(b);
        }
    }

    pub fn watch_backlight(self: Arc<Self>, dev: PathBuf) {
        let Some(maxb) = read_sys_int(&dev.join("max_brightness")) else {
            return;
        };
        if maxb <= 0 {
            return;
        }
        restore_backlight(&dev, maxb);
        let path = dev.join("actual_brightness");
        let mut file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(_) => return,
        };
        let publish = |o: &OsdState| {
            if let Some((frac, raw)) = read_brightness_fraction(&dev, maxb) {
                o.publish(frac);
                save_backlight(raw);
            }
        };
        if read_actual(&mut file).is_some() {
            publish(&self);
        }
        loop {
            let mut fds = [libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLPRI | libc::POLLERR,
                revents: 0,
            }];
            let n = unsafe { libc::poll(fds.as_mut_ptr(), 1, -1) };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return;
            }
            if n == 0 {
                continue;
            }
            if read_actual(&mut file).is_none() {
                continue;
            }
            self.seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            publish(&self);
        }
    }
}

fn read_actual(file: &mut fs::File) -> Option<i32> {
    let mut buf = [0u8; 32];
    file.seek(SeekFrom::Start(0)).ok()?;
    let n = file.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    std::str::from_utf8(&buf[..n]).ok()?.trim().parse().ok()
}

pub fn start_osd(d: &Daemon) {
    let topic = d.register_topic("osd");
    let o = Arc::new(OsdState {
        topic,
        seq: std::sync::atomic::AtomicI32::new(0),
    });
    o.publish(0.0);
    if let Some(dev) = backlight_device() {
        let o2 = o.clone();
        thread::spawn(move || o2.watch_backlight(dev));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use std::os::unix::fs::PermissionsExt;

    fn fake_backlight(max: i32, live: i32) -> PathBuf {
        let dev = temp_dir().join("amdgpu_bl0");
        fs::create_dir_all(&dev).unwrap();
        fs::write(dev.join("max_brightness"), format!("{max}\n")).unwrap();
        fs::write(dev.join("brightness"), format!("{live}\n")).unwrap();
        fs::write(dev.join("actual_brightness"), format!("{live}\n")).unwrap();
        dev
    }

    #[test]
    fn read_brightness_fraction_is_linear() {
        let _g = test_lock();
        let dev = fake_backlight(65535, 65535);
        fs::write(dev.join("actual_brightness"), "41936\n").unwrap();
        let (frac, raw) = read_brightness_fraction(&dev, 65535).unwrap();
        assert_eq!(raw, 65535);
        assert_eq!(frac, 1.0);
        assert!(read_brightness_fraction(&dev, 0).is_none());
    }

    #[test]
    fn backlight_level_round_trip() {
        let _g = test_lock();
        let state = temp_dir();
        std::env::set_var("XDG_STATE_HOME", &state);
        save_backlight(4200);
        let b = fs::read_to_string(backlight_level_path()).unwrap();
        assert_eq!(b.trim(), "4200");
        let dev = fake_backlight(65535, 65535);
        restore_backlight(&dev, 65535);
        assert_eq!(read_sys_int(&dev.join("brightness")), Some(4200));
    }

    #[test]
    fn backlight_restore_ignores_unusable_state() {
        let _g = test_lock();
        let cases = [
            ("no file at all", "", 0),
            ("garbage", "not-a-number", 0),
            ("zero floor", "0", 0),
            ("above the panel max", "70000", 65535),
        ];
        for (name, file, level) in cases {
            let state = temp_dir();
            std::env::set_var("XDG_STATE_HOME", &state);
            if !file.is_empty() {
                fs::create_dir_all(backlight_level_path().parent().unwrap()).unwrap();
                fs::write(backlight_level_path(), file).unwrap();
            }
            let max = if level > 0 { level } else { 65535 };
            let dev = fake_backlight(max, max);
            restore_backlight(&dev, max);
            assert_eq!(
                read_sys_int(&dev.join("brightness")),
                Some(max),
                "{name}"
            );
        }
    }

    #[test]
    fn backlight_restore_skips_when_already_applied() {
        let _g = test_lock();
        let state = temp_dir();
        std::env::set_var("XDG_STATE_HOME", &state);
        save_backlight(3000);
        let dev = fake_backlight(65535, 3000);
        let mut perm = fs::metadata(dev.join("brightness")).unwrap().permissions();
        perm.set_mode(0o444);
        fs::set_permissions(dev.join("brightness"), perm).unwrap();
        restore_backlight(&dev, 65535);
        assert_eq!(read_sys_int(&dev.join("brightness")), Some(3000));
    }
}
