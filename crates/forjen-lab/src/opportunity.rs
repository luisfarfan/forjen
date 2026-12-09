//! Opportunities: what the sessions suggest about the skills, before anyone writes a change. Four kinds,
//! each with the evidence and the support it rests on:
//!
//! - **retire**: a skill no session invoked over a long window of sessions that had it available. Not
//!   being invoked is not being useless (a skill may be read without an invocation, or be needed
//!   rarely): it is a question for a person, never asked about a critical skill;
//! - **consolidate**: two skills whose descriptions say nearly the same (words, not meaning);
//! - **modify**: a skill whose sessions end in trouble clearly more often (an association);
//! - **create**: a sequence of commands many sessions repeat that no skill speaks of.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::lab::{Availability, Basis, CommandKind, Opportunity, ProposalKind, Session, Step};

use crate::similarity;

/// A skill as the lab knows it: where it comes from and what it says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillInfo {
    pub pack: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// The whole text of its `SKILL.md`.
    pub text: String,
    /// The pack says the team cannot go without it.
    pub critical: bool,
}

/// The thresholds of detection. The defaults are a starting point; a lab can set its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Thresholds {
    /// Sessions that had a skill available a window needs before an unused skill is a candidate to retire.
    pub retire_min_sessions: u32,
    /// Days a window needs before an unused skill is a candidate to retire.
    pub retire_min_days: f64,
    pub consolidate_similarity: f64,
    /// Distinct sessions that repeat a sequence before it is a candidate skill.
    pub create_min_sessions: u32,
    pub create_lengths: (usize, usize),
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds { retire_min_sessions: 30, retire_min_days: 60.0, consolidate_similarity: 0.5, create_min_sessions: 5, create_lengths: (3, 5) }
    }
}

/// The base name of a skill as an agent names it: `plugin:name` is `name`.
fn base(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The sessions known to have had the skill available.
/// The sessions recorded, when they started, as having this skill of this pack available. A reading taken
/// when a session was read is an inference, and a skill of the same name from elsewhere (the user's, another
/// pack's) is another skill: neither is evidence that this one went unused.
fn had<'a>(sessions: &'a [Session], skill: &SkillInfo) -> Vec<&'a Session> {
    let observed = |s: &Session| s.availability == Some(Availability::Observed);
    sessions.iter().filter(|s| observed(s) && s.available.iter().any(|a| a.name == skill.name && a.pack == skill.pack)).collect()
}

fn retire(sessions: &[Session], skills: &[SkillInfo], t: &Thresholds) -> Vec<Opportunity> {
    let mut out = Vec::new();
    for skill in skills.iter().filter(|skill| !skill.critical) {
        let had = had(sessions, skill);
        let (from, to) = had.iter().fold((f64::MAX, 0.0_f64), |(lo, hi), s| (lo.min(s.started), hi.max(s.ended)));
        let days = if had.is_empty() { 0.0 } else { (to - from) / 86_400.0 };
        // Invoked in any session, recorded or not, is used.
        let invoked = sessions.iter().any(|s| s.skills().iter().any(|(name, _)| base(name) == skill.name));
        if (had.len() as u32) < t.retire_min_sessions || days < t.retire_min_days || invoked {
            continue;
        }
        out.push(Opportunity {
            kind: ProposalKind::Retire,
            skills: vec![skill.name.clone()],
            basis: Basis::Measured,
            summary: format!(
                "`{}` was recorded as available, when each started, in {} session(s) over {days:.0} days, and no session read invoked \
                 it. Not invoked is not useless: it may be read without an invocation, or be needed rarely (a release, an incident). A \
                 person decides",
                skill.name,
                had.len()
            ),
            support: had.len() as u32,
            evidence: had.iter().take(10).map(|s| s.id.clone()).collect(),
        });
    }
    out
}

fn consolidate(skills: &[SkillInfo], t: &Thresholds) -> Vec<Opportunity> {
    let words: Vec<BTreeSet<String>> = skills.iter().map(|s| similarity::words(&s.description)).collect();
    let mut out = Vec::new();
    for (i, a) in skills.iter().enumerate() {
        for (j, b) in skills.iter().enumerate().skip(i + 1) {
            let score = similarity::jaccard(&words[i], &words[j]);
            if score >= t.consolidate_similarity {
                out.push(Opportunity {
                    kind: ProposalKind::Consolidate,
                    skills: vec![a.name.clone(), b.name.clone()],
                    basis: Basis::Association,
                    summary: format!("`{}` and `{}` describe themselves with {:.0}% of the same words", a.name, b.name, score * 100.0),
                    support: 0,
                    evidence: Vec::new(),
                });
            }
        }
    }
    out
}

fn modify(insights: &[forjen_contract::lab::Insight], skills: &[SkillInfo]) -> Vec<Opportunity> {
    insights
        .iter()
        .filter(|i| i.kind == "skill-outcome" && skills.iter().any(|s| s.name == base(&i.subject)))
        .map(|i| Opportunity {
            kind: ProposalKind::Modify,
            skills: vec![base(&i.subject).to_string()],
            basis: Basis::Association,
            summary: i.summary.clone(),
            support: i.evidence.len() as u32,
            evidence: i.evidence.clone(),
        })
        .collect()
}

/// Commands that say nothing about a procedure: reading, listing, searching.
fn telling(kind: CommandKind, shape: &str) -> bool {
    const PLAIN: &[&str] = &[
        "ls",
        "cat",
        "head",
        "tail",
        "grep",
        "rg",
        "find",
        "sed",
        "wc",
        "pwd",
        "which",
        "tree",
        "awk",
        "sort",
        "uniq",
        "jq",
        "git status",
        "git diff",
        "git log",
        "git show",
    ];
    kind != CommandKind::Wait && !PLAIN.contains(&shape) && shape != "(script)"
}

/// The telling commands of a session, with consecutive repeats folded (a retried command is one step).
fn sequence(session: &Session) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for step in &session.steps {
        if let Step::Command { shape, kind, .. } = step
            && telling(*kind, shape)
            && out.last() != Some(&shape.as_str())
        {
            out.push(shape);
        }
    }
    out
}

fn create(sessions: &[Session], skills: &[SkillInfo], t: &Thresholds) -> Vec<Opportunity> {
    let mut seen: BTreeMap<Vec<&str>, BTreeSet<&str>> = BTreeMap::new();
    for session in sessions {
        let steps = sequence(session);
        for n in t.create_lengths.0..=t.create_lengths.1 {
            for window in steps.windows(n) {
                let distinct: BTreeSet<&&str> = window.iter().collect();
                if distinct.len() == n {
                    seen.entry(window.to_vec()).or_default().insert(&session.id);
                }
            }
        }
    }
    let covered = |gram: &[&str]| skills.iter().any(|s| gram.iter().all(|shape| s.text.contains(shape)));
    let mut found: Vec<(Vec<&str>, BTreeSet<&str>)> =
        seen.into_iter().filter(|(gram, ids)| ids.len() as u32 >= t.create_min_sessions && !covered(gram)).collect();
    // A longer sequence with the same support says more than the shorter ones inside it.
    let keep: Vec<bool> = found
        .iter()
        .map(|(gram, ids)| {
            !found
                .iter()
                .any(|(other, more)| other.len() > gram.len() && more.len() >= ids.len() && other.windows(gram.len()).any(|w| w == gram.as_slice()))
        })
        .collect();
    let mut kept: Vec<(Vec<&str>, BTreeSet<&str>)> = found.drain(..).zip(keep).filter(|(_, k)| *k).map(|(f, _)| f).collect();
    kept.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    kept.into_iter()
        .take(10)
        .map(|(gram, ids)| Opportunity {
            kind: ProposalKind::Create,
            skills: vec![name_for(&gram)],
            basis: Basis::Measured,
            summary: format!("{} session(s) ran `{}` in this order, and no skill speaks of it", ids.len(), gram.join("` → `")),
            support: ids.len() as u32,
            evidence: crate::analyze::evidence(ids.into_iter()),
        })
        .collect()
}

/// A name for a skill drawn from the commands of its sequence: plain words, joined, at most 48 characters.
pub fn name_for(gram: &[&str]) -> String {
    let mut words: Vec<String> = Vec::new();
    for shape in gram {
        for word in shape.split(' ') {
            let word: String = word.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
            if !word.is_empty() && !words.contains(&word) {
                words.push(word);
            }
        }
    }
    let mut name = String::from("flow");
    for word in words {
        if name.len() + word.len() + 1 > 48 {
            break;
        }
        name.push('-');
        name.push_str(&word);
    }
    name
}

/// Every opportunity, in a fixed order: by kind, then by support.
pub fn find(sessions: &[Session], skills: &[SkillInfo], insights: &[forjen_contract::lab::Insight], t: &Thresholds) -> Vec<Opportunity> {
    let mut out = retire(sessions, skills, t);
    out.extend(consolidate(skills, t));
    out.extend(modify(insights, skills));
    out.extend(create(sessions, skills, t));
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| b.support.cmp(&a.support)).then_with(|| a.skills.cmp(&b.skills)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::sessions_tests::command;

    fn skill(name: &str, description: &str, text: &str) -> SkillInfo {
        SkillInfo {
            pack: "p".into(),
            name: name.into(),
            version: "1.0.0".into(),
            description: description.into(),
            text: text.into(),
            critical: false,
        }
    }

    fn session(id: &str, at: f64, steps: Vec<Step>) -> Session {
        Session { id: id.into(), source: "t".into(), started: at, ended: at + 60.0, steps, ..Session::default() }
    }

    fn available(mut session: Session, names: &[&str]) -> Session {
        session.available =
            names.iter().map(|n| forjen_contract::lab::SkillRef { name: n.to_string(), pack: "p".into(), ..Default::default() }).collect();
        session.available_at = Some(session.started);
        session.availability = Some(Availability::Observed);
        session
    }

    #[test]
    fn a_skill_is_a_candidate_to_retire_only_where_it_was_available_and_never_when_critical() {
        let skills = [skill("used", "x", ""), skill("idle", "y", ""), SkillInfo { critical: true, ..skill("vital", "z", "") }];
        let at = |i: u32| f64::from(i) * 3.0 * 86_400.0;
        let invoked = vec![Step::Skill { at: 0.0, name: "p:used".into(), version: String::new() }];
        let long: Vec<Session> = (0..30).map(|i| available(session(&format!("t:{i}"), at(i), invoked.clone()), &["used", "idle", "vital"])).collect();
        let found = retire(&long, &skills, &Thresholds::default());
        assert_eq!(found.iter().map(|o| o.skills[0].as_str()).collect::<Vec<_>>(), ["idle"], "never the critical one");
        assert!(found[0].summary.contains("Not invoked is not useless") && found[0].evidence.len() == 10);

        let short: Vec<Session> = (0..30).map(|i| available(session(&format!("t:{i}"), f64::from(i), Vec::new()), &["idle"])).collect();
        assert!(retire(&short, &skills, &Thresholds::default()).is_empty(), "thirty sessions in a minute are no window");
        let elsewhere: Vec<Session> = (0..30).map(|i| available(session(&format!("t:{i}"), at(i), Vec::new()), &["used"])).collect();
        assert!(
            retire(&elsewhere, &skills, &Thresholds::default()).iter().all(|o| o.skills[0] != "idle"),
            "sessions that did not have a skill say nothing about it"
        );
        let unknown: Vec<Session> = (0..30).map(|i| session(&format!("t:{i}"), at(i), Vec::new())).collect();
        assert!(retire(&unknown, &skills, &Thresholds::default()).is_empty(), "without knowing what was available, nothing is said");
        let change = |f: &dyn Fn(&mut Session)| -> Vec<Session> {
            long.iter()
                .cloned()
                .map(|mut s| {
                    f(&mut s);
                    s
                })
                .collect()
        };
        let inferred = change(&|s| s.availability = Some(Availability::Inferred));
        assert!(retire(&inferred, &skills, &Thresholds::default()).is_empty(), "inferred when read, not recorded when it started: no evidence");
        let other_pack = change(&|s| s.available.iter_mut().for_each(|a| a.pack = "user-own".into()));
        assert!(retire(&other_pack, &skills, &Thresholds::default()).is_empty(), "a skill of the same name from elsewhere is another skill");
        let mut used_once = long.clone();
        used_once.push(session("t:unrecorded", at(40), vec![Step::Skill { at: 0.0, name: "idle".into(), version: String::new() }]));
        assert!(
            retire(&used_once, &skills, &Thresholds::default()).iter().all(|o| o.skills[0] != "idle"),
            "invoked once, even where availability was not recorded, is used"
        );
    }

    #[test]
    fn close_descriptions_are_proposed_together() {
        let skills = [
            skill("release", "Prepare a release: bump versions, write the changelog and tag it", ""),
            skill("changelog", "Write the changelog for a release and bump the versions", ""),
            skill("deploy", "Diagnose a failing deployment", ""),
        ];
        let found = consolidate(&skills, &Thresholds::default());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].skills, ["release", "changelog"]);
    }

    #[test]
    fn a_sequence_many_sessions_repeat_is_a_candidate_unless_a_skill_covers_it() {
        let flow = |id: &str| {
            session(
                id,
                0.0,
                vec![
                    command(1.0, "pnpm install", CommandKind::Install, 1.0, false),
                    command(2.0, "git status", CommandKind::Vcs, 1.0, false),
                    command(3.0, "orval", CommandKind::Other, 1.0, false),
                    command(4.0, "pnpm test", CommandKind::Verify, 1.0, false),
                    command(5.0, "pnpm test", CommandKind::Verify, 1.0, false),
                ],
            )
        };
        let sessions: Vec<Session> = (0..5).map(|i| flow(&format!("t:{i}"))).collect();
        let found = create(&sessions, &[], &Thresholds::default());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].skills, ["flow-pnpm-install-orval-test"]);
        assert_eq!(found[0].support, 5);
        let covering = skill("generate", "d", "Run `pnpm install`, then `orval`, then `pnpm test`.");
        assert!(create(&sessions, &[covering], &Thresholds::default()).is_empty());
        assert!(create(&sessions[..4], &[], &Thresholds::default()).is_empty(), "four sessions are not enough");
    }
}
