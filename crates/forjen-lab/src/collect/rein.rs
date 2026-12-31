//! REIN's own records, read as data: the line its gate log appends for each gate (`rein gate`, `rein
//! quick done`, and the gates of `rein ship`), and the state `rein ship` keeps of a change.
//!
//! What is kept: numbers, outcomes, the identifiers REIN gives (a change, a task, a run, a commit) and the
//! shapes of commands. A path becomes a digest (the one the sessions use, so the two join); a reason, a
//! guard's text, a file list or an argument is never kept.

use forjen_contract::flow::{Change, ChangeRepo, ChangeTask, Gate, GateSlot};
use serde_json::Value;

use super::digest;
use crate::shape;

/// A gate of a shipped plan (`<root>/.rein/ship/<change>.gates.jsonl`).
pub const SHIP: &str = "rein-ship";
/// A gate run in a checkout (`~/.claude/rein/verify/log/<name>-<hash>.jsonl`).
pub const LOCAL: &str = "rein-local";

/// Where a log line was read.
pub struct Origin<'a> {
    /// [`SHIP`] or [`LOCAL`].
    pub source: &'static str,
    /// A digest of the machine's name.
    pub machine: &'a str,
    /// The change a ship log belongs to (its file name), when the line does not say.
    pub change: &'a str,
    /// For a local log: the name of its file, which stands for the checkout it was written in.
    pub log: &'a str,
    /// For a local log: the checkout's path, when the log could be placed (it then gets the digest the
    /// gates of a shipped plan in that tree carry, and the two can be told to be one execution).
    pub checkout: Option<&'a str>,
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// An identifier REIN gives: kept only when it looks like one (no spaces, no separators of a path).
fn identifier(raw: &str) -> String {
    let fits = raw.len() <= 120 && raw.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '#' | '+'));
    if fits { raw.to_string() } else { digest(raw) }
}

/// A commit or a digest: hexadecimal, or nothing.
fn hex(raw: &str) -> String {
    let fits = (7..=128).contains(&raw.len()) && raw.chars().all(|c| c.is_ascii_hexdigit());
    if fits { raw.to_ascii_lowercase() } else { String::new() }
}

fn hashed(raw: &str) -> String {
    if raw.is_empty() { String::new() } else { digest(raw) }
}

/// The shape of a slot's command (`pytest`, `mise run test:unit`), never its arguments.
fn command_shape(command: &str) -> String {
    let shapes = shape::shapes(command);
    shapes.into_iter().map(|(shape, _)| shape).collect::<Vec<_>>().join(" && ")
}

/// A gate kept before only known words were, as it is kept now (see [`shape::cleaned`]).
pub fn cleaned(mut gate: Gate) -> Gate {
    for slot in gate.slots.iter_mut().filter(|slot| !slot.command.is_empty()) {
        let shapes =
            slot.command.split(" && ").map(|one| shape::cleaned(one, shape::kind(one, &[])).map_or_else(|| one.to_string(), |(shape, _)| shape));
        slot.command = shapes.collect::<Vec<_>>().join(" && ");
    }
    gate
}

fn slot(value: &Value) -> Option<GateSlot> {
    let name = text(value, "slot");
    if name.is_empty() {
        return None;
    }
    let outcome = text(value, "outcome");
    Some(GateSlot {
        slot: identifier(&name),
        command: command_shape(&text(value, "command")),
        seconds: number(value, "elapsedMs") / 1000.0,
        cached: value.get("cached").and_then(Value::as_bool).unwrap_or(false),
        outcome: if outcome.is_empty() { "unknown".into() } else { identifier(&outcome) },
        // REIN 3.2 keeps the execution runner's own id for the run as `runId` (`gate.execution`).
        run: identifier(&text(value, "runId")),
    })
}

/// One line of a gate log; none when it is not a gate (no kind or no time).
pub fn gate(line: &str, origin: &Origin<'_>) -> Option<Gate> {
    let value: Value = serde_json::from_str(line).ok()?;
    let kind = text(&value, "kind");
    let at = number(&value, "at");
    if kind.is_empty() || at <= 0.0 {
        return None;
    }
    let tier = match text(&value, "tier").as_str() {
        "" | "default" => {
            if kind == "repo" {
                "full".to_string()
            } else {
                "default".to_string()
            }
        }
        other => identifier(other),
    };
    let change = match text(&value, "change") {
        c if c.is_empty() => origin.change.to_string(),
        c => c,
    };
    let affected = value.get("affected").filter(|a| a.is_object());
    let worktree = match (origin.source, text(&value, "worktree")) {
        (_, path) if !path.is_empty() => digest(&path),
        (LOCAL, _) => origin.checkout.map(digest).unwrap_or_else(|| hashed(origin.log)),
        _ => String::new(),
    };
    Some(Gate {
        schema: forjen_contract::SCHEMA,
        id: digest(&format!("{}\n{}\n{line}", origin.source, origin.machine)),
        source: origin.source.to_string(),
        machine: origin.machine.to_string(),
        repo: identifier(&text(&value, "repo")),
        change: identifier(&change),
        task: identifier(&text(&value, "task")),
        tier,
        kind: identifier(&kind),
        at,
        worktree,
        base: hashed(&text(&value, "baseRef")),
        base_sha: hex(&{
            let sha = text(&value, "baseSha");
            if sha.is_empty() { text(&value, "base") } else { sha }
        }),
        head: hex(&text(&value, "head")),
        tree_state: hex(&text(&value, "treeState")),
        policy: hex(&text(&value, "policyDigest")),
        env: hex(&text(&value, "envDigest")),
        planner_version: identifier(&text(&value, "reinVersion")),
        decision: identifier(&text(&value, "decision")),
        exit: value.get("exit").and_then(Value::as_i64).unwrap_or(126) as i32,
        selection: affected.map(|a| identifier(&text(a, "mode"))).unwrap_or_default(),
        selected: affected.and_then(|a| a.get("count")).and_then(Value::as_u64).map(|n| n.min(u32::MAX as u64) as u32),
        slots: value.get("slots").and_then(Value::as_array).map(|s| s.iter().filter_map(slot).collect()).unwrap_or_default(),
    })
}

/// The state `rein ship` keeps of a change (`<root>/.rein/ship/<change>.json`); none when it is not one.
/// `root` is the name of the repository that holds the plan.
pub fn change(text_of_state: &str, root: &str, machine: &str) -> Option<Change> {
    let value: Value = serde_json::from_str(text_of_state).ok()?;
    let name = text(&value, "change");
    let tasks = value.get("tasks")?.as_object()?;
    if name.is_empty() {
        return None;
    }
    let run = identifier(&text(&value, "run_id"));
    let paths = value.get("worktree_paths").and_then(Value::as_object);
    let gates = value.get("repo_gates").and_then(Value::as_object);
    let integrated = value.get("integrated").and_then(Value::as_object);
    let mut repos: Vec<ChangeRepo> = paths
        .map(|p| {
            p.iter()
                .map(|(repo, path)| ChangeRepo {
                    repo: identifier(repo),
                    worktree: path.as_str().map(digest).unwrap_or_default(),
                    gate: gates.and_then(|g| g.get(repo)).and_then(Value::as_str).map(identifier).unwrap_or_default(),
                    integrated: integrated.and_then(|i| i.get(repo)).and_then(Value::as_str).map(hex).unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut tasks: Vec<ChangeTask> = tasks
        .iter()
        .map(|(key, task)| ChangeTask {
            id: identifier(&match text(task, "id") {
                id if id.is_empty() => key.clone(),
                id => id,
            }),
            repo: identifier(&text(task, "repo")),
            kind: identifier(&text(task, "type")),
            agent: identifier(&text(task, "agent")),
            model: identifier(&text(task, "model")),
            status: identifier(&text(task, "status")),
            attempts: task.get("attempts").and_then(Value::as_u64).unwrap_or(0) as u32,
            dispatches: task.get("dispatches").and_then(Value::as_u64).unwrap_or(0) as u32,
            launch_head: hex(&text(task, "launch_head")),
            started: number(task, "started_at"),
        })
        .collect();
    tasks.sort_by(|a, b| a.id.cmp(&b.id));
    for task in &tasks {
        if !task.repo.is_empty() && !repos.iter().any(|r| r.repo == task.repo) {
            repos.push(ChangeRepo { repo: task.repo.clone(), ..ChangeRepo::default() });
        }
    }
    repos.sort_by(|a, b| a.repo.cmp(&b.repo));
    let starts = tasks.iter().map(|t| t.started).filter(|t| *t > 0.0);
    let started = starts.clone().fold(f64::INFINITY, f64::min);
    Some(Change {
        schema: forjen_contract::SCHEMA,
        id: format!("{}@{}", identifier(&name), if run.is_empty() { "-" } else { &run }),
        source: SHIP.into(),
        machine: machine.to_string(),
        root: identifier(root),
        change: identifier(&name),
        run,
        phase: identifier(&text(&value, "phase")),
        audit: identifier(&text(&value, "audit_result")),
        audit_rounds: value.get("audit_rounds").and_then(Value::as_u64).unwrap_or(0) as u32,
        repos,
        tasks,
        changed_files: value.get("changed_files").and_then(Value::as_array).map_or(0, |f| f.len() as u32),
        started: if started.is_finite() { started } else { 0.0 },
        ended: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIP_TASK: &str = r#"{"affected":{"count":3,"mode":"run","reason":"r","strategy":"s","targets":["tests/a.py"]},"at":1800000000.5,"change":"c-1","decision":"green","dispatch":"d1","env":["A"],"exit":0,"gateExit":0,"kind":"task","reason":"all slots passed in /home/someone/work","repo":"api","slots":[{"budgetSeconds":600,"cached":false,"command":"mise run test:one -- tests/a.py --token=abc","elapsedMs":61500,"exitCode":0,"outcome":"ok","slot":"test"},{"cached":true,"command":"ruff check .","elapsedMs":0,"exitCode":0,"outcome":"ok","slot":"lint"}],"task":"T001","tier":"task","verification":"exit 0 $ pytest tests/a.py","worktree":"/home/someone/wt/c-1"}"#;

    fn origin(source: &'static str) -> Origin<'static> {
        Origin { source, machine: "m1", change: "from-file", log: "api-0123456789abcdef", checkout: None }
    }

    #[test]
    fn a_ship_gate_keeps_numbers_identifiers_and_shapes_never_paths_or_text() {
        let gate = gate(SHIP_TASK, &origin(SHIP)).expect("a gate");
        assert_eq!((gate.change.as_str(), gate.task.as_str(), gate.tier.as_str(), gate.kind.as_str()), ("c-1", "T001", "task", "task"));
        assert_eq!((gate.selection.as_str(), gate.selected), ("run", Some(3)));
        assert_eq!(gate.slots.len(), 2);
        assert!((gate.slots[0].seconds - 61.5).abs() < 1e-9);
        assert!(gate.slots[1].cached);
        assert_eq!(gate.worktree, digest("/home/someone/wt/c-1"));
        let kept = serde_json::to_string(&gate).unwrap();
        for absent in ["/home/someone", "tests/a.py", "abc", "all slots passed", "verification"] {
            assert!(!kept.contains(absent), "{absent} leaked into {kept}");
        }
    }

    #[test]
    fn a_slot_keeps_the_runners_run_id() {
        let line = r#"{"at":1800000002,"kind":"gate","repo":"api","slots":[{"slot":"test","elapsedMs":1000,"outcome":"ok","runId":"0193f0a2-7c1e"},{"slot":"lint","elapsedMs":0,"outcome":"ok"}],"tier":"task"}"#;
        let gate = gate(line, &origin(LOCAL)).expect("a gate");
        assert_eq!(gate.slots[0].run, "0193f0a2-7c1e");
        assert_eq!(gate.slots[1].run, "", "a slot without a runner id has none");
    }

    #[test]
    fn a_local_gate_keeps_the_commit_and_the_tree_it_judged() {
        let line = r#"{"at":1800000001,"base":"main","baseSha":"0123456789abcdef0123456789abcdef01234567","decision":"green","exit":0,"head":"ABCDEF0123456789abcdef0123456789abcdef01","kind":"gate","policyDigest":"aa11","repo":"api","slots":[],"tier":"full","treeState":"ff00ff00"}"#;
        let gate = gate(line, &origin(LOCAL)).expect("a gate");
        assert_eq!(gate.head, "abcdef0123456789abcdef0123456789abcdef01");
        assert_eq!(gate.tree_state, "ff00ff00");
        assert_eq!(gate.base_sha, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(gate.policy, "", "a digest shorter than a commit is not taken as one");
        assert_eq!(gate.worktree, digest("api-0123456789abcdef"));
        assert_eq!(gate.change, "from-file");
    }

    #[test]
    fn a_line_that_is_not_a_gate_is_none_and_one_line_read_twice_has_one_id() {
        assert!(gate("{}", &origin(LOCAL)).is_none());
        assert!(gate("not json", &origin(LOCAL)).is_none());
        assert_eq!(gate(SHIP_TASK, &origin(SHIP)).unwrap().id, gate(SHIP_TASK, &origin(SHIP)).unwrap().id);
    }

    #[test]
    fn a_ship_state_becomes_a_change_without_its_paths_or_files() {
        let state = r#"{"change":"c-1","run_id":"run_1","phase":"done","audit_result":"approved","audit_rounds":1,
            "changed_files":["src/a.py","src/b.py"],"worktree_paths":{"api":"/home/someone/wt/c-1"},"repo_gates":{"api":"passed"},
            "plan_path":"/home/someone/plan.md","integrated":{"api":"89abcdef0123456789abcdef0123456789abcdef"},
            "tasks":{"T002":{"id":"T002","repo":"api","type":"implementation","agent":"claude","model":"sonnet","status":"done",
            "attempts":1,"dispatches":2,"launch_head":"0123456789abcdef0123456789abcdef01234567","started_at":1800000100,"touched":["src/a.py"]},
            "T001":{"id":"T001","repo":"web","status":"done","started_at":1800000000}}}"#;
        let change = change(state, "api", "m1").expect("a change");
        assert_eq!(change.id, "c-1@run_1");
        assert_eq!(change.changed_files, 2);
        assert_eq!(change.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["T001", "T002"]);
        assert_eq!(change.repos.iter().map(|r| r.repo.as_str()).collect::<Vec<_>>(), ["api", "web"]);
        assert_eq!(change.repos[0].gate, "passed");
        assert_eq!(change.repos[0].integrated, "89abcdef0123456789abcdef0123456789abcdef");
        assert!((change.started - 1800000000.0).abs() < 1e-9);
        let kept = serde_json::to_string(&change).unwrap();
        assert!(!kept.contains("/home/someone") && !kept.contains("src/a.py"), "{kept}");
    }

    #[test]
    fn a_gate_kept_before_loses_what_was_an_argument() {
        let slot = GateSlot { command: "docker exec acme-db && pnpm run test:unit".into(), ..GateSlot::default() };
        let gate = cleaned(Gate { slots: vec![slot, GateSlot::default()], ..Gate::default() });
        assert_eq!(gate.slots.iter().map(|s| s.command.as_str()).collect::<Vec<_>>(), ["docker exec && pnpm run test:unit", ""]);
    }
}
