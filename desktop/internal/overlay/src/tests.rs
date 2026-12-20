use crate::overlay::{
    doctor, materialize, reset, resolve, Paths, Source, DRIFT_MISSING, DRIFT_ORPHAN, DRIFT_STALE,
    DRIFT_USER_EDIT,
};
use crate::update::{
    geteuid, give_to_state_owner_with, hand_to_owner, hand_to_owner_with, home_owner, keep_revisions,
    prune_revisions, read_revision_from, record_revision, revisions, rollback, set_keep_revisions,
    status_of, update, write_revision, Revision, REVISION_FILE, REVISIONS_DIR,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static KEEP_LOCK: Mutex<()> = Mutex::new(());

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "toren-overlay-{}-{}-{}",
            std::process::id(),
            n,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct Machine {
    _tmp: TempDir,
    paths: Paths,
}

impl Machine {
    fn new() -> Self {
        let tmp = TempDir::new();
        let root = &tmp.path;
        let paths = Paths {
            home: String::new(),
            base: root.join("usr/share/toren").to_string_lossy().into(),
            etc: root.join("etc/toren").to_string_lossy().into(),
            config: root.join("home/.config/toren").to_string_lossy().into(),
            edits: root
                .join("home/.config/toren/user_edits")
                .to_string_lossy()
                .into(),
            state: root.join("home/.local/state/toren").to_string_lossy().into(),
        };
        Self { _tmp: tmp, paths }
    }

    fn write(&self, path: impl AsRef<Path>, content: &str) {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn base_file(&self, relative: &str, content: &str) {
        self.write(Path::new(&self.paths.base).join(relative), content);
    }

    fn edit(&self, relative: &str, content: &str) {
        self.write(Path::new(&self.paths.edits).join(relative), content);
    }

    fn read(&self, path: impl AsRef<Path>) -> String {
        fs::read_to_string(path).unwrap()
    }
}

#[test]
fn two_updates_in_the_same_second_get_distinct_revisions() {
    let _guard = KEEP_LOCK.lock().unwrap();
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    let keep = keep_revisions();
    set_keep_revisions(100);
    let result = (|| {
        for i in 0..5 {
            update(&m.paths, None, Some(&|| Ok(()))).unwrap_or_else(|e| panic!("update {i}: {e}"));
            let revisions = revisions(&m.paths).expect("Revisions");
            assert_eq!(
                revisions.len(),
                i + 1,
                "after {} updates there are {} revisions; two collided",
                i + 1,
                revisions.len()
            );
            let mut seen = std::collections::HashSet::new();
            for revision in &revisions {
                assert!(
                    seen.insert(revision.id.clone()),
                    "revision id {:?} appeared twice in one history: {:?}",
                    revision.id,
                    revisions
                );
            }
        }
    })();
    set_keep_revisions(keep);
    result
}

#[test]
fn each_revision_keeps_its_own_record() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    update(&m.paths, None, Some(&|| Ok(()))).unwrap();
    let revisions = revisions(&m.paths).unwrap();
    assert_eq!(revisions.len(), 1);
    let direct = Path::new(&m.paths.state)
        .join(REVISIONS_DIR)
        .join(&revisions[0].id)
        .join(REVISION_FILE);
    read_revision_from(&direct).expect("the revision's own record is not readable");
}

#[test]
fn user_edit_survives_materialize() {
    let m = Machine::new();
    m.base_file("ghostty/config", "font-family = JetBrains Mono\n");
    m.base_file("shell/bar.json", "{}\n");
    m.edit("ghostty/config", "font-family = Iosevka\n");
    materialize(&m.paths).unwrap();
    let got = m.read(Path::new(&m.paths.config).join("ghostty/config"));
    assert_eq!(got, "font-family = Iosevka\n", "the user edit was clobbered");
    let bar = m.read(Path::new(&m.paths.config).join("shell/bar.json"));
    assert_eq!(bar, "{}\n", "the base file was not materialized");
}

#[test]
fn materialize_is_idempotent() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    m.base_file("nested/b.conf", "base\n");
    m.edit("a.conf", "mine\n");
    for round in 0..3 {
        materialize(&m.paths).unwrap_or_else(|e| panic!("round {round}: {e}"));
    }
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("a.conf")),
        "mine\n"
    );
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("nested/b.conf")),
        "base\n"
    );
}

#[test]
fn materialize_never_writes_through_the_overlay() {
    let m = Machine::new();
    m.base_file("secret.conf", "base\n");
    materialize(&m.paths).unwrap();
    assert!(
        fs::metadata(Path::new(&m.paths.edits).join("secret.conf")).is_err(),
        "materialization wrote into user_edits/"
    );
}

#[test]
fn resolve_reports_the_precedence() {
    let m = Machine::new();
    m.base_file("edited.conf", "base\n");
    m.base_file("materialized.conf", "base\n");
    m.base_file("base-only.conf", "base\n");
    m.edit("edited.conf", "mine\n");
    fs::create_dir_all(&m.paths.config).unwrap();
    m.write(Path::new(&m.paths.config).join("materialized.conf"), "base\n");

    let tests = [
        ("edited.conf", Source::UserEdit),
        ("materialized.conf", Source::Materialized),
        ("base-only.conf", Source::Base),
        ("nothing.conf", Source::None),
    ];
    for (relative, want) in tests {
        let got = resolve(&m.paths, relative);
        assert_eq!(got.source, want, "Resolve({relative:?})");
    }
}

#[test]
fn reset_drops_one_edit_and_restores_the_base() {
    let m = Machine::new();
    m.base_file("a.conf", "base-a\n");
    m.base_file("b.conf", "base-b\n");
    m.edit("a.conf", "mine-a\n");
    m.edit("b.conf", "mine-b\n");
    materialize(&m.paths).unwrap();
    reset(&m.paths, "a.conf").unwrap();
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("a.conf")),
        "base-a\n"
    );
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("b.conf")),
        "mine-b\n"
    );
    assert_eq!(resolve(&m.paths, "a.conf").source, Source::Materialized);
}

#[test]
fn reset_with_no_edit_is_an_error() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    assert!(reset(&m.paths, "a.conf").is_err());
}

#[test]
fn reset_refuses_paths_outside_the_overlay() {
    let m = Machine::new();
    for path in [
        "",
        "/etc/passwd",
        "../outside",
        "../../etc/shadow",
        "user_edits",
        "user_edits/a.conf",
    ] {
        assert!(reset(&m.paths, path).is_err(), "Reset accepted {path:?}");
    }
}

#[test]
fn doctor_separates_edits_from_drift() {
    let m = Machine::new();
    m.base_file("kept.conf", "base\n");
    m.base_file("changed.conf", "base\n");
    m.base_file("missing.conf", "base\n");
    m.base_file("elsewhere.conf", "base\n");
    m.edit("kept.conf", "mine\n");
    materialize(&m.paths).unwrap();
    m.write(Path::new(&m.paths.config).join("changed.conf"), "tampered\n");
    fs::remove_file(Path::new(&m.paths.config).join("missing.conf")).unwrap();
    m.write(Path::new(&m.paths.config).join("deleted.conf"), "leftover\n");

    let findings = doctor(&m.paths).unwrap();
    let mut by_path = std::collections::HashMap::new();
    for finding in findings {
        by_path.insert(finding.path, finding.reason);
    }
    assert!(
        !by_path.contains_key("elsewhere.conf"),
        "a matching file is not drift"
    );
    let want = [
        ("kept.conf", DRIFT_USER_EDIT),
        ("changed.conf", DRIFT_STALE),
        ("missing.conf", DRIFT_MISSING),
        ("deleted.conf", DRIFT_ORPHAN),
    ];
    for (path, reason) in want {
        assert_eq!(by_path.get(path).map(String::as_str), Some(reason), "{path}");
    }
}

#[test]
fn doctor_never_writes() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    materialize(&m.paths).unwrap();
    let before = m.read(Path::new(&m.paths.config).join("a.conf"));
    doctor(&m.paths).unwrap();
    let after = m.read(Path::new(&m.paths.config).join("a.conf"));
    assert_eq!(after, before);
}

#[test]
fn materialize_prunes_orphans_preserving_user_config() {
    let m = Machine::new();
    m.base_file("shipped.conf", "base\n");
    m.edit("shipped.conf", "customized\n");
    m.write(
        Path::new(&m.paths.config).join("shell.json"),
        "{\"theme\":\"dark\"}\n",
    );
    m.write(
        Path::new(&m.paths.config).join(".git/HEAD"),
        "ref: refs/heads/main\n",
    );
    m.write(Path::new(&m.paths.config).join("orphan.conf"), "leftover\n");

    let findings = doctor(&m.paths).unwrap();
    let mut orphans = 0;
    for f in &findings {
        if f.reason == DRIFT_ORPHAN {
            orphans += 1;
            assert_eq!(f.path, "orphan.conf");
        }
    }
    assert_eq!(orphans, 1);

    materialize(&m.paths).unwrap();
    assert!(
        fs::metadata(Path::new(&m.paths.config).join("orphan.conf")).is_err(),
        "orphan.conf should have been pruned"
    );
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("shipped.conf")),
        "customized\n"
    );
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("shell.json")),
        "{\"theme\":\"dark\"}\n"
    );
    assert_eq!(
        m.read(Path::new(&m.paths.config).join(".git/HEAD")),
        "ref: refs/heads/main\n"
    );
}

#[test]
fn revisions_made_as_root_go_to_the_state_owner() {
    if geteuid() != 0 {
        return;
    }
    let uid = 1000;
    let gid = 1000;
    let base = TempDir::new();
    let state_parent = TempDir::new();
    let state = state_parent.path.join("state");
    fs::create_dir_all(base.path.join("hyprland")).unwrap();
    fs::write(base.path.join("hyprland/misc.conf"), b"x").unwrap();
    fs::create_dir_all(&state).unwrap();
    std::os::unix::fs::chown(&state, Some(uid), Some(gid)).unwrap();
    let revision = record_revision(&Paths {
        base: base.path.to_string_lossy().into(),
        state: state.to_string_lossy().into(),
        ..Paths::default()
    })
    .unwrap();
    for p in [
        state.join(REVISIONS_DIR),
        PathBuf::from(&revision.preserved),
        PathBuf::from(&revision.preserved).join("hyprland/misc.conf"),
        state.join(REVISION_FILE),
    ] {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(&p).unwrap();
        assert_eq!(meta.uid(), uid, "{} owner", p.display());
    }
}

#[test]
fn config_materialized_as_root_goes_to_the_home_owner() {
    if geteuid() != 0 {
        return;
    }
    let uid = 1000;
    let gid = 1000;
    let home = TempDir::new();
    std::os::unix::fs::chown(&home.path, Some(uid), Some(gid)).unwrap();
    let base = TempDir::new();
    fs::create_dir_all(base.path.join("hyprland")).unwrap();
    fs::write(base.path.join("hyprland/misc.lua"), b"x").unwrap();
    let paths = Paths {
        home: home.path.to_string_lossy().into(),
        base: base.path.to_string_lossy().into(),
        config: home.path.join(".config/toren").to_string_lossy().into(),
        state: home
            .path
            .join(".local/state/toren")
            .to_string_lossy()
            .into(),
        ..Paths::default()
    };
    fs::create_dir_all(&paths.config).unwrap();
    fs::create_dir_all(&paths.state).unwrap();
    fs::write(Path::new(&paths.config).join("old.conf"), b"old").unwrap();
    materialize(&paths).unwrap();
    hand_to_owner(&paths).unwrap();
    for p in [
        PathBuf::from(&paths.config),
        Path::new(&paths.config).join("old.conf"),
        Path::new(&paths.config).join("hyprland/misc.lua"),
        PathBuf::from(&paths.state),
    ] {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(&p).unwrap();
        assert_eq!(meta.uid(), uid, "{} owner", p.display());
    }
}

#[test]
fn home_owner_is_the_home_directory_owner() {
    let home = TempDir::new();
    let (uid, gid) = home_owner(&Paths {
        home: home.path.to_string_lossy().into(),
        ..Paths::default()
    })
    .expect("no owner found for an existing home directory");
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(&home.path).unwrap();
    assert_eq!((uid, gid), (meta.uid(), meta.gid()));
    if home_owner(&Paths::default()).is_some() && std::env::var("SUDO_UID").unwrap_or_default().is_empty()
    {
        panic!("found an owner with no home, no state and no SUDO_UID");
    }
}

#[test]
fn hand_to_owner_walks_the_whole_overlay() {
    let home = TempDir::new();
    let paths = Paths {
        home: home.path.to_string_lossy().into(),
        config: home.path.join(".config/toren").to_string_lossy().into(),
        state: home
            .path
            .join(".local/state/toren")
            .to_string_lossy()
            .into(),
        ..Paths::default()
    };
    let inside = [
        "hyprland/shell.conf",
        "hyprland/user.conf",
        "desktop/theme.json",
        "user_edits/hyprland/misc.conf",
    ];
    let mkfile = |p: PathBuf| {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"x").unwrap();
    };
    for rel in inside {
        mkfile(Path::new(&paths.config).join(rel));
    }
    mkfile(Path::new(&paths.state).join("revisions/one/preserved.tar.gz"));

    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(&home.path).unwrap();
    let want_uid = meta.uid();
    let want_gid = meta.gid();

    let got = Mutex::new(std::collections::HashSet::new());
    let chown = |p: &Path, uid: u32, gid: u32| {
        assert_eq!((uid, gid), (want_uid, want_gid), "{}", p.display());
        got.lock().unwrap().insert(p.to_path_buf());
        Ok(())
    };
    hand_to_owner_with(&paths, true, &chown).unwrap();
    let got = got.lock().unwrap();
    for root in [
        PathBuf::from(&paths.config),
        PathBuf::from(&paths.state),
        Path::new(&paths.config).join("hyprland"),
    ] {
        assert!(got.contains(&root), "{} was not handed over", root.display());
    }
    for rel in inside {
        let p = Path::new(&paths.config).join(rel);
        assert!(got.contains(&p), "{} was not handed over", p.display());
    }
    let p = Path::new(&paths.state).join("revisions/one/preserved.tar.gz");
    assert!(got.contains(&p), "{} was not handed over", p.display());
}

#[test]
fn state_handoff_covers_the_preserved_revision() {
    let tmp = TempDir::new();
    let state = tmp.path.join("state");
    let preserved = tmp.path.join("preserved.tar.gz");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&preserved).unwrap();
    let got = Mutex::new(std::collections::HashSet::new());
    let chown = |p: &Path, _: u32, _: u32| {
        got.lock().unwrap().insert(p.to_path_buf());
        Ok(())
    };
    give_to_state_owner_with(
        &Paths {
            state: state.to_string_lossy().into(),
            ..Paths::default()
        },
        true,
        &chown,
        &[preserved.to_string_lossy().into()],
    )
    .unwrap();
    let got = got.lock().unwrap();
    assert!(got.contains(&state));
    assert!(got.contains(&preserved));
}

#[test]
fn hand_to_owner_does_nothing_without_root() {
    let home = TempDir::new();
    let config = TempDir::new();
    let state = TempDir::new();
    let paths = Paths {
        home: home.path.to_string_lossy().into(),
        config: config.path.to_string_lossy().into(),
        state: state.path.to_string_lossy().into(),
        ..Paths::default()
    };
    let called = Mutex::new(false);
    let chown = |_: &Path, _: u32, _: u32| {
        *called.lock().unwrap() = true;
        Ok(())
    };
    hand_to_owner_with(&paths, false, &chown).unwrap();
    assert!(!*called.lock().unwrap(), "a non-root update tried to chown");
}

#[test]
fn state_created_by_root_goes_to_the_sudo_user() {
    if geteuid() != 0 {
        return;
    }
    std::env::set_var("SUDO_UID", "1000");
    std::env::set_var("SUDO_GID", "1000");
    let uid = 1000;
    let base = TempDir::new();
    let state_parent = TempDir::new();
    let state = state_parent.path.join("state");
    fs::create_dir_all(base.path.join("hyprland")).unwrap();
    fs::write(base.path.join("hyprland/misc.conf"), b"x").unwrap();
    let revision = record_revision(&Paths {
        base: base.path.to_string_lossy().into(),
        state: state.to_string_lossy().into(),
        ..Paths::default()
    })
    .unwrap();
    for p in [
        state.clone(),
        state.join(REVISIONS_DIR),
        PathBuf::from(&revision.preserved),
        state.join(REVISION_FILE),
    ] {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(&p).unwrap();
        assert_eq!(meta.uid(), uid, "{} owner", p.display());
    }
}

#[test]
fn prune_skips_a_revision_it_cannot_remove() {
    let state = std::env::var("ASURA_TEST_PRUNE_STATE").unwrap_or_default();
    if state.is_empty() || geteuid() == 0 {
        return;
    }
    prune_revisions(
        &Paths {
            state: state.clone(),
            ..Paths::default()
        },
        1,
    )
    .expect("prune failed the update");
    assert!(
        fs::metadata(Path::new(&state).join(REVISIONS_DIR).join("20260102T000000Z")).is_err(),
        "a removable old revision was kept"
    );
}

#[test]
fn prune_revisions_keeps_the_newest_and_the_rollback_target() {
    let tmp = TempDir::new();
    let paths = Paths {
        state: tmp.path.to_string_lossy().into(),
        ..Paths::default()
    };
    let dir = tmp.path.join(REVISIONS_DIR);
    let ids = [
        "20260101T000000Z",
        "20260102T000000Z",
        "20260103T000000Z",
        "20260104T000000Z",
        "20260105T000000Z",
    ];
    for id in ids {
        fs::create_dir_all(dir.join(id).join("shell")).unwrap();
    }
    write_revision(
        &paths,
        &Revision {
            id: ids[4].to_string(),
            previous: ids[0].to_string(),
            ..Revision::default()
        },
    )
    .unwrap();
    prune_revisions(&paths, 3).unwrap();
    for id in ids {
        let kept = fs::metadata(dir.join(id)).is_ok();
        let want = id != ids[1];
        assert_eq!(kept, want, "{id} kept={kept}, want {want}");
    }
}

#[test]
fn update_preserves_a_user_edit() {
    let m = Machine::new();
    m.base_file("a.conf", "base-a-v1\n");
    m.base_file("b.conf", "base-b-v1\n");
    m.edit("a.conf", "mine\n");
    let fetched = Mutex::new(false);
    update(
        &m.paths,
        None,
        Some(&|| {
            *fetched.lock().unwrap() = true;
            m.base_file("a.conf", "base-a-v2\n");
            m.base_file("b.conf", "base-b-v2\n");
            Ok(())
        }),
    )
    .unwrap();
    assert!(*fetched.lock().unwrap(), "the fetch step did not run");
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("a.conf")),
        "mine\n"
    );
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("b.conf")),
        "base-b-v2\n"
    );
}

#[test]
fn update_snapshots_before_anything_else() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    let order = Mutex::new(Vec::new());
    update(
        &m.paths,
        Some(&|_| {
            order.lock().unwrap().push("snapshot");
            Ok(())
        }),
        Some(&|| {
            order.lock().unwrap().push("fetch");
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(&*order.lock().unwrap(), &["snapshot", "fetch"]);
}

#[test]
fn a_failed_fetch_leaves_the_machine_recoverable() {
    let m = Machine::new();
    m.base_file("a.conf", "base-v1\n");
    update(&m.paths, None, Some(&|| Ok(()))).unwrap();
    let err = update(
        &m.paths,
        None,
        Some(&|| Err(std::io::Error::new(std::io::ErrorKind::Other, "apt failed"))),
    );
    assert!(err.is_err(), "a failed fetch was reported as success");
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("a.conf")),
        "base-v1\n"
    );
}

#[test]
fn rollback_restores_the_previous_base() {
    let m = Machine::new();
    m.base_file("a.conf", "base-v1\n");
    m.base_file("gone-in-v2.conf", "only-in-v1\n");
    m.edit("a.conf", "mine\n");
    update(&m.paths, None, Some(&|| Ok(()))).unwrap();
    update(
        &m.paths,
        None,
        Some(&|| {
            fs::remove_dir_all(&m.paths.base).unwrap();
            m.base_file("a.conf", "base-v2\n");
            m.base_file("new-in-v2.conf", "only-in-v2\n");
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("a.conf")),
        "mine\n"
    );
    let restored = rollback(&m.paths).unwrap();
    assert!(!restored.id.is_empty());
    assert_eq!(
        m.read(Path::new(&m.paths.base).join("a.conf")),
        "base-v1\n"
    );
    assert!(fs::metadata(Path::new(&m.paths.base).join("new-in-v2.conf")).is_err());
    assert!(fs::metadata(Path::new(&m.paths.base).join("gone-in-v2.conf")).is_ok());
    assert_eq!(
        m.read(Path::new(&m.paths.config).join("a.conf")),
        "mine\n"
    );
}

#[test]
fn rollback_with_no_history_refuses() {
    let m = Machine::new();
    assert!(rollback(&m.paths).is_err());
}

#[test]
fn rollback_of_the_first_revision_refuses() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    update(&m.paths, None, Some(&|| Ok(()))).unwrap();
    assert!(rollback(&m.paths).is_err());
}

#[test]
fn revisions_are_listed() {
    let _guard = KEEP_LOCK.lock().unwrap();
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    for i in 0..3 {
        update(&m.paths, None, Some(&|| Ok(()))).unwrap_or_else(|e| panic!("update {i}: {e}"));
    }
    let revisions = revisions(&m.paths).unwrap();
    assert_eq!(revisions.len(), 3);
}

#[test]
fn status_summarises_without_changing_anything() {
    let m = Machine::new();
    m.base_file("a.conf", "base\n");
    m.base_file("b.conf", "base\n");
    m.edit("a.conf", "mine\n");
    update(&m.paths, None, Some(&|| Ok(()))).unwrap();
    m.write(Path::new(&m.paths.config).join("b.conf"), "tampered\n");
    let status = status_of(&m.paths).unwrap();
    assert!(!status.revision.is_empty());
    assert_eq!(status.edits, 1);
    assert_eq!(status.stale, 1);
}
