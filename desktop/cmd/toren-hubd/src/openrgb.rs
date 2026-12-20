//! OpenRGB SDK client: protocol 5 over 127.0.0.1:6742.

use crate::error::{err, Result};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const ORGB_ADDR: &str = "127.0.0.1:6742";
pub const ORGB_PROTOCOL: u32 = 5;
const ORGB_CLIENT: &str = "toren-hubd";

pub const PKT_CONTROLLER_COUNT: u32 = 0;
pub const PKT_CONTROLLER_DATA: u32 = 1;
pub const PKT_PROTOCOL_VERSION: u32 = 40;
pub const PKT_CLIENT_NAME: u32 = 50;
pub const PKT_DEVICE_LIST_UPDATED: u32 = 100;
pub const PKT_UPDATE_LEDS: u32 = 1050;
pub const PKT_UPDATE_ZONE_LEDS: u32 = 1051;
pub const PKT_UPDATE_MODE: u32 = 1101;
pub const PKT_SAVE_MODE: u32 = 1102;

pub const MODE_HAS_SPEED: u32 = 1 << 0;
pub const MODE_HAS_DIR_LR: u32 = 1 << 1;
pub const MODE_HAS_DIR_UD: u32 = 1 << 2;
pub const MODE_HAS_DIR_HV: u32 = 1 << 3;
pub const MODE_HAS_BRIGHTNESS: u32 = 1 << 4;
pub const MODE_HAS_PER_LED_COLOR: u32 = 1 << 5;
pub const MODE_HAS_MODE_COLOR: u32 = 1 << 6;
pub const MODE_MANUAL_SAVE: u32 = 1 << 8;
#[allow(dead_code)]
pub const MODE_AUTOMATIC_SAVE: u32 = 1 << 9;

pub struct OrgbDirection {
    pub name: &'static str,
    pub flag: u32,
    pub val: u32,
}

pub const ORGB_DIRECTIONS: &[OrgbDirection] = &[
    OrgbDirection {
        name: "Left",
        flag: MODE_HAS_DIR_LR,
        val: 0,
    },
    OrgbDirection {
        name: "Right",
        flag: MODE_HAS_DIR_LR,
        val: 1,
    },
    OrgbDirection {
        name: "Up",
        flag: MODE_HAS_DIR_UD,
        val: 2,
    },
    OrgbDirection {
        name: "Down",
        flag: MODE_HAS_DIR_UD,
        val: 3,
    },
    OrgbDirection {
        name: "Horizontal",
        flag: MODE_HAS_DIR_HV,
        val: 4,
    },
    OrgbDirection {
        name: "Vertical",
        flag: MODE_HAS_DIR_HV,
        val: 5,
    },
];

const ORGB_TYPES: &[&str] = &[
    "Motherboard",
    "DRAM",
    "GPU",
    "Cooler",
    "LED Strip",
    "Keyboard",
    "Mouse",
    "Mousemat",
    "Headset",
    "Headset Stand",
    "Gamepad",
    "Light",
    "Speaker",
    "Virtual",
    "Storage",
    "Case",
    "Microphone",
    "Accessory",
    "Keypad",
    "Laptop",
    "Monitor",
    "Unknown",
];

pub fn orgb_type_name(v: i32) -> String {
    if v >= 0 && (v as usize) < ORGB_TYPES.len() {
        ORGB_TYPES[v as usize].to_string()
    } else {
        "Unknown".into()
    }
}

#[derive(Clone, Debug, Default)]
pub struct OrgbMode {
    pub name: String,
    pub value: i32,
    pub flags: u32,
    pub speed_min: u32,
    pub speed_max: u32,
    pub bri_min: u32,
    pub bri_max: u32,
    pub colors_min: u32,
    pub colors_max: u32,
    pub speed: u32,
    pub bri: u32,
    pub direction: u32,
    pub color_mode: u32,
    pub colors: Vec<u32>,
}

impl OrgbMode {
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
    pub fn can_save(&self) -> bool {
        self.has(MODE_MANUAL_SAVE)
    }
    pub fn directions(&self) -> Vec<String> {
        ORGB_DIRECTIONS
            .iter()
            .filter(|d| self.has(d.flag))
            .map(|d| d.name.to_string())
            .collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct OrgbZone {
    pub name: String,
    pub type_: i32,
    pub leds: u32,
    pub start: u32,
    pub w: u32,
    pub h: u32,
    pub map: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct OrgbDevice {
    pub provider: String,
    pub provider_path: String,
    pub aliases: Vec<String>,
    pub index: i32,
    pub type_: String,
    pub name: String,
    pub vendor: String,
    pub description: String,
    pub version: String,
    pub serial: String,
    pub location: String,
    pub active_mode: i32,
    pub modes: Vec<OrgbMode>,
    pub zones: Vec<OrgbZone>,
    pub led_count: i32,
}

impl OrgbDevice {
    pub fn mode(&self, name: &str) -> Option<(usize, OrgbMode)> {
        self.modes
            .iter()
            .enumerate()
            .find(|(_, m)| m.name == name)
            .map(|(i, m)| (i, m.clone()))
    }
}

pub struct OrgbConn {
    c: TcpStream,
    dur: Duration,
    pub list_changed: bool,
}

pub fn orgb_dial(timeout: Duration) -> Result<OrgbConn> {
    let addr = ORGB_ADDR
        .to_socket_addrs()
        .map_err(|e| err(e.to_string()))?
        .next()
        .ok_or_else(|| err("openrgb: no address"))?;
    let c = TcpStream::connect_timeout(&addr, timeout).map_err(|e| err(e.to_string()))?;
    let _ = c.set_nodelay(true);
    let mut o = OrgbConn {
        c,
        dur: timeout,
        list_changed: false,
    };
    let ver = o.negotiate()?;
    if ver < 3 {
        return Err(err(format!(
            "openrgb protocol {ver} is too old for per-mode brightness"
        )));
    }
    let mut name = ORGB_CLIENT.as_bytes().to_vec();
    name.push(0);
    o.send(0, PKT_CLIENT_NAME, &name)?;
    Ok(o)
}

impl OrgbConn {
    fn negotiate(&mut self) -> Result<u32> {
        self.send(0, PKT_PROTOCOL_VERSION, &u32_bytes(ORGB_PROTOCOL))?;
        let body = self.reply(PKT_PROTOCOL_VERSION)?;
        if body.len() < 4 {
            return Err(err("openrgb: bad protocol reply"));
        }
        Ok(u32::from_le_bytes(body[0..4].try_into().unwrap()))
    }

    fn reply(&mut self, want: u32) -> Result<Vec<u8>> {
        for _ in 0..8 {
            let (_, id, body) = self.recv()?;
            if id == want {
                return Ok(body);
            }
            if id == PKT_DEVICE_LIST_UPDATED {
                self.list_changed = true;
            }
        }
        Err(err(format!("openrgb: no answer to request {want}")))
    }

    fn send(&mut self, dev: u32, id: u32, body: &[u8]) -> Result<()> {
        self.c
            .set_write_timeout(Some(self.dur))
            .map_err(|e| err(e.to_string()))?;
        let mut pkt = Vec::with_capacity(16 + body.len());
        pkt.extend_from_slice(b"ORGB");
        pkt.extend_from_slice(&dev.to_le_bytes());
        pkt.extend_from_slice(&id.to_le_bytes());
        pkt.extend_from_slice(&(body.len() as u32).to_le_bytes());
        pkt.extend_from_slice(body);
        self.c.write_all(&pkt).map_err(|e| err(e.to_string()))
    }

    fn recv(&mut self) -> Result<(u32, u32, Vec<u8>)> {
        self.c
            .set_read_timeout(Some(self.dur))
            .map_err(|e| err(e.to_string()))?;
        let mut head = [0u8; 16];
        self.c
            .read_exact(&mut head)
            .map_err(|e| err(e.to_string()))?;
        if &head[..4] != b"ORGB" {
            return Err(err("openrgb: bad packet magic"));
        }
        let dev = u32::from_le_bytes(head[4..8].try_into().unwrap());
        let id = u32::from_le_bytes(head[8..12].try_into().unwrap());
        let size = u32::from_le_bytes(head[12..16].try_into().unwrap());
        if size > 8 << 20 {
            return Err(err(format!("openrgb: packet too large ({size} bytes)")));
        }
        let mut body = vec![0u8; size as usize];
        self.c
            .read_exact(&mut body)
            .map_err(|e| err(e.to_string()))?;
        Ok((dev, id, body))
    }

    pub fn devices(&mut self) -> Result<Vec<OrgbDevice>> {
        self.send(0, PKT_CONTROLLER_COUNT, &[])?;
        let body = self.reply(PKT_CONTROLLER_COUNT)?;
        if body.len() < 4 {
            return Err(err("openrgb: bad controller count reply"));
        }
        let n = u32::from_le_bytes(body[0..4].try_into().unwrap()) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            self.send(i as u32, PKT_CONTROLLER_DATA, &u32_bytes(ORGB_PROTOCOL))?;
            let body = self.reply(PKT_CONTROLLER_DATA)?;
            let mut d = parse_device(&body).map_err(|e| err(format!("device {i}: {e}")))?;
            d.index = i as i32;
            out.push(d);
        }
        Ok(out)
    }

    pub fn set_mode(&mut self, dev: i32, idx: usize, m: &OrgbMode) -> Result<()> {
        self.send(dev as u32, PKT_UPDATE_MODE, &mode_payload(idx, m))
    }

    pub fn save_mode(&mut self, dev: i32, idx: usize, m: &OrgbMode) -> Result<()> {
        self.send(dev as u32, PKT_SAVE_MODE, &mode_payload(idx, m))
    }

    pub fn set_leds(&mut self, dev: i32, colors: &[u32]) -> Result<()> {
        let mut body = Vec::with_capacity(6 + 4 * colors.len());
        body.extend_from_slice(&u32_bytes((6 + 4 * colors.len()) as u32));
        body.extend_from_slice(&u16_bytes(colors.len() as u16));
        for c in colors {
            body.extend_from_slice(&u32_bytes(*c));
        }
        self.send(dev as u32, PKT_UPDATE_LEDS, &body)
    }

    pub fn set_zone_leds(&mut self, dev: i32, zone: usize, colors: &[u32]) -> Result<()> {
        let mut body = Vec::with_capacity(10 + 4 * colors.len());
        body.extend_from_slice(&u32_bytes((10 + 4 * colors.len()) as u32));
        body.extend_from_slice(&u32_bytes(zone as u32));
        body.extend_from_slice(&u16_bytes(colors.len() as u16));
        for c in colors {
            body.extend_from_slice(&u32_bytes(*c));
        }
        self.send(dev as u32, PKT_UPDATE_ZONE_LEDS, &body)
    }
}

pub fn mode_payload(idx: usize, m: &OrgbMode) -> Vec<u8> {
    let mut b = Vec::with_capacity(64);
    b.extend_from_slice(&u32_bytes(idx as u32));
    b.extend_from_slice(&orgb_string(&m.name));
    b.extend_from_slice(&u32_bytes(m.value as u32));
    for v in [
        m.flags,
        m.speed_min,
        m.speed_max,
        m.bri_min,
        m.bri_max,
        m.colors_min,
        m.colors_max,
        m.speed,
        m.bri,
        m.direction,
        m.color_mode,
    ] {
        b.extend_from_slice(&u32_bytes(v));
    }
    b.extend_from_slice(&u16_bytes(m.colors.len() as u16));
    for c in &m.colors {
        b.extend_from_slice(&u32_bytes(*c));
    }
    let mut out = u32_bytes((b.len() + 4) as u32);
    out.extend_from_slice(&b);
    out
}

pub fn parse_device(b: &[u8]) -> Result<OrgbDevice> {
    let mut r = Reader { b, i: 0, err: None };
    let size = r.u32();
    if size as usize != b.len() {
        return Err(err(format!("size {size} does not match {} bytes", b.len())));
    }
    let mut d = OrgbDevice::default();
    d.type_ = orgb_type_name(r.i32());
    d.name = r.str();
    d.vendor = r.str();
    d.description = r.str();
    d.version = r.str();
    d.serial = r.str();
    d.location = r.str();

    let modes = r.u16() as usize;
    d.active_mode = r.i32();
    for _ in 0..modes {
        if r.err.is_some() {
            break;
        }
        let mut m = OrgbMode::default();
        m.name = r.str();
        m.value = r.i32();
        m.flags = r.u32();
        m.speed_min = r.u32();
        m.speed_max = r.u32();
        m.bri_min = r.u32();
        m.bri_max = r.u32();
        m.colors_min = r.u32();
        m.colors_max = r.u32();
        m.speed = r.u32();
        m.bri = r.u32();
        m.direction = r.u32();
        m.color_mode = r.u32();
        let n = r.u16() as usize;
        for _ in 0..n {
            if r.err.is_some() {
                break;
            }
            m.colors.push(r.u32());
        }
        d.modes.push(m);
    }

    let mut start = 0u32;
    let zones = r.u16() as usize;
    for _ in 0..zones {
        if r.err.is_some() {
            break;
        }
        let mut z = OrgbZone {
            name: r.str(),
            type_: r.i32(),
            ..Default::default()
        };
        r.u32();
        r.u32();
        z.leds = r.u32();
        let mlen = r.u16();
        if mlen > 0 {
            z.h = r.u32();
            z.w = r.u32();
            if z.h.saturating_mul(z.w) > 1 << 20 {
                r.err = Some(format!("zone map too large: {}", z.h * z.w));
                break;
            }
            for _ in 0..(z.h as usize * z.w as usize) {
                if r.err.is_some() {
                    break;
                }
                z.map.push(r.u32());
            }
        }
        let segs = r.u16() as usize;
        for _ in 0..segs {
            if r.err.is_some() {
                break;
            }
            r.str();
            r.i32();
            r.u32();
            r.u32();
        }
        r.u32();
        z.start = start;
        start += z.leds;
        d.zones.push(z);
    }

    let leds = r.u16() as usize;
    d.led_count = leds as i32;
    for _ in 0..leds {
        if r.err.is_some() {
            break;
        }
        r.str();
        r.u32();
    }
    if let Some(e) = r.err {
        return Err(err(e));
    }
    if d.active_mode < 0 || d.active_mode as usize >= d.modes.len() {
        d.active_mode = 0;
    }
    Ok(d)
}

pub struct Reader<'a> {
    pub b: &'a [u8],
    pub i: usize,
    pub err: Option<String>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Vec<u8> {
        if self.err.is_some() {
            return vec![0; n];
        }
        if self.i + n > self.b.len() {
            self.err = Some("unexpected EOF".into());
            return vec![0; n];
        }
        let out = self.b[self.i..self.i + n].to_vec();
        self.i += n;
        out
    }
    pub fn u16(&mut self) -> u16 {
        let b = self.take(2);
        u16::from_le_bytes([b[0], b[1]])
    }
    pub fn u32(&mut self) -> u32 {
        let b = self.take(4);
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    pub fn str(&mut self) -> String {
        let n = self.u16() as usize;
        if n == 0 {
            return String::new();
        }
        let s = self.take(n);
        if self.err.is_some() {
            return String::new();
        }
        String::from_utf8_lossy(&s[..n.saturating_sub(1)]).into_owned()
    }
}

pub fn u16_bytes(v: u16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn u32_bytes(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn orgb_string(s: &str) -> Vec<u8> {
    let mut b = u16_bytes((s.len() + 1) as u16);
    b.extend_from_slice(s.as_bytes());
    b.push(0);
    b
}

#[allow(dead_code)]
fn _instant_marker() -> Instant {
    Instant::now()
}
