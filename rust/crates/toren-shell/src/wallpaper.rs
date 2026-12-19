//! Pure wallpaper frame / IPC helpers ported from Go wallpaper.go. The daemon
//! watch loop and stage/matugen scheduling live in Phase 2B.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// One slot in toren-wallpaper's frame: source path, live flag, video flag and
/// the generated depth cutout path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallpaperFrameEntry {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub live: bool,
    #[serde(default)]
    pub video: bool,
    #[serde(default)]
    pub depth: String,
}

/// toren-wallpaper's `{default, outputs}` wallpaper topic frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallpaperFrame {
    #[serde(default, rename = "default")]
    pub r#default: WallpaperFrameEntry,
    #[serde(default)]
    pub outputs: HashMap<String, WallpaperFrameEntry>,
}

/// Mutable view of the last wallpaper frame seen by the shell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallView {
    #[serde(default, rename = "default")]
    pub r#default: WallpaperFrameEntry,
    #[serde(default)]
    pub outputs: HashMap<String, WallpaperFrameEntry>,
}

/// What changed when a new wallpaper frame was applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WallUpdate {
    pub source_changed: bool,
    pub wake_depth: bool,
}

impl WallView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_frame(frame: WallpaperFrame) -> Self {
        Self {
            r#default: frame.r#default,
            outputs: frame.outputs,
        }
    }

    /// The default (broadcast) wallpaper path of the last frame.
    pub fn current_wall(&self) -> String {
        self.r#default.path.clone()
    }

    /// A copy of the last frame seen from toren-wallpaper.
    pub fn wall_frame(&self) -> WallpaperFrame {
        WallpaperFrame {
            r#default: self.r#default.clone(),
            outputs: self.outputs.clone(),
        }
    }

    /// Same-sources check for the wallpaper topic, ignoring depth/video.
    pub fn same_sources(&self, other: &WallpaperFrame) -> bool {
        let current = self.wall_frame();
        same_wall_sources(&current, other)
    }

    /// Apply one frame, reporting whether sources changed and whether depth is
    /// missing and should be re-armed.
    pub fn apply_frame(&mut self, frame: WallpaperFrame) -> WallUpdate {
        let old = self.wall_frame();
        let source_changed = !same_wall_sources(&old, &frame);
        let wake_depth = source_changed || missing_depth(&frame);
        self.r#default = frame.r#default;
        self.outputs = frame.outputs;
        WallUpdate {
            source_changed,
            wake_depth,
        }
    }

    /// Consume newline-delimited JSON frames from a reader, skipping malformed
    /// lines, updating the view for each valid frame.
    pub fn consume_wallpaper_frames<R: Read>(&mut self, r: R) {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    if let Ok(frame) = serde_json::from_slice::<WallpaperFrame>(&buf) {
                        let _ = self.apply_frame(frame);
                    }
                }
                Err(_) => break,
            }
        }
    }
}

impl From<WallpaperFrame> for WallView {
    fn from(f: WallpaperFrame) -> Self {
        Self {
            r#default: f.r#default,
            outputs: f.outputs,
        }
    }
}

impl From<&WallpaperFrame> for WallView {
    fn from(f: &WallpaperFrame) -> Self {
        Self {
            r#default: f.r#default.clone(),
            outputs: f.outputs.clone(),
        }
    }
}

impl From<WallView> for WallpaperFrame {
    fn from(v: WallView) -> Self {
        Self {
            r#default: v.r#default,
            outputs: v.outputs,
        }
    }
}

/// The toren-wallpaper control socket path.
pub fn wallpaper_sock() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    let dir = if dir.is_empty() {
        PathBuf::from("/tmp")
    } else {
        PathBuf::from(dir)
    };
    dir.join("toren-wallpaper.sock")
}

fn connect_unix_timeout(path: &Path, timeout: Duration) -> std::io::Result<UnixStream> {
    let bytes = path.as_os_str().as_bytes();
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.is_empty() || bytes.len() >= addr.sun_path.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unix socket path too long",
        ));
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (i, b) in bytes.iter().enumerate() {
        addr.sun_path[i] = *b as libc::c_char;
    }
    let path_offset = std::mem::offset_of!(libc::sockaddr_un, sun_path);
    let addr_len = (path_offset + bytes.len() + 1) as libc::socklen_t;
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let rc = unsafe {
        libc::connect(
            fd,
            &addr as *const libc::sockaddr_un as *const libc::sockaddr,
            addr_len,
        )
    };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EINPROGRESS)
            && err.raw_os_error() != Some(libc::EAGAIN)
        {
            unsafe { libc::close(fd) };
            return Err(err);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                unsafe { libc::close(fd) };
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "unix socket connect timed out",
                ));
            }
            let ms = (remaining.as_millis().min(i32::MAX as u128) as i32).max(1);
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            let n = unsafe { libc::poll(&mut pfd, 1, ms) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                unsafe { libc::close(fd) };
                return Err(e);
            }
            if n == 0 {
                continue;
            }
            let mut so_err: libc::c_int = 0;
            let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
            if unsafe {
                libc::getsockopt(
                    fd,
                    libc::SOL_SOCKET,
                    libc::SO_ERROR,
                    &mut so_err as *mut libc::c_int as *mut libc::c_void,
                    &mut len,
                )
            } != 0
            {
                let e = std::io::Error::last_os_error();
                unsafe { libc::close(fd) };
                return Err(e);
            }
            if so_err != 0 {
                unsafe { libc::close(fd) };
                return Err(std::io::Error::from_raw_os_error(so_err));
            }
            break;
        }
    }
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0
        || unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0
    {
        let e = std::io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(e);
    }
    Ok(unsafe { UnixStream::from_raw_fd(fd) })
}

/// Send one command line to toren-wallpaper and return its reply line.
pub fn wallpaper_cmd(line: &str) -> Result<String, String> {
    let sock = wallpaper_sock();
    let mut stream =
        connect_unix_timeout(&sock, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut buf = Vec::new();
    let res = reader.read_until(b'\n', &mut buf);
    let reply = String::from_utf8_lossy(&buf).trim().to_string();
    if let Err(e) = res {
        if reply.is_empty() {
            return Err(e.to_string());
        }
    } else if buf.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "unexpected eof")
            .to_string());
    }
    if reply.starts_with("err") {
        return Err(format!("toren-wallpaper: {reply}"));
    }
    Ok(reply)
}

/// Whether two frames show the same wallpapers, ignoring revisions and depth.
pub fn same_wall_sources(a: &WallpaperFrame, b: &WallpaperFrame) -> bool {
    if a.r#default.path != b.r#default.path || a.r#default.live != b.r#default.live {
        return false;
    }
    if a.outputs.len() != b.outputs.len() {
        return false;
    }
    for (name, ae) in &a.outputs {
        match b.outputs.get(name) {
            Some(be) if ae.path == be.path && ae.live == be.live => {}
            _ => return false,
        }
    }
    true
}

/// Whether some still slot shows a wallpaper without a depth cutout.
pub fn missing_depth(f: &WallpaperFrame) -> bool {
    if !f.r#default.path.is_empty() && !f.r#default.live && f.r#default.depth.is_empty() {
        return true;
    }
    for e in f.outputs.values() {
        if !e.path.is_empty() && !e.live && e.depth.is_empty() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, test_lock};
    use std::ffi::OsString;
    use std::io::Cursor;
    use std::os::unix::net::UnixListener;
    use std::thread;

    struct EnvGuard {
        saved: Vec<(&'static str, Option<OsString>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }
        fn set(&mut self, key: &'static str, val: impl AsRef<std::ffi::OsStr>) {
            if !self.saved.iter().any(|(k, _)| *k == key) {
                self.saved.push((key, std::env::var_os(key)));
            }
            std::env::set_var(key, val);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, val) in self.saved.drain(..) {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    fn entry(path: &str, live: bool, video: bool, depth: &str) -> WallpaperFrameEntry {
        WallpaperFrameEntry {
            path: path.to_string(),
            live,
            video,
            depth: depth.to_string(),
        }
    }

    fn frame(default: WallpaperFrameEntry, outputs: &[(&str, WallpaperFrameEntry)]) -> WallpaperFrame {
        WallpaperFrame {
            r#default: default,
            outputs: outputs
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
        }
    }

    #[test]
    fn frame_serde_shape() {
        let js = r#"{"default":{"path":"/x/a.png","live":false,"video":false,"depth":""},"outputs":{"DP-1":{"path":"/x/b.mp4","live":true,"video":true,"depth":"/d.png"}}}"#;
        let f: WallpaperFrame = serde_json::from_str(js).unwrap();
        assert_eq!(f.r#default.path, "/x/a.png");
        assert!(!f.r#default.live);
        assert_eq!(f.outputs["DP-1"].path, "/x/b.mp4");
        assert!(f.outputs["DP-1"].live);
        assert!(f.outputs["DP-1"].video);
        assert_eq!(f.outputs["DP-1"].depth, "/d.png");
        let v = serde_json::to_value(&f).unwrap();
        assert!(v.get("default").is_some());
        assert!(v.get("outputs").is_some());
        assert_eq!(v["default"]["path"], "/x/a.png");
    }

    #[test]
    fn sock_uses_runtime_dir_or_tmp() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let dir = temp_dir();
        env.set("XDG_RUNTIME_DIR", &dir);
        assert_eq!(wallpaper_sock(), dir.join("toren-wallpaper.sock"));
        env.set("XDG_RUNTIME_DIR", "");
        assert_eq!(wallpaper_sock(), PathBuf::from("/tmp/toren-wallpaper.sock"));
    }

    #[test]
    fn cmd_round_trips_reply_and_error_line() {
        let _g = test_lock();
        let mut env = EnvGuard::new();
        let dir = temp_dir();
        env.set("XDG_RUNTIME_DIR", &dir);
        let sock = wallpaper_sock();
        let listener = UnixListener::bind(&sock).unwrap();
        let handle = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                let mut r = BufReader::new(stream.try_clone().unwrap());
                r.read_line(&mut line).unwrap();
                match line.trim() {
                    "ping" => {
                        let _ = stream.write_all(b"pong\n");
                    }
                    _ => {
                        let _ = stream.write_all(b"err bad command\n");
                    }
                }
            }
        });
        assert_eq!(wallpaper_cmd("ping").unwrap(), "pong");
        assert_eq!(
            wallpaper_cmd("bad").unwrap_err(),
            "toren-wallpaper: err bad command"
        );
        handle.join().unwrap();
    }

    #[test]
    fn same_sources_ignores_depth_and_video() {
        let base = frame(
            entry("/a.png", false, false, ""),
            &[("DP-1", entry("/b.png", false, false, "d1"))],
        );
        let same_with_depth = frame(
            entry("/a.png", false, false, "newdepth"),
            &[("DP-1", entry("/b.png", false, true, ""))],
        );
        assert!(same_wall_sources(&base, &same_with_depth));
        assert!(same_wall_sources(&base, &base));

        let diff_default = frame(
            entry("/other.png", false, false, ""),
            &[("DP-1", entry("/b.png", false, false, "d1"))],
        );
        assert!(!same_wall_sources(&base, &diff_default));

        let diff_live = frame(
            entry("/a.png", true, false, ""),
            &[("DP-1", entry("/b.png", false, false, "d1"))],
        );
        assert!(!same_wall_sources(&base, &diff_live));

        let missing_output = frame(entry("/a.png", false, false, ""), &[]);
        assert!(!same_wall_sources(&base, &missing_output));

        let diff_output = frame(
            entry("/a.png", false, false, ""),
            &[("DP-1", entry("/c.png", false, false, "d1"))],
        );
        assert!(!same_wall_sources(&base, &diff_output));
    }

    #[test]
    fn missing_depth_cases() {
        assert!(!missing_depth(&frame(entry("", false, false, ""), &[])));
        assert!(missing_depth(&frame(entry("/a.png", false, false, ""), &[])));
        assert!(!missing_depth(&frame(entry("/a.png", false, false, "d"), &[])));
        assert!(!missing_depth(&frame(entry("/a.png", true, false, ""), &[])));
        assert!(missing_depth(&frame(
            entry("/a.png", false, false, "d"),
            &[("DP-1", entry("/b.png", false, false, ""))]
        )));
        assert!(!missing_depth(&frame(
            entry("/a.png", false, false, "d"),
            &[("DP-1", entry("/b.png", true, false, ""))]
        )));
    }

    #[test]
    fn wall_view_consumes_frames_and_tracks_changes() {
        let initial = frame(entry("/a.png", false, false, ""), &[]);
        let mut view = WallView::from_frame(initial);
        assert_eq!(view.current_wall(), "/a.png");
        assert_eq!(view.wall_frame().r#default.path, "/a.png");

        let next = frame(entry("/b.png", false, false, ""), &[]);
        let line = serde_json::to_string(&next).unwrap();
        let input = format!("not json\n{line}\n");
        view.consume_wallpaper_frames(Cursor::new(input.into_bytes()));
        assert_eq!(view.current_wall(), "/b.png");
        assert_eq!(view.wall_frame().r#default.path, "/b.png");

        let upd = view.apply_frame(frame(entry("/b.png", false, false, "d"), &[]));
        assert!(!upd.source_changed);
        assert!(!upd.wake_depth);
        let upd = view.apply_frame(frame(entry("/c.png", false, false, ""), &[]));
        assert!(upd.source_changed);
        assert!(upd.wake_depth);
        assert!(view.same_sources(&frame(entry("/c.png", false, false, ""), &[])));
    }
}
