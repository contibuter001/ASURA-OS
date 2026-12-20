//! Flag parsing that honours flags after positionals.

use std::collections::HashMap;

#[derive(Clone, Debug)]
enum FlagKind {
    Bool,
    String,
    Int,
    Float,
}

#[derive(Clone, Debug)]
struct FlagDef {
    kind: FlagKind,
    string: String,
    boolean: bool,
    int: i64,
    float: f64,
}

/// A small flag set that reports usage errors the way this tool does.
#[derive(Clone, Debug, Default)]
pub struct FlagSet {
    flags: HashMap<String, FlagDef>,
}

impl FlagSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn string(&mut self, name: &str, default: &str) {
        self.flags.insert(
            name.to_string(),
            FlagDef {
                kind: FlagKind::String,
                string: default.to_string(),
                boolean: false,
                int: 0,
                float: 0.0,
            },
        );
    }

    pub fn bool(&mut self, name: &str, default: bool) {
        self.flags.insert(
            name.to_string(),
            FlagDef {
                kind: FlagKind::Bool,
                string: String::new(),
                boolean: default,
                int: 0,
                float: 0.0,
            },
        );
    }

    pub fn int(&mut self, name: &str, default: i64) {
        self.flags.insert(
            name.to_string(),
            FlagDef {
                kind: FlagKind::Int,
                string: String::new(),
                boolean: false,
                int: default,
                float: 0.0,
            },
        );
    }

    pub fn float(&mut self, name: &str, default: f64) {
        self.flags.insert(
            name.to_string(),
            FlagDef {
                kind: FlagKind::Float,
                string: String::new(),
                boolean: false,
                int: 0,
                float: default,
            },
        );
    }

    pub fn get_string(&self, name: &str) -> String {
        self.flags
            .get(name)
            .map(|f| f.string.clone())
            .unwrap_or_default()
    }

    pub fn get_bool(&self, name: &str) -> bool {
        self.flags.get(name).map(|f| f.boolean).unwrap_or(false)
    }

    pub fn get_int(&self, name: &str) -> i64 {
        self.flags.get(name).map(|f| f.int).unwrap_or(0)
    }

    pub fn get_float(&self, name: &str) -> f64 {
        self.flags.get(name).map(|f| f.float).unwrap_or(0.0)
    }

    fn parse_once(&mut self, args: &[String]) -> Result<Vec<String>, String> {
        let mut i = 0;
        let mut rest = Vec::new();
        while i < args.len() {
            let arg = &args[i];
            if arg == "--" {
                rest.extend(args[i + 1..].iter().cloned());
                break;
            }
            if !arg.starts_with('-') || arg == "-" {
                rest.push(arg.clone());
                rest.extend(args[i + 1..].iter().cloned());
                break;
            }
            let (name, inline) = split_flag(arg);
            let Some(def) = self.flags.get_mut(&name) else {
                return Err(format!("unknown flag {arg}"));
            };
            match def.kind {
                FlagKind::Bool => {
                    if let Some(v) = inline {
                        def.boolean = matches!(
                            v.to_ascii_lowercase().as_str(),
                            "true" | "1" | "t"
                        );
                    } else {
                        def.boolean = true;
                    }
                }
                FlagKind::String => {
                    let value = if let Some(v) = inline {
                        v
                    } else {
                        i += 1;
                        if i >= args.len() {
                            return Err(format!("flag needs an argument: -{name}"));
                        }
                        args[i].clone()
                    };
                    def.string = value;
                }
                FlagKind::Int => {
                    let value = if let Some(v) = inline {
                        v
                    } else {
                        i += 1;
                        if i >= args.len() {
                            return Err(format!("flag needs an argument: -{name}"));
                        }
                        args[i].clone()
                    };
                    def.int = value
                        .parse()
                        .map_err(|_| format!("invalid value {value:?} for flag -{name}"))?;
                }
                FlagKind::Float => {
                    let value = if let Some(v) = inline {
                        v
                    } else {
                        i += 1;
                        if i >= args.len() {
                            return Err(format!("flag needs an argument: -{name}"));
                        }
                        args[i].clone()
                    };
                    def.float = value
                        .parse()
                        .map_err(|_| format!("invalid value {value:?} for flag -{name}"))?;
                }
            }
            i += 1;
        }
        Ok(rest)
    }
}

fn split_flag(arg: &str) -> (String, Option<String>) {
    let trimmed = arg.trim_start_matches('-');
    if let Some((name, value)) = trimmed.split_once('=') {
        (name.to_string(), Some(value.to_string()))
    } else {
        (trimmed.to_string(), None)
    }
}

/// Parses arguments and returns the positional ones.
///
/// Flags after a positional are honoured too, matching the Go CLI.
pub fn parse_flags(set: &mut FlagSet, args: &[String]) -> Result<Vec<String>, String> {
    let mut positional = Vec::new();
    let mut rest = args.to_vec();
    loop {
        rest = set.parse_once(&rest)?;
        if rest.is_empty() {
            return Ok(positional);
        }
        positional.push(rest[0].clone());
        rest = rest[1..].to_vec();
    }
}

pub fn new_flags() -> FlagSet {
    FlagSet::new()
}
