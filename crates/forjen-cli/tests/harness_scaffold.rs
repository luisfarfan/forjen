//! `forjen harness init`: the scaffold of an organization's harness root, its opt-in integrations and the
//! native skill. Synthetic organizations in temporary directories; no real name, path or content.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

struct World {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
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

    /// The directory the harness is written in (it does not exist until something writes it).
    fn root(&self) -> PathBuf {
        self.dir.path().join("work/harness")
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

    fn forjen(&self, args: &[&str]) -> Ran {
        fs::create_dir_all(self.dir.path().join("work")).unwrap();
        self.run_in(&self.dir.path().join("work"), args)
    }

    fn init(&self, extra: &[&str]) -> Ran {
        let mut args = vec!["harness", "init", "harness", "--org", "acme"];
        args.extend_from_slice(extra);
        self.forjen(&args)
    }
}

/// Every file under `dir` with its bytes, by relative path; empty when `dir` does not exist.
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

const BASE: [&str; 5] = ["README.md", "fleet.toml", "harness.lock", "harness.toml", "packs/acme/pack.toml"];
const INTEGRATION_FILES: [&str; 5] = [
    ".github/workflows/forjen-harness.yml",
    ".gitlab-ci.yml",
    ".claude/skills/forjen-harness/SKILL.md",
    ".agents/skills/forjen-harness/SKILL.md",
    "flow.config.json",
];

/// The files of a harness root, without the journal FORJEN keeps beside it.
fn files(root: &Path) -> Vec<String> {
    tree(root).into_keys().filter(|p| !p.starts_with(".forjen/")).collect()
}

#[test]
fn a_dry_run_lists_every_file_and_writes_none() {
    let w = World::new();
    let ran = w.init(&["--with", "github,gitlab,claude,codex,rein", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    for path in BASE.iter().chain(INTEGRATION_FILES.iter()) {
        assert!(ran.out.contains(path), "{path} is not listed:\n{}", ran.out);
    }
    assert!(ran.out.contains("Dry run: nothing was changed"), "{}", ran.out);
    assert!(!w.root().exists(), "a dry run created the directory");
    assert!(tree(w.dir.path()).keys().all(|p| p.starts_with("home/")), "a dry run wrote: {:?}", tree(w.dir.path()).keys().collect::<Vec<_>>());
}

#[test]
fn init_writes_the_harness_and_records_each_file_in_the_lock() {
    let w = World::new();
    let ran = w.init(&["--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(files(&w.root()), BASE.map(String::from));
    let root = w.root();
    assert!(text(&root, "harness.toml").contains("org = \"acme\""));
    let pack = text(&root, "packs/acme/pack.toml");
    assert!(pack.contains("name = \"acme\""));
    let lock: serde_json::Value = serde_json::from_str(&text(&root, "harness.lock")).unwrap();
    assert_eq!(lock["template"], 1);
    let recorded: BTreeMap<String, String> =
        lock["files"].as_array().unwrap().iter().map(|f| (f["path"].as_str().unwrap().into(), f["sha256"].as_str().unwrap().into())).collect();
    let owned: Vec<&str> = recorded.keys().map(String::as_str).collect();
    assert_eq!(owned, ["README.md", "fleet.toml", "harness.toml", "packs/acme/pack.toml"]);
    for (path, sha) in &recorded {
        assert_eq!(*sha, Sha256::digest(fs::read(root.join(path)).unwrap()).iter().map(|b| format!("{b:02x}")).collect::<String>(), "{path}");
    }
    let lint = w.run_in(&root, &["pack", "lint", "packs/acme"]);
    assert_eq!(lint.code, 0, "the organization pack is not a valid pack: {}{}", lint.out, lint.err);
}

#[test]
fn a_second_init_changes_nothing_and_an_existing_file_is_kept() {
    let w = World::new();
    fs::create_dir_all(w.root()).unwrap();
    fs::write(w.root().join("README.md"), "mine\n").unwrap();
    let first = w.init(&["--yes"]);
    assert_eq!(first.code, 0, "{}{}", first.out, first.err);
    assert!(first.out.contains("README.md") && first.out.contains("exists and is not managed"), "{}", first.out);
    assert_eq!(text(&w.root(), "README.md"), "mine\n");
    assert_eq!(files(&w.root()), BASE.map(String::from));
    let before = tree(&w.root());
    let second = w.init(&["--yes"]);
    assert_eq!(second.code, 0, "{}{}", second.out, second.err);
    assert!(second.out.contains("Nothing to change"), "{}", second.out);
    assert_eq!(tree(&w.root()), before, "a second init changed the harness root");
}

#[test]
fn a_file_a_person_edited_is_kept_by_a_later_init() {
    let w = World::new();
    assert_eq!(w.init(&["--yes"]).code, 0);
    fs::write(w.root().join("fleet.toml"), "schema = 1\n# mine\n").unwrap();
    let again = w.init(&["--yes"]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    assert_eq!(text(&w.root(), "fleet.toml"), "schema = 1\n# mine\n");
}

#[test]
fn integrations_are_opt_in_and_written_only_into_the_directory() {
    let w = World::new();
    assert_eq!(w.init(&["--yes"]).code, 0);
    assert!(files(&w.root()).iter().all(|p| !INTEGRATION_FILES.contains(&p.as_str())), "an integration was written without --with");

    let all = World::new();
    let ran = all.init(&["--with", "github,gitlab,claude,codex,rein", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let mut expected: Vec<String> = BASE.iter().chain(INTEGRATION_FILES.iter()).map(|p| p.to_string()).collect();
    expected.sort();
    assert_eq!(files(&all.root()), expected);
    let outside: Vec<String> = tree(all.dir.path()).into_keys().filter(|p| !p.starts_with("work/harness/") && !p.starts_with("home/")).collect();
    assert!(outside.is_empty(), "written outside the directory: {outside:?}");
    let manifest = text(&all.root(), "harness.toml");
    for name in ["github", "gitlab", "claude", "codex", "rein"] {
        assert!(manifest.contains(&format!("{name} = true")), "{name} is not recorded in harness.toml:\n{manifest}");
    }
}

#[test]
fn an_unknown_integration_or_a_bad_organization_changes_nothing() {
    let w = World::new();
    let unknown = w.init(&["--with", "jenkins", "--yes"]);
    assert_ne!(unknown.code, 0);
    assert!(unknown.err.contains("jenkins"), "{}", unknown.err);
    let bad = w.forjen(&["harness", "init", "harness", "--org", "Acme Inc", "--yes"]);
    assert_ne!(bad.code, 0);
    assert!(bad.err.contains("--org"), "{}", bad.err);
    assert!(!w.root().exists());
}

#[test]
fn the_ci_files_validate_read_only_without_a_secret_and_the_rein_gate_names_forjen_verify() {
    let w = World::new();
    assert_eq!(w.init(&["--with", "github,gitlab,claude,codex,rein", "--yes"]).code, 0);
    let root = w.root();
    for path in [".github/workflows/forjen-harness.yml", ".gitlab-ci.yml"] {
        let yaml = text(&root, path);
        assert!(yaml.contains("forjen harness validate"), "{path} does not validate the harness");
        assert!(!yaml.contains("secrets.") && !yaml.to_lowercase().contains("token"), "{path} uses a secret");
        subset_of_yaml(path, &yaml);
        ruby_parses(&root.join(path));
    }
    let github = text(&root, ".github/workflows/forjen-harness.yml");
    assert!(github.contains("contents: read") && !github.contains("write"), "the workflow is not read-only");
    assert!(github.contains("persist-credentials: false"), "the checkout keeps credentials");
    for path in [".github/workflows/forjen-harness.yml", ".gitlab-ci.yml"] {
        let yaml = text(&root, path);
        assert!(yaml.contains("FORJEN_SHA256: \"\""), "{path} declares no checksum to fill in");
        assert!(yaml.contains("[ -z \"$FORJEN_SHA256\" ]") && yaml.contains("exit 1"), "{path} does not fail closed");
        assert!(yaml.contains("sha256sum") && yaml.contains("not the pinned"), "{path} does not verify the archive");
        assert!(!yaml.contains("install.sh"), "{path} runs a downloaded script");
    }
    assert!(text(&root, ".gitlab-ci.yml").contains("FORJEN_IMAGE"), "the image is not a variable");
    let rein: serde_json::Value = serde_json::from_str(&text(&root, "flow.config.json")).unwrap();
    assert_eq!(rein["gate"]["certifier"]["command"], serde_json::json!(["forjen", "verify"]));
}

/// The YAML the templates use is block mappings, lists and scalars: two-space indentation, no tabs, every
/// line a key, a list item, a comment or the continuation of a block scalar.
fn subset_of_yaml(path: &str, yaml: &str) {
    let mut block: Option<usize> = None;
    for (number, line) in yaml.lines().enumerate().map(|(n, l)| (n + 1, l)) {
        assert!(!line.contains('\t'), "{path}:{number}: a tab");
        let indent = line.len() - line.trim_start().len();
        if line.trim().is_empty() {
            continue;
        }
        if let Some(parent) = block {
            if indent > parent {
                continue;
            }
            block = None;
        }
        let body = line.trim_start();
        assert!(indent % 2 == 0, "{path}:{number}: odd indentation");
        let content = body.strip_prefix("- ").unwrap_or(body);
        assert!(body.starts_with('#') || body.starts_with("- ") || content.contains(':'), "{path}:{number}: not a mapping or a list: {line:?}");
        assert_eq!(content.matches('"').count() % 2, 0, "{path}:{number}: unbalanced quotes");
        if content.ends_with(": |") || content.ends_with(": >") || body == "- |" || body == "- >" {
            block = Some(indent);
        }
    }
}

/// A real YAML parser when the machine has one (Ruby ships with it); otherwise the subset check stands.
fn ruby_parses(path: &Path) {
    let Ok(out) = Command::new("ruby").args(["-ryaml", "-e", "YAML.safe_load(File.read(ARGV[0]), aliases: false)"]).arg(path).output() else {
        return;
    };
    assert!(out.status.success(), "{} does not parse: {}", path.display(), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn no_generated_file_holds_a_credential() {
    let w = World::new();
    assert_eq!(w.init(&["--with", "github,gitlab,claude,codex,rein", "--yes"]).code, 0);
    // The same repository, read by discovery: no agent file of the harness is `secret-bearing`.
    let root = w.root();
    for args in [&["init", "-q"][..], &["add", "-A"], &["-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "-m", "first"]] {
        let out = Command::new("git")
            .current_dir(&root)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
    let found = w.run_in(&root, &["harness", "discover", ".", "--json"]);
    assert!(!found.out.contains("secret-bearing"), "{}", found.out);
    assert!(found.out.contains("forjen-harness"), "{}", found.out);
}

#[test]
fn the_guide_is_printed_and_the_skill_only_calls_the_harness_commands() {
    let w = World::new();
    let guide = w.forjen(&["guide", "harness"]);
    assert_eq!(guide.code, 0, "{}", guide.err);
    assert!(guide.out.contains("forjen harness init") && guide.out.contains("harness.lock"), "{}", guide.out);

    assert_eq!(w.init(&["--with", "claude,codex", "--yes"]).code, 0);
    let claude = text(&w.root(), ".claude/skills/forjen-harness/SKILL.md");
    assert_eq!(claude, text(&w.root(), ".agents/skills/forjen-harness/SKILL.md"));
    assert!(claude.starts_with("---\nname: forjen-harness\n"));
    let mut calls = 0;
    for span in claude.split('`').skip(1).step_by(2) {
        if span.starts_with("forjen") {
            calls += 1;
            assert!(span.starts_with("forjen harness") || span == "forjen guide harness", "the skill calls {span:?}");
        }
    }
    assert!(calls >= 2 && claude.contains("`forjen guide harness`"));
}

#[test]
fn rollback_in_the_harness_root_undoes_the_init() {
    let w = World::new();
    assert_eq!(w.init(&["--with", "github", "--yes"]).code, 0);
    let back = w.run_in(&w.root(), &["rollback"]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    assert!(files(&w.root()).is_empty(), "left behind: {:?}", files(&w.root()));
}

/// A git repository at `work/repo`, which a harness root cannot be a subdirectory of.
fn repo_with_subdir_root(w: &World) -> (PathBuf, PathBuf) {
    let top = w.dir.path().join("work/repo");
    fs::create_dir_all(&top).unwrap();
    let git = Command::new("git").current_dir(&top).args(["init", "-q"]).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    assert!(git.status.success());
    (top.clone(), top.join("harness"))
}

#[test]
fn a_harness_root_inside_a_repository_but_not_at_its_top_is_refused_and_nothing_is_written() {
    let w = World::new();
    let (top, sub) = repo_with_subdir_root(&w);
    let ran = w.run_in(&top, &["harness", "init", "harness", "--org", "acme", "--yes"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("top level"), "{}", ran.err);
    assert!(!sub.exists() && tree(&w.home()).is_empty(), "nothing was written");
    // The top level itself is a harness root.
    let ran = w.run_in(&top, &["harness", "init", ".", "--org", "acme", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
}

#[test]
fn every_command_run_in_a_harness_that_is_below_a_repositorys_top_refuses() {
    let w = World::new();
    let (top, sub) = repo_with_subdir_root(&w);
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("harness.toml"), "schema = 1\norg = \"acme\"\n").unwrap();
    for args in [["harness", "validate"], ["harness", "plan"], ["harness", "status"], ["harness", "update"], ["rollback", ""]] {
        let args: Vec<&str> = args.into_iter().filter(|a| !a.is_empty()).collect();
        let ran = w.run_in(&sub, &args);
        assert_eq!(ran.code, 126, "{args:?}: {}{}", ran.out, ran.err);
        assert!(ran.err.contains("top level"), "{args:?}: {}", ran.err);
    }
    assert!(tree(&w.home()).is_empty() && tree(&top).keys().all(|p| p.starts_with("harness/") || p.starts_with(".git/")), "nothing was written");
}
