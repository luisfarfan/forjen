//! Judging a candidate: what it may touch, whether it is complete, whether it still reads as a skill, and
//! what the cases of its suite say about it against the skill it replaces. Nothing here runs an agent:
//! replayed cases are judged from answers another process wrote.

pub mod judge;
pub mod route;
pub mod suite;

use std::collections::BTreeMap;

use forjen_contract::lab::{Comparison, EvalCheck, EvalLevel, EvalVerdict, ProposalKind};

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

/// As `pass_or_fail`, with what fails and does not count against the proposal said in the detail, and why.
fn judged(name: &str, problems: Vec<String>, excused: &[String], why: &str) -> EvalCheck {
    let mut check = pass_or_fail(name, problems);
    if !excused.is_empty() {
        let apart = if check.detail.is_empty() { "" } else { "; " };
        check.detail.push_str(&format!("{apart}{why}: {}", excused.join("; ")));
    }
    check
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

/// Where a skill's requests go once the candidate is in: to itself, or for a skill a consolidation folds
/// in, to the skill that stays.
fn home<'a>(subject: &'a Subject, skill: &'a str) -> &'a str {
    match subject.skills.split_first() {
        Some((target, merged)) if subject.kind == ProposalKind::Consolidate && merged.iter().any(|m| m == skill) => target,
        _ => skill,
    }
}

/// The skill's text before and after: today's, and the candidate's (none when it is retired; the text of
/// the skill that stays when it is folded into another).
fn texts<'a>(subject: &'a Subject, skill: &str) -> (Option<&'a str>, Option<&'a str>) {
    let now = |name: &str| subject.inventory.iter().find(|s| s.name == name).map(|s| s.text.as_str());
    let home = home(subject, skill);
    let path = format!("skills/{home}/SKILL.md");
    let after = match subject.files.get(&path) {
        Some(text) => Some(text.as_str()),
        None if subject.removes.contains(&path) => None,
        None => now(home),
    };
    (now(skill), after)
}

/// What the cases of one suite showed: the check, and how many cases hold now that did not before.
struct Judged {
    check: EvalCheck,
    cases: usize,
    gained: usize,
}

/// Cases on the skill's own text: the candidate must satisfy each, and every case today's skill satisfies.
/// In a skill the proposal does not change, a case that fails today is said and does not count against it.
fn document_cases(subject: &Subject, suite: &Suite) -> Judged {
    let (before, after) = texts(subject, &suite.skill);
    let own = subject.skills.contains(&suite.skill);
    let (mut problems, mut known, mut cases, mut gained) = (Vec::new(), Vec::new(), 0, 0);
    for case in suite.cases.iter().filter(|c| c.kind == CaseKind::Document) {
        cases += 1;
        let now = after.map_or(0.0, |text| judge::score(&case.checks, text));
        let was = before.map_or(0.0, |text| judge::score(&case.checks, text));
        if now < 1.0 {
            let said = format!("{}: {:.0}% of its checks hold (today: {:.0}%)", case.id, now * 100.0, was * 100.0);
            if own || was >= 1.0 { problems.push(said) } else { known.push(said) }
        }
        gained += usize::from(now >= 1.0 && was < 1.0 && before.is_some());
    }
    let why = "failing today, in a skill this proposal does not change";
    let check = judged(&format!("document-cases:{}", suite.skill), problems, &known, why);
    Judged { check, cases, gained }
}

/// Cases of requests: where the words of every description lead them, today and with the candidate. Those of
/// a skill the pack does not have, and this proposal does not write, are said and do not count against it:
/// it is still to be created, or it was retired.
fn trigger_cases(subject: &Subject, suite: &Suite) -> Judged {
    let after = route::inventory_after(subject);
    let home = home(subject, &suite.skill);
    let exists = subject.inventory.iter().any(|s| s.name == suite.skill);
    let awaited = !exists && !subject.skills.contains(&suite.skill);
    let (mut problems, mut cases, mut gained) = (Vec::new(), 0, 0);
    for case in suite.cases.iter().filter(|c| c.kind == CaseKind::Trigger) {
        cases += 1;
        let right = |chosen: Option<&str>, owner: &str| match case.expect {
            Expect::Select => chosen == Some(owner),
            Expect::Avoid => chosen != Some(owner),
        };
        let chosen = route::route(&case.query, &after);
        if !right(chosen.as_deref(), home) {
            problems.push(format!("{}: {:?} leads to {}", case.id, case.query, chosen.unwrap_or_else(|| "no skill".into())));
        } else if exists && !right(route::route(&case.query, subject.inventory).as_deref(), &suite.skill) {
            gained += 1;
        }
    }
    let (problems, excused) = if awaited { (Vec::new(), problems) } else { (problems, Vec::new()) };
    let check = judged(&format!("trigger-cases:{}", suite.skill), problems, &excused, "the pack does not have this skill");
    Judged { check, cases, gained }
}

/// Replayed cases of the skills the proposal changes: each answered with today's skill and with the
/// candidate. No case may get worse, and the candidate must not score lower on the whole. An answer is
/// given from its skill's text and the request alone, so the cases of any other skill cannot change. A new
/// skill needs at least one: nothing else shows what an agent does with it.
fn replay_cases(kind: ProposalKind, suites: &[&Suite], answers: Option<&Answers>) -> (EvalCheck, Option<Comparison>) {
    let cases: Vec<(String, &suite::Case)> = suites
        .iter()
        .flat_map(|s| s.cases.iter().filter(|c| c.kind == CaseKind::Replay).map(move |c| (format!("{}/{}", s.skill, c.id), c)))
        .collect();
    if cases.is_empty() && kind == ProposalKind::Create {
        let missing = "a new skill needs a replayed case of its own: add one (forjen lab suite --new) and judge it again with its answers";
        return (check("replay-cases", EvalVerdict::Unable, missing), None);
    }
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

/// The significance a replayed comparison needs to count as an improvement.
pub const IMPROVEMENT_P: f64 = 0.05;

/// What an evaluation of this kind of change must show before a person may approve it: a change to what
/// agents read must not make any case worse; a retirement, that the skills which stay still hold.
pub fn required(kind: ProposalKind) -> EvalLevel {
    if kind == ProposalKind::Retire { EvalLevel::Structural } else { EvalLevel::NoRegression }
}

/// The whole of an evaluation.
pub struct Outcome {
    pub checks: Vec<EvalCheck>,
    pub comparison: Option<Comparison>,
    pub level: EvalLevel,
    pub required: EvalLevel,
    pub verdict: EvalVerdict,
}

/// Cases judged: of the proposal's own skills, of the others, and gained (failed before, pass now).
#[derive(Default)]
struct Tally {
    own: usize,
    other: usize,
    gained: usize,
}

/// The document and trigger cases of the suites judged, each suite's checks pushed in order.
fn cases(subject: &Subject, judged: &[&Suite], checks: &mut Vec<EvalCheck>) -> Tally {
    let mut tally = Tally::default();
    for suite in judged {
        let own = subject.skills.contains(&suite.skill);
        for result in [document_cases(subject, suite), trigger_cases(subject, suite)] {
            *(if own { &mut tally.own } else { &mut tally.other }) += result.cases;
            tally.gained += result.gained;
            checks.push(result.check);
        }
    }
    tally
}

/// The level the evidence reaches, for a candidate that is well formed. A retirement is judged by the
/// cases of the skills that stay; any other change by its own skills' cases.
fn level(kind: ProposalKind, cases_hold: bool, tally: &Tally, comparison: Option<&Comparison>) -> EvalLevel {
    let judged_behaviour = if kind == ProposalKind::Retire { tally.other > 0 } else { tally.own > 0 };
    let better = comparison.is_some_and(|c| c.delta > 0.0 && c.low > 0.0 && c.sign_p < IMPROVEMENT_P);
    if !cases_hold || !judged_behaviour {
        EvalLevel::Structural
    } else if (tally.gained > 0 && kind != ProposalKind::Create) || better {
        EvalLevel::Improvement
    } else {
        EvalLevel::NoRegression
    }
}

/// Every check of an evaluation, the comparison if cases were replayed, the level the evidence reaches
/// and the verdict.
///
/// The suites judged are those of the skills that stay: a retirement is judged by what it leaves to the
/// other skills, never by the cases of the skill it removes, and a consolidation judges the cases of the
/// skills it folds in against the one that stays. Answers are asked only for the skills the proposal
/// changes; requests (`trigger`) are judged over the whole pack, since a new description can take another
/// skill's. `extra` are the checks only the caller can make
/// (characters a reviewer cannot see, the pack's budgets).
pub fn evaluate(subject: &Subject, suites: &[Suite], answers: Option<&Answers>, extra: Vec<EvalCheck>) -> Outcome {
    let mut checks = vec![scope(subject), documents(subject)];
    checks.extend(extra);
    let form = checks.iter().all(|c| c.verdict == EvalVerdict::Pass);
    let retired = |skill: &str| subject.kind == ProposalKind::Retire && subject.skills.iter().any(|s| s == skill);
    let judged: Vec<&Suite> = suites.iter().filter(|s| !retired(&s.skill)).collect();
    let mut tally = cases(subject, &judged, &mut checks);
    let changed: Vec<&Suite> = judged.iter().copied().filter(|s| subject.skills.contains(&s.skill)).collect();
    let (replay, comparison) = replay_cases(subject.kind, &changed, answers);
    tally.own += comparison.as_ref().map_or(0, |c| c.cases as usize);
    checks.push(replay);
    let cases_hold = checks.iter().all(|c| c.verdict == EvalVerdict::Pass);
    let level = if form { level(subject.kind, cases_hold, &tally, comparison.as_ref()) } else { EvalLevel::None };
    let required = required(subject.kind);
    if cases_hold && level < required {
        checks.push(check(
            "level",
            EvalVerdict::Unable,
            format!(
                "the evidence shows {} and a change of this kind needs {}: add cases of its skills (forjen lab suite) and judge it again",
                level.name(),
                required.name()
            ),
        ));
    }
    let verdict = EvalVerdict::of(checks.iter().map(|c| c.verdict));
    Outcome { checks, comparison, level, required, verdict }
}

#[cfg(test)]
mod tests;
