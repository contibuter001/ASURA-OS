//! Compositor-neutral window-manager API and the built-in Hyprland provider.
mod action;
mod client;
mod detect;
mod hyprland;
mod model;
mod watch;

pub use action::*;
pub use client::{CancelToken, Client, Context, WmError, WmErrorKind, ErrNoProvider, ErrUnsupported, ERR_NO_PROVIDER, ERR_UNSUPPORTED};
pub use detect::{detect, Detection, ProviderHyprland};
pub use model::*;

#[cfg(test)]
static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
