//! Proposals: a change to the skills of one pack, kept in `$FORJEN_HOME/lab/proposals/<id>/` and nowhere
//! else until a person approved it. Each step pins what it judged: the evaluation the candidate's digest
//! and the suites', the review the evaluation's, and publishing checks all three against what is on disk.
//! A candidate edited after it was judged is judged again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::lab::{
    Author, CandidateFile, Decision, EvalCheck, EvalVerdict, Evaluation, Opportunity, Proposal, ProposalKind, ProposalState, Review,
};
use forjen_lab::evaluate::{self, Answers, Subject};
use forjen_lab::proposal;

use crate::context::{self, VERSION};

fn place(id: &str) -> PathBuf {
    super::dir().join("proposals").join(id)
}

fn load(id: &str) -> Result<Proposal, String> {
    if id.is_empty() || id.contains('/') || id.starts_with('.') {
        return Err(format!("{id:?} is not the id of a proposal"));
    }
    super::read_json(&place(id).join("proposal.json")).map_err(|_| format!("no proposal {id:?}: forjen lab proposals"))
}

fn save(p: &Proposal) -> Result<(), String> {
    super::write_json(&place(&p.id).join("proposal.json"), p)
}

/// The candidate as it is on disk now, and its digest.
fn candidate(p: &Proposal) -> (BTreeMap<String, String>, String) {
    let files = super::tree(&place(&p.id).join("files"));
    let digest = proposal::digest(&files, &p.removes);
    (files, digest)
}

/// The files of a pack that belong to some skills.
fn files_of_skills<'a>(files: &'a BTreeMap<String, String>, skills: &[String]) -> BTreeMap<String, String> {
    let owned = |path: &&'a String| skills.iter().any(|s| path.starts_with(&format!("skills/{s}/")));
    files.iter().filter(|(p, _)| owned(p)).map(|(p, t)| (p.clone(), t.clone())).collect()
}

/// Who is proposing: an agent by its own markers, or the person at this account.
fn author() -> Author {
    match forjen_engine::request::agent_marker(&|k| std::env::var(k).ok()) {
        Some(agent) => Author { kind: "agent".into(), name: agent.into() },
        None => Author { kind: "person".into(), name: person() },
    }
}

fn person() -> String {
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default()
}

pub(crate) struct New {
    pub kind: ProposalKind,
    pub pack: String,
    pub skills: Vec<String>,
    pub summary: String,
    pub opportunity: Option<Opportunity>,
    pub author: Author,
    pub files: BTreeMap<String, String>,
    pub removes: Vec<String>,
}

/// Keeps a new proposal, drafted against the pack as this machine has it.
pub(crate) fn create(new: New) -> Result<String, String> {
    if let Some(outside) = new.files.keys().find(|p| !new.skills.iter().any(|s| p.starts_with(&format!("skills/{s}/")))) {
        return Err(format!("{outside}: a proposal writes only inside the directories of its skills ({})", new.skills.join(", ")));
    }
    let pack = crate::pack::local_pack(&new.pack)?;
    let digest = proposal::digest(&new.files, &new.removes);
    let id = proposal::id(&context::today(), new.kind, &new.skills[0], &digest);
    let dir = place(&id);
    if dir.exists() {
        return Err(format!("proposal {id} already exists"));
    }
    for (path, text) in &new.files {
        crate::materialize::write_atomic(&dir.join("files").join(path), text.as_bytes())?;
    }
    let p = Proposal {
        schema: forjen_contract::SCHEMA,
        id: id.clone(),
        kind: new.kind,
        pack: new.pack,
        skills: new.skills.clone(),
        summary: new.summary,
        opportunity: new.opportunity,
        author: new.author,
        created: context::now(),
        state: ProposalState::Draft,
        files: new.files.iter().map(|(path, text)| CandidateFile { path: path.clone(), sha256: proposal::sha256(text) }).collect(),
        removes: new.removes,
        candidate: digest,
        base: proposal::digest(&files_of_skills(&pack, &new.skills), &[]),
    };
    save(&p)?;
    Ok(id)
}

fn files_of(pack: &BTreeMap<String, String>) -> impl Fn(&str) -> Vec<String> + '_ {
    move |skill: &str| pack.keys().filter(|p| p.starts_with(&format!("skills/{skill}/"))).cloned().collect()
}

pub fn from_opportunity(number: usize) -> Result<i32, String> {
    let found: super::analyze::Found = super::read_json(&super::dir().join("opportunities.json"))
        .map_err(|_| "no list of opportunities yet: forjen lab opportunities --pack NAME")?;
    let opportunity = found.list.get(number.wrapping_sub(1)).cloned().ok_or_else(|| format!("the last list has no opportunity {number}"))?;
    let pack = crate::pack::local_pack(&found.pack)?;
    let draft = proposal::draft(&opportunity, &super::skills_of(&found.pack, &pack), &files_of(&pack))?;
    let id = create(New {
        kind: opportunity.kind,
        pack: found.pack,
        skills: opportunity.skills.clone(),
        summary: opportunity.summary.clone(),
        opportunity: Some(opportunity),
        author: author(),
        files: draft.files,
        removes: draft.removes,
    })?;
    println!("Drafted proposal {id} in {}.", place(&id).join("files").display());
    println!("Complete what it marks {}, then: forjen lab evaluate {id}", evaluate::DRAFT_MARK);
    Ok(exit::PASS)
}

pub fn from_dir(dir: &Path, pack: &str, kind: &str, skills: Vec<String>, summary: Option<String>) -> Result<i32, String> {
    let kind: ProposalKind = serde_json::from_value(serde_json::Value::String(kind.into()))
        .map_err(|_| format!("{kind:?}: the kind is create, modify, consolidate or retire"))?;
    if skills.is_empty() {
        return Err("name the skills of the proposal with --skill".into());
    }
    let files = super::tree(dir);
    let current = crate::pack::local_pack(pack)?;
    let removes = match kind {
        ProposalKind::Retire => files_of(&current)(&skills[0]),
        ProposalKind::Consolidate => skills[1..].iter().flat_map(|s| files_of(&current)(s)).collect(),
        _ => Vec::new(),
    };
    let summary = summary.unwrap_or_else(|| format!("{kind:?} {}", skills.join(" + ")).to_lowercase());
    let id = create(New { kind, pack: pack.into(), skills, summary, opportunity: None, author: author(), files, removes })?;
    println!("Kept proposal {id}. Next: forjen lab evaluate {id}");
    Ok(exit::PASS)
}

pub fn list(id: Option<&str>, json: bool) -> Result<i32, String> {
    let mut all = Vec::new();
    match id {
        Some(id) => all.push(load(id)?),
        None => {
            for entry in std::fs::read_dir(super::dir().join("proposals")).into_iter().flatten().flatten() {
                all.extend(load(&entry.file_name().to_string_lossy()).ok());
            }
        }
    }
    all.sort_by(|a, b| a.created.cmp(&b.created));
    if json {
        println!("{}", serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    for p in &all {
        println!("{}  {:?}  {} by {} {}: {}", p.id, p.state, p.pack, p.author.kind, p.author.name, p.summary);
    }
    Ok(exit::PASS)
}

/// Answers to replayed cases: `<dir>/baseline/<skill>/<case>.md` and `<dir>/candidate/<skill>/<case>.md`.
fn answers(dir: &Path) -> Answers {
    let side = |name: &str| -> BTreeMap<String, String> {
        super::tree(&dir.join(name)).into_iter().filter_map(|(path, text)| Some((path.strip_suffix(".md")?.to_string(), text))).collect()
    };
    Answers { baseline: side("baseline"), candidate: side("candidate") }
}

/// The checks only FORJEN can make: characters a reviewer would not see, and the pack's budget of
/// descriptions once the change is made.
fn own_checks(p: &Proposal, files: &BTreeMap<String, String>, pack: &BTreeMap<String, String>) -> Vec<EvalCheck> {
    let hidden: Vec<String> = files.iter().flat_map(|(path, text)| forjen_static::instructions::scan(path, text)).collect();
    let mut checks = vec![EvalCheck {
        name: "hidden".into(),
        verdict: if hidden.is_empty() { EvalVerdict::Pass } else { EvalVerdict::Fail },
        detail: hidden.join("; "),
    }];
    let manifest = pack.get("pack.toml").and_then(|t| toml::from_str::<forjen_contract::pack::PackManifest>(t).ok());
    if let Some(budget) = manifest.and_then(|m| m.budgets.description_chars) {
        let mut after = pack.clone();
        after.retain(|path, _| !p.removes.contains(path));
        after.extend(files.clone());
        let used: u64 = super::skills_of(&p.pack, &after).iter().map(|s| s.description.chars().count() as u64).sum();
        let verdict = if used > budget { EvalVerdict::Fail } else { EvalVerdict::Pass };
        checks.push(EvalCheck { name: "budget".into(), verdict, detail: format!("{used} of {budget} characters of descriptions") });
    }
    checks
}

pub fn evaluate(id: &str, answers_dir: Option<&Path>) -> Result<i32, String> {
    let mut p = load(id)?;
    if matches!(p.state, ProposalState::Published | ProposalState::Rejected) {
        return Err(format!("proposal {id} is {:?}: nothing to judge", p.state).to_lowercase());
    }
    let pack = crate::pack::local_pack(&p.pack)?;
    let (files, digest) = candidate(&p);
    let (suites, suite_digest) = super::suites(&p.pack)?;
    let inventory = super::skills_of(&p.pack, &pack);
    let subject = Subject { kind: p.kind, skills: &p.skills, files: &files, removes: &p.removes, inventory: &inventory };
    let given = answers_dir.map(answers);
    let (checks, comparison, verdict) = evaluate::evaluate(&subject, &suites, given.as_ref(), own_checks(&p, &files, &pack));
    let evaluation = Evaluation {
        schema: forjen_contract::SCHEMA,
        proposal: p.id.clone(),
        candidate: digest.clone(),
        suite: suite_digest,
        evaluator: format!("forjen {VERSION}"),
        at: context::now(),
        checks,
        comparison,
        verdict,
    };
    super::write_json(&place(id).join("evaluation.json"), &evaluation)?;
    let _ = std::fs::remove_file(place(id).join("review.json"));
    p.candidate = digest;
    p.state = ProposalState::Evaluated;
    save(&p)?;
    for check in &evaluation.checks {
        println!(
            "{:<6} {}{}",
            format!("{:?}", check.verdict).to_lowercase(),
            check.name,
            if check.detail.is_empty() { String::new() } else { format!(": {}", check.detail) }
        );
    }
    if let Some(c) = &evaluation.comparison {
        println!(
            "replayed {} case(s): {:.2} → {:.2} (Δ {:+.2}, 95% interval {:+.2}..{:+.2}; {} better, {} worse, sign test p={:.3})",
            c.cases, c.baseline, c.candidate, c.delta, c.low, c.high, c.better, c.worse, c.sign_p
        );
    }
    println!("verdict: {:?}. A person decides: forjen lab review {id} --approve|--reject --reason \"…\"", evaluation.verdict);
    Ok(match evaluation.verdict {
        EvalVerdict::Pass => exit::PASS,
        EvalVerdict::Fail => exit::FAIL,
        EvalVerdict::Unable => exit::UNABLE,
    })
}

/// The evaluation of a proposal, if it still judges what is on disk.
fn current_evaluation(p: &Proposal) -> Result<(Evaluation, String), String> {
    let path = place(&p.id).join("evaluation.json");
    let text = std::fs::read_to_string(&path).map_err(|_| format!("proposal {} was not evaluated: forjen lab evaluate {}", p.id, p.id))?;
    let evaluation: Evaluation = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let stale = |what: &str| Err(format!("{what} changed since proposal {} was evaluated: forjen lab evaluate {}", p.id, p.id));
    if candidate(p).1 != evaluation.candidate {
        return stale("the candidate");
    }
    if super::suites(&p.pack)?.1 != evaluation.suite {
        return stale("the suites of the pack");
    }
    if evaluation.evaluator != format!("forjen {VERSION}") {
        return stale("FORJEN");
    }
    Ok((evaluation, proposal::sha256(&text)))
}

pub fn review(id: &str, approve: bool, reason: &str) -> Result<i32, String> {
    if let Some(agent) = forjen_engine::request::agent_marker(&|k| std::env::var(k).ok()) {
        return Err(format!("{agent} is driving this terminal: a review is a person's decision, made in a terminal of their own"));
    }
    if reason.trim().is_empty() {
        return Err("say why (--reason): the next person reads it".into());
    }
    let mut p = load(id)?;
    if p.state != ProposalState::Evaluated {
        return Err(format!("proposal {id} is {:?}: only an evaluated proposal is reviewed", p.state).to_lowercase());
    }
    let (evaluation, evaluation_digest) = current_evaluation(&p)?;
    if approve && evaluation.verdict != EvalVerdict::Pass {
        return Err(format!("its evaluation did not pass ({:?}): it can be rejected, or changed and evaluated again", evaluation.verdict));
    }
    let reviewer = person();
    if reviewer.is_empty() || (p.author.kind == "person" && p.author.name == reviewer) {
        return Err(format!("{reviewer:?} wrote this proposal: another person reviews it"));
    }
    let decision = if approve { Decision::Approve } else { Decision::Reject };
    let review = Review {
        schema: forjen_contract::SCHEMA,
        proposal: p.id.clone(),
        candidate: evaluation.candidate.clone(),
        evaluation: evaluation_digest,
        decision,
        reviewer,
        at: context::now(),
        reason: reason.trim().into(),
    };
    super::write_json(&place(id).join("review.json"), &review)?;
    p.state = if approve { ProposalState::Approved } else { ProposalState::Rejected };
    save(&p)?;
    println!(
        "Proposal {id}: {:?}.{}",
        p.state,
        if approve { format!(" Publish it into the pack's source: forjen lab publish {id} --to DIR") } else { String::new() }
    );
    Ok(exit::PASS)
}

/// `version = "…"` of a manifest, counted up: the minor for what adds or removes a skill, the patch for
/// a change to one.
fn bump(manifest: &str, kind: ProposalKind) -> Result<(String, String), String> {
    let mut out = String::new();
    let mut version = None;
    for line in manifest.split_inclusive('\n') {
        let trimmed = line.trim();
        if version.is_none() && trimmed.starts_with("version") && trimmed.contains('=') {
            let old = trimmed.split('=').nth(1).unwrap_or("").trim().trim_matches('"');
            let mut parts: Vec<u64> = old.split('.').map(|n| n.parse().unwrap_or(0)).collect();
            parts.resize(3, 0);
            if kind == ProposalKind::Modify {
                parts[2] += 1;
            } else {
                parts[1] += 1;
                parts[2] = 0;
            }
            let new = format!("{}.{}.{}", parts[0], parts[1], parts[2]);
            out.push_str(&format!("version = \"{new}\"\n"));
            version = Some(new);
            continue;
        }
        if trimmed.starts_with('[') && version.is_none() {
            return Err("pack.toml: no version before its first table".into());
        }
        out.push_str(line);
    }
    version.map(|v| (out, v)).ok_or_else(|| "pack.toml has no version".into())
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

/// Checks everything a publication relies on: the review, the evaluation it approved, the candidate and
/// the suites as they were judged.
fn approved(p: &Proposal) -> Result<(), String> {
    let review: Review = super::read_json(&place(&p.id).join("review.json")).map_err(|_| format!("proposal {} was not reviewed", p.id))?;
    if p.state != ProposalState::Approved || review.decision != Decision::Approve {
        return Err(format!("proposal {} is {:?}: only an approved proposal is published", p.id, p.state));
    }
    let (_, evaluation_digest) = current_evaluation(p)?;
    if review.evaluation != evaluation_digest || review.candidate != candidate(p).1 {
        return Err(format!("proposal {} changed since it was reviewed: evaluate and review it again", p.id));
    }
    Ok(())
}

pub fn publish(id: &str, to: &Path) -> Result<i32, String> {
    let mut p = load(id)?;
    approved(&p)?;
    let to = refuse_installed(to)?;
    let source = super::tree(&to);
    let manifest = source.get("pack.toml").ok_or_else(|| format!("{} holds no pack.toml", to.display()))?;
    if toml::from_str::<forjen_contract::pack::PackManifest>(manifest).map(|m| m.name).ok().as_deref() != Some(p.pack.as_str()) {
        return Err(format!("{} is not the source of pack {}", to.display(), p.pack));
    }
    if proposal::digest(&files_of_skills(&source, &p.skills), &[]) != p.base {
        return Err(format!(
            "the skills of {} changed in {} since this proposal was drafted: draft it again against them",
            p.skills.join(", "),
            to.display()
        ));
    }
    let (files, _) = candidate(&p);
    let (manifest, version) = bump(manifest, p.kind)?;
    let mut after = source.clone();
    after.retain(|path, _| !p.removes.contains(path));
    after.extend(files.clone());
    after.insert("pack.toml".into(), manifest.clone());
    crate::pack::validate_pack(&after)?;
    for path in &p.removes {
        let _ = std::fs::remove_file(to.join(path));
        // The directories the removal emptied go with it; one still holding a file stays.
        for dir in Path::new(path).ancestors().skip(1).filter(|d| d.starts_with("skills/") && *d != Path::new("skills")) {
            let _ = std::fs::remove_dir(to.join(dir));
        }
    }
    for (path, text) in files.iter().chain([(&"pack.toml".to_string(), &manifest)]) {
        crate::materialize::write_atomic(&to.join(path), text.as_bytes())?;
    }
    p.state = ProposalState::Published;
    save(&p)?;
    println!("Published proposal {id} into {} as {} {version}. Nothing installed changed.", to.display(), p.pack);
    println!(
        "To distribute it: forjen pack lint {}, forjen pack add {}, then forjen fleet apply (or forjen update in each repository).",
        to.display(),
        to.display()
    );
    Ok(exit::PASS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_publication_counts_the_version_up_by_what_it_changes() {
        let manifest = "name = \"p\"\nversion = \"1.4.2\"\nlicense = \"x\"\n\n[skills.a]\nversion = \"not this\"\n";
        let (text, version) = bump(manifest, ProposalKind::Modify).unwrap();
        assert_eq!(version, "1.4.3");
        assert!(text.contains("version = \"1.4.3\"\n") && text.contains("version = \"not this\""));
        assert_eq!(bump(manifest, ProposalKind::Create).unwrap().1, "1.5.0");
        assert!(bump("name = \"p\"\n[x]\nversion = \"1\"\n", ProposalKind::Modify).is_err());
    }
}
