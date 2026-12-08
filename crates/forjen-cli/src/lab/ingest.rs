//! `forjen lab ingest`: the transcripts agents write anyway, read into sessions once each, within a
//! budget of files and bytes. Collectors keep numbers and the shapes of commands; what is kept is still
//! passed through the redaction of the engine, in case a shape ever held a value.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use forjen_contract::exit;
use forjen_contract::lab::Session;
use forjen_engine::redact::Redactor;
use forjen_lab::collect::{self, Context};

pub struct Args {
    pub sources: Vec<String>,
    pub since_days: f64,
    pub max_files: usize,
    pub max_bytes: u64,
    pub claude_dir: PathBuf,
    pub codex_dir: PathBuf,
    pub skill_log: Option<PathBuf>,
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
fn repository(cwd: &str) -> String {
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

/// A session as it will be kept, redacted; none when redaction would break it.
fn redacted(session: Session, redactor: &mut Redactor) -> Option<Session> {
    let text = serde_json::to_string(&session).ok()?;
    let clean = redactor.line(0, &text);
    if clean == text { Some(session) } else { serde_json::from_str(&clean).ok() }
}

struct Tally {
    read: usize,
    unchanged: usize,
    left: usize,
    bytes: u64,
    sessions: usize,
    unreadable: usize,
}

fn read_all(args: &Args, seen: &mut Seen, all: &mut BTreeMap<String, Session>) -> Tally {
    let cache: RefCell<BTreeMap<String, String>> = RefCell::default();
    let repo_of = |cwd: &str| cache.borrow_mut().entry(cwd.to_string()).or_insert_with(|| repository(cwd)).clone();
    let ctx = Context { repo_of: &repo_of, max_steps: 4000 };
    let mut redactor = Redactor::new(&[], std::env::vars());
    let mut tally = Tally { read: 0, unchanged: 0, left: 0, bytes: 0, sessions: 0, unreadable: 0 };
    for found in transcripts(args) {
        let key = collect::digest(&found.path.to_string_lossy());
        if seen.get(&key) == Some(&(found.len, found.modified)) {
            tally.unchanged += 1;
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
        seen.insert(key, (found.len, found.modified));
        match session.and_then(|s| redacted(s, &mut redactor)) {
            Some(session) => {
                tally.sessions += 1;
                all.insert(session.id.clone(), session);
            }
            None => tally.unreadable += 1,
        }
    }
    tally
}

/// The uses of skills a log records, added to the sessions they happened in.
fn fold_log(path: &Path, all: &mut BTreeMap<String, Session>) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let known: Vec<String> = crate::pack::list_names()
        .into_iter()
        .flat_map(|pack| crate::pack::local_pack(&pack).ok())
        .flat_map(|files| files.keys().filter_map(|p| p.strip_prefix("skills/")?.strip_suffix("/SKILL.md").map(str::to_string)).collect::<Vec<_>>())
        .collect();
    let events = collect::events::read(&text, &|name| known.iter().any(|k| k == name));
    let mut list: Vec<Session> = std::mem::take(all).into_values().collect();
    collect::events::fold(&mut list, &events);
    *all = list.into_iter().map(|s| (s.id.clone(), s)).collect();
    Ok(events.len())
}

pub fn run(args: &Args) -> Result<i32, String> {
    let index = super::dir().join("ingested.json");
    let mut seen: Seen = super::read_json(&index).unwrap_or_default();
    let mut all = super::sessions();
    let tally = read_all(args, &mut seen, &mut all);
    let events = match &args.skill_log {
        Some(path) => fold_log(path, &mut all)?,
        None => 0,
    };
    super::save_sessions(&all)?;
    super::write_json(&index, &seen)?;
    let log = if events > 0 { format!(" {events} use(s) of skills came from the log.") } else { String::new() };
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
    if tally.unreadable > 0 {
        println!("{} transcript(s) held no session this FORJEN can read.", tally.unreadable);
    }
    Ok(exit::PASS)
}
