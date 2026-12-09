//! A person's decision on a proposal, and its publication into the source of its pack. A review is a
//! person's at a terminal of their own, or the fingerprint of the evaluation they read pinned where the
//! command runs; never an agent's, never the author's. A publication writes the candidate's files and the
//! entries of `pack.toml` that were reviewed with them, under a new version, and nothing else.

use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::lab::{Decision, EvalVerdict, Evaluation, Proposal, ProposalKind, ProposalState, Review};
use forjen_lab::proposal;

use super::publication::{self, Publication};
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
    p.review = proposal::sha256(&std::fs::read_to_string(place(id).join("review.json")).map_err(|e| e.to_string())?);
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

/// Checks everything a publication relies on, none of it on a file's word: the review is this
/// proposal's, as it was recorded, by a person other than the author, approving the evaluation that
/// judging the inputs again gives; and that evaluation passed, at the level it requires.
pub(super) fn approved(p: &Proposal) -> Result<Evaluation, String> {
    let path = place(&p.id).join("review.json");
    let text = std::fs::read_to_string(&path).map_err(|_| format!("proposal {} was not reviewed", p.id))?;
    let review: Review = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let refuse = |why: &str| Err(format!("proposal {} is not published: {why}", p.id));
    if p.state != ProposalState::Approved || review.decision != Decision::Approve {
        return refuse("only an approved proposal is published");
    }
    if p.review.is_empty() || p.review != proposal::sha256(&text) {
        return refuse("its review is not the one recorded when it was approved");
    }
    if review.proposal != p.id {
        return refuse("its review is of another proposal");
    }
    let author = p.author.kind == "person" && p.author.name == review.reviewer;
    if review.reviewer.is_empty() || author || !matches!(review.how.as_str(), "terminal" | "pinned") {
        return refuse("its review is not a person's other than the author's");
    }
    let (evaluation, evaluation_digest) = super::judge::current(p)?;
    if review.evaluation != evaluation_digest || review.candidate != evaluation.candidate || review.level != evaluation.level {
        return refuse("it changed since it was reviewed: evaluate and review it again");
    }
    if evaluation.verdict != EvalVerdict::Pass || evaluation.level < evaluation.required {
        return refuse(&format!("its evaluation did not pass ({:?}, {} evidence)", evaluation.verdict, evaluation.level.name()).to_lowercase());
    }
    Ok(evaluation)
}

pub fn publish(id: &str, to: Option<&Path>) -> Result<i32, String> {
    if let Some(agent) = Asker::here().agent {
        return Err(format!("not published: {agent} is driving this session, and an agent does not publish what a person approved"));
    }
    // One publication at a time on this machine: two into the same source would each judge the pack as
    // it was before the other wrote.
    let _turn = publication::turn()?;
    let mut p = load(id)?;
    if p.state == ProposalState::Published {
        // A record left by a publication that ended after the proposal was saved is let go.
        publication::end(id)?;
        return Err(format!("proposal {id} is published already"));
    }
    if let Some(interrupted) = publication::interrupted(&p)? {
        return resume(&mut p, &interrupted, to);
    }
    let evaluation = approved(&p)?;
    // What is published is read once, and is the candidate approved, byte for byte.
    let (files, digest) = candidate(&p);
    if digest != evaluation.candidate {
        return Err(format!("proposal {id} changed since it was reviewed: evaluate and review it again"));
    }
    let judged_pack = evaluation.pack;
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
    let version = next_version(&current.version, p.kind);
    let manifest = crate::pack::manifest::with_entries(text, "skills", &p.entries, &version)?;
    let mut after = source.clone();
    after.retain(|path, _| !p.removes.contains(path));
    after.extend(files.clone());
    after.insert("pack.toml".into(), manifest.clone());
    crate::pack::validate_pack(&after)?;
    let mut writes = files.clone();
    writes.insert("pack.toml".into(), manifest);
    let plan = Publication::new(&to, version, digest, writes, p.removes.clone(), &source)?;
    publication::begin(&mut p, &plan, &save)?;
    finish(&mut p, &plan, false)
}

/// Completes a publication that began and did not end. Its record is the one this proposal began (bound
/// by digest), and what it writes was approved then; still, the proposal must be approved now, and the
/// directory must still be a source, not what is installed, read without links.
fn resume(p: &mut Proposal, plan: &Publication, to: Option<&Path>) -> Result<i32, String> {
    if p.state != ProposalState::Approved {
        return Err(format!("proposal {} is not approved: its interrupted publication is not completed", p.id));
    }
    let into = refuse_installed(Path::new(&plan.to))?;
    if let Some(given) = to
        && refuse_installed(given)? != into
    {
        return Err(format!("proposal {} was being published into {}: complete that first", p.id, into.display()));
    }
    crate::pack::source::read(&into)?;
    finish(p, plan, true)
}

/// Writes a publication begun (or begun and interrupted) and checks that the source now holds exactly
/// what was approved before the proposal is called published.
fn finish(p: &mut Proposal, plan: &Publication, resumed: bool) -> Result<i32, String> {
    plan.apply()?;
    plan.check()?;
    p.state = ProposalState::Published;
    p.publication.clear();
    save(p)?;
    publication::end(&p.id)?;
    let to = Path::new(&plan.to);
    let again = if resumed { " (an interrupted publication, completed)" } else { "" };
    println!("Published proposal {} into {} as {} {}{again}. Nothing installed changed.", p.id, to.display(), p.pack, plan.version);
    for (skill, entry) in &p.entries {
        println!("  [skills.{skill}] {:?} for {}", entry.status, entry.consumers.join(", "));
    }
    let dir = to.display();
    println!("To distribute it: forjen pack lint {dir}, forjen pack add {dir}, then forjen fleet apply (or forjen update in each repository).");
    Ok(exit::PASS)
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
