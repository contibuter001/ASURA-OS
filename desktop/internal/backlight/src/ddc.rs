use std::collections::HashSet;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;

use crate::error::Error;
use crate::sysfs::{Device, CLASS_DDC, KIND_EXTERNAL};
use crate::unix::{look_path, run_combined};

// A DDC/CI monitor is not a sysfs backlight: it answers over i2c. ddcutil is
// the tool that walks the buses and speaks VCP to it. The timeouts are the
// measured costs: detect walks every i2c bus (11.5s on a hybrid laptop),
// while a single getvcp/setvcp is fast.
const DDC_DETECT_TIMEOUT: Duration = Duration::from_secs(15);
const DDC_QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const DDC_SET_TIMEOUT: Duration = Duration::from_secs(4);

/// DdcRunner runs ddcutil and returns its combined output. A test injects one;
/// the zero value reaches the real binary on PATH.
pub type DdcRunner = Rc<dyn Fn(&[&str]) -> Result<Vec<u8>, Error>>;

/// Ddc discovers and controls external monitors over DDC/CI. It also implements
/// Writer, so it can sit in a normal brightness Chain beside the sysfs routes.
#[derive(Clone, Default)]
pub struct Ddc {
    pub run: Option<DdcRunner>,
}

impl Ddc {
    pub fn name(&self) -> &'static str {
        "ddcutil"
    }

    fn run(&self, timeout: Duration, args: &[&str]) -> (Vec<u8>, Option<Error>) {
        if let Some(run) = &self.run {
            return match run(args) {
                Ok(out) => (out, None),
                Err(err) => (Vec::new(), Some(err)),
            };
        }
        let Some(bin) = look_path("ddcutil") else {
            return (
                Vec::new(),
                Some(Error::unavailable("ddcutil is not installed")),
            );
        };
        match run_combined(&bin, args, timeout) {
            Ok(out) => (out, None),
            Err(err) => (err.to_string().into_bytes(), Some(err)),
        }
    }

    /// Detect finds the external monitors ddcutil can talk to. The caller gates it
    /// on sysfs: a laptop with no external connector must not pay for the i2c walk.
    pub fn detect(&self) -> Result<Vec<Device>, Error> {
        let (out, err) = self.run(DDC_DETECT_TIMEOUT, &["detect", "--brief"]);
        let monitors = parse_ddc_detect(&String::from_utf8_lossy(&out));
        if monitors.is_empty() {
            return match err {
                Some(err) => Err(err),
                None => Ok(Vec::new()),
            };
        }

        let mut devices = Vec::with_capacity(monitors.len());
        let mut seen = HashSet::new();
        for m in monitors {
            if !seen.insert(m.bus) {
                continue;
            }
            devices.push(Device {
                class: CLASS_DDC.to_string(),
                name: format!("ddc-{}", m.bus),
                kind: KIND_EXTERNAL.to_string(),
                r#type: "ddc".to_string(),
                bus: m.bus,
                label: m.connector,
                // ddcutil detect does not print the current brightness; Read fills
                // it in when a level is actually needed.
                max: 100,
                unread: true,
                ..Device::default()
            });
        }
        devices.sort_by_key(|d| d.bus);
        Ok(devices)
    }

    /// Read replaces a DDC device's guessed level with the monitor's real VCP 10
    /// value. A monitor that refuses is left Unread rather than reported as zero.
    pub fn read(&self, mut device: Device) -> Result<Device, Error> {
        if device.class != CLASS_DDC || device.bus <= 0 {
            return Err(Error::unavailable("not a DDC/CI monitor"));
        }
        let bus = device.bus.to_string();
        let (out, err) = self.run(
            DDC_QUERY_TIMEOUT,
            &["-b", &bus, "getvcp", "10", "--brief"],
        );
        if let Some(err) = err {
            return Err(err);
        }
        let text = String::from_utf8_lossy(&out);
        let Some((current, mut top)) = parse_ddc_brightness(&text) else {
            return Err(Error::new(format!(
                "ddcutil on bus {} did not report a brightness",
                device.bus
            )));
        };
        if top <= 0 {
            top = 100;
        }
        device.brightness = current;
        device.max = top;
        device.unread = false;
        Ok(device)
    }

    /// Write sets VCP 10 on a DDC/CI monitor. --noverify is deliberate: the CLI
    /// reads the level itself when it needs one, and ddcutil's verification pass is
    /// slow enough to make a held brightness key feel dead.
    pub fn write(&self, device: &Device, mut raw: i32) -> Result<(), Error> {
        if device.class != CLASS_DDC || device.bus <= 0 {
            return Err(Error::unavailable(
                "ddcutil only writes a DDC/CI monitor",
            ));
        }
        if raw < 0 {
            raw = 0;
        }
        let bus = device.bus.to_string();
        let raw_s = raw.to_string();
        let (_, err) = self.run(
            DDC_SET_TIMEOUT,
            &["-b", &bus, "setvcp", "10", &raw_s, "--noverify"],
        );
        match err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

/// DdcMonitor is one display ddcutil found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DdcMonitor {
    pub bus: i32,
    /// e.g. card1-DP-2, empty when ddcutil cannot name it
    pub connector: String,
}

fn ddc_display() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^Display\s+\d+\s*$").expect("ddc display regex"))
}

fn ddc_bus_line() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"I2C bus:\s+/dev/i2c-(\d+)").expect("ddc bus regex"))
}

fn ddc_conn_line() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"DRM connector:\s+(\S+)").expect("ddc connector regex"))
}

fn ddc_card() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^card\d+-").expect("ddc card regex"))
}

fn ddc_vcp10() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^VCP\s+10\s+\S+\s+(\d+)\s+(\d+)").expect("ddc vcp regex"))
}

/// ParseDdcDetect reads `ddcutil detect --brief`. Invalid-display blocks and the
/// preamble are ignored: a monitor is only real when its block has an i2c bus.
pub fn parse_ddc_detect(text: &str) -> Vec<DdcMonitor> {
    let mut out = Vec::new();
    let mut cur: Option<DdcMonitor> = None;

    let flush = |cur: &mut Option<DdcMonitor>, out: &mut Vec<DdcMonitor>| {
        if let Some(m) = cur.take() {
            if m.bus > 0 {
                out.push(m);
            }
        }
    };

    for line in text.split('\n') {
        if ddc_display().is_match(line.trim()) {
            flush(&mut cur, &mut out);
            cur = Some(DdcMonitor::default());
            continue;
        }
        let Some(monitor) = cur.as_mut() else {
            continue;
        };
        if let Some(caps) = ddc_bus_line().captures(line) {
            if let Ok(bus) = caps[1].parse::<i32>() {
                monitor.bus = bus;
            }
        }
        if let Some(caps) = ddc_conn_line().captures(line) {
            monitor.connector = caps[1].to_string();
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// ShortLabel is ddcutil's connector without its card prefix: card1-DP-2 -> DP-2.
pub fn short_label(connector: &str) -> String {
    ddc_card().replace(connector, "").into_owned()
}

/// ParseDdcBrightness reads a `ddcutil getvcp 10 --brief` line, VCP 10 C 50 100.
pub fn parse_ddc_brightness(text: &str) -> Option<(i32, i32)> {
    let caps = ddc_vcp10().captures(text)?;
    let current: i32 = caps[1].parse().ok()?;
    let top: i32 = caps[2].parse().ok()?;
    if top <= 0 {
        return None;
    }
    Some((current, top))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::set::WritableBy;
    use crate::sysfs::CLASS_BACKLIGHT;
    use crate::test_support::f15;
    use std::cell::RefCell;

    #[test]
    fn parse_ddc_detect_reads_brief_output() {
        let text = "Invalid display
   I2C bus:  /dev/i2c-2
   DRM connector:           card0-eDP-1

Display 1
   I2C bus:  /dev/i2c-7
   DRM connector:           card1-DP-2
   Monitor:                 DEL:U2720Q

Display 2
   I2C bus:  /dev/i2c-8
";
        let want = vec![
            DdcMonitor {
                bus: 7,
                connector: "card1-DP-2".to_string(),
            },
            DdcMonitor {
                bus: 8,
                connector: String::new(),
            },
        ];
        let got = parse_ddc_detect(text);
        assert_eq!(got, want, "monitors = {got:#?}, want {want:#?}");
        let none = parse_ddc_detect("No displays found\n");
        assert!(
            none.is_empty(),
            "a machine with no ddc displays reported {none:#?}"
        );
    }

    #[test]
    fn parse_ddc_brightness_reads_vcp10() {
        let cases = [
            ("VCP 10 C 40 100\n", Some((40, 100))),
            ("VCP 10 NC 0 100\n", Some((0, 100))),
            ("VCP 10 C 35 100\n", Some((35, 100))),
            ("VCP 60 C 50 100\n", None),
            ("VCP 10 C 40 0\n", None),
            ("", None),
        ];
        for (input, want) in cases {
            let got = parse_ddc_brightness(input);
            assert_eq!(
                got, want,
                "ParseDdcBrightness({input:?}) = {got:?}; want {want:?}"
            );
        }
    }

    #[test]
    fn ddc_detect_read_and_write_use_the_bus() {
        let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let calls_run = calls.clone();
        let run: DdcRunner = Rc::new(move |args: &[&str]| {
            calls_run
                .borrow_mut()
                .push(args.iter().map(|s| s.to_string()).collect());
            match args {
                ["detect", "--brief"] => Ok(
                    b"Display 1\n   I2C bus:  /dev/i2c-7\n   DRM connector:           card1-DP-2\n"
                        .to_vec(),
                ),
                ["-b", _, "getvcp", "10", "--brief"] => Ok(b"VCP 10 C 35 100\n".to_vec()),
                ["-b", _, "setvcp", "10", _, "--noverify"] => Ok(Vec::new()),
                _ => Err(Error::new("unexpected ddcutil call")),
            }
        });
        let ddc = Ddc { run: Some(run) };

        let devices = ddc.detect().expect("detect");
        assert_eq!(devices.len(), 1, "Detect = {devices:#?}");
        let d = &devices[0];
        assert_eq!(d.class, CLASS_DDC);
        assert_eq!(d.kind, KIND_EXTERNAL);
        assert_eq!(d.bus, 7);
        assert_eq!(d.name, "ddc-7");
        assert_eq!(d.label, "card1-DP-2");
        assert!(d.unread);
        assert_eq!(short_label(&d.label), "DP-2");

        let fresh = ddc.read(d.clone()).expect("read");
        assert!(!fresh.unread);
        assert_eq!(fresh.brightness, 35);
        assert_eq!(fresh.max, 100);
        ddc.write(&fresh, 55).expect("write");

        let want: Vec<Vec<String>> = vec![
            vec!["detect".into(), "--brief".into()],
            vec![
                "-b".into(),
                "7".into(),
                "getvcp".into(),
                "10".into(),
                "--brief".into(),
            ],
            vec![
                "-b".into(),
                "7".into(),
                "setvcp".into(),
                "10".into(),
                "55".into(),
                "--noverify".into(),
            ],
        ];
        assert_eq!(*calls.borrow(), want, "calls = {:#?}\nwant   {want:#?}", calls.borrow());
    }

    #[test]
    fn ddc_refuses_a_sysfs_backlight() {
        let err = Ddc::default().read(f15()).unwrap_err();
        assert!(
            err.is_unavailable(),
            "Read of a sysfs device = {err}, want ErrUnavailable"
        );
        let err = Ddc::default().write(&f15(), 1).unwrap_err();
        assert!(
            err.is_unavailable(),
            "Write to a sysfs device = {err}, want ErrUnavailable"
        );
        let _ = CLASS_BACKLIGHT;
    }

    #[test]
    fn writable_by_names_ddcutil_for_an_external_monitor() {
        let external = Device {
            class: CLASS_DDC.to_string(),
            name: "ddc-7".to_string(),
            kind: KIND_EXTERNAL.to_string(),
            bus: 7,
            max: 100,
            ..Device::default()
        };
        let ddc = Ddc {
            run: Some(Rc::new(|_| Ok(Vec::new()))),
        };

        let chain = crate::set::Chain::from_writers(vec![
            Box::new(crate::set::Logind {
                dial: Some(crate::test_support::dialer(
                    crate::test_support::FakeBus::new(),
                )),
            }),
            Box::new(crate::set::Brightnessctl),
            Box::new(crate::set::Direct),
            Box::new(ddc.clone()),
        ]);
        assert_eq!(
            WritableBy(&external, &chain),
            "ddcutil",
            "external route"
        );

        // The sysfs routes must not claim an external monitor, and ddcutil must not
        // claim the laptop panel.
        let chain = crate::set::Chain::from_writers(vec![
            Box::new(crate::set::Logind {
                dial: Some(crate::test_support::dialer(
                    crate::test_support::FakeBus::new(),
                )),
            }),
            Box::new(crate::set::Direct),
            Box::new(ddc),
        ]);
        assert_eq!(WritableBy(&f15(), &chain), "logind", "internal route");
    }
}
