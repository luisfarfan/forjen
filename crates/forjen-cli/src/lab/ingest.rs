//! `forjen lab ingest`: the transcripts agents write anyway, read into sessions once each, within a
//! budget of files and bytes. Collectors keep numbers and the shapes of commands; what is kept is still
//! passed through the redaction of the engine, in case a shape ever held a value.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use forjen_contract::exit;
use forjen_contract::lab::Session;
use forjen_lab::collect::{self, Context};

pub struct Args {
    pub sources: Vec<String>,
    pub since_days: f64,
    pub max_files: usize,
    pub max_bytes: u64,
    pub claude_dir: PathBuf,
    pub codex_dir: PathBuf,
    pub skill_log: Option<PathBuf>,
    pub keep_days: f64,
    /// Read again every transcript in the window, those taken for processed included.
    pub recover: bool,
}

/// Where a file was when it was read: a file that has not changed is not read again.
type Seen = BTreeMap<String, (u64, u64)>;

struct Found {
    path: PathBuf,
    source: &'static str,
    len: u64,
    modified: u64,
}

fn files(dir: &Path, depth: usize, keep: &dyn Fn(&str) -> bool, source: &'static str, out: &mut Vec<Found>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() && depth > 0 {
            files(&path, depth - 1, keep, source, out);
        } else if meta.is_file() && keep(&entry.file_name().to_string_lossy()) {
            let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            out.push(Found { path, source, len: meta.len(), modified });
        }
    }
}

/// The transcripts of the sources asked for, the newest first.
fn transcripts(args: &Args) -> Vec<Found> {
    let mut out = Vec::new();
    if args.sources.iter().any(|s| s == "claude") {
        // ~/.claude/projects/<project>/<session>.jsonl: the sessions themselves, not their subagents'.
        files(&args.claude_dir.join("projects"), 1, &|name| name.ends_with(".jsonl"), collect::claude::SOURCE, &mut out);
    }
    if args.sources.iter().any(|s| s == "codex") {
        // ~/.codex/sessions/YYYY/MM/DD/rollout-….jsonl
        files(
            &args.codex_dir.join("sessions"),
            3,
            &|name| name.starts_with("rollout-") && name.ends_with(".jsonl"),
            collect::codex::SOURCE,
            &mut out,
        );
    }
    let since = forjen_engine::sys::now() - args.since_days * 86_400.0;
    out.retain(|f| f.modified as f64 >= since);
    out.sort_by_key(|f| std::cmp::Reverse(f.modified));
    out
}

/// The repository a working directory belongs to: the name of the directory that holds its git data,
/// the same from each worktree. Outside every repository (a home directory, a directory that is gone
/// with no repository above it): none, rather than a name that may be a person's.
pub(super) fn repository(cwd: &str) -> String {
    let start = Path::new(cwd);
    for dir in start.ancestors() {
        let git = dir.join(".git");
        if git.is_dir() {
            return name(dir);
        }
        if let Ok(text) = std::fs::read_to_string(&git) {
            // A worktree: `gitdir: /repo/.git/worktrees/<name>`.
            let gitdir = text.trim().trim_start_matches("gitdir:").trim().to_string();
            let main = Path::new(&gitdir).ancestors().find(|p| p.file_name().is_some_and(|n| n == ".git")).and_then(Path::parent).map(name);
            return main.unwrap_or_else(|| name(dir));
        }
    }
    String::new()
}

fn name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

struct Tally {
    read: usize,
    unchanged: usize,
    left: usize,
    bytes: u64,
    sessions: usize,
    unreadable: usize,
    /// Sessions placed by what was recorded as they started, and by git once their directory was gone.
    recorded: usize,
    reflog: usize,
    /// Sessions left out because where they belong could not be told, by reason.
    unknown: BTreeMap<String, usize>,
}

impl Tally {
    fn count(&mut self, session: &Session) {
        self.sessions += 1;
        match session.placement {
            Some(forjen_contract::lab::Placement::Recorded) => self.recorded += 1,
            Some(forjen_contract::lab::Placement::Reflog) => self.reflog += 1,
            None => {}
        }
    }
}

/// Whether a session read is this organization's.
enum Belongs {
    Yes,
    /// Another organization's, or none's while one is active.
    No,
    /// Its directory is gone and nothing verifiable says where it belonged.
    Unknown(&'static str),
}

/// A repository of the active organization's fleet, found from the harness root above the current directory.
struct Member {
    git_dir: PathBuf,
    repo: String,
    identity: String,
}

/// How long before a session its branch may have been created and still be the one it worked on.
const BRANCH_BEFORE: f64 = 14.0 * 86_400.0;
/// Clocks and hooks run a little apart: a branch created just after the first record still counts.
const BRANCH_AFTER: f64 = 300.0;

/// The repositories of the fleet of the organization active now, whose profiles name it. Empty without an
/// organization, a harness root above the current directory naming it, or a fleet.
fn fleet_members() -> Vec<Member> {
    let Some(org) = crate::context::organization() else { return Vec::new() };
    let Some(root) = super::harness_root() else { return Vec::new() };
    let Ok((fleet, root)) = crate::fleet::manifest(&root.join("fleet.toml")) else { return Vec::new() };
    fleet
        .repos
        .iter()
        .filter_map(|entry| {
            let dir = root.join(&entry.path).canonicalize().ok()?;
            let ctx = crate::context::Ctx::locate(&dir).ok()?;
            if crate::context::profile_org(&ctx).as_deref() != Some(org) {
                return None;
            }
            let identity = match crate::organization::identity::of(&dir) {
                crate::organization::identity::Identity::Known(id) => id,
                crate::organization::identity::Identity::Unable(_) => String::new(),
            };
            Some(Member { git_dir: dir.join(".git"), repo: name(&dir), identity })
        })
        .filter(|m| m.git_dir.is_dir())
        .collect()
}

/// What git's reflog says of a branch in a repository: when each entry was written, the first being its
/// creation, and whether it was created by cloning. None when git keeps no reflog of it there (never created,
/// deleted, or a name that is not a plain branch).
struct Reflog {
    times: Vec<f64>,
    cloned: bool,
}

fn reflog(git_dir: &Path, branch: &str) -> Option<Reflog> {
    let plain = !branch.is_empty() && branch.split('/').all(|part| !part.is_empty() && part != "." && part != "..") && !branch.contains('\\');
    if !plain {
        return None;
    }
    let text = forjen_static::safe::read_text(&git_dir.join("logs/refs/heads"), branch, forjen_static::safe::MAX_FILE_BYTES)?;
    // `<old> <new> <name> <email> <seconds> <zone>\t<message>`
    let entry = |line: &str| -> Option<(f64, bool)> {
        let (head, message) = line.split_once('\t').unwrap_or((line, ""));
        let mut fields = head.rsplitn(3, ' ');
        let _zone = fields.next()?;
        Some((fields.next()?.parse().ok()?, message.starts_with("clone:")))
    };
    let entries: Vec<(f64, bool)> = text.lines().filter_map(entry).collect();
    let cloned = entries.first()?.1;
    Some(Reflog { times: entries.into_iter().map(|(at, _)| at).collect(), cloned })
}

/// Branches every clone has: their name says nothing of which repository a session worked in.
const LONG_LIVED: [&str; 5] = ["HEAD", "main", "master", "develop", "trunk"];
/// How long before a session's first record git may have last written its branch and still count as
/// working on it then (a worktree is made just before its session starts).
const ACTIVE_BEFORE: f64 = 3_600.0;

/// Where a session whose directory is gone belonged, by git, in exactly one member:
/// - its branch is not a long-lived one, and no other member has it at all;
/// - it was created there, not by cloning, from `BRANCH_BEFORE` before the session started to
///   `BRANCH_AFTER` after;
/// - git wrote it while the session ran (from `ACTIVE_BEFORE` before it started to `BRANCH_AFTER` after it
///   ended).
fn by_reflog<'a>(members: &'a [Member], branch: &str, started: f64, ended: f64) -> Result<&'a Member, &'static str> {
    if branch.is_empty() || LONG_LIVED.contains(&branch) {
        return Err("no branch of its own recorded");
    }
    if members.is_empty() {
        return Err(NO_FLEET);
    }
    let found: Vec<(&Member, Reflog)> = members.iter().filter_map(|m| Some((m, reflog(&m.git_dir, branch)?))).collect();
    let (member, log) = match found.as_slice() {
        [] => return Err("branch not in any repository of the fleet"),
        [one] => one,
        _ => return Err("branch in several repositories"),
    };
    let created = log.times.first().copied().unwrap_or(f64::MIN);
    if log.cloned || !(started - BRANCH_BEFORE..=started + BRANCH_AFTER).contains(&created) {
        return Err("branch created outside the session's time");
    }
    if !log.times.iter().any(|at| (started - ACTIVE_BEFORE..=ended + BRANCH_AFTER).contains(at)) {
        return Err("branch not written while the session ran");
    }
    Ok(member)
}

/// Said when no fleet was found: not about the session, so it is asked again once there is one.
const NO_FLEET: &str = "no fleet to look in";

/// With an organization active, a session of another organization's repository, or one that recorded no
/// repository at all, is not this organization's. With none active, a session of a repository whose profile
/// names an organization belongs to that one's lab. A session is placed by the organization its
/// repository's profile named as it started, when that was recorded; else, while its directory exists, by
/// that directory's repository. Once the directory is gone, with an organization active: a session another
/// lab recorded is that one's, and the rest are placed by git or left unknown, never by a path or a name
/// alone. With none active, a gone directory is placed by the repository that contains its path, as before
/// sessions were recorded.
struct Placer {
    members: std::cell::OnceCell<Vec<Member>>,
    verdicts: RefCell<BTreeMap<String, Belongs>>,
}

impl Placer {
    fn place(&self, seen: &collect::Where) -> Option<collect::Placed> {
        let active = crate::context::organization().unwrap_or_default();
        if let Some(place) = super::available::recorded_place(seen.session) {
            let belongs = if place.org == active { Belongs::Yes } else { Belongs::No };
            self.verdicts.borrow_mut().insert(seen.session.to_string(), belongs);
            let placement = Some(forjen_contract::lab::Placement::Recorded);
            return Some(collect::Placed { repo: place.repo, identity: place.identity, placement });
        }
        if seen.cwd.is_empty() {
            let belongs = if active.is_empty() { Belongs::Yes } else { Belongs::No };
            self.verdicts.borrow_mut().insert(seen.session.to_string(), belongs);
            return None;
        }
        if Path::new(seen.cwd).is_dir() || active.is_empty() {
            let place = super::available::place_of(seen.cwd);
            let named = crate::context::Ctx::locate(Path::new(seen.cwd)).ok().and_then(|ctx| crate::context::profile_org(&ctx));
            let belongs = if named.as_deref().unwrap_or_default() == active { Belongs::Yes } else { Belongs::No };
            self.verdicts.borrow_mut().insert(seen.session.to_string(), belongs);
            return Some(collect::Placed { repo: place.repo, identity: place.identity, placement: None });
        }
        if super::available::recorded_elsewhere(seen.session) {
            self.verdicts.borrow_mut().insert(seen.session.to_string(), Belongs::No);
            return None;
        }
        let members = self.members.get_or_init(fleet_members);
        match by_reflog(members, seen.branch, seen.started, seen.ended) {
            Ok(member) => {
                self.verdicts.borrow_mut().insert(seen.session.to_string(), Belongs::Yes);
                let placement = Some(forjen_contract::lab::Placement::Reflog);
                Some(collect::Placed { repo: member.repo.clone(), identity: member.identity.clone(), placement })
            }
            Err(why) => {
                self.verdicts.borrow_mut().insert(seen.session.to_string(), Belongs::Unknown(why));
                None
            }
        }
    }

    fn take(&self, session: &str) -> Belongs {
        self.verdicts.borrow_mut().remove(session).unwrap_or(Belongs::No)
    }
}

/// Transcripts left out because where their session belonged could not be told: read again when they
/// change, or with `--recover`, and not taken for processed.
type Unplaced = BTreeMap<String, (u64, u64, String)>;

fn read_all(args: &Args, seen: &mut Seen, unplaced: &mut Unplaced, all: &mut BTreeMap<String, Session>) -> Tally {
    let cache: RefCell<BTreeMap<String, String>> = RefCell::default();
    let repo_of = |cwd: &str| cache.borrow_mut().entry(cwd.to_string()).or_insert_with(|| repository(cwd)).clone();
    let homes = super::available::Homes { claude: args.claude_dir.clone(), codex: args.codex_dir.clone() };
    let looked: RefCell<BTreeMap<(String, String), Option<collect::Available>>> = RefCell::default();
    // What a session had when it started, when that was recorded; otherwise what is there now, inferred.
    let available = |cwd: &str, source: &str, id: &str| {
        if let Some(recorded) = super::available::recorded(&format!("{source}:{id}")) {
            return Some(recorded);
        }
        let key = (cwd.to_string(), source.to_string());
        looked.borrow_mut().entry(key).or_insert_with(|| super::available::skills(cwd, source, &homes)).clone()
    };
    let placer = Placer { members: std::cell::OnceCell::new(), verdicts: RefCell::default() };
    let fleet_now = || !placer.members.get_or_init(fleet_members).is_empty();
    let place = |seen: &collect::Where| placer.place(seen);
    let ctx = Context { repo_of: &repo_of, max_steps: 4000, available: &available, place: &place };
    let machine = forjen_lab::perf::machine(&forjen_engine::sys::hostname());
    let mut redactor = super::redactor();
    let mut tally = Tally { read: 0, unchanged: 0, left: 0, bytes: 0, sessions: 0, unreadable: 0, recorded: 0, reflog: 0, unknown: BTreeMap::new() };
    for found in transcripts(args) {
        let key = collect::digest(&found.path.to_string_lossy());
        if !args.recover && skip_unchanged(&found, &key, seen, unplaced, &fleet_now, &mut tally) {
            continue;
        }
        if tally.read >= args.max_files || tally.bytes + found.len > args.max_bytes {
            tally.left += 1;
            continue;
        }
        tally.read += 1;
        tally.bytes += found.len;
        let Ok(text) = std::fs::read_to_string(&found.path) else {
            tally.unreadable += 1;
            continue;
        };
        let session = if found.source == collect::claude::SOURCE { collect::claude::read(&text, &ctx) } else { collect::codex::read(&text, &ctx) };
        let belongs = session.as_ref().map_or(Belongs::Yes, |s| placer.take(&s.id));
        if !settle(belongs, key, &found, seen, unplaced, &mut tally) {
            continue;
        }
        let session = session.map(|mut s| {
            s.machine.clone_from(&machine);
            s
        });
        match session.and_then(|s| super::clean(s, &mut redactor)) {
            Some(session) => {
                tally.count(&session);
                all.insert(session.id.clone(), session);
            }
            None => tally.unreadable += 1,
        }
    }
    tally
}

/// Whether a transcript is as it was when last read (kept, or left out for a reason that still holds):
/// then it is counted and not read again. Left out for want of a fleet, it is read once there is one.
fn skip_unchanged(found: &Found, key: &str, seen: &Seen, unplaced: &Unplaced, fleet_now: &dyn Fn() -> bool, tally: &mut Tally) -> bool {
    let unchanged = |len: u64, modified: u64| len == found.len && modified == found.modified;
    let known = seen.get(key).is_some_and(|(l, m)| unchanged(*l, *m));
    let left_before = unplaced.get(key).filter(|(l, m, why)| unchanged(*l, *m) && !(why == NO_FLEET && fleet_now())).map(|(.., why)| why.clone());
    if !known && left_before.is_none() {
        return false;
    }
    tally.unchanged += 1;
    if let Some(why) = left_before {
        *tally.unknown.entry(why).or_default() += 1;
    }
    true
}

/// Records what was decided of a transcript just read: unknown ones are left out and not taken for
/// processed; the rest are. True when its session is to be kept.
fn settle(belongs: Belongs, key: String, found: &Found, seen: &mut Seen, unplaced: &mut Unplaced, tally: &mut Tally) -> bool {
    if let Belongs::Unknown(why) = belongs {
        seen.remove(&key);
        unplaced.insert(key, (found.len, found.modified, why.to_string()));
        *tally.unknown.entry(why.to_string()).or_default() += 1;
        return false;
    }
    unplaced.remove(&key);
    seen.insert(key, (found.len, found.modified));
    !matches!(belongs, Belongs::No)
}

/// What folding a log did: the uses added, and the uses left out because they are not this organization's.
struct Folded {
    added: usize,
    left_out: usize,
}

/// With an organization active, an event may only join a session this lab already keeps: a log line holds
/// a repository's name, not its working directory, so whether that repository is the organization's cannot
/// be decided from it, and an event that would start a session of its own is left out.
fn only_this_organizations(events: &mut Vec<collect::events::Event>, sessions: &[Session]) -> usize {
    if crate::context::organization().is_none() {
        return 0;
    }
    let before = events.len();
    events.retain(|event| collect::events::names_a_session(sessions, event));
    before - events.len()
}

/// The uses of skills a log records, added to the sessions they happened in.
fn fold_log(path: &Path, all: &mut BTreeMap<String, Session>) -> Result<Folded, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let known: Vec<String> = crate::pack::list_names()
        .into_iter()
        .flat_map(|pack| crate::pack::local_pack(&pack).ok())
        .flat_map(|files| files.keys().filter_map(|p| p.strip_prefix("skills/")?.strip_suffix("/SKILL.md").map(str::to_string)).collect::<Vec<_>>())
        .collect();
    // The log is written by others: its fields pass the lab's redaction before anything is kept.
    let mut redactor = super::redactor();
    let mut events = collect::events::read(&text, &|name| known.iter().any(|k| k == name));
    for event in &mut events {
        for field in [&mut event.session, &mut event.repo, &mut event.skill, &mut event.version] {
            *field = redactor.line(0, field);
        }
    }
    let mut list: Vec<Session> = std::mem::take(all).into_values().collect();
    let left_out = only_this_organizations(&mut events, &list);
    collect::events::fold(&mut list, &events);
    *all = list.into_iter().map(|s| (s.id.clone(), s)).collect();
    Ok(Folded { added: events.len(), left_out })
}

pub fn run(args: &Args) -> Result<i32, String> {
    let _turn = super::turn()?;
    let index = super::dir().join("ingested.json");
    let mut seen: Seen = super::read_json(&index).unwrap_or_default();
    let unplaced_file = super::dir().join("unplaced.json");
    let mut unplaced: Unplaced = super::read_json(&unplaced_file).unwrap_or_default();
    let mut all = super::sessions();
    let tally = read_all(args, &mut seen, &mut unplaced, &mut all);
    let folded = match &args.skill_log {
        Some(path) => fold_log(path, &mut all)?,
        None => Folded { added: 0, left_out: 0 },
    };
    // Retention: what ended before the window is let go, and so is the memory of the files it came from.
    let horizon = forjen_engine::sys::now() - args.keep_days * 86_400.0;
    let before = all.len();
    all.retain(|_, s| s.ended >= horizon);
    let expired = before - all.len();
    seen.retain(|_, (_, modified)| *modified as f64 >= horizon);
    unplaced.retain(|_, (_, modified, _)| *modified as f64 >= horizon);
    super::available::forget_before(horizon);
    super::save_sessions(&all)?;
    super::write_json(&index, &seen)?;
    super::write_json(&unplaced_file, &unplaced)?;
    let mut log = if folded.added > 0 { format!(" {} use(s) of skills came from the log.", folded.added) } else { String::new() };
    if folded.left_out > 0 {
        log.push_str(&format!(" {} use(s) of skills from the log left out: not this organization's.", folded.left_out));
    }
    if expired > 0 {
        log.push_str(&format!(" {expired} session(s) older than {} day(s) were let go.", args.keep_days));
    }
    println!(
        "Read {} transcript(s) ({:.1} MiB) into {} session(s); {} unchanged since the last time.{log} {} session(s) kept in all.",
        tally.read,
        tally.bytes as f64 / 1_048_576.0,
        tally.sessions,
        tally.unchanged,
        all.len()
    );
    if tally.left > 0 {
        println!(
            "{} transcript(s) were left for the next run: over the budget of {} file(s) or {} MiB.",
            tally.left,
            args.max_files,
            args.max_bytes / 1_048_576
        );
    }
    if tally.recorded + tally.reflog > 0 {
        println!("{} session(s) placed by what was recorded as they started, {} by git once their directory was gone.", tally.recorded, tally.reflog);
    }
    if !tally.unknown.is_empty() {
        let reasons: Vec<String> = tally.unknown.iter().map(|(why, n)| format!("{n} {why}")).collect();
        println!(
            "{} session(s) left out: their directory is gone and nothing verifiable says where they belonged ({}).",
            tally.unknown.values().sum::<usize>(),
            reasons.join(", ")
        );
    }
    if tally.unreadable > 0 {
        println!("{} transcript(s) held no session this FORJEN can read.", tally.unreadable);
    }
    Ok(exit::PASS)
}
