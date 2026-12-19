//! Portal backend configuration and registration checks for a Toren session.

pub(crate) mod interfaces;
pub(crate) mod portal;
pub(crate) mod registrations;

pub use interfaces::{check_interfaces, InterfaceFinding};
pub use portal::{
    config_file, parse, resolve, Config, Env, Resolution, EXPECTED_DESKTOP, SOURCE_NONE,
    SOURCE_SYSTEM, SOURCE_USER_CONFIG,
};
pub use registrations::{
    check_registrations, check_units, exec_start_target, registrations, Registration,
    RegistrationEnv, RegistrationFinding,
};

#[cfg(test)]
mod tests;
