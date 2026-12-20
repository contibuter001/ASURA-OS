use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Phrase present in shipped templates that Toren may safely replace.
pub const MARKER: &str = "Rendered by toren theme";

/// The result for one `[templates.NAME]` block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rendered {
    pub block: String,
    pub dest: String,
    pub status: String,
}

#[derive(Deserialize, Default)]
struct Config {
    #[serde(default)]
    templates: BTreeMap<String, TemplateBlock>,
}

#[derive(Deserialize, Default)]
struct TemplateBlock {
    #[serde(default)]
    input_path: String,
    #[serde(default)]
    output_path: String,
}

/// Renders each template in a matugen-style TOML configuration.
///
/// The tuple contains the per-template results and an optional run-level error.
/// Individual failures do not stop the remaining templates from being tried.
pub fn render(config_path: impl AsRef<Path>, carrier: &Value) -> (Vec<Rendered>, Option<String>) {
    let home = match std::env::var_os("HOME") {
        Some(home) => PathBuf::from(home),
        None => return (Vec::new(), Some("HOME is not set".to_owned())),
    };
    let config_text = match fs::read_to_string(config_path) {
        Ok(text) => text,
        Err(error) => return (Vec::new(), Some(error.to_string())),
    };
    let config: Config = match toml::from_str(&config_text) {
        Ok(config) => config,
        Err(error) => return (Vec::new(), Some(error.to_string())),
    };

    let mut rendered = Vec::with_capacity(config.templates.len());
    let mut failed = 0;
    let total = config.templates.len();
    for (name, block) in config.templates {
        let dest = expand_home(&block.output_path, &home);
        let status = match render_one(
            &home,
            &expand_home(&block.input_path, &home),
            &dest,
            carrier,
        ) {
            Ok(status) => status,
            Err(error) => {
                failed += 1;
                format!("error: {error}")
            }
        };
        rendered.push(Rendered {
            block: name,
            dest: dest.to_string_lossy().into_owned(),
            status,
        });
    }
    let error = (failed > 0).then(|| format!("{failed} of {total} templates failed"));
    (rendered, error)
}

fn render_one(home: &Path, input: &Path, dest: &Path, carrier: &Value) -> Result<String, String> {
    if !within(dest, home) {
        return Err(format!("{} is outside the home directory", dest.display()));
    }
    let template = match fs::read(input) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let config = home.join(".config").join("toren");
            if within(input, &config) {
                let relative = normalize_path(input)
                    .strip_prefix(&normalize_path(&config))
                    .map_err(|_| "template path is outside Toren config".to_owned())?
                    .to_path_buf();
                fs::read(Path::new("/usr/share/toren").join(relative))
                    .map_err(|error| error.to_string())?
            } else {
                return Err(error.to_string());
            }
        }
        Err(error) => return Err(error.to_string()),
    };
    let text = expand(
        &String::from_utf8(template).map_err(|error| error.to_string())?,
        carrier,
    )?;

    let reason = leave_alone(home, dest);
    if !reason.is_empty() {
        return Ok(format!("left alone: {reason}"));
    }
    if fs::read_to_string(dest).is_ok_and(|old| old == text) {
        return Ok("unchanged".to_owned());
    }
    let parent = dest
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let tmp = append_suffix(dest, ".tmp");
    if let Err(error) = fs::write(&tmp, text.as_bytes()) {
        return Err(error.to_string());
    }
    if let Err(error) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(error.to_string());
    }
    Ok("wrote".to_owned())
}

fn leave_alone(home: &Path, dest: &Path) -> String {
    let config = home.join(".config").join("toren");
    if within(dest, &config) {
        let Ok(relative) = normalize_path(dest).strip_prefix(&normalize_path(&config)).map(Path::to_path_buf) else {
            return String::new();
        };
        if fs::symlink_metadata(config.join("user_edits").join(relative)).is_ok() {
            return "a user edit wins".to_owned();
        }
        return String::new();
    }
    if within(dest, &home.join(".cache").join("toren")) {
        return String::new();
    }
    let metadata = match fs::symlink_metadata(dest) {
        Ok(metadata) => metadata,
        Err(_) => return String::new(),
    };
    if metadata.file_type().is_symlink() {
        return "it is a symlink".to_owned();
    }
    let mut file = match fs::File::open(dest) {
        Ok(file) => file,
        Err(error) => return error.to_string(),
    };
    let mut head = [0_u8; 512];
    let count = match io::Read::read(&mut file, &mut head) {
        Ok(count) => count,
        Err(_) => 0,
    };
    if !head[..count].windows(MARKER.len()).any(|window| window == MARKER.as_bytes()) {
        return "it was not generated by toren theme".to_owned();
    }
    String::new()
}

fn expand(template: &str, carrier: &Value) -> Result<String, String> {
    let mut output = String::with_capacity(template.len());
    let mut remainder = template;
    let mut failure = None;
    while let Some(start) = remainder.find("{{") {
        output.push_str(&remainder[..start]);
        let after_open = &remainder[start + 2..];
        let Some(end) = after_open.find("}}") else {
            output.push_str(&remainder[start..]);
            remainder = "";
            break;
        };
        let expression = after_open[..end].trim();
        match expand_expression(expression, carrier) {
            Ok(value) => output.push_str(&value),
            Err(error) => {
                output.push_str("");
                if failure.is_none() {
                    failure = Some(error);
                }
            }
        }
        remainder = &after_open[end + 2..];
    }
    output.push_str(remainder);
    failure.map_or(Ok(output), Err)
}

fn expand_expression(expression: &str, carrier: &Value) -> Result<String, String> {
    let mut filters = expression.split('|');
    let path = filters.next().unwrap_or_default().trim();
    let mut value = lookup(carrier, path)?.to_owned();
    for filter in filters.map(str::trim) {
        let Some((from, to)) = parse_replace_filter(filter) else {
            return Err(format!("unknown filter {filter:?}"));
        };
        value = value.replace(from, to);
    }
    Ok(value)
}

fn parse_replace_filter(filter: &str) -> Option<(&str, &str)> {
    let rest = filter.strip_prefix("replace:")?.trim_start();
    let (from, rest) = take_quoted(rest)?;
    let rest = rest.trim_start().strip_prefix(',')?.trim_start();
    let (to, rest) = take_quoted(rest)?;
    if rest.trim().is_empty() {
        Some((from, to))
    } else {
        None
    }
}

fn take_quoted(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('"')?;
    let end = text.find('"')?;
    Some((&text[..end], &text[end + 1..]))
}

fn lookup<'a>(carrier: &'a Value, path: &str) -> Result<&'a str, String> {
    let mut node = carrier;
    for key in path.split('.') {
        let Some(branch) = node.as_object() else {
            return Err(format!("{path}: no such colour"));
        };
        let Some(next) = branch.get(key) else {
            return Err(format!("{path}: no such colour"));
        };
        node = next;
    }
    node.as_str()
        .ok_or_else(|| format!("{path}: not a value"))
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    path.strip_prefix("~/")
        .map(|rest| home.join(rest))
        .unwrap_or_else(|| PathBuf::from(path))
}

fn within(path: &Path, dir: &Path) -> bool {
    normalize_path(path).starts_with(normalize_path(dir))
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() && !path.is_absolute() {
                    normalized.push("..");
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "toren-theme-render-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("create temp directory: {error}"),
                }
            }
        }
        fn path(&self) -> &Path {
            &self.0
        }
        fn put(&self, relative: &str, body: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, body).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn render_leaves_other_peoples_files_alone() {
        use std::os::unix::fs::symlink;

        let home = TempDir::new();
        let previous_home = std::env::var_os("HOME");
        std::env::set_var("HOME", home.path());

        home.put(
            "tpl/ok",
            &format!(
                "/* {MARKER} */ {{{{ colors.primary.default.hex }}}} {{{{colors.primary.default.hex | replace: \"#\", \"\"}}}}"
            ),
        );
        home.put("tpl/bad", "{{colors.nope.default.hex}}");
        let blocks = [
            ("fresh", ".config/app/fresh.css"),
            ("theirs", ".config/app/theirs.css"),
            ("link", ".config/app/link.css"),
            ("edited", ".config/toren/apps/edited"),
            ("ours", ".config/app/ours.css"),
            ("outside", "../escape.css"),
        ];
        let mut config = String::new();
        for (name, output) in blocks {
            config.push_str(&format!(
                "[templates.{name}]\ninput_path = \"~/tpl/ok\"\noutput_path = \"~/{output}\"\n"
            ));
        }
        config.push_str(
            "[templates.broken]\ninput_path = \"~/tpl/bad\"\noutput_path = \"~/.config/app/broken.css\"\n",
        );
        let config_path = home.put("c.toml", &config);
        home.put(".config/app/theirs.css", "mine");
        home.put(".config/app/ours.css", &format!("/* {MARKER} */ stale"));
        home.put(".config/toren/user_edits/apps/edited", "mine");
        let target = home.put("elsewhere.css", "target");
        symlink(target, home.path().join(".config/app/link.css")).unwrap();
        let carrier = json!({"colors":{"primary":{"default":{"hex":"#aabbcc"}}}});

        let (done, error) = render(config_path, &carrier);
        assert!(error.is_some(), "unknown template colour did not fail the run");
        let expected = BTreeMap::from([
            ("fresh", "wrote"),
            ("ours", "wrote"),
            ("theirs", "left alone: it was not generated by toren theme"),
            ("link", "left alone: it is a symlink"),
            ("edited", "left alone: a user edit wins"),
        ]);
        for item in done {
            if item.block == "broken" || item.block == "outside" {
                assert!(item.status.starts_with("error:"), "{}: {}", item.block, item.status);
            } else {
                assert_eq!(item.status, expected[item.block.as_str()], "{}", item.block);
            }
        }
        assert_eq!(
            fs::read_to_string(home.path().join(".config/app/fresh.css")).unwrap(),
            format!("/* {MARKER} */ #aabbcc aabbcc")
        );
        assert_eq!(fs::read_to_string(home.path().join(".config/app/theirs.css")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(home.path().join("elsewhere.css")).unwrap(), "target");
        assert!(!home.path().join(".config/toren/apps/edited").exists());

        if let Some(previous) = previous_home {
            std::env::set_var("HOME", previous);
        } else {
            std::env::remove_var("HOME");
        }
    }
}
