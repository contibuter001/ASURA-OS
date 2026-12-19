/// Strip Quickshell crash-recovery handles so every qs child honours `-p`.
pub fn scrub_quickshell_crash_env() {
    for name in [
        "__QUICKSHELL_CRASH_INFO_FD",
        "__QUICKSHELL_CRASH_DUMP_PID",
        "__QUICKSHELL_CRASH_DUMP_FD",
        "__QUICKSHELL_CRASH_LOG_FD",
        "__QUICKSHELL_CRASH_SIGNAL",
    ] {
        std::env::remove_var(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::test_lock;
    use std::process::Command;

    #[test]
    fn crash_env_scrub_reaches_children() {
        let _g = test_lock();
        let crash_vars = [
            "__QUICKSHELL_CRASH_INFO_FD",
            "__QUICKSHELL_CRASH_DUMP_PID",
            "__QUICKSHELL_CRASH_DUMP_FD",
            "__QUICKSHELL_CRASH_LOG_FD",
            "__QUICKSHELL_CRASH_SIGNAL",
        ];
        for name in crash_vars {
            std::env::set_var(name, "42");
        }
        std::env::set_var("ASURA_CRASHENV_KEEP", "keep-me");
        scrub_quickshell_crash_env();
        let out = Command::new("env").output().expect("env");
        let child = String::from_utf8_lossy(&out.stdout);
        let mut map = std::collections::HashMap::new();
        for line in child.lines() {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.to_string(), v.to_string());
            }
        }
        for name in crash_vars {
            assert!(
                !map.contains_key(name),
                "child inherited {name}={:?}",
                map.get(name)
            );
        }
        assert_eq!(map.get("ASURA_CRASHENV_KEEP").map(String::as_str), Some("keep-me"));
        std::env::remove_var("ASURA_CRASHENV_KEEP");
    }
}
