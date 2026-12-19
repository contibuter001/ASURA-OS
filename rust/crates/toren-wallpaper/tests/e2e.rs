use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// A valid 4x4 RGBA PNG (all black pixels, fully opaque).
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4,
    8, 6, 0, 0, 0, 169, 241, 158, 126, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 96, 96,
    96, 248, 143, 134, 73, 21, 0, 0, 6, 90, 15, 241, 44, 192, 164, 73, 0, 0, 0, 0, 73,
    69, 78, 68, 174, 66, 96, 130,
];

static NEXT: AtomicU64 = AtomicU64::new(0);

fn write_png(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, PNG).unwrap();
}

struct TestDaemon {
    child: Option<Child>,
    sock: PathBuf,
    root: PathBuf,
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl TestDaemon {
    fn connect(&self) -> UnixStream {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match UnixStream::connect(&self.sock) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
                    stream.set_write_timeout(Some(Duration::from_secs(15))).unwrap();
                    return stream;
                }
                Err(e) => {
                    if Instant::now() >= deadline {
                        panic!("connect {}: {e}", self.sock.display());
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }

    fn send(&self, line: &str) -> String {
        let mut stream = self.connect();
        writeln!(stream, "{line}").unwrap();
        let mut reader = BufReader::new(stream);
        let mut reply = String::new();
        let n = reader.read_line(&mut reply).unwrap();
        assert!(n > 0, "daemon closed connection without reply to {line:?}");
        reply.trim().to_string()
    }

    fn subscribe_topic(&self) -> BufReader<UnixStream> {
        let mut stream = self.connect();
        writeln!(stream, "subscribe wallpaper").unwrap();
        BufReader::new(stream)
    }
}

fn read_json_line(reader: &mut BufReader<UnixStream>) -> Value {
    let mut line = String::new();
    let n = reader.read_line(&mut line).unwrap();
    assert!(n > 0, "expected a JSON line, got EOF");
    serde_json::from_str(line.trim()).unwrap_or_else(|e| panic!("not JSON: {e}: {line:?}"))
}

fn start_daemon(prep: impl FnOnce(&Path)) -> TestDaemon {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("toren-e2e-{}-{id}-{nanos}", std::process::id()));
    let runtime = root.join("run");
    fs::create_dir_all(&runtime).unwrap();
    prep(&root);
    let sock = runtime.join("toren-wallpaper.sock");
    let child = Command::new(env!("CARGO_BIN_EXE_toren-wallpaper"))
        .arg("daemon")
        .env("ASURA_WALLPAPER_HEADLESS", "1")
        .env("HYPRLAND_INSTANCE_SIGNATURE", "")
        .env("HOME", &root)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env_remove("XDG_STATE_HOME")
        .env_remove("ASURA_WALLPAPER_WALL_CONFIG")
        .env_remove("ASURA_TEST_OUTPUTS")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn toren-wallpaper daemon");
    let mut daemon = TestDaemon { child: Some(child), sock: sock.clone(), root };
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if sock.exists() {
            return daemon;
        }
        if let Some(status) = daemon.child.as_mut().unwrap().try_wait().unwrap() {
            panic!("daemon exited before creating socket: {status}");
        }
        if Instant::now() >= deadline {
            panic!("daemon socket never appeared at {}", sock.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn e2e_wallpaper_topic_publishes_frame_on_set() {
    let d = start_daemon(|root| write_png(&root.join("wall.png")));
    let img = d.root.join("wall.png");
    let mut sub = d.subscribe_topic();
    let initial = read_json_line(&mut sub);
    let init_rev = initial["default"]["revision"].as_i64().unwrap();

    assert_eq!(d.send(&format!("wallpaper set {}", img.display())), "ok");
    let frame = read_json_line(&mut sub);
    let def = frame["default"].as_object().unwrap();
    assert_eq!(def["path"], json!(img.display().to_string()));
    assert!(def["revision"].as_i64().unwrap() > init_rev, "revision not bumped");
    for key in ["path", "revision", "fit", "live", "transition", "depth", "depthRev"] {
        assert!(def.contains_key(key), "entry missing contract key: {key}");
    }
    assert!(frame.get("outputs").is_some(), "frame missing outputs map");
}

#[test]
fn e2e_subscribe_to_unknown_topic_errors() {
    let d = start_daemon(|_| {});
    let got = d.send("subscribe nope");
    assert!(got.starts_with("err"), "reply: {got}");
}

#[test]
fn e2e_depth_set_and_clear_fold_into_frame() {
    let d = start_daemon(|root| write_png(&root.join("wall.png")));
    let img = d.root.join("wall.png");
    assert_eq!(d.send(&format!("wallpaper set {}", img.display())), "ok");
    let body = json!({
        "screen": "",
        "source": img.display().to_string(),
        "out": "/d/wall-depth.png",
        "rev": 7
    })
    .to_string();
    assert_eq!(d.send(&format!("depth set {body}")), "ok");

    {
        let mut sub = d.subscribe_topic();
        let frame = read_json_line(&mut sub);
        let def = &frame["default"];
        assert_eq!(def["depth"], json!("/d/wall-depth.png"));
        assert_eq!(def["depthRev"], json!(7));
    }

    // A cutout for a superseded wallpaper is dropped.
    let stale = json!({
        "screen": "",
        "source": "/w/old.png",
        "out": "/d/old.png",
        "rev": 9
    })
    .to_string();
    assert_eq!(d.send(&format!("depth set {stale}")), "ok");
    assert_eq!(d.send("depth clear"), "ok");
    let mut sub = d.subscribe_topic();
    let frame = read_json_line(&mut sub);
    let def = &frame["default"];
    assert_eq!(def["depth"], json!(""));
    assert_eq!(def["depthRev"], json!(0));
}

#[test]
fn e2e_json_requests_and_events_share_one_connection() {
    let d = start_daemon(|root| write_png(&root.join("Pictures/Wallpapers/a.png")));
    let img = d.root.join("Pictures/Wallpapers/a.png");
    let mut conn = d.connect();
    let mut reader = BufReader::new(conn.try_clone().unwrap());

    writeln!(conn, "{}", json!({"method": "status", "id": 7})).unwrap();
    let status = read_json_line(&mut reader);
    assert_eq!(status["id"], json!(7));
    assert!(status.get("result").is_some(), "status carries no result");

    writeln!(conn, "{}", json!({"method": "wall.list", "id": 8})).unwrap();
    let list = read_json_line(&mut reader);
    assert_eq!(list["id"], json!(8));
    assert!(
        list["result"]["wallpapers"].is_array(),
        "wall.list returns no wallpapers array"
    );

    writeln!(
        conn,
        "{}",
        json!({"method": "subscribe", "params": {"prefixes": ["toren-wallpaper."]}, "id": 9})
    )
    .unwrap();
    let ack = read_json_line(&mut reader);
    assert!(ack["result"].get("subscribed").is_some(), "subscribe not acked");

    assert_eq!(d.send(&format!("wallpaper set {}", img.display())), "ok");
    let ev = read_json_line(&mut reader);
    let name = ev["event"].as_str().unwrap_or("");
    assert!(
        name.starts_with("toren-wallpaper.wall."),
        "pushed line is not a toren-wallpaper event: {ev}"
    );
}

#[test]
fn e2e_wall_apply_publishes_topic_frame() {
    let d = start_daemon(|root| write_png(&root.join("Pictures/Wallpapers/a.png")));
    let img = d.root.join("Pictures/Wallpapers/a.png");
    let mut sub = d.subscribe_topic();
    let _initial = read_json_line(&mut sub);

    let req = json!({
        "method": "wall.apply",
        "params": {"path": img.display().to_string(), "type": "static"},
        "id": 11
    })
    .to_string();
    let reply = d.send(&req);
    assert!(reply.contains("\"applied\""), "apply replied: {reply}");
    let frame = read_json_line(&mut sub);
    assert_eq!(frame["default"]["path"], json!(img.display().to_string()));
}

#[test]
fn e2e_wallpaper_next_advances() {
    let d = start_daemon(|root| {
        write_png(&root.join("Pictures/Wallpapers/a.png"));
        write_png(&root.join("Pictures/Wallpapers/b.png"));
    });
    let a = d.root.join("Pictures/Wallpapers/a.png");
    let b = d.root.join("Pictures/Wallpapers/b.png");
    let reply = d.send(&json!({"method": "wall.cache_rebuild", "id": 1}).to_string());
    assert!(reply.contains("started"), "rebuild reply: {reply}");

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let reply = d.send(&json!({"method": "wall.list", "id": 2}).to_string());
        let resp: Value = serde_json::from_str(&reply).unwrap();
        if resp["result"]["count"].as_i64().unwrap_or(0) >= 2 {
            break;
        }
        if Instant::now() >= deadline {
            panic!("catalog never scanned: {reply}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(d.send(&format!("wallpaper set {}", a.display())), "ok");
    assert_eq!(d.send("wallpaper next"), "ok");
    let mut sub = d.subscribe_topic();
    let frame = read_json_line(&mut sub);
    assert_eq!(
        frame["default"]["path"],
        json!(b.display().to_string()),
        "next did not advance to b.png"
    );
}

#[test]
fn e2e_favourite_survives_rescan() {
    let d = start_daemon(|root| write_png(&root.join("Pictures/Wallpapers/a.png")));
    let _ = d.send(&json!({"method": "wall.cache_rebuild", "id": 1}).to_string());
    let deadline = Instant::now() + Duration::from_secs(10);
    let key = loop {
        let reply = d.send(&json!({"method": "wall.list", "id": 2}).to_string());
        let resp: Value = serde_json::from_str(&reply).unwrap();
        if let Some(walls) = resp["result"]["wallpapers"].as_array() {
            if walls.len() == 1 {
                break walls[0]["key"].as_str().unwrap().to_string();
            }
        }
        if Instant::now() >= deadline {
            panic!("catalog never scanned: {reply}");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let req = json!({
        "method": "wall.set_favourite",
        "params": {"key": key, "favourite": true},
        "id": 3
    })
    .to_string();
    let reply = d.send(&req);
    assert!(reply.contains("\"ok\""), "favourite reply: {reply}");

    // The favourite flag must survive a rescan merged with stored entry state.
    let _ = d.send(&json!({"method": "wall.cache_rebuild", "id": 4}).to_string());
    let reply = d.send(
        &json!({"method": "wall.list", "params": {"favourites": true}, "id": 5}).to_string(),
    );
    let resp: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(resp["result"]["count"], json!(1), "favourites filter: {resp}");
}

#[test]
fn e2e_wall_apply_writes_legacy_state() {
    let d = start_daemon(|_| {});
    let img = d.root.join("custom.png");
    write_png(&img);
    let reply = d.send(
        &json!({
            "method": "wall.apply",
            "params": {"path": img.display().to_string(), "type": "static"},
            "id": 21
        })
        .to_string(),
    );
    assert!(reply.contains("\"applied\""), "apply replied: {reply}");
    let state_path = d.root.join(".local/state/toren-wallpaper");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(&state_path) {
            let got = text.trim().to_string();
            if !got.is_empty() {
                assert_eq!(got, img.display().to_string(), "legacy state file");
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("state file {} never held the applied wallpaper", state_path.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}
