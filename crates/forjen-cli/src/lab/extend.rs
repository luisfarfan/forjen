//! `forjen lab extend`: a program a person declared writes candidates (SkillOpt-Sleep changes one skill
//! against reviewed cases; SkillLens extracts new skills). It runs as any other job of this machine,
//! under `forjen run`: in the queue, with its timeout, and with nothing of the environment but what it
//! was given. It works on copies: the skill it reads is the pack's, copied into a directory of its own.
//! What it proposes becomes proposals like any other, judged by FORJEN again and reviewed by a person.

use forjen_contract::pack::Distribution;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use forjen_contract::exit;
use forjen_contract::lab::{Author, ProposalKind};
use forjen_lab::extension::{self, Extension, Extensions};

use super::proposals::{self, New};

/// What a job is always given, besides what the extension names: where programs and FORJEN's state are.
const BASE_ENV: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "USER"];

fn declared(name: &str) -> Result<Extension, String> {
    let path = super::dir().join("extensions.toml");
    let text = std::fs::read_to_string(&path).map_err(|_| format!("no extension is declared ({} is missing)", path.display()))?;
    let all = Extensions::parse(&text).map_err(|why| format!("{}: {why}", path.display()))?;
    all.list.into_iter().find(|e| e.name == name).ok_or_else(|| format!("no extension {name:?} in {}", path.display()))
}

/// Runs the extension as a job of the engine, with the environment it is allowed. Returns its exit code
/// and what it wrote to its standard output.
fn launch(ext: &Extension, work: &Path, argv: &[String]) -> Result<(i32, String), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let keep = |key: &str| BASE_ENV.contains(&key) || key.starts_with("FORJEN_") || ext.env.iter().any(|e| e == key);
    let output = Command::new(me)
        .current_dir(work)
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| keep(k)))
        .env("FORJEN_HOME", crate::context::home())
        .env("FORJEN_LAB_MAX_TOKENS", ext.max_tokens.to_string())
        .args(["run", "--label", &format!("lab-extend-{}", ext.name), "--timeout", &ext.timeout.to_string(), "--"])
        .args(argv)
        .output()
        .map_err(|e| format!("could not start {}: {e}", ext.name))?;
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    Ok((output.status.code().unwrap_or(exit::UNABLE), String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// The JSON document a program printed last, or the one it wrote.
fn report(out: &Path, stdout: &str) -> Option<String> {
    if let Ok(text) = std::fs::read_to_string(out.join("report.json")) {
        return Some(text);
    }
    let start = stdout.lines().scan(0usize, |at, line| {
        let here = *at;
        *at += line.len() + 1;
        Some((here, line))
    });
    start
        .filter(|(_, line)| line.starts_with('{'))
        .map(|(at, _)| stdout[at..].trim().to_string())
        .find(|text| serde_json::from_str::<serde_json::Value>(text).is_ok())
}

/// A path the program named, kept inside its own directory.
fn inside(work: &Path, named: &str) -> Result<PathBuf, String> {
    let path = if Path::new(named).is_absolute() { PathBuf::from(named) } else { work.join(named) };
    let path = path.canonicalize().map_err(|e| format!("{named}: {e}"))?;
    let work = work.canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(&work) {
        return Err(format!("{named} is outside the directory the extension was given: refused"));
    }
    Ok(path)
}

fn origin(ext: &Extension) -> Author {
    Author { kind: "extension".into(), name: ext.name.clone() }
}

/// SkillOpt-Sleep: the pack's skill and its reviewed cases in, a gated candidate out.
fn sleep(ext: &Extension, pack: &str, skill: &str, work: &Path) -> Result<i32, String> {
    let files = crate::pack::local_pack(pack)?;
    let text = files.get(&format!("skills/{skill}/SKILL.md")).ok_or_else(|| format!("pack {pack} has no skill {skill:?}"))?;
    let (suites, _) = super::suites(pack)?;
    let suite = suites
        .iter()
        .find(|s| s.skill == skill)
        .ok_or_else(|| format!("no suite of cases for {pack}/{skill}: forjen lab suite FILE --pack {pack}"))?;
    let project = work.join("project");
    let skill_path = project.join(".claude/skills").join(skill).join("SKILL.md");
    crate::materialize::write_atomic(&skill_path, text.as_bytes())?;
    let tasks = extension::sleep_tasks(suite, &project.to_string_lossy(), &skill_path.to_string_lossy())?;
    super::write_json(&work.join("tasks.json"), &tasks)?;
    super::write_json(&work.join("home/config.json"), &extension::sleep_config(ext))?;
    let places = BTreeMap::from([
        ("project", project.to_string_lossy().to_string()),
        ("tasks", work.join("tasks.json").to_string_lossy().to_string()),
        ("skill", skill_path.to_string_lossy().to_string()),
        ("out", work.join("out").to_string_lossy().to_string()),
        ("home", work.join("home").to_string_lossy().to_string()),
    ]);
    std::fs::create_dir_all(work.join("out")).map_err(|e| e.to_string())?;
    let (code, stdout) = launch(ext, work, &extension::command(ext, &places))?;
    let Some(report) = report(&work.join("out"), &stdout) else {
        println!("{} ended with {code} and reported nothing FORJEN can read: no proposal.", ext.name);
        return Ok(exit::UNABLE);
    };
    let outcome = extension::sleep_outcome(&report)?;
    if !outcome.accepted {
        // What an extension printed is shown through the lab's one redaction, like everything it keeps.
        let notes = crate::lab::redactor().line(0, &outcome.notes.join("; "));
        println!("{}'s own gate accepted no change ({}): no proposal. Its notes: {notes}", ext.name, outcome.gate);
        return Ok(if code == 0 { exit::PASS } else { exit::UNABLE });
    }
    let staging = inside(work, &outcome.staging)?;
    let manifest = std::fs::read_to_string(staging.join("manifest.json")).map_err(|e| format!("manifest.json: {e}"))?;
    let proposed = extension::sleep_staged(&manifest, &|name| std::fs::read_to_string(staging.join(name)).ok())?;
    let id = proposals::create(New {
        kind: ProposalKind::Modify,
        pack: pack.into(),
        skills: vec![skill.into()],
        summary: format!(
            "{} rewrote {skill}; its own gate said {} ({:.2} → {:.2}). FORJEN judges it again.",
            ext.name, outcome.gate, outcome.baseline, outcome.candidate
        ),
        opportunity: None,
        author: origin(ext),
        files: BTreeMap::from([(format!("skills/{skill}/SKILL.md"), proposed)]),
        removes: Vec::new(),
        source: String::new(),
        given: None,
    })?;
    println!("{} proposed a change: proposal {id}. Next: forjen lab evaluate {id}", ext.name);
    Ok(exit::PASS)
}

/// SkillLens: whatever it was given in, a set of new skills out, each one proposal.
fn lens(ext: &Extension, pack: &str, input: &Path, work: &Path, given: Option<Distribution>) -> Result<i32, String> {
    let existing = crate::pack::local_pack(pack)?;
    let places = BTreeMap::from([
        ("project", input.to_string_lossy().to_string()),
        ("out", work.join("out").to_string_lossy().to_string()),
        ("home", work.join("home").to_string_lossy().to_string()),
        ("tasks", String::new()),
        ("skill", String::new()),
    ]);
    std::fs::create_dir_all(work.join("out")).map_err(|e| e.to_string())?;
    let (code, _) = launch(ext, work, &extension::command(ext, &places))?;
    let set = std::fs::read_to_string(work.join("out/skill_set.json"))
        .map_err(|_| format!("{} ended with {code} and wrote no skill_set.json", ext.name))?;
    let mut made = 0;
    for (name, files) in extension::skilllens_skills(&set)? {
        if existing.contains_key(&format!("skills/{name}/SKILL.md")) {
            println!("  {name}: the pack already has a skill of that name; left out");
            continue;
        }
        let files = files.into_iter().map(|(path, text)| (format!("skills/{name}/{path}"), text)).collect();
        let summary = format!("{} extracted a new skill, {name}", ext.name);
        let id = proposals::create(New {
            kind: ProposalKind::Create,
            pack: pack.into(),
            skills: vec![name],
            summary,
            opportunity: None,
            author: origin(ext),
            files,
            removes: Vec::new(),
            source: String::new(),
            given: given.clone(),
        })?;
        println!("  proposal {id}");
        made += 1;
    }
    println!("{} proposed {made} new skill(s). Each is evaluated and reviewed on its own.", ext.name);
    Ok(exit::PASS)
}

pub fn run(name: &str, pack: &str, skill: Option<&str>, input: Option<&Path>, given: Option<Distribution>) -> Result<i32, String> {
    let ext = declared(name)?;
    let work = super::dir().join("extend").join(format!("{}-{name}", crate::context::now().replace([':', '-'], "")));
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    match ext.format.as_str() {
        "skillopt-sleep" => sleep(&ext, pack, skill.ok_or("which skill? --skill NAME")?, &work),
        _ => lens(&ext, pack, input.ok_or("what does it read? --input DIR")?, &work, given),
    }
}
