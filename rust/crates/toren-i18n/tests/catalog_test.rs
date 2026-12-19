use regex::Regex;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct LangsTable {
    languages: Vec<LangEntry>,
}

#[derive(Deserialize)]
struct LangEntry {
    code: String,
    dir: String,
}

fn repo_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    fs::canonicalize(&root).unwrap_or_else(|e| {
        panic!(
            "failed to resolve repo root from {}: {e}",
            root.display()
        )
    })
}

fn placeholders(re: &Regex, s: &str) -> String {
    let mut found: Vec<String> = re.find_iter(s).map(|m| m.as_str().to_owned()).collect();
    found.sort();
    found.join(" ")
}

fn read_catalog(path: &Path) -> BTreeMap<String, String> {
    let raw = fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_str::<BTreeMap<String, String>>(&raw).unwrap_or_else(|e| {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<unknown>");
        panic!("{name} is not a JSON object of strings: {e}");
    })
}

fn unquote_go_like(body: &str) -> Result<String, String> {
    // Mirror Go's strconv.Unquote on a double-quoted string literal.
    let quoted = format!("\"{}\"", body);
    serde_json::from_str::<String>(&quoted).map_err(|e| e.to_string())
}

fn collect_qml_files_walk(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        let rel = match path.strip_prefix(base) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if ft.is_dir() {
            match rel_str.as_str() {
                "i18n" | "vendor" | "modules/ii" => {
                    continue; // fs.SkipDir
                }
                _ => {}
            }
            collect_qml_files_walk(base, &path, out);
        } else if ft.is_file() {
            if path.extension().and_then(|s| s.to_str()) == Some("qml") {
                out.push(path);
            }
        }
    }
}

#[test]
fn i18n_catalogs() {
    let root = repo_root();
    let dir = root.join("shell/i18n/data");

    let langs_raw = fs::read_to_string(dir.join("langs.json")).unwrap_or_else(|e| panic!("{e}"));
    let table: LangsTable = match serde_json::from_str::<LangsTable>(&langs_raw) {
        Err(e) => panic!("langs.json: {e}"),
        Ok(t) if t.languages.is_empty() => panic!("langs.json: empty languages"),
        Ok(t) => t,
    };

    // English is the key set, and each key is its own translation.
    let en = read_catalog(&dir.join("en.json"));
    for (k, v) in &en {
        if k != v {
            panic!("en.json maps {k:?} to {v:?}; English is the source string");
        }
    }

    let placeholder_re =
        Regex::new(r"%(?:%|\d|\[\d+\][a-zA-Z]|[-+#0-9.]*[a-zA-Z])").expect("placeholder regex");

    let mut shipped: BTreeMap<String, bool> = BTreeMap::new();
    shipped.insert("langs.json".to_string(), true);
    shipped.insert("en.json".to_string(), true);

    let mut errors: Vec<String> = Vec::new();

    for l in &table.languages {
        if l.dir != "ltr" && l.dir != "rtl" {
            errors.push(format!("{}: dir {:?} is neither ltr nor rtl", l.code, l.dir));
        }
        if l.code == "en" {
            continue;
        }
        shipped.insert(format!("{}.json", l.code), true);
        let cat = read_catalog(&dir.join(format!("{}.json", l.code)));
        if cat.len() != en.len() {
            errors.push(format!(
                "{}: {} strings, en.json has {}",
                l.code,
                cat.len(),
                en.len()
            ));
        }
        for (k, v) in &cat {
            if !en.contains_key(k) {
                errors.push(format!("{}: {k:?} is not in en.json", l.code));
            } else if placeholders(&placeholder_re, k) != placeholders(&placeholder_re, v) {
                errors.push(format!(
                    "{}: {k:?} => {v:?} changes the placeholders",
                    l.code
                ));
            }
        }
    }

    let dir_entries = fs::read_dir(&dir).unwrap_or_else(|e| panic!("{e}"));
    for entry in dir_entries {
        let entry = entry.unwrap_or_else(|e| panic!("{e}"));
        let name = entry.file_name().to_string_lossy().to_string();
        if !shipped.contains_key(&name) {
            errors.push(format!("{name} ships but langs.json has no such language"));
        }
    }

    // A string the shell wraps and the catalog lacks is shown in English, which
    // is correct and silent. A little of that is normal while the tree moves; a
    // catalog that covers none of it is the wrong one.
    let i18n_call_re =
        Regex::new(r#"I18n\.tr\(\s*(?:"((?:\\.|[^"\\])*)"|'((?:\\.|[^'\\])*)')"#)
            .expect("i18n call regex");
    let has_alpha_re = Regex::new(r"[A-Za-z]").expect("alpha regex");

    let mut total: usize = 0;
    let mut covered: usize = 0;
    let mut missing: Vec<String> = Vec::new();

    let shell_dir = root.join("shell");
    let mut qml_files: Vec<PathBuf> = Vec::new();
    collect_qml_files_walk(&shell_dir, &shell_dir, &mut qml_files);
    qml_files.sort();

    for path in &qml_files {
        let src = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        for caps in i18n_call_re.captures_iter(&src) {
            let body = if let Some(m) = caps.get(1) {
                m.as_str().to_owned()
            } else if let Some(m) = caps.get(2) {
                // single-quoted: replace \' -> ' and " -> \"
                m.as_str().replace("\\'", "'").replace('"', "\\\"")
            } else {
                continue;
            };

            let key = match unquote_go_like(&body) {
                Ok(s) => s.trim().to_string(),
                Err(_) => {
                    // Mirror Go: it trims then checks err; on err it continues.
                    continue;
                }
            };
            if key.len() < 2 || !has_alpha_re.is_match(&key) {
                continue;
            }
            total += 1;
            if en.contains_key(&key) {
                covered += 1;
            } else if missing.len() < 8 {
                missing.push(key);
            }
        }
    }

    let missing_example = missing.first().map(|s| s.as_str()).unwrap_or("");
    eprintln!(
        "{covered} of {total} I18n.tr strings in shell/ are in the catalog; the rest show in English, e.g. {missing_example:?}"
    );

    if total == 0 || covered * 100 < total * 95 {
        errors.push(format!(
            "only {covered} of {total} I18n.tr strings in shell/ are in shell/i18n/data/en.json"
        ));
    }

    if !errors.is_empty() {
        for e in &errors {
            eprintln!("{e}");
        }
        panic!("{} error(s) in i18n catalog checks", errors.len());
    }
}
