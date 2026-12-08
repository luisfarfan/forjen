//! What a coverage report says about a change.
//!
//! - `crap`: a function the change wrote or edited whose complexity against its coverage is over the
//!   limit, when it is new or more complex than before.
//! - `crap` again, from the base's own report: a function whose coverage fell enough to cross the limit,
//!   however little else changed.
//! - `diff-coverage`: the share of the executable lines the change wrote that ran, as one finding for the
//!   whole change.
//!
//! A pure function of two snapshots, a change, a policy and the reports.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use forjen_contract::analysis::{Analysis, Entity, EntityKind};
use forjen_contract::finding::{Finding, State};

use crate::analyze::MODULE;
use crate::change::Change;
use crate::clones::Snapshot;
use crate::coverage::{Coverage, Lines, Report, crap, function_share};
use crate::policy::{Kind, Policy};
use crate::ratchet;

/// A function that was not moved or edited loses this much coverage before it is called a regression: the
/// run-to-run noise of a test suite.
const DROP: f64 = 0.10;

pub struct Input<'a> {
    pub policy: &'a Policy,
    pub base: &'a Snapshot,
    pub head: &'a Snapshot,
    pub change: &'a Change,
    pub coverage: &'a Coverage,
}

/// A function worth scoring: not the synthetic entity that holds a script's control flow.
fn is_function(entity: &Entity) -> bool {
    entity.kind == EntityKind::Function && entity.name != MODULE
}

pub fn findings(input: &Input<'_>) -> Vec<Finding> {
    let mut out = new_or_more_complex(input);
    let reported: BTreeSet<(String, String)> = out.iter().map(|f| (f.path.clone(), f.entity.clone())).collect();
    if let Some(base) = &input.coverage.base {
        out.extend(regressions(input, base, &reported));
    }
    out.extend(diff(input));
    out.into_iter().map(|f| ratchet::allow(input.policy, f)).collect()
}

/// The touched source files the head holds.
fn changed_source<'a>(input: &'a Input<'_>) -> Vec<&'a str> {
    let touched = input.change.touched();
    input.head.keys().filter(|p| touched.contains(*p) && input.policy.kind(p) == Kind::Source).map(String::as_str).collect()
}

/// The CRAP limit of a file: its language's, and only where the rule is on.
fn limit(input: &Input<'_>, path: &str) -> Option<f64> {
    if !input.policy.rule("crap").enabled {
        return None;
    }
    input.policy.limit(&input.head[path].lang, Kind::Source, "crap")
}

fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

struct Scored<'a> {
    path: &'a str,
    entity: &'a Entity,
    score: f64,
    limit: f64,
    share: f64,
}

fn crap_finding(at: &Scored<'_>, state: State, detail: String) -> Finding {
    let mut finding = Finding::new("crap", at.path, at.entity.line, &at.entity.name, state);
    finding.value = Some(at.score);
    finding.limit = Some(at.limit);
    finding.coverage = Some((at.share * 1000.0).round() / 1000.0);
    finding.detail = detail;
    finding
}

// --- C.4: new or more complex code -------------------------------------------------------------------------

fn new_or_more_complex(input: &Input<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    for path in changed_source(input) {
        let (Some(lines), Some(limit)) = (input.coverage.head.get(path), limit(input, path)) else {
            continue;
        };
        for entity in input.head[path].entities.iter().filter(|e| is_function(e)) {
            if !input.change.edits(path, entity.line, entity.end) {
                continue;
            }
            let Some(share) = function_share(entity, lines) else {
                continue;
            };
            let at = Scored { path, entity, score: crap(entity.cyclomatic, share), limit, share };
            out.extend(judge_new(input, &at));
        }
    }
    out
}

fn judge_new(input: &Input<'_>, at: &Scored<'_>) -> Option<Finding> {
    let before = complexity_before(input, at.path, at.entity);
    if at.score <= at.limit || before.is_some_and(|cc| at.entity.cyclomatic <= cc) {
        return None;
    }
    let cc = at.entity.cyclomatic;
    let (state, detail) = match before {
        None => (State::New, format!("cyclomatic {cc}, coverage {}", percent(at.share))),
        Some(was) => (State::Grew, format!("cyclomatic {cc} (was {was}), coverage {}", percent(at.share))),
    };
    Some(crap_finding(at, state, detail))
}

/// The cyclomatic complexity the base had for this head function: its namesake in the file it comes from,
/// else the same code in a file it moved out of. A copy is not a move: where the original is still held,
/// the code is new.
fn complexity_before(input: &Input<'_>, path: &str, entity: &Entity) -> Option<u32> {
    let origin = input.change.base_path(path).and_then(|p| input.base.get(p));
    if let Some(old) = origin.and_then(|a| a.entities.iter().find(|e| e.kind == EntityKind::Function && e.name == entity.name)) {
        return Some(old.cyclomatic);
    }
    input
        .base
        .iter()
        .filter(|(base_path, _)| !still_holds(input, base_path, &entity.hash))
        .find_map(|(_, a)| a.entities.iter().find(|e| e.kind == EntityKind::Function && e.hash == entity.hash))
        .map(|old| old.cyclomatic)
}

/// A head version of the base file still has a function with this code.
fn still_holds(input: &Input<'_>, base_path: &str, hash: &str) -> bool {
    input
        .head
        .iter()
        .filter(|(path, _)| input.change.base_path(path) == Some(base_path))
        .any(|(_, a)| a.entities.iter().any(|e| e.kind == EntityKind::Function && e.hash == hash))
}

// --- C.5: coverage that fell ---------------------------------------------------------------------------------

/// Where a head function was in the base: its file and the function.
type Old<'a> = (&'a str, &'a Entity);

fn regressions(input: &Input<'_>, base: &Report, reported: &BTreeSet<(String, String)>) -> Vec<Finding> {
    let by_hash = functions_by_hash(input.base);
    let mut out = Vec::new();
    for (path, analysis) in input.head.iter().filter(|(p, _)| input.policy.kind(p) == Kind::Source) {
        let (Some(lines), Some(limit)) = (input.coverage.head.get(path), limit(input, path)) else {
            continue;
        };
        let origin = input.change.base_path(path);
        let named = origin.and_then(|o| input.base.get_key_value(o)).map(|(p, a)| namesakes(p, a)).unwrap_or_default();
        for entity in analysis.entities.iter().filter(|e| is_function(e)) {
            if reported.contains(&(path.clone(), entity.name.clone())) {
                continue;
            }
            let Some(old) = named.get(entity.name.as_str()).copied().or_else(|| by_hash.get(entity.hash.as_str()).copied()) else {
                continue;
            };
            let moved = Some(old.0) != origin || old.1.hash != entity.hash;
            let at = Scored { path, entity, score: 0.0, limit, share: 0.0 };
            out.extend(regression(base, lines, &at, old, moved));
        }
    }
    out
}

/// The functions of a base file by name; with repeated names the last one.
fn namesakes<'a>(path: &'a str, analysis: &'a Analysis) -> HashMap<&'a str, Old<'a>> {
    analysis.entities.iter().filter(|e| is_function(e)).map(|e| (e.name.as_str(), (path, e))).collect()
}

/// Every base function by its code, the first (in path order) of those that share it.
fn functions_by_hash(base: &Snapshot) -> HashMap<&str, Old<'_>> {
    let mut out: HashMap<&str, Old<'_>> = HashMap::new();
    for (path, analysis) in base {
        for entity in analysis.entities.iter().filter(|e| is_function(e)) {
            out.entry(entity.hash.as_str()).or_insert((path.as_str(), entity));
        }
    }
    out
}

fn regression(base: &Report, lines: &Lines, at: &Scored<'_>, old: Old<'_>, moved: bool) -> Option<Finding> {
    let now = function_share(at.entity, lines)?;
    let before = function_share(old.1, base.get(old.0)?)?;
    if now >= before || (!moved && before - now < DROP) {
        return None;
    }
    let score = crap(at.entity.cyclomatic, now);
    let was = crap(old.1.cyclomatic, before);
    if score <= at.limit || (was > at.limit && score <= was) {
        return None;
    }
    let state = if was <= at.limit { State::NowExceeds } else { State::Grew };
    let detail =
        format!("cyclomatic {}, coverage fell from {} to {} of what the base's run measured", at.entity.cyclomatic, percent(before), percent(now));
    let mut finding = crap_finding(&Scored { score, share: now, ..*at }, state, detail);
    finding.before = Some(was);
    finding.coverage_before = Some((before * 1000.0).round() / 1000.0);
    Some(finding)
}

// --- D: the lines the change wrote ---------------------------------------------------------------------------

fn diff(input: &Input<'_>) -> Option<Finding> {
    let rule = input.policy.rule("diff-coverage");
    let min = rule.min.filter(|min| rule.enabled && *min > 0.0)?;
    let (mut executable, mut covered) = (0usize, 0usize);
    for path in changed_source(input) {
        let Some(lines) = input.coverage.head.get(path) else {
            continue;
        };
        let written = input.change.lines.get(path);
        let count = |set: &BTreeSet<u32>| set.iter().filter(|n| written.is_none_or(|w| w.contains(n))).count();
        let ran = count(&lines.executed);
        executable += ran + count(&lines.missing);
        covered += ran;
    }
    if executable == 0 || (executable as u32) < rule.min_lines.unwrap_or(1) || covered as f64 / executable as f64 >= min {
        return None;
    }
    let mut finding = Finding::new("diff-coverage", "", 0, "", State::New);
    finding.value = Some((covered as f64 / executable as f64 * 1000.0).round() / 1000.0);
    finding.limit = Some(min);
    finding.detail = format!("{covered} of {executable} changed executable lines are covered");
    Some(finding)
}

/// Paths of a report that name no file the head holds: a report written for another checkout, or one
/// whose paths FORJEN cannot relate to this repository.
pub fn names_no_file(report: &Report, known: &BTreeMap<String, Analysis>) -> bool {
    !report.keys().any(|path| known.contains_key(path))
}
