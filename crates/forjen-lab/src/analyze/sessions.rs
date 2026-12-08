//! Insights read from the steps of agent sessions.

use std::collections::BTreeMap;

use forjen_contract::lab::{Basis, CommandKind, Insight, Session, Step};

use super::{evidence, next, troubled};

fn insight(kind: &str, basis: Basis, subject: &str, summary: String, measure: f64, unit: &str, ids: Vec<String>) -> Insight {
    Insight { kind: kind.into(), basis, subject: subject.into(), summary, measure, unit: unit.into(), evidence: ids, next: next(kind) }
}

/// Per command shape: occurrences, seconds, and the sessions they were seen in.
#[derive(Default)]
struct Tally {
    count: u32,
    seconds: f64,
    sessions: Vec<String>,
    /// Each duration, for the measures a few extreme values must not decide.
    durations: Vec<f64>,
}

impl Tally {
    fn add(&mut self, seconds: f64, session: &str) {
        self.count += 1;
        self.seconds += seconds;
        self.durations.push(seconds);
        self.sessions.push(session.to_string());
    }
}

/// Programs that only read the tree: a verification that passed still holds after them.
const READS: &[&str] = &["ls", "find", "rg", "grep", "cat", "head", "tail", "wc", "jq", "tree", "stat", "diff", "pwd", "which", "date", "du", "df"];

/// The value below which a share of the values lies (`0.5`: the median).
fn quantile(sorted: &[f64], share: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

/// A verification that passed and ran again, the same, with no change to a file in between.
fn redundant(sessions: &[Session]) -> Vec<Insight> {
    let mut by_shape: BTreeMap<String, Tally> = BTreeMap::new();
    for session in sessions {
        let mut passed: BTreeMap<&str, bool> = BTreeMap::new();
        for step in &session.steps {
            match step {
                Step::Edit { .. } => passed.clear(),
                Step::Command { shape, kind: CommandKind::Verify, failed, seconds, .. } => {
                    if passed.get(shape.as_str()) == Some(&true) {
                        by_shape.entry(shape.clone()).or_default().add(seconds.unwrap_or(0.0), &session.id);
                    }
                    passed.insert(shape, *failed == Some(false));
                }
                // A command that may change the tree (a rebase, an install, a script) ends the streak too;
                // one that only reads does not.
                Step::Command { kind, shape, .. } if !matches!(kind, CommandKind::Wait | CommandKind::Vcs) && !READS.contains(&shape.as_str()) => {
                    passed.clear()
                }
                _ => {}
            }
        }
    }
    by_shape
        .into_iter()
        .map(|(shape, t)| {
            let summary = format!("`{shape}` passed and ran again {} time(s) with no edit in between ({:.0} s)", t.count, t.seconds);
            insight(
                "redundant-verification",
                Basis::Measured,
                &shape,
                summary,
                t.seconds.max(t.count as f64),
                "seconds",
                evidence(t.sessions.iter().map(String::as_str)),
            )
        })
        .collect()
}

/// Shapes of every command, by kind: what time goes to, rebases, fixed waits, kills for memory.
fn commands(sessions: &[Session]) -> Vec<Insight> {
    let (mut all, mut waits, mut oom): (BTreeMap<String, Tally>, Tally, BTreeMap<String, Tally>) = Default::default();
    let mut rebases: BTreeMap<String, u32> = BTreeMap::new();
    for session in sessions {
        for step in &session.steps {
            let Step::Command { shape, kind, seconds, signals, .. } = step else { continue };
            let secs = seconds.unwrap_or(0.0);
            if let Some(measured) = seconds {
                all.entry(shape.clone()).or_default().add(*measured, &session.id);
            }
            match kind {
                CommandKind::Wait => waits.add(secs, &session.id),
                CommandKind::Rebase => *rebases.entry(session.id.clone()).or_default() += 1,
                _ => {}
            }
            if signals.iter().any(|s| s == "oom") {
                oom.entry(shape.clone()).or_default().add(secs, &session.id);
            }
        }
    }
    let mut out = Vec::new();
    out.extend(slow(all));
    if waits.seconds >= 60.0 {
        let summary = format!("{} fixed wait(s) took {:.0} s", waits.count, waits.seconds);
        out.push(insight("wait", Basis::Measured, "sleep", summary, waits.seconds, "seconds", evidence(waits.sessions.iter().map(String::as_str))));
    }
    for (shape, t) in oom {
        let summary = format!("`{shape}` failed for lack of memory {} time(s), as the output of the failed command said", t.count);
        out.push(insight("oom", Basis::Measured, &shape, summary, f64::from(t.count), "times", evidence(t.sessions.iter().map(String::as_str))));
    }
    let repeated: Vec<(&String, &u32)> = rebases.iter().filter(|(_, n)| **n >= 2).collect();
    if !repeated.is_empty() {
        let total: u32 = repeated.iter().map(|(_, n)| **n).sum();
        let summary = format!("{} session(s) rewrote their branch two or more times ({total} rebases or merges)", repeated.len());
        out.push(insight(
            "rebase",
            Basis::Measured,
            "git rebase",
            summary,
            f64::from(total),
            "rebases",
            evidence(repeated.iter().map(|(id, _)| id.as_str())),
        ));
    }
    out
}

/// The commands that take the most time when they run as they usually do. A call is timed from the call
/// to its result, which can include a person's approval or a session left open: a few such calls would
/// decide a sum, so the measure is the typical time (the median) times the number of runs.
fn slow(all: BTreeMap<String, Tally>) -> Vec<Insight> {
    let mut found: Vec<(String, f64, f64, f64, Tally)> = all
        .into_iter()
        .map(|(shape, mut tally)| {
            tally.durations.sort_by(f64::total_cmp);
            let (median, p95) = (quantile(&tally.durations, 0.5), quantile(&tally.durations, 0.95));
            (shape, median * f64::from(tally.count), median, p95, tally)
        })
        .filter(|(_, typical, median, ..)| *median >= 5.0 && *typical >= 300.0)
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    found
        .into_iter()
        .take(5)
        .map(|(shape, typical, median, p95, t)| {
            let summary = format!(
                "`{shape}` ran {} time(s), {median:.0} s typically and {p95:.0} s at the 95th percentile: about {typical:.0} s in all",
                t.count
            );
            insight("long-command", Basis::Measured, &shape, summary, typical, "seconds", evidence(t.sessions.iter().map(String::as_str)))
        })
        .collect()
}

/// A tool whose calls keep failing across sessions.
fn tool_errors(sessions: &[Session]) -> Vec<Insight> {
    let mut by_tool: BTreeMap<&str, (u32, u32, Vec<&str>)> = BTreeMap::new();
    for session in sessions {
        for (tool, stat) in &session.tools {
            let entry = by_tool.entry(tool).or_default();
            entry.0 += stat.errors;
            entry.1 += stat.calls;
            if stat.errors > 0 {
                entry.2.push(&session.id);
            }
        }
    }
    by_tool
        .into_iter()
        .filter(|(tool, (errors, calls, ids))| *errors >= 5 && ids.len() >= 2 && *calls > 0 && *tool != "Bash")
        .map(|(tool, (errors, calls, ids))| {
            let summary = format!("{errors} of {calls} calls of {tool} ended in an error, in {} session(s)", ids.len());
            insight("tool-errors", Basis::Measured, tool, summary, f64::from(errors), "errors", evidence(ids.into_iter()))
        })
        .collect()
}

/// The least sessions a skill needs before its outcome is compared with the rest.
pub const MIN_SUPPORT: u32 = 5;

/// Skills whose sessions ended in trouble clearly more often than the sessions without them. Seen
/// together, nothing more: the skill may simply be the one used for the hardest work.
fn skill_outcomes(sessions: &[Session]) -> Vec<Insight> {
    let mut with: BTreeMap<&str, (u32, u32, Vec<&str>)> = BTreeMap::new();
    for session in sessions {
        let trouble = troubled(session);
        for (name, _) in session.skills() {
            let entry = with.entry(name).or_default();
            entry.0 += 1;
            if trouble {
                entry.1 += 1;
                entry.2.push(&session.id);
            }
        }
    }
    let all = sessions.len() as u32;
    let all_troubled = sessions.iter().filter(|s| troubled(s)).count() as u32;
    let mut out = Vec::new();
    for (name, (n, bad, ids)) in with {
        let (rest, rest_bad) = (all - n, all_troubled - bad);
        if n < MIN_SUPPORT || rest < MIN_SUPPORT {
            continue;
        }
        let (rate, base) = (f64::from(bad) / f64::from(n), f64::from(rest_bad) / f64::from(rest));
        if rate >= base + 0.2 && bad >= 3 {
            let summary = format!(
                "{bad} of {n} sessions with `{name}` ended in trouble ({:.0}%), against {:.0}% of the {rest} without it; seen together, not shown to cause it",
                rate * 100.0,
                base * 100.0
            );
            out.push(insight("skill-outcome", Basis::Association, name, summary, (rate - base) * 100.0, "points", evidence(ids.into_iter())));
        }
    }
    out
}

pub fn insights(sessions: &[Session]) -> Vec<Insight> {
    let mut out = redundant(sessions);
    out.extend(commands(sessions));
    out.extend(tool_errors(sessions));
    out.extend(skill_outcomes(sessions));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use forjen_contract::lab::{Outcome, ToolStat};

    use super::*;

    pub fn command(at: f64, shape: &str, kind: CommandKind, seconds: f64, failed: bool) -> Step {
        Step::Command { at, shape: shape.into(), kind, seconds: Some(seconds), failed: Some(failed), signals: Vec::new() }
    }

    fn session(id: &str, steps: Vec<Step>) -> Session {
        Session { id: id.into(), source: "t".into(), started: 0.0, ended: 100.0, outcome: Outcome::Completed, steps, ..Session::default() }
    }

    pub fn sample() -> Vec<Session> {
        let verify = |at| command(at, "cargo test", CommandKind::Verify, 120.0, false);
        let mut out = vec![
            session(
                "t:a",
                vec![verify(1.0), verify(2.0), Step::Edit { at: 3.0 }, verify(4.0), command(5.0, "git rebase", CommandKind::Rebase, 2.0, false)],
            ),
            session(
                "t:b",
                vec![command(1.0, "git rebase", CommandKind::Rebase, 1.0, false), command(2.0, "git rebase", CommandKind::Rebase, 1.0, false)],
            ),
            session("t:c", vec![command(1.0, "sleep", CommandKind::Wait, 90.0, false)]),
        ];
        out[2].tools.insert("Read".into(), ToolStat { calls: 10, errors: 6, seconds: 1.0 });
        out[1].tools.insert("Read".into(), ToolStat { calls: 4, errors: 1, seconds: 1.0 });
        out
    }

    #[test]
    fn a_pass_repeated_with_no_change_is_redundant_and_one_after_an_edit_is_not() {
        let found = redundant(&sample());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].subject.as_str(), found[0].measure, found[0].basis), ("cargo test", 120.0, Basis::Measured));
        assert_eq!(found[0].evidence, ["t:a"]);
    }

    #[test]
    fn a_read_between_two_passes_changes_nothing_and_a_script_may() {
        let pass = |at| command(at, "cargo test", CommandKind::Verify, 30.0, false);
        let read = vec![pass(1.0), command(2.0, "grep", CommandKind::Other, 0.1, false), pass(3.0)];
        let script = vec![pass(1.0), command(2.0, "python3", CommandKind::Other, 0.1, false), pass(3.0)];
        assert_eq!(redundant(&[session("t:r", read)]).len(), 1);
        assert!(redundant(&[session("t:s", script)]).is_empty());
    }

    #[test]
    fn a_few_calls_left_waiting_do_not_make_a_fast_command_slow() {
        let mut steps: Vec<Step> = (0..40).map(|i| command(f64::from(i), "tail", CommandKind::Other, 0.1, false)).collect();
        steps.extend((0..3).map(|i| command(50.0 + f64::from(i), "tail", CommandKind::Other, 20_000.0, false)));
        steps.extend((0..30).map(|i| command(60.0 + f64::from(i), "cargo build", CommandKind::Build, 40.0, false)));
        let found = commands(&[session("t:w", steps)]);
        let slow: Vec<(&str, f64)> = found.iter().filter(|i| i.kind == "long-command").map(|i| (i.subject.as_str(), i.measure)).collect();
        assert_eq!(slow, [("cargo build", 1200.0)]);
    }

    #[test]
    fn a_failed_run_repeated_is_a_retry_not_a_redundancy() {
        let steps = vec![command(1.0, "pytest", CommandKind::Verify, 10.0, true), command(2.0, "pytest", CommandKind::Verify, 10.0, false)];
        assert!(redundant(&[session("t:x", steps)]).is_empty());
    }

    #[test]
    fn counts_rebases_waits_and_tool_errors() {
        let found = insights(&sample());
        let kinds: Vec<&str> = found.iter().map(|i| i.kind.as_str()).collect();
        assert!(kinds.contains(&"rebase") && kinds.contains(&"wait") && kinds.contains(&"tool-errors"), "{kinds:?}");
        let rebase = found.iter().find(|i| i.kind == "rebase").unwrap();
        assert_eq!((rebase.measure, rebase.evidence.as_slice()), (2.0, &["t:b".to_string()][..]), "one session rebased twice");
    }

    #[test]
    fn an_association_needs_support_and_says_what_it_is() {
        let failing = |id: &str| {
            let mut s = session(
                id,
                vec![Step::Skill { at: 0.5, name: "deploy".into(), version: String::new() }, command(1.0, "pytest", CommandKind::Verify, 5.0, true)],
            );
            s.outcome = Outcome::Completed;
            s
        };
        let fine = |id: &str| session(id, vec![command(1.0, "pytest", CommandKind::Verify, 5.0, false)]);
        let mut few: Vec<Session> = (0..4).map(|i| failing(&format!("t:f{i}"))).collect();
        few.extend((0..6).map(|i| fine(&format!("t:g{i}"))));
        assert!(skill_outcomes(&few).is_empty(), "four sessions are not enough to compare");
        few.push(failing("t:f4"));
        let found = skill_outcomes(&few);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].basis, Basis::Association);
        assert!(found[0].summary.contains("not shown to cause"));
    }
}
