use super::*;

const TWO: &str = r#"
[[extension]]
name = "sleep"
stage = "modify"
format = "skillopt-sleep"
command = ["python3", "-m", "skillopt_sleep", "run", "--project", "{project}", "--tasks-file", "{tasks}", "--backend", "handoff", "--json"]
max_tokens = 200000

[[extension]]
name = "lens"
stage = "create"
format = "skilllens"
command = ["skilllens", "extract", "-c", "cfg.yaml", "-i", "{tasks}", "-o", "{out}"]
"#;

fn suite(reviewed: &str) -> Suite {
    let text = format!(
        "schema = 1\nskill = \"release\"\nreviewed_by = \"{reviewed}\"\n[[case]]\nid = \"r1\"\nkind = \"replay\"\nquery = \"prepare 1.2\"\nsplit = \"val\"\n[[case.check]]\nop = \"contains\"\narg = \"changelog\"\n"
    );
    Suite::parse(&text).unwrap().0
}

#[test]
fn one_program_per_stage() {
    let extensions = Extensions::parse(TWO).unwrap();
    assert_eq!(extensions.for_stage("modify").unwrap().name, "sleep");
    assert!(extensions.for_stage("consolidate").is_none());
    let twice = format!("{TWO}\n[[extension]]\nname = \"other\"\nstage = \"modify\"\nformat = \"skillopt-sleep\"\ncommand = [\"x\"]\n");
    assert!(Extensions::parse(&twice).unwrap_err().contains("one mechanism per stage"));
    assert!(Extensions::parse("[[extension]]\nname = \"x\"\nstage = \"tune\"\nformat = \"skilllens\"\ncommand = [\"x\"]\n").is_err());
}

#[test]
fn placeholders_are_filled_and_nothing_else_changes() {
    let extensions = Extensions::parse(TWO).unwrap();
    let places = BTreeMap::from([("project", "/lab/p".to_string()), ("tasks", "/lab/tasks.json".to_string())]);
    let argv = command(extensions.for_stage("modify").unwrap(), &places);
    assert_eq!(argv[5], "/lab/p");
    assert_eq!(argv[7], "/lab/tasks.json");
    assert_eq!(argv[9], "handoff");
}

#[test]
fn only_reviewed_cases_are_handed_over_with_forjens_splits() {
    assert!(sleep_tasks(&suite(""), "/p", ".agents/skills/release/SKILL.md").is_err());
    let tasks = sleep_tasks(&suite("a person"), "/p", ".agents/skills/release/SKILL.md").unwrap();
    assert_eq!(tasks["format"], "skillopt_sleep.tasks.v1");
    assert_eq!(tasks["reviewed"], true);
    assert_eq!(tasks["tasks"][0]["split"], "val");
    assert_eq!(tasks["tasks"][0]["judge"]["checks"][0]["op"], "contains");
    let config = sleep_config(Extensions::parse(TWO).unwrap().for_stage("modify").unwrap());
    assert_eq!((config["auto_adopt"].as_bool(), config["evolve_memory"].as_bool()), (Some(false), Some(false)));
    assert_eq!(config["max_tokens_per_night"], 200000);
}

#[test]
fn a_change_its_own_gate_refused_is_no_candidate() {
    let accepted = sleep_outcome(r#"{"accepted": true, "gate_action": "accept", "baseline": 0.5, "candidate": 0.75, "staging_dir": "/s"}"#).unwrap();
    assert!(accepted.accepted && accepted.staging == "/s");
    assert!(!sleep_outcome(r#"{"accepted": true, "gate_action": "reject_unverified"}"#).unwrap().accepted);
    assert!(sleep_outcome("not json").is_err());
}

#[test]
fn a_staged_file_must_be_the_one_its_manifest_pins() {
    let text = "---\nname: release\n---\nbody\n";
    let manifest =
        format!(r#"{{"legacy": {{"skill": {{"proposed_file": "/s/proposed_SKILL.md", "sha256": "{}"}}}}}}"#, crate::proposal::sha256(text));
    assert_eq!(sleep_staged(&manifest, &|name| (name == "proposed_SKILL.md").then(|| text.to_string())).unwrap(), text);
    assert!(sleep_staged(&manifest, &|_| Some("tampered".to_string())).unwrap_err().contains("refused"));
}

#[test]
fn a_skilllens_skill_becomes_a_skill_directory() {
    let set = r#"{"skills": [{"name": "triage", "description": "Triage a failing build", "body": "Steps", "references": [{"filename": "codes.md", "content": "x"}]}]}"#;
    let skills = skilllens_skills(set).unwrap();
    assert_eq!(skills[0].0, "triage");
    assert!(skills[0].1["SKILL.md"].starts_with("---\nname: triage\ndescription: Triage a failing build\n---"));
    assert_eq!(skills[0].1["references/codes.md"], "x");
    assert!(skilllens_skills(r#"{"skills": [{"name": "../x"}]}"#).is_err());
    assert!(skilllens_skills(r#"{"skills": [{"name": "a", "references": [{"filename": "../../etc"}]}]}"#).is_err());
}
