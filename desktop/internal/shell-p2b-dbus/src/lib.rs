//! D-Bus integrations for toren-shell Phase 2B.
//!
//! Every module keeps its D-Bus, filesystem, process, and clock seams behind
//! traits or injectable callbacks so the unit tests never need a live bus or
//! host state. The coordinator wires the blocking `dbus` adapters into the
//! daemon and publishes topic frames through [`PublishFn`].

#![deny(warnings)]

use std::sync::Arc;

pub mod login1;
pub mod network;
pub mod polkit;
pub mod powerprofiles;
pub mod prompter;
pub mod sleepwake;
pub mod tray;

/// Publishes one state-topic frame. The daemon passes a closure that forwards
/// to `toren_shell::statestream::StateTopic::publish` (which performs the
/// byte-identical-frame suppression for state topics).
pub type PublishFn = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// Publish a frame if a sink was supplied.
pub fn publish_frame(sink: &Option<PublishFn>, frame: Vec<u8>) {
    if let Some(publish) = sink {
        publish(frame);
    }
}

/// A small, cloneable D-Bus value used by the offline seams. The runtime
/// adapters convert to and from `dbus::arg` variants at the boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum VariantValue {
    String(String),
    Bool(bool),
    Byte(u8),
    Int32(i32),
    UInt32(u32),
    UInt64(u64),
    Path(String),
    StringArray(Vec<String>),
    ByteArray(Vec<u8>),
    Other,
}

impl VariantValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            VariantValue::String(s) | VariantValue::Path(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            VariantValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_byte(&self) -> Option<u8> {
        match self {
            VariantValue::Byte(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        match self {
            VariantValue::UInt32(v) => Some(*v),
            VariantValue::UInt64(v) => u32::try_from(*v).ok(),
            VariantValue::Byte(v) => Some(u32::from(*v)),
            VariantValue::Int32(v) if *v >= 0 => Some(*v as u32),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            VariantValue::UInt64(v) => Some(*v),
            VariantValue::UInt32(v) => Some(u64::from(*v)),
            VariantValue::Byte(v) => Some(u64::from(*v)),
            VariantValue::Int32(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            VariantValue::Int32(v) => Some(*v),
            VariantValue::UInt32(v) => i32::try_from(*v).ok(),
            VariantValue::UInt64(v) => i32::try_from(*v).ok(),
            VariantValue::Byte(v) => Some(i32::from(*v)),
            _ => None,
        }
    }

    pub fn as_string_array(&self) -> Option<&[String]> {
        match self {
            VariantValue::StringArray(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_byte_array(&self) -> Option<&[u8]> {
        match self {
            VariantValue::ByteArray(v) => Some(v),
            _ => None,
        }
    }
}
