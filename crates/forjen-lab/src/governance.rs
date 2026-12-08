//! Who receives the skills a proposal touches. A publication writes the entries of `pack.toml` this
//! module decides, and they are part of what a person reviews: a new skill reaches only the repositories
//! named for it, a consolidation keeps every consumer of the skills it folds together, a retirement never
//! takes a critical skill or one that another active skill relies on.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::lab::ProposalKind;
use forjen_contract::pack::{Distribution, Status};

/// The consumer that means every repository.
pub const EVERYONE: &str = "_all";

/// The skills of a pack as its manifest and its files describe them.
pub struct Pack<'a> {
    /// `[skills.<name>]` entries of `pack.toml`.
    pub entries: &'a BTreeMap<String, Distribution>,
    /// True when the pack holds `skills/<name>/SKILL.md`.
    pub holds: &'a dyn Fn(&str) -> bool,
}

impl Pack<'_> {
    /// The entry of a skill the pack has and distributes or keeps: an explicit one, or the default of a
    /// skill without one.
    fn entry(&self, name: &str) -> Result<Distribution, String> {
        match self.entries.get(name) {
            Some(entry) if entry.status == Status::Retired => Err(format!("{name} is retired in this pack")),
            Some(entry) if (self.holds)(name) => Ok(entry.clone()),
            None if (self.holds)(name) => Ok(Distribution::default()),
            _ => Err(format!("the pack has no skill named {name:?}")),
        }
    }

    /// The same, for a skill whose text the proposal would change.
    fn editable(&self, name: &str) -> Result<Distribution, String> {
        let entry = self.entry(name)?;
        if entry.foreign() {
            return Err(format!("{name} is {}: it changes upstream, not by a proposal here", entry.origin));
        }
        Ok(entry)
    }
}

/// The entries a publication of this proposal writes, by skill. `given` is who receives a new skill.
pub fn entries(kind: ProposalKind, skills: &[String], pack: &Pack, given: Option<&Distribution>) -> Result<BTreeMap<String, Distribution>, String> {
    let Some(first) = skills.first() else {
        return Err("a proposal names at least one skill".into());
    };
    if given.is_some() && kind != ProposalKind::Create {
        return Err("only a new skill is given its consumers: the others keep the ones the pack says".into());
    }
    match kind {
        ProposalKind::Create => create(first, pack, given),
        ProposalKind::Modify => pack.editable(first).map(|_| BTreeMap::new()),
        ProposalKind::Retire => retire(first, pack),
        ProposalKind::Consolidate => consolidate(first, &skills[1..], pack),
    }
}

fn create(name: &str, pack: &Pack, given: Option<&Distribution>) -> Result<BTreeMap<String, Distribution>, String> {
    if pack.entry(name).is_ok() {
        return Err(format!("the pack already has a skill named {name:?}"));
    }
    let Some(given) = given else {
        return Err(format!("a new skill names the repositories or tags that receive it (--consumers): {name} reaches nobody by default"));
    };
    if given.consumers.is_empty() || given.consumers.iter().any(|c| c == EVERYONE) {
        return Err(format!(
            "a new skill starts with the repositories or tags a person named; giving {name} to every repository is a change of its own to pack.toml"
        ));
    }
    if given.status == Status::Retired {
        return Err(format!("{name} cannot be created retired"));
    }
    Ok(BTreeMap::from([(name.to_string(), given.clone())]))
}

fn retire(name: &str, pack: &Pack) -> Result<BTreeMap<String, Distribution>, String> {
    let mut entry = pack.entry(name)?;
    if entry.critical {
        return Err(format!("{name} is critical: a proposal never retires it, whatever its use says"));
    }
    if let Some(user) = entry.used_by.iter().find(|user| pack.entry(user).is_ok()) {
        return Err(format!("{user} relies on {name}: retire or change it first"));
    }
    entry.status = Status::Retired;
    Ok(BTreeMap::from([(name.to_string(), entry)]))
}

/// Several skills into the first: it keeps every repository any of them reached, only the requirements
/// all of them shared, and their dependents; the others are retired.
fn consolidate(target: &str, merged: &[String], pack: &Pack) -> Result<BTreeMap<String, Distribution>, String> {
    if merged.is_empty() || merged.iter().any(|m| m == target) {
        return Err("a consolidation names the skill that stays first, then the ones folded into it".into());
    }
    let mut kept = pack.editable(target)?;
    let mut out = BTreeMap::new();
    let all: BTreeSet<&str> = merged.iter().map(String::as_str).chain([target]).collect();
    for name in merged {
        let mut gone = pack.editable(name)?;
        kept.consumers = union(&kept.consumers, &gone.consumers, |c| c == EVERYONE);
        kept.agents = if kept.agents.is_empty() || gone.agents.is_empty() { Vec::new() } else { union(&kept.agents, &gone.agents, |_| false) };
        kept.requires.retain(|t| gone.requires.contains(t));
        kept.excludes.retain(|t| gone.excludes.contains(t));
        kept.critical |= gone.critical;
        kept.used_by = union(&kept.used_by, &gone.used_by, |_| false);
        gone.status = Status::Retired;
        gone.critical = false;
        gone.used_by.clear();
        out.insert(name.clone(), gone);
    }
    kept.used_by.retain(|user| !all.contains(user.as_str()));
    out.insert(target.to_string(), kept);
    Ok(out)
}

/// Both lists, once each and sorted; the whole of one wins when it holds a value that means "all".
fn union(a: &[String], b: &[String], all: impl Fn(&str) -> bool) -> Vec<String> {
    if let Some(every) = a.iter().chain(b).find(|v| all(v)) {
        return vec![every.clone()];
    }
    a.iter().chain(b).cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(consumers: &[&str]) -> Distribution {
        Distribution { consumers: consumers.iter().map(|c| c.to_string()).collect(), ..Distribution::default() }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn judged(
        kind: ProposalKind,
        skills: &[&str],
        entries: &BTreeMap<String, Distribution>,
        given: Option<&Distribution>,
    ) -> Result<BTreeMap<String, Distribution>, String> {
        let holds = |name: &str| ["a", "b", "c", "vendor"].contains(&name);
        super::entries(kind, &names(skills), &Pack { entries, holds: &holds }, given)
    }

    #[test]
    fn a_new_skill_reaches_only_the_repositories_named_for_it() {
        let none = BTreeMap::new();
        let refused = judged(ProposalKind::Create, &["new"], &none, None).unwrap_err();
        assert!(refused.contains("reaches nobody by default"), "{refused}");
        let everyone = judged(ProposalKind::Create, &["new"], &none, Some(&entry(&["_all"]))).unwrap_err();
        assert!(everyone.contains("change of its own"), "{everyone}");
        let named = judged(ProposalKind::Create, &["new"], &none, Some(&entry(&["backend"]))).unwrap();
        assert_eq!(named["new"].consumers, ["backend"]);
        assert!(judged(ProposalKind::Create, &["a"], &none, Some(&entry(&["backend"]))).unwrap_err().contains("already has"));
        // A retired name can be taken again, for the repositories named now.
        let retired = BTreeMap::from([("a".to_string(), Distribution { status: Status::Retired, ..entry(&["_all"]) })]);
        assert_eq!(judged(ProposalKind::Create, &["a"], &retired, Some(&entry(&["web"]))).unwrap()["a"].consumers, ["web"]);
        assert!(judged(ProposalKind::Modify, &["a"], &none, Some(&entry(&["web"]))).is_err(), "only a new skill is given consumers");
    }

    #[test]
    fn a_retirement_spares_what_is_critical_or_relied_on() {
        let entries = BTreeMap::from([
            ("a".to_string(), Distribution { critical: true, ..entry(&["_all"]) }),
            ("b".to_string(), Distribution { used_by: names(&["c"]), ..entry(&["web"]) }),
        ]);
        assert!(judged(ProposalKind::Retire, &["a"], &entries, None).unwrap_err().contains("critical"));
        assert!(judged(ProposalKind::Retire, &["b"], &entries, None).unwrap_err().contains("c relies on b"));
        let c = judged(ProposalKind::Retire, &["c"], &entries, None).unwrap();
        assert_eq!((c["c"].status, c["c"].consumers.clone()), (Status::Retired, names(&["_all"])), "a skill without an entry had every repository");
        assert!(judged(ProposalKind::Retire, &["gone"], &entries, None).is_err());
    }

    #[test]
    fn a_consolidation_keeps_every_consumer_and_only_shared_requirements() {
        let entries = BTreeMap::from([
            ("a".to_string(), Distribution { requires: names(&["python", "api"]), agents: names(&["claude"]), ..entry(&["backend"]) }),
            (
                "b".to_string(),
                Distribution {
                    requires: names(&["python"]),
                    critical: true,
                    used_by: names(&["c"]),
                    agents: names(&["codex"]),
                    ..entry(&["proxima-api"])
                },
            ),
        ]);
        let out = judged(ProposalKind::Consolidate, &["a", "b"], &entries, None).unwrap();
        assert_eq!(out["a"].consumers, names(&["backend", "proxima-api"]));
        assert_eq!(out["a"].requires, names(&["python"]));
        assert_eq!(out["a"].agents, names(&["claude", "codex"]));
        assert!(out["a"].critical, "folding a critical skill in makes the one that stays critical");
        assert_eq!(out["a"].used_by, names(&["c"]));
        assert_eq!((out["b"].status, out["b"].critical, out["b"].used_by.len()), (Status::Retired, false, 0));
        // Every repository wins over a list.
        let wide = BTreeMap::from([("b".to_string(), entry(&["_all"]))]);
        assert_eq!(judged(ProposalKind::Consolidate, &["a", "b"], &wide, None).unwrap()["a"].consumers, names(&["_all"]));
        assert!(judged(ProposalKind::Consolidate, &["a"], &entries, None).is_err());
    }

    #[test]
    fn a_skill_of_another_source_is_not_changed_here() {
        let entries = BTreeMap::from([("vendor".to_string(), Distribution { origin: "third-party".into(), ..entry(&["_all"]) })]);
        assert!(judged(ProposalKind::Modify, &["vendor"], &entries, None).unwrap_err().contains("upstream"));
        assert!(judged(ProposalKind::Consolidate, &["a", "vendor"], &entries, None).is_err());
        assert_eq!(judged(ProposalKind::Retire, &["vendor"], &entries, None).unwrap()["vendor"].status, Status::Retired, "it can stop being used");
    }
}
