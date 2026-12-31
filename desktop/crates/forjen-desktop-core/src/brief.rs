//! The Overview's answers for the organization chosen, from documents FORJEN already gave: which of its
//! repositories need a person, and why its checks take the time they take. A document not read gives no
//! answer, never a zero.

use crate::i18n::{tr, trn};
use crate::trf;
use std::path::{Component, Path, PathBuf};

use forjen_contract::harness::{Conflict, HarnessRepo, HarnessReport, HarnessState};

use crate::certify::{CertificationSet, Certified, RepoCertification};
use crate::model::org::Bottleneck;
use crate::overview::{Alert, Level, Target};

/// How many of one kind are said one by one; more are one line that counts them.
const ONE_BY_ONE: usize = 2;

/// The folder's name, as every screen calls the repository.
fn name(repo: &HarnessRepo) -> String {
    let path = repo.new_path.as_deref().unwrap_or(&repo.path);
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The first names and how many more: "api, web, search and 4 more".
pub fn names(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] if list.len() <= 3 => trf!("{first} and {last}", first = first.join(", "), last = last),
        _ => trf!("{first} and {n} more", first = list[..3].join(", "), n = list.len() - 3),
    }
}

/// One line for each while they are few, else one line for all of them.
fn say<T>(list: &[T], one: impl Fn(&T) -> (String, String), many: impl FnOnce(&[T]) -> (String, String)) -> Vec<(String, String)> {
    if list.len() <= ONE_BY_ONE { list.iter().map(one).collect() } else { vec![many(list)] }
}

/// What needs a person in the organization's harness: conflicts nobody decided, then the repositories that
/// do not follow it, by state.
pub fn harness_alerts(org: &str, report: &HarnessReport) -> Vec<Alert> {
    let of = |s: HarnessState| report.repos.iter().filter(|r| r.state == s).collect::<Vec<_>>();
    let all = |list: &[&HarnessRepo]| names(&list.iter().map(|r| name(r)).collect::<Vec<_>>());
    let undecided: Vec<&Conflict> = report.conflicts.iter().filter(|c| !c.resolved).collect();
    let mut said = say(
        &undecided,
        |c| conflict(c),
        |list| {
            let ids: Vec<String> = list.iter().map(|c| c.id.clone()).collect();
            (trf!("{n} conflicts between repositories", n = list.len()), trf!("Someone has to decide each one: {ids}.", ids = names(&ids)))
        },
    );
    said.extend(say(
        &of(HarnessState::Drift),
        |r| {
            let detail = match r.changes.len() {
                0 => tr("An update would bring it up to date.").to_owned(),
                n => trn(
                    n,
                    "An update would make {n} change. Repositories shows each one.",
                    "An update would make {n} changes. Repositories shows each one.",
                ),
            };
            (trf!("{repo} is behind the standard", repo = name(r)), detail)
        },
        |list| {
            (
                trf!("{n} repositories are behind the standard", n = list.len()),
                trf!("An update would bring them up to date: {repos}.", repos = all(list)),
            )
        },
    ));
    said.extend(say(
        &of(HarnessState::Unable),
        |r| {
            (
                trf!("{repo} can’t be checked", repo = name(r)),
                r.problems.first().map_or_else(|| tr("Repositories says why.").to_owned(), |p| trf!("FORJEN says: {why}.", why = p)),
            )
        },
        |list| (trf!("{n} repositories can’t be checked", n = list.len()), trf!("Repositories says why for each: {repos}.", repos = all(list))),
    ));
    said.extend(say(
        &of(HarnessState::Moved),
        |r| {
            let to = r.new_path.as_deref().unwrap_or(tr("another folder"));
            let detail = trf!("It is now in {to}. The list of repositories still has {path}.", to = to, path = r.path);
            (trf!("{repo} moved to another folder", repo = name(r)), detail)
        },
        |list| {
            (
                trf!("{n} repositories moved to another folder", n = list.len()),
                trf!("The list of repositories has their old paths: {repos}.", repos = all(list)),
            )
        },
    ));
    if let Some(first) = report.problems.first() {
        let n = report.problems.len();
        said.push((trn(n, "{n} problem in the organization’s harness", "{n} problems in the organization’s harness"), first.clone()));
    }
    said.into_iter().map(|(title, detail)| attention(org, title, detail, Target::Repositories)).collect()
}

fn attention(org: &str, title: String, detail: String, target: Target) -> Alert {
    Alert { level: Level::Attention, machine: org.to_owned(), title, detail, target }
}

/// A conflict in words, from its id (`skill:deploy`, `policy:api:mode`).
pub fn conflict(c: &Conflict) -> (String, String) {
    let (kind, what) = c.id.split_once(':').unwrap_or(("", &c.id));
    let between = names(&c.between);
    match kind {
        "skill" | "rule" | "command" => {
            let n = if c.between.len() == 2 { tr("Two").to_owned() } else { c.between.len().to_string() };
            let title = match kind {
                "skill" => trf!("{n} versions of the {what} skill", n = n, what = what),
                "rule" => trf!("{n} versions of the {what} rule", n = n, what = what),
                _ => trf!("{n} versions of the {what} command", n = n, what = what),
            };
            (title, trf!("In {between}. Someone has to choose which one stays.", between = between))
        }
        "policy" => {
            let (repo, rule) = what.split_once(':').unwrap_or((what, "profile"));
            (
                trf!("{repo} disagrees with the organization on {rule}", repo = repo, rule = rule),
                tr("Someone has to decide which one is right.").to_owned(),
            )
        }
        "identity" => (
            tr("The same repository is in several folders").to_owned(),
            trf!("In {between}. Someone has to choose which one counts.", between = between),
        ),
        _ => (trf!("Undecided conflict: {id}", id = c.id), trf!("Between {between}.", between = between)),
    }
}

/// Whether `cert` is the repository the harness lists at `path` (relative to the harness root).
fn is_at(cert: &RepoCertification, path: &str) -> bool {
    let tail: PathBuf = Path::new(path).components().filter(|c| matches!(c, Component::Normal(_))).collect();
    cert.path.ends_with(tail)
}

/// Repositories whose current code FORJEN could not judge, besides those the harness already says it
/// cannot check: one cause is one line.
pub fn certification_alerts(org: &str, set: &CertificationSet, harness: Option<&HarnessReport>) -> Vec<Alert> {
    let said = |c: &RepoCertification| harness.is_some_and(|h| h.repos.iter().any(|r| r.state == HarnessState::Unable && is_at(c, &r.path)));
    let blocked: Vec<(&str, &str)> = set
        .repos
        .iter()
        .filter(|r| !said(r))
        .filter_map(|r| match &r.state {
            Certified::NotJudged(why) => Some((r.name.as_str(), why.as_str())),
            _ => None,
        })
        .collect();
    say(
        &blocked,
        |(name, why)| (trf!("The code of {name} can’t be checked", name = name), trf!("FORJEN says: {why}", why = why)),
        |list| {
            let all: Vec<String> = list.iter().map(|(n, _)| (*n).to_owned()).collect();
            (
                trf!("The code of {n} repositories can’t be checked", n = list.len()),
                trf!("Repositories says why for each: {repos}.", repos = names(&all)),
            )
        },
    )
    .into_iter()
    .map(|(title, detail)| attention(org, title, detail, Target::Repositories))
    .collect()
}

/// Why a check costs its time, in a sentence. A kind FORJEN may add later keeps its own word.
pub fn why_slow(b: &Bottleneck) -> String {
    let runs = trn(b.runs as usize, "{n} run", "{n} runs");
    match b.kind.as_str() {
        "slow" if b.runs > 0 => trf!("Slow: about {time} each time", time = crate::fmt::seconds(b.hours * 3600.0 / f64::from(b.runs))),
        "slow" => tr("Slow").to_owned(),
        "waiting" => trf!("Waits for its turn: {runs}", runs = runs),
        "failing" => trf!("Fails: {runs}", runs = runs),
        "flaky" => tr("Unreliable: it fails and passes on the same code").to_owned(),
        "repeated" => trf!("Repeated: {runs} on code already proven", runs = runs),
        other => format!("{other}: {runs}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(path: &str, state: HarnessState) -> HarnessRepo {
        HarnessRepo { path: path.into(), id: None, state, new_path: None, changes: vec![], problems: vec![] }
    }

    fn report(repos: Vec<HarnessRepo>) -> HarnessReport {
        HarnessReport {
            schema: 1,
            forjen: "0.13.0".into(),
            org: "acme".into(),
            state: HarnessState::Current,
            repos,
            conflicts: vec![],
            problems: vec![],
        }
    }

    fn titles(alerts: &[Alert]) -> Vec<&str> {
        alerts.iter().map(|a| a.title.as_str()).collect()
    }

    #[test]
    fn a_few_repositories_are_named_and_many_are_one_line() {
        use HarnessState::{Absent, Current, Drift, Unable};
        assert!(harness_alerts("acme", &report(vec![repo("../a", Current), repo("../z", Absent)])).is_empty());
        let few = harness_alerts("acme", &report(vec![repo("../b", Drift), repo("../c", Drift), repo("../d", Unable)]));
        assert_eq!(titles(&few), ["b is behind the standard", "c is behind the standard", "d can’t be checked"]);
        assert!(few.iter().all(|a| a.target == Target::Repositories && a.level == Level::Attention));
        let many = harness_alerts("acme", &report(["a", "b", "c", "d", "e"].iter().map(|n| repo(&format!("../{n}"), Drift)).collect()));
        assert_eq!(titles(&many), ["5 repositories are behind the standard"]);
        assert!(many[0].detail.contains("a, b, c and 2 more"), "{}", many[0].detail);
    }

    #[test]
    fn a_conflict_is_said_in_words_until_someone_decides_it() {
        let conflict = |id: &str, resolved| Conflict { id: id.into(), between: vec!["api".into(), "web".into()], resolved };
        let mut r = report(vec![]);
        r.conflicts = vec![conflict("skill:deploy", false), conflict("rule:naming", true), conflict("policy:api:mode", false)];
        let alerts = harness_alerts("acme", &r);
        assert_eq!(titles(&alerts), ["Two versions of the deploy skill", "api disagrees with the organization on mode"]);
        assert!(alerts[0].detail.starts_with("In api and web."), "{}", alerts[0].detail);
    }

    #[test]
    fn a_repository_the_harness_cannot_check_is_not_said_twice() {
        let cert = |name: &str| RepoCertification {
            name: name.into(),
            path: PathBuf::from("/work").join(name),
            state: Certified::NotJudged("no git".into()),
        };
        let set = CertificationSet { org: Some("acme".into()), repos: vec![cert("billing"), cert("web")], listed: 2 };
        let harness = report(vec![repo("../billing", HarnessState::Unable), repo("../web", HarnessState::Current)]);
        assert_eq!(titles(&certification_alerts("acme", &set, Some(&harness))), ["The code of web can’t be checked"]);
        assert_eq!(certification_alerts("acme", &set, None).len(), 2, "without the harness's word, each is said");
    }

    #[test]
    fn the_cost_of_a_check_is_said_in_plain_words() {
        let b = |kind: &str, hours: f64, runs: u32| Bottleneck { kind: kind.into(), hours, runs, ..Default::default() };
        assert_eq!(why_slow(&b("slow", 9.0, 60)), "Slow: about 9m 00s each time");
        assert_eq!(why_slow(&b("slow", 9.0, 0)), "Slow", "no run counted: no average made up");
        assert_eq!(why_slow(&b("repeated", 1.0, 7)), "Repeated: 7 runs on code already proven");
        assert_eq!(why_slow(&b("someday", 1.0, 1)), "someday: 1 run");
    }
}
