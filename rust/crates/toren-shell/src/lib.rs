#![deny(warnings)]

//! toren-shell Phase 1: core daemon, CLI/IPC, and self-contained modules.

pub mod actions;
pub mod autoprofile;
pub mod calendar;
pub mod control;
pub mod crashenv;
pub mod daemon;
pub mod deferred;
pub mod hooks;
pub mod http;
pub mod icons;
pub mod nightlight_schedule;
pub mod osd;
pub mod paths;
pub mod perf;
pub mod powersounds;
pub mod qsruntime;
pub mod session;
pub mod sounds;
pub mod statestream;
pub mod sun;
pub mod timeutil;
pub mod updates;
pub mod voicewatch;
pub mod wmclient;

pub use daemon::{run_cli, Daemon};

#[cfg(test)]
pub mod testutil;
