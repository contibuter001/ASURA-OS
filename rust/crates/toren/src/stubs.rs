//! Phase 2 command names. Phase 2B implemented every remaining registered
//! command, so this list is empty and `is_phase2` never matches.

pub const DEFERRED: &str = "not implemented yet (deferred to Phase 2)";

/// Commands deferred to Phase 2. Empty after Phase 2B.
pub const PHASE2_COMMANDS: &[(&str, &str)] = &[];

pub fn is_phase2(name: &str) -> bool {
    PHASE2_COMMANDS.iter().any(|(n, _)| *n == name)
}

pub fn run_stub(name: &str, _args: &[String]) -> i32 {
    eprintln!("toren {name}: {DEFERRED}");
    crate::helpers::EXIT_FAIL
}
