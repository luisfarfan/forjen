//! Judging a proposal and knowing whether a judgement still holds. The evidence a judgement used (the
//! answers to replayed cases) is copied beside the proposal and pinned by its digest, with the candidate,
//! the whole pack, the suites and the evaluator.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::exit;
use forjen_contract::lab::{EvalCheck, EvalVerdict, Evaluation, Proposal, ProposalKind, ProposalState};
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
    let held = crate::pack::credentials(files, &crate::lab::redactor);
    let (verdict, detail) = if held.is_empty() {
        (EvalVerdict::Pass, String::new())
    } else {
        (EvalVerdict::Fail, format!("holds a credential (not shown): {}", held.join(", ")))
    };
    EvalCheck { name: "secrets".into(), verdict, detail }
}

/// The pack's budget of descriptions, as the repositories that receive the pack would carry it once the
/// change is made: the selection `forjen pack lint` makes for each receiver of the fleet. Without a fleet
/// every description is counted, the upper bound: the check is never relaxed.
fn budget_check(p: &Proposal, manifest: &forjen_contract::pack::PackManifest, budget: u64, after: &BTreeMap<String, String>) -> EvalCheck {
    let mut check = EvalCheck { name: "budget".into(), verdict: EvalVerdict::Pass, detail: String::new() };
    let receivers = fleet_receivers(&p.pack, &p.source);
    if receivers.is_empty() {
        let used: u64 = crate::lab::skills_of(&p.pack, after).iter().map(|s| s.description.chars().count() as u64).sum();
        check.verdict = if used > budget { EvalVerdict::Fail } else { EvalVerdict::Pass };
        check.detail = format!("{used} of {budget} characters of descriptions (no fleet found: every description counted)");
        return check;
    }
    let items = crate::pack::items::files_of(&p.pack, manifest, after);
    let whole: u64 = crate::lab::skills_of(&p.pack, after).iter().map(|s| s.description.chars().count() as u64).sum();
    let (mut counts, mut errors) = (Vec::new(), Vec::new());
    for (name, id, tags) in &receivers {
        // A repository whose tags cannot be read here may get every skill: it is counted for all of them.
        let Some(tags) = tags else {
            counts.push((whole, format!("{name} (not readable here: every description counted)")));
            continue;
        };
        let mut findings = Vec::new();
        let receiver = forjen_contract::pack::Receiver { repo: name, id, tags, agent: "claude" };
        let (_, used, _) = crate::pack::lint::selection(manifest, &items, &receiver, &mut findings);
        errors.extend(findings.into_iter().filter(|f| f.level == forjen_contract::pack::Level::Error).map(|f| format!("{name}: {}", f.message)));
        counts.push((used, name.clone()));
    }
    // Heaviest first, ties by name: the same fleet always gives the same words.
    counts.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let over: Vec<String> = counts
        .iter()
        .filter(|(used, _)| *used > budget)
        .map(|(used, name)| format!("{name} would carry {used} of {budget} characters of descriptions"))
        .collect();
    if !over.is_empty() || !errors.is_empty() {
        check.verdict = EvalVerdict::Fail;
    }
    check.detail = match counts.first() {
        _ if !over.is_empty() => over.into_iter().chain(errors).collect::<Vec<_>>().join("; "),
        Some((used, name)) if errors.is_empty() => format!("heaviest receiver {name}: {used} of {budget} characters of descriptions"),
        _ => errors.join("; "),
    };
    check
}

/// What the budget was counted for, named by a digest: judged from where another fleet (or none) is found,
/// the same proposal would be judged otherwise, and that is said rather than taken for an edit.
fn fleet_digest(p: &Proposal) -> String {
    let receivers = fleet_receivers(&p.pack, &p.source);
    if receivers.is_empty() {
        return String::new();
    }
    let listed: BTreeMap<String, String> = receivers
        .into_iter()
        .map(|(name, id, tags)| (name, tags.map_or_else(|| format!("{id} ?"), |tags| format!("{id} {}", tags.join(",")))))
        .collect();
    proposal::digest(&listed, &[])
}

/// The repositories of the harness's fleet that receive `pack`: name, identity and tags, in the order the
/// fleet lists them. The harness root is the nearest directory above the pack's source (or, for an
/// installed pack, above the working directory) with a `harness.toml`. Identity and tags are what
/// installing reads: the repository's root commit and its profile's tags, else the fleet's. Tags are None
/// when they cannot be known: the repository is not on this machine and the fleet gives none. Empty when
/// there is no harness, no fleet, or no repository receives the pack.
type FleetReceiver = (String, String, Option<Vec<String>>);

fn fleet_receivers(pack: &str, source: &str) -> Vec<FleetReceiver> {
    // A pack installed on this machine has no source directory: the harness is the organization's, found
    // from where the command runs.
    let from_source = Path::new(source).ancestors().find(|dir| !source.is_empty() && crate::context::harness_manifest(dir).ok().flatten().is_some());
    let Some(root) = from_source.map(Path::to_path_buf).or_else(crate::lab::harness_root) else { return Vec::new() };
    let Ok((fleet, base)) = crate::fleet::manifest(&root.join("fleet.toml")) else { return Vec::new() };
    let source_dir = Path::new(source).file_name().and_then(|n| n.to_str()).filter(|_| !source.is_empty());
    fleet
        .repos
        .iter()
        .filter(|r| r.packs.as_ref().is_none_or(|packs| packs.iter().any(|n| n == pack || Some(n.as_str()) == source_dir)))
        .map(|r| {
            let dir = base.join(&r.path);
            let ctx = context::Ctx::locate(&dir).ok();
            let name = ctx.as_ref().map(context::Ctx::repo_name).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                dir.canonicalize().unwrap_or(dir.clone()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            });
            let id = match ctx.as_ref().map(|c| crate::organization::identity::of(&c.root)) {
                Some(crate::organization::identity::Identity::Known(id)) => id,
                _ => r.id.clone().unwrap_or_default(),
            };
            let profile = ctx.and_then(|c| c.profile().ok().flatten()).map(|p| p.harness.tags);
            let here = dir.is_dir();
            (name, id, profile.or_else(|| r.tags.clone()).or_else(|| here.then(Vec::new)))
        })
        .collect()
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
    if let Some(manifest) = manifest
        && let Some(budget) = manifest.budgets.description_chars
    {
        let mut after = pack.clone();
        after.retain(|path, _| !p.removes.contains(path));
        after.extend(files.clone());
        checks.push(budget_check(p, &manifest, budget, &after));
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
        fleet: fleet_digest(p),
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
    p.review.clear();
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
    if fleet_digest(p) != evaluation.fleet {
        return stale("the fleet that receives the pack (or it is not found from here: run it from the organization's harness root)");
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
        assert!(named.verdict == EvalVerdict::Pass && named.detail.is_empty(), "a reference to a secret is no finding: {named:?}");
        let held = secrets(&file(format!("# x\n\napi_key = {value}\n")));
        assert!(held.verdict == EvalVerdict::Fail && held.detail.contains("SKILL.md:3") && !held.detail.contains(&value), "{held:?}");
    }

    fn skill(name: &str, chars: usize) -> (String, String) {
        (format!("skills/{name}/SKILL.md"), format!("---\nname: {name}\ndescription: {}\n---\n", "d".repeat(chars)))
    }

    /// An organization in a directory: the harness, a fleet of `api` and `web`, and the pack `acme` whose
    /// skills go to everyone, to `api` and to `web`. Returns the pack as `lab evaluate` reads it.
    fn organization(dir: &Path, fleet: bool) -> (Proposal, forjen_contract::pack::PackManifest, BTreeMap<String, String>) {
        let manifest = "name = \"acme\"\nversion = \"1.0.0\"\nlicense = \"x\"\n[budgets]\ndescription_chars = 250\n\
            [skills.shared]\n[skills.api-only]\nconsumers = [\"api\"]\n[skills.web-only]\nconsumers = [\"web\"]\n";
        let mut pack = BTreeMap::from([("pack.toml".to_string(), manifest.to_string())]);
        pack.extend([skill("shared", 100), skill("api-only", 100), skill("web-only", 100)]);
        for (path, text) in &pack {
            crate::materialize::write_atomic(&dir.join("packs/acme").join(path), text.as_bytes()).unwrap();
        }
        crate::materialize::write_atomic(&dir.join("harness.toml"), b"schema = 1\norg = \"acme\"\n").unwrap();
        if fleet {
            std::fs::create_dir_all(dir.join("api")).unwrap();
            std::fs::create_dir_all(dir.join("web")).unwrap();
            crate::materialize::write_atomic(&dir.join("fleet.toml"), b"schema = 1\n[[repo]]\npath = \"api\"\n[[repo]]\npath = \"web\"\n").unwrap();
        }
        let source = dir.join("packs/acme").to_string_lossy().into_owned();
        let p: Proposal = serde_json::from_value(serde_json::json!({
            "schema": 1, "id": "p", "kind": "modify", "pack": "acme", "skills": ["api-only"], "summary": "",
            "opportunity": null, "author": {"kind": "person", "name": "x"}, "created": "", "state": "draft",
            "candidate": "", "source": source
        }))
        .unwrap();
        let parsed = toml::from_str(&pack["pack.toml"]).unwrap();
        (p, parsed, pack)
    }

    #[test]
    fn the_budget_counts_what_each_receiver_gets_not_the_whole_pack() {
        let dir = tempfile::tempdir().unwrap();
        let (p, manifest, pack) = organization(dir.path(), true);
        let check = budget_check(&p, &manifest, 250, &pack);
        assert_eq!(check.verdict, EvalVerdict::Pass, "300 characters in all, 200 for the heaviest receiver: {check:?}");
        assert!(check.detail.contains("api: 200 of 250"), "{check:?}");

        // The count is the one `pack lint` makes for that receiver.
        let items = crate::pack::items::files_of("acme", &manifest, &pack);
        let tags: Vec<String> = Vec::new();
        let receiver = forjen_contract::pack::Receiver { repo: "web", id: "", tags: &tags, agent: "claude" };
        let (_, linted, _) = crate::pack::lint::selection(&manifest, &items, &receiver, &mut Vec::new());
        assert_eq!(linted, 200);
    }

    #[test]
    fn a_change_that_pushes_one_receiver_over_fails_and_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let (p, manifest, mut pack) = organization(dir.path(), true);
        pack.extend([skill("api-only", 160)]);
        let check = budget_check(&p, &manifest, 250, &pack);
        assert_eq!(check.verdict, EvalVerdict::Fail);
        assert_eq!(check.detail, "api would carry 260 of 250 characters of descriptions");
    }

    #[test]
    fn without_a_fleet_every_description_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        let (p, manifest, pack) = organization(dir.path(), false);
        let check = budget_check(&p, &manifest, 250, &pack);
        assert_eq!(check.verdict, EvalVerdict::Fail, "the upper bound is never relaxed: {check:?}");
        assert!(check.detail.contains("300 of 250") && check.detail.contains("no fleet found"), "{check:?}");
    }

    #[test]
    fn a_receiver_not_on_this_machine_is_counted_for_every_skill() {
        let dir = tempfile::tempdir().unwrap();
        let (p, manifest, pack) = organization(dir.path(), true);
        std::fs::remove_dir(dir.path().join("web")).unwrap();
        let check = budget_check(&p, &manifest, 250, &pack);
        assert_eq!(check.verdict, EvalVerdict::Fail, "what web may get is not known here: {check:?}");
        assert!(check.detail.contains("web (not readable here: every description counted) would carry 300"), "{check:?}");
    }

    #[test]
    fn a_selection_error_is_reported_not_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (p, mut manifest, pack) = organization(dir.path(), true);
        manifest.skills.get_mut("api-only").unwrap().requires = vec!["backend".into()];
        let check = budget_check(&p, &manifest, 250, &pack);
        assert_eq!(check.verdict, EvalVerdict::Fail);
        assert!(check.detail.contains("api:"), "{check:?}");
    }
}
