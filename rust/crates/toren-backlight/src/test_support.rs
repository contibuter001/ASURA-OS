use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::Error;
use crate::set::{Bus, BusArg, DialFn};
use crate::sysfs::{Device, Sysfs, CLASS_BACKLIGHT, CLASS_LEDS, KIND_PANEL};

static PATH_LOCK: Mutex<()> = Mutex::new(());

pub fn path_lock() -> PathGuard {
    let guard = PATH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = std::env::var_os("PATH");
    PathGuard {
        _guard: guard,
        previous,
    }
}

pub struct PathGuard {
    _guard: MutexGuard<'static, ()>,
    previous: Option<std::ffi::OsString>,
}

impl Drop for PathGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(path) => std::env::set_var("PATH", path),
            None => std::env::remove_var("PATH"),
        }
    }
}

/// tree builds a fake /sys under a temp dir. Every helper returns the directory
/// it made so a test can link things to it.
pub struct Tree {
    pub root: String,
}

impl Tree {
    pub fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "toren-backlight-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&root).unwrap();
        Self {
            root: root.to_string_lossy().into_owned(),
        }
    }

    pub fn sys(&self) -> Sysfs {
        Sysfs {
            root: self.root.clone(),
        }
    }

    pub fn write(&self, path: &Path, content: &str) {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(path, format!("{content}\n")).unwrap();
    }

    pub fn device(&self, class: &str, name: &str, kind: &str, cur: i32, top: i32) -> String {
        let dir = Path::new(&self.root).join("class").join(class).join(name);
        self.write(&dir.join("brightness"), &cur.to_string());
        self.write(&dir.join("max_brightness"), &top.to_string());
        if !kind.is_empty() {
            self.write(&dir.join("type"), kind);
        }
        dir.to_string_lossy().into_owned()
    }

    pub fn backlight(&self, name: &str, cur: i32, top: i32) -> String {
        self.device(CLASS_BACKLIGHT, name, "raw", cur, top)
    }

    pub fn led(&self, name: &str, cur: i32, top: i32) -> String {
        self.device(CLASS_LEDS, name, "", cur, top)
    }

    /// connector makes class/drm/<name>/status.
    pub fn connector(&self, name: &str, status: &str) -> PathBuf {
        let dir = Path::new(&self.root).join("class").join("drm").join(name);
        self.write(&dir.join("status"), status);
        dir
    }

    pub fn link(&self, target: impl AsRef<Path>, from: &Path) {
        if let Some(dir) = from.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        symlink(target.as_ref(), from).unwrap();
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn names(devs: &[Device]) -> Vec<&str> {
    devs.iter().map(|d| d.name.as_str()).collect()
}

pub fn f15() -> Device {
    Device {
        class: CLASS_BACKLIGHT.to_string(),
        name: "intel_backlight".to_string(),
        kind: KIND_PANEL.to_string(),
        brightness: 31944,
        max: 96000,
        ..Device::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub dest: String,
    pub path: String,
    pub method: String,
    pub args: Vec<BusArg>,
}

pub struct FakeBus {
    pub calls: RefCell<Vec<Call>>,
    pub err: RefCell<Option<Error>>,
    pub closed: RefCell<bool>,
}

impl FakeBus {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            calls: RefCell::new(Vec::new()),
            err: RefCell::new(None),
            closed: RefCell::new(false),
        })
    }
}

impl Bus for FakeBus {
    fn call(
        &self,
        dest: &str,
        path: &str,
        method: &str,
        args: &[BusArg],
    ) -> Result<(), Error> {
        self.calls.borrow_mut().push(Call {
            dest: dest.to_string(),
            path: path.to_string(),
            method: method.to_string(),
            args: args.to_vec(),
        });
        match self.err.borrow().clone() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn close(&self) {
        *self.closed.borrow_mut() = true;
    }
}

pub fn dialer(bus: Rc<FakeBus>) -> DialFn {
    Rc::new(move || Ok(bus.clone() as Rc<dyn Bus>))
}

/// fakeBrightnessctl installs a brightnessctl that records its arguments, one per
/// line, and returns the path of the record.
pub fn fake_brightnessctl(exit: i32) -> PathBuf {
    let tree = Tree::new();
    // Keep the directory alive for the rest of the process: PATH still points at it
    // until the PathGuard restores the previous value, and the test reads the record
    // after Write returns. Leak the Tree so Drop does not delete it too soon.
    let dir = PathBuf::from(&tree.root);
    std::mem::forget(tree);
    let record = dir.join("args");
    let mut script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n",
        record.display()
    );
    if exit != 0 {
        script.push_str("echo 'Can'\\''t modify brightness: Permission denied' >&2\n");
        script.push_str(&format!("exit {exit}\n"));
    }
    let bin = dir.join("brightnessctl");
    fs::write(&bin, script).unwrap();
    let mut perms = fs::metadata(&bin).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms).unwrap();
    std::env::set_var("PATH", &dir);
    record
}
