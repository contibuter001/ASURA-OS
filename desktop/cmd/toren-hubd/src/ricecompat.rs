/// rice_compat compares the major/minor version a rice was created with against
/// the running Toren version. Patch and prerelease suffixes do not change the
/// rice schema compatibility boundary.
pub fn rice_compat(created_with: &str, running: &str) -> &'static str {
    let (created_major, created_minor, created_ok) = major_minor(created_with);
    let (running_major, running_minor, running_ok) = major_minor(running);
    if !created_ok || !running_ok {
        return "unknown";
    }
    if created_major == running_major && created_minor == running_minor {
        "ok"
    } else if created_major < running_major
        || (created_major == running_major && created_minor < running_minor)
    {
        "older"
    } else {
        "newer"
    }
}

fn major_minor(version: &str) -> (i32, i32, bool) {
    let mut base = version.strip_prefix('v').unwrap_or(version);
    if let Some(i) = base.find('-') {
        base = &base[..i];
    }
    let parts: Vec<&str> = base.split('.').collect();
    if parts.len() < 2 {
        return (0, 0, false);
    }
    match (parts[0].parse::<i32>(), parts[1].parse::<i32>()) {
        (Ok(major), Ok(minor)) => (major, minor, true),
        _ => (0, 0, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rice_compat_major_minor() {
        assert_eq!(rice_compat("0.6.8", "0.6.9"), "ok");
        assert_eq!(rice_compat("0.5.0", "0.6.0"), "older");
        assert_eq!(rice_compat("0.7.0", "0.6.0"), "newer");
        assert_eq!(rice_compat("v1.2.3-rc1", "1.2.0"), "ok");
        assert_eq!(rice_compat("", "0.6.0"), "unknown");
    }
}
