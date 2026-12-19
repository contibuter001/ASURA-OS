use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::error::Error;

/// The two sysfs classes a brightness lives in. They are also the subsystem names
/// logind's SetBrightness accepts, and nothing else is accepted by it.
pub const CLASS_BACKLIGHT: &str = "backlight";
pub const CLASS_LEDS: &str = "leds";
/// Not a sysfs class: an external monitor reached over DDC/CI through ddcutil
/// and an i2c bus.
pub const CLASS_DDC: &str = "ddc";

/// What a device lights.
pub const KIND_PANEL: &str = "panel";
pub const KIND_EXTERNAL: &str = "external";
pub const KIND_KEYBOARD: &str = "keyboard";

/// Gamma is the exponent of the curve relative steps are taken on.
///
/// Panels are driven by a duty cycle, so equal raw steps are not equal steps to
/// the eye: five percent of the range is a lurch near the bottom and invisible
/// near the top. A step is therefore five points of *perceived* brightness,
/// perceived = (raw/max)^(1/Gamma), which is what `brightnessctl -e` does with
/// its exponent. Three is the cube-root lightness curve CIE L* approximates; it
/// gives a panel about seventeen presses from full to the floor, evenly spaced.
pub const GAMMA: f64 = 3.0;

/// MinPercent is the dimmest a screen is ever driven. A backlight at zero is a
/// black screen with no way to see the next keypress land, and a panel with a
/// small range can round one percent down to nothing, so [`Device::min_raw`] never
/// returns less than one.
pub const MIN_PERCENT: f64 = 1.0;

/// Device is one backlight, keyboard backlight or DDC/CI monitor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub class: String,
    pub name: String,
    pub kind: String,
    pub r#type: String,
    pub brightness: i32,
    pub max: i32,
    pub bus: i32,
    pub label: String,
    pub unread: bool,
    pub dir: String,
}

impl Device {
    /// File is the attribute a sysfs write goes to. A DDC/CI monitor has no sysfs
    /// brightness file, so the empty string keeps a careless writer from touching one.
    pub fn file(&self) -> String {
        if self.class == CLASS_DDC {
            return String::new();
        }
        Path::new(&self.dir)
            .join("brightness")
            .to_string_lossy()
            .into_owned()
    }

    /// Percent is the linear level, 0..100: what a slider and the OSD show.
    pub fn percent(&self) -> f64 {
        if self.max <= 0 {
            return 0.0;
        }
        f64::from(self.brightness) / f64::from(self.max) * 100.0
    }

    /// MinRaw is the lowest raw value this device is driven to. A keyboard may be
    /// switched off; a screen may not.
    pub fn min_raw(&self) -> i32 {
        if self.kind == KIND_KEYBOARD {
            return 0;
        }
        let floor = (f64::from(self.max) * MIN_PERCENT / 100.0).ceil() as i32;
        floor.max(1)
    }

    /// Clamp keeps a raw value inside what the device accepts.
    pub fn clamp(&self, raw: i32) -> i32 {
        raw.max(self.min_raw()).min(self.max)
    }

    /// FromPercent turns a linear percentage into a raw value. The percentage is
    /// clamped first, so 150 means full and 0 means the floor rather than an error: a
    /// slider that overshoots by a pixel should not fail.
    pub fn from_percent(&self, mut p: f64) -> i32 {
        p = p.clamp(0.0, 100.0);
        self.clamp((p / 100.0 * f64::from(self.max)).round() as i32)
    }

    /// Stepped is the raw value points steps away from the current one.
    ///
    /// For a screen the points are perceived percentage points on the Gamma curve and
    /// the result always moves by at least one raw unit, because a panel with a small
    /// range (acpi_video0 is often 0..7) would otherwise swallow a five percent step
    /// and the key would appear dead. A keyboard backlight has a handful of levels, so
    /// there the points are whole levels.
    pub fn stepped(&self, points: f64) -> i32 {
        if self.kind == KIND_KEYBOARD {
            return self.clamp(self.brightness + points.round() as i32);
        }
        if self.max <= 0 {
            return self.brightness;
        }
        let mut perceived =
            (f64::from(self.brightness) / f64::from(self.max)).powf(1.0 / GAMMA) * 100.0 + points;
        perceived = perceived.clamp(0.0, 100.0);
        let mut raw = ((perceived / 100.0).powf(GAMMA) * f64::from(self.max)).round() as i32;
        if points > 0.0 && raw <= self.brightness {
            raw = self.brightness + 1;
        } else if points < 0.0 && raw >= self.brightness {
            raw = self.brightness - 1;
        }
        self.clamp(raw)
    }

    /// Target is the raw value a request asks of this device.
    pub fn target(&self, r: Request) -> i32 {
        if r.relative {
            self.stepped(r.value)
        } else {
            self.from_percent(r.value)
        }
    }
}

/// Request is a parsed brightness change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Request {
    /// Relative requests are steps from the current level; absolute ones name the
    /// level.
    pub relative: bool,
    /// Value is a linear percentage when absolute, and signed step points (levels,
    /// for a keyboard) when relative.
    pub value: f64,
}

/// ParseRequest reads the forms the keys, the shell and brightnessctl users write:
///
/// ```text
/// 40  40%     an absolute level
/// +5  -5      a relative step
/// 5%+ 5%-     the same, in brightnessctl's spelling
/// ```
///
/// A bare number is absolute and a signed one is relative, because "-5" meaning
/// "set to minus five" has no use and "5" meaning "step up five" would make the
/// keys and the slider disagree about what a plain number is.
pub fn parse_request(s: &str) -> Result<Request, Error> {
    let mut s = s.trim().to_string();
    if s.is_empty() {
        return Err(Error::new("empty brightness value"));
    }

    let mut sign = 0;
    if let Some(stripped) = s.strip_suffix("%+") {
        sign = 1;
        s = stripped.to_string();
    } else if let Some(stripped) = s.strip_suffix("%-") {
        sign = -1;
        s = stripped.to_string();
    } else if let Some(stripped) = s.strip_prefix('+') {
        sign = 1;
        s = stripped.to_string();
    } else if let Some(stripped) = s.strip_prefix('-') {
        sign = -1;
        s = stripped.to_string();
    }
    if let Some(stripped) = s.strip_suffix('%') {
        s = stripped.to_string();
    }

    let parsed = s.parse::<f64>();
    let n = match parsed {
        Ok(n) if !n.is_nan() && !n.is_infinite() && n >= 0.0 && n <= 100.0 => n,
        _ => {
            return Err(Error::new(format!(
                "{s:?} is not a brightness: use 40, 40%, +5 or -5"
            )));
        }
    };
    if sign == 0 {
        return Ok(Request {
            relative: false,
            value: n,
        });
    }
    Ok(Request {
        relative: true,
        value: f64::from(sign) * n,
    })
}

/// Sysfs is a view of a /sys tree. Root is "/sys" on a machine and a fixture
/// directory in a test, which is the only reason it is a field.
#[derive(Clone, Debug)]
pub struct Sysfs {
    pub root: String,
}

/// System is the real /sys.
pub fn system() -> Sysfs {
    Sysfs {
        root: "/sys".to_string(),
    }
}

impl Sysfs {
    /// Devices lists every screen backlight and keyboard backlight, screens first,
    /// each group in name order.
    ///
    /// Only /sys/class/leds entries named *kbd_backlight* are keyboards. The rest of
    /// the class is status lights (caps lock, the network port LEDs), none of which
    /// is a brightness anyone wants a key for.
    pub fn devices(&self) -> Vec<Device> {
        let mut out = self.read(CLASS_BACKLIGHT, "*", KIND_PANEL);
        out.extend(self.read(CLASS_LEDS, "*kbd_backlight*", KIND_KEYBOARD));
        out
    }

    fn read(&self, class: &str, pattern: &str, kind: &str) -> Vec<Device> {
        let glob_pat = Path::new(&self.root)
            .join("class")
            .join(class)
            .join(pattern);
        let mut dirs = glob_paths(&glob_pat);
        dirs.sort();

        let mut out = Vec::new();
        for dir in dirs {
            let Some(cur) = read_int(&dir.join("brightness")) else {
                continue;
            };
            let Some(top) = read_int(&dir.join("max_brightness")) else {
                continue;
            };
            // A device with no readable range cannot be stepped or clamped. It is
            // skipped rather than reported with a guessed maximum.
            if top <= 0 {
                continue;
            }
            out.push(Device {
                class: class.to_string(),
                name: file_name(&dir),
                kind: kind.to_string(),
                r#type: read_string(&dir.join("type")),
                brightness: cur,
                max: top,
                dir: dir.to_string_lossy().into_owned(),
                ..Device::default()
            });
        }
        out
    }

    /// Find returns the device with this name. A name of the form class/name, such as
    /// backlight/intel_backlight, is accepted for the rare machine where a screen and
    /// a LED share one.
    pub fn find(&self, name: &str) -> Option<Device> {
        let (class, bare) = match name.split_once('/') {
            Some((class, bare)) => (class, bare),
            None => ("", name),
        };
        self.devices()
            .into_iter()
            .find(|d| d.name == bare && (class.is_empty() || d.class == class))
    }

    /// Panel is the backlight that drives the laptop's own screen.
    ///
    /// The first device by name is not it. A laptop with a discrete GPU registers
    /// several: a native one for the panel, a firmware one that changes nothing, and
    /// on some ASUS models an nvidia_wmi_ec_backlight beside the real one. Writes to
    /// the wrong one succeed and the screen does not move, which looks exactly like
    /// dead keys. So the choice is made on the one fact that cannot be wrong: the
    /// backlight whose connector is a *connected* internal panel (eDP, LVDS, DSI).
    /// Only when the DRM tree cannot answer does a name list decide.
    pub fn panel(&self) -> Option<Device> {
        let panels: Vec<Device> = self
            .devices()
            .into_iter()
            .filter(|d| d.kind == KIND_PANEL)
            .collect();
        if panels.is_empty() {
            return None;
        }

        for d in &panels {
            if self.drives_connected_panel(d) {
                return Some(d.clone());
            }
        }

        for prefix in [
            "amdgpu_bl",
            "intel_backlight",
            "acpi_video",
            "nvidia_wmi_ec_backlight",
        ] {
            for d in &panels {
                if d.name.starts_with(prefix) {
                    return Some(d.clone());
                }
            }
        }
        Some(panels[0].clone())
    }

    /// Keyboard is the keyboard backlight. A name that ends in kbd_backlight wins
    /// over one with a zone suffix (kbd_backlight_1), which is one of several RGB
    /// zones and not the whole-keyboard level.
    pub fn keyboard(&self) -> Option<Device> {
        let devices = self.devices();
        let mut first: Option<Device> = None;
        for d in devices {
            if d.kind != KIND_KEYBOARD {
                continue;
            }
            if d.name.ends_with("kbd_backlight") {
                return Some(d);
            }
            if first.is_none() {
                first = Some(d);
            }
        }
        first
    }

    /// drivesConnectedPanel follows a backlight's device link. It takes one of two
    /// shapes: the link is the DRM connector itself (amdgpu and Intel, cardN-eDP-N),
    /// or it is the GPU's PCI node (nvidia_0), in which case the answer is whether
    /// the DRM card on that same PCI node has a connected panel connector.
    fn drives_connected_panel(&self, d: &Device) -> bool {
        let Ok(link) = fs::canonicalize(Path::new(&d.dir).join("device")) else {
            return false;
        };
        if panel_connector().is_match(&file_name(&link)) {
            return read_string(&link.join("status")) == "connected";
        }

        let cards_pat = Path::new(&self.root).join("class").join("drm").join("card[0-9]*");
        for card in glob_paths(&cards_pat) {
            let name = file_name(&card);
            if !drm_card().is_match(&name) {
                continue;
            }
            let Ok(pci) = fs::canonicalize(card.join("device")) else {
                continue;
            };
            if pci != link {
                continue;
            }
            if self.card_has_connected_panel(&name) {
                return true;
            }
        }
        false
    }

    fn card_has_connected_panel(&self, card: &str) -> bool {
        for kind in ["eDP", "LVDS", "DSI"] {
            let pat = Path::new(&self.root)
                .join("class")
                .join("drm")
                .join(format!("{card}-{kind}-*"));
            for conn in glob_paths(&pat) {
                if read_string(&conn.join("status")) == "connected" {
                    return true;
                }
            }
        }
        false
    }

    /// Externals lists the connected DRM connectors that are not the laptop's panel,
    /// sorted. Whether an external monitor is plugged in is a sysfs read, and it is
    /// the gate in front of everything that talks to a monitor over i2c.
    pub fn externals(&self) -> Vec<String> {
        let pat = Path::new(&self.root).join("class").join("drm").join("*-*");
        let mut out = Vec::new();
        for conn in glob_paths(&pat) {
            let name = file_name(&conn);
            if !name.starts_with("card")
                || name.contains("Writeback")
                || panel_connector().is_match(&name)
            {
                continue;
            }
            if read_string(&conn.join("status")) == "connected" {
                out.push(name);
            }
        }
        out.sort();
        out
    }
}

fn panel_connector() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-(eDP|LVDS|DSI)-").expect("panel connector regex"))
}

fn drm_card() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^card[0-9]+$").expect("drm card regex"))
}

fn glob_paths(pattern: &Path) -> Vec<PathBuf> {
    let Some(pat) = pattern.to_str() else {
        return Vec::new();
    };
    let Ok(paths) = glob::glob(pat) else {
        return Vec::new();
    };
    paths.filter_map(Result::ok).collect()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn read_string(path: &Path) -> String {
    match fs::read(path) {
        Ok(b) => String::from_utf8_lossy(&b).trim().to_string(),
        Err(_) => String::new(),
    }
}

fn read_int(path: &Path) -> Option<i32> {
    read_string(path).parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{names, Tree};

    #[test]
    fn devices_are_screens_and_keyboard_backlights_only() {
        let f = Tree::new();
        f.backlight("intel_backlight", 31944, 96000);
        f.led("asus::kbd_backlight", 1, 3);
        // Status lights live in the same class and are not brightnesses anyone wants.
        f.led("input3::capslock", 0, 1);
        f.led("phy0-led", 1, 1);
        // A device with no usable range cannot be stepped, so it is not listed.
        f.backlight("broken", 5, 0);

        let got = f.sys().devices();
        let want = ["intel_backlight", "asus::kbd_backlight"];
        assert_eq!(names(&got), want, "devices = {:?}, want {:?}", names(&got), want);
        assert_eq!(got[0].kind, KIND_PANEL);
        assert_eq!(got[0].class, CLASS_BACKLIGHT);
        assert_eq!(got[0].r#type, "raw");
        assert_eq!(got[1].kind, KIND_KEYBOARD);
        assert_eq!(got[1].class, CLASS_LEDS);
        assert_eq!(got[1].max, 3);
        let pct = got[0].percent();
        assert!(
            pct >= 33.2 && pct <= 33.3,
            "percent = {pct}, want 33.3"
        );
    }

    #[test]
    fn no_devices_is_not_an_error() {
        let f = Tree::new();
        let got = f.sys().devices();
        assert!(got.is_empty(), "devices = {:?}, want none", names(&got));
        assert!(f.sys().panel().is_none(), "a desktop reported a panel");
        assert!(
            f.sys().keyboard().is_none(),
            "a desktop reported a keyboard backlight"
        );
    }

    // The panel selection cases are the regression suite upstream wrote for its
    // toren-hw-backlight, ported: each is a laptop shape that made a name-ordered
    // pick land on a backlight that changes nothing.
    #[test]
    fn panel_is_the_backlight_on_the_connected_connector() {
        {
            // two native backlights, only one panel connected
            let f = Tree::new();
            let off = f.connector("card2-eDP-0", "disconnected");
            let on = f.connector("card2-eDP-2", "connected");
            f.link(&off, &Path::new(&f.backlight("amdgpu_bl0", 10, 255)).join("device"));
            f.link(&on, &Path::new(&f.backlight("amdgpu_bl2", 10, 255)).join("device"));

            let got = f.sys().panel();
            assert_eq!(
                got.as_ref().map(|d| d.name.as_str()),
                Some("amdgpu_bl2"),
                "panel = {got:?}, want amdgpu_bl2"
            );
        }

        {
            // backlight on the GPU's PCI node
            let f = Tree::new();
            let pci = Path::new(&f.root).join("devices").join("pci").join("gpu");
            fs::create_dir_all(&pci).unwrap();
            let card = Path::new(&f.root).join("class").join("drm").join("card0");
            f.write(&card.join("dev"), "226:0");
            f.link(&pci, &card.join("device"));
            f.connector("card0-eDP-1", "connected");
            f.link(&pci, &Path::new(&f.backlight("nvidia_0", 10, 100)).join("device"));
            f.backlight("amdgpu_bl0", 10, 255);

            let got = f.sys().panel().expect("panel");
            assert_eq!(got.name, "nvidia_0", "panel = {}, want nvidia_0", got.name);
        }

        {
            // no connected panel falls back to the name list
            let f = Tree::new();
            f.link(
                f.connector("card0-eDP-0", "disconnected"),
                &Path::new(&f.backlight("amdgpu_bl0", 10, 255)).join("device"),
            );
            f.backlight("nvidia_wmi_ec_backlight", 10, 100);

            let got = f.sys().panel().expect("panel");
            assert_eq!(got.name, "amdgpu_bl0", "panel = {}, want amdgpu_bl0", got.name);
        }

        {
            // no DRM tree at all
            let f = Tree::new();
            f.backlight("nvidia_wmi_ec_backlight", 10, 100);
            f.backlight("amdgpu_bl0", 10, 255);

            let got = f.sys().panel().expect("panel");
            assert_eq!(got.name, "amdgpu_bl0", "panel = {}, want amdgpu_bl0", got.name);
        }

        {
            // the ASUS TUF F15: one Intel backlight on eDP-1
            let f = Tree::new();
            f.link(
                f.connector("card1-eDP-1", "connected"),
                &Path::new(&f.backlight("intel_backlight", 31944, 96000)).join("device"),
            );
            f.connector("card0-HDMI-A-1", "disconnected");

            let got = f.sys().panel().expect("panel");
            assert_eq!(got.name, "intel_backlight");
            assert_eq!(got.max, 96000);
        }

        {
            // an unlinked device with a name nobody knows still gets picked
            let f = Tree::new();
            f.backlight("zz_vendor", 1, 10);
            let got = f.sys().panel().expect("panel");
            assert_eq!(got.name, "zz_vendor");
        }
    }

    #[test]
    fn keyboard_prefers_the_whole_keyboard_level() {
        let f = Tree::new();
        f.led("rgb:kbd_backlight_1", 0, 255);
        f.led("rgb:kbd_backlight", 1, 255);

        let got = f.sys().keyboard().expect("keyboard");
        assert_eq!(got.name, "rgb:kbd_backlight");

        // With only a zone to go on, a zone is better than nothing.
        let g = Tree::new();
        g.led("rgb:kbd_backlight_1", 0, 255);
        let got = g.sys().keyboard().expect("zone-only keyboard");
        assert_eq!(got.name, "rgb:kbd_backlight_1");
    }

    #[test]
    fn find_accepts_a_class_qualified_name() {
        let f = Tree::new();
        f.backlight("intel_backlight", 5, 10);
        f.led("asus::kbd_backlight", 1, 3);

        for name in ["intel_backlight", "backlight/intel_backlight"] {
            let d = f.sys().find(name);
            assert_eq!(
                d.as_ref().map(|d| d.name.as_str()),
                Some("intel_backlight"),
                "Find({name:?}) = {d:?}"
            );
        }
        assert!(
            f.sys().find("leds/intel_backlight").is_none(),
            "a class-qualified name matched the wrong class"
        );
        let d = f.sys().find("asus::kbd_backlight").expect("keyboard by name");
        assert_eq!(d.class, CLASS_LEDS);
        assert!(
            f.sys().find("nope").is_none(),
            "found a device that does not exist"
        );
    }

    #[test]
    fn externals_are_connected_connectors_that_are_not_the_panel() {
        let f = Tree::new();
        f.connector("card1-eDP-1", "connected");
        f.connector("card1-DP-2", "connected");
        f.connector("card1-HDMI-A-1", "disconnected");
        f.connector("card1-Writeback-1", "connected");
        f.connector("card0-HDMI-A-2", "connected");
        f.write(
            &Path::new(&f.root).join("class").join("drm").join("version"),
            "1.1",
        );

        let want = ["card0-HDMI-A-2", "card1-DP-2"];
        let got = f.sys().externals();
        assert_eq!(got, want, "externals = {got:?}, want {want:?}");

        let g = Tree::new();
        g.connector("card1-eDP-1", "connected");
        let got = g.sys().externals();
        assert!(
            got.is_empty(),
            "a laptop on its own has externals {got:?}"
        );
    }

    #[test]
    fn min_raw_never_reaches_zero_on_a_screen() {
        let cases = [
            (KIND_PANEL, 96000, 960),
            (KIND_PANEL, 255, 3),
            (KIND_PANEL, 100, 1),
            (KIND_PANEL, 7, 1),
            (KIND_PANEL, 1, 1),
            (KIND_KEYBOARD, 3, 0),
        ];
        for (kind, top, want) in cases {
            let d = Device {
                kind: kind.to_string(),
                max: top,
                ..Device::default()
            };
            assert_eq!(
                d.min_raw(),
                want,
                "{kind} max {top}: MinRaw = {}, want {want}",
                d.min_raw()
            );
        }
    }

    #[test]
    fn from_percent_clamps_to_the_safe_range() {
        let d = Device {
            kind: KIND_PANEL.to_string(),
            max: 96000,
            brightness: 31944,
            ..Device::default()
        };
        let cases = [
            (50.0, 48000),
            (100.0, 96000),
            (150.0, 96000),
            (0.0, 960),
            (-20.0, 960),
            (0.2, 960),
        ];
        for (pct, want) in cases {
            assert_eq!(
                d.from_percent(pct),
                want,
                "FromPercent({pct}) = {}, want {want}",
                d.from_percent(pct)
            );
        }

        // A keyboard may be switched off, and a percentage of three levels rounds.
        let k = Device {
            kind: KIND_KEYBOARD.to_string(),
            max: 3,
            ..Device::default()
        };
        assert_eq!(k.from_percent(0.0), 0, "keyboard off");
        assert_eq!(k.from_percent(50.0), 2, "keyboard 50%");
    }

    #[test]
    fn stepping_is_even_and_always_moves() {
        let mut d = Device {
            kind: KIND_PANEL.to_string(),
            max: 96000,
            brightness: 96000,
            ..Device::default()
        };

        let mut path = Vec::new();
        for _ in 0..40 {
            let next = d.stepped(-5.0);
            assert!(
                next <= d.brightness,
                "a down step went up: {} -> {next}",
                d.brightness
            );
            if next == d.brightness {
                break;
            }
            path.push(next);
            d.brightness = next;
        }
        assert_eq!(
            d.brightness,
            d.min_raw(),
            "stepping down stopped at {}, want the floor {}",
            d.brightness,
            d.min_raw()
        );
        // Even perceived steps: about seventeen presses from full to the floor.
        assert!(
            (14..=22).contains(&path.len()),
            "full to floor took {} presses ({path:?})",
            path.len()
        );

        // The floor is a floor: another press stays put.
        assert_eq!(d.stepped(-5.0), d.min_raw(), "below the floor");

        let mut up = 0;
        while up < 40 {
            let next = d.stepped(5.0);
            if next == d.brightness {
                break;
            }
            assert!(
                next >= d.brightness,
                "an up step went down: {} -> {next}",
                d.brightness
            );
            d.brightness = next;
            up += 1;
        }
        assert_eq!(
            d.brightness, d.max,
            "stepping up stopped at {}, want {}",
            d.brightness, d.max
        );
        assert!(
            (14..=22).contains(&up),
            "floor to full took {up} presses"
        );
    }

    #[test]
    fn stepping_on_the_current_level_of_the_f15() {
        // 31944/96000 is where this laptop was when the numbers were taken.
        let d = Device {
            kind: KIND_PANEL.to_string(),
            max: 96000,
            brightness: 31944,
            ..Device::default()
        };
        let up = d.stepped(5.0);
        let down = d.stepped(-5.0);
        assert!(
            down < d.brightness && d.brightness < up,
            "steps from {}: down {down} up {up}",
            d.brightness
        );
        // Five perceived points is a visible step and not a lurch.
        assert!(
            up <= 45000 && down >= 24000,
            "steps are too coarse: down {down} up {up}"
        );
    }

    #[test]
    fn a_small_range_still_moves_on_every_press() {
        // acpi_video0 is often 0..7: five percent of that rounds to nothing.
        let mut d = Device {
            kind: KIND_PANEL.to_string(),
            max: 7,
            brightness: 7,
            ..Device::default()
        };
        let mut seen = vec![d.brightness];
        for _ in 0..20 {
            let next = d.stepped(-5.0);
            if next == d.brightness {
                break;
            }
            d.brightness = next;
            seen.push(next);
        }
        let want = [7, 6, 5, 4, 3, 2, 1];
        assert_eq!(seen, want, "path = {seen:?}, want {want:?}");
    }

    #[test]
    fn a_keyboard_steps_by_whole_levels() {
        let mut d = Device {
            kind: KIND_KEYBOARD.to_string(),
            max: 3,
            brightness: 1,
            ..Device::default()
        };
        let mut seen = Vec::new();
        for step in [1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0] {
            d.brightness = d.stepped(step);
            seen.push(d.brightness);
        }
        let want = [2, 3, 3, 2, 1, 0, 0];
        assert_eq!(seen, want, "levels = {seen:?}, want {want:?}");
    }

    #[test]
    fn parse_request_accepts_and_rejects() {
        let good = [
            ("40", Request { relative: false, value: 40.0 }),
            ("40%", Request { relative: false, value: 40.0 }),
            (" 7 ", Request { relative: false, value: 7.0 }),
            ("0", Request { relative: false, value: 0.0 }),
            ("100%", Request { relative: false, value: 100.0 }),
            ("12.5%", Request { relative: false, value: 12.5 }),
            ("+5", Request { relative: true, value: 5.0 }),
            ("-5", Request { relative: true, value: -5.0 }),
            ("+5%", Request { relative: true, value: 5.0 }),
            ("-5%", Request { relative: true, value: -5.0 }),
            ("5%+", Request { relative: true, value: 5.0 }),
            ("5%-", Request { relative: true, value: -5.0 }),
        ];
        for (input, want) in good {
            let got = parse_request(input);
            assert_eq!(got.as_ref().ok(), Some(&want), "ParseRequest({input:?}) = {got:?}; want {want:?}");
        }

        for input in [
            "", " ", "abc", "101", "-101", "5%%", "NaN", "inf", "+", "--5", "5%+%", "1,5",
        ] {
            let got = parse_request(input);
            assert!(got.is_err(), "ParseRequest({input:?}) = {got:?}, want an error");
        }
    }

    #[test]
    fn target_routes_absolute_and_relative() {
        let d = Device {
            kind: KIND_PANEL.to_string(),
            max: 1000,
            brightness: 500,
            ..Device::default()
        };
        assert_eq!(
            d.target(Request {
                relative: false,
                value: 25.0
            }),
            250,
            "absolute target"
        );
        assert!(
            d.target(Request {
                relative: true,
                value: 5.0
            }) > 500,
            "relative target"
        );
    }
}
