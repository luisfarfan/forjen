//! Judging a candidate: what it may touch, whether it is complete, whether it still reads as a skill, and
//! what the cases of its suite say about it against the skill it replaces. Nothing here runs an agent:
//! replayed cases are judged from answers another process wrote.

pub mod judge;
pub mod route;
pub mod suite;

use std::collections::BTreeMap;

use forjen_contract::lab::{Comparison, EvalCheck, EvalVerdict, ProposalKind};

use crate::opportunity::SkillInfo;
use suite::{CaseKind, Expect, Suite};

/// The longest description an agent shows in full.
pub const MAX_DESCRIPTION: usize = 1536;
/// What a draft leaves for a person to write. A candidate that still has it is not complete.
pub const DRAFT_MARK: &str = "TODO(forjen)";

/// `name` and `description` of a skill's front matter (single line, quoted, or a folded block).
pub fn front_matter(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    let (mut name, mut description) = (String::new(), String::new());
    let lines: Vec<&str> = rest[..end].lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let Some((key, value)) = line.split_once(':') else { continue };
        if line.starts_with([' ', '\t']) {
            continue;
        }
        let value = value.trim();
        let value = if matches!(value, ">" | "|" | ">-" | "|-") {
            lines[i + 1..].iter().take_while(|l| l.starts_with([' ', '\t'])).map(|l| l.trim()).collect::<Vec<_>>().join(" ")
        } else {
            value.trim_matches(|c| c == '"' || c == '\'').to_string()
        };
        match key.trim() {
            "name" => name = value,
            "description" => description = value,
            _ => {}
        }
    }
    Some((name, description))
}

/// The change under evaluation, as the files it would leave in the pack.
pub struct Subject<'a> {
    pub kind: ProposalKind,
    /// The skills the proposal is about: the only directories it may touch.
    pub skills: &'a [String],
    /// Files the candidate writes (`skills/<name>/…` → text) and files it removes.
    pub files: &'a BTreeMap<String, String>,
    pub removes: &'a [String],
    /// Every skill of the pack as it is today.
    pub inventory: &'a [SkillInfo],
}

/// Answers an agent gave to the replayed cases, keyed `<skill>/<case id>`, with the skill as it is and with
/// the candidate.
#[derive(Default)]
pub struct Answers {
    pub baseline: BTreeMap<String, String>,
    pub candidate: BTreeMap<String, String>,
}

fn check(name: &str, verdict: EvalVerdict, detail: impl Into<String>) -> EvalCheck {
    EvalCheck { name: name.into(), verdict, detail: detail.into() }
}

fn pass_or_fail(name: &str, problems: Vec<String>) -> EvalCheck {
    if problems.is_empty() { check(name, EvalVerdict::Pass, "") } else { check(name, EvalVerdict::Fail, problems.join("; ")) }
}

/// A candidate touches only the directories of its own skills: never a rule, a policy, the pack's
/// manifest or a suite.
fn scope(subject: &Subject) -> EvalCheck {
    let allowed = |path: &str| subject.skills.iter().any(|s| path.starts_with(&format!("skills/{s}/")));
    let outside: Vec<String> = subject.files.keys().chain(subject.removes).filter(|p| !allowed(p) || p.contains("..")).cloned().collect();
    pass_or_fail("scope", outside.into_iter().map(|p| format!("{p} is outside the skills of the proposal")).collect())
}

/// Each `SKILL.md` the candidate writes is complete and reads as a skill.
fn documents(subject: &Subject) -> EvalCheck {
    let mut problems = Vec::new();
    for (path, text) in subject.files.iter().filter(|(p, _)| p.ends_with("/SKILL.md")) {
        let dir = path.trim_end_matches("/SKILL.md").rsplit('/').next().unwrap_or("");
        match front_matter(text) {
            None => problems.push(format!("{path}: no front matter")),
            Some((name, description)) => {
                if name != dir {
                    problems.push(format!("{path}: name {name:?} is not its directory {dir:?}"));
                }
                if description.is_empty() || description.chars().count() > MAX_DESCRIPTION {
                    problems.push(format!("{path}: the description is empty or longer than {MAX_DESCRIPTION} characters"));
                }
            }
        }
    }
    for (path, text) in subject.files {
        if text.contains(DRAFT_MARK) {
            problems.push(format!("{path} is a draft: it still has {DRAFT_MARK} for a person to write"));
        }
    }
    pass_or_fail("document", problems)
}

/// The skill's text before and after: today's, and the candidate's (none when it is retired).
fn texts<'a>(subject: &'a Subject, skill: &str) -> (Option<&'a str>, Option<&'a str>) {
    let path = format!("skills/{skill}/SKILL.md");
    let before = subject.inventory.iter().find(|s| s.name == skill).map(|s| s.text.as_str());
    let after = match subject.files.get(&path) {
        Some(text) => Some(text.as_str()),
        None if subject.removes.contains(&path) => None,
        None => before,
    };
    (before, after)
}

/// Cases on the skill's own text: the candidate must satisfy each, and every case today's skill satisfies.
fn document_cases(subject: &Subject, suite: &Suite) -> EvalCheck {
    let (before, after) = texts(subject, &suite.skill);
    let mut problems = Vec::new();
    for case in suite.cases.iter().filter(|c| c.kind == CaseKind::Document) {
        let now = after.map_or(0.0, |text| judge::score(&case.checks, text));
        let was = before.map_or(0.0, |text| judge::score(&case.checks, text));
        if now < 1.0 && (subject.kind != ProposalKind::Retire || was >= 1.0) {
            problems.push(format!("{}: {:.0}% of its checks hold (today: {:.0}%)", case.id, now * 100.0, was * 100.0));
        }
    }
    pass_or_fail(&format!("document-cases:{}", suite.skill), problems)
}

/// Cases of requests: where the words of every description lead them, today and with the candidate.
fn trigger_cases(subject: &Subject, suite: &Suite) -> EvalCheck {
    let after = route::inventory_after(subject);
    let mut problems = Vec::new();
    for case in suite.cases.iter().filter(|c| c.kind == CaseKind::Trigger) {
        let chosen = route::route(&case.query, &after);
        let right = match case.expect {
            Expect::Select => chosen.as_deref() == Some(suite.skill.as_str()),
            Expect::Avoid => chosen.as_deref() != Some(suite.skill.as_str()),
        };
        if !right {
            problems.push(format!("{}: {:?} leads to {}", case.id, case.query, chosen.unwrap_or_else(|| "no skill".into())));
        }
    }
    pass_or_fail(&format!("trigger-cases:{}", suite.skill), problems)
}

/// Replayed cases: each answered with today's skill and with the candidate. No case may get worse, and
/// the candidate must not score lower on the whole.
fn replay_cases(suites: &[&Suite], answers: Option<&Answers>) -> (EvalCheck, Option<Comparison>) {
    let cases: Vec<(String, &suite::Case)> = suites
        .iter()
        .flat_map(|s| s.cases.iter().filter(|c| c.kind == CaseKind::Replay).map(move |c| (format!("{}/{}", s.skill, c.id), c)))
        .collect();
    if cases.is_empty() {
        return (check("replay-cases", EvalVerdict::Pass, "no replayed case"), None);
    }
    let Some(answers) = answers else {
        return (check("replay-cases", EvalVerdict::Unable, format!("{} replayed case(s) and no answers to judge", cases.len())), None);
    };
    let missing: Vec<&str> = cases
        .iter()
        .filter(|(key, _)| !answers.baseline.contains_key(key) || !answers.candidate.contains_key(key))
        .map(|(key, _)| key.as_str())
        .collect();
    if !missing.is_empty() {
        return (check("replay-cases", EvalVerdict::Unable, format!("no answer for {}", missing.join(", "))), None);
    }
    let (before, after): (Vec<f64>, Vec<f64>) =
        cases.iter().map(|(key, c)| (judge::score(&c.checks, &answers.baseline[key]), judge::score(&c.checks, &answers.candidate[key]))).unzip();
    let paired = crate::stats::paired(&before, &after);
    let regressed: Vec<&str> = cases.iter().zip(before.iter().zip(&after)).filter(|(_, (b, a))| a < b).map(|((key, _), _)| key.as_str()).collect();
    let comparison = Comparison {
        cases: paired.cases as u32,
        baseline: paired.baseline,
        candidate: paired.candidate,
        delta: paired.delta,
        low: paired.interval.0,
        high: paired.interval.1,
        better: paired.better as u32,
        worse: paired.worse as u32,
        sign_p: paired.sign_p,
    };
    let verdict = if regressed.is_empty() && paired.delta >= 0.0 { EvalVerdict::Pass } else { EvalVerdict::Fail };
    let detail = if regressed.is_empty() { String::new() } else { format!("worse on {}", regressed.join(", ")) };
    (check("replay-cases", verdict, detail), Some(comparison))
}

/// Every check of an evaluation, the comparison if cases were replayed, and the verdict.
///
/// The suites judged are those of the skills that stay: a retirement is judged by what it leaves to the
/// other skills, never by the cases of the skill it removes. `extra` are the checks only the caller can
/// make (characters a reviewer cannot see, the pack's budgets).
pub fn evaluate(
    subject: &Subject,
    suites: &[Suite],
    answers: Option<&Answers>,
    extra: Vec<EvalCheck>,
) -> (Vec<EvalCheck>, Option<Comparison>, EvalVerdict) {
    let mut checks = vec![scope(subject), documents(subject)];
    let retired = |skill: &str| subject.kind == ProposalKind::Retire && subject.skills.iter().any(|s| s == skill);
    let judged: Vec<&Suite> = suites.iter().filter(|s| !retired(&s.skill)).collect();
    for suite in &judged {
        checks.push(document_cases(subject, suite));
        checks.push(trigger_cases(subject, suite));
    }
    let own = judged.iter().any(|s| subject.skills.contains(&s.skill));
    if !own && subject.kind != ProposalKind::Retire {
        checks.push(check("suite", EvalVerdict::Unable, "no suite of cases for the skills of this proposal: only their form was judged"));
    }
    let (replay, comparison) = replay_cases(&judged, answers);
    checks.push(replay);
    checks.extend(extra);
    let verdict = EvalVerdict::of(checks.iter().map(|c| c.verdict));
    (checks, comparison, verdict)
}

#[cfg(test)]
mod tests;
