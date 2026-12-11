//! `forjen harness plan`, `validate` and `status`, on synthetic organizations made in temporary
//! directories. Nothing here names a real company, path or content.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct World {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

/// A credential-shaped value that is not one: written here so it can be looked for everywhere.
const TOKEN: &str = concat!("sk_", "live_", "0123456789abcdefghijklmnop");

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

impl World {
    fn new() -> World {
        let world = World { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(world.home()).unwrap();
        fs::create_dir_all(world.ws()).unwrap();
        world
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn ws(&self) -> PathBuf {
        self.dir.path().join("work/ws")
    }

    fn harness(&self) -> PathBuf {
        self.dir.path().join("work/harness")
    }

    /// A repository with one commit, holding `files`.
    fn repo(&self, name: &str) -> PathBuf {
        let dir = self.ws().join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("README.md"), format!("{name}\n")).unwrap();
        git_in(&dir, &["init", "-q"]);
        git_in(&dir, &["add", "-A"]);
        git_in(&dir, &["commit", "-q", "-m", &format!("first of {name}")]);
        dir
    }

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Ran {
        let out = Command::new(env!("CARGO_BIN_EXE_forjen"))
            .current_dir(cwd)
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("FORJEN_ORG")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    fn at_harness(&self, args: &[&str]) -> Ran {
        self.run_in(&self.harness(), args)
    }

    /// The harness root of organization `acme`, scaffolded.
    fn init(&self) {
        let work = self.dir.path().join("work");
        let ran = self.run_in(&work, &["harness", "init", "harness", "--org", "acme", "--yes"]);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    }

    /// FORJEN installed in a repository, its files kept out of version control.
    fn install(&self, name: &str) {
        self.install_without_org(name);
        let profile = self.ws().join(name).join(".git/forjen/forjen.toml");
        let text = fs::read_to_string(&profile).unwrap();
        fs::write(&profile, text.replace("[harness]\n", "[harness]\norg = \"acme\"\n")).unwrap();
    }

    /// FORJEN installed in a repository whose profile names no organization.
    fn install_without_org(&self, name: &str) {
        let ran = self.run_in(&self.ws().join(name), &["init", "--yes", "--mode", "local"]);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    }

    fn fleet(&self, text: &str) {
        fs::write(self.harness().join("fleet.toml"), format!("schema = 1\n{text}")).unwrap();
    }

    fn json(&self, args: &[&str]) -> (i32, serde_json::Value) {
        let ran = self.at_harness(args);
        let value = serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{args:?}: {e}\n{}{}", ran.out, ran.err));
        (ran.code, value)
    }
}

fn id_of(dir: &Path) -> String {
    format!("git:{}", git_in(dir, &["rev-list", "--max-parents=0", "HEAD"]).lines().next().unwrap())
}

/// Every file under `dir` with its bytes, by relative path.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn append(path: &Path, text: &str) {
    let mut current = fs::read_to_string(path).unwrap();
    current.push_str(text);
    fs::write(path, current).unwrap();
}

/// Three repositories: `a` drifts (a file FORJEN wrote is gone), `b` is current, `c` has no FORJEN.
fn lagging(w: &World) {
    for name in ["a", "b", "c"] {
        w.repo(name);
    }
    w.install("a");
    w.install("b");
    let skill = tree(&w.ws().join("a")).into_keys().find(|p| p.starts_with(".claude/skills/")).expect("init wrote a skill");
    fs::remove_file(w.ws().join("a").join(skill)).unwrap();
    w.init();
    w.fleet("\n[[repo]]\npath = \"../ws/a\"\n\n[[repo]]\npath = \"../ws/b\"\n\n[[repo]]\npath = \"../ws/c\"\n");
}

#[test]
fn plan_prints_the_changes_fleet_status_prints_for_each_repository() {
    let w = World::new();
    lagging(&w);
    let (plan_code, plan) = w.json(&["harness", "plan", "--json"]);
    let (fleet_code, fleet) = w.json(&["fleet", "status", "--json"]);
    let (plan, fleet) = (plan["repos"].as_array().unwrap(), fleet["repos"].as_array().unwrap());
    assert_eq!(plan.len(), 3);
    for (planned, listed) in plan.iter().zip(fleet) {
        assert_eq!(planned["path"], listed["path"]);
        assert_eq!(planned["state"], listed["state"], "{planned} / {listed}");
        // A repository with nothing to change has no `changes` in the plan and an empty list in the status.
        let changes = |v: &serde_json::Value| v["changes"].as_array().cloned().unwrap_or_default();
        assert_eq!(changes(planned), changes(listed), "{planned} / {listed}");
        assert_eq!(planned["problems"], listed["problems"], "{planned} / {listed}");
    }
    assert_eq!((plan[0]["state"].as_str(), plan[1]["state"].as_str(), plan[2]["state"].as_str()), (Some("drift"), Some("current"), Some("unable")));
    assert!(plan[0]["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().starts_with("create ")), "{}", plan[0]);
    assert_eq!((plan_code, fleet_code), (126, 126), "an unreadable repository is unable in both");
    let text = w.at_harness(&["harness", "plan"]);
    assert!(text.out.contains("drift ../ws/a") && text.out.contains("current ../ws/b"), "{}", text.out);
}

#[test]
fn a_current_fleet_exits_0() {
    let w = World::new();
    lagging(&w);
    w.fleet("\n[[repo]]\npath = \"../ws/b\"\n");
    let ran = w.at_harness(&["harness", "plan"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
}

#[test]
fn a_renamed_repository_is_found_by_its_id_and_reported_moved() {
    let w = World::new();
    lagging(&w);
    let id = id_of(&w.ws().join("a"));
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/a\"\nid = \"{id}\"\n\n[[repo]]\npath = \"../ws/b\"\n"));
    assert_eq!(w.json(&["harness", "plan", "--json"]).1["repos"][0]["state"], "drift");
    fs::rename(w.ws().join("a"), w.ws().join("renamed")).unwrap();
    let (code, plan) = w.json(&["harness", "plan", "--json"]);
    let moved = &plan["repos"][0];
    assert_eq!(
        (moved["state"].as_str(), moved["new_path"].as_str(), moved["id"].as_str()),
        (Some("moved"), Some("../ws/renamed"), Some(id.as_str())),
        "{moved}"
    );
    assert!(moved["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().starts_with("create ")), "its changes are still told: {moved}");
    assert_eq!(code, 1);
    assert!(w.at_harness(&["harness", "plan"]).out.contains("moved to ../ws/renamed"));

    // Moved out of the directories the fleet lives in: found only under a root that is given.
    let elsewhere = w.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::rename(w.ws().join("renamed"), elsewhere.join("a2")).unwrap();
    let (_, lost) = w.json(&["harness", "plan", "--json"]);
    assert_eq!(lost["repos"][0]["state"], "absent", "not under the roots given: not on this machine, as far as plan can tell: {lost}");
    assert!(lost["repos"][0]["problems"][0].as_str().unwrap().contains(&id), "{lost}");
    let (_, found) = w.json(&["harness", "plan", "--json", "--root", "../../elsewhere"]);
    assert_eq!((found["repos"][0]["state"].as_str(), found["repos"][0]["new_path"].as_str()), (Some("moved"), Some("../../elsewhere/a2")), "{found}");
}

#[test]
fn another_repository_at_the_old_path_is_not_the_one_listed() {
    let w = World::new();
    w.repo("a");
    w.init();
    let id = id_of(&w.ws().join("a"));
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/a\"\nid = \"{id}\"\n"));
    fs::rename(w.ws().join("a"), w.ws().join("b")).unwrap();
    fs::create_dir_all(w.ws().join("a")).unwrap();
    git_in(&w.ws().join("a"), &["init", "-q"]);
    fs::write(w.ws().join("a/f"), "other\n").unwrap();
    git_in(&w.ws().join("a"), &["add", "-A"]);
    git_in(&w.ws().join("a"), &["commit", "-q", "-m", "an unrelated history"]);
    let (_, plan) = w.json(&["harness", "plan", "--json"]);
    assert_eq!(plan["repos"][0]["new_path"], "../ws/b", "{plan}");
}

#[test]
fn validate_passes_on_a_harness_that_agrees_with_itself() {
    let w = World::new();
    lagging(&w);
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let (code, report) = w.json(&["harness", "validate", "--json"]);
    assert_eq!((code, report["state"].as_str(), report["org"].as_str()), (0, Some("current"), Some("acme")), "{report}");
}

#[test]
fn validate_cannot_judge_a_manifest_it_cannot_read() {
    let w = World::new();
    lagging(&w);
    fs::write(w.harness().join("harness.toml"), "schema = 1\norg = \"Not Valid\"\n").unwrap();
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("harness.toml"), "{}", ran.err);
    fs::remove_file(w.harness().join("harness.toml")).unwrap();
    assert_eq!(w.at_harness(&["harness", "validate"]).code, 126);
}

#[test]
fn an_unresolved_conflict_fails_until_a_resolution_decides_it() {
    let w = World::new();
    lagging(&w);
    let id = id_of(&w.ws().join("b"));
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/b\"\nid = \"{id}\"\n\n[[repo]]\npath = \"../ws/b\"\nid = \"{id}\"\n"));
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains(&format!("identity:{id}")) && ran.out.contains("unresolved"), "{}", ran.out);
    let status = w.at_harness(&["harness", "status"]);
    assert!(status.out.contains("1 conflicts pending") && status.out.contains(&format!("identity:{id}")), "{}", status.out);
    assert_eq!(w.at_harness(&["harness", "resolve", &format!("identity:{id}"), "skip"]).code, 0);
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("(resolved)"), "{}", ran.out);
}

#[test]
fn a_profile_that_contradicts_the_policy_is_a_policy_conflict() {
    let w = World::new();
    lagging(&w);
    // `a` and `b` were installed in local mode.
    append(&w.harness().join("harness.toml"), "\n[policy]\nmode = \"versioned\"\nagents = [\"claude\"]\n");
    let (code, report) = w.json(&["harness", "validate", "--json"]);
    assert_eq!(code, 1, "{report}");
    let ids: Vec<&str> = report["conflicts"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["policy:../ws/a:agents", "policy:../ws/a:mode", "policy:../ws/b:agents", "policy:../ws/b:mode"], "{report}");
    for id in &ids {
        assert_eq!(w.at_harness(&["harness", "resolve", id, "skip"]).code, 0);
    }
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
}

const REVIEW: &str = "---\nname: review\ndescription: Review a diff.\n---\nRead the diff first.\n";

#[test]
fn a_pack_item_two_packs_give_is_a_conflict() {
    let w = World::new();
    lagging(&w);
    put(&w.harness(), "packs/acme/skills/review/SKILL.md", REVIEW);
    put(&w.harness(), "packs/acme-web/pack.toml", "name = \"acme-web\"\nversion = \"0.1.0\"\nlicense = \"LicenseRef-Internal\"\n");
    put(&w.harness(), "packs/acme-web/skills/review/SKILL.md", REVIEW);
    let (code, report) = w.json(&["harness", "validate", "--json"]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["conflicts"][0]["id"], "skill:review");
    assert_eq!(report["conflicts"][0]["between"], serde_json::json!(["acme", "acme-web"]));
    assert_eq!(w.at_harness(&["harness", "resolve", "skill:review", "take=acme"]).code, 0);
    assert_eq!(w.at_harness(&["harness", "validate"]).code, 0);
}

#[test]
fn tags_that_contradict_requires_or_excludes_fail() {
    let w = World::new();
    lagging(&w);
    put(&w.harness(), "packs/acme/rules/style.md", "Keep functions short.\n");
    append(&w.harness().join("packs/acme/pack.toml"), "\n[rules.style]\nrequires = [\"backend\"]\nexcludes = [\"legacy\"]\n");
    w.fleet("\n[[repo]]\npath = \"../ws/b\"\ntags = [\"legacy\"]\npacks = [\"acme\"]\n");
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("requires the tags [\"backend\"]") && ran.out.contains("excludes [\"legacy\"]"), "{}", ran.out);
    w.fleet("\n[[repo]]\npath = \"../ws/b\"\ntags = [\"backend\"]\npacks = [\"acme\"]\n");
    assert_eq!(w.at_harness(&["harness", "validate"]).code, 0);
}

#[test]
fn a_pack_outside_the_namespace_fails() {
    let w = World::new();
    lagging(&w);
    put(&w.harness(), "packs/other/pack.toml", "name = \"other\"\nversion = \"0.1.0\"\nlicense = \"LicenseRef-Internal\"\n");
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("packs/other") && ran.out.contains("outside the namespace"), "{}", ran.out);
    fs::remove_dir_all(w.harness().join("packs/other")).unwrap();
    w.fleet("\n[[repo]]\npath = \"../ws/b\"\npacks = [\"core\", \"other\"]\n");
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("\"other\", outside the namespace"), "{}", ran.out);
}

#[test]
fn a_credential_in_a_pack_fails_and_its_value_is_never_printed() {
    let w = World::new();
    lagging(&w);
    put(&w.harness(), "packs/acme/skills/leaky/SKILL.md", &format!("---\nname: leaky\ndescription: Leaks.\n---\napi_key = \"{TOKEN}\"\n"));
    let ran = w.at_harness(&["harness", "validate"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("packs/acme/skills/leaky/SKILL.md:5") && ran.out.contains("holds a credential"), "{}", ran.out);
    assert!(!ran.out.contains(TOKEN) && !ran.err.contains(TOKEN));
    let (_, json) = w.json(&["harness", "validate", "--json"]);
    assert!(!json.to_string().contains(TOKEN));
}

#[test]
fn status_counts_repositories_by_state_and_conflicts() {
    let w = World::new();
    lagging(&w);
    let id = id_of(&w.ws().join("a"));
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/a\"\nid = \"{id}\"\n\n[[repo]]\npath = \"../ws/b\"\n\n[[repo]]\npath = \"../ws/c\"\n"));
    fs::rename(w.ws().join("a"), w.ws().join("a-new")).unwrap();
    let ran = w.at_harness(&["harness", "status"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("acme: 3 repositories: 1 current, 0 drift, 1 moved, 1 unable"), "{}", ran.out);
    assert!(ran.out.contains("0 conflicts pending"), "{}", ran.out);
    let (_, json) = w.json(&["harness", "status", "--json"]);
    assert_eq!(json["repos"].as_array().unwrap().len(), 3);
}

#[test]
fn none_of_the_three_commands_writes_a_file() {
    let w = World::new();
    lagging(&w);
    let id = id_of(&w.ws().join("a"));
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/a\"\nid = \"{id}\"\n\n[[repo]]\npath = \"../ws/b\"\n"));
    fs::rename(w.ws().join("a"), w.ws().join("a-new")).unwrap();
    put(&w.harness(), "packs/acme/skills/leaky/SKILL.md", &format!("---\nname: leaky\ndescription: Leaks.\n---\napi_key = \"{TOKEN}\"\n"));
    let before = (tree(&w.dir.path().join("work")), tree(&w.home()));
    for command in ["plan", "validate", "status"] {
        for json in [false, true] {
            let mut args = vec!["harness", command];
            if json {
                args.push("--json");
            }
            let ran = w.at_harness(&args);
            assert!(matches!(ran.code, 0 | 1 | 126), "{args:?}: {}{}", ran.out, ran.err);
        }
    }
    assert_eq!((tree(&w.dir.path().join("work")), tree(&w.home())), before, "a read-only command wrote a file");
}

#[test]
fn a_profile_that_names_no_organization_is_a_policy_conflict_nobody_settles_by_decision() {
    let w = World::new();
    for name in ["a", "b"] {
        w.repo(name);
    }
    w.install("a");
    w.install_without_org("b");
    w.init();
    w.fleet("\n[[repo]]\npath = \"../ws/a\"\n\n[[repo]]\npath = \"../ws/b\"\n");
    let profile = fs::read_to_string(w.ws().join("b/.git/forjen/forjen.toml")).unwrap();

    let (code, report) = w.json(&["harness", "validate", "--json"]);
    assert_eq!(code, 1, "{report}");
    let ids: Vec<&str> = report["conflicts"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["policy:../ws/b:org"], "{report}");
    assert!(report["repos"][0]["problems"][0].as_str().unwrap().contains("org = \"acme\""), "{report}");
    // A resolution does not make the repository read the right namespace.
    let refused = w.at_harness(&["harness", "resolve", "policy:../ws/b:org", "skip"]);
    assert_ne!(refused.code, 0, "no decision is recorded for it: {}{}", refused.out, refused.err);
    assert!(refused.err.contains("org = "), "{}", refused.err);
    assert_eq!(w.at_harness(&["harness", "validate"]).code, 1);

    let (code, plan) = w.json(&["harness", "plan", "--json"]);
    assert_eq!(code, 1, "{plan}");
    assert_eq!(plan["repos"][0]["state"], "current", "{plan}");
    assert_eq!(plan["repos"][1]["state"], "drift", "{plan}");
    assert!(plan["repos"][1]["changes"].as_array().is_none_or(Vec::is_empty), "update leaves it to a person, so nothing is planned: {plan}");
    assert_eq!(w.at_harness(&["harness", "status"]).code, 1);
    assert_eq!(fs::read_to_string(w.ws().join("b/.git/forjen/forjen.toml")).unwrap(), profile, "the profile is the repository's");
}

#[cfg(unix)]
#[test]
fn a_packs_directory_that_is_a_link_is_a_finding_and_is_not_followed() {
    let w = World::new();
    w.init();
    let elsewhere = w.dir.path().join("elsewhere");
    fs::rename(w.harness().join("packs"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, w.harness().join("packs")).unwrap();
    let (code, report) = w.json(&["harness", "validate", "--json"]);
    assert_eq!(code, 1, "{report}");
    assert!(report["problems"][0].as_str().unwrap().contains("symbolic link"), "{report}");
}
