//! Finds the screen and keyboard backlights a machine exposes, chooses the right
//! panel, and works out where a brightness change should land.
//!
//! It exists because the obvious tool does not work on Ubuntu. The sysfs
//! brightness file of a backlight is group video, the user is not in video, and
//! the brightnessctl in the archive is built without logind support, so
//! `brightnessctl set` is refused on every laptop. systemd-logind will write the
//! value on behalf of the active session's owner, and [`Logind`] makes that call.
//! The rules that decide *what* to write live here instead of in shell scripts so
//! they can be tested against a fake sysfs tree.

#![deny(warnings)]

mod ddc;
mod error;
mod set;
mod sysfs;
mod unix;

#[cfg(test)]
mod test_support;

pub use ddc::{
    parse_ddc_brightness, parse_ddc_detect, short_label, Ddc, DdcMonitor, DdcRunner,
};
pub use error::Error;
pub use set::{
    Brightnessctl, Bus, BusArg, Chain, Direct, Logind, Writer, WritableBy, LOGIND_DEST,
    LOGIND_METHOD, LOGIND_SESSION,
};
pub use sysfs::{
    parse_request, Device, Request, Sysfs, CLASS_BACKLIGHT, CLASS_DDC, CLASS_LEDS, GAMMA,
    KIND_EXTERNAL, KIND_KEYBOARD, KIND_PANEL, MIN_PERCENT,
};
pub use set::default_chain;
pub use sysfs::system;
pub use unix::{access_writable, look_path};
