//! Proposals: a change to the skills of one pack, kept in `$FORJEN_HOME/lab/proposals/<id>/` and nowhere
//! else until a person approved it. Each step pins what it judged: the evaluation the candidate's digest
//! (files and the entries of `pack.toml` it writes), the whole pack's, the suites', the evidence's and the
//! evaluator's; the review the evaluation's; and publishing checks all of them against what is on disk. A
//! candidate, a pack or an answer that changed after it was judged is judged again.
//!
//! A proposal may be drafted against a pack installed on this machine or against a pack's source
//! directory (`--source`): neither the pack nor a new skill need be installed to be judged.

mod decide;
mod judge;
mod publication;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::lab::{Author, CandidateFile, Opportunity, Proposal, ProposalKind, ProposalState};
use forjen_contract::pack::{Distribution, PackManifest};
use forjen_lab::evaluate;
use forjen_lab::governance;
use forjen_lab::proposal;

use crate::context;

pub use decide::{publish, review};
pub use judge::evaluate;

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

/// The candidate as it is on disk now, and its digest with the entries it writes.
fn candidate(p: &Proposal) -> (BTreeMap<String, String>, String) {
    let files = super::tree(&place(&p.id).join("files"));
    let digest = proposal::candidate(&files, &p.removes, &p.entries);
    (files, digest)
}

/// The pack a proposal is judged against: its source directory, or the pack installed on this machine.
fn pack_files(pack: &str, source: &str) -> Result<BTreeMap<String, String>, String> {
    if source.is_empty() {
        return crate::pack::local_pack(pack);
    }
    let files = crate::pack::source::read(Path::new(source))?;
    if manifest(&files)?.name != pack {
        return Err(format!("{source} is not the source of pack {pack}"));
    }
    Ok(files)
}

fn manifest(files: &BTreeMap<String, String>) -> Result<PackManifest, String> {
    toml::from_str(files.get("pack.toml").ok_or("the pack has no pack.toml")?).map_err(|e| format!("pack.toml: {e}"))
}

/// Digest of every file of a pack.
fn pack_digest(files: &BTreeMap<String, String>) -> String {
    proposal::digest(files, &[])
}

/// The entries of `pack.toml` a publication of this change would write, as the pack is now.
fn governed(
    kind: ProposalKind,
    skills: &[String],
    files: &BTreeMap<String, String>,
    given: Option<&Distribution>,
) -> Result<BTreeMap<String, Distribution>, String> {
    let manifest = manifest(files)?;
    let holds = |name: &str| files.contains_key(&format!("skills/{name}/SKILL.md"));
    governance::entries(kind, skills, &governance::Pack { entries: &manifest.skills, holds: &holds }, given)
}

/// The files of a pack that belong to some skills.
fn files_of_skills(files: &BTreeMap<String, String>, skills: &[String]) -> BTreeMap<String, String> {
    let owned = |path: &String| skills.iter().any(|s| path.starts_with(&format!("skills/{s}/")));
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

/// Where a proposal comes from and who receives a new skill: what `forjen lab propose` was given.
#[derive(Default)]
pub struct Origin {
    pub pack: String,
    /// A pack's source directory, when the pack is not installed here or not as it will be published.
    pub source: Option<PathBuf>,
    /// For a new skill: the repositories or tags that receive it, and how.
    pub given: Option<Distribution>,
}

pub(crate) struct New {
    pub kind: ProposalKind,
    pub pack: String,
    pub source: String,
    pub skills: Vec<String>,
    pub summary: String,
    pub opportunity: Option<Opportunity>,
    pub author: Author,
    pub files: BTreeMap<String, String>,
    pub removes: Vec<String>,
    pub given: Option<Distribution>,
}

/// Keeps a new proposal, drafted against the pack as it is now.
pub(crate) fn create(new: New) -> Result<String, String> {
    if let Some(outside) = new.files.keys().find(|p| !new.skills.iter().any(|s| p.starts_with(&format!("skills/{s}/")))) {
        return Err(format!("{outside}: a proposal writes only inside the directories of its skills ({})", new.skills.join(", ")));
    }
    let pack = pack_files(&new.pack, &new.source)?;
    let entries = governed(new.kind, &new.skills, &pack, new.given.as_ref())?;
    let digest = proposal::candidate(&new.files, &new.removes, &entries);
    let id = proposal::id(&context::today(), new.kind, &new.skills[0], &digest);
    let dir = place(&id);
    if dir.exists() {
        return Err(format!("proposal {id} already exists"));
    }
    for (path, text) in &new.files {
        crate::pack::content::write(&dir.join("files").join(path), text)?;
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
        source: new.source,
        entries,
        review: String::new(),
        publication: String::new(),
    };
    save(&p)?;
    Ok(id)
}

fn files_of(pack: &BTreeMap<String, String>) -> impl Fn(&str) -> Vec<String> + '_ {
    move |skill: &str| pack.keys().filter(|p| p.starts_with(&format!("skills/{skill}/"))).cloned().collect()
}

fn source_text(source: Option<&Path>) -> Result<String, String> {
    source
        .map_or(Ok(String::new()), |dir| dir.canonicalize().map(|d| d.to_string_lossy().into_owned()).map_err(|e| format!("{}: {e}", dir.display())))
}

pub fn from_opportunity(number: usize, origin: Origin, expect: Option<&str>) -> Result<i32, String> {
    let found: forjen_contract::lab::OpportunityList = super::read_json(&super::dir().join("opportunities.json"))
        .map_err(|_| "no list of opportunities yet: forjen lab opportunities --pack NAME")?;
    let opportunity = found.opportunities.get(number.wrapping_sub(1)).cloned().ok_or_else(|| format!("the last list has no opportunity {number}"))?;
    still_the_one(&found.pack, &opportunity, &origin.pack, expect)?;
    if !forjen_lab::opportunity::current(&opportunity) {
        return Err(format!(
            "opportunity {number} names commands as an older FORJEN kept them: list them again with forjen lab opportunities --pack {}",
            found.pack
        ));
    }
    let source = source_text(origin.source.as_deref())?;
    let pack = pack_files(&found.pack, &source)?;
    let draft = proposal::draft(&opportunity, &super::skills_of(&found.pack, &pack), &files_of(&pack))?;
    let id = create(New {
        kind: opportunity.kind,
        pack: found.pack,
        source,
        skills: opportunity.skills.clone(),
        summary: opportunity.summary.clone(),
        opportunity: Some(opportunity),
        author: author(),
        files: draft.files,
        removes: draft.removes,
        given: origin.given,
    })?;
    println!("Drafted proposal {id} in {}.", place(&id).join("files").display());
    println!("Complete what it marks {}, then: forjen lab evaluate {id}", evaluate::DRAFT_MARK);
    Ok(exit::PASS)
}

/// The opportunity a person chose is the one drafted: the last list may have been written again since
/// (another pack, more sessions), renumbering it. `--pack` and `--expect` say which one was meant.
fn still_the_one(listed_pack: &str, opportunity: &Opportunity, pack: &str, expect: Option<&str>) -> Result<(), String> {
    if !pack.is_empty() && pack != listed_pack {
        return Err(format!("the last list is of pack {listed_pack}, not {pack}: forjen lab opportunities --pack {pack}"));
    }
    let Some(expect) = expect else { return Ok(()) };
    let expected: Opportunity = serde_json::from_str(expect).map_err(|e| format!("--expect is not an opportunity: {e}"))?;
    if expected != *opportunity {
        return Err("the opportunity at that number changed since it was shown: list them again".into());
    }
    Ok(())
}

pub fn from_dir(dir: &Path, kind: &str, skills: Vec<String>, summary: Option<String>, origin: Origin) -> Result<i32, String> {
    let kind: ProposalKind = serde_json::from_value(serde_json::Value::String(kind.into()))
        .map_err(|_| format!("{kind:?}: the kind is create, modify, consolidate or retire"))?;
    if skills.is_empty() {
        return Err("name the skills of the proposal with --skill".into());
    }
    let files = super::tree(dir);
    let source = source_text(origin.source.as_deref())?;
    let current = pack_files(&origin.pack, &source)?;
    let removes = match kind {
        ProposalKind::Retire => files_of(&current)(&skills[0]),
        ProposalKind::Consolidate => skills[1..].iter().flat_map(|s| files_of(&current)(s)).collect(),
        _ => Vec::new(),
    };
    let summary = summary.unwrap_or_else(|| format!("{kind:?} {}", skills.join(" + ")).to_lowercase());
    let new = New { kind, pack: origin.pack, source, skills, summary, opportunity: None, author: author(), files, removes, given: origin.given };
    let id = create(new)?;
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
        let list = forjen_contract::lab::ProposalList { schema: forjen_contract::SCHEMA, proposals: all };
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    for p in &all {
        println!("{}  {:?}  {} by {} {}: {}", p.id, p.state, p.pack, p.author.kind, p.author.name, p.summary);
        for (skill, entry) in &p.entries {
            println!("    [skills.{skill}] {:?} for {}", entry.status, entry.consumers.join(", "));
        }
        // What a person pins when they review without a terminal: the evaluation they read here.
        if id.is_some()
            && let Ok(text) = std::fs::read_to_string(place(&p.id).join("evaluation.json"))
        {
            println!("    evaluation fingerprint: {}", proposal::sha256(&text));
        }
    }
    Ok(exit::PASS)
}

#[cfg(test)]
mod chosen_tests {
    use super::*;

    fn opportunity(summary: &str) -> Opportunity {
        serde_json::from_value(serde_json::json!({"kind": "modify", "skills": ["api"], "basis": "association", "summary": summary, "support": 3}))
            .unwrap()
    }

    #[test]
    fn only_the_opportunity_shown_is_drafted() {
        let listed = opportunity("api errors keep being asked");
        let shown = serde_json::to_string(&listed).unwrap();
        assert!(still_the_one("house", &listed, "house", Some(&shown)).is_ok());
        assert!(still_the_one("house", &listed, "", None).is_ok(), "without --expect the number is taken as it is");
        let renumbered = opportunity("another one");
        assert!(still_the_one("house", &renumbered, "house", Some(&shown)).unwrap_err().contains("changed since it was shown"));
        assert!(still_the_one("other", &listed, "house", None).unwrap_err().contains("not house"));
    }
}
