//! `forjen pack lint`: what a pack would put in front of the agents of one repository, judged before it
//! is distributed. A pack is validated when it is added; the lint goes further: the form of each skill,
//! the files a skill points to, what looks like a secret, the budgets of a session and near duplicates.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::exit;
use forjen_contract::pack::{Level, LintFinding, LintReport, PackManifest, Receiver, Status};
use forjen_engine::redact::Redactor;
use forjen_lab::evaluate::{MAX_DESCRIPTION, front_matter};
use forjen_lab::similarity;

use super::items::{self, AgentFile, PackFile};

/// Directories a skill keeps its own files in: a pointer into one of them must find the file in the pack.
const OWN_DIRS: &[&str] = &["references", "scripts", "assets", "templates", "examples"];

pub struct Args {
    pub target: String,
    pub repo: String,
    /// The repository's identity when it is the one named; empty otherwise.
    pub id: String,
    pub tags: Vec<String>,
    pub strict: bool,
    pub json: bool,
}

fn finding(level: Level, path: &str, message: impl Into<String>) -> LintFinding {
    LintFinding { level, path: path.into(), message: message.into() }
}

/// A pack by name on this machine, or a directory.
fn read(target: &str) -> Result<BTreeMap<String, String>, String> {
    let dir = Path::new(target);
    if dir.is_dir() {
        return super::source::read(dir);
    }
    super::local_pack(target)
}

fn skills(files: &[PackFile]) -> Vec<&PackFile> {
    files.iter().filter(|f| f.kind == AgentFile::Skill).collect()
}

/// Each skill names itself after its directory and says, briefly enough, what it is for.
fn forms(files: &[PackFile], out: &mut Vec<LintFinding>) {
    for skill in skills(files) {
        let path = skill.source();
        let Some((name, description)) = front_matter(&skill.text) else { continue };
        if name != skill.name {
            out.push(finding(
                Level::Warning,
                &path,
                format!("its name is {name:?} and its directory {:?}: agents call it by one of them", skill.name),
            ));
        }
        if description.chars().count() > MAX_DESCRIPTION {
            out.push(finding(Level::Warning, &path, format!("its description is longer than the {MAX_DESCRIPTION} characters an agent shows")));
        }
    }
}

/// A skill that sends its reader to one of its own files, where the pack has no such file.
fn pointers(all: &BTreeMap<String, String>, files: &[PackFile], out: &mut Vec<LintFinding>) {
    for file in files.iter().filter(|f| matches!(f.kind, AgentFile::Skill | AgentFile::SkillFile) && f.rel.ends_with(".md")) {
        let path = format!("skills/{}/{}", file.name, file.rel);
        let base = format!("skills/{}/", file.name);
        for (line, raw) in forjen_static::instructions::dead(&path, &file.text, &|p| all.contains_key(p) || all.contains_key(&format!("{base}{p}"))) {
            let relative = raw.trim_start_matches("./");
            let first = relative.split('/').next().unwrap_or("");
            let parent = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
            // `scripts/x.py` or `assets/client/key-art.jpg` may be the repository's: a path is the skill's own
            // only when the skill keeps the directory it is in, or says `./`.
            let own = OWN_DIRS.contains(&first) && !parent.is_empty() && all.keys().any(|p| p.starts_with(&format!("{base}{parent}/")));
            if own || raw.starts_with("./") {
                out.push(finding(Level::Error, &format!("{path}:{line}"), format!("points to {raw}, which the pack does not hold")));
            }
        }
    }
}

/// Lines taken for a credential, each named: the same check `pack add`, `forjen update` and a publication
/// refuse a pack by. A secret's name beside a reference is not one.
fn secrets(all: &BTreeMap<String, String>, out: &mut Vec<LintFinding>) {
    for at in super::credentials(all, &|| Redactor::new(&[], std::iter::empty())) {
        out.push(finding(Level::Error, &at, "holds a credential (the value is not shown): keep it out of the pack"));
    }
}

/// What the repository would receive, checked against the pack's budgets.
pub(crate) fn selection(manifest: &PackManifest, files: &[PackFile], receiver: &Receiver, out: &mut Vec<LintFinding>) -> (u64, u64, Vec<String>) {
    let (mut rules, mut descriptions, mut selected) = (0u64, 0u64, Vec::new());
    for file in files {
        match file.for_receiver(receiver) {
            Err(why) => out.push(finding(Level::Error, &file.source(), why)),
            Ok(false) => continue,
            Ok(true) if file.kind == AgentFile::Rule => rules += file.text.len() as u64,
            Ok(true) if file.kind == AgentFile::Skill => descriptions += front_matter(&file.text).map_or(0, |(_, d)| d.chars().count() as u64),
            Ok(true) => {}
        }
        selected.push(file.source().split_once('/').map_or(String::new(), |(_, path)| path.to_string()));
    }
    let over = |what: &str, used: u64, budget: Option<u64>, out: &mut Vec<LintFinding>| {
        if let Some(budget) = budget.filter(|b| used > *b) {
            out.push(finding(Level::Warning, "pack.toml", format!("{} receives {used} {what}, over the budget of {budget}", receiver.repo)));
        }
    };
    over("bytes of rules", rules, manifest.budgets.rules_bytes, out);
    over("characters of skill descriptions", descriptions, manifest.budgets.description_chars, out);
    (rules, descriptions, selected)
}

/// Skills that describe themselves with nearly the same words: two that may do one job.
fn neighbours(files: &[PackFile], out: &mut Vec<LintFinding>) {
    let described: Vec<(&PackFile, _)> = skills(files)
        .into_iter()
        .filter(|s| s.distribution.status == Status::Active)
        .map(|s| (s, similarity::words(&front_matter(&s.text).map(|(_, d)| d).unwrap_or_default())))
        .collect();
    for (i, (a, words_a)) in described.iter().enumerate() {
        for (b, words_b) in &described[i + 1..] {
            let score = similarity::jaccard(words_a, words_b);
            if score >= 0.6 {
                out.push(finding(
                    Level::Info,
                    &a.source(),
                    format!("describes itself much like {} ({:.0}% of the same words): one may do the other's job", b.name, score * 100.0),
                ));
            }
        }
    }
}

pub fn lint(args: &Args) -> Result<i32, String> {
    let all = read(&args.target)?;
    let manifest = super::validate_form(&all)?;
    let files = items::files_of(&manifest.name, &manifest, &all);
    let mut out = Vec::new();
    forms(&files, &mut out);
    pointers(&all, &files, &mut out);
    secrets(&all, &mut out);
    let receiver = Receiver { repo: &args.repo, id: &args.id, tags: &args.tags, agent: "claude" };
    let (rules_bytes, description_chars, selected) = selection(&manifest, &files, &receiver, &mut out);
    neighbours(&files, &mut out);
    out.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.path.cmp(&b.path)));
    let report = LintReport {
        schema: forjen_contract::SCHEMA,
        pack: manifest.name.clone(),
        version: manifest.version.clone(),
        repo: args.repo.clone(),
        tags: args.tags.clone(),
        rules_bytes,
        description_chars,
        selected,
        findings: out,
    };
    let failing = |f: &&LintFinding| f.level == Level::Error || (args.strict && f.level == Level::Warning);
    let failed = report.findings.iter().any(|f| failing(&f));
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        for f in &report.findings {
            println!("{:?}: {}: {}", f.level, f.path, f.message);
        }
        println!(
            "{} {}: {} would carry {rules_bytes} bytes of rules and {description_chars} characters of skill descriptions in every session",
            report.pack, report.version, report.repo
        );
    }
    Ok(if failed { exit::FAIL } else { exit::PASS })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_is_the_skills_own_only_where_the_skill_keeps_its_directory() {
        let png = super::super::content::asset(&[b"\x89PNG\r\n\x1a\n".as_slice(), &[1, 2, 3]].concat());
        let all: BTreeMap<String, String> = [
            ("pack.toml", "name = \"p\"\nversion = \"1.0.0\"\nlicense = \"x\"\n".to_string()),
            (
                "skills/design/SKILL.md",
                "---\nname: design\ndescription: Design. Use when asked.\n---\n\nSee `assets/photos/hero.png`, `assets/photos/gone.png`,\n\
                 the client's `assets/client/key-art.jpg`, the repository's `scripts/release.py` and `./notes.md`.\n"
                    .to_string(),
            ),
            ("skills/design/assets/photos/hero.png", png),
        ]
        .into_iter()
        .map(|(p, t)| (p.to_string(), t))
        .collect();
        let manifest = super::super::validate_form(&all).unwrap();
        let files = items::files_of("p", &manifest, &all);
        let mut out = Vec::new();
        pointers(&all, &files, &mut out);
        let said: Vec<&str> = out.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(said, ["points to assets/photos/gone.png, which the pack does not hold", "points to ./notes.md, which the pack does not hold"]);
    }
}
