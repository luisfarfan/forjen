//! A person's decision on a proposal, and its publication into the source of its pack. A review is a
//! person's at a terminal of their own, or the fingerprint of the evaluation they read pinned where the
//! command runs; never an agent's, never the author's. A publication writes the candidate's files and the
//! entries of `pack.toml` that were reviewed with them, under a new version, and nothing else.

use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::lab::{Decision, EvalVerdict, Proposal, ProposalKind, ProposalState, Review};
use forjen_lab::proposal;

use super::{candidate, files_of_skills, load, manifest, pack_digest, person, place, save};
use crate::context;
use crate::trust::{self, Asker, Matter};

pub fn review(id: &str, approve: bool, reason: &str, pinned: Option<&str>) -> Result<i32, String> {
    if reason.trim().is_empty() {
        return Err("say why (--reason): the next person reads it".into());
    }
    let mut p = load(id)?;
    if p.state != ProposalState::Evaluated {
        return Err(format!("proposal {id} is {:?}: only an evaluated proposal is reviewed", p.state).to_lowercase());
    }
    let (evaluation, evaluation_digest) = super::judge::current(&p)?;
    // The fingerprint is not handed out in a refusal: a person reads the evaluation (forjen lab proposals
    // ID shows it with its fingerprint) and pins what they read.
    let pin = |_: &str| format!("forjen lab review {id} --fingerprint <the evaluation fingerprint `forjen lab proposals {id}` shows> …");
    let matter = Matter {
        act: "review a proposal",
        of: "this evaluation",
        here: "Review it in a terminal of your own (forjen lab proposals, then forjen lab review)",
        pin: &pin,
    };
    if approve && evaluation.verdict != EvalVerdict::Pass {
        return Err(format!(
            "its evaluation did not pass ({:?}, evidence {}): it can be rejected, or changed and evaluated again",
            evaluation.verdict,
            evaluation.level.name()
        ));
    }
    let reviewer = person();
    if reviewer.is_empty() || (p.author.kind == "person" && p.author.name == reviewer) {
        return Err(format!("{reviewer:?} wrote this proposal: another person reviews it"));
    }
    let way = trust::person(&Asker::here(), pinned, &evaluation_digest, &matter)?;
    let review = Review {
        schema: forjen_contract::SCHEMA,
        proposal: p.id.clone(),
        candidate: evaluation.candidate.clone(),
        evaluation: evaluation_digest,
        level: evaluation.level,
        decision: if approve { Decision::Approve } else { Decision::Reject },
        reviewer,
        how: way.name().into(),
        at: context::now(),
        reason: reason.trim().into(),
    };
    crate::lab::write_json(&place(id).join("review.json"), &review)?;
    p.state = if approve { ProposalState::Approved } else { ProposalState::Rejected };
    save(&p)?;
    let next = if approve { format!(" Publish it into the pack's source: forjen lab publish {id} --to DIR") } else { String::new() };
    println!("Proposal {id}: {:?} on {} evidence.{next}", p.state, evaluation.level.name());
    Ok(exit::PASS)
}

/// The version after a publication: the minor for what adds or removes a skill, the patch for a change
/// to one.
fn next_version(version: &str, kind: ProposalKind) -> String {
    let mut parts: Vec<u64> = version.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    parts.resize(3, 0);
    if kind == ProposalKind::Modify {
        parts[2] += 1;
    } else {
        parts[1] += 1;
        parts[2] = 0;
    }
    format!("{}.{}.{}", parts[0], parts[1], parts[2])
}

/// A directory FORJEN installs from is never published into: what agents use changes only through
/// `pack add`.
fn refuse_installed(to: &Path) -> Result<PathBuf, String> {
    let to = to.canonicalize().map_err(|e| format!("{}: {e}", to.display()))?;
    let home = context::home().canonicalize().unwrap_or_else(|_| context::home());
    if to.starts_with(&home) {
        return Err(format!("{} is where FORJEN keeps what is installed: publish into the pack's source, then `forjen pack add` it", to.display()));
    }
    Ok(to)
}

/// Checks everything a publication relies on: the review, the evaluation it approved, the candidate, the
/// pack, the suites and the evidence as they were judged.
fn approved(p: &Proposal) -> Result<String, String> {
    let review: Review = crate::lab::read_json(&place(&p.id).join("review.json")).map_err(|_| format!("proposal {} was not reviewed", p.id))?;
    if p.state != ProposalState::Approved || review.decision != Decision::Approve {
        return Err(format!("proposal {} is {:?}: only an approved proposal is published", p.id, p.state));
    }
    let (evaluation, evaluation_digest) = super::judge::current(p)?;
    if review.evaluation != evaluation_digest || review.candidate != candidate(p).1 {
        return Err(format!("proposal {} changed since it was reviewed: evaluate and review it again", p.id));
    }
    Ok(evaluation.pack)
}

pub fn publish(id: &str, to: Option<&Path>) -> Result<i32, String> {
    if let Some(agent) = Asker::here().agent {
        return Err(format!("not published: {agent} is driving this session, and an agent does not publish what a person approved"));
    }
    let mut p = load(id)?;
    let judged_pack = approved(&p)?;
    let to = refuse_installed(to.unwrap_or(Path::new(&p.source)))?;
    let source = crate::pack::source::read(&to)?;
    let text = source.get("pack.toml").ok_or_else(|| format!("{} holds no pack.toml", to.display()))?;
    let current = manifest(&source)?;
    if current.name != p.pack {
        return Err(format!("{} is not the source of pack {}", to.display(), p.pack));
    }
    if proposal::digest(&files_of_skills(&source, &p.skills), &[]) != p.base {
        return Err(format!(
            "the skills of {} changed in {} since this proposal was drafted: draft it again against them",
            p.skills.join(", "),
            to.display()
        ));
    }
    if pack_digest(&source) != judged_pack {
        return Err(format!(
            "{} is not the pack this proposal was judged against (another change reached it since, or it differs from the installed one): \
             draft it against it with --source {}",
            to.display(),
            to.display()
        ));
    }
    let (files, _) = candidate(&p);
    let version = next_version(&current.version, p.kind);
    let manifest = crate::pack::manifest::with_entries(text, "skills", &p.entries, &version)?;
    let mut after = source.clone();
    after.retain(|path, _| !p.removes.contains(path));
    after.extend(files.clone());
    after.insert("pack.toml".into(), manifest.clone());
    crate::pack::validate_pack(&after)?;
    write(&to, &p.removes, files.iter().chain([(&"pack.toml".to_string(), &manifest)]))?;
    p.state = ProposalState::Published;
    save(&p)?;
    println!("Published proposal {id} into {} as {} {version}. Nothing installed changed.", to.display(), p.pack);
    for (skill, entry) in &p.entries {
        println!("  [skills.{skill}] {:?} for {}", entry.status, entry.consumers.join(", "));
    }
    let dir = to.display();
    println!("To distribute it: forjen pack lint {dir}, forjen pack add {dir}, then forjen fleet apply (or forjen update in each repository).");
    Ok(exit::PASS)
}

fn write<'a>(to: &Path, removes: &[String], files: impl Iterator<Item = (&'a String, &'a String)>) -> Result<(), String> {
    // Judged already (the scope check), and checked again where the files are removed.
    if let Some(outside) = removes.iter().find(|p| !p.starts_with("skills/") || forjen_static::safe::relative(p).is_err() || p.contains("..")) {
        return Err(format!("{outside} is outside the pack's skills: refused"));
    }
    for path in removes {
        let _ = std::fs::remove_file(to.join(path));
        // The directories the removal emptied go with it; one still holding a file stays.
        for dir in Path::new(path).ancestors().skip(1).filter(|d| d.starts_with("skills/") && *d != Path::new("skills")) {
            let _ = std::fs::remove_dir(to.join(dir));
        }
    }
    for (path, text) in files {
        crate::materialize::write_atomic(&to.join(path), text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_publication_counts_the_version_up_by_what_it_changes() {
        assert_eq!(next_version("1.4.2", ProposalKind::Modify), "1.4.3");
        for kind in [ProposalKind::Create, ProposalKind::Consolidate, ProposalKind::Retire] {
            assert_eq!(next_version("1.4.2", kind), "1.5.0");
        }
        assert_eq!(next_version("2", ProposalKind::Modify), "2.0.1");
    }
}
