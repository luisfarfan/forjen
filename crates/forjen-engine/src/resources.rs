//! What a run creates outside its own processes: a container, a temporary database, a directory.
//!
//! A run registers each of them with its expected size. From then on it is on the books: it counts
//! against the machine's memory until it is released, it is released when the run ends, and if the run
//! dies it is still there for anyone to see who left it.
//!
//! The engine knows no kind of resource except a temporary directory. Everything else is handled by an
//! adapter the machine's configuration names: three commands that prove ownership, release and measure.
//! Nothing is ever removed unless the adapter proves, now, that the thing carries the token it was
//! registered with. Without that proof the resource stays, marked pending, for a person to decide.

use std::path::{Path, PathBuf};
use std::time::Duration;

use forjen_contract::run::{ResourceView, Used};
use rusqlite::Connection;
use serde::Serialize;

use crate::config::{Adapter, Config};
use crate::store::{self, Store};
use crate::sys::{new_id, now, run_tool};

pub const TEMPDIR: &str = "tempdir";
/// The note of a directory the engine made itself.
const OWN_TEMPDIR: &str = "made by the engine";
const MARKER: &str = ".forjen-owner";
/// The exit code with which a probe says "it no longer exists".
const GONE: i32 = 3;

pub struct Lease {
    pub view: ResourceView,
    /// Carried by the resource itself (a label, a comment, a marker file): the proof of ownership.
    pub token: String,
}

#[derive(Debug, PartialEq)]
pub enum Probe {
    Owned,
    Gone,
    Unproven(String),
}

pub struct Request<'a> {
    pub run: &'a str,
    pub kind: &'a str,
    pub name: &'a str,
    /// What it is expected to need, by dimension: memory of its processes, storage on disk, and
    /// storage in tmpfs (which is memory that cannot be reclaimed until it is deleted).
    pub memory_mb: u64,
    pub disk_mb: u64,
    pub tmpfs_mb: u64,
    pub note: &'a str,
}

impl<'a> Request<'a> {
    /// A resource that reserves nothing: it is on the books, and counted once it is measured.
    pub fn named(run: &'a str, kind: &'a str, name: &'a str) -> Request<'a> {
        Request { run, kind, name, memory_mb: 0, disk_mb: 0, tmpfs_mb: 0, note: "" }
    }
}

fn valid_kind(kind: &str) -> bool {
    !kind.is_empty() && kind.len() <= 32 && kind.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Puts a resource on the books of an open run.
pub fn register(conn: &Connection, request: &Request<'_>) -> Result<Lease, String> {
    if !valid_kind(request.kind) {
        return Err(format!("`{}` is not a resource kind: lowercase letters, digits and dashes", request.kind));
    }
    if request.name.is_empty() || request.name.len() > 300 || request.name.contains('\n') {
        return Err("a resource needs a name of one line".into());
    }
    if request.kind == TEMPDIR && request.note != OWN_TEMPDIR {
        return Err(format!("a `{TEMPDIR}` is created by the engine (`forjen resource tempdir`), not registered"));
    }
    match store::get(conn, request.run)? {
        Some(row) if row.view.ended.is_none() => {}
        Some(_) => return Err(format!("run {} already ended: a resource is registered by the run that creates it", request.run)),
        None => return Err(format!("run {} is not in the ledger", request.run)),
    }
    let view = ResourceView {
        id: new_id(),
        run: request.run.into(),
        kind: request.kind.into(),
        name: request.name.into(),
        state: "held".into(),
        memory_mb: request.memory_mb,
        disk_mb: request.disk_mb,
        tmpfs_mb: request.tmpfs_mb,
        created: now(),
        released: None,
        used: Used::default(),
        note: request.note.into(),
    };
    let token = new_id();
    store::add_resource(conn, &view, &token)?;
    store::event(
        conn,
        request.run,
        "resource",
        serde_json::json!({ "kind": view.kind, "name": view.name, "memory_mb": view.memory_mb, "disk_mb": view.disk_mb, "tmpfs_mb": view.tmpfs_mb }),
    )?;
    Ok(Lease { view, token })
}

/// Creates a private directory for a run and registers it. It is removed when the run ends.
pub fn tempdir(conn: &Connection, home: &Path, run: &str) -> Result<(PathBuf, Lease), String> {
    let leaf = format!("{}-{}", &run[..run.len().min(8)], &new_id()[..8]);
    let dir = home.join("tmp").join(&leaf);
    let failed = |error: std::io::Error| format!("{}: {error}", dir.display());
    // The area is of whoever may use the queue; each run's directory is of its own user alone.
    let area = crate::sys::make_dirs(home, &home.join("tmp"), crate::sys::modes(home).area).map_err(failed)?;
    if !area_is_safe(home, &area) {
        // The run is given this directory by its path. Whoever can write in the queue's directory, or
        // owns the area, can put another directory where that path leads and read what the run writes.
        return Err(format!(
            "{}: a run's temporary files would not be its own here. The directory of a queue is written by its user alone (`chmod go-w {}`), \
             or is laid out for several by the machine's administrator: {}",
            home.join("tmp").display(),
            home.display(),
            crate::authority::layout(home)
        ));
    }
    let mine = area.own(&leaf, 0o700).map_err(failed)?;
    let name = dir.to_string_lossy().into_owned();
    let lease = register(conn, &Request { note: OWN_TEMPDIR, ..Request::named(run, TEMPDIR, &name) });
    let lease = lease.and_then(|lease| mine.write(MARKER, 0o600, lease.token.as_bytes()).map(|()| lease).map_err(|e| e.to_string()));
    match lease {
        Ok(lease) => Ok((dir, lease)),
        Err(error) => {
            let _ = area.remove_tree(&leaf);
            Err(error)
        }
    }
}

/// True when the path to a directory made in the area stays what it is: the queue's directory and
/// the area belong to the administrator or to this user, and in the queue's directory nobody else
/// writes. In the area itself the others may (a shared queue's is sticky): what a user makes there
/// is theirs to move.
fn area_is_safe(home: &Path, area: &crate::sys::Dir) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = crate::sys::effective_uid();
    let kept = |owner: u32| owner == 0 || owner == me;
    area.owner().is_ok_and(kept) && std::fs::symlink_metadata(home).is_ok_and(|queue| kept(queue.uid()) && queue.mode() & 0o022 == 0)
}

fn adapter_env(view: &ResourceView, token: &str) -> Vec<(String, String)> {
    [("FORJEN_RESOURCE_KIND", &view.kind), ("FORJEN_RESOURCE_NAME", &view.name), ("FORJEN_RESOURCE_RUN", &view.run)]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .chain([("FORJEN_RESOURCE_TOKEN".to_string(), token.to_string())])
        .collect()
}

fn limit(adapter: &Adapter) -> Duration {
    Duration::from_secs(adapter.timeout_secs.unwrap_or(30))
}

fn probe_tempdir(home: &Path, view: &ResourceView, token: &str) -> Probe {
    let dir = Path::new(&view.name);
    // Directly inside the engine's own area, by name: a path that climbs out of it is not in it.
    if dir.parent() != Some(&home.join("tmp")) || dir.file_name().is_none() {
        return Probe::Unproven("the directory is outside this engine's own temporary area".into());
    }
    // Down from the queue's directory one name at a time: a link where the directory should be proves nothing.
    let gone = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
    let leaf = dir.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let mine = match crate::sys::Dir::open(home).and_then(|queue| queue.enter("tmp")).and_then(|area| area.enter(leaf)) {
        Ok(mine) => mine,
        Err(error) if gone(&error) => return Probe::Gone,
        Err(_) => return Probe::Unproven("what is there is not a directory of this engine's temporary area".into()),
    };
    let mut found = String::new();
    match mine.read(MARKER).and_then(|mut marker| std::io::Read::read_to_string(&mut marker, &mut found)) {
        Ok(_) if found == token => Probe::Owned,
        _ => Probe::Unproven("the directory does not carry this lease's marker".into()),
    }
}

/// Asks, now, whether the resource exists and is the one that was registered.
pub fn probe(config: &Config, home: &Path, view: &ResourceView, token: &str) -> Probe {
    if view.kind == TEMPDIR {
        return probe_tempdir(home, view, token);
    }
    let Some(adapter) = config.resources.get(&view.kind).filter(|adapter| !adapter.probe.is_empty()) else {
        return Probe::Unproven(format!("no adapter on this machine can prove who owns a `{}`", view.kind));
    };
    match run_tool(&adapter.probe, &adapter_env(view, token), limit(adapter)) {
        Some((0, _)) => Probe::Owned,
        Some((GONE, _)) => Probe::Gone,
        Some((code, _)) => Probe::Unproven(format!("its adapter did not confirm ownership (exit {code})")),
        None => Probe::Unproven("its adapter did not answer".into()),
    }
}

/// What an adapter says a resource occupies: `memory N`, `disk N` and `tmpfs N`, in megabytes, one per
/// line or separated by spaces, with `=` or a space between the two. Each dimension at most once.
/// A figure without its dimension is refused: megabytes of what is the whole question.
pub fn parse_used(text: &str) -> Result<Used, String> {
    let mut used = Used::default();
    let mut words = text.split_whitespace().flat_map(|word| word.splitn(2, '='));
    while let Some(dimension) = words.next() {
        let slot = match dimension {
            "memory" => &mut used.memory_mb,
            "disk" => &mut used.disk_mb,
            "tmpfs" => &mut used.tmpfs_mb,
            other => return Err(format!("`{other}` is not a dimension: a size is `memory N`, `disk N` or `tmpfs N`, in megabytes")),
        };
        let megabytes =
            words.next().and_then(|value| value.parse().ok()).ok_or_else(|| format!("`{dimension}` needs a whole number of megabytes"))?;
        if slot.replace(megabytes).is_some() {
            return Err(format!("`{dimension}` is given twice"));
        }
    }
    Ok(used)
}

fn measured(config: &Config, view: &ResourceView, token: &str) -> Used {
    let Some(adapter) = config.resources.get(&view.kind).filter(|adapter| !adapter.usage.is_empty()) else {
        return Used::default();
    };
    match run_tool(&adapter.usage, &adapter_env(view, token), limit(adapter)) {
        // An answer that cannot be read is no measurement: what was last known stays.
        Some((0, text)) => parse_used(&text).unwrap_or_default(),
        _ => Used::default(),
    }
}

fn remove(config: &Config, home: &Path, view: &ResourceView, token: &str) -> Result<(), String> {
    if view.kind == TEMPDIR {
        // By name inside the engine's own area, entered without following a link: the probe proved that
        // is where it is, and nothing is removed anywhere else.
        let (dir, area) = (Path::new(&view.name), home.join("tmp"));
        let leaf = dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|_| dir.parent() == Some(&area))
            .ok_or("it is outside this engine's own temporary area")?;
        let removed = crate::sys::Dir::open(home).and_then(|queue| queue.enter("tmp")).and_then(|area| area.remove_tree(leaf));
        return removed.map_err(|e| format!("could not be removed: {e}"));
    }
    let adapter = config.resources.get(&view.kind).filter(|adapter| !adapter.release.is_empty()).ok_or("its adapter has no release command")?;
    match run_tool(&adapter.release, &adapter_env(view, token), limit(adapter)) {
        Some((0, _)) => Ok(()),
        Some((code, _)) => Err(format!("its release command failed (exit {code})")),
        None => Err("its release command did not finish".into()),
    }
}

/// Releases one resource if, and only if, its ownership is proven. Returns the state it is left in.
pub fn release(conn: &Connection, config: &Config, home: &Path, view: &ResourceView, token: &str) -> Result<&'static str, String> {
    let (state, usage, note) = match probe(config, home, view, token) {
        Probe::Gone => ("lost", Used::default(), "it was already gone".to_string()),
        Probe::Unproven(why) => ("pending", Used::default(), format!("left untouched: {why}")),
        Probe::Owned => {
            let usage = measured(config, view, token);
            match remove(config, home, view, token) {
                Err(why) => ("pending", usage, why),
                Ok(()) if probe(config, home, view, token) == Probe::Gone => ("released", usage, String::new()),
                Ok(()) => ("pending", usage, "its release command ran and it is still there".to_string()),
            }
        }
    };
    store::set_resource(conn, &view.id, state, state != "pending", usage, &note)?;
    store::event(conn, &view.run, "resource-release", serde_json::json!({ "kind": view.kind, "name": view.name, "state": state, "note": note }))?;
    Ok(state)
}

/// The creator says it removed the resource itself. It is believed only if a probe does not contradict it.
pub fn released_by_owner(conn: &Connection, config: &Config, home: &Path, kind: &str, name: &str) -> Result<&'static str, String> {
    let found = store::resources(conn, "kind = ?1 AND name = ?2 AND released IS NULL", &[&kind, &name])?;
    let Some((view, token)) = found.into_iter().next() else {
        return Err(format!("no {kind} named `{name}` is registered and not released"));
    };
    // Nothing on this machine can look at a kind without an adapter: its creator's word is all there
    // will ever be. Where something can look, "could not look" is not "it is gone".
    let checkable = kind == TEMPDIR || config.resources.get(kind).is_some_and(|adapter| !adapter.probe.is_empty());
    let note = match probe(config, home, &view, &token) {
        Probe::Owned => return Err(format!("the {kind} `{name}` still exists: remove it, or let the run's end release it")),
        Probe::Unproven(why) if checkable => return Err(format!("the {kind} `{name}` is not known to be gone ({why}): it stays on the books")),
        Probe::Unproven(_) => "released by its creator; nothing on this machine could check",
        Probe::Gone => "released by its creator",
    };
    store::set_resource(conn, &view.id, "released", true, Used::default(), note)?;
    Ok("released")
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Released {
    pub released: u32,
    pub pending: u32,
}

fn release_all(store: &Store, config: &Config, home: &Path, leases: Vec<(ResourceView, String)>) -> Released {
    let mut done = Released::default();
    for (view, token) in leases {
        match release(store.conn(), config, home, &view, &token) {
            Ok("pending") | Err(_) => done.pending += 1,
            Ok(_) => done.released += 1,
        }
    }
    done
}

/// Releases what a run still holds. Called when the run ends, by whoever closes it.
pub fn release_for_run(store: &Store, config: &Config, home: &Path, run: &str) -> Released {
    let leases = store::resources(store.conn(), "run = ?1 AND released IS NULL", &[&run]).unwrap_or_default();
    release_all(store, config, home, leases)
}

/// Releases what runs that ended more than `settled` seconds ago left behind, and looks again at what
/// was pending. A run that is ending right now is releasing its own: nobody else steps in yet.
pub fn reconcile(store: &Store, config: &Config, home: &Path, settled: f64) -> Released {
    let condition = "released IS NULL AND run IN (SELECT id FROM runs WHERE ended IS NOT NULL AND ended <= ?1)";
    let leases = store::resources(store.conn(), condition, &[&(now() - settled)]).unwrap_or_default();
    release_all(store, config, home, leases)
}

/// Something of a kind this machine has an adapter for, that exists and that no run registered.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Unowned {
    pub kind: String,
    pub name: String,
    /// What it occupies, by dimension, as its adapter lists it. Empty when the adapter gave no size.
    #[serde(skip_serializing_if = "Used::is_empty")]
    pub used: Used,
}

/// What exists on the machine that nobody registered, as the adapters list it. It is never removed:
/// nothing proves whose it is. It is named, with its size, so that a person can decide.
pub fn unowned(conn: &Connection, config: &Config) -> Vec<Unowned> {
    let mut out = Vec::new();
    for (kind, adapter) in config.resources.iter().filter(|(_, adapter)| !adapter.list.is_empty()) {
        let Some((0, text)) = run_tool(&adapter.list, &[], limit(adapter)) else { continue };
        let known: Vec<String> =
            store::resources(conn, "kind = ?1 AND released IS NULL", &[kind]).unwrap_or_default().into_iter().map(|(view, _)| view.name).collect();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let (name, size) = line.split_once('\t').unwrap_or((line, ""));
            if !known.iter().any(|registered| registered == name.trim()) {
                out.push(Unowned { kind: kind.clone(), name: name.trim().to_string(), used: parse_used(size).unwrap_or_default() });
            }
        }
    }
    out
}

/// How long a run has been over before others release what it left.
const SETTLED: f64 = 60.0;
const SWEEP_EVERY: f64 = 60.0;

/// The sweep of the machine, at most once a minute, from whichever supervisor notices it is due:
/// what ended runs left is released where ownership is proven, and what nobody registered is put on
/// record the first time it is seen.
pub fn sweep_when_due(store: &Store, config: &Config, home: &Path) {
    let conn = store.conn();
    if !store::claim_due(conn, "swept_at", SWEEP_EVERY) {
        return;
    }
    reconcile(store, config, home, SETTLED);
    for found in unowned(conn, config) {
        let detail = serde_json::json!({ "kind": found.kind, "name": found.name, "used": found.used });
        let seen = store::incidents(conn, "kind = 'unowned-resource' AND detail = ?1", &[&detail.to_string()]).is_ok_and(|known| !known.is_empty());
        if !seen {
            let _ = store::incident(conn, None, "unowned-resource", detail);
        }
    }
}

/// Measures what the resources of a running run occupy, where their adapter can tell.
pub fn measure(store: &Store, config: &Config, run: &str) {
    for (view, token) in store::resources(store.conn(), "run = ?1 AND released IS NULL", &[&run]).unwrap_or_default() {
        let usage = measured(config, &view, &token);
        if !usage.is_empty() {
            let _ = store::set_resource(store.conn(), &view.id, &view.state, false, usage, &view.note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RunRow;
    use forjen_contract::run::RunState;

    fn setup() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path()).unwrap();
        store::insert(store.conn(), &RunRow::new("run1", "h", "suite", "heavy")).unwrap();
        (home, store)
    }

    fn end(store: &Store, run: &str) {
        let ending = store::Ending { state: RunState::Failed, class: None, exit_code: Some(1), signal: None, reason: "" };
        store::finish(store.conn(), run, &ending).unwrap();
    }

    /// An adapter for "boxes": files in `dir` whose content is the token of whoever owns them.
    fn boxes(dir: &Path) -> Config {
        let sh = |script: String| vec!["/bin/sh".to_string(), "-c".to_string(), script];
        let file = format!("{}/$FORJEN_RESOURCE_NAME", dir.display());
        let adapter = Adapter {
            probe: sh(format!("[ -e {file} ] || exit 3; [ \"$(cat {file})\" = \"$FORJEN_RESOURCE_TOKEN\" ]")),
            release: sh(format!("rm {file}")),
            usage: sh("echo memory 300; echo tmpfs=20".into()),
            list: sh(format!("for f in {}/*; do [ -e \"$f\" ] && printf '%s\\tdisk=7\\n' \"$(basename \"$f\")\"; done; true", dir.display())),
            timeout_secs: Some(5),
        };
        Config { resources: [("box".to_string(), adapter)].into(), ..Config::default() }
    }

    fn state(store: &Store, kind: &str) -> (String, Option<u64>, String) {
        let (view, _) = store::resources(store.conn(), "kind = ?1", &[&kind]).unwrap().remove(0);
        (view.state, view.used.memory_mb, view.note)
    }

    #[test]
    fn a_size_says_what_it_is_a_size_of() {
        let all = Used { memory_mb: Some(300), disk_mb: Some(12), tmpfs_mb: Some(0) };
        assert_eq!(parse_used("memory 300\ndisk 12\ntmpfs 0\n"), Ok(all));
        assert_eq!(parse_used("disk=12 memory=300 tmpfs=0"), Ok(all));
        assert_eq!(parse_used(""), Ok(Used::default()));
        assert_eq!(parse_used("tmpfs 5").unwrap(), Used { tmpfs_mb: Some(5), ..Used::default() });
        // The answer of the first version: megabytes of nobody knows what.
        assert!(parse_used("300").unwrap_err().contains("not a dimension"));
        assert!(parse_used("memory").unwrap_err().contains("whole number"));
        assert!(parse_used("memory 1.5").unwrap_err().contains("whole number"));
        assert!(parse_used("disk 1 disk 2").unwrap_err().contains("twice"));
        assert!(parse_used("swap 4").unwrap_err().contains("not a dimension"));
    }

    #[test]
    fn a_temporary_directory_is_private_registered_and_removed_with_its_run() {
        use std::os::unix::fs::PermissionsExt;
        let (home, store) = setup();
        let (dir, _) = tempdir(store.conn(), home.path(), "run1").unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::write(dir.join("scratch.db"), "data").unwrap();
        end(&store, "run1");
        assert_eq!(release_for_run(&store, &Config::default(), home.path(), "run1"), Released { released: 1, pending: 0 });
        assert!(!dir.exists());
        assert_eq!(state(&store, TEMPDIR).0, "released");
    }

    #[test]
    fn a_temporary_directory_is_made_only_where_its_path_stays_the_runs_own() {
        use std::os::unix::fs::PermissionsExt;
        let (home, store) = setup();
        let allow = |mode: u32| std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        // Whoever else writes in the queue's directory can put another `tmp` where the run's path leads.
        allow(0o770);
        assert!(tempdir(store.conn(), home.path(), "run1").err().unwrap().contains("would not be its own"));
        allow(0o700);
        let (dir, lease) = tempdir(store.conn(), home.path(), "run1").unwrap();
        assert!(matches!(probe_tempdir(home.path(), &lease.view, &lease.token), Probe::Owned));
        // A link left where the directory was proves nothing, whatever it points to carries.
        let moved = home.path().join("moved");
        std::fs::rename(&dir, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &dir).unwrap();
        assert!(matches!(probe_tempdir(home.path(), &lease.view, &lease.token), Probe::Unproven(_)));
        end(&store, "run1");
        assert_eq!(release_for_run(&store, &Config::default(), home.path(), "run1"), Released { released: 0, pending: 1 });
        assert!(moved.join(MARKER).is_file(), "nothing is removed through the link");
        std::fs::remove_file(&dir).unwrap();
        assert!(matches!(probe_tempdir(home.path(), &lease.view, &lease.token), Probe::Gone));
    }

    #[test]
    fn what_carries_the_token_is_released_and_measured() {
        let (home, store) = setup();
        let dir = tempfile::tempdir().unwrap();
        let config = boxes(dir.path());
        let lease = register(store.conn(), &Request { memory_mb: 512, ..Request::named("run1", "box", "mine") }).unwrap();
        std::fs::write(dir.path().join("mine"), &lease.token).unwrap();
        measure(&store, &config, "run1");
        assert_eq!(state(&store, "box"), ("held".into(), Some(300), String::new()));
        assert_eq!(release_for_run(&store, &config, home.path(), "run1"), Released { released: 1, pending: 0 });
        assert!(!dir.path().join("mine").exists());
        assert_eq!(state(&store, "box").0, "released");
    }

    #[test]
    fn what_does_not_prove_its_owner_is_never_removed() {
        let (home, store) = setup();
        let dir = tempfile::tempdir().unwrap();
        let config = boxes(dir.path());
        // Someone else's box with the same name: the token inside is not ours.
        register(store.conn(), &Request::named("run1", "box", "shared")).unwrap();
        std::fs::write(dir.path().join("shared"), "another-owner").unwrap();
        // A kind this machine has no adapter for.
        register(store.conn(), &Request::named("run1", "cluster", "prod")).unwrap();
        // A directory that lost its marker.
        let (tmp, _) = tempdir(store.conn(), home.path(), "run1").unwrap();
        std::fs::remove_file(tmp.join(MARKER)).unwrap();
        end(&store, "run1");
        assert_eq!(release_for_run(&store, &config, home.path(), "run1"), Released { released: 0, pending: 3 });
        assert!(dir.path().join("shared").exists() && tmp.exists(), "nothing unproven was touched");
        assert!(state(&store, "box").2.contains("did not confirm ownership"));
        assert!(state(&store, "cluster").2.contains("no adapter"));
        assert!(state(&store, TEMPDIR).2.contains("marker"));
        // Looking again later changes nothing either, and a pending resource that went away is noticed.
        std::fs::remove_file(dir.path().join("shared")).unwrap();
        assert_eq!(reconcile(&store, &config, home.path(), 0.0), Released { released: 1, pending: 2 });
        assert_eq!(state(&store, "box").0, "lost");
    }

    #[test]
    fn a_resource_belongs_to_an_open_run_and_its_creator_may_release_it() {
        let (home, store) = setup();
        let dir = tempfile::tempdir().unwrap();
        let config = boxes(dir.path());
        let ask = |run: &'static str, kind: &'static str, name: &'static str| Request::named(run, kind, name);
        assert!(register(store.conn(), &ask("nope", "box", "a")).err().unwrap().contains("not in the ledger"));
        assert!(register(store.conn(), &ask("run1", "Box!", "a")).err().unwrap().contains("not a resource kind"));
        let lease = register(store.conn(), &ask("run1", "box", "a")).unwrap();
        std::fs::write(dir.path().join("a"), &lease.token).unwrap();
        assert!(released_by_owner(store.conn(), &config, home.path(), "box", "a").unwrap_err().contains("still exists"));
        std::fs::remove_file(dir.path().join("a")).unwrap();
        assert_eq!(released_by_owner(store.conn(), &config, home.path(), "box", "a").unwrap(), "released");
        assert!(released_by_owner(store.conn(), &config, home.path(), "box", "a").is_err());
        // An adapter that cannot look right now (its service is down) has not seen the thing gone.
        register(store.conn(), &ask("run1", "box", "c")).unwrap();
        let mut down = boxes(dir.path());
        down.resources.get_mut("box").unwrap().probe = vec!["/bin/sh".into(), "-c".into(), "exit 1".into()];
        let refused = released_by_owner(store.conn(), &down, home.path(), "box", "c").unwrap_err();
        assert!(refused.contains("not known to be gone"), "{refused}");
        assert_eq!(state(&store, "box").0, "released", "the first one");
        assert_eq!(store::resources(store.conn(), "name = 'c' AND released IS NULL", &[]).unwrap().len(), 1, "still on the books");
        // A kind nothing here can look at: its creator's word is all there is, and the record says so.
        register(store.conn(), &ask("run1", "cluster", "k")).unwrap();
        assert_eq!(released_by_owner(store.conn(), &config, home.path(), "cluster", "k").unwrap(), "released");
        assert!(state(&store, "cluster").2.contains("nothing on this machine could check"));
        end(&store, "run1");
        assert!(register(store.conn(), &ask("run1", "box", "b")).err().unwrap().contains("already ended"));
    }

    #[test]
    fn only_the_engine_makes_a_temporary_directory_and_only_inside_its_own_area() {
        let (home, store) = setup();
        let victim = home.path().join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        // Registered by hand it would be removed with the run, wherever its name points.
        let outside = home.path().join("tmp").join("..").join("victim");
        let by_hand = Request::named("run1", TEMPDIR, outside.to_str().unwrap());
        assert!(register(store.conn(), &by_hand).err().unwrap().contains("created by the engine"));
        // And a record that says so anyway proves nothing: the path is not a directory of the area.
        std::fs::write(victim.join(MARKER), "token").unwrap();
        let view = |name: &Path| ResourceView {
            id: "r".into(),
            run: "run1".into(),
            kind: TEMPDIR.into(),
            name: name.to_string_lossy().into_owned(),
            state: "held".into(),
            memory_mb: 0,
            disk_mb: 0,
            tmpfs_mb: 0,
            created: 0.0,
            released: None,
            used: Used::default(),
            note: String::new(),
        };
        for name in [outside.clone(), home.path().join("tmp"), home.path().join("tmp").join("a").join("b")] {
            assert!(matches!(probe_tempdir(home.path(), &view(&name), "token"), Probe::Unproven(_)), "{}", name.display());
        }
        assert!(victim.join(MARKER).is_file());
    }

    #[test]
    fn what_nobody_registered_is_named_with_its_size_and_left_alone() {
        let (home, store) = setup();
        let dir = tempfile::tempdir().unwrap();
        let config = boxes(dir.path());
        let lease = register(store.conn(), &Request { memory_mb: 512, ..Request::named("run1", "box", "mine") }).unwrap();
        std::fs::write(dir.path().join("mine"), &lease.token).unwrap();
        std::fs::write(dir.path().join("someone-elses"), "another token").unwrap();
        let stranger = Unowned { kind: "box".into(), name: "someone-elses".into(), used: Used { disk_mb: Some(7), ..Used::default() } };
        assert_eq!(unowned(store.conn(), &config), std::slice::from_ref(&stranger));
        // The sweep records it once, and releases nothing of a run that only just ended.
        end(&store, "run1");
        sweep_when_due(&store, &config, home.path());
        store::set_meta(store.conn(), "swept_at", "0").unwrap();
        sweep_when_due(&store, &config, home.path());
        let incidents = store::incidents(store.conn(), "kind = 'unowned-resource'", &[]).unwrap();
        assert_eq!(incidents.len(), 1, "{incidents:?}");
        assert_eq!(incidents[0].detail["name"], "someone-elses");
        assert!(
            dir.path().join("someone-elses").exists() && dir.path().join("mine").exists(),
            "the run ended a moment ago: its own closer releases it"
        );
        // Once the run has been over for a while, anyone's sweep releases what it left.
        store.conn().execute("UPDATE runs SET ended = ended - 120 WHERE id = 'run1'", []).unwrap();
        store::set_meta(store.conn(), "swept_at", "0").unwrap();
        sweep_when_due(&store, &config, home.path());
        assert!(!dir.path().join("mine").exists());
        assert!(dir.path().join("someone-elses").exists(), "what is not proven to be ours is never removed");
        assert_eq!(unowned(store.conn(), &config), [stranger]);
    }
}
