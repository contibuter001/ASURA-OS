use crate::error::{err, Result};
use crate::util::{config_home, data_home, is_video};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const RELOAD_COVER_MAX_BYTES: i64 = 64 << 20;

fn managed_name() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^[0-9a-f]{64}\.(bmp|gif|jpe?g|mkv|mov|mp4|png|svg|webm|webp)$").unwrap()
    })
}

static AFTER_FIRST_COPY: Mutex<Option<fn()>> = Mutex::new(None);

pub fn set_after_first_copy_hook(h: Option<fn()>) {
    *AFTER_FIRST_COPY.lock().unwrap_or_else(|e| e.into_inner()) = h;
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReloadCoverAsset {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub bytes: i64,
}

pub fn reload_cover_dir() -> PathBuf {
    data_home().join("toren").join("reload-cover")
}

fn reload_cover_brand_path() -> PathBuf {
    config_home().join("toren").join("brand.json")
}

pub fn reload_cover_kind(path: &str) -> Result<String> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext_dot = format!(".{ext}");
    if is_video(path) {
        return Ok("video".into());
    }
    match ext_dot.as_str() {
        ".gif" => Ok("animated".into()),
        ".bmp" | ".jpeg" | ".jpg" | ".png" | ".svg" | ".webp" => Ok("image".into()),
        _ => Err(err(format!("unsupported reload-cover file type {ext_dot:?}"))),
    }
}

pub fn resolve_reload_cover_source(raw: &str) -> Result<String> {
    let mut raw = raw.trim().to_string();
    if raw.is_empty() {
        return Err(err("reload-cover import needs a local file"));
    }
    if raw.starts_with("file://") {
        let parsed = url::Url::parse(&raw).map_err(|e| err(format!("invalid file URL: {e}")))?;
        if let Some(host) = parsed.host_str() {
            if !host.is_empty() && host != "localhost" {
                return Err(err("reload-cover import accepts local files only"));
            }
        }
        raw = parsed
            .to_file_path()
            .map_err(|_| err("invalid file URL path"))?
            .to_string_lossy()
            .into_owned();
    } else if raw.contains("://") {
        return Err(err("reload-cover import accepts local files only"));
    }
    if raw == "~" || raw.starts_with("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        raw = PathBuf::from(home)
            .join(raw.trim_start_matches("~/").trim_start_matches('~'))
            .to_string_lossy()
            .into_owned();
    }
    let absolute = fs::canonicalize(&raw).unwrap_or_else(|_| {
        let p = PathBuf::from(&raw);
        if p.is_absolute() {
            p
        } else {
            std::env::current_dir().unwrap_or_default().join(p)
        }
    });
    Ok(absolute.to_string_lossy().into_owned())
}

pub fn managed_reload_cover_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let clean = PathBuf::from(path);
    clean.parent() == Some(reload_cover_dir().as_path())
        && managed_name().is_match(clean.file_name().and_then(|s| s.to_str()).unwrap_or(""))
}

fn open_reload_cover_dir(create: bool) -> Result<File> {
    let dir = reload_cover_dir();
    if create {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    let c_path = std::ffi::CString::new(dir.to_string_lossy().as_bytes())
        .map_err(|e| err(e.to_string()))?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(err(format!(
            "reload-cover directory must be a real directory: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn create_reload_cover_temp(dir: &File) -> Result<(File, String)> {
    for _ in 0..10 {
        let mut suffix = [0u8; 16];
        getrandom::getrandom(&mut suffix).map_err(|e| err(e.to_string()))?;
        let name = format!(".import-{}", hex::encode(suffix));
        let c_name = std::ffi::CString::new(name.as_str()).unwrap();
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                c_name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(e.into());
        }
        return Ok((unsafe { File::from_raw_fd(fd) }, name));
    }
    Err(err("couldn't create reload-cover temporary file"))
}

pub fn committed_reload_cover_path() -> String {
    let Ok(body) = fs::read(reload_cover_brand_path()) else {
        return String::new();
    };
    #[derive(Deserialize)]
    struct Doc {
        #[serde(default, rename = "reloadCover")]
        reload_cover: ReloadCoverAsset,
    }
    let Ok(doc) = serde_json::from_slice::<Doc>(&body) else {
        return String::new();
    };
    if !managed_reload_cover_path(&doc.reload_cover.path) {
        return String::new();
    }
    doc.reload_cover.path
}

fn prune_reload_cover_except(kept: &std::collections::HashSet<String>) -> Result<()> {
    let dir = reload_cover_dir();
    for path in kept {
        if !managed_reload_cover_path(path) {
            return Err(err(format!(
                "refusing reload-cover prune outside {}",
                dir.display()
            )));
        }
    }
    let managed = match open_reload_cover_dir(false) {
        Ok(f) => f,
        Err(e) if e.to_string().contains("No such file") || e.to_string().contains("not found") => {
            return Ok(());
        }
        Err(e) => {
            if !dir.exists() {
                return Ok(());
            }
            return Err(e);
        }
    };
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let owned = managed_name().is_match(&name) || name.starts_with(".import-");
        if entry.path().is_dir() || !owned || kept.contains(&dir.join(&name).to_string_lossy().into_owned())
        {
            continue;
        }
        let c_name = std::ffi::CString::new(name.as_str()).unwrap();
        let rc = unsafe { libc::unlinkat(managed.as_raw_fd(), c_name.as_ptr(), 0) };
        if rc != 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

pub fn prune_reload_cover(keep: &str) -> Result<()> {
    let mut kept = std::collections::HashSet::new();
    if !keep.is_empty() {
        kept.insert(keep.to_string());
    }
    prune_reload_cover_except(&kept)
}

fn reusable_reload_cover_destination(
    dir: &File,
    name: &str,
    size: i64,
    digest: &str,
) -> Result<bool> {
    let c_name = std::ffi::CString::new(name).unwrap();
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    let info = file.metadata()?;
    if !info.is_file() || info.len() as i64 != size {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    let mut buf = Vec::new();
    Read::by_ref(&mut file)
        .take((size + 1) as u64)
        .read_to_end(&mut buf)?;
    hash.update(&buf);
    Ok(buf.len() as i64 == size && hex::encode(hash.finalize()) == digest)
}

pub fn import_reload_cover(raw: &str) -> Result<ReloadCoverAsset> {
    let source = resolve_reload_cover_source(raw)?;
    let info = fs::metadata(&source)?;
    if !info.is_file() {
        return Err(err("reload-cover import needs a regular file"));
    }
    let mut input = File::open(&source)?;
    if info.len() as i64 > RELOAD_COVER_MAX_BYTES {
        return Err(err("reload-cover file exceeds 64 MiB (20 MB)"));
    }
    let kind = reload_cover_kind(&source)?;
    let managed = open_reload_cover_dir(true)?;
    let (mut temp, temp_name) = create_reload_cover_temp(&managed)?;
    let mut temp_name_opt = Some(temp_name.clone());
    let result = (|| {
        let mut hash = Sha256::new();
        let mut bytes: i64 = 0;
        let mut buf = [0u8; 8192];
        let mut first = true;
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            temp.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            bytes += n as i64;
            if first {
                first = false;
                if let Some(h) = *AFTER_FIRST_COPY.lock().unwrap_or_else(|e| e.into_inner()) {
                    h();
                }
            }
            if bytes > RELOAD_COVER_MAX_BYTES {
                return Err(err("reload-cover file exceeds 64 MiB (20 MB)"));
            }
        }
        if bytes > RELOAD_COVER_MAX_BYTES {
            return Err(err("reload-cover file exceeds 64 MiB (20 MB)"));
        }
        temp.sync_all()?;
        use std::os::unix::fs::PermissionsExt;
        temp.set_permissions(fs::Permissions::from_mode(0o644))?;
        drop(temp);
        let digest = hex::encode(hash.finalize());
        let ext = Path::new(&source)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let destination_name = if ext.is_empty() {
            digest.clone()
        } else {
            format!("{digest}.{ext}")
        };
        match reusable_reload_cover_destination(&managed, &destination_name, bytes, &digest) {
            Err(e) if e.to_string().contains("No such file") || std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound => {
                let c_from = std::ffi::CString::new(temp_name.as_str()).unwrap();
                let c_to = std::ffi::CString::new(destination_name.as_str()).unwrap();
                let rc = unsafe {
                    libc::renameat(
                        managed.as_raw_fd(),
                        c_from.as_ptr(),
                        managed.as_raw_fd(),
                        c_to.as_ptr(),
                    )
                };
                if rc != 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
            Err(e) => {
                // openat failed: treat missing as rename, otherwise error
                let missing = {
                    let c_to = std::ffi::CString::new(destination_name.as_str()).unwrap();
                    let fd = unsafe {
                        libc::openat(
                            managed.as_raw_fd(),
                            c_to.as_ptr(),
                            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                        )
                    };
                    if fd < 0 {
                        let errn = std::io::Error::last_os_error();
                        errn.kind() == std::io::ErrorKind::NotFound
                    } else {
                        unsafe { libc::close(fd) };
                        false
                    }
                };
                if missing {
                    let c_from = std::ffi::CString::new(temp_name.as_str()).unwrap();
                    let c_to = std::ffi::CString::new(destination_name.as_str()).unwrap();
                    let rc = unsafe {
                        libc::renameat(
                            managed.as_raw_fd(),
                            c_from.as_ptr(),
                            managed.as_raw_fd(),
                            c_to.as_ptr(),
                        )
                    };
                    if rc != 0 {
                        return Err(std::io::Error::last_os_error().into());
                    }
                } else {
                    return Err(e);
                }
            }
            Ok(false) => return Err(err("existing reload-cover destination is not reusable")),
            Ok(true) => {}
        }
        temp_name_opt = None;
        let destination = reload_cover_dir().join(&destination_name);
        let mut kept = std::collections::HashSet::new();
        kept.insert(destination.to_string_lossy().into_owned());
        let committed = committed_reload_cover_path();
        if !committed.is_empty() {
            kept.insert(committed);
        }
        prune_reload_cover_except(&kept)?;
        Ok(ReloadCoverAsset {
            path: destination.to_string_lossy().into_owned(),
            name: Path::new(&source)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            kind,
            bytes,
        })
    })();
    if let Some(name) = temp_name_opt {
        let c_name = std::ffi::CString::new(name).unwrap();
        unsafe { libc::unlinkat(managed.as_raw_fd(), c_name.as_ptr(), 0) };
    }
    result
}

pub fn run_reload_cover(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("reload-cover needs import|prune"));
    }
    match args[0].as_str() {
        "import" => {
            if args.len() != 2 {
                return Err(err("reload-cover import needs one local path"));
            }
            let asset = import_reload_cover(&args[1])?;
            let mut b = serde_json::to_vec(&asset)?;
            b.push(b'\n');
            crate::util::write_stdout(&b);
            Ok(())
        }
        "prune" => {
            if args.len() > 2 {
                return Err(err("reload-cover prune accepts at most one managed path"));
            }
            let keep = args.get(1).cloned().unwrap_or_default();
            prune_reload_cover(&keep)
        }
        _ => Err(err("reload-cover needs import|prune")),
    }
}

#[allow(dead_code)]
fn _open_opts() {
    let _ = OpenOptions::new().custom_flags(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{capture_stdout, TestEnv};
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::symlink;
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime};

    fn write_asset(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        path
    }

    fn replace_dir_with_symlink(data: &Path) -> (PathBuf, Vec<(String, Vec<u8>)>) {
        let managed = data.join("toren").join("reload-cover");
        let external = std::env::temp_dir().join(format!(
            "rc-ext-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&external).unwrap();
        let files = vec![
            (format!("{}.png", "a".repeat(64)), b"external image".to_vec()),
            (format!("{}.gif", "b".repeat(64)), b"external animation".to_vec()),
        ];
        for (name, body) in &files {
            write_asset(&external, name, body);
        }
        fs::create_dir_all(managed.parent().unwrap()).unwrap();
        symlink(&external, &managed).unwrap();
        (external, files)
    }

    fn assert_unchanged(dir: &Path, want: &[(String, Vec<u8>)]) {
        let entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
        assert_eq!(entries.len(), want.len());
        for (name, body) in want {
            assert_eq!(fs::read(dir.join(name)).unwrap(), *body);
        }
    }

    #[test]
    fn test_reload_cover_kind() {
        let _env = TestEnv::new();
        let cases = [
            ("mark.bmp", "image"),
            ("mark.jpg", "image"),
            ("mark.png", "image"),
            ("mark.JPEG", "image"),
            ("mark.webp", "image"),
            ("mark.svg", "image"),
            ("loop.gif", "animated"),
            ("loop.MP4", "video"),
            ("loop.webm", "video"),
            ("loop.mkv", "video"),
            ("loop.mov", "video"),
        ];
        for (name, want) in cases {
            assert_eq!(reload_cover_kind(name).unwrap(), want);
        }
        assert!(reload_cover_kind("notes.txt").is_err());
    }

    #[test]
    fn test_resolve_reload_cover_source_decodes_local_file_url() {
        let env = TestEnv::new();
        let source = write_asset(&env.root, "ink loop.png", b"ink");
        let url = format!("file://{}", source.to_string_lossy().replace(' ', "%20"));
        let got = resolve_reload_cover_source(&url).unwrap();
        assert_eq!(PathBuf::from(&got), source);
        assert!(resolve_reload_cover_source("file://remotehost/tmp/ink.png").is_err());
        assert!(resolve_reload_cover_source("https://example.com/ink.png").is_err());
    }

    #[test]
    fn test_import_reload_cover_copies_content_addressed_asset() {
        let env = TestEnv::new();
        let body = b"small valid fixture bytes";
        let source = write_asset(&env.root.join("src"), "Ink Loop.PNG", body);
        let got = import_reload_cover(source.to_str().unwrap()).unwrap();
        let digest = hex::encode(Sha256::digest(body));
        let want_path = env.data.join("toren").join("reload-cover").join(format!("{digest}.png"));
        assert_eq!(got.path, want_path.to_string_lossy());
        assert_eq!(got.name, "Ink Loop.PNG");
        assert_eq!(got.kind, "image");
        assert_eq!(got.bytes, body.len() as i64);
        assert_eq!(fs::read(&got.path).unwrap(), body);
        let historical = SystemTime::UNIX_EPOCH + Duration::from_secs(1_234_567_890);
        filetime_set(&got.path, historical);
        let again = import_reload_cover(source.to_str().unwrap()).unwrap();
        assert_eq!(again, got);
        let info = fs::metadata(&got.path).unwrap();
        let mtime = info.modified().unwrap();
        assert_eq!(mtime, historical);
    }

    fn filetime_set(path: &str, t: SystemTime) {
        let ts = t.duration_since(SystemTime::UNIX_EPOCH).unwrap();
        let times = [
            libc::timespec {
                tv_sec: ts.as_secs() as libc::time_t,
                tv_nsec: 0,
            },
            libc::timespec {
                tv_sec: ts.as_secs() as libc::time_t,
                tv_nsec: 0,
            },
        ];
        let c = std::ffi::CString::new(path).unwrap();
        unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), 0) };
    }

    #[test]
    fn test_import_reload_cover_rejects_symlinked_managed_directory() {
        let env = TestEnv::new();
        let (external, files) = replace_dir_with_symlink(&env.data);
        let source = write_asset(&env.root.join("src"), "source.png", b"source");
        assert!(import_reload_cover(source.to_str().unwrap()).is_err());
        assert_unchanged(&external, &files);
    }

    #[test]
    fn test_import_reload_cover_rejects_invalid_destination_collision() {
        let body = b"collision fixture";
        let digest = hex::encode(Sha256::digest(body));
        for kind in ["directory", "symlink", "wrong-content"] {
            let env = TestEnv::new();
            let source = write_asset(&env.root.join("src"), "collision.png", body);
            let dir = env.data.join("toren").join("reload-cover");
            fs::create_dir_all(&dir).unwrap();
            let destination = dir.join(format!("{digest}.png"));
            match kind {
                "directory" => fs::create_dir(&destination).unwrap(),
                "symlink" => {
                    let target = write_asset(&env.root.join("tgt"), "target.png", b"target");
                    symlink(&target, &destination).unwrap();
                }
                _ => fs::write(&destination, b"wrong").unwrap(),
            }
            assert!(import_reload_cover(source.to_str().unwrap()).is_err(), "{kind}");
            match kind {
                "directory" => assert!(destination.is_dir()),
                "symlink" => assert!(fs::symlink_metadata(&destination).unwrap().file_type().is_symlink()),
                _ => assert_eq!(fs::read(&destination).unwrap(), b"wrong"),
            }
        }
    }

    #[test]
    fn test_import_reload_cover_rejects_fifo_destination_collision() {
        let env = TestEnv::new();
        let body = b"FIFO collision fixture";
        let source = write_asset(&env.root.join("src"), "collision.png", body);
        let digest = hex::encode(Sha256::digest(body));
        let dir = env.data.join("toren").join("reload-cover");
        fs::create_dir_all(&dir).unwrap();
        let destination = dir.join(format!("{digest}.png"));
        let c = std::ffi::CString::new(destination.to_string_lossy().as_bytes()).unwrap();
        unsafe { libc::mkfifo(c.as_ptr(), 0o600) };
        let src = source.to_string_lossy().into_owned();
        let handle = std::thread::spawn(move || import_reload_cover(&src));
        let start = std::time::Instant::now();
        loop {
            if handle.is_finished() {
                break;
            }
            if start.elapsed() > Duration::from_secs(10) {
                panic!("import blocked on FIFO collision");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(handle.join().unwrap().is_err());
        let meta = fs::symlink_metadata(&destination).unwrap();
        use std::os::unix::fs::FileTypeExt;
        assert!(meta.file_type().is_fifo());
    }

    #[test]
    fn test_import_reload_cover_enforces_limit() {
        let env = TestEnv::new();
        let source = env.root.join("large.mp4");
        fs::write(&source, b"").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap()
            .set_len((RELOAD_COVER_MAX_BYTES + 1) as u64)
            .unwrap();
        let e = import_reload_cover(source.to_str().unwrap()).unwrap_err();
        assert!(e.to_string().contains("64 MiB") && e.to_string().contains("20 MB"));
    }

    #[test]
    fn test_import_reload_cover_accepts_exact_limit() {
        let env = TestEnv::new();
        let source = env.root.join("limit.webm");
        fs::write(&source, b"").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap()
            .set_len(RELOAD_COVER_MAX_BYTES as u64)
            .unwrap();
        let got = import_reload_cover(source.to_str().unwrap()).unwrap();
        assert_eq!(got.bytes, RELOAD_COVER_MAX_BYTES);
        assert_eq!(got.kind, "video");
    }

    #[test]
    fn test_import_reload_cover_rejects_invalid_sources() {
        let env = TestEnv::new();
        let fifo = env.root.join("pipe.png");
        let c = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        unsafe { libc::mkfifo(c.as_ptr(), 0o600) };
        for path in [
            env.root.join("missing.png"),
            env.root.clone(),
            fifo,
        ] {
            assert!(import_reload_cover(path.to_str().unwrap()).is_err());
        }
    }

    #[test]
    fn test_import_reload_cover_removes_temporary_file_when_source_grows() {
        let env = TestEnv::new();
        let source = env.root.join("growing.mp4");
        fs::write(&source, b"").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap()
            .set_len(RELOAD_COVER_MAX_BYTES as u64)
            .unwrap();
        GROW_PATH.lock().unwrap().replace(source.clone());
        set_after_first_copy_hook(Some(grow_source));
        let e = import_reload_cover(source.to_str().unwrap()).unwrap_err();
        set_after_first_copy_hook(None);
        assert!(e.to_string().contains("64 MiB"), "{e}");
        let dir = env.data.join("toren").join("reload-cover");
        if dir.exists() {
            for entry in fs::read_dir(&dir).unwrap().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                assert!(
                    !managed_name().is_match(&name) && !name.starts_with(".import-"),
                    "failed import left {name}"
                );
            }
        }
    }

    static GROW_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
    fn grow_source() {
        if let Some(path) = GROW_PATH.lock().unwrap().clone() {
            let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
            f.write_all(&[0]).unwrap();
        }
    }

    #[test]
    fn test_prune_reload_cover_keeps_only_managed_selection() {
        let env = TestEnv::new();
        let dir = env.data.join("toren").join("reload-cover");
        let keep = write_asset(&dir, &format!("{}.png", "a".repeat(64)), b"keep");
        let drop = write_asset(&dir, &format!("{}.gif", "b".repeat(64)), b"drop");
        let stray = write_asset(&dir, "notes.txt", b"user file");
        prune_reload_cover(keep.to_str().unwrap()).unwrap();
        assert!(keep.exists());
        assert!(!drop.exists());
        assert!(stray.exists());
        let external = write_asset(&env.root.join("out"), "outside.png", b"outside");
        assert!(prune_reload_cover(external.to_str().unwrap()).is_err());
        assert!(external.exists());
    }

    #[test]
    fn test_prune_reload_cover_rejects_symlinked_managed_directory() {
        let env = TestEnv::new();
        let (external, files) = replace_dir_with_symlink(&env.data);
        assert!(prune_reload_cover("").is_err());
        assert_unchanged(&external, &files);
    }

    #[test]
    fn test_import_reload_cover_keeps_committed_asset_when_pruning() {
        let env = TestEnv::new();
        let dir = env.data.join("toren").join("reload-cover");
        let committed = write_asset(&dir, &format!("{}.webm", "c".repeat(64)), b"committed");
        let stale = write_asset(&dir, &format!("{}.png", "d".repeat(64)), b"stale");
        let brand = env.config.join("toren").join("brand.json");
        fs::create_dir_all(brand.parent().unwrap()).unwrap();
        fs::write(
            &brand,
            serde_json::to_vec(&serde_json::json!({"reloadCover": {"path": committed}})).unwrap(),
        )
        .unwrap();
        let source = write_asset(&env.root.join("src"), "new.svg", b"<svg/>");
        let got = import_reload_cover(source.to_str().unwrap()).unwrap();
        assert!(committed.exists());
        assert!(Path::new(&got.path).exists());
        assert!(!stale.exists());
    }

    #[test]
    fn test_committed_reload_cover_path() {
        let env = TestEnv::new();
        let managed = reload_cover_dir().join(format!("{}.webm", "c".repeat(64)));
        let path = env.config.join("toren").join("brand.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({"reloadCover": {"path": managed}})).unwrap(),
        )
        .unwrap();
        assert_eq!(committed_reload_cover_path(), managed.to_string_lossy());
        fs::write(&path, b"{").unwrap();
        assert_eq!(committed_reload_cover_path(), "");
    }

    #[test]
    fn test_run_reload_cover_import_writes_descriptor() {
        let env = TestEnv::new();
        let source = write_asset(&env.root.join("src"), "cli.gif", b"gif bytes");
        let out = capture_stdout(|| {
            run_reload_cover(&["import".into(), source.to_string_lossy().into_owned()]).unwrap();
        });
        let got: ReloadCoverAsset = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(got.name, "cli.gif");
        assert_eq!(got.kind, "animated");
        assert_eq!(got.bytes, b"gif bytes".len() as i64);
        assert!(managed_reload_cover_path(&got.path));
    }
}
