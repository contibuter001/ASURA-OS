use std::fmt::Write as _;

use crate::quote::go_quote;

fn quote_lua(value: &str) -> String {
    go_quote(value)
}

fn format_lua_key(key: &str) -> String {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return "[\"\"]".to_owned();
    };
    if !(first.is_alphabetic() || first == '_')
        || chars.any(|ch| !(ch.is_alphanumeric() || ch == '_'))
    {
        format!("[{}]", quote_lua(key))
    } else {
        key.to_owned()
    }
}

fn format_lua_value(value: &str) -> String {
    let trimmed = value.trim();
    match trimmed {
        "true" | "on" | "yes" => return "true".to_owned(),
        "false" | "off" | "no" => return "false".to_owned(),
        _ => {}
    }
    if let Ok(number) = trimmed.parse::<i64>() {
        return number.to_string();
    }
    if trimmed.contains('.') {
        if let Ok(number) = trimmed.parse::<f64>() {
            return format!("{number}");
        }
    }
    quote_lua(value)
}

/// Converts a legacy `hyprctl keyword <key> <value>` into a Hyprland Lua expression.
pub(crate) fn keyword_to_lua(key: &str, value: &str) -> String {
    if key == "workspace" {
        if let Some((workspace, layout)) = value.split_once(",layout:") {
            return format!(
                "hl.workspace_rule({{ workspace = {}, layout = {} }})",
                quote_lua(workspace.trim()),
                quote_lua(layout.trim())
            );
        }
    }
    if key == "monitor" {
        let parts: Vec<_> = value.split(',').collect();
        if parts.len() >= 2 && parts[1].trim() == "disable" {
            return format!(
                "hl.monitor({{ output = {}, disabled = true }})",
                quote_lua(parts[0].trim())
            );
        }
        if parts.len() >= 4 {
            return format!(
                "hl.monitor({{ output = {}, mode = {}, position = {}, scale = {} }})",
                quote_lua(parts[0].trim()),
                quote_lua(parts[1].trim()),
                quote_lua(parts[2].trim()),
                quote_lua(parts[3].trim())
            );
        }
    }

    let sections: Vec<_> = key.split(':').collect();
    let mut expression = String::from("hl.config({ ");
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            expression.push_str("{ ");
        }
        let _ = write!(expression, "{} = ", format_lua_key(section));
    }
    expression.push_str(&format_lua_value(value));
    for _ in sections.iter().rev() {
        expression.push_str(" }");
    }
    expression.push(')');
    expression
}

#[cfg(test)]
mod tests {
    use super::keyword_to_lua;

    #[test]
    fn converts_userd_keywords() {
        for (key, value, expected) in [
            (
                "general:gaps_in",
                "4",
                "hl.config({ general = { gaps_in = 4 } })",
            ),
            (
                "general:gaps_out",
                "8",
                "hl.config({ general = { gaps_out = 8 } })",
            ),
            (
                "decoration:rounding",
                "8",
                "hl.config({ decoration = { rounding = 8 } })",
            ),
        ] {
            assert_eq!(keyword_to_lua(key, value), expected);
        }
    }

    #[test]
    fn converts_boolean_float_and_quoted_values() {
        assert_eq!(
            keyword_to_lua("general:enabled", " yes "),
            "hl.config({ general = { enabled = true } })"
        );
        assert_eq!(
            keyword_to_lua("decoration:opacity", "0.75"),
            "hl.config({ decoration = { opacity = 0.75 } })"
        );
        assert_eq!(
            keyword_to_lua("general:layout", "dwindle"),
            "hl.config({ general = { layout = \"dwindle\" } })"
        );
    }
}
