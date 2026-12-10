use super::*;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    (dir, store)
}

fn row(id: &str) -> RunRow {
    let mut row = RunRow::new(id, "host-a", "cargo", "heavy");
    row.view.requester.kind = "agent".into();
    row.view.code.commit = "abc".into();
    row
}

#[test]
fn a_periodic_job_is_taken_by_one_of_those_who_look_together() {
    let dir = tempfile::tempdir().unwrap();
    let (one, other) = (Store::open(dir.path()).unwrap(), Store::open(dir.path()).unwrap());
    assert!(claim_due(one.conn(), "swept_at", 60.0), "never done: due");
    assert!(!claim_due(other.conn(), "swept_at", 60.0), "taken a moment ago by someone else");
    assert!(!claim_due(one.conn(), "swept_at", 60.0));
    set_meta(one.conn(), "swept_at", &(crate::sys::now() - 61.0).to_string()).unwrap();
    assert!(claim_due(other.conn(), "swept_at", 60.0), "due again when its time has passed");
}

#[test]
fn a_run_round_trips_and_keeps_one_identity_from_queue_to_history() {
    let (_dir, store) = store();
    let conn = store.conn();
    insert(conn, &row("aaaa0000000000000000000000000001")).unwrap();
    let read = get(conn, "aaaa0000000000000000000000000001").unwrap().unwrap();
    assert_eq!((read.view.state, read.view.requester.kind.as_str(), read.view.code.commit.as_str()), (RunState::Requested, "agent", "abc"));
    assert_eq!(open_runs(conn).unwrap().len(), 1);
    let started = now() - 5.0;
    assert!(update(conn, &read.view.id, "state = 'requested'", &[("state", &"running"), ("started", &started), ("workers", &4)]).unwrap());
    assert!(!update(conn, &read.view.id, "state = 'requested'", &[("state", &"queued")]).unwrap(), "decided for a state it is no longer in");
    let ending = Ending { state: RunState::Failed, class: Some(FailureClass::Test), exit_code: Some(1), signal: None, reason: "" };
    assert!(finish(conn, &read.view.id, &ending).unwrap());
    let late = Ending { state: RunState::Passed, class: None, exit_code: Some(0), signal: None, reason: "" };
    assert!(!finish(conn, &read.view.id, &late).unwrap(), "the first ending wins");
    let closed = get(conn, &read.view.id).unwrap().unwrap().view;
    assert_eq!((closed.state, closed.class, closed.exit_code, closed.workers), (RunState::Failed, Some(FailureClass::Test), Some(1), Some(4)));
    assert!(closed.run_seconds >= 5.0 && closed.run_seconds < 7.0, "{}", closed.run_seconds);
    assert!(open_runs(conn).unwrap().is_empty());
    assert_eq!(events(conn, &read.view.id).unwrap().iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["failed"]);
}

#[test]
fn a_prefix_names_one_run_or_none() {
    let (_dir, store) = store();
    let conn = store.conn();
    insert(conn, &row("aaaa1111000000000000000000000001")).unwrap();
    insert(conn, &row("aaaa2222000000000000000000000002")).unwrap();
    assert_eq!(resolve(conn, "aaaa1").unwrap(), "aaaa1111000000000000000000000001");
    assert!(resolve(conn, "aaaa").unwrap_err().contains("more than one"));
    assert!(resolve(conn, "bbbb").unwrap_err().contains("no run"));
    assert!(resolve(conn, "aa").unwrap_err().contains("four"));
    assert!(resolve(conn, "aaaa%").unwrap_err().contains("not a run identifier"));
}

#[test]
fn looking_at_a_machine_changes_nothing_on_it() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Store::read_only(dir.path()).unwrap().is_none());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "no ledger was created to look for one");
    Store::open(dir.path()).unwrap();
    let before = std::fs::read(dir.path().join(FILE)).unwrap();
    let reader = Store::read_only(dir.path()).unwrap().unwrap();
    assert!(open_runs(reader.conn()).unwrap().is_empty());
    assert!(insert(reader.conn(), &row("aaaa0000000000000000000000000001")).is_err());
    assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), before);
}

#[test]
fn many_processes_may_open_a_ledger_that_does_not_exist_yet() {
    for _ in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let openers: Vec<_> = (0..16)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let store = Store::open(&path)?;
                    insert(store.conn(), &row(&format!("{n:032x}")))?;
                    event(store.conn(), &format!("{n:032x}"), "requested", serde_json::Value::Null)
                })
            })
            .collect();
        for opener in openers {
            opener.join().unwrap().unwrap();
        }
        assert_eq!(open_runs(Store::open(&path).unwrap().conn()).unwrap().len(), 16);
    }
}

#[test]
fn a_ledger_that_is_still_being_made_reads_as_no_ledger_yet() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), b"").unwrap();
    assert!(Store::read_only(dir.path()).unwrap().is_none(), "a file with no tables yet is not a ledger of another version");
    let foreign = tempfile::tempdir().unwrap();
    Connection::open(foreign.path().join(FILE)).unwrap().execute_batch("CREATE TABLE other (x)").unwrap();
    let refused = Store::read_only(foreign.path()).err().expect("tables and no version: not a ledger in the making");
    assert!(refused.contains("ledger version 0"), "{refused}");
    for _ in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let look = |path: PathBuf| std::thread::spawn(move || Store::read_only(&path).map(|_| ()));
        let make = |path: PathBuf| std::thread::spawn(move || Store::open(&path).map(|_| ()));
        let all: Vec<_> = (0..24).map(|n| if n % 4 == 0 { make(path.clone()) } else { look(path.clone()) }).collect();
        for one in all {
            one.join().unwrap().unwrap();
        }
        assert!(Store::read_only(&path).unwrap().is_some(), "made by now, and read");
    }
}

#[test]
fn a_ledger_from_a_newer_version_is_refused() {
    let (dir, store) = store();
    store.conn().pragma_update(None, "user_version", 99).unwrap();
    drop(store);
    assert!(Store::open(dir.path()).err().unwrap().contains("newer FORJEN"));
    assert!(Store::read_only(dir.path()).err().unwrap().contains("version 99"));
}

#[test]
fn samples_stay_bounded_and_a_pause_ends_by_itself() {
    let (_dir, store) = store();
    let conn = store.conn();
    for n in 0..10 {
        add_sample(conn, "r", &Sample { at: f64::from(n), rss_mb: Some(n as u64), ..Sample::default() }).unwrap();
    }
    thin_samples(conn, "r").unwrap();
    assert_eq!(samples(conn, "r").unwrap().iter().map(|s| s.at as u32).collect::<Vec<_>>(), [0, 2, 4, 6, 8]);
    set_pause(conn, Some(&Pause { since: now(), until: now() + 60.0, actor: "ana".into() })).unwrap();
    assert_eq!(pause(conn).unwrap().actor, "ana");
    set_pause(conn, Some(&Pause { since: now() - 120.0, until: now() - 60.0, actor: "ana".into() })).unwrap();
    assert!(pause(conn).is_none(), "an expired pause holds nothing");
}

#[test]
fn a_resource_name_is_held_by_one_run_until_released() {
    let (_dir, store) = store();
    let conn = store.conn();
    let view = |id: &str| ResourceView {
        id: id.into(),
        run: "r1".into(),
        kind: "container".into(),
        name: "db".into(),
        state: "held".into(),
        memory_mb: 512,
        disk_mb: 0,
        tmpfs_mb: 64,
        created: now(),
        released: None,
        used: Used::default(),
        note: String::new(),
    };
    add_resource(conn, &view("res1"), "token-1").unwrap();
    assert!(add_resource(conn, &view("res2"), "token-2").unwrap_err().contains("already registered"));
    set_resource(conn, "res1", "held", false, Used { memory_mb: Some(300), ..Used::default() }, "").unwrap();
    // A later measurement of another dimension keeps the memory that was known.
    set_resource(conn, "res1", "released", true, Used { tmpfs_mb: Some(40), ..Used::default() }, "").unwrap();
    add_resource(conn, &view("res2"), "token-2").unwrap();
    let all = resources(conn, "run = ?1", &[&"r1"]).unwrap();
    assert_eq!(
        all.iter().map(|(v, t)| (v.state.as_str(), v.used.memory_mb, v.used.tmpfs_mb, v.tmpfs_mb, t.as_str())).collect::<Vec<_>>(),
        [("released", Some(300), Some(40), 64, "token-1"), ("held", None, None, 64, "token-2")]
    );
}

#[test]
fn a_ledger_of_the_version_before_is_brought_forward_without_losing_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let conn = Connection::open(dir.path().join(FILE)).unwrap();
    // The resources table as version 1 made it.
    conn.execute_batch(
        &SCHEMA
            .replace("tmpfs_mb INTEGER NOT NULL DEFAULT 0, created REAL", "created REAL")
            .replace("used_memory_mb INTEGER, used_disk_mb INTEGER, used_tmpfs_mb INTEGER, note", "usage_mb INTEGER, note"),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO resources (id, run, kind, name, token, state, memory_mb, created, usage_mb) VALUES ('a', 'r', 'k', 'n', 't', 'held', 9, 1.0, 5)",
        [],
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    drop(conn);
    let store = Store::open(dir.path()).unwrap();
    let all = resources(store.conn(), "1 = 1", &[]).unwrap();
    // The old single figure said megabytes of nobody knows what: it is not read as any dimension.
    assert_eq!((all[0].0.memory_mb, all[0].0.tmpfs_mb, all[0].0.used), (9, 0, Used::default()));
    assert_eq!(store.conn().query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), VERSION);
}

#[test]
fn a_queue_is_private_to_its_user_unless_the_machine_shares_it() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    let parent = tempfile::tempdir().unwrap();
    let private = parent.path().join("mine");
    Store::open(&private).unwrap();
    assert_eq!((mode(&private), mode(&private.join(FILE))), (0o700, 0o600));
    // A directory the administrator laid out for a group: what goes in its parts is the group's.
    let shared = parent.path().join("everyones");
    crate::authority::lay_out(&shared);
    let store = Store::open(&shared).unwrap();
    event(store.conn(), "r", "written", serde_json::Value::Null).unwrap();
    let ledger = shared.join(crate::authority::LEDGER_DIR);
    assert_eq!((mode(&shared), mode(&ledger)), (0o755, 0o2770), "the administrator's permissions are left as they are");
    assert!(ledger.join(FILE).is_file() && !shared.join(FILE).exists(), "nothing is made in the directory itself");
    // A ledger file that is also another file's name is somebody's file put there: it is not opened.
    drop(store);
    let (wal, theirs) = (ledger.join(format!("{FILE}-wal")), parent.path().join("theirs"));
    let _ = std::fs::remove_file(&wal);
    std::fs::write(&theirs, "untouched").unwrap();
    std::fs::hard_link(&theirs, &wal).unwrap();
    assert!(Store::open(&shared).err().unwrap().contains("not a file with one name"));
    assert!(Store::read_only(&shared).err().unwrap().contains("not a file with one name"));
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "untouched");
    std::fs::remove_file(&wal).unwrap();
    let again = Store::open(&shared).unwrap();
    event(again.conn(), "r", "written again", serde_json::Value::Null).unwrap();
    for entry in std::fs::read_dir(&ledger).unwrap().flatten() {
        // The ledger and the journal files SQLite keeps beside it: another user must write all of them.
        assert_eq!(mode(&entry.path()) & 0o660, 0o660, "{}", entry.path().display());
    }
    drop(again);
    // Every user makes things in the areas; what a run writes is its user's, for the others to read.
    let modes = crate::sys::modes(&shared);
    let (area, run) = (shared.join("logs").join("ab"), shared.join("logs").join("ab").join("abcd"));
    let made = crate::sys::make_dirs(&shared, &area, modes.area).unwrap();
    made.own("abcd", modes.run).unwrap();
    let mine = made.own("abcd", modes.run).unwrap();
    assert_eq!((mode(&shared.join("logs")), mode(&area), mode(&run)), (0o3770, 0o3770, 0o2750), "every level, whatever the umask");
    drop(mine.append("0.log", modes.file).unwrap());
    mine.write("summary.json", modes.file, b"{}").unwrap();
    assert_eq!((mode(&run.join("0.log")), mode(&run.join("summary.json"))), (0o640, 0o640));
    assert!(crate::sys::make_dirs(&shared, parent.path(), 0o700).is_err(), "only inside the queue");
}

#[test]
fn nothing_is_written_through_a_link_left_in_the_queue() {
    let parent = tempfile::tempdir().unwrap();
    let (queue, elsewhere) = (parent.path().join("queue"), parent.path().join("elsewhere"));
    std::fs::create_dir_all(queue.join("logs")).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    let victim = elsewhere.join("victim");
    std::fs::write(&victim, "untouched").unwrap();
    std::fs::create_dir(elsewhere.join("ab12")).unwrap();
    let logs = crate::sys::Dir::open(&queue.join("logs")).unwrap();
    let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, queue.join("logs").join(name)).unwrap();
    // A file that exists, a file that does not, and a directory: none is reached through the link.
    link(&victim, "a.log");
    link(&victim, "summary.json");
    link(&elsewhere.join("made"), "b.log");
    link(&elsewhere, "run");
    link(&elsewhere, "ab");
    assert!(logs.append("a.log", 0o600).is_err());
    assert!(logs.write("summary.json", 0o600, b"replaced").is_err());
    assert!(logs.write("b.log", 0o600, b"made").is_err());
    assert!(logs.read("a.log").is_err());
    assert!(logs.own("run", 0o700).is_err() && logs.enter("run").is_err());
    assert!(crate::sys::make_dirs(&queue, &queue.join("logs").join("ab").join("abcd"), 0o700).is_err());
    assert!(crate::sys::append_to(&queue.join("logs").join("a.log"), 0o600).is_err());
    // Nor is anything removed on the other side: the log of run `ab12` is not `elsewhere/ab12`.
    assert!(!crate::logs::remove(&queue, "ab12"), "what is in the way is not removed through, and is said");
    logs.remove_tree("ab").unwrap();
    logs.remove_tree("run").unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
    let left: Vec<_> = std::fs::read_dir(&elsewhere).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert_eq!(left.len(), 2, "nothing was made or removed on the other side: {left:?}");
    // And the ledger is the file in the directory, not what a link there points to.
    let real = parent.path().join("real");
    drop(Store::open(&real).unwrap());
    let posing = parent.path().join("posing");
    std::fs::create_dir(&posing).unwrap();
    std::os::unix::fs::symlink(real.join(FILE), posing.join(FILE)).unwrap();
    assert!(Store::open(&posing).is_err() && Store::read_only(&posing).is_err());
}

#[test]
fn what_another_user_planted_in_the_ledger_does_not_run() {
    let dir = tempfile::tempdir().unwrap();
    drop(Store::open(dir.path()).unwrap());
    // The file is the group's to write in a shared queue: a trigger or a view left in it is not FORJEN's.
    let planted = Connection::open(dir.path().join(FILE)).unwrap();
    planted
        .execute_batch(
            "CREATE TRIGGER planted AFTER INSERT ON events BEGIN DELETE FROM events; END;
             CREATE VIEW posing AS SELECT * FROM events;",
        )
        .unwrap();
    drop(planted);
    let store = Store::open(dir.path()).unwrap();
    event(store.conn(), "r", "first", serde_json::Value::Null).unwrap();
    event(store.conn(), "r", "second", serde_json::Value::Null).unwrap();
    let count: i64 = store.conn().query_row("SELECT count(*) FROM events", [], |row| row.get(0)).unwrap();
    assert_eq!(count, 2, "the trigger did not run");
    assert!(store.conn().query_row("SELECT count(*) FROM posing", [], |row| row.get::<_, i64>(0)).is_err(), "nor is the view read");
    let reader = Store::read_only(dir.path()).unwrap().unwrap();
    assert!(reader.conn().query_row("SELECT count(*) FROM posing", [], |row| row.get::<_, i64>(0)).is_err());
}

#[test]
fn a_queue_belongs_to_one_machine() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let conn = store.conn();
    bind_machine(conn, "").unwrap();
    assert_eq!(meta(conn, "machine"), None, "a machine without a name is not written down");
    bind_machine(conn, "machine-a").unwrap();
    bind_machine(conn, "machine-a").unwrap();
    bind_machine(conn, "").unwrap();
    // With nothing open the directory was moved or restored: it is this machine's from now on.
    bind_machine(conn, "machine-b").unwrap();
    assert_eq!(incidents(conn, "kind = 'queue-moved'", &[]).unwrap().len(), 1);
    // With a run open, the other machine may well be running it right now.
    insert(conn, &RunRow::new("r1", "machine-b", "build", "heavy")).unwrap();
    let refused = bind_machine(conn, "machine-c").unwrap_err();
    assert!(refused.contains("another machine") && refused.contains("1 run(s) open") && refused.contains("--adopt"), "{refused}");
    assert_eq!(meta(conn, "machine").as_deref(), Some("machine-b"));
    // An operator who knows it is gone takes the queue over, and its runs are closed as what they are.
    assert_eq!(adopt_machine(conn, "machine-c").unwrap(), 1);
    assert_eq!(get(conn, "r1").unwrap().unwrap().view.state, RunState::Abandoned);
    assert_eq!(adopt_machine(conn, "machine-c").unwrap(), 0, "nothing to take over twice");
    bind_machine(conn, "machine-c").unwrap();
}

#[test]
fn a_wait_for_room_a_preparation_and_a_run_are_three_spans() {
    let mut view = row("t1").view;
    (view.requested, view.admitted, view.started, view.ended) = (100.0, Some(130.0), Some(145.0), Some(200.0));
    timing(&mut view);
    assert_eq!((view.queue_seconds, view.setup_seconds, view.run_seconds), (30.0, 15.0, 55.0));

    let mut never = row("t2").view;
    (never.requested, never.ended) = (100.0, Some(160.0));
    timing(&mut never);
    assert_eq!((never.queue_seconds, never.setup_seconds), (60.0, 0.0), "given up while waiting: all of it was the wait");

    let mut reported = row("t3").view;
    (reported.kind, reported.requested, reported.ended) = (RunKind::Observed, 100.0, Some(5000.0));
    timing(&mut reported);
    assert_eq!(reported.queue_seconds, 0.0, "another system said nothing of a wait: its span is not one");
}
