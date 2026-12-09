//! `forjen harness import` and `forjen harness resolve`: adopting the legacy harnesses of a workspace, on
//! synthetic organizations made in temporary directories. Nothing here names a real company, path or content.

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

fn git_in(dir: &Path, args: &[&str]) {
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
}

/// The identity import writes as a consumer: `git:` and the root commit.
fn id_of(dir: &Path) -> String {
    let out = Command::new("git").current_dir(dir).args(["rev-list", "--max-parents=0", "HEAD"]).output().unwrap();
    format!("git:{}", String::from_utf8_lossy(&out.stdout).lines().next().unwrap())
}

impl World {
    fn new() -> World {
        let world = World { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(world.home()).unwrap();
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
    fn repo(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = self.ws().join(name);
        for (rel, content) in files {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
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

    /// The harness root of organization `acme`, scaffolded.
    fn init(&self) {
        fs::create_dir_all(self.dir.path().join("work")).unwrap();
        let ran = self.run_in(&self.dir.path().join("work"), &["harness", "init", "harness", "--org", "acme", "--yes"]);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    }

    fn import(&self, extra: &[&str]) -> Ran {
        let mut args = vec!["harness", "import", "../ws"];
        args.extend_from_slice(extra);
        self.run_in(&self.harness(), &args)
    }

    fn resolve(&self, args: &[&str]) -> Ran {
        let mut all = vec!["harness", "resolve"];
        all.extend_from_slice(args);
        self.run_in(&self.harness(), &all)
    }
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

fn text(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn pack_files(w: &World) -> Vec<String> {
    tree(&w.harness().join("packs/acme")).into_keys().collect()
}

const REVIEW: &str = "---\nname: review\ndescription: Review a diff.\n---\nRead the diff first.\n";
const SHIP: &str = "Ship it.\n";
const STYLE: &str = "Keep functions short.\n";

/// Three repositories: `a` and `b` hold the same skill, rule and command; `c` holds neither, and a repository
/// of every kind of file that must never be copied.
fn legacy(w: &World) {
    let shared: Vec<(&str, &str)> =
        vec![(".claude/skills/review/SKILL.md", REVIEW), (".claude/commands/ship.md", SHIP), (".claude/rules/style.md", STYLE)];
    let leaky = format!("---\nname: leaky\n---\nSet the key:\n\napi_key = \"{TOKEN}\"\n");
    let mut a = shared.clone();
    a.extend([
        ("Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\n"),
        (".claude/settings.json", "{\"hooks\": {}}\n"),
        (".claude/skills/review/scripts/run.sh", "#!/bin/sh\necho hi\n"),
        ("AGENTS.md", "Specific to a.\n"),
        (".claude/rules/api.md", "---\npaths:\n  - src/api/**\n---\nNo raw SQL.\n"),
        (".claude/skills/leaky/SKILL.md", leaky.as_str()),
    ]);
    w.repo("a", &a);
    w.repo("b", &shared);
    w.repo("c", &[("package.json", "{}\n")]);
}

#[test]
fn each_repository_joins_the_fleet_with_its_id_its_relative_path_and_its_tags() {
    let w = World::new();
    legacy(&w);
    w.init();
    let found = w.run_in(&w.dir.path().join("work"), &["harness", "discover", "ws", "--json"]);
    let found: serde_json::Value = serde_json::from_str(&found.out).unwrap();
    let ran = w.import(&["--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let fleet = text(&w.harness(), "fleet.toml");
    let parsed: toml::Table = toml::from_str(&fleet).unwrap();
    let repos = parsed["repo"].as_array().unwrap();
    assert_eq!(repos.len(), 3, "{fleet}");
    for (entry, repo) in repos.iter().zip(found["repos"].as_array().unwrap()) {
        assert_eq!(entry["id"].as_str(), repo["identity"].as_str(), "{fleet}");
        assert_eq!(entry["path"].as_str().unwrap(), format!("../ws/{}", repo["path"].as_str().unwrap()), "{fleet}");
        let tags: Vec<&str> = repo["technologies"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
        let written: Vec<&str> = entry.get("tags").map(|t| t.as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect()).unwrap_or_default();
        assert_eq!(written, tags, "{fleet}");
    }
    assert!(repos[0]["tags"].as_array().is_some_and(|t| !t.is_empty()), "a holds a Cargo.toml: {fleet}");
    assert!(fleet.contains("# The repositories this harness is distributed to"), "the text a person keeps was rewritten:\n{fleet}");
}

#[test]
fn a_rerun_changes_nothing() {
    let w = World::new();
    legacy(&w);
    w.init();
    assert_eq!(w.import(&["--yes"]).code, 0);
    let before = tree(&w.harness());
    let again = w.import(&["--yes"]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    assert!(again.out.contains("Nothing to change"), "{}", again.out);
    assert_eq!(tree(&w.harness()), before, "a second import changed the harness root");
}

#[test]
fn portable_items_are_copied_once_with_the_repositories_that_held_them() {
    let w = World::new();
    legacy(&w);
    w.init();
    let ran = w.import(&["--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(pack_files(&w), ["commands/ship.md", "pack.toml", "rules/style.md", "skills/review/SKILL.md"]);
    let pack = w.harness().join("packs/acme");
    assert_eq!(text(&pack, "skills/review/SKILL.md"), REVIEW);
    assert_eq!(text(&pack, "commands/ship.md"), SHIP);
    assert_eq!(text(&pack, "rules/style.md"), STYLE);
    let manifest: toml::Table = toml::from_str(&text(&pack, "pack.toml")).unwrap();
    for (group, name) in [("skills", "review"), ("commands", "ship"), ("rules", "style")] {
        let mut held: Vec<&str> = manifest[group][name]["consumers"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
        held.sort();
        let mut want = [id_of(&w.ws().join("a")), id_of(&w.ws().join("b")), "a".to_string(), "b".to_string()];
        want.sort();
        assert_eq!(held, want, "{group}.{name}");
    }
    let lint = w.run_in(&w.harness(), &["pack", "lint", "packs/acme"]);
    assert_eq!(lint.code, 0, "the organization pack is not a valid pack: {}{}", lint.out, lint.err);
}

#[test]
fn adapters_repo_specific_and_secret_bearing_files_are_never_copied_and_the_sources_are_untouched() {
    let w = World::new();
    legacy(&w);
    w.init();
    let before = tree(&w.ws());
    let ran = w.import(&["--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(tree(&w.ws()), before, "the repositories changed");
    let copied = pack_files(&w).join("\n");
    for never in ["settings", "run.sh", "AGENTS", "api.md", "leaky"] {
        assert!(!copied.contains(never), "{never} was copied:\n{copied}");
    }
    assert!(ran.out.contains("secret-bearing") && ran.out.contains("leaky/SKILL.md:6"), "{}", ran.out);
    for (path, bytes) in tree(&w.harness()) {
        assert!(!String::from_utf8_lossy(&bytes).contains(TOKEN), "{path} holds the credential");
    }
    assert!(!ran.out.contains(TOKEN) && !ran.err.contains(TOKEN));
}

/// `b` holds `review` with other content than `a`.
fn diverge(w: &World) {
    legacy(w);
    let b = w.ws().join("b/.claude/skills/review/SKILL.md");
    fs::write(&b, "---\nname: review\ndescription: Review a diff another way.\n---\nStart from the tests.\n").unwrap();
    git_in(&w.ws().join("b"), &["commit", "-q", "-am", "diverge"]);
}

#[test]
fn a_name_held_with_different_content_is_a_conflict_left_out_until_it_is_resolved() {
    let w = World::new();
    diverge(&w);
    w.init();
    let ran = w.import(&["--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("skill:review") && ran.out.contains("forjen harness resolve skill:review"), "{}", ran.out);
    assert_eq!(pack_files(&w), ["commands/ship.md", "pack.toml", "rules/style.md"], "the conflict blocks only its own item");
    assert!(!text(&w.harness(), "packs/acme/pack.toml").contains("skills.review"));

    let decided = w.resolve(&["skill:review", "take=a", "--reason", "a is the newer"]);
    assert_eq!(decided.code, 0, "{}{}", decided.out, decided.err);
    let manifest = text(&w.harness(), "harness.toml");
    assert!(
        manifest.contains("[[resolution]]") && manifest.contains("conflict = \"skill:review\"") && manifest.contains("choose = \"a\""),
        "{manifest}"
    );
    assert!(manifest.contains("reason = \"a is the newer\""), "{manifest}");

    let done = w.import(&["--yes"]);
    assert_eq!(done.code, 0, "{}{}", done.out, done.err);
    assert_eq!(text(&w.harness(), "packs/acme/skills/review/SKILL.md"), REVIEW, "take=a is a's version");
    let pack_toml = text(&w.harness(), "packs/acme/pack.toml");
    assert!(pack_toml.contains(&id_of(&w.ws().join("a"))) && pack_toml.contains(&id_of(&w.ws().join("b"))), "{pack_toml}");
    let again = w.import(&["--yes"]);
    assert!(again.out.contains("Nothing to change"), "{}", again.out);
}

#[test]
fn skip_leaves_the_name_out_and_rename_keeps_both_versions() {
    let skipped = World::new();
    diverge(&skipped);
    skipped.init();
    assert_eq!(skipped.resolve(&["skill:review", "skip"]).code, 0);
    let ran = skipped.import(&["--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(!pack_files(&skipped).iter().any(|p| p.starts_with("skills/")), "{:?}", pack_files(&skipped));

    let renamed = World::new();
    diverge(&renamed);
    renamed.init();
    assert_eq!(renamed.resolve(&["skill:review", "rename=review-b"]).code, 0);
    let ran = renamed.import(&["--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let pack = renamed.harness().join("packs/acme");
    assert_eq!(text(&pack, "skills/review/SKILL.md"), REVIEW);
    let second = text(&pack, "skills/review-b/SKILL.md");
    assert!(second.contains("name: review-b") && second.contains("Start from the tests."), "{second}");
    let manifest: toml::Table = toml::from_str(&text(&pack, "pack.toml")).unwrap();
    assert_eq!(manifest["skills"]["review"]["consumers"].as_array().unwrap().len(), 2, "one holder: its identity and its name");
    let b: Vec<&str> = manifest["skills"]["review-b"]["consumers"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    assert!(b.contains(&"b") && b.contains(&id_of(&renamed.ws().join("b")).as_str()), "{b:?}");
    assert_eq!(renamed.run_in(&renamed.harness(), &["pack", "lint", "packs/acme"]).code, 0);
}

#[test]
fn a_decision_that_names_no_holder_changes_nothing_and_stays_a_conflict() {
    let w = World::new();
    diverge(&w);
    w.init();
    assert_eq!(w.resolve(&["skill:review", "take=nowhere"]).code, 0);
    let ran = w.import(&["--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("take=nowhere names no repository"), "{}", ran.out);
    assert!(!pack_files(&w).iter().any(|p| p.starts_with("skills/")));
    // A conflict is decided once, and a malformed id or choice writes nothing.
    let before = tree(&w.harness());
    assert_ne!(w.resolve(&["skill:review", "skip"]).code, 0);
    for bad in [&["review", "skip"][..], &["skill:review", "keep"], &["identity:git:1", "rename=x"]] {
        assert_ne!(w.resolve(bad).code, 0, "{bad:?}");
    }
    assert_eq!(tree(&w.harness()), before);
}

#[test]
fn two_clones_of_one_project_are_not_imported_until_one_is_taken() {
    let w = World::new();
    legacy(&w);
    let clone = w.dir.path().join("work/ws/a-clone");
    let out = Command::new("git")
        .args(["clone", "-q"])
        .arg(w.ws().join("a"))
        .arg(&clone)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    w.init();
    let ran = w.import(&["--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("identity:git:"), "{}", ran.out);
    let fleet = text(&w.harness(), "fleet.toml");
    assert!(!fleet.contains("../ws/a\"") && !fleet.contains("a-clone"), "an ambiguous repository joined the fleet:\n{fleet}");
    let id = ran.out.split("identity:").nth(1).unwrap().split_whitespace().next().unwrap().to_string();
    assert_eq!(w.resolve(&[&format!("identity:{id}"), "take=a"]).code, 0);
    let done = w.import(&["--yes"]);
    assert_eq!(done.code, 0, "{}{}", done.out, done.err);
    assert!(text(&w.harness(), "fleet.toml").contains("../ws/a\""));
}

#[test]
fn a_dry_run_writes_nothing_and_an_applied_import_is_undone_by_rollback() {
    let w = World::new();
    legacy(&w);
    w.init();
    let fresh = tree(&w.harness());
    let sources = tree(&w.ws());
    let dry = w.import(&["--dry-run"]);
    assert_eq!(dry.code, 0, "{}{}", dry.out, dry.err);
    assert!(dry.out.contains("packs/acme/skills/review/SKILL.md") && dry.out.contains("Dry run: nothing was changed"), "{}", dry.out);
    assert_eq!(tree(&w.harness()), fresh, "a dry run wrote");
    assert_eq!(tree(&w.ws()), sources);

    assert_eq!(w.import(&["--yes"]).code, 0);
    assert_ne!(tree(&w.harness()), fresh);
    let back = w.run_in(&w.harness(), &["rollback"]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    let restored: BTreeMap<String, Vec<u8>> = tree(&w.harness()).into_iter().filter(|(p, _)| !p.starts_with(".forjen/")).collect();
    assert_eq!(
        restored,
        fresh.into_iter().filter(|(p, _)| !p.starts_with(".forjen/")).collect::<BTreeMap<_, _>>(),
        "rollback left the import behind"
    );
    assert_eq!(tree(&w.ws()), sources);
}

#[test]
fn a_resolution_is_undone_by_rollback_too() {
    let w = World::new();
    diverge(&w);
    w.init();
    let before = text(&w.harness(), "harness.toml");
    assert_eq!(w.resolve(&["skill:review", "skip"]).code, 0);
    assert_ne!(text(&w.harness(), "harness.toml"), before);
    assert_eq!(w.run_in(&w.harness(), &["rollback"]).code, 0);
    assert_eq!(text(&w.harness(), "harness.toml"), before);
}

#[test]
fn import_needs_the_harness_root_and_an_initialized_pack() {
    let w = World::new();
    legacy(&w);
    let bare = w.dir.path().join("work/bare");
    fs::create_dir_all(&bare).unwrap();
    let ran = w.run_in(&bare, &["harness", "import", "../ws", "--yes"]);
    assert_ne!(ran.code, 0);
    assert!(ran.err.contains("harness.toml"), "{}", ran.err);
    assert!(tree(&bare).is_empty());
}
