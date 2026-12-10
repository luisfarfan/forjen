//! How verification is spent on the way from a plan to an integrated change: every execution of every
//! check, why it ran, what it took, and which executions proved again what was already proven.
//!
//! A pure function of its input. Records are joined only on identifiers they both carry (a change's
//! name, a task id, a commit with the digest of its tree, a working tree's digest, a namespace), never on
//! closeness in time.

mod scenario;
mod trace;

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::flow::{FlowReport, FlowTotals, Gate, GateSlot, Reason, Repeat, SourceCount, Verification};
use forjen_contract::lab::Session;
use forjen_contract::run::RunView;

use crate::collect::rein::{LOCAL, SHIP};
use crate::stats::quantile;

pub use forjen_contract::flow::Change;

/// What the report reads.
pub struct Input<'a> {
    pub gates: &'a [Gate],
    pub changes: &'a [Change],
    pub sessions: &'a [Session],
    pub runs: &'a [RunView],
    pub since: f64,
    pub until: f64,
    /// The organization active, when one is.
    pub organization: Option<&'a str>,
    /// `--parallel N`: the changes at once a scenario is asked for; none when not asked.
    pub parallel: Option<u32>,
}

/// The namespace under which a planner's checks run when the engine supervises them: such a run is the
/// same execution the planner's gate log already records, and is counted there only.
pub const PLANNER_NAMESPACE: &str = "rein";

pub fn report(input: &Input<'_>, forjen: &str) -> FlowReport {
    let (gates, echoes) = {
        let mut seen = BTreeSet::new();
        let mut kept: Vec<&Gate> =
            input.gates.iter().filter(|g| g.at >= input.since && g.at <= input.until).filter(|g| seen.insert(g.id.as_str())).collect();
        kept.sort_by(|a, b| a.at.total_cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
        echoes(kept)
    };
    let reasons = reasons(&gates);
    let repeats = repeats(&gates);
    let verifications = verifications(&gates, &reasons, input.runs, input.since, input.until);
    let traces = trace::changes(input, &gates);
    let concurrency = trace::concurrency(&traces.spans);
    let mut sources = BTreeMap::<String, SourceCount>::new();
    for gate in &gates {
        let entry = sources.entry(gate.source.clone()).or_insert_with(|| SourceCount { source: gate.source.clone(), ..SourceCount::default() });
        entry.records += 1;
    }
    if echoes > 0 {
        let entry = sources.entry(LOCAL.into()).or_insert_with(|| SourceCount { source: LOCAL.into(), ..SourceCount::default() });
        entry.records += echoes;
        entry.duplicates += echoes;
    }
    let supervised = supervised(input.runs, input.since, input.until);
    let planner_seen = !gates.is_empty();
    let recorded = recorded_runs(&gates);
    for run in &supervised {
        let same = recorded.contains(run.id.as_str()) || (crate::perf::namespace(run) == PLANNER_NAMESPACE && planner_seen);
        let source = if same { "engine (rein)" } else { "engine" };
        let entry = sources.entry(source.into()).or_insert_with(|| SourceCount { source: source.into(), ..SourceCount::default() });
        entry.records += 1;
        if source == "engine (rein)" {
            entry.duplicates += 1;
        }
    }
    let of = |source: &dyn Fn(&str) -> bool| -> (u32, u32, u32, f64) {
        let mine = verifications.iter().filter(|v| source(&v.source));
        mine.fold((0, 0, 0, 0.0), |(e, c, f, s), v| (e + v.executions, c + v.cached, f + v.failed, s + v.seconds))
    };
    let planner = of(&|s| s == SHIP || s == LOCAL);
    let engine = of(&|s| s == "engine");
    let ci = of(&|s| s == "ci");
    let slots: Vec<&str> = gates.iter().flat_map(|g| g.slots.iter().map(|s| s.run.as_str())).collect();
    let ledger: BTreeSet<&str> = input.runs.iter().map(|r| r.id.as_str()).collect();
    let totals = FlowTotals {
        slots: slots.len() as u32,
        slots_with_run: slots.iter().filter(|r| !r.is_empty()).count() as u32,
        slots_joined: slots.iter().filter(|r| !r.is_empty() && ledger.contains(*r)).count() as u32,
        gates: gates.len() as u32,
        executions: planner.0,
        cached: planner.1,
        failed: planner.2,
        seconds: round(planner.3),
        repeated_seconds: round(repeats.iter().map(|r| r.seconds).sum()),
        changes: traces.traces.len() as u32,
        supervised: engine.0,
        supervised_seconds: round(engine.3),
        ci: ci.0,
        ci_seconds: round(ci.3),
    };
    let scenarios = input.parallel.map(|n| scenario::all(&gates, input.changes, n)).unwrap_or_default();
    FlowReport {
        schema: forjen_contract::SCHEMA,
        forjen: forjen.into(),
        since: input.since,
        until: input.until,
        sources: sources.into_values().collect(),
        verifications,
        repeats,
        changes: traces.traces,
        concurrency,
        totals,
        scenarios,
        unknowns: unknowns(&gates, input),
    }
}

/// To a tenth, and never `-0` (the sum of nothing is `-0.0` in Rust).
/// A shipped plan's gate is written twice: in the change's log, and in the local log of the working tree
/// it ran in. A local gate of the same tree (the same digest) whose slots are the same, with the same
/// durations to the millisecond and the same reuse, is that gate again: it is left out, and counted.
fn echoes(gates: Vec<&Gate>) -> (Vec<&Gate>, u32) {
    type Signature = (String, Vec<(String, i64, bool)>);
    let signature = |g: &Gate| -> Signature {
        let mut slots: Vec<(String, i64, bool)> = g.slots.iter().map(|s| (s.slot.clone(), (s.seconds * 1000.0).round() as i64, s.cached)).collect();
        slots.sort();
        (g.worktree.clone(), slots)
    };
    let mut shipped: BTreeMap<Signature, u32> = BTreeMap::new();
    for gate in gates.iter().filter(|g| g.source == SHIP && !g.worktree.is_empty() && !g.slots.is_empty()) {
        *shipped.entry(signature(gate)).or_default() += 1;
    }
    let mut echoes = 0;
    let kept = gates
        .into_iter()
        .filter(|g| {
            if g.source != LOCAL || g.slots.is_empty() {
                return true;
            }
            match shipped.get_mut(&signature(g)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    echoes += 1;
                    false
                }
                _ => true,
            }
        })
        .collect();
    (kept, echoes)
}

pub(crate) fn round(x: f64) -> f64 {
    (x * 10.0).round() / 10.0 + 0.0
}

/// A gate that judged code and found it wrong, as against one that could not run (`setup`, exit 126).
fn red(gate: &Gate) -> bool {
    gate.decision == "red" || (gate.decision.is_empty() && gate.exit == 1)
}

fn setup(gate: &Gate) -> bool {
    gate.decision == "setup" || gate.exit == 126
}

/// Why each gate ran, by its id: the first of its task or repository in a change, again after a red one,
/// again after a green one; or a local gate, by its kind.
fn reasons(gates: &[&Gate]) -> BTreeMap<String, String> {
    let mut last: BTreeMap<(String, String, String), &Gate> = BTreeMap::new();
    gates.iter().map(|gate| (gate.id.clone(), reason(gate, &mut last))).collect()
}

fn reason<'a>(gate: &'a Gate, last: &mut BTreeMap<(String, String, String), &'a Gate>) -> String {
    if gate.source == LOCAL {
        return if gate.kind == "quick" { "quick".into() } else { "local".into() };
    }
    if gate.source != SHIP || !matches!(gate.kind.as_str(), "task" | "repo") {
        return gate.kind.clone();
    }
    let (level, task) = if gate.kind == "task" { ("task", gate.task.clone()) } else { ("full", String::new()) };
    let after = match last.insert((gate.change.clone(), gate.repo.clone(), task), gate) {
        None => "gate",
        Some(prev) if setup(prev) => "retry-after-setup",
        Some(prev) if red(prev) => "retry-after-red",
        Some(_) => "again-after-green",
    };
    format!("{level}-{after}")
}

/// A slot's execution counted as a verification: it ran (not reused, skipped or impossible to start).
fn passed(slot: &GateSlot) -> bool {
    slot.outcome == "ok"
}

/// The engine's runs a planner names as the executions of its slots.
fn recorded_runs<'a>(gates: &[&'a Gate]) -> BTreeSet<&'a str> {
    gates.iter().flat_map(|g| g.slots.iter().map(|s| s.run.as_str())).filter(|r| !r.is_empty()).collect()
}

/// What one check spent, as it is added up.
#[derive(Default)]
struct Spent {
    executions: u32,
    cached: u32,
    failed: u32,
    seconds: Vec<f64>,
    reasons: BTreeMap<String, (u32, f64)>,
}

impl Spent {
    fn ran(&mut self, seconds: f64, failed: bool, reason: &str) {
        self.executions += 1;
        self.failed += u32::from(failed);
        self.seconds.push(seconds);
        let r = self.reasons.entry(reason.to_string()).or_default();
        r.0 += 1;
        r.1 += seconds;
    }

    fn verification(mut self, (repo, slot, tier, source): (String, String, String, String)) -> Verification {
        self.seconds.sort_by(f64::total_cmp);
        Verification {
            repo,
            slot,
            tier,
            source,
            executions: self.executions,
            cached: self.cached,
            failed: self.failed,
            seconds: round(self.seconds.iter().sum()),
            p50: round(quantile(&self.seconds, 0.5)),
            p95: round(quantile(&self.seconds, 0.95)),
            reasons: self.reasons.into_iter().map(|(reason, (executions, seconds))| Reason { reason, executions, seconds: round(seconds) }).collect(),
        }
    }
}

type CheckKey = (String, String, String, String);

fn verifications(gates: &[&Gate], reasons: &BTreeMap<String, String>, runs: &[RunView], since: f64, until: f64) -> Vec<Verification> {
    let mut spent: BTreeMap<CheckKey, Spent> = BTreeMap::new();
    for gate in gates {
        let reason = reasons.get(&gate.id).map(String::as_str).unwrap_or_default();
        for slot in &gate.slots {
            let entry = spent.entry((gate.repo.clone(), slot.slot.clone(), gate.tier.clone(), gate.source.clone())).or_default();
            if slot.cached {
                entry.cached += 1;
            } else if slot.ran() {
                entry.ran(slot.seconds, !passed(slot), reason);
            }
        }
    }
    for run in others(gates, runs, since, until) {
        let tier = if run.label.is_empty() { "run".to_string() } else { run.label.clone() };
        let (source, reason) = if run.requester.kind == "ci" { ("ci", "ci") } else { ("engine", "supervised") };
        spent.entry((run.code.repo.clone(), run.check.clone(), tier, source.into())).or_default().ran(
            run.run_seconds,
            crate::perf::failed(run),
            reason,
        );
    }
    spent.into_iter().filter(|(_, s)| s.executions + s.cached > 0).map(|(key, s)| s.verification(key)).collect()
}

/// The supervised and CI runs that are not the planner's own executions: not named by a slot, and not in
/// the planner's namespace while its records are read.
fn others<'a>(gates: &[&Gate], runs: &'a [RunView], since: f64, until: f64) -> Vec<&'a RunView> {
    let recorded = recorded_runs(gates);
    let planner_seen = !gates.is_empty();
    supervised(runs, since, until)
        .into_iter()
        .filter(|run| !recorded.contains(run.id.as_str()) && !(planner_seen && crate::perf::namespace(run) == PLANNER_NAMESPACE))
        .collect()
}

/// Runs the engine supervised in the window that ran a check.
fn supervised(runs: &[RunView], since: f64, until: f64) -> Vec<&RunView> {
    runs.iter().filter(|r| r.requested >= since && r.requested <= until && r.started.is_some() && r.ended.is_some()).collect()
}

/// Passes made again. `same-code`: the gate names the commit and the state of the tree, and an earlier
/// gate of the same repository, tier, policy and environment passed that slot on both. `no-task-between`:
/// a change's full gate in a repository passed a slot, and the next full gate there ran it again with
/// no task gate of the change in between; likely the same code, not proven, because the planner does not
/// record the commit of a shipped gate.
fn repeats(gates: &[&Gate]) -> Vec<Repeat> {
    let mut seen = Repeats::default();
    for gate in gates {
        seen.same_code(gate);
        seen.full_again(gate);
    }
    seen.found
        .into_iter()
        .map(|((basis, repo, change, slot), (executions, seconds))| repeat(basis, repo, change, slot, executions, seconds))
        .collect()
}

/// What a pass is proven on: repository, commit, tree state, tier, policy, environment and slot.
type Proof = (String, String, String, String, String, String, String);

#[derive(Default)]
struct Repeats {
    found: BTreeMap<(String, String, String, String), (u32, f64)>,
    proven: BTreeSet<Proof>,
    /// The slots a change's last full gate in a repository passed, and whether a task gate came since.
    full: BTreeMap<(String, String), (BTreeSet<String>, bool)>,
}

impl Repeats {
    fn add(&mut self, basis: &str, gate: &Gate, slot: &GateSlot) {
        let e = self.found.entry((basis.into(), gate.repo.clone(), gate.change.clone(), slot.slot.clone())).or_default();
        e.0 += 1;
        e.1 += slot.seconds;
    }

    fn same_code(&mut self, gate: &Gate) {
        if gate.head.is_empty() || gate.tree_state.is_empty() {
            return;
        }
        for slot in gate.slots.iter().filter(|s| s.ran()) {
            let proof = (
                gate.repo.clone(),
                gate.head.clone(),
                gate.tree_state.clone(),
                gate.tier.clone(),
                gate.policy.clone(),
                gate.env.clone(),
                slot.slot.clone(),
            );
            if self.proven.contains(&proof) {
                self.add("same-code", gate, slot);
            }
            if passed(slot) {
                self.proven.insert(proof);
            }
        }
    }

    fn full_again(&mut self, gate: &Gate) {
        if gate.source != SHIP {
            return;
        }
        let key = (gate.change.clone(), gate.repo.clone());
        if gate.kind == "task" {
            if let Some(state) = self.full.get_mut(&key) {
                state.1 = true;
            }
            return;
        }
        if gate.kind != "repo" {
            return;
        }
        let (passed_before, task_since) = self.full.remove(&key).unwrap_or_default();
        if gate.head.is_empty() && !task_since {
            for slot in gate.slots.iter().filter(|s| s.ran() && passed_before.contains(&s.slot)) {
                self.add("no-task-between", gate, slot);
            }
        }
        let passing = gate.slots.iter().filter(|s| s.outcome == "ok" && (s.ran() || s.cached)).map(|s| s.slot.clone()).collect();
        self.full.insert(key, (passing, false));
    }
}

fn repeat(basis: String, repo: String, change: String, slot: String, executions: u32, seconds: f64) -> Repeat {
    let next_step = if basis == "same-code" {
        "reuse the pass: the commit, the tree, the policy and the environment are the same"
    } else {
        "the planner records the commit and tree of each gate (REIN: `head` and `treeState` in ship gates), so the repeat can be proven and skipped"
    };
    Repeat { next_step: next_step.into(), basis, repo, change, slot, executions, seconds: round(seconds) }
}

fn unknowns(gates: &[&Gate], input: &Input<'_>) -> Vec<String> {
    let mut out = Vec::new();
    if gates.is_empty() {
        out.push("no gate of a planner in the window: run `forjen lab ingest --source rein` first".into());
    }
    let ship = gates.iter().filter(|g| g.source == SHIP).count();
    if ship > 0 && gates.iter().filter(|g| g.source == SHIP).all(|g| g.head.is_empty()) {
        out.push(format!(
            "{ship} gate(s) of shipped plans name no commit: whether two of them judged the same code cannot be known (their repeats are candidates)"
        ));
    }
    let local = gates.iter().filter(|g| g.source == LOCAL).count();
    let unpinned = gates.iter().filter(|g| g.source == LOCAL && (g.head.is_empty() || g.tree_state.is_empty())).count();
    if unpinned > 0 {
        out.push(format!(
            "{unpinned} of {local} local gate(s) name no commit and tree state (written by an older planner): their repeats cannot be proven"
        ));
    }
    if input.changes.iter().all(|c| c.repos.iter().all(|r| r.integrated.is_empty())) && !input.changes.is_empty() {
        out.push("no change records the commit it was integrated as: CI, release and production cannot be joined to a change".into());
    }
    if !gates.is_empty() && !supervised(input.runs, input.since, input.until).is_empty() {
        let slots: Vec<&str> = gates.iter().flat_map(|g| g.slots.iter().map(|s| s.run.as_str())).collect();
        let named = slots.iter().filter(|r| !r.is_empty()).count();
        let ledger: BTreeSet<&str> = input.runs.iter().map(|r| r.id.as_str()).collect();
        let joined = slots.iter().filter(|r| !r.is_empty() && ledger.contains(*r)).count();
        if named == 0 {
            out.push("runs the engine supervised are counted apart from the planner's gates: a gate's check that runs under `forjen run` is in both, and no identifier joins them (the planner does not record the engine's run id: REIN >= 3.2 does)".into());
        } else if joined < slots.len() {
            out.push(format!(
                "{joined} of {} gate slot(s) are joined to the engine run they ran as ({named} name one, {} of those are not in the ledger read); the rest are counted apart and cannot be joined (written by a planner before REIN 3.2, or cached)",
                slots.len(),
                named - joined
            ));
        }
    }
    if input.sessions.is_empty() {
        out.push("no agent session in the lab: time and tokens per change are absent (`forjen lab ingest`)".into());
    }
    out
}

#[cfg(test)]
mod tests;
