//! Proposals: a candidate change to the skills of a pack, its identity (a digest of exactly what it would
//! write and remove), and the drafts the lab can write alone. A draft says what was observed and marks
//! what a person, or an extension, still has to write: it does not pass an evaluation as it is.

use std::collections::BTreeMap;

use forjen_contract::lab::{Opportunity, ProposalKind};
use sha2::{Digest, Sha256};

use crate::evaluate::DRAFT_MARK;
use crate::opportunity::SkillInfo;

/// The identity of a candidate: every path with its bytes, and every removal, in order.
pub fn digest(files: &BTreeMap<String, String>, removes: &[String]) -> String {
    let mut hasher = Sha256::new();
    for (path, text) in files {
        hasher.update(b"write\0");
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(text.as_bytes());
        hasher.update([0]);
    }
    let mut removes = removes.to_vec();
    removes.sort();
    for path in removes {
        hasher.update(b"remove\0");
        hasher.update(path.as_bytes());
        hasher.update([0]);
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Digest of a whole candidate: its files, its removals, and the entries of `pack.toml` it writes. A
/// candidate without entries keeps the digest of its files.
pub fn candidate(files: &BTreeMap<String, String>, removes: &[String], entries: &BTreeMap<String, forjen_contract::pack::Distribution>) -> String {
    let files = digest(files, removes);
    if entries.is_empty() {
        return files;
    }
    sha256(&format!("{files}\0entries\0{}", serde_json::to_string(entries).unwrap_or_default()))
}

pub fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A proposal's id: when, what, about which skill, and the start of its candidate's digest.
pub fn id(date: &str, kind: ProposalKind, skill: &str, candidate: &str) -> String {
    let kind = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    format!("{date}-{kind}-{skill}-{}", &candidate[..8.min(candidate.len())])
}

/// What a draft writes and removes.
#[derive(Debug, Default, PartialEq)]
pub struct Draft {
    pub files: BTreeMap<String, String>,
    pub removes: Vec<String>,
}

fn skill_path(name: &str) -> String {
    format!("skills/{name}/SKILL.md")
}

fn evidence_list(opportunity: &Opportunity) -> String {
    opportunity.evidence.iter().map(|id| format!("- {id}\n")).collect()
}

fn create(opportunity: &Opportunity) -> Draft {
    let name = &opportunity.skills[0];
    let text = format!(
        "---\nname: {name}\ndescription: {DRAFT_MARK} say in one sentence when an agent should use this procedure.\n---\n\n# {name}\n\n\
         Observed: {}\n\n## Steps\n\n{DRAFT_MARK} write the procedure, why each step is needed and how to tell it worked.\n\n\
         ## Evidence\n\nSessions that repeated it:\n\n{}",
        opportunity.summary,
        evidence_list(opportunity)
    );
    Draft { files: BTreeMap::from([(skill_path(name), text)]), removes: Vec::new() }
}

fn modify(opportunity: &Opportunity, current: &SkillInfo) -> Draft {
    let mut text = current.text.clone();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "\n<!-- {DRAFT_MARK} change this skill for what the sessions below show, then remove this note.\n{}\n{}-->\n",
        opportunity.summary,
        evidence_list(opportunity)
    ));
    Draft { files: BTreeMap::from([(skill_path(&current.name), text)]), removes: Vec::new() }
}

fn consolidate(keep: &SkillInfo, merged: &SkillInfo, files_of_merged: &[String]) -> Draft {
    let mut text = keep.text.clone();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "\n<!-- {DRAFT_MARK} fold in what `{}` says that this skill does not, widen the description to cover its requests, then remove this note. -->\n\n## From {}\n\n{}",
        merged.name,
        merged.name,
        merged.text.split_once("\n---").map_or(merged.text.as_str(), |(_, body)| body.trim_start_matches('-').trim_start())
    ));
    Draft { files: BTreeMap::from([(skill_path(&keep.name), text)]), removes: files_of_merged.to_vec() }
}

/// The draft for an opportunity, from the skills as they are and the files each holds in the pack.
pub fn draft(opportunity: &Opportunity, skills: &[SkillInfo], files_of: &dyn Fn(&str) -> Vec<String>) -> Result<Draft, String> {
    let find = |name: &str| skills.iter().find(|s| s.name == name).ok_or_else(|| format!("no skill named {name:?} in the pack"));
    match opportunity.kind {
        ProposalKind::Create => {
            if skills.iter().any(|s| s.name == opportunity.skills[0]) {
                return Err(format!("the pack already has a skill named {:?}", opportunity.skills[0]));
            }
            Ok(create(opportunity))
        }
        ProposalKind::Modify => Ok(modify(opportunity, find(&opportunity.skills[0])?)),
        ProposalKind::Retire => {
            find(&opportunity.skills[0])?;
            Ok(Draft { files: BTreeMap::new(), removes: files_of(&opportunity.skills[0]) })
        }
        ProposalKind::Consolidate => {
            let [keep, merged] = opportunity.skills.as_slice() else {
                return Err("a consolidation names two skills: the one that stays first".into());
            };
            Ok(consolidate(find(keep)?, find(merged)?, &files_of(merged)))
        }
    }
}

#[cfg(test)]
mod tests {
    use forjen_contract::lab::Basis;

    use super::*;

    fn opportunity(kind: ProposalKind, skills: &[&str]) -> Opportunity {
        Opportunity {
            kind,
            skills: skills.iter().map(|s| s.to_string()).collect(),
            basis: Basis::Measured,
            summary: "seen".into(),
            support: 5,
            evidence: vec!["t:1".into()],
        }
    }

    fn skill(name: &str) -> SkillInfo {
        SkillInfo { name: name.into(), text: format!("---\nname: {name}\ndescription: d\n---\nbody of {name}\n"), ..SkillInfo::default() }
    }

    #[test]
    fn the_digest_is_of_exactly_what_would_change() {
        let files = BTreeMap::from([("skills/a/SKILL.md".to_string(), "x".to_string())]);
        let a = digest(&files, &["skills/b/SKILL.md".into()]);
        assert_eq!(a, digest(&files, &["skills/b/SKILL.md".into()]));
        assert_ne!(a, digest(&files, &[]));
        assert_ne!(a, digest(&BTreeMap::from([("skills/a/SKILL.md".to_string(), "y".to_string())]), &["skills/b/SKILL.md".into()]));
        assert_eq!(id("2026-12-08", ProposalKind::Retire, "a", &a), format!("2026-12-08-retire-a-{}", &a[..8]));
    }

    #[test]
    fn every_draft_that_needs_writing_is_marked_as_a_draft() {
        let skills = [skill("a"), skill("b")];
        let files_of = |name: &str| vec![format!("skills/{name}/SKILL.md"), format!("skills/{name}/references/x.md")];
        for (kind, names) in
            [(ProposalKind::Create, &["flow-x"][..]), (ProposalKind::Modify, &["a"][..]), (ProposalKind::Consolidate, &["a", "b"][..])]
        {
            let draft = draft(&opportunity(kind, names), &skills, &files_of).unwrap();
            assert!(draft.files.values().all(|t| t.contains(DRAFT_MARK)), "{kind:?}");
        }
        let retire = draft(&opportunity(ProposalKind::Retire, &["b"]), &skills, &files_of).unwrap();
        assert_eq!(retire.removes, ["skills/b/SKILL.md", "skills/b/references/x.md"]);
        let merged = draft(&opportunity(ProposalKind::Consolidate, &["a", "b"]), &skills, &files_of).unwrap();
        assert!(merged.files["skills/a/SKILL.md"].contains("body of b") && merged.removes.len() == 2);
    }

    #[test]
    fn a_draft_for_a_skill_that_is_not_there_is_refused() {
        let files_of = |_: &str| Vec::new();
        assert!(draft(&opportunity(ProposalKind::Modify, &["missing"]), &[], &files_of).is_err());
        assert!(draft(&opportunity(ProposalKind::Create, &["a"]), &[skill("a")], &files_of).is_err());
    }
}
