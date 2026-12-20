//! Lexical path helpers mirroring Go's `path/filepath` on Unix.

/// Lexically cleans a path the way `filepath.Clean` does.
pub(crate) fn clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();

    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if let Some(last) = parts.last() {
                    if *last != ".." {
                        parts.pop();
                    } else if !rooted {
                        parts.push("..");
                    }
                } else if !rooted {
                    parts.push("..");
                }
            }
            _ => parts.push(part),
        }
    }

    let joined = parts.join("/");
    if rooted {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// Joins path elements the way `filepath.Join` does: empty elements are
/// ignored (unless all are empty), and the result is cleaned.
pub(crate) fn join(parts: &[&str]) -> String {
    let elems: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    if elems.is_empty() {
        return String::new();
    }
    clean(&elems.join("/"))
}

/// Returns the directory portion of a path, like `filepath.Dir`.
pub(crate) fn dir(path: &str) -> String {
    match path.rfind('/') {
        None => ".".to_string(),
        Some(0) => "/".to_string(),
        Some(index) => clean(&path[..index]),
    }
}

/// Returns the base name of a path, like `filepath.Base`.
pub(crate) fn base(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    match trimmed.rfind('/') {
        None => trimmed.to_string(),
        Some(index) => trimmed[index + 1..].to_string(),
    }
}

/// Returns the extension of a path, like `filepath.Ext`.
pub(crate) fn ext(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        i -= 1;
        if bytes[i] == b'/' {
            return String::new();
        }
        if bytes[i] == b'.' {
            return path[i..].to_string();
        }
    }
    String::new()
}

/// Returns a relative path from base to target, like `filepath.Rel`.
pub(crate) fn rel(base: &str, target: &str) -> String {
    let base_clean = clean(base);
    let target_clean = clean(target);
    if base_clean == target_clean {
        return ".".to_string();
    }

    let base_parts: Vec<&str> = base_clean
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let target_parts: Vec<&str> = target_clean
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();

    let mut common = 0;
    while common < base_parts.len()
        && common < target_parts.len()
        && base_parts[common] == target_parts[common]
    {
        common += 1;
    }

    let mut out: Vec<&str> = Vec::new();
    for _ in common..base_parts.len() {
        out.push("..");
    }
    out.extend_from_slice(&target_parts[common..]);
    if out.is_empty() {
        ".".to_string()
    } else {
        out.join("/")
    }
}
