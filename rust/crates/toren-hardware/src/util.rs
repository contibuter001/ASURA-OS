
/// Match the small glob language used by kernel modalias and quirk patterns.
/// Invalid bracket expressions are rejected instead of being treated as literals.
pub(crate) fn glob_match(pattern: &str, value: &str) -> Option<bool> {
    fn run(p: &[char], v: &[char]) -> Option<bool> {
        if p.is_empty() { return Some(v.is_empty()); }
        match p[0] {
            '*' => {
                if run(&p[1..], v)? { return Some(true); }
                for i in 0..v.len() { if run(&p[1..], &v[i + 1..])? { return Some(true); } }
                Some(false)
            }
            '?' => if v.is_empty() { Some(false) } else { run(&p[1..], &v[1..]) },
            '[' => {
                let close = p.iter().position(|c| *c == ']')?;
                if v.is_empty() { return Some(false); }
                let mut i = 1;
                let negated = i < close && (p[i] == '!' || p[i] == '^');
                if negated { i += 1; }
                let mut hit = false;
                while i < close {
                    if i + 2 < close && p[i + 1] == '-' {
                        hit |= v[0] >= p[i] && v[0] <= p[i + 2];
                        i += 3;
                    } else { hit |= v[0] == p[i]; i += 1; }
                }
                if hit == negated { Some(false) } else { run(&p[close + 1..], &v[1..]) }
            }
            c => if v.first() == Some(&c) { run(&p[1..], &v[1..]) } else { Some(false) },
        }
    }
    run(&pattern.chars().collect::<Vec<_>>(), &value.chars().collect::<Vec<_>>())
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes { out.push(HEX[(b >> 4) as usize] as char); out.push(HEX[(b & 15) as usize] as char); }
    out
}

pub(crate) fn hex_decode(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 { return None; }
    let mut out = Vec::with_capacity(value.len() / 2);
    for pair in value.as_bytes().chunks_exact(2) {
        let nibble = |c: u8| match c { b'0'..=b'9' => Some(c-b'0'), b'a'..=b'f' => Some(c-b'a'+10), b'A'..=b'F' => Some(c-b'A'+10), _ => None };
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}
