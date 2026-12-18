/// Formats a string like Go's strconv.Quote, used for CLI errors and Lua strings.
pub(crate) fn go_quote(value: &str) -> String {
    go_quote_bytes(value.as_bytes())
}

pub(crate) fn go_quote_bytes(value: &[u8]) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    let mut rest = value;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                for character in valid.chars() {
                    push_quoted_character(&mut quoted, character);
                }
                break;
            }
            Err(error) => {
                let valid_length = error.valid_up_to();
                let valid = std::str::from_utf8(&rest[..valid_length]).expect("valid prefix");
                for character in valid.chars() {
                    push_quoted_character(&mut quoted, character);
                }
                let invalid_length = error.error_len().unwrap_or(rest.len() - valid_length);
                for byte in &rest[valid_length..valid_length + invalid_length] {
                    quoted.push_str(&format!("\\x{byte:02x}"));
                }
                rest = &rest[valid_length + invalid_length..];
            }
        }
    }
    quoted.push('"');
    quoted
}

fn push_quoted_character(quoted: &mut String, character: char) {
    match character {
        '\u{0007}' => quoted.push_str("\\a"),
        '\u{0008}' => quoted.push_str("\\b"),
        '\t' => quoted.push_str("\\t"),
        '\n' => quoted.push_str("\\n"),
        '\u{000b}' => quoted.push_str("\\v"),
        '\u{000c}' => quoted.push_str("\\f"),
        '\r' => quoted.push_str("\\r"),
        '\\' => quoted.push_str("\\\\"),
        '"' => quoted.push_str("\\\""),
        ' ' => quoted.push(' '),
        ch if ch.is_control() || ch.is_whitespace() || matches!(ch, '\u{2028}' | '\u{2029}') => {
            let codepoint = ch as u32;
            if codepoint <= 0xff {
                quoted.push_str(&format!("\\x{codepoint:02x}"));
            } else if codepoint <= 0xffff {
                quoted.push_str(&format!("\\u{codepoint:04x}"));
            } else {
                quoted.push_str(&format!("\\U{codepoint:08x}"));
            }
        }
        ch => quoted.push(ch),
    }
}

#[cfg(test)]
mod tests {
    use super::{go_quote, go_quote_bytes};

    #[test]
    fn matches_go_string_quoting() {
        assert_eq!(go_quote("text\n\u{007f}"), "\"text\\n\\x7f\"");
        assert_eq!(go_quote("café"), "\"café\"");
        assert_eq!(go_quote_bytes(b"bad\xff"), "\"bad\\xff\"");
    }
}
