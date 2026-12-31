//! A workspace of an organization as FORJEN reads it: each repository's checkouts (`harness checkouts`)
//! and what each repository is made of (`harness inventory`, and `--tasks` for how its tasks are shaped
//! and its suites identified). Only counted and grouped here for the
//! screen, by the words and identities FORJEN gives: nothing is judged again. What FORJEN could not read
//! is said as such, never as zero or clean.

use crate::i18n::{tr, trn};
use crate::trf;
use std::collections::BTreeSet;

use forjen_contract::harness::{CheckoutRepo, CheckoutState, HarnessDrift};
use forjen_contract::inventory::{InventoryEntry, InventoryReport, InventoryTasks, RepoInventory, TaskShape, TasksOfRepo};

use crate::overview::Level;

/// A repository's checkouts, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckoutSummary {
    pub total: usize,
    /// With uncommitted paths.
    pub uncommitted: usize,
    /// Present, but git could not say what is uncommitted in it.
    pub unreadable: usize,
    pub harness_differs: usize,
    /// Its harness could not be compared with the main checkout's.
    pub harness_unknown: usize,
    /// Listed by git, its directory gone.
    pub missing: usize,
    /// No run seen by this machine in the last 30 days.
    pub idle: usize,
}

pub fn checkout_summary(checkouts: &[CheckoutState]) -> CheckoutSummary {
    let count = |f: fn(&CheckoutState) -> bool| checkouts.iter().filter(|c| f(c)).count();
    CheckoutSummary {
        total: checkouts.len(),
        uncommitted: count(|c| c.changes.is_some_and(|n| n > 0)),
        unreadable: count(|c| c.changes.is_none() && !c.missing),
        harness_differs: count(|c| c.harness == HarnessDrift::Differs),
        harness_unknown: count(|c| c.harness == HarnessDrift::Unknown),
        missing: count(|c| c.missing),
        idle: count(|c| c.runs == 0),
    }
}

/// The summary in words, only what is present; `None` when FORJEN listed no checkout (a repository it
/// could not read): not read, which is not "none".
pub fn checkout_text(s: &CheckoutSummary) -> Option<String> {
    if s.total == 0 {
        return None;
    }
    let parts = [
        (s.uncommitted, tr("with uncommitted work")),
        (s.unreadable, tr("unreadable")),
        (s.harness_differs, tr("harness differs")),
        (s.harness_unknown, tr("harness unknown")),
        (s.missing, tr("missing")),
        (s.idle, tr("idle 30 days")),
    ];
    let words: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{n} {w}")).collect();
    let head = trn(s.total as usize, "{n} checkout", "{n} checkouts");
    Some(if words.is_empty() { head } else { format!("{head}: {}", words.join(" · ")) })
}

/// What is uncommitted in a checkout, in words: unknown and gone are said, never "clean".
pub fn changes_text(c: &CheckoutState) -> (Level, String) {
    match (c.missing, c.changes) {
        (true, _) => (Level::Attention, tr("missing").into()),
        (false, None) => (Level::Unknown, tr("unreadable").into()),
        (false, Some(0)) => (Level::Ok, tr("clean").into()),
        (false, Some(n)) => (Level::Attention, trf!("{n} uncommitted", n = n)),
    }
}

/// How a checkout's harness compares with the main checkout's.
pub fn drift_text(drift: HarnessDrift) -> (Level, &'static str) {
    match drift {
        HarnessDrift::Same => (Level::Ok, tr("harness same")),
        HarnessDrift::Differs => (Level::Attention, tr("harness differs")),
        HarnessDrift::Absent => (Level::Unknown, tr("no harness")),
        HarnessDrift::Unknown => (Level::Unknown, tr("harness unknown")),
    }
}

/// The checkout at `index` of every repository's checkouts, in FORJEN's order (each repository's main
/// checkout first), with the repository it belongs to.
pub fn checkout_at(repos: &[CheckoutRepo], mut index: usize) -> Option<(&CheckoutRepo, &CheckoutState)> {
    for repo in repos {
        match repo.checkouts.get(index) {
            Some(c) => return Some((repo, c)),
            None => index -= repo.checkouts.len(),
        }
    }
    None
}

pub fn checkout_count(repos: &[CheckoutRepo]) -> usize {
    repos.iter().map(|r| r.checkouts.len()).sum()
}

/// The reading of a repository's tasks and suites, by its path.
pub fn tasks_of<'a>(tasks: &'a InventoryTasks, path: &str) -> Option<&'a TasksOfRepo> {
    tasks.repos.iter().find(|r| r.path == path)
}

/// Tasks by shape, in a fixed order, only the shapes present; `None` is a task whose shape was not read.
pub fn by_shape(inventory: &TasksOfRepo) -> Vec<(Option<TaskShape>, usize)> {
    let shapes =
        [Some(TaskShape::Shell), Some(TaskShape::Alias), Some(TaskShape::Wrapper), Some(TaskShape::Command), Some(TaskShape::Pipeline), None];
    shapes.into_iter().map(|s| (s, inventory.tasks.iter().filter(|t| t.shape == s).count())).filter(|(_, n)| *n > 0).collect()
}

pub fn shape_text(shape: Option<TaskShape>) -> &'static str {
    match shape {
        Some(TaskShape::Shell) => "shell",
        Some(TaskShape::Alias) => "alias",
        Some(TaskShape::Wrapper) => "wrapper",
        Some(TaskShape::Command) => "command",
        Some(TaskShape::Pipeline) => "pipeline",
        None => tr("not read"),
    }
}

pub fn dynamic_count(inventory: &TasksOfRepo) -> usize {
    inventory.tasks.iter().filter(|t| t.dynamic).count()
}

/// One suite by what it tests: the first name, and the names of its variants. A name in the entry's
/// `verified` list passed here on this commit, by this machine's ledger (not a certification).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuiteGroup {
    pub identity: String,
    pub names: Vec<String>,
    pub verified: Vec<String>,
}

/// The suites of a repository grouped by the identity FORJEN gives them (`reading`), in FORJEN's order. A
/// suite without an identity (not read) stands alone: it is never taken for a variant of another.
pub fn suite_groups(entry: &InventoryEntry, reading: Option<&TasksOfRepo>) -> Vec<SuiteGroup> {
    let identity =
        |name: &str, cwd: &str| reading.and_then(|r| r.suites.iter().find(|s| s.name == name && s.cwd == cwd)).map_or("", |s| s.identity.as_str());
    let mut groups: Vec<SuiteGroup> = Vec::new();
    for suite in &entry.inventory.suites {
        let passed = entry.verified.contains(&suite.name);
        let id = identity(&suite.name, &suite.cwd);
        let found = groups.iter_mut().find(|g| !id.is_empty() && g.identity == id);
        let group = match found {
            Some(g) => g,
            None => {
                groups.push(SuiteGroup { identity: id.to_owned(), names: Vec::new(), verified: Vec::new() });
                groups.last_mut().expect("just pushed")
            }
        };
        group.names.push(suite.name.clone());
        if passed {
            group.verified.push(suite.name.clone());
        }
    }
    groups
}

/// The tools the repository's manifests declare, as its tasks run them, once each, sorted.
pub fn declared(inventory: &TasksOfRepo) -> Vec<String> {
    inventory.tasks.iter().flat_map(|t| t.declared.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect()
}

/// A tool no stack recognizes and no manifest declares: the task that runs it and FORJEN's hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownTool {
    pub tool: String,
    pub task: String,
    pub hint: String,
}

pub fn unknown_tools(inventory: &RepoInventory) -> Vec<UnknownTool> {
    let each = |t: &forjen_contract::inventory::TaskEntry| {
        let task = format!("{}:{}", t.runner, t.name);
        t.unknown.iter().map(move |tool| UnknownTool { tool: tool.clone(), task: task.clone(), hint: t.hint.clone() }).collect::<Vec<_>>()
    };
    inventory.tasks.iter().flat_map(each).collect()
}

/// Across every repository of a report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InventoryTotals {
    pub repos: usize,
    pub tasks: usize,
    /// Distinct tool names, across repositories.
    pub unknown_tools: usize,
    /// Distinct suites in each repository (by identity), added up.
    pub suites: usize,
}

pub fn totals(report: &InventoryReport, tasks: Option<&InventoryTasks>) -> InventoryTotals {
    let unknown: BTreeSet<&str> =
        report.repos.iter().flat_map(|r| r.inventory.tasks.iter()).flat_map(|t| t.unknown.iter().map(String::as_str)).collect();
    InventoryTotals {
        repos: report.repos.len(),
        tasks: report.repos.iter().map(|r| r.inventory.tasks.len()).sum(),
        unknown_tools: unknown.len(),
        suites: report.repos.iter().map(|r| suite_groups(r, tasks.and_then(|t| tasks_of(t, &r.path))).len()).sum(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forjen_contract::harness::DiscoveryState;
    use forjen_contract::inventory::{RecordState, Suite, SuiteReading, TaskEntry, TaskReading};

    fn checkout(changes: Option<u32>, harness: HarnessDrift, runs: u32, missing: bool) -> CheckoutState {
        CheckoutState {
            path: "/w/a".into(),
            main: false,
            branch: String::new(),
            head: "abc".into(),
            changes,
            missing,
            locked: false,
            harness,
            rein_change: String::new(),
            runs,
            last_run: None,
        }
    }

    fn repo(checkouts: Vec<CheckoutState>) -> CheckoutRepo {
        CheckoutRepo { path: "a".into(), checkouts }
    }

    #[test]
    fn unreadable_and_missing_checkouts_are_never_counted_clean() {
        let list = [
            checkout(Some(0), HarnessDrift::Same, 3, false),
            checkout(Some(4), HarnessDrift::Differs, 0, false),
            checkout(None, HarnessDrift::Unknown, 1, false),
            checkout(None, HarnessDrift::Unknown, 0, true),
        ];
        let s = checkout_summary(&list);
        assert_eq!((s.total, s.uncommitted, s.unreadable, s.harness_differs, s.harness_unknown, s.missing, s.idle), (4, 1, 1, 1, 2, 1, 2));
        assert_eq!(
            checkout_text(&s).unwrap(),
            "4 checkouts: 1 with uncommitted work · 1 unreadable · 1 harness differs · 2 harness unknown · 1 missing · 2 idle 30 days"
        );
        assert_eq!(changes_text(&list[2]), (Level::Unknown, "unreadable".into()));
        assert_eq!(changes_text(&list[3]).1, "missing");
        assert_eq!(checkout_text(&checkout_summary(&[])), None, "none listed is not read, not zero");
    }

    #[test]
    fn checkouts_are_walked_across_repositories_in_order() {
        let repos =
            [repo(vec![checkout(Some(0), HarnessDrift::Same, 0, false)]), repo(vec![]), repo(vec![checkout(Some(2), HarnessDrift::Same, 0, false)])];
        assert_eq!(checkout_count(&repos), 2);
        assert_eq!(checkout_at(&repos, 1).map(|(_, c)| c.changes), Some(Some(2)));
        assert!(checkout_at(&repos, 2).is_none());
    }

    fn task(name: &str, unknown: &[&str]) -> TaskEntry {
        TaskEntry {
            runner: "npm".into(),
            name: name.into(),
            unknown: unknown.iter().map(|s| (*s).to_owned()).collect(),
            hint: if unknown.is_empty() { String::new() } else { "declare it".into() },
            ..Default::default()
        }
    }

    fn reading(name: &str, shape: Option<TaskShape>, declared: &[&str]) -> TaskReading {
        TaskReading {
            runner: "npm".into(),
            name: name.into(),
            file: "package.json".into(),
            shape,
            dynamic: name == "dyn",
            declared: declared.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn suite(name: &str, identity: &str) -> (Suite, SuiteReading) {
        (Suite { name: name.into(), ..Default::default() }, SuiteReading { name: name.into(), cwd: String::new(), identity: identity.into() })
    }

    #[test]
    fn tasks_by_shape_suites_by_identity_and_tools_as_forjen_names_them() {
        let suites = [suite("npm:test:e2e", "e2e"), suite("npm:unit", ""), suite("npm:test:e2e:headed", "e2e"), suite("npm:old", "")];
        let e = InventoryEntry {
            path: "a".into(),
            state: DiscoveryState::Found,
            problems: vec![],
            record: RecordState::Unrecorded,
            verified: vec!["npm:test:e2e:headed".into()],
            inventory: RepoInventory {
                tasks: vec![task("test", &[]), task("dyn", &[]), task("x", &["weirdtool", "other"])],
                suites: suites.iter().map(|(s, _)| s.clone()).collect(),
                ..Default::default()
            },
        };
        let read = TasksOfRepo {
            path: "a".into(),
            tasks: vec![
                reading("test", Some(TaskShape::Command), &["vitest"]),
                reading("dyn", Some(TaskShape::Wrapper), &[]),
                reading("x", None, &["vitest", "tsx"]),
            ],
            suites: suites.iter().map(|(_, r)| r.clone()).collect(),
        };
        assert_eq!(by_shape(&read), [(Some(TaskShape::Wrapper), 1), (Some(TaskShape::Command), 1), (None, 1)]);
        assert_eq!(shape_text(None), "not read");
        assert_eq!(dynamic_count(&read), 1);
        let groups = suite_groups(&e, Some(&read));
        assert_eq!(groups.len(), 3, "variants of one identity are one suite; suites without one stand alone");
        assert_eq!(groups[0].names, ["npm:test:e2e", "npm:test:e2e:headed"]);
        assert_eq!(groups[0].verified, ["npm:test:e2e:headed"]);
        assert!(groups[1].verified.is_empty());
        assert_eq!(suite_groups(&e, None).len(), 4, "without the reading, no suite is taken for a variant");
        assert_eq!(declared(&read), ["tsx", "vitest"]);
        let unknown = unknown_tools(&e.inventory);
        assert_eq!(unknown.iter().map(|u| (u.tool.as_str(), u.task.as_str())).collect::<Vec<_>>(), [("weirdtool", "npm:x"), ("other", "npm:x")]);
        assert_eq!(unknown[0].hint, "declare it");

        let report = InventoryReport { schema: 1, forjen: "0.9.0".into(), root: "/w".into(), repos: vec![e.clone(), e] };
        let tasks = InventoryTasks { schema: 1, forjen: "0.9.0".into(), root: "/w".into(), repos: vec![read] };
        assert_eq!(totals(&report, Some(&tasks)), InventoryTotals { repos: 2, tasks: 6, unknown_tools: 2, suites: 6 });
    }
}
