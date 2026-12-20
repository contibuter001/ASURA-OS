#![deny(warnings)]

//! toren-shell: core daemon, CLI/IPC, and Phase 2A non-D-Bus modules.

pub mod actions;
pub mod autoprofile;
pub mod bar;
pub mod calendar;
pub mod clipboard;
pub mod control;
pub mod crashenv;
pub mod daemon;
pub mod deferred;
pub mod hooks;
pub mod http;
pub mod icons;
pub mod keypress;
pub mod nightlight;
pub mod nightlight_schedule;
pub mod osd;
pub mod paths;
pub mod perf;
pub mod powersounds;
pub mod qsruntime;
pub mod secretexchange;
pub mod settings_store;
pub mod session;
pub mod sounds;
pub mod statestream;
pub mod support;
pub mod sun;
pub mod themecatalog;
pub mod themes_gen;
pub mod theming;
pub mod usertheme;
pub mod timeutil;
pub mod updates;
pub mod voicewatch;
pub mod wallpaper;
pub mod walltone;
pub mod weather;
pub mod wiring;
pub mod wmclient;

pub use daemon::{run_cli, Daemon};

#[cfg(test)]
pub mod testutil;
