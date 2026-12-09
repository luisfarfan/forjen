//! Extensions: programs outside FORJEN that write candidates (an optimizer such as SkillOpt-Sleep, an
//! extractor such as SkillLens). They are optional, run only when a person asks, each for one stage, and
//! what they return is a proposal like any other: evaluated by FORJEN's own cases and reviewed by a person.
//!
//! This module holds the contract, not the running: the declarations, the files handed over and how what
//! comes back is read and checked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::evaluate::suite::{CaseKind, Suite};

/// `extensions.toml` in the lab's directory: which program writes candidates for which kind of change.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Extensions {
    #[serde(default, rename = "extension")]
    pub list: Vec<Extension>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Extension {
    pub name: String,
    /// The kind of change it writes: `modify`, `create` or `consolidate`.
    pub stage: String,
    /// How its input is handed over and its output read: `skillopt-sleep` or `skilllens`.
    pub format: String,
    /// The program and its arguments. `{project}`, `{tasks}`, `{skill}`, `{out}` and `{home}` are replaced.
    pub command: Vec<String>,
    /// Seconds before it is stopped.
    #[serde(default = "timeout")]
    pub timeout: u64,
    /// Tokens it may spend, passed to it as its own budget. Zero: it may not call a model at all.
    #[serde(default)]
    pub max_tokens: u64,
    /// Environment variables it receives by name from FORJEN's own environment (credentials). Nothing
    /// else of the environment is handed on.
    #[serde(default)]
    pub env: Vec<String>,
}

fn timeout() -> u64 {
    3600
}

pub const FORMATS: &[&str] = &["skillopt-sleep", "skilllens"];
pub const STAGES: &[&str] = &["modify", "create", "consolidate"];

impl Extensions {
    /// Reads the declarations. Two programs for one stage are refused: one mechanism per kind of change.
    pub fn parse(text: &str) -> Result<Extensions, String> {
        let extensions: Extensions = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut stages = BTreeMap::new();
        for ext in &extensions.list {
            if !STAGES.contains(&ext.stage.as_str()) || !FORMATS.contains(&ext.format.as_str()) || ext.command.is_empty() {
                return Err(format!(
                    "extension {:?}: stage is one of {}, format one of {}, and it needs a command",
                    ext.name,
                    STAGES.join(", "),
                    FORMATS.join(", ")
                ));
            }
            if let Some(other) = stages.insert(ext.stage.clone(), ext.name.clone()) {
                return Err(format!("extensions {other:?} and {:?} both write {} changes: keep one mechanism per stage", ext.name, ext.stage));
            }
        }
        Ok(extensions)
    }

    pub fn for_stage(&self, stage: &str) -> Option<&Extension> {
        self.list.iter().find(|e| e.stage == stage)
    }
}

/// The versions of each program the contract here was checked against, by running them (see
/// docs/lab.md). Another version may work; it was not checked.
pub const CHECKED: &[(&str, &str)] = &[
    ("skillopt-sleep", "SkillOpt 0.2.0 at 1729976294d07511131d391063da5fce22353d60"),
    ("skilllens", "SkillLens 0.1.0 at 471e833f4d507caf62f3ae00ac88ce335057bd49"),
];

/// SkillOpt-Sleep's backends that call no model themselves: `mock` answers by rule, `handoff` writes the
/// prompts for someone else to answer.
pub const NO_MODEL_BACKENDS: &[&str] = &["mock", "handoff", "session", "file", ""];

/// The value of an option in a command line (`--name value` or `--name=value`).
fn option<'a>(command: &'a [String], name: &str) -> Option<&'a str> {
    let flag = format!("--{name}");
    command.iter().enumerate().find_map(
        |(i, arg)| {
            if *arg == flag { command.get(i + 1).map(String::as_str) } else { arg.strip_prefix(&format!("{flag}=")) }
        },
    )
}

/// Whether the declared budget can hold the program to it. `max_tokens = 0` means it may not call a
/// model: SkillOpt-Sleep reads a budget of 0 as no cap, so a backend that calls one is refused; SkillLens
/// always calls one and keeps no budget for a whole run, so it needs a budget declared, and is held to
/// it only by its timeout. Returns what the person should know when it runs.
pub fn budget(ext: &Extension) -> Result<String, String> {
    match ext.format.as_str() {
        "skillopt-sleep" => {
            let backend = option(&ext.command, "backend").unwrap_or("mock");
            if ext.max_tokens == 0 && !NO_MODEL_BACKENDS.contains(&backend) {
                return Err(format!(
                    "extension {:?} may not call a model (max_tokens = 0), and its backend {backend:?} calls one: SkillOpt-Sleep reads a \
                     budget of 0 as no cap. Declare max_tokens, or use --backend handoff",
                    ext.name
                ));
            }
            Ok(String::new())
        }
        _ if ext.max_tokens == 0 => Err(format!(
            "extension {:?} is SkillLens, which always calls a model: declare max_tokens to say that it may (FORJEN cannot meter it; its \
             timeout bounds it)",
            ext.name
        )),
        _ => Ok(format!("{} keeps no budget for a whole run: only its timeout ({}s) bounds what it spends.", ext.name, ext.timeout)),
    }
}

/// The command with its placeholders filled in.
pub fn command(ext: &Extension, places: &BTreeMap<&str, String>) -> Vec<String> {
    ext.command.iter().map(|arg| places.iter().fold(arg.clone(), |acc, (key, value)| acc.replace(&format!("{{{key}}}"), value))).collect()
}

/// The configuration SkillOpt-Sleep reads, from FORJEN's budget: it changes the skill only, never
/// memory files; it gates on its held-out cases with no regression; it never adopts its own change.
pub fn sleep_config(ext: &Extension) -> Value {
    json!({
        "evolve_memory": false,
        "evolve_skill": true,
        "gate_mode": "on",
        "gate_metric": "hard",
        "gate_no_regression": true,
        "llm_mine": false,
        "auto_adopt": false,
        "evidence_log": true,
        "redact_secrets": true,
        "edit_budget": 4,
        "max_tokens_per_night": ext.max_tokens,
    })
}

/// The tasks file SkillOpt-Sleep replays: the replayed cases of a suite a person reviewed, with their
/// splits decided by FORJEN so the held-out cases stay FORJEN's.
pub fn sleep_tasks(suite: &Suite, project: &str, skill_path: &str) -> Result<Value, String> {
    if suite.reviewed_by.trim().is_empty() {
        return Err(format!("the suite of {} says no one reviewed it (`reviewed_by`): its cases are not handed to an extension", suite.skill));
    }
    let tasks: Vec<Value> = suite
        .cases
        .iter()
        .filter(|c| c.kind == CaseKind::Replay)
        .map(|case| {
            let checks: Vec<Value> = case.checks.iter().map(|c| json!({"op": c.op, "arg": c.arg, "description": c.description})).collect();
            json!({
                "id": case.id,
                "project": project,
                "intent": case.query,
                "outcome": "unknown",
                "reference_kind": "rule",
                "reference": "",
                "judge": {"kind": "rule", "checks": checks},
                "split": Suite::split(case),
                "origin": "real",
                "skill_hint": suite.skill,
            })
        })
        .collect();
    if tasks.is_empty() {
        return Err(format!("the suite of {} has no replayed case to hand over", suite.skill));
    }
    Ok(json!({"format": "skillopt_sleep.tasks.v1", "project": project, "target_skill_path": skill_path, "reviewed": true, "tasks": tasks}))
}

/// What SkillOpt-Sleep reported, as far as FORJEN relies on it.
#[derive(Debug, PartialEq)]
pub struct SleepOutcome {
    /// With the `handoff` backend: the answers it waits for, and where they go. It runs again, in the
    /// same directory, once they are there.
    pub pending: Option<(u64, String)>,
    /// Its own gate accepted a change.
    pub accepted: bool,
    pub gate: String,
    pub baseline: f64,
    pub candidate: f64,
    pub staging: String,
    pub notes: Vec<String>,
}

/// Reads its `--json` report. A change its own gate did not accept is no candidate.
pub fn sleep_outcome(report: &str) -> Result<SleepOutcome, String> {
    let value: Value = serde_json::from_str(report).map_err(|e| format!("the report is not JSON: {e}"))?;
    let number = |key: &str| value.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let gate = value.get("gate_action").and_then(Value::as_str).unwrap_or("").to_string();
    let accepted = value.get("accepted").and_then(Value::as_bool).unwrap_or(false)
        && !matches!(gate.as_str(), "reject" | "reject_unverified" | "budget_exhausted");
    let pending = value.get("handoff_pending").and_then(Value::as_u64).filter(|n| *n > 0).map(|n| {
        let dir = value.get("answers_dir").and_then(Value::as_str).unwrap_or("").to_string();
        (n, dir)
    });
    Ok(SleepOutcome {
        pending,
        accepted,
        gate,
        baseline: number("baseline"),
        candidate: number("candidate"),
        staging: value.get("staging_dir").and_then(Value::as_str).unwrap_or("").to_string(),
        notes: value.get("notes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
    })
}

/// The proposed skill in its staging, checked against the digest its manifest pins. The file a person
/// would review must be the file its gate judged.
pub fn sleep_staged(manifest: &str, read: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let manifest: Value = serde_json::from_str(manifest).map_err(|e| format!("manifest.json: {e}"))?;
    let memory = manifest.get("legacy").and_then(|l| l.get("memory")).is_some() || manifest.get("has_managed_memory") == Some(&Value::Bool(true));
    if memory {
        return Err("it staged a change to a memory file (CLAUDE.md), which it was configured not to make: refused".into());
    }
    let entry = manifest
        .get("legacy")
        .and_then(|l| l.get("skill"))
        .or_else(|| manifest.get("skills").and_then(|s| s.get(0)))
        .ok_or("manifest.json names no proposed skill")?;
    let file = entry.get("proposed_file").and_then(Value::as_str).ok_or("manifest.json: no proposed_file")?;
    let pinned = entry.get("sha256").and_then(Value::as_str).ok_or("manifest.json: no sha256")?;
    let name = file.rsplit('/').next().unwrap_or(file);
    let text = read(name).ok_or_else(|| format!("{name} is not in the staging"))?;
    if crate::proposal::sha256(&text) != pinned {
        return Err(format!("{name} is not the file the manifest pins: refused"));
    }
    Ok(text)
}

/// A skill set SkillLens extracted (`skill_set.json`), as `SKILL.md` texts with their resource files.
/// A skill an extension proposed: its name and its files, by path inside the skill.
pub type ProposedSkill = (String, BTreeMap<String, String>);

pub fn skilllens_skills(skill_set: &str) -> Result<Vec<ProposedSkill>, String> {
    let value: Value = serde_json::from_str(skill_set).map_err(|e| format!("skill_set.json: {e}"))?;
    let mut out = Vec::new();
    for skill in value.get("skills").and_then(Value::as_array).into_iter().flatten() {
        let field = |key: &str| skill.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let name = field("name");
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(format!("skill_set.json: {name:?} is not a plain skill name"));
        }
        let description = field("description").replace('\n', " ");
        let mut files =
            BTreeMap::from([("SKILL.md".to_string(), format!("---\nname: {name}\ndescription: {description}\n---\n\n{}\n", field("body")))]);
        for (dir, key) in [("references", "references"), ("scripts", "scripts")] {
            for item in skill.get(key).and_then(Value::as_array).into_iter().flatten() {
                let file = item.get("filename").and_then(Value::as_str).unwrap_or("");
                if file.is_empty() || file.contains('/') || file.starts_with('.') {
                    return Err(format!("skill_set.json: {name}: {file:?} is not a plain file name"));
                }
                files.insert(format!("{dir}/{file}"), item.get("content").and_then(Value::as_str).unwrap_or("").to_string());
            }
        }
        out.push((name, files));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
