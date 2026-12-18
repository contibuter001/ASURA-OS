//! Standalone Rust port of Toren's hardware detection and profile support module.
//!
//! The crate is split along the Go module's package boundaries. Probe readers
//! always take an explicit filesystem root, and parsers treat firmware data as
//! untrusted input.

pub mod lint;
pub mod r#match;
pub mod probe;
pub mod quirks;
pub mod redact;
pub mod report;

mod util;
