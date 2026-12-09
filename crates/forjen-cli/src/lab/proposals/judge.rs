//! Judging a proposal and knowing whether a judgement still holds. The evidence a judgement used (the
//! answers to replayed cases) is copied beside the proposal and pinned by its digest, with the candidate,
//! the whole pack, the suites and the evaluator.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::exit;
use forjen_contract::lab::{EvalCheck, EvalVerdict, Evaluation, Proposal, ProposalKind, ProposalState};
use forjen_engine::redact::Shape;
use forjen_lab::evaluate::{self, Answers, Subject};
use forjen_lab::proposal;

use super::{candidate, governed, load, pack_digest, pack_files, place, save};
use crate::context::{self, VERSION};

/// The answers a proposal is judged by, kept beside it: `baseline/<skill>/<case>.md` and
/// `candidate/<skill>/<case>.md`.
fn evidence_dir(id: &str) -> std::path::PathBuf {
    place(id).join("evidence")
}

/// Takes the answers given now, if any, in place of the ones kept; returns the ones to judge by and
/// their digest.
fn evidence(id: &str, given: Option<&Path>) -> Result<(Option<Answers>, String), String> {
    let kept = evidence_dir(id);
    if let Some(given) = given {
        let files = crate::lab::tree(given);
        if files.is_empty() {
            return Err(format!("{}: no answers in it (baseline/<skill>/<case>.md, candidate/<skill>/<case>.md)", given.display()));
        }
        let _ = std::fs::remove_dir_all(&kept);
        // Answers are a model's output: kept as the lab keeps everything from outside, redacted.
        let mut redactor = crate::lab::redactor();
        for (path, text) in &files {
            let clean: String = text
                .split_inclusive('\n')
                .map(|line| {
                    let body = line.trim_end_matches('\n');
                    redactor.line(0, body) + &line[body.len()..]
                })
                .collect();
            crate::materialize::write_atomic(&kept.join(path), clean.as_bytes())?;
        }
    }
    let files = crate::lab::tree(&kept);
    if files.is_empty() {
        return Ok((None, String::new()));
    }
    let side = |name: &str| -> BTreeMap<String, String> {
        files
            .iter()
            .filter_map(|(path, text)| Some((path.strip_prefix(&format!("{name}/"))?.strip_suffix(".md")?.to_string(), text.clone())))
            .collect()
    };
    Ok((Some(Answers { baseline: side("baseline"), candidate: side("candidate") }), proposal::digest(&files, &[])))
}

/// The checks only FORJEN can make: characters a reviewer would not see, the pack's budget of
/// descriptions once the change is made, and that the entries it writes still follow from the pack.
/// The lab's one redaction, asked of every line a proposal brings, whoever wrote it (a person, an
/// extension): a credential fails, a secret's name beside a value that is not one is said.
fn secrets(files: &BTreeMap<String, String>) -> EvalCheck {
    let mut redactor = crate::lab::redactor();
    let (mut held, mut named) = (Vec::new(), Vec::new());
    for (path, text) in files {
        for (index, line) in text.lines().enumerate() {
            match redactor.shape(0, line) {
                Some(Shape::Credential) => held.push(format!("{path}:{}", index + 1)),
                Some(Shape::Named) => named.push(format!("{path}:{}", index + 1)),
                None => {}
            }
        }
    }
    let (verdict, detail) = if held.is_empty() {
        (EvalVerdict::Pass, if named.is_empty() { String::new() } else { format!("names a secret, holds none: {}", named.join(", ")) })
    } else {
        (EvalVerdict::Fail, format!("holds a credential (not shown): {}", held.join(", ")))
    };
    EvalCheck { name: "secrets".into(), verdict, detail }
}

fn own_checks(p: &Proposal, files: &BTreeMap<String, String>, pack: &BTreeMap<String, String>) -> Vec<EvalCheck> {
    let hidden: Vec<String> = files.iter().flat_map(|(path, text)| forjen_static::instructions::scan(path, text)).collect();
    let mut checks = vec![
        EvalCheck {
            name: "hidden".into(),
            verdict: if hidden.is_empty() { EvalVerdict::Pass } else { EvalVerdict::Fail },
            detail: hidden.join("; "),
        },
        secrets(files),
    ];
    let manifest = pack.get("pack.toml").and_then(|t| toml::from_str::<forjen_contract::pack::PackManifest>(t).ok());
    if let Some(budget) = manifest.and_then(|m| m.budgets.description_chars) {
        let mut after = pack.clone();
        after.retain(|path, _| !p.removes.contains(path));
        after.extend(files.clone());
        let used: u64 = crate::lab::skills_of(&p.pack, &after).iter().map(|s| s.description.chars().count() as u64).sum();
        let verdict = if used > budget { EvalVerdict::Fail } else { EvalVerdict::Pass };
        checks.push(EvalCheck { name: "budget".into(), verdict, detail: format!("{used} of {budget} characters of descriptions") });
    }
    let given = (p.kind == ProposalKind::Create).then(|| p.entries.get(&p.skills[0])).flatten();
    let governance = match governed(p.kind, &p.skills, pack, given) {
        Ok(entries) if entries == p.entries => EvalCheck { name: "governance".into(), verdict: EvalVerdict::Pass, detail: String::new() },
        Ok(_) => EvalCheck {
            name: "governance".into(),
            verdict: EvalVerdict::Fail,
            detail: "the entries of pack.toml for these skills changed since the draft: draft it again".into(),
        },
        Err(why) => EvalCheck { name: "governance".into(), verdict: EvalVerdict::Fail, detail: why },
    };
    checks.push(governance);
    checks
}

/// The evaluation of a proposal as its inputs give it now: the candidate, the pack, the suites and the
/// answers kept (or those given, which are kept first). Deterministic: judging the same inputs again gives
/// the same evaluation, which is how a review and a publication check the one on disk.
fn judge(p: &Proposal, answers_dir: Option<&Path>) -> Result<Evaluation, String> {
    let pack = pack_files(&p.pack, &p.source)?;
    let (files, digest) = candidate(p);
    let (suites, suite_digest) = crate::lab::suites(&p.pack)?;
    let (answers, evidence) = evidence(&p.id, answers_dir)?;
    let inventory = crate::lab::skills_of(&p.pack, &pack);
    let subject = Subject { kind: p.kind, skills: &p.skills, files: &files, removes: &p.removes, inventory: &inventory };
    let outcome = evaluate::evaluate(&subject, &suites, answers.as_ref(), own_checks(p, &files, &pack));
    Ok(Evaluation {
        schema: forjen_contract::SCHEMA,
        proposal: p.id.clone(),
        candidate: digest,
        suite: suite_digest,
        evaluator: format!("forjen {VERSION}"),
        at: context::now(),
        pack: pack_digest(&pack),
        evidence,
        checks: outcome.checks,
        comparison: outcome.comparison,
        level: outcome.level,
        required: outcome.required,
        verdict: outcome.verdict,
    })
}

pub fn evaluate(id: &str, answers_dir: Option<&Path>) -> Result<i32, String> {
    let mut p = load(id)?;
    if matches!(p.state, ProposalState::Published | ProposalState::Rejected) {
        return Err(format!("proposal {id} is {:?}: nothing to judge", p.state).to_lowercase());
    }
    let evaluation = judge(&p, answers_dir)?;
    let digest = evaluation.candidate.clone();
    crate::lab::write_json(&place(id).join("evaluation.json"), &evaluation)?;
    let _ = std::fs::remove_file(place(id).join("review.json"));
    p.candidate = digest;
    p.state = ProposalState::Evaluated;
    save(&p)?;
    print(&evaluation);
    Ok(match evaluation.verdict {
        EvalVerdict::Pass => exit::PASS,
        EvalVerdict::Fail => exit::FAIL,
        EvalVerdict::Unable => exit::UNABLE,
    })
}

fn print(evaluation: &Evaluation) {
    for check in &evaluation.checks {
        let detail = if check.detail.is_empty() { String::new() } else { format!(": {}", check.detail) };
        println!("{:<6} {}{detail}", format!("{:?}", check.verdict).to_lowercase(), check.name);
    }
    if let Some(c) = &evaluation.comparison {
        println!(
            "replayed {} case(s): {:.2} → {:.2} (Δ {:+.2}, 95% interval {:+.2}..{:+.2}; {} better, {} worse, sign test p={:.3})",
            c.cases, c.baseline, c.candidate, c.delta, c.low, c.high, c.better, c.worse, c.sign_p
        );
    }
    println!("evidence: {} (this kind of change needs {})", evaluation.level.name(), evaluation.required.name());
    println!(
        "verdict: {:?}. A person decides, at a terminal of their own: forjen lab review {} --approve|--reject --reason \"…\"",
        evaluation.verdict, evaluation.proposal
    );
}

/// The evaluation of a proposal, if it still judges what is on disk, and its digest.
pub(super) fn current(p: &Proposal) -> Result<(Evaluation, String), String> {
    let path = place(&p.id).join("evaluation.json");
    let text = std::fs::read_to_string(&path).map_err(|_| format!("proposal {} was not evaluated: forjen lab evaluate {}", p.id, p.id))?;
    let evaluation: Evaluation = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let stale = |what: &str| Err(format!("{what} changed since proposal {} was evaluated: forjen lab evaluate {}", p.id, p.id));
    if candidate(p).1 != evaluation.candidate {
        return stale("the candidate");
    }
    if pack_digest(&pack_files(&p.pack, &p.source)?) != evaluation.pack {
        return stale("the pack");
    }
    if crate::lab::suites(&p.pack)?.1 != evaluation.suite {
        return stale("the suites of the pack");
    }
    if evidence(&p.id, None)?.1 != evaluation.evidence {
        return stale("the answers it judged");
    }
    if evaluation.evaluator != format!("forjen {VERSION}") {
        return stale("FORJEN");
    }
    // The file says what was judged; judging it again says whether that is so. An evaluation edited
    // after it was written (a verdict changed to pass) is refused, whoever edited it.
    let again = judge(p, None)?;
    let same = again.verdict == evaluation.verdict
        && again.level == evaluation.level
        && again.required == evaluation.required
        && again.checks == evaluation.checks
        && again.comparison == evaluation.comparison;
    if !same {
        return Err(format!("the evaluation kept for proposal {} is not what its inputs give: forjen lab evaluate {}", p.id, p.id));
    }
    Ok((evaluation, proposal::sha256(&text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proposal_that_holds_a_credential_fails_whoever_wrote_it() {
        // Built here, so that no line of this file is in the shape of a credential.
        let value = "7c6b5a49".repeat(3);
        let file = |text: String| BTreeMap::from([("skills/x/SKILL.md".to_string(), text)]);
        assert_eq!(secrets(&file("# x\n\nPlain.\n".into())).verdict, EvalVerdict::Pass);
        let named = secrets(&file("Set the token: `config/token.txt`\n".into()));
        assert!(named.verdict == EvalVerdict::Pass && named.detail.contains("SKILL.md:1"), "{named:?}");
        let held = secrets(&file(format!("# x\n\napi_key = {value}\n")));
        assert!(held.verdict == EvalVerdict::Fail && held.detail.contains("SKILL.md:3") && !held.detail.contains(&value), "{held:?}");
    }
}
