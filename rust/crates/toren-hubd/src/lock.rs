use crate::error::{err, Result};
use crate::util::{atomic_write, file_exists, print_json, state_home};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LockSkin {
    pub slug: String,
    pub name: String,
    pub theme: String,
    pub summary: String,
    pub blurb: String,
    pub tags: Vec<String>,
    pub preview: String,
    pub installed: bool,
    pub active: bool,
    #[serde(rename = "sizeKB")]
    pub size_kb: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct LockResponse {
    pub active: String,
    pub skins: Vec<LockSkin>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn curated(slug: &str) -> Option<LockSkin> {
    match slug {
        "clockwork/orbital" => Some(LockSkin {
            slug: slug.into(),
            name: "Orbital".into(),
            theme: "Clockwork".into(),
            tags: vec!["Clockwork".into()],
            summary: "An orbital clock that winds up to unlock".into(),
            blurb: "Concentric minute and second rings sweep past a bold hour readout; typing your key winds the mechanism before it springs open.".into(),
            ..Default::default()
        }),
        "clockwork/tape" => Some(LockSkin {
            slug: slug.into(),
            name: "Tape".into(),
            theme: "Clockwork".into(),
            tags: vec!["Clockwork".into()],
            summary: "Time on warm, scrolling film reels".into(),
            blurb: "Hours, minutes, and seconds roll past on sprocketed tape behind an amber readout beam, like a frame of film paused at now.".into(),
            ..Default::default()
        }),
        _ => None,
    }
}

fn xdg_home(env: &str, sub: &str) -> PathBuf {
    match std::env::var(env) {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(sub),
    }
}

pub fn qylock_themes_dir() -> PathBuf {
    xdg_home("XDG_DATA_HOME", ".local/share").join("qylock").join("themes")
}

pub fn qylock_theme_pref() -> PathBuf {
    xdg_home("XDG_CONFIG_HOME", ".config").join("qylock").join("theme")
}

pub fn run_lock(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("lock needs list|set"));
    }
    match args[0].as_str() {
        "list" => print_json(&list_lock_skins()),
        "set" => {
            if args.len() < 2 {
                return Err(err("lock set needs a slug"));
            }
            set_lock_skin(&args[1])
        }
        _ => Err(err("lock needs list|set")),
    }
}

fn list_lock_skins() -> LockResponse {
    list_lock_skins_in(
        &qylock_themes_dir(),
        &read_lock_pref(&qylock_theme_pref()),
        &lock_receipts_dir(),
    )
}

pub fn read_lock_pref(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn list_lock_skins_in(dir: &Path, active: &str, receipts_dir: &Path) -> LockResponse {
    let (mut slugs, scan_err) = scan_lock_slugs(dir);
    let mut seen = std::collections::HashSet::new();
    for slug in &slugs {
        seen.insert(slug.clone());
    }
    for slug in receipt_lock_slugs(dir, receipts_dir) {
        if seen.insert(slug.clone()) {
            slugs.push(slug);
        }
    }
    let mut skins = Vec::new();
    for slug in slugs {
        let mut s = lock_skin_for(dir, &slug);
        s.active = slug == active;
        skins.push(s);
    }
    skins.sort_by(|a, b| a.theme.cmp(&b.theme).then(a.name.cmp(&b.name)));
    LockResponse {
        active: active.to_string(),
        skins,
        error: scan_err.unwrap_or_default(),
    }
}

fn entry_is_dir(parent: &Path, name: &str, file_type_dir: bool, is_symlink: bool) -> bool {
    if file_type_dir {
        return true;
    }
    if !is_symlink {
        return false;
    }
    fs::metadata(parent.join(name)).map(|i| i.is_dir()).unwrap_or(false)
}

pub fn scan_lock_slugs(dir: &Path) -> (Vec<String>, Option<String>) {
    let tops = match fs::read_dir(dir) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(e) => return (Vec::new(), Some(e.to_string())),
    };
    let mut slugs = Vec::new();
    for t in tops.flatten() {
        let name = t.file_name().to_string_lossy().into_owned();
        let ft = t.file_type().ok();
        let is_dir = ft.as_ref().map(|f| f.is_dir()).unwrap_or(false);
        let is_symlink = ft.as_ref().map(|f| f.is_symlink()).unwrap_or(false);
        if !entry_is_dir(dir, &name, is_dir, is_symlink) {
            continue;
        }
        let top = dir.join(&name);
        if file_exists(top.join("Main.qml")) {
            slugs.push(name);
            continue;
        }
        if let Ok(subs) = fs::read_dir(&top) {
            for s in subs.flatten() {
                let sname = s.file_name().to_string_lossy().into_owned();
                let sft = s.file_type().ok();
                let sdir = sft.as_ref().map(|f| f.is_dir()).unwrap_or(false);
                let slink = sft.as_ref().map(|f| f.is_symlink()).unwrap_or(false);
                if entry_is_dir(&top, &sname, sdir, slink) && file_exists(top.join(&sname).join("Main.qml"))
                {
                    slugs.push(format!("{name}/{sname}"));
                }
            }
        }
    }
    (slugs, None)
}

fn lock_receipts_dir() -> PathBuf {
    state_home().join("toren").join("store").join("lockscreens")
}

#[derive(Deserialize)]
struct LockReceipt {
    #[serde(default)]
    destination: String,
    #[serde(default)]
    files: Vec<ReceiptFile>,
}

#[derive(Deserialize)]
struct ReceiptFile {
    #[serde(default)]
    destination: String,
}

fn receipt_lock_slugs(dir: &Path, receipts_dir: &Path) -> Vec<String> {
    if receipts_dir.as_os_str().is_empty() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(receipts_dir) else {
        return Vec::new();
    };
    let mut slugs = Vec::new();
    for e in entries.flatten() {
        if e.path().is_dir() || !e.file_name().to_string_lossy().ends_with(".json") {
            continue;
        }
        let slug = receipt_lock_slug(&e.path());
        if !slug.is_empty() && file_exists(dir.join(&slug).join("Main.qml")) {
            slugs.push(slug);
        }
    }
    slugs
}

pub fn receipt_lock_slug(receipt_path: &Path) -> String {
    let Ok(b) = fs::read(receipt_path) else {
        return String::new();
    };
    let Ok(r) = serde_json::from_slice::<LockReceipt>(&b) else {
        return String::new();
    };
    const PREFIX: &str = "qylock/themes/";
    let base = r.destination.replace('\\', "/");
    if !base.starts_with(PREFIX) {
        return String::new();
    }
    let base = base.trim_start_matches(PREFIX);
    if base.is_empty() {
        return String::new();
    }
    for f in r.files {
        let d = f.destination.replace('\\', "/");
        if d == "Main.qml" {
            return base.to_string();
        }
        if let Some(sub) = d.strip_suffix("/Main.qml") {
            return format!("{base}/{sub}");
        }
    }
    base.to_string()
}

fn lock_skin_for(dir: &Path, slug: &str) -> LockSkin {
    let mut s = lock_skin_meta(dir, slug);
    s.installed = true;
    for rel in [&["preview.gif"][..], &["assets", "preview.gif"][..]] {
        let mut p = dir.join(slug);
        for part in rel {
            p = p.join(part);
        }
        if file_exists(&p) {
            s.preview = format!("file://{}", p.display());
            break;
        }
    }
    s
}

fn lock_skin_meta(dir: &Path, slug: &str) -> LockSkin {
    if let Some(c) = curated(slug) {
        return LockSkin {
            slug: slug.into(),
            name: c.name,
            theme: c.theme,
            summary: c.summary,
            blurb: c.blurb,
            tags: c.tags,
            ..Default::default()
        };
    }
    let mut s = LockSkin {
        slug: slug.into(),
        name: lock_skin_name(slug),
        tags: lock_skin_tags(slug),
        ..Default::default()
    };
    if !s.tags.is_empty() {
        s.theme = s.tags[0].clone();
    }
    s.summary = lock_desktop_description(&dir.join(slug).join("metadata.desktop"));
    s
}

fn lock_skin_name(slug: &str) -> String {
    let leaf = slug.rsplit('/').next().unwrap_or(slug);
    leaf.replace(['-', '_'], " ")
        .split_whitespace()
        .map(title_word)
        .collect::<Vec<_>>()
        .join(" ")
}

fn lock_skin_tags(slug: &str) -> Vec<String> {
    if slug.starts_with("clockwork") {
        vec!["Clockwork".into()]
    } else if slug.starts_with("pixel-") {
        vec!["Pixel".into()]
    } else if slug.starts_with("R1999") {
        vec!["Reverse 1999".into()]
    } else {
        Vec::new()
    }
}

fn set_lock_skin(slug: &str) -> Result<()> {
    let dir = qylock_themes_dir();
    if !file_exists(dir.join(slug).join("Main.qml")) {
        return Err(err(format!("unknown lock skin: {slug}")));
    }
    set_lock_skin_in(&dir, &qylock_theme_pref(), slug)
}

pub fn set_lock_skin_in(dir: &Path, pref: &Path, slug: &str) -> Result<()> {
    if !file_exists(dir.join(slug).join("Main.qml")) {
        return Err(err(format!("unknown lock skin: {slug}")));
    }
    if let Some(parent) = pref.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_write(pref, format!("{slug}\n").as_bytes(), 0o644)
}

fn title_word(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

fn lock_desktop_description(path: &Path) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    for line in text.lines() {
        if let Some(v) = line.trim().strip_prefix("Description=") {
            return v.trim().to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn mk_skin(dir: &Path, slug: &str, with_preview: bool) {
        let d = dir.join(slug);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("Main.qml"), b"Rectangle{}").unwrap();
        if with_preview {
            fs::write(d.join("preview.gif"), b"GIF89a").unwrap();
        }
    }

    fn find_skin<'a>(skins: &'a [LockSkin], slug: &str) -> Option<&'a LockSkin> {
        skins.iter().find(|s| s.slug == slug)
    }

    fn write_receipt(receipts: &Path, id: &str, destination: &str, file_dests: &[&str]) {
        fs::create_dir_all(receipts).unwrap();
        let files: Vec<String> = file_dests
            .iter()
            .map(|d| format!(r#"{{"source":{d:?},"destination":{d:?}}}"#))
            .collect();
        let body = format!(
            r#"{{"category":"lockscreens","id":{id:?},"version":"1.0.0","destination":{destination:?},"files":[{}]}}"#,
            files.join(",")
        );
        fs::write(receipts.join(format!("{id}.json")), body).unwrap();
    }

    #[test]
    fn test_list_lock_skins_in() {
        let _env = TestEnv::new();
        let dir = tempfile_dir();
        mk_skin(&dir, "clockwork/orbital", true);
        mk_skin(&dir, "clockwork/tape", false);
        fs::create_dir_all(dir.join("clockwork").join("notes")).unwrap();
        let resp = list_lock_skins_in(&dir, "clockwork/tape", Path::new(""));
        assert_eq!(resp.active, "clockwork/tape");
        assert_eq!(resp.skins.len(), 2);
        let orb = find_skin(&resp.skins, "clockwork/orbital").unwrap();
        let tape = find_skin(&resp.skins, "clockwork/tape").unwrap();
        assert_eq!(orb.name, "Orbital");
        assert_eq!(orb.theme, "Clockwork");
        assert!(!orb.preview.is_empty());
        assert!(tape.preview.is_empty());
        assert!(!orb.active);
        assert!(tape.active);
    }

    fn tempfile_dir() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "toren-lock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn test_list_lock_skins_in_derives_uncurated() {
        let _env = TestEnv::new();
        let dir = tempfile_dir();
        mk_skin(&dir, "nier-automata", false);
        fs::write(
            dir.join("nier-automata").join("metadata.desktop"),
            "[SddmGreeterTheme]\nName=nier\nDescription=A lonely android keeps the time\n",
        )
        .unwrap();
        let resp = list_lock_skins_in(&dir, "", Path::new(""));
        let s = find_skin(&resp.skins, "nier-automata").unwrap();
        assert_eq!(s.name, "Nier Automata");
        assert_eq!(s.summary, "A lonely android keeps the time");
    }

    #[test]
    fn test_set_lock_skin_in() {
        let _env = TestEnv::new();
        let dir = tempfile_dir();
        mk_skin(&dir, "clockwork/orbital", false);
        let pref = tempfile_dir().join("qylock").join("theme");
        set_lock_skin_in(&dir, &pref, "clockwork/orbital").unwrap();
        assert_eq!(read_lock_pref(&pref), "clockwork/orbital");
        assert!(set_lock_skin_in(&dir, &pref, "ghost/none").is_err());
        assert_eq!(read_lock_pref(&pref), "clockwork/orbital");
    }

    #[test]
    fn test_run_lock_rejects_moved_store_commands() {
        let _env = TestEnv::new();
        for command in ["catalog", "install", "cache"] {
            assert!(run_lock(&[command.into()]).is_err());
        }
    }

    #[test]
    fn test_scan_lock_slugs_follows_symlinked_theme_dir() {
        let _env = TestEnv::new();
        let dir = tempfile_dir();
        let store = tempfile_dir();
        let moon = store.join("moon");
        fs::create_dir_all(&moon).unwrap();
        fs::write(moon.join("Main.qml"), b"Rectangle{}").unwrap();
        symlink(&moon, dir.join("moon")).unwrap();
        fs::create_dir_all(dir.join("clockwork")).unwrap();
        let tape = store.join("tape");
        fs::create_dir_all(&tape).unwrap();
        fs::write(tape.join("Main.qml"), b"Rectangle{}").unwrap();
        symlink(&tape, dir.join("clockwork").join("tape")).unwrap();
        let (slugs, err) = scan_lock_slugs(&dir);
        assert!(err.is_none());
        assert!(slugs.iter().any(|s| s == "moon"), "{slugs:?}");
        assert!(slugs.iter().any(|s| s == "clockwork/tape"), "{slugs:?}");
    }

    #[test]
    fn test_scan_lock_slugs_missing_dir() {
        let _env = TestEnv::new();
        let (slugs, err) = scan_lock_slugs(&tempfile_dir().join("absent"));
        assert!(err.is_none());
        assert!(slugs.is_empty());
    }

    #[test]
    fn test_list_lock_skins_in_reports_read_failure() {
        let _env = TestEnv::new();
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = tempfile_dir().join("themes");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
        let resp = list_lock_skins_in(&dir, "", Path::new(""));
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o755));
        assert!(!resp.error.is_empty());
        assert!(resp.skins.is_empty());
    }

    #[test]
    fn test_list_lock_skins_in_unions_receipt_scan_missed() {
        let _env = TestEnv::new();
        let dir = tempfile_dir();
        let receipts = tempfile_dir();
        mk_skin(&dir, "pack/inner/deep", false);
        write_receipt(&receipts, "pack", "qylock/themes/pack", &["inner/deep/Main.qml"]);
        assert!(find_skin(&list_lock_skins_in(&dir, "", Path::new("")).skins, "pack/inner/deep").is_none());
        let resp = list_lock_skins_in(&dir, "", &receipts);
        assert!(find_skin(&resp.skins, "pack/inner/deep").is_some());
    }

    #[test]
    fn test_list_lock_skins_in_receipt_dedupes_and_skips_missing() {
        let _env = TestEnv::new();
        let dir = tempfile_dir();
        let receipts = tempfile_dir();
        mk_skin(&dir, "clockwork-tape", false);
        write_receipt(&receipts, "clockwork-tape", "qylock/themes/clockwork-tape", &["Main.qml"]);
        write_receipt(&receipts, "ghost", "qylock/themes/ghost", &["Main.qml"]);
        let resp = list_lock_skins_in(&dir, "", &receipts);
        assert_eq!(resp.skins.len(), 1);
        assert_eq!(resp.skins[0].slug, "clockwork-tape");
    }

    #[test]
    fn test_receipt_lock_slug() {
        let _env = TestEnv::new();
        let receipts = tempfile_dir();
        let cases = [
            ("tape", "qylock/themes/clockwork-tape", "Main.qml", "clockwork-tape"),
            ("wrapped", "qylock/themes/wrapped", "content/Main.qml", "wrapped/content"),
            ("foreign", "toren/rices/foo", "Main.qml", ""),
        ];
        for (id, destination, main_dest, want) in cases {
            write_receipt(&receipts, id, destination, &[main_dest]);
            assert_eq!(receipt_lock_slug(&receipts.join(format!("{id}.json"))), want);
        }
    }
}
