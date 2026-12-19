//! Checks the shell's source without running it.
//!
//! The shell is Quickshell. Quickshell is built from source and is not in the
//! Ubuntu archive, so unlike every other component in the project it cannot be
//! installed and executed to find out whether it works. There is no qmllint
//! either, for the same reason — it arrives with the Qt toolchain this base layer
//! does not carry.
//!
//! That leaves one honest option, and it is not "trust it". Everything checkable
//! without a QML engine is checked here, and everything that needs an engine is
//! reported as needing one rather than quietly passed.

mod binds;
mod inherited;
mod path;
mod shell;

#[cfg(test)]
mod binds_parity_tests;
#[cfg(test)]
mod binds_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod testutil;

pub use binds::{
    load_catalogue, parse_chord, Alternate, Bind, Catalogue, Category, Chord, Expanded, FAMILY,
    KIND_APP, KIND_SHELL, KIND_WM, SEPARATOR,
};
pub use shell::{
    check, parse_schema_file, Env, Finding, Schema, TOREN_SCHEMA_PREFIX,
};
