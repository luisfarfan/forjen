//! The quality judgement of a change: two trees of text in, findings out. No process, no clock, no network.

use std::collections::BTreeMap;

use forjen_contract::finding::Finding;

use crate::analyze::analyze_many;
use crate::change::Change;
use crate::change_coverage::{self, Input};
use crate::clones::Snapshot;
use crate::coverage::Coverage;
use crate::diff::{self, Tree};
use crate::policy::Policy;
use crate::ratchet;

pub struct Judged {
    pub findings: Vec<Finding>,
    pub change: Change,
    /// Measured head files per language.
    pub analyzed: BTreeMap<String, u32>,
    /// What this judgement could not see.
    pub limitations: Vec<String>,
    pub base: Snapshot,
    pub head: Snapshot,
}

/// Judges `head` against `base`. Both trees hold the files of known languages; the policy decides which
/// of them the limits apply to.
pub fn judge(policy: &Policy, base: &Tree, head: &Tree) -> Result<Judged, String> {
    judge_covered(policy, base, head, None)
}

/// The same, and with coverage reports: `crap` and `diff-coverage` are judged too, or alone when the
/// reports say so.
pub fn judge_covered(policy: &Policy, base: &Tree, head: &Tree, coverage: Option<&Coverage>) -> Result<Judged, String> {
    let change = diff::compare(base, head);
    let limits = policy.analysis_limits();
    let touched = change.touched();
    // Outside the measured code only what the change touched is read: code that escaped the scope.
    let head_files: Vec<(String, String)> =
        head.iter().filter(|(p, _)| policy.measured(p) || touched.contains(*p)).map(|(p, t)| (p.clone(), t.clone())).collect();
    let head_all = analyze_many(&policy.languages, &head_files, &limits, &policy.cache);
    let differing = change.differing();
    let base_files: Vec<(String, String)> =
        base.iter().filter(|(p, _)| differing.contains(*p) && policy.measured(p)).map(|(p, t)| (p.clone(), t.clone())).collect();
    let mut base_all = analyze_many(&policy.languages, &base_files, &limits, &policy.cache);
    for (path, analysis) in &head_all {
        if base.contains_key(path) && !differing.contains(path) {
            base_all.insert(path.clone(), analysis.clone());
        }
    }
    let mut limitations = Vec::new();
    let mut measured = |all: &Snapshot, note: bool| -> Snapshot {
        let mut out = Snapshot::new();
        for (path, analysis) in all {
            if !policy.measured(path) || analysis.generated {
                continue;
            }
            match &analysis.error {
                Some(error) if note => limitations.push(format!("{path}: not analyzed ({error})")),
                Some(_) => {}
                None => {
                    out.insert(path.clone(), analysis.clone());
                }
            }
        }
        out
    };
    let head_measured = measured(&head_all, true);
    let base_measured = measured(&base_all, false);
    let outside: Snapshot =
        head_all.iter().filter(|(p, _)| touched.contains(*p) && !head_measured.contains_key(*p)).map(|(p, a)| (p.clone(), a.clone())).collect();
    let mut findings = ratchet::evaluate(policy, &base_measured, &head_measured, &change)?;
    findings.extend(ratchet::scope_escapes(policy, &change, &base_measured, &head_measured, &outside));
    if let Some(coverage) = coverage {
        let input = Input { policy, base: &base_measured, head: &head_measured, change: &change, coverage };
        limitations.extend(unmatched(coverage, &base_measured, &head_measured));
        findings = with_coverage(findings, &input);
    }
    findings.sort_by(|a, b| (&a.path, a.line, &a.rule, &a.entity).cmp(&(&b.path, b.line, &b.rule, &b.entity)));
    let mut analyzed = BTreeMap::new();
    for analysis in head_measured.values() {
        *analyzed.entry(analysis.lang.clone()).or_default() += 1;
    }
    Ok(Judged { findings, change, analyzed, limitations, base: base_measured, head: head_measured })
}

/// What the coverage reports add to the findings, or all there is when only coverage is judged.
fn with_coverage(mut findings: Vec<Finding>, input: &Input<'_>) -> Vec<Finding> {
    if input.coverage.only {
        findings.clear();
    }
    findings.extend(change_coverage::findings(input));
    findings
}

/// A report that names no file FORJEN measured judged nothing: say so instead of passing quietly.
fn unmatched(coverage: &Coverage, base: &Snapshot, head: &Snapshot) -> Vec<String> {
    const WHAT: &str =
        "names no file of this repository that FORJEN measures (paths are read relative to the repository root): nothing was judged by it";
    let mut out = Vec::new();
    if change_coverage::names_no_file(&coverage.head, head) {
        out.push(format!("the coverage report {WHAT}"));
    }
    if let Some(report) = &coverage.base
        && change_coverage::names_no_file(report, base)
        && change_coverage::names_no_file(report, head)
    {
        out.push(format!("the base coverage report {WHAT}"));
    }
    out
}
