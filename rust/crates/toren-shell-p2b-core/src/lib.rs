#![deny(warnings)]

//! Standalone Rust port of the non-D-Bus Phase 2B `toren-shell` modules:
//! Matugen's palette pipeline, the music metadata resolver, the shell settings
//! store, and the Stage wallpaper/layer engine.

pub mod matugen;
pub mod music;
pub mod settings;
pub mod stage;
mod theme_palettes;
mod util;

pub use util::{set_command_runner, RunFn, RunOutFn};

#[cfg(test)]
pub mod testutil;
