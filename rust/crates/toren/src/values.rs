//! Typed settings JSON for the shell.

use serde_json::{json, Map, Value};
use toren_gschema::{Key, Schema};
use toren_settings::{available, Catalogue, Ref};

pub fn camel_case(name: &str) -> String {
    let parts: Vec<&str> = name.split('-').collect();
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        let first = chars.next().unwrap();
        if i == 0 {
            out.extend(first.to_lowercase());
            out.push_str(chars.as_str());
        } else {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

pub fn parse_string_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Vec::new();
    }
    let body = &trimmed[1..trimmed.len() - 1];
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    let flush = |current: &mut String, items: &mut Vec<String>| {
        if !current.is_empty() {
            items.push(current.clone());
            current.clear();
        }
    };
    for r in body.chars() {
        if escaped {
            current.push(r);
            escaped = false;
        } else if r == '\\' {
            escaped = true;
        } else if r == '\'' {
            in_quotes = !in_quotes;
        } else if r == ',' && !in_quotes {
            flush(&mut current, &mut items);
        } else if (r == ' ' || r == '\t') && !in_quotes {
        } else {
            current.push(r);
        }
    }
    flush(&mut current, &mut items);
    items
}

pub fn schema_value(catalogue: &Catalogue, schema: &Schema, key: &Key) -> Value {
    let mut raw = key.default.clone();
    if available() {
        if let Ok(value) = catalogue.get(&Ref::new(&schema.id, &key.name)) {
            raw = value;
        }
    }
    if !key.r#enum.is_empty() {
        let nick = raw.trim_matches('\'');
        if let Some(values) = schema.enums.get(&key.r#enum) {
            for value in values {
                if value.nick == nick {
                    return json!(value.value);
                }
            }
        }
        return json!(0);
    }
    match key.r#type.as_str() {
        "b" => json!(raw == "true"),
        "i" => json!(raw.trim().parse::<i64>().unwrap_or(0)),
        "as" => json!(parse_string_list(&raw)),
        _ => json!(raw.trim_matches('\'')),
    }
}

pub fn config_values(catalogue: &Catalogue) -> i32 {
    let mut values = Map::new();
    for schema in catalogue.schemas() {
        let mut keys = Map::new();
        for key in &schema.keys {
            keys.insert(camel_case(&key.name), schema_value(catalogue, schema, key));
        }
        values.insert(schema.id.clone(), Value::Object(keys));
    }
    match serde_json::to_string_pretty(&Value::Object(values)) {
        Ok(encoded) => {
            println!("{encoded}");
            crate::helpers::EXIT_OK
        }
        Err(err) => {
            eprintln!("toren config values: {err}");
            crate::helpers::EXIT_FAIL
        }
    }
}
