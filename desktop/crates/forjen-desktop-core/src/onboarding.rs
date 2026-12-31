//! Adopting FORJEN in a project, step by step, and what to improve first, from what FORJEN read in it
//! (`check-report`) and whether its commands are approved. Each step names who does it and, where a
//! person must, the command they type; nothing here runs anything.

use crate::i18n::{later, tr, trn};
use crate::trf;
use forjen_contract::report::CheckReport;

/// Where a project stands in its adoption, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Not read yet: nothing is known.
    Unknown,
    /// Read; FORJEN has written nothing.
    Read,
    /// Profile and agents' files installed; the commands not approved yet.
    Installed,
    /// Commands approved by a person: `forjen verify` can judge changes.
    Approved,
}

impl Stage {
    pub fn of(check: Option<&CheckReport>, approved: Option<bool>) -> Stage {
        match (check, approved) {
            (None, _) => Stage::Unknown,
            (Some(c), _) if !c.harness.installed => Stage::Read,
            (Some(_), Some(true)) => Stage::Approved,
            (Some(_), _) => Stage::Installed,
        }
    }

    pub const STEPS: [(Stage, &'static str, &'static str); 4] = [
        (Stage::Unknown, later("Read"), later("FORJEN reads the stack, commands and debt; nothing is run or written.")),
        (
            Stage::Read,
            later("Adopt in shadow mode"),
            later("The profile and agents' files are written locally, outside version control. Previewed, confirmed, reversible."),
        ),
        (Stage::Installed, later("Approve the commands"), later("A person at a terminal approves the commands FORJEN found (`forjen trust`).")),
        (Stage::Approved, later("Verify and version"), later("`forjen verify` judges each change; adopt versioned when the team agrees.")),
    ];
}

/// One thing worth doing, most useful first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub title: String,
    pub why: String,
    /// What a person (or their agent) runs, when there is one.
    pub command: Option<String>,
}

/// What to improve, in order: missing kinds of verification (a change cannot be judged without them),
/// import cycles, the worst hotspots, then the rules with the most debt. A short list: the first few
/// that matter, not everything.
pub fn plan(check: &CheckReport) -> Vec<Step> {
    let mut steps = Vec::new();
    for kind in &check.absent {
        steps.push(Step {
            title: trf!("Add a {kind} command", kind = kind),
            why: trf!("Without one, a change's {kind} cannot be judged: every verdict is partial.", kind = kind),
            command: Some("forjen guide start".to_owned()),
        });
    }
    if check.cycle_count > 0 {
        steps.push(Step {
            title: trn(check.cycle_count as usize, "Break {n} import cycle", "Break {n} import cycles"),
            why: check
                .cycles
                .first()
                .map_or_else(|| tr("Modules that import each other cannot change apart.").to_owned(), |c| trf!("For example {cycle}.", cycle = c.join(" → "))),
            command: Some("forjen guide architecture".to_owned()),
        });
    }
    for h in check.hotspots.iter().take(3) {
        steps.push(Step {
            title: trf!("Simplify {entity} ({path}:{line})", entity = h.entity, path = h.path, line = h.line),
            why: trf!(
                "{metric} {value} over a limit of {limit}, changed {changes} times: complex code that keeps changing.",
                metric = h.metric,
                value = format!("{:.0}", h.value),
                limit = format!("{:.0}", h.limit),
                changes = h.changes
            ),
            command: Some("forjen guide improve".to_owned()),
        });
    }
    let mut debt: Vec<_> = check.debt.iter().filter(|d| d.count > 0).collect();
    debt.sort_by_key(|d| std::cmp::Reverse(d.count));
    for d in debt.into_iter().take(3) {
        steps.push(Step {
            title: trf!("Reduce {rule} ({n} over the limit)", rule = d.rule, n = d.count),
            why: d.worst.first().map_or_else(String::new, |w| trf!("Worst: {entity} in {path}.", entity = w.entity, path = w.path)),
            command: Some(format!("forjen explain {}", d.rule)),
        });
    }
    if check.duplication_groups > 0 {
        steps.push(Step {
            title: trn(check.duplication_groups as usize, "Merge {n} repeated group", "Merge {n} repeated groups"),
            why: tr("The same code in several places changes in several places.").to_owned(),
            command: None,
        });
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(extra: serde_json::Value) -> CheckReport {
        let mut base = serde_json::json!({
            "schema": 1, "tool": {"name": "forjen", "version": "0.4.1"}, "root": "/w", "git": true, "stacks": [],
            "proposals": [], "absent": [], "files": {}, "code_lines": {}, "debt": [], "hotspots": [],
            "duplication_groups": 0, "spread": [], "cycle_count": 0,
            "harness": {"installed": false, "agents": [], "instruction_files": [], "warnings": []}, "limitations": []
        });
        for (k, v) in extra.as_object().unwrap() {
            base[k] = v.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn the_stage_follows_what_was_read_and_approved() {
        assert_eq!(Stage::of(None, Some(true)), Stage::Unknown);
        assert_eq!(Stage::of(Some(&check(serde_json::json!({}))), None), Stage::Read);
        let installed = check(serde_json::json!({"harness": {"installed": true, "agents": [], "instruction_files": [], "warnings": []}}));
        assert_eq!(Stage::of(Some(&installed), Some(false)), Stage::Installed);
        assert_eq!(Stage::of(Some(&installed), None), Stage::Installed, "unknown approval is not approval");
        assert_eq!(Stage::of(Some(&installed), Some(true)), Stage::Approved);
    }

    #[test]
    fn the_plan_puts_missing_verification_first_and_stays_short() {
        let c = check(serde_json::json!({
            "absent": ["test"],
            "cycle_count": 1, "cycles": [["a", "b", "a"]],
            "hotspots": [{"path": "x.rs", "entity": "f", "line": 3, "changes": 9, "metric": "cognitive", "value": 40.0, "limit": 15.0}],
            "debt": [{"rule": "nesting", "count": 2, "worst": []}, {"rule": "cognitive", "count": 7, "worst": []}, {"rule": "params", "count": 0, "worst": []}]
        }));
        let titles: Vec<String> = plan(&c).into_iter().map(|s| s.title).collect();
        assert_eq!(
            titles,
            [
                "Add a test command",
                "Break 1 import cycle",
                "Simplify f (x.rs:3)",
                "Reduce cognitive (7 over the limit)",
                "Reduce nesting (2 over the limit)"
            ]
        );
        assert!(plan(&check(serde_json::json!({}))).is_empty(), "a clean project gets no busywork");
    }
}
