use super::*;

fn item(path: &str, kind: ManagedKind, content: &str) -> Item {
    let key = if kind == ManagedKind::JsonEntry { "Stop".to_string() } else { String::new() };
    Item { path: path.into(), kind, content: content.into(), source: "core/test".into(), key }
}

fn hook(agent: &str, timeout: u64) -> String {
    format!(r#"{{"event":"Stop","command":"forjen hook {agent} stop","timeout":{timeout}}}"#)
}

struct Repo {
    dir: tempfile::TempDir,
    journal: tempfile::TempDir,
}

impl Repo {
    fn new() -> Repo {
        Repo { dir: tempfile::tempdir().unwrap(), journal: tempfile::tempdir().unwrap() }
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.dir.path().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.dir.path().join(path)).ok()
    }

    fn lock(&self) -> Option<Lock> {
        self.read("forjen.lock").map(|text| Lock::from_json(&text).unwrap())
    }

    fn run(&self, desired: &[Item], mode: Mode, tracked: &[&str], what: &str) -> Plan {
        let lock = self.lock();
        let is_tracked = |p: &str| tracked.contains(&p);
        let plan = Planner { root: self.dir.path(), lock: lock.as_ref(), mode, tracked: &is_tracked, pending: Default::default() }.plan(desired);
        apply(self.dir.path(), &plan, Lock::new("0.1.0", mode), &[], self.journal.path(), what).unwrap();
        plan
    }

    fn actions(plan: &Plan) -> Vec<(String, Action)> {
        plan.steps.iter().map(|s| (s.path.clone(), s.action.clone())).collect()
    }
}

fn desired() -> Vec<Item> {
    vec![
        item("AGENTS.md", ManagedKind::Block, "Run `forjen verify` before you say a change is done.\n"),
        item(".claude/skills/forjen-start/SKILL.md", ManagedKind::File, "---\nname: forjen-start\n---\nbody\n"),
        item(".claude/settings.json", ManagedKind::JsonEntry, &hook("claude", 120)),
    ]
}

#[test]
fn installs_next_to_what_is_there_and_leaves_no_trace_when_removed() {
    let repo = Repo::new();
    repo.write("AGENTS.md", "# Project\n\nHouse rules.\n");
    repo.write(".claude/settings.json", "{\n  \"permissions\": {\"allow\": [\"Bash(ls)\"]},\n  \"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"./mine.sh\"}]}]}\n}\n");
    let before_agents = repo.read("AGENTS.md").unwrap();
    let plan = repo.run(&desired(), Mode::Versioned, &[], "init");
    assert!(plan.steps.iter().all(|s| s.action == Action::Create));
    let agents = repo.read("AGENTS.md").unwrap();
    assert!(agents.starts_with("# Project\n\nHouse rules.\n\n<!-- forjen:begin"), "{agents}");
    let settings: Value = serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
    assert_eq!(settings["permissions"]["allow"][0], "Bash(ls)");
    assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["command"], "./mine.sh", "the user's hook is untouched");
    assert_eq!(settings["hooks"]["Stop"][1]["hooks"][0]["command"], "forjen hook claude stop");
    assert_eq!(repo.lock().unwrap().files.len(), 3);

    // A second run changes nothing.
    let again = repo.run(&desired(), Mode::Versioned, &[], "update");
    assert!(again.steps.iter().all(|s| s.action == Action::Unchanged), "{:?}", Repo::actions(&again));

    // Uninstall removes exactly what was installed.
    repo.run(&[], Mode::Versioned, &[], "uninstall");
    assert_eq!(repo.read("AGENTS.md").unwrap(), before_agents);
    assert!(repo.read(".claude/skills/forjen-start/SKILL.md").is_none());
    assert!(!repo.dir.path().join(".claude/skills").exists(), "empty directories go too");
    let settings: Value = serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
    assert_eq!(settings["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert!(repo.read("forjen.lock").is_none());
}

#[test]
fn a_fresh_repository_gets_files_and_loses_them_on_uninstall() {
    let repo = Repo::new();
    repo.run(&desired(), Mode::Versioned, &[], "init");
    assert!(repo.read("AGENTS.md").unwrap().starts_with("<!-- forjen:begin"));
    repo.run(&[], Mode::Versioned, &[], "uninstall");
    assert!(repo.read("AGENTS.md").is_none() && repo.read(".claude/settings.json").is_none());
    assert_eq!(fs::read_dir(repo.dir.path()).unwrap().count(), 0, "nothing is left behind");
}

#[test]
fn what_a_person_edited_is_kept() {
    let repo = Repo::new();
    repo.run(&desired(), Mode::Versioned, &[], "init");
    repo.write(".claude/skills/forjen-start/SKILL.md", "my own version\n");
    let agents = repo.read("AGENTS.md").unwrap().replace("before you say", "BEFORE you say");
    repo.write("AGENTS.md", &agents);
    let mut newer = desired();
    newer[0].content = "New wording.\n".into();
    newer[1].content = "new skill body\n".into();
    newer[2].content = hook("claude", 300);
    let plan = repo.run(&newer, Mode::Versioned, &[], "update");
    let kept: Vec<&str> = plan.kept().iter().map(|s| s.path.as_str()).collect();
    assert_eq!(kept, ["AGENTS.md", ".claude/skills/forjen-start/SKILL.md"]);
    assert_eq!(repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(), "my own version\n");
    assert!(repo.read("AGENTS.md").unwrap().contains("BEFORE you say"));
    assert!(repo.read(".claude/settings.json").unwrap().contains("\"timeout\": 300"), "the untouched entry is updated");
    // Uninstall leaves the edited ones in place.
    let plan = repo.run(&[], Mode::Versioned, &[], "uninstall");
    assert_eq!(plan.kept().len(), 2);
    assert_eq!(repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(), "my own version\n");
}

#[test]
fn two_hooks_share_one_settings_file() {
    let repo = Repo::new();
    let mut both = desired();
    both.push(Item {
        key: "SessionStart".into(),
        content: r#"{"event":"SessionStart","command":"forjen hook claude session-start","timeout":10}"#.into(),
        ..both[2].clone()
    });
    repo.run(&both, Mode::Versioned, &[], "init");
    let settings: Value = serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
    assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["command"], "forjen hook claude stop");
    assert_eq!(settings["hooks"]["SessionStart"][0]["hooks"][0]["timeout"], 10);
    assert_eq!(repo.lock().unwrap().files.iter().filter(|m| m.kind == ManagedKind::JsonEntry).count(), 2);
    // Dropping one of them leaves the other.
    repo.run(&desired(), Mode::Versioned, &[], "update");
    let settings: Value = serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
    assert!(settings["hooks"].get("SessionStart").is_none() && settings["hooks"]["Stop"].is_array());
    repo.run(&[], Mode::Versioned, &[], "uninstall");
    assert!(repo.read(".claude/settings.json").is_none());
}

#[test]
fn a_file_forjen_did_not_create_is_never_overwritten() {
    let repo = Repo::new();
    repo.write(".claude/skills/forjen-start/SKILL.md", "someone else's file\n");
    let plan = repo.run(&desired(), Mode::Versioned, &[], "init");
    assert!(matches!(plan.steps[1].action, Action::Keep(_)));
    assert_eq!(repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(), "someone else's file\n");
    assert!(repo.lock().unwrap().entry(".claude/skills/forjen-start/SKILL.md").is_none(), "not owned, so uninstall will not touch it");
}

#[test]
fn rollback_restores_the_previous_state() {
    let repo = Repo::new();
    repo.write("AGENTS.md", "# Project\n");
    repo.run(&desired(), Mode::Versioned, &[], "init");
    let mut newer = desired();
    newer[0].content = "Second wording.\n".into();
    repo.run(&newer, Mode::Versioned, &[], "update");
    assert!(repo.read("AGENTS.md").unwrap().contains("Second wording."));
    let back = rollback(repo.dir.path(), repo.journal.path()).unwrap().unwrap();
    assert_eq!(back.what, "update");
    assert!(repo.read("AGENTS.md").unwrap().contains("before you say"));
    rollback(repo.dir.path(), repo.journal.path()).unwrap().unwrap();
    assert_eq!(repo.read("AGENTS.md").unwrap(), "# Project\n");
    assert!(repo.read("forjen.lock").is_none() && repo.read(".claude/settings.json").is_none());
    assert!(rollback(repo.dir.path(), repo.journal.path()).unwrap().is_none());
}

#[test]
fn rollback_keeps_what_changed_since() {
    let repo = Repo::new();
    repo.run(&desired(), Mode::Versioned, &[], "init");
    repo.write(".claude/skills/forjen-start/SKILL.md", "edited after init\n");
    let back = rollback(repo.dir.path(), repo.journal.path()).unwrap().unwrap();
    assert_eq!(back.kept, [".claude/skills/forjen-start/SKILL.md"]);
    assert_eq!(repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(), "edited after init\n");
    assert!(repo.read("AGENTS.md").is_none());
}

#[test]
fn local_mode_does_not_change_tracked_files() {
    let repo = Repo::new();
    repo.write("AGENTS.md", "# Project\n");
    let plan = repo.run(&desired(), Mode::Local, &["AGENTS.md"], "init");
    assert!(matches!(plan.steps[0].action, Action::Keep(_)));
    assert_eq!(repo.read("AGENTS.md").unwrap(), "# Project\n");
    assert!(repo.read(".claude/skills/forjen-start/SKILL.md").is_some());
}

#[cfg(unix)]
#[test]
fn links_are_not_written_through() {
    let repo = Repo::new();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("target.md"), "outside\n").unwrap();
    std::os::unix::fs::symlink(outside.path().join("target.md"), repo.dir.path().join("AGENTS.md")).unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.dir.path().join(".claude")).unwrap();
    let plan = repo.run(&desired(), Mode::Versioned, &[], "init");
    assert!(plan.steps.iter().all(|s| matches!(s.action, Action::Keep(_))), "{:?}", Repo::actions(&plan));
    assert_eq!(fs::read_to_string(outside.path().join("target.md")).unwrap(), "outside\n");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1, "nothing was written outside the repository");
}

#[test]
fn the_local_exclude_list_is_managed_as_a_block() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("info")).unwrap();
    fs::write(dir.path().join("info/exclude"), "# mine\n*.swp\n").unwrap();
    exclude_locally(dir.path(), &["forjen.lock".into(), ".claude/skills/forjen-start/SKILL.md".into()]).unwrap();
    let text = fs::read_to_string(dir.path().join("info/exclude")).unwrap();
    assert_eq!(text, "# mine\n*.swp\n# forjen:begin\n/forjen.lock\n/.claude/skills/forjen-start/SKILL.md\n# forjen:end\n");
    exclude_locally(dir.path(), &[]).unwrap();
    assert_eq!(fs::read_to_string(dir.path().join("info/exclude")).unwrap(), "# mine\n*.swp\n");
}
