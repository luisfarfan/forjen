//! The contract with SkillOpt-Sleep and SkillLens, read from what the real programs wrote at the versions
//! in `extension::CHECKED` (SkillOpt-Sleep run offline with its `mock` and `handoff` backends; SkillLens's
//! `skill_set.json` written by its own models). Paths were replaced by `/work`.

use forjen_lab::extension::{self, Extension};

const ACCEPTED: &str = include_str!("fixtures/extensions/sleep-accepted-report.json");
const MANIFEST: &str = include_str!("fixtures/extensions/sleep-accepted-manifest.json");
const PROPOSED: &str = include_str!("fixtures/extensions/sleep-accepted-proposed_SKILL.md");
const HANDOFF: &str = include_str!("fixtures/extensions/sleep-handoff-report.json");
const REJECTED: &str = include_str!("fixtures/extensions/sleep-rejected-report.json");
const SKILL_SET: &str = include_str!("fixtures/extensions/skilllens-skill_set.json");

#[test]
fn skillopt_sleep_as_it_reports_an_accepted_change_a_rejected_one_and_a_wait() {
    let accepted = extension::sleep_outcome(ACCEPTED).unwrap();
    assert!(accepted.accepted && accepted.pending.is_none());
    assert_eq!((accepted.gate.as_str(), accepted.baseline, accepted.candidate), ("accept_new_best", 0.0, 1.0));
    assert!(accepted.staging.starts_with("/work/project/.skillopt-sleep/staging/"), "{}", accepted.staging);

    let rejected = extension::sleep_outcome(REJECTED).unwrap();
    assert!(!rejected.accepted && rejected.gate == "reject");

    let waiting = extension::sleep_outcome(HANDOFF).unwrap();
    assert!(!waiting.accepted);
    assert_eq!(waiting.pending, Some((9, "/work/project/.skillopt-sleep-handoff/answers".to_string())));
}

#[test]
fn skillopt_sleep_staging_is_taken_only_as_its_manifest_pins_it_and_never_with_memory() {
    let read = |name: &str| (name == "proposed_SKILL.md").then(|| PROPOSED.to_string());
    assert_eq!(extension::sleep_staged(MANIFEST, &read).unwrap(), PROPOSED);
    let changed = |name: &str| (name == "proposed_SKILL.md").then(|| format!("{PROPOSED}\nOne more line.\n"));
    assert!(extension::sleep_staged(MANIFEST, &changed).unwrap_err().contains("not the file the manifest pins"));
    let mut with_memory: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    with_memory["has_managed_memory"] = true.into();
    assert!(extension::sleep_staged(&with_memory.to_string(), &read).unwrap_err().contains("memory"));
}

#[test]
fn skilllens_skill_set_as_its_own_models_write_it() {
    let skills = extension::skilllens_skills(SKILL_SET).unwrap();
    assert_eq!(skills.len(), 1);
    let (name, files) = &skills[0];
    assert_eq!(name, "release-notes");
    let paths: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(paths, ["SKILL.md", "references/TEMPLATE.md", "scripts/collect.sh"]);
    assert!(files["SKILL.md"].starts_with("---\nname: release-notes\ndescription: Write release notes from merged changes. Use when"));
}

fn declared(format: &str, command: &[&str], max_tokens: u64) -> Extension {
    Extension {
        name: "x".into(),
        stage: "modify".into(),
        format: format.into(),
        command: command.iter().map(|s| s.to_string()).collect(),
        timeout: 60,
        max_tokens,
        env: Vec::new(),
    }
}

#[test]
fn a_budget_of_zero_means_no_model_whatever_the_program_makes_of_zero() {
    // SkillOpt-Sleep reads max_tokens_per_night = 0 as "no cap".
    let sleep = |backend: &str, max| declared("skillopt-sleep", &["skillopt-sleep", "run", "--backend", backend], max);
    assert!(extension::budget(&sleep("handoff", 0)).is_ok());
    assert!(extension::budget(&sleep("mock", 0)).is_ok());
    assert!(extension::budget(&sleep("claude", 0)).unwrap_err().contains("no cap"));
    assert!(extension::budget(&declared("skillopt-sleep", &["skillopt-sleep", "run", "--backend=codex"], 0)).is_err());
    assert!(extension::budget(&declared("skillopt-sleep", &["skillopt-sleep", "run"], 0)).is_ok(), "its default backend is mock");
    assert!(extension::budget(&sleep("claude", 50_000)).is_ok());
    // SkillLens always calls a model and keeps no budget for a run.
    assert!(extension::budget(&declared("skilllens", &["skilllens", "extract"], 0)).is_err());
    assert!(extension::budget(&declared("skilllens", &["skilllens", "extract"], 50_000)).unwrap().contains("only its timeout"));
}
