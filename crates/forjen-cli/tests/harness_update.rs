//! `forjen harness update`, on synthetic organizations made in temporary directories: adoption, partial
//! failure, preservation of what a person edited and rollback. Nothing here names a real company, path or content.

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
        self.run_env(cwd, args, &[])
    }

    fn run_env(&self, cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command.env_remove("FORJEN_ORG");
        let out = command
            .current_dir(cwd)
            .args(args)
            .envs(envs.iter().copied())
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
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

/// The organizations' state but the inventories `update` records: the packs and their history.
fn org_state(w: &World) -> BTreeMap<String, Vec<u8>> {
    tree(&w.home().join("orgs")).into_iter().filter(|(path, _)| !path.starts_with("acme/inventory/")).collect()
}

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The file FORJEN wrote in `.claude/skills/` of a repository where FORJEN is installed.
fn skill_of(dir: &Path) -> String {
    tree(dir).into_keys().find(|p| p.starts_with(".claude/skills/")).expect("init wrote a skill")
}

fn clean(dir: &Path) -> bool {
    git_in(dir, &["status", "--porcelain"]).is_empty()
}

fn head(dir: &Path) -> String {
    git_in(dir, &["rev-parse", "HEAD"])
}

/// `a` has a legacy harness to adopt, `b` lags (a file FORJEN wrote is gone), `c` was renamed after the
/// fleet listed it, and the harness root lost its README.
struct Scene {
    w: World,
    c_id: String,
    /// The file of `b` that is gone.
    gone: String,
}

fn scene() -> Scene {
    let w = World::new();
    for name in ["a", "b", "c"] {
        w.repo(name);
    }
    w.install("b");
    w.install("c");
    let gone = skill_of(&w.ws().join("b"));
    fs::remove_file(w.ws().join("b").join(&gone)).unwrap();
    w.init();
    let c_id = id_of(&w.ws().join("c"));
    w.fleet(&format!(
        "\n[[repo]]\npath = \"../ws/a\"\nadopt = \"local\"\n\n[[repo]]\npath = \"../ws/b\"\n\n# the third\n[[repo]]\npath = \"../ws/c\"\nid = \"{c_id}\"\n"
    ));
    fs::rename(w.ws().join("c"), w.ws().join("c2")).unwrap();
    fs::remove_file(w.harness().join("README.md")).unwrap();
    Scene { w, c_id, gone }
}

fn everything(w: &World) -> [BTreeMap<String, Vec<u8>>; 3] {
    [tree(&w.harness()), tree(&w.home()), tree(&w.ws())]
}

/// Every directory and file under `dir`, with each file's bytes and mode: what a read-only command must leave as it was.
fn every_entry(dir: &Path) -> BTreeMap<String, (bool, Vec<u8>, u32)> {
    use std::os::unix::fs::PermissionsExt;
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, (bool, Vec<u8>, u32)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if meta.is_dir() {
                out.insert(rel, (true, Vec::new(), meta.permissions().mode()));
                walk(root, &path, out);
            } else {
                out.insert(rel, (false, fs::read(&path).unwrap_or_default(), meta.permissions().mode()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn plan_status_validate_discover_check_and_dry_runs_write_nothing_anywhere() {
    // Constitution, "How every mechanism behaves": plan and check write nothing, in the repositories,
    // the harness root or FORJEN's own state.
    let Scene { w, .. } = scene();
    let up = w.at_harness(&["harness", "update", "--worktrees", "--yes"]);
    assert_eq!(up.code, 0, "{}{}", up.out, up.err);
    // A lagging repository too, so that the commands have something to report.
    let b = w.ws().join("b");
    let gone = skill_of(&b);
    fs::remove_file(b.join(&gone)).unwrap();
    let all = w.dir.path().to_path_buf();
    let before = every_entry(&all);
    let ws = w.ws().to_string_lossy().into_owned();
    let reads: Vec<(PathBuf, Vec<&str>)> = vec![
        (w.harness(), vec!["harness", "plan"]),
        (w.harness(), vec!["harness", "status"]),
        (w.harness(), vec!["harness", "validate"]),
        (w.harness(), vec!["harness", "discover", &ws]),
        (w.harness(), vec!["harness", "inventory", &ws]),
        (w.harness(), vec!["harness", "inventory", "--history", "../ws/b"]),
        (w.harness(), vec!["harness", "update", "--dry-run", "--worktrees"]),
        (w.harness(), vec!["fleet", "status"]),
        (w.harness(), vec!["fleet", "apply", "--dry-run"]),
        (b.clone(), vec!["check"]),
        (b.clone(), vec!["update", "--dry-run"]),
        (b.clone(), vec!["pack", "list"]),
        (b.clone(), vec!["pack", "history", "acme"]),
    ];
    for (cwd, args) in &reads {
        let ran = w.run_in(cwd, args);
        assert!(ran.code != 126 || args[0] == "pack", "{args:?} could not judge: {}{}", ran.out, ran.err);
        let after = every_entry(&all);
        let changed: Vec<&String> = before.keys().chain(after.keys()).filter(|k| before.get(*k) != after.get(*k)).collect();
        assert!(changed.is_empty(), "{args:?} wrote: {changed:?}");
    }
}

#[test]
fn dry_run_prints_what_it_would_do_and_writes_nothing() {
    let Scene { w, .. } = scene();
    let before = everything(&w);
    let ran = w.at_harness(&["harness", "update", "--dry-run"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    for line in [
        "template   create README.md",
        "pack       install acme 0.1.0 into the namespace of acme",
        "adopt      ../ws/a: forjen init --mode local",
        "fleet      ../ws/b",
        "path fix   fleet.toml: ../ws/c -> ../ws/c2",
        "Dry run: nothing was changed.",
    ] {
        assert!(ran.out.contains(line), "{line:?} is missing from:\n{}", ran.out);
    }
    assert!(before == everything(&w), "a dry run changed something");
}

#[test]
fn yes_installs_packs_adopts_applies_and_fixes_the_path_then_has_nothing_left_to_do() {
    let Scene { w, c_id, gone } = scene();
    let (a, b) = (w.ws().join("a"), w.ws().join("b"));
    let a_head = head(&a);
    assert!(!b.join(&gone).exists());
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);

    assert!(w.home().join("orgs/acme/packs/acme/pack.toml").is_file(), "the pack is in the namespace of its organization");
    assert!(!w.home().join("packs").exists(), "and in no other: {}", ran.out);
    assert!(w.harness().join("README.md").is_file(), "the template file is back");

    // Adopted: a profile that names the organization, its files out of version control, nothing committed.
    let profile = fs::read_to_string(a.join(".git/forjen/forjen.toml")).unwrap();
    assert!(profile.contains("org = \"acme\"") && profile.contains("acme"), "{profile}");
    assert!(tree(&a).keys().any(|p| p.starts_with(".claude/skills/")), "its agent files are there");
    assert!(clean(&a), "local mode leaves git status clean: {}", git_in(&a, &["status", "--porcelain"]));
    assert_eq!(head(&a), a_head);

    assert!(b.join(&gone).is_file(), "the repository that lagged is brought up to date");
    let fleet = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    assert!(fleet.contains("path = \"../ws/c2\"") && !fleet.contains("../ws/c\""), "{fleet}");
    assert!(fleet.contains("# the third") && fleet.contains(&c_id), "the rest of fleet.toml is as it was: {fleet}");

    let before = everything(&w);
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    assert!(again.out.contains("Nothing to do."), "{}", again.out);
    assert!(before == everything(&w), "a second run changed something");
    let plan = w.at_harness(&["harness", "plan"]);
    assert_eq!(plan.code, 0, "{}{}", plan.out, plan.err);
}

#[test]
fn a_repository_that_fails_is_reported_the_others_are_updated_and_a_rerun_converges() {
    let Scene { w, gone, .. } = scene();
    let bad = w.ws().join("c2/.git/forjen/forjen.toml");
    let good = fs::read_to_string(&bad).unwrap();
    fs::write(&bad, "schema = \n").unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("../ws/c") && ran.err.contains("profile cannot be read"), "{}", ran.err);
    assert!(w.ws().join("a/.git/forjen/forjen.toml").is_file(), "the others are adopted: {}", ran.out);
    assert!(w.ws().join("b").join(&gone).is_file(), "and updated");

    fs::write(&bad, good).unwrap();
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    let last = w.at_harness(&["harness", "update", "--yes"]);
    assert!(last.out.contains("Nothing to do.") && last.code == 0, "{}{}", last.out, last.err);
}

#[cfg(unix)]
#[test]
fn a_read_only_directory_fails_one_repository_and_only_that_one() {
    use std::os::unix::fs::PermissionsExt;
    let Scene { w, gone, .. } = scene();
    let dir = w.ws().join("b").join(gone).parent().unwrap().to_path_buf();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let writable = fs::write(dir.join("probe"), "x").is_ok();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    if writable {
        return; // permissions do not bind this user (root): there is nothing to observe
    }
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("../ws/b"), "{}", ran.err);
    assert!(w.ws().join("a/.git/forjen/forjen.toml").is_file(), "the others went on: {}", ran.out);
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(again.code, 0, "once the cause is removed it converges: {}{}", again.out, again.err);
}

#[test]
fn what_a_person_edited_is_kept_and_reported() {
    let Scene { w, .. } = scene();
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let readme = w.harness().join("README.md");
    fs::write(&readme, "mine\n").unwrap();
    let skill = w.ws().join("b").join(skill_of(&w.ws().join("b")));
    fs::write(&skill, "mine too\n").unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(fs::read_to_string(&readme).unwrap(), "mine\n");
    assert_eq!(fs::read_to_string(&skill).unwrap(), "mine too\n");
    assert!(ran.out.contains("README.md") && ran.out.contains("kept"), "{}", ran.out);
    assert!(ran.out.contains(&format!("kept       ../ws/b: {}", skill.strip_prefix(w.ws().join("b")).unwrap().display())), "{}", ran.out);
}

#[test]
fn rollback_restores_what_update_replaced_in_the_harness_root_and_in_a_repository() {
    let Scene { w, .. } = scene();
    let (fleet_before, b) = (fs::read_to_string(w.harness().join("fleet.toml")).unwrap(), w.ws().join("b"));
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_ne!(fs::read_to_string(w.harness().join("fleet.toml")).unwrap(), fleet_before);

    let root = w.at_harness(&["rollback"]);
    assert_eq!(root.code, 0, "{}{}", root.out, root.err);
    assert_eq!(fs::read_to_string(w.harness().join("fleet.toml")).unwrap(), fleet_before, "fleet.toml is as it was");
    assert!(!w.harness().join("README.md").exists(), "the file update created is gone");

    let skill = skill_of(&b);
    let repo = w.run_in(&b, &["rollback"]);
    assert_eq!(repo.code, 0, "{}{}", repo.out, repo.err);
    assert!(!b.join(&skill).exists(), "what update wrote in the repository is gone: {}", repo.out);
}

#[test]
fn nothing_is_committed_and_no_script_of_a_repository_runs() {
    let Scene { w, .. } = scene();
    let a = w.ws().join("a");
    let marker = w.dir.path().join("marker");
    put(&a, "Makefile", &format!("test:\n\ttouch {}\n", marker.display()));
    put(
        &a,
        "package.json",
        &format!("{{\"name\":\"a\",\"scripts\":{{\"test\":\"touch {}\",\"postinstall\":\"touch {}\"}}}}\n", marker.display(), marker.display()),
    );
    git_in(&a, &["add", "-A"]);
    git_in(&a, &["commit", "-q", "-m", "scripts"]);
    let heads: Vec<String> = ["a", "b", "c2"].iter().map(|n| head(&w.ws().join(n))).collect();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(!marker.exists(), "a script of the repository ran");
    let now: Vec<String> = ["a", "b", "c2"].iter().map(|n| head(&w.ws().join(n))).collect();
    assert_eq!(heads, now, "nothing was committed");
    assert!(clean(&a));
}

#[test]
fn worktrees_get_the_agent_files_when_asked() {
    let Scene { w, .. } = scene();
    let a = w.ws().join("a");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let tree_dir = w.dir.path().join("work/a-tree");
    git_in(&a, &["worktree", "add", "-q", "-b", "side", tree_dir.to_str().unwrap()]);
    assert!(!tree_dir.join(".claude").exists(), "a new working tree has none of the local files");
    let plain = w.at_harness(&["harness", "update", "--yes"]);
    assert!(plain.out.contains("Nothing to do."), "without --worktrees the other trees are not looked at: {}", plain.out);
    let ran = w.at_harness(&["harness", "update", "--yes", "--worktrees"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(tree(&tree_dir).keys().any(|p| p.starts_with(".claude/skills/")), "{}", ran.out);
    assert!(clean(&tree_dir));
}

#[test]
fn it_runs_only_in_a_harness_root() {
    let w = World::new();
    w.repo("a");
    let ran = w.run_in(&w.ws().join("a"), &["harness", "update", "--yes"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("harness.toml"), "{}", ran.err);
}

#[test]
fn renaming_a_folder_after_a_local_adoption_leaves_a_committed_file_where_it_is() {
    let w = World::new();
    let svc = w.repo("svc");
    let skill = ".claude/skills/rev/SKILL.md";
    put(&svc, skill, "---\nname: rev\ndescription: Review.\n---\nRead the diff.\n");
    git_in(&svc, &["add", "-A"]);
    git_in(&svc, &["commit", "-q", "-m", "the team's skill"]);
    w.init();
    let imported = w.at_harness(&["harness", "import", "../ws", "--yes"]);
    assert_eq!(imported.code, 0, "{}{}", imported.out, imported.err);
    let pack = fs::read_to_string(w.harness().join("packs/acme/pack.toml")).unwrap();
    assert!(pack.contains(&id_of(&svc)) && pack.contains("\"svc\""), "consumers carry the identity and the name: {pack}");
    let fleet = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    w.fleet(&fleet.replacen("schema = 1\n", "", 1).replace("path = \"../ws/svc\"\n", "path = \"../ws/svc\"\nadopt = \"local\"\n"));
    let first = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(first.code, 0, "{}{}", first.out, first.err);
    assert!(svc.join(skill).is_file() && clean(&svc), "{}", first.out);

    fs::rename(&svc, w.ws().join("svc-renamed")).unwrap();
    let renamed = w.ws().join("svc-renamed");
    let second = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(second.code, 0, "{}{}", second.out, second.err);
    assert!(renamed.join(skill).is_file(), "the committed file is still there: {}", second.out);
    assert!(clean(&renamed), "git status is clean: {}", git_in(&renamed, &["status", "--porcelain"]));
}

#[test]
fn a_shallow_clone_keeps_what_the_organization_gives_it() {
    let w = World::new();
    let svc = w.repo("svc");
    let skill = ".claude/skills/rev/SKILL.md";
    put(&svc, skill, "---\nname: rev\ndescription: Review.\n---\nRead the diff.\n");
    git_in(&svc, &["add", "-A"]);
    git_in(&svc, &["commit", "-q", "-m", "the team's skill"]);
    w.init();
    assert_eq!(w.at_harness(&["harness", "import", "../ws", "--yes"]).code, 0);
    let fleet = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    w.fleet(&fleet.replacen("schema = 1\n", "", 1).replace("path = \"../ws/svc\"\n", "path = \"../ws/svc\"\nadopt = \"versioned\"\n"));
    let adopted = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(adopted.code, 0, "{}{}", adopted.out, adopted.err);
    git_in(&svc, &["add", "-A"]);
    git_in(&svc, &["commit", "-q", "-m", "the harness"]);

    // What CI checks out by default: one commit, no root commit, so no identity.
    let ci = w.dir.path().join("ci");
    fs::create_dir_all(&ci).unwrap();
    git_in(&ci, &["clone", "-q", "--depth", "1", &format!("file://{}", svc.display()), "svc"]);
    let clone = ci.join("svc");
    let ran = w.run_in(&clone, &["update", "--dry-run"]);
    assert!(!ran.out.contains("remove"), "nothing the organization gives it is taken away: {}{}", ran.out, ran.err);
    assert!(clone.join(skill).is_file());
}

#[test]
fn a_repository_whose_profile_names_no_organization_is_left_alone_and_never_marked_current() {
    let w = World::new();
    w.repo("a");
    w.install_without_org("a");
    w.init();
    w.fleet("\n[[repo]]\npath = \"../ws/a\"\n");
    let (a, before) = (w.ws().join("a"), tree(&w.ws().join("a")));
    let profile = fs::read_to_string(a.join(".git/forjen/forjen.toml")).unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("left       ../ws/a") && ran.err.contains("org = \"acme\""), "{}{}", ran.out, ran.err);
    assert!(!ran.out.contains("Nothing to do."), "{}", ran.out);
    assert_eq!(fs::read_to_string(a.join(".git/forjen/forjen.toml")).unwrap(), profile, "the profile is not rewritten");
    assert!(before == tree(&a), "nothing was installed into it");
}

#[cfg(unix)]
#[test]
fn a_packs_directory_that_is_a_link_is_not_followed_by_update() {
    let w = World::new();
    w.init();
    let elsewhere = w.dir.path().join("elsewhere");
    fs::rename(w.harness().join("packs"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, w.harness().join("packs")).unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("symbolic link"), "{}", ran.out);
    assert!(!w.home().join("orgs/acme/packs/acme").exists(), "nothing was installed through the link");
}

// --- packs built elsewhere and installed with `pack add` ----------------------------------------------------

impl World {
    /// A pack source of organization `acme` with one skill, in a directory of its own.
    fn built_pack(&self, dir: &str, version: &str, skill: &str) -> PathBuf {
        let root = self.dir.path().join(dir);
        let _ = fs::remove_dir_all(&root);
        put(
            &root,
            "pack.toml",
            &format!(
                "name = \"acme\"\nversion = \"{version}\"\nlicense = \"LicenseRef-Internal\"\nowner = \"acme\"\n\n[skills.billing]\nconsumers = [\"_all\"]\n"
            ),
        );
        put(&root, "skills/billing/SKILL.md", &format!("---\nname: billing\ndescription: Billing rules.\n---\n{skill}\n"));
        root
    }

    fn as_acme(&self, cwd: &Path, args: &[&str]) -> Ran {
        let out = Command::new(env!("CARGO_BIN_EXE_forjen"))
            .current_dir(cwd)
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("FORJEN_ORG", "acme")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    fn add_pack(&self, source: &Path) {
        let ran = self.as_acme(&self.dir.path().join("work"), &["pack", "add", &source.to_string_lossy()]);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    }

    /// A harness root `init` never ran in: `harness.toml` and `fleet.toml`, no `packs/`, no `harness.lock`.
    fn bare_root(&self, repo: &str) {
        fs::create_dir_all(self.harness()).unwrap();
        put(&self.harness(), "harness.toml", "schema = 1\norg = \"acme\"\n");
        self.fleet(&format!("\n[[repo]]\npath = \"../ws/{repo}\"\n"));
    }

    /// A repository using the installed `acme` pack, its files out of version control.
    fn use_acme(&self, name: &str) {
        self.repo(name);
        let ran = self.as_acme(&self.ws().join(name), &["init", "--yes", "--mode", "local", "--pack", "acme"]);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        let profile = self.ws().join(name).join(".git/forjen/forjen.toml");
        let text = fs::read_to_string(&profile).unwrap();
        fs::write(&profile, text.replace("[harness]\n", "[harness]\norg = \"acme\"\n")).unwrap();
    }

    fn installed_skill(&self) -> String {
        fs::read_to_string(self.home().join("orgs/acme/packs/acme/skills/billing/SKILL.md")).unwrap()
    }

    fn installed_version(&self) -> String {
        let text = fs::read_to_string(self.home().join("orgs/acme/packs/acme/pack.toml")).unwrap();
        text.lines().find(|l| l.starts_with("version")).unwrap().to_string()
    }
}

/// A bare root, the pack 1.0.0 installed, one repository using it.
fn built_elsewhere() -> World {
    let w = World::new();
    w.add_pack(&w.built_pack("built", "1.0.0", "Invoice within a day."));
    w.use_acme("web");
    w.bare_root("web");
    w
}

#[test]
fn a_root_init_never_ran_in_is_not_given_a_scaffold_and_its_installed_pack_survives_two_updates() {
    let w = built_elsewhere();
    let repo = w.ws().join("web");
    let kept = (org_state(&w), tree(&repo));
    for run in 0..2 {
        let ran = w.at_harness(&["harness", "update", "--worktrees", "--yes"]);
        assert_eq!(ran.code, 0, "run {run}: {}{}", ran.out, ran.err);
        assert!(!ran.out.contains("pack       install") && !ran.out.contains("template   create"), "run {run}: {}", ran.out);
        assert!(!w.harness().join("packs").exists(), "run {run}: no packs/ was created");
        assert!(!w.harness().join("harness.lock").exists(), "run {run}: init writes the lock, update does not start it");
        assert!(kept == (org_state(&w), tree(&repo)), "run {run}: something changed");
    }
    assert!(w.installed_skill().contains("Invoice within a day."));
    assert_eq!(w.at_harness(&["harness", "plan"]).code, 0);
}

#[test]
fn a_source_older_than_the_installed_pack_is_not_installed_and_is_reported() {
    let w = built_elsewhere();
    put(&w.harness(), "packs/acme/pack.toml", "name = \"acme\"\nversion = \"0.1.0\"\nlicense = \"LicenseRef-Internal\"\nowner = \"acme\"\n");
    let repo = w.ws().join("web");
    let kept = (org_state(&w), tree(&repo));
    // `plan` judges the repositories against what is installed, which stays as it was.
    let plan = w.at_harness(&["harness", "plan"]);
    assert!(plan.code == 0 && !plan.out.contains("install") && !plan.out.contains("remove"), "{}{}", plan.out, plan.err);
    {
        let command = vec!["harness", "update", "--worktrees", "--yes"];
        let ran = w.at_harness(&command);
        let all = format!("{}{}", ran.out, ran.err);
        assert_eq!(ran.code, 1, "{command:?}: {all}");
        assert!(all.contains("is 0.1.0, the installed acme is 1.0.0"), "{all}");
        assert!(all.contains("forjen pack rollback acme"), "{all}");
        assert!(!all.contains("install acme 0.1.0"), "{all}");
        assert!(kept == (org_state(&w), tree(&repo)), "{command:?} changed something");
    }
    assert_eq!(w.installed_version(), "version = \"1.0.0\"");
}

#[test]
fn a_source_with_the_installed_version_and_other_contents_is_not_installed_and_is_reported() {
    let w = built_elsewhere();
    let other = w.built_pack("other", "1.0.0", "Invoice within a week.");
    fs::create_dir_all(w.harness().join("packs")).unwrap();
    fs::rename(&other, w.harness().join("packs/acme")).unwrap();
    let plan = w.at_harness(&["harness", "plan"]);
    assert!(plan.code == 0 && !plan.out.contains("install"), "{}{}", plan.out, plan.err);
    {
        let command = vec!["harness", "update", "--yes"];
        let ran = w.at_harness(&command);
        let all = format!("{}{}", ran.out, ran.err);
        assert_eq!(ran.code, 1, "{command:?}: {all}");
        assert!(all.contains("with other contents") && !all.contains("install acme 1.0.0"), "{all}");
    }
    assert!(w.installed_skill().contains("within a day"), "the installed pack is untouched");
}

#[test]
fn a_higher_version_still_installs_and_reaches_the_repositories() {
    let w = built_elsewhere();
    fs::create_dir_all(w.harness().join("packs")).unwrap();
    fs::rename(w.built_pack("next", "1.1.0", "Invoice within an hour."), w.harness().join("packs/acme")).unwrap();
    let ran = w.at_harness(&["harness", "update", "--worktrees", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("install acme 1.1.0"), "{}", ran.out);
    assert_eq!(w.installed_version(), "version = \"1.1.0\"");
    let files = tree(&w.ws().join("web"));
    assert!(files.values().any(|b| String::from_utf8_lossy(b).contains("within an hour")), "the repository follows");
    assert!(w.at_harness(&["harness", "update", "--yes"]).out.contains("Nothing to do."));
}

#[test]
fn a_pack_a_person_rolled_back_is_not_installed_again_until_a_new_version_comes() {
    let w = built_elsewhere();
    fs::create_dir_all(w.harness().join("packs")).unwrap();
    fs::rename(w.built_pack("next", "1.1.0", "Invoice within an hour."), w.harness().join("packs/acme")).unwrap();
    let up = w.at_harness(&["harness", "update", "--worktrees", "--yes"]);
    assert_eq!(up.code, 0, "{}{}", up.out, up.err);
    assert_eq!(w.installed_version(), "version = \"1.1.0\"");
    // A person goes back on purpose; the source in packs/ still holds 1.1.0.
    let back = w.as_acme(&w.harness(), &["pack", "rollback", "acme"]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    assert_eq!(w.installed_version(), "version = \"1.0.0\"");
    let repo = w.ws().join("web");
    assert_eq!(w.run_env(&repo, &["update", "--yes"], &[("FORJEN_ORG", "acme")]).code, 0);
    let kept = (tree(&w.home().join("orgs/acme/packs")), tree(&repo));
    for command in [&["harness", "plan"][..], &["harness", "update", "--dry-run"][..], &["harness", "update", "--worktrees", "--yes"][..]] {
        let ran = w.at_harness(command);
        let all = format!("{}{}", ran.out, ran.err);
        assert!(!all.contains("install acme 1.1.0"), "{command:?} would undo the rollback: {all}");
        assert!(kept == (tree(&w.home().join("orgs/acme/packs")), tree(&repo)), "{command:?} changed something: {all}");
        if command[1] == "update" {
            assert!(all.contains("rolled back") && all.contains("forjen pack add"), "{command:?} says why and how: {all}");
        }
    }
    assert_eq!(w.installed_version(), "version = \"1.0.0\"");
    // A source older than what is installed is still a person's to decide, rolled back from or not.
    fs::remove_dir_all(w.harness().join("packs/acme")).unwrap();
    fs::rename(w.built_pack("old", "0.9.0", "Invoice within a month."), w.harness().join("packs/acme")).unwrap();
    let older = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(older.code, 1, "{}{}", older.out, older.err);
    assert!(format!("{}{}", older.out, older.err).contains("is 0.9.0, the installed acme is 1.0.0"), "{}", older.out);
    // A new version is a new decision: it installs.
    fs::remove_dir_all(w.harness().join("packs/acme")).unwrap();
    fs::rename(w.built_pack("fixed", "1.1.1", "Invoice within two hours."), w.harness().join("packs/acme")).unwrap();
    let ran = w.at_harness(&["harness", "update", "--worktrees", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(w.installed_version(), "version = \"1.1.1\"");
}

#[test]
fn a_root_made_by_init_keeps_refreshing_its_templates_and_its_pack() {
    let Scene { w, .. } = scene();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(w.harness().join("README.md").is_file(), "the owned template is recreated");
    assert!(w.harness().join("harness.lock").is_file());
    assert!(w.home().join("orgs/acme/packs/acme/pack.toml").is_file(), "its own scaffold pack installs on a machine without it");
}

// --- a pack that resolves empty never takes files away -------------------------------------------------------

const SKILL: &str = ".claude/skills/rev/SKILL.md";

/// The organization's pack, built and kept outside the harness root (as a team that generates it does),
/// installed into the namespace of `acme`; `svc` receives its skill. The harness root has no harness.lock
/// and no `packs/`: FORJEN did not scaffold it.
fn pack_kept_elsewhere() -> (World, PathBuf) {
    let w = World::new();
    let svc = w.repo("svc");
    w.init();
    fs::remove_file(w.harness().join("harness.lock")).unwrap();
    fs::remove_dir_all(w.harness().join("packs")).unwrap();
    let source = w.dir.path().join("work/built-pack");
    put(&source, "pack.toml", "name = \"acme\"\nversion = \"1.0.0\"\ndescription = \"built elsewhere\"\nlicense = \"LicenseRef-Internal\"\n");
    put(&source, "skills/rev/SKILL.md", "---\nname: rev\ndescription: Review a change.\n---\nRead the diff.\n");
    let added = w.at_harness(&["pack", "add", source.to_str().unwrap()]);
    assert_eq!(added.code, 0, "{}{}", added.out, added.err);
    let init = w.run_env(&svc, &["init", "--yes", "--mode", "local", "--pack", "acme"], &[("FORJEN_ORG", "acme")]);
    assert_eq!(init.code, 0, "{}{}", init.out, init.err);
    let profile = svc.join(".git/forjen/forjen.toml");
    let text = fs::read_to_string(&profile).unwrap();
    if !text.contains("org = ") {
        fs::write(&profile, text.replace("[harness]\n", "[harness]\norg = \"acme\"\n")).unwrap();
    }
    w.fleet("\n[[repo]]\npath = \"../ws/svc\"\n");
    assert!(svc.join(SKILL).is_file(), "the skill of the pack was installed: {}", init.out);
    (w, svc)
}

fn installed_skill(w: &World) -> PathBuf {
    w.home().join("orgs/acme/packs/acme/skills/rev/SKILL.md")
}

#[test]
fn update_never_creates_an_empty_pack_source_over_a_pack_kept_elsewhere() {
    // The defect of 0.5.0: the first run wrote packs/acme/pack.toml from the template (empty, 0.1.0), the
    // second installed it over the built pack and removed its files from every repository.
    let (w, svc) = pack_kept_elsewhere();
    for run in 1..=2 {
        let ran = w.at_harness(&["harness", "update", "--yes"]);
        assert_eq!(ran.code, 0, "run {run}: {}{}", ran.out, ran.err);
        assert!(!w.harness().join("packs/acme/pack.toml").exists(), "run {run} wrote a pack source: {}", ran.out);
        assert!(installed_skill(&w).is_file(), "run {run} replaced the installed pack: {}", ran.out);
        assert!(svc.join(SKILL).is_file(), "run {run} removed a managed file: {}", ran.out);
    }
}

#[test]
fn an_empty_pack_source_is_refused_over_an_installed_pack_that_holds_items() {
    let (w, svc) = pack_kept_elsewhere();
    // An emptied source with a newer version (an older one, as 0.5.0's first run left, is kept apart already).
    put(
        &w.harness(),
        "packs/acme/pack.toml",
        "name = \"acme\"\nversion = \"2.0.0\"\ndescription = \"template\"\nlicense = \"LicenseRef-Internal\"\n",
    );
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("holds no skill, rule or command") || ran.err.contains("holds no skill, rule or command"), "{}{}", ran.out, ran.err);
    assert!(installed_skill(&w).is_file(), "the installed pack was replaced: {}", ran.out);
    assert!(svc.join(SKILL).is_file(), "a managed file was removed: {}", ran.out);
}

#[test]
fn a_repository_update_refuses_to_remove_what_a_pack_that_resolved_empty_gave() {
    let (w, svc) = pack_kept_elsewhere();
    let empty = w.dir.path().join("work/empty-pack");
    put(&empty, "pack.toml", "name = \"acme\"\nversion = \"2.0.0\"\ndescription = \"emptied\"\nlicense = \"LicenseRef-Internal\"\n");
    let added = w.at_harness(&["pack", "add", empty.to_str().unwrap()]);
    assert_eq!(added.code, 0, "{}{}", added.out, added.err);
    for args in [&["update", "--yes"][..], &["update", "--dry-run"][..]] {
        let ran = w.run_in(&svc, args);
        assert_ne!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
        assert!(ran.err.contains("pack acme") && ran.err.contains("no skill, rule or command"), "{args:?}: {}", ran.err);
        assert!(svc.join(SKILL).is_file(), "{args:?} removed a managed file: {}", ran.out);
    }
    let fleet = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(fleet.code, 1, "{}{}", fleet.out, fleet.err);
    assert!(svc.join(SKILL).is_file(), "harness update removed a managed file: {}", fleet.out);
}

/// The recorded inventories of organization `acme`, by repository directory: each one's history lines.
fn inventories(w: &World) -> BTreeMap<String, Vec<String>> {
    let base = w.home().join("orgs/acme/inventory");
    fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| {
            let lines = fs::read_to_string(e.path().join("history.jsonl")).unwrap_or_default();
            (e.file_name().to_string_lossy().into_owned(), lines.lines().map(str::to_string).collect())
        })
        .collect()
}

#[test]
fn update_records_each_inventory_once_and_again_only_when_it_changed() {
    let Scene { w, .. } = scene();
    let b = w.ws().join("b");
    put(&b, "package.json", "{\"scripts\": {\"test\": \"vitest run\", \"test:e2e\": \"cypress run\"}}\n");
    let ws = w.ws().to_string_lossy().into_owned();
    let before = w.at_harness(&["harness", "inventory", &ws, "--json"]);
    assert_eq!(before.code, 0, "{}{}", before.out, before.err);
    let report: serde_json::Value = serde_json::from_str(&before.out).unwrap();
    let b_now = report["repos"].as_array().unwrap().iter().find(|r| r["path"] == "b").unwrap();
    let e2e = b_now["inventory"]["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "test:e2e").unwrap();
    assert_eq!((&e2e["state"], &e2e["unknown"]), (&serde_json::json!("unknown"), &serde_json::json!(["cypress"])), "{e2e}");
    assert!(!w.home().join("orgs/acme/inventory").exists(), "inventory reads only");

    // The organization's pack declares the tool: once installed, the suite is resolved.
    put(
        &w.harness(),
        "packs/acme/stacks/e2e.toml",
        "name = \"e2e\"\nmarkers = [\"cypress.config.ts\"]\n\n[[command]]\nid = \"e2e\"\nkind = \"test\"\nrun = \"{exec}cypress run\"\n\n[[tool]]\nname = \"cypress\"\nmatch = '\\bcypress\\s+run\\b'\n",
    );
    let dry = w.at_harness(&["harness", "update", "--dry-run"]);
    assert!(dry.out.contains("inventory  record     ../ws/b (new)"), "{}", dry.out);
    assert!(!w.home().join("orgs/acme/inventory").exists(), "a dry run records nothing");
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("inventory  recorded   ../ws/b"), "{}", ran.out);
    let recorded = inventories(&w);
    assert_eq!(recorded.len(), 3, "a, b and the moved c: {recorded:?}");
    assert!(recorded.values().all(|lines| lines.len() == 1), "{recorded:?}");
    let b_dir = w.home().join("orgs/acme/inventory").join(id_of(&b).replace(':', "-"));
    let latest = fs::read_dir(&b_dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "json")).unwrap();
    let bytes = fs::read(&latest).unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let suites: Vec<&str> = doc["suites"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(suites, ["npm:test", "npm:test:e2e"], "{doc}");

    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert!(again.out.contains("Nothing to do.") && !again.out.contains("inventory"), "{}", again.out);
    let shown = w.at_harness(&["harness", "inventory", &ws]);
    let heads: Vec<&str> = shown.out.lines().filter(|l| l.starts_with(['a', 'b', 'c'])).collect();
    assert!(heads.len() == 3 && heads.iter().all(|l| l.ends_with("  unchanged")), "{}", shown.out);

    put(&b, "docker-compose.yml", "services:\n  db:\n    image: postgres:16\n");
    put(&b, "package.json", "{\"scripts\": {\"test\": \"vitest run --coverage\"}}\n");
    assert!(w.at_harness(&["harness", "inventory", &ws]).out.contains("changed"));
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let b_lines = inventories(&w).remove(&id_of(&b).replace(':', "-")).unwrap();
    assert_eq!(b_lines.len(), 2, "a changed file is a new version: {b_lines:?}");
    let history = w.at_harness(&["harness", "inventory", "--history", "../ws/b"]);
    assert_eq!((history.code, history.out.lines().count()), (0, 2), "{}{}", history.out, history.err);

    // Derived and rebuildable: gone, then written again from the files, byte for byte.
    put(&b, "package.json", "{\"scripts\": {\"test\": \"vitest run\", \"test:e2e\": \"cypress run\"}}\n");
    fs::remove_file(b.join("docker-compose.yml")).unwrap();
    fs::remove_dir_all(w.home().join("orgs/acme/inventory")).unwrap();
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    assert_eq!(fs::read(&latest).unwrap(), bytes);
}

/// A harness root whose fleet adopts `a` locally with `packs` and `tags`, and gives every repository the rule `commits`.
fn adopting(packs: &str, tags: &str) -> World {
    let w = World::new();
    w.repo("a");
    w.init();
    put(&w.harness(), "packs/acme/rules/commits.md", "# Commits\n\nWrite commit messages in English.\n");
    let manifest = fs::read_to_string(w.harness().join("packs/acme/pack.toml")).unwrap();
    put(&w.harness(), "packs/acme/pack.toml", &format!("{manifest}\n[rules.commits]\nstatus = \"active\"\nconsumers = [\"_all\"]\n"));
    let id = id_of(&w.ws().join("a"));
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/a\"\nid = \"{id}\"\npacks = {packs}\ntags = {tags}\nadopt = \"local\"\n"));
    w
}

#[test]
fn an_adopted_repository_agrees_with_a_fleet_entry_that_does_not_name_core() {
    // `init` gives every profile FORJEN's own pack `core`: the fleet need not name it.
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(w.ws().join("a/.claude/rules/commits.md").is_file(), "{}", ran.out);
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(again.code, 0, "the repository it just adopted is not left to a person: {}{}", again.out, again.err);
    assert!(again.out.contains("Nothing to do."), "{}", again.out);
}

#[test]
fn a_local_profile_follows_its_fleet_entry_and_a_dry_run_only_says_so() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let a = w.ws().join("a");
    let profile = a.join(".git/forjen/forjen.toml");
    let was = fs::read_to_string(&profile).unwrap();
    let fleet = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    w.fleet(fleet.trim_start_matches("schema = 1\n").replace("tags = [\"backend\"]", "tags = [\"backend\", \"python\"]").as_str());

    let before = everything(&w);
    let dry = w.at_harness(&["harness", "update", "--dry-run"]);
    assert_eq!(dry.code, 0, "{}{}", dry.out, dry.err);
    assert!(dry.out.contains("profile    ../ws/a: tags [\"backend\"] -> [\"backend\", \"python\"]"), "{}", dry.out);
    assert!(before == everything(&w), "a dry run changed something");

    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let now = fs::read_to_string(&profile).unwrap();
    assert_eq!(now, was.replace("tags = [\"backend\"]", "tags = [\"backend\", \"python\"]"), "only the tags line changed");
    assert!(clean(&a));
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert!(again.out.contains("Nothing to do."), "{}{}", again.out, again.err);

    // A new working tree takes the organization's files from `forjen update`, with nothing else to run.
    let tree_dir = w.dir.path().join("work/a-tree");
    git_in(&a, &["worktree", "add", "-q", "-b", "side", tree_dir.to_str().unwrap()]);
    let hydrated = w.run_in(&tree_dir, &["update", "--yes"]);
    assert_eq!(hydrated.code, 0, "{}{}", hydrated.out, hydrated.err);
    assert!(tree_dir.join(".claude/rules/commits.md").is_file(), "{}", hydrated.out);
    assert!(clean(&tree_dir));
    assert!(w.run_in(&tree_dir, &["update", "--yes"]).out.contains("Nothing to change."));
}

#[test]
fn a_profile_the_repository_holds_is_left_to_a_person_even_when_the_fleet_adopts_it_locally() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    let a = w.ws().join("a");
    let ran = w.run_in(&a, &["init", "--yes", "--mode", "versioned"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let text = fs::read_to_string(a.join("forjen.toml")).unwrap();
    fs::write(a.join("forjen.toml"), text.replace("[harness]\n", "[harness]\norg = \"acme\"\ntags = [\"web\"]\n")).unwrap();
    let before = fs::read(a.join("forjen.toml")).unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("left       ../ws/a: the fleet gives it the tags"), "{}", ran.out);
    assert_eq!(fs::read(a.join("forjen.toml")).unwrap(), before, "the person's profile is not rewritten");
}

/// Gives the fleet entry of `a` other tags or packs, the rest of fleet.toml as it was.
fn refleet(w: &World, from: &str, to: &str) {
    let fleet = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    assert!(fleet.contains(from), "{fleet}");
    fs::write(w.harness().join("fleet.toml"), fleet.replace(from, to)).unwrap();
}

#[test]
fn a_pack_the_machine_does_not_hold_is_said_by_the_plan_and_the_profile_is_not_touched() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let profile = w.ws().join("a/.git/forjen/forjen.toml");
    let was = fs::read(&profile).unwrap();
    refleet(&w, "packs = [\"acme\"]", "packs = [\"acme\", \"acme-ghost\"]");
    let dry = w.at_harness(&["harness", "update", "--dry-run"]);
    assert_eq!(dry.code, 1, "the plan says the run would not succeed: {}{}", dry.out, dry.err);
    assert!(dry.out.contains("left       ../ws/a: the fleet gives it packs this machine cannot use"), "{}", dry.out);
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert_eq!(fs::read(&profile).unwrap(), was, "the profile is as it was");
    assert_eq!(w.run_in(&w.ws().join("a"), &["update", "--yes"]).code, 0, "and the repository still works");
}

#[test]
fn a_local_profile_a_person_edited_is_left_to_them() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let profile = w.ws().join("a/.git/forjen/forjen.toml");
    let mine = fs::read_to_string(&profile).unwrap().replace("tags = [\"backend\"]", "tags = [\"backend\", \"mine\"] # mine");
    fs::write(&profile, &mine).unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("not the one FORJEN last wrote"), "{}", ran.out);
    assert_eq!(fs::read_to_string(&profile).unwrap(), mine, "a person's edit wins");
}

#[test]
fn a_local_profile_written_elsewhere_is_claimed_once_when_it_agrees_then_kept_in_step() {
    // A repository an adopter enrolled with its own tooling before: its local profile agrees with the fleet,
    // and FORJEN has no record of writing it.
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    w.install("a");
    let profile = w.ws().join("a/.git/forjen/forjen.toml");
    let text = fs::read_to_string(&profile).unwrap();
    fs::write(
        &profile,
        text.replace("[harness]\n", "[harness]\ntags = [\"backend\"]\n").replace("packs = [\"core\"]", "packs = [\"core\", \"acme\"]"),
    )
    .unwrap();
    let dry = w.at_harness(&["harness", "update", "--dry-run"]);
    assert!(dry.out.contains("profile    ../ws/a: recorded as the one"), "{}{}", dry.out, dry.err);
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let before = everything(&w);
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert!(again.out.contains("Nothing to do."), "claimed once: {}{}", again.out, again.err);
    assert!(before == everything(&w));
    refleet(&w, "tags = [\"backend\"]", "tags = [\"web\"]");
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(fs::read_to_string(&profile).unwrap().contains("tags = [\"web\"]"));
}

#[test]
fn a_missing_pack_is_said_by_the_plan_even_while_another_pack_is_being_installed() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let manifest = fs::read_to_string(w.harness().join("packs/acme/pack.toml")).unwrap();
    put(&w.harness(), "packs/acme/pack.toml", &manifest.replace("version = \"0.1.0\"", "version = \"0.2.0\""));
    refleet(&w, "packs = [\"acme\"]", "packs = [\"acme\", \"acme-ghost\"]");
    let dry = w.at_harness(&["harness", "update", "--dry-run"]);
    assert_eq!(dry.code, 1, "{}{}", dry.out, dry.err);
    assert!(dry.out.contains("left       ../ws/a: the fleet gives it packs this machine cannot use"), "{}", dry.out);
}

#[test]
fn a_working_tree_that_cannot_be_updated_puts_the_profile_and_the_other_trees_back() {
    use std::os::unix::fs::PermissionsExt;
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let a = w.ws().join("a");
    let side = w.dir.path().join("work/a-side");
    git_in(&a, &["worktree", "add", "-q", "-b", "side", side.to_str().unwrap()]);
    assert_eq!(w.run_in(&side, &["update", "--yes"]).code, 0);
    put(
        &w.harness(),
        "packs/acme-extra/pack.toml",
        "name = \"acme-extra\"\nversion = \"0.1.0\"\ndescription = \"More.\"\nlicense = \"LicenseRef-Internal\"\nowner = \"acme\"\n\n[rules.extra]\nstatus = \"active\"\nconsumers = [\"_all\"]\n",
    );
    put(&w.harness(), "packs/acme-extra/rules/extra.md", "# Extra\n\nOne more rule.\n");
    refleet(&w, "packs = [\"acme\"]", "packs = [\"acme\", \"acme-extra\"]");
    let profile = a.join(".git/forjen/forjen.toml");
    let was = fs::read(&profile).unwrap();
    let rules = side.join(".claude/rules");
    fs::set_permissions(&rules, fs::Permissions::from_mode(0o555)).unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes", "--worktrees"]);
    fs::set_permissions(&rules, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("put back"), "{}", ran.out);
    assert_eq!(fs::read(&profile).unwrap(), was, "the profile is as it was");
    assert!(!a.join(".claude/rules/extra.md").exists(), "the main tree is back in step with it: {}", ran.out);
    let again = w.at_harness(&["harness", "update", "--yes", "--worktrees"]);
    assert_eq!(again.code, 0, "once the cause is gone a rerun converges: {}{}", again.out, again.err);
    assert!(a.join(".claude/rules/extra.md").is_file() && side.join(".claude/rules/extra.md").is_file());
}

// --- hardening: old checkouts, concurrent runs, ownership, selectors ----------------------------------------

/// Commits everything in the harness root, making it a repository first if it is not one.
fn commit_harness(w: &World, message: &str) -> String {
    if !w.harness().join(".git").exists() {
        git_in(&w.harness(), &["init", "-q"]);
    }
    git_in(&w.harness(), &["add", "-A"]);
    git_in(&w.harness(), &["commit", "-q", "--allow-empty", "-m", message]);
    head(&w.harness())
}

#[test]
fn an_older_checkout_of_the_harness_does_not_take_a_profile_back() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    let old = commit_harness(&w, "backend");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    refleet(&w, "tags = [\"backend\"]", "tags = [\"web\"]");
    commit_harness(&w, "web");
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let profile = w.ws().join("a/.git/forjen/forjen.toml");
    let newer = fs::read(&profile).unwrap();
    assert!(String::from_utf8_lossy(&newer).contains("tags = [\"web\"]"));

    // An older checkout of the harness, as a stale working tree of it would be.
    let stale = w.dir.path().join("work/harness-old");
    git_in(&w.harness(), &["worktree", "add", "-q", "--detach", stale.to_str().unwrap(), &old]);
    let dry = w.run_in(&stale, &["harness", "update", "--dry-run"]);
    assert_eq!(dry.code, 1, "{}{}", dry.out, dry.err);
    assert!(dry.out.contains("does not contain"), "the plan says why: {}", dry.out);
    let ran = w.run_in(&stale, &["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert_eq!(fs::read(&profile).unwrap(), newer, "the older fleet did not take the profile back");
    // The checkout that set it, and any that contains it, still keeps it in step.
    assert!(w.at_harness(&["harness", "update", "--yes"]).out.contains("Nothing to do."));
}

#[test]
fn a_reverted_fleet_entry_takes_the_profile_back_from_a_newer_commit() {
    // The approved rollback: revert the entry (a new commit) and rerun.
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    commit_harness(&w, "backend");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let profile = w.ws().join("a/.git/forjen/forjen.toml");
    let first = fs::read(&profile).unwrap();
    refleet(&w, "tags = [\"backend\"]", "tags = [\"web\"]");
    commit_harness(&w, "web");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    git_in(&w.harness(), &["revert", "--no-edit", "HEAD"]);
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(fs::read(&profile).unwrap(), first);
}

#[test]
fn a_restate_cut_short_is_still_the_profile_forjen_wrote() {
    // A run stopped between writing the profile and finishing: whichever of the two texts is on disk, the
    // fleet still owns it, and the next run converges either way.
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let state = w.ws().join("a/.git/forjen");
    let profile = state.join("forjen.toml");
    let was = fs::read_to_string(&profile).unwrap();
    let recorded = fs::read_to_string(state.join("profile.sha256")).unwrap();
    refleet(&w, "tags = [\"backend\"]", "tags = [\"web\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let now = fs::read_to_string(&profile).unwrap();
    // The state a stop right after the profile was written leaves: the new text, the old record and the new one.
    let both = fs::read_to_string(state.join("profile.sha256")).unwrap();
    let mid = format!("{}{}", recorded.lines().next().unwrap(), "\n") + &both;
    fs::write(state.join("profile.sha256"), &mid).unwrap();
    refleet(&w, "tags = [\"web\"]", "tags = [\"backend\"]");
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(fs::read_to_string(&profile).unwrap(), was);
    assert_ne!(now, was);
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert!(again.out.contains("Nothing to do."), "{}{}", again.out, again.err);
}

/// Runs `harness update --yes` while the test holds the lock at `lock`; `meanwhile` runs once the update
/// printed `when`, the lock still held, then the lock is let go and the update finishes.
fn while_held(w: &World, lock: &Path, when: &str, meanwhile: impl FnOnce()) -> Ran {
    while_held_in(w, &w.harness(), lock, when, meanwhile)
}

fn while_held_in(w: &World, cwd: &Path, lock: &Path, when: &str, meanwhile: impl FnOnce()) -> Ran {
    use std::io::{BufRead, Read};
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock).unwrap();
    held.lock().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_forjen"))
        .current_dir(cwd)
        .args(["harness", "update", "--yes"])
        .env_remove("FORJEN_ORG")
        .env("FORJEN_HOME", w.home())
        .env("FORJEN_ISOLATED_ENGINE", w.home())
        .env("FORJEN_CACHE_DIR", w.home().join("cache"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        if out.read_line(&mut line).unwrap() == 0 {
            break;
        }
        seen.push_str(&line);
        if line.contains(when) {
            break;
        }
    }
    meanwhile();
    held.unlock().unwrap();
    out.read_to_string(&mut seen).unwrap();
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    let code = child.wait().unwrap().code().unwrap_or(-1);
    Ran { code, out: seen, err }
}

#[test]
fn a_pack_installed_while_the_update_waited_is_judged_again_before_anything_is_written() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let source = w.harness().join("packs/acme/pack.toml");
    let manifest = fs::read_to_string(&source).unwrap();
    fs::write(&source, manifest.replace("version = \"0.1.0\"", "version = \"0.2.0\"")).unwrap();
    put(&w.harness(), "packs/acme/rules/commits.md", "# Commits\n\nWrite commit messages in English, 0.2.0.\n");
    let installed = w.home().join("orgs/acme/packs/acme");
    let ran = while_held(&w, &w.home().join("orgs/acme/packs/.lock"), "install acme 0.2.0", || {
        // Another run, from a newer checkout, installs 0.3.0 first.
        let text = fs::read_to_string(installed.join("pack.toml")).unwrap();
        fs::write(installed.join("pack.toml"), text.replace("version = \"0.1.0\"", "version = \"0.3.0\"")).unwrap();
        fs::write(installed.join("rules/commits.md"), "# Commits\n\nWrite commit messages in English, 0.3.0.\n").unwrap();
    });
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(fs::read_to_string(installed.join("pack.toml")).unwrap().contains("version = \"0.3.0\""), "{}", ran.out);
    assert!(fs::read_to_string(installed.join("rules/commits.md")).unwrap().contains("0.3.0"), "{}", ran.out);
    assert!(ran.out.contains("the installed acme is 0.3.0"), "{}{}", ran.out, ran.err);
}

#[test]
fn a_pack_source_changed_after_the_plan_installs_what_was_planned_or_nothing() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    let source = w.harness().join("packs/acme/pack.toml");
    let manifest = fs::read_to_string(&source).unwrap();
    fs::write(&source, manifest.replace("version = \"0.1.0\"", "version = \"0.2.0\"")).unwrap();
    put(&w.harness(), "packs/acme/rules/commits.md", "# Commits\n\nPlanned.\n");
    let ran = while_held(&w, &w.home().join("orgs/acme/packs/.lock"), "install acme 0.2.0", || {
        put(&w.harness(), "packs/acme/rules/commits.md", "# Commits\n\nSwapped after the plan.\n");
    });
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let installed = fs::read_to_string(w.home().join("orgs/acme/packs/acme/rules/commits.md")).unwrap();
    assert!(installed.contains("Planned."), "what was judged is what is installed: {installed}");
}

#[test]
fn a_profile_edited_while_the_update_waited_is_not_recorded_as_forjens() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    w.install("a");
    let state = w.ws().join("a/.git/forjen");
    let profile = state.join("forjen.toml");
    let text = fs::read_to_string(&profile).unwrap();
    fs::write(
        &profile,
        text.replace("[harness]\n", "[harness]\ntags = [\"backend\"]\n").replace("packs = [\"core\"]", "packs = [\"core\", \"acme\"]"),
    )
    .unwrap();
    // Packs first, so that the run's only write left is the claim.
    assert_eq!(w.as_acme(&w.harness(), &["pack", "add", "packs/acme"]).code, 0);
    let mine = fs::read_to_string(&profile).unwrap().replace("tags = [\"backend\"]", "tags = [\"backend\"] # mine, edited meanwhile");
    let ran = while_held(&w, &state.join("harness.lock"), "== ../ws/a", || fs::write(&profile, &mine).unwrap());
    assert_eq!(fs::read_to_string(&profile).unwrap(), mine, "{}{}", ran.out, ran.err);
    let recorded = fs::read_to_string(state.join("profile.sha256")).unwrap_or_default();
    let sha = forjen_sha(&mine);
    assert!(!recorded.contains(&sha), "the person's text is not recorded as FORJEN's: {}{}", ran.out, ran.err);
}

fn forjen_sha(text: &str) -> String {
    let out = Command::new("shasum").args(["-a", "256"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().and_then(|mut c| {
        use std::io::Write;
        c.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        c.wait_with_output()
    });
    String::from_utf8_lossy(&out.unwrap().stdout).split_whitespace().next().unwrap_or_default().to_string()
}

#[test]
fn a_selector_that_is_a_pattern_is_refused_and_names_all() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    let source = w.harness().join("packs/acme/pack.toml");
    let manifest = fs::read_to_string(&source).unwrap();
    fs::write(&source, manifest.replace("consumers = [\"_all\"]", "consumers = [\"*\"]")).unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("`_all`") && ran.out.contains("\"*\""), "{}{}", ran.out, ran.err);
    assert!(!w.home().join("orgs/acme/packs/acme").exists());
}

/// `a` adopted from commit `backend` of a git harness root, then restated from a later commit `web`: the
/// world, the two commits and the profile's path.
fn restated_from_a_later_commit() -> (World, String, String, PathBuf) {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    let old = commit_harness(&w, "backend");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    refleet(&w, "tags = [\"backend\"]", "tags = [\"web\"]");
    let new = commit_harness(&w, "web");
    assert_eq!(w.at_harness(&["harness", "update", "--yes"]).code, 0);
    (w, old, new, PathBuf::from("a/.git/forjen"))
}

#[test]
fn a_copy_of_an_older_harness_that_is_not_a_checkout_changes_nothing_and_keeps_the_record() {
    let (w, old, new, state) = restated_from_a_later_commit();
    let state = w.ws().join(state);
    let (profile, record) = (fs::read(state.join("forjen.toml")).unwrap(), fs::read_to_string(state.join("profile.sha256")).unwrap());
    assert!(record.contains(&format!("fleet {new}")), "{record}");
    // The older fleet, exported without its history, beside the real root.
    let copy = w.dir.path().join("work/harness-export");
    fs::create_dir_all(&copy).unwrap();
    let tar = Command::new("git").current_dir(w.harness()).args(["archive", &old]).output().unwrap().stdout;
    let mut untar = Command::new("tar").current_dir(&copy).args(["-x"]).stdin(Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(untar.stdin.as_mut().unwrap(), &tar).unwrap();
    drop(untar.stdin.take());
    assert!(untar.wait().unwrap().success());
    let ran = w.run_in(&copy, &["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("not a git checkout"), "{}", ran.out);
    assert_eq!(fs::read(state.join("forjen.toml")).unwrap(), profile);
    assert_eq!(fs::read_to_string(state.join("profile.sha256")).unwrap(), record, "the record keeps its commit");
}

#[test]
fn a_harness_checkout_that_moves_during_the_run_does_not_apply_what_the_plan_refused() {
    let (w, old, _new, state) = restated_from_a_later_commit();
    let state = w.ws().join(state);
    let profile = fs::read(state.join("forjen.toml")).unwrap();
    git_in(&w.harness(), &["checkout", "-q", "--detach", &old]);
    // Something to write, so that the run goes past its plan and waits for the packs' turn.
    let source = w.harness().join("packs/acme/pack.toml");
    let manifest = fs::read_to_string(&source).unwrap();
    fs::write(&source, manifest.replace("version = \"0.1.0\"", "version = \"0.2.0\"")).unwrap();
    let harness = w.harness();
    let ran = while_held(&w, &w.home().join("orgs/acme/packs/.lock"), "install acme 0.2.0", || {
        git_in(&harness, &["checkout", "-q", "--detach", "main"]);
    });
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert_eq!(fs::read(state.join("forjen.toml")).unwrap(), profile, "{}", ran.out);
}

#[test]
fn a_claim_from_an_older_checkout_never_takes_the_recorded_commit_back() {
    let w = adopting("[\"acme\"]", "[\"backend\"]");
    let old = commit_harness(&w, "backend");
    let new = commit_harness(&w, "later");
    w.install("a");
    let state = w.ws().join("a/.git/forjen");
    let profile = state.join("forjen.toml");
    let text = fs::read_to_string(&profile).unwrap();
    let agreeing = text.replace("[harness]\n", "[harness]\ntags = [\"backend\"]\n").replace("packs = [\"core\"]", "packs = [\"core\", \"acme\"]");
    fs::write(&profile, &agreeing).unwrap();
    assert_eq!(w.as_acme(&w.harness(), &["pack", "add", "packs/acme"]).code, 0);
    let stale = w.dir.path().join("work/harness-old");
    git_in(&w.harness(), &["worktree", "add", "-q", "--detach", stale.to_str().unwrap(), &old]);
    // While the older checkout waits for the repository's turn, a run from the newer one claims the profile.
    let newer = format!("{}\nfleet {new}\n", forjen_sha(&agreeing));
    let ran = while_held_in(&w, &stale, &state.join("harness.lock"), "== ../ws/a", || fs::write(state.join("profile.sha256"), &newer).unwrap());
    assert_eq!(fs::read_to_string(state.join("profile.sha256")).unwrap(), newer, "{}{}", ran.out, ran.err);
}

#[test]
fn a_rerun_with_nothing_to_do_never_asks_git_where_the_harness_is() {
    use std::os::unix::fs::PermissionsExt;
    let (w, _old, _new, _state) = restated_from_a_later_commit();
    let shims = w.dir.path().join("shims");
    fs::create_dir_all(&shims).unwrap();
    let log = w.dir.path().join("git.log");
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v git"]).output().unwrap().stdout).unwrap();
    put(&shims, "git", &format!("#!/bin/sh\necho \"$PWD $*\" >> {}\nexec {} \"$@\"\n", log.display(), real.trim()));
    fs::set_permissions(shims.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", shims.display(), std::env::var("PATH").unwrap_or_default());
    let ran = w.run_env(&w.harness(), &["harness", "update", "--yes"], &[("PATH", &path)]);
    assert!(ran.out.contains("Nothing to do."), "{}{}", ran.out, ran.err);
    let calls = fs::read_to_string(&log).unwrap_or_default();
    let harness = w.harness().canonicalize().unwrap();
    let at_harness = format!("-C {} ", harness.display());
    assert!(calls.lines().any(|l| l.contains("-C ")), "the shim saw git: {calls}");
    let asked: Vec<&str> = calls.lines().filter(|l| l.contains(&at_harness) && l.contains("HEAD")).collect();
    assert!(asked.is_empty(), "{asked:?}");
}

/// The harness.toml `harness init` wrote, with `[policy]` saying `text`.
fn with_policy(w: &World, text: &str) {
    let path = w.harness().join("harness.toml");
    let manifest = fs::read_to_string(&path).unwrap();
    assert!(!manifest.contains("[policy]"), "{manifest}");
    fs::write(&path, format!("{manifest}\n[policy]\n{text}\n")).unwrap();
}

#[test]
fn a_policy_without_hooks_adopts_without_them_and_validate_names_a_profile_that_has_them() {
    let w = World::new();
    let a = w.repo("a");
    w.repo("b");
    w.install("b");
    w.init();
    with_policy(&w, "hooks = false");
    w.fleet("\n[[repo]]\npath = \"../ws/a\"\nadopt = \"local\"\n\n[[repo]]\npath = \"../ws/b\"\n");
    let dry = w.at_harness(&["harness", "update", "--dry-run"]);
    assert!(dry.out.contains("hooks = false"), "the plan says it: {}", dry.out);
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert!(ran.out.contains("../ws/a"), "{}{}", ran.out, ran.err);

    let profile = fs::read_to_string(a.join(".git/forjen/forjen.toml")).unwrap();
    assert!(profile.contains("hooks = false"), "{profile}");
    for hooks in [".claude/settings.json", ".claude/settings.local.json", ".codex/hooks.json"] {
        let text = fs::read_to_string(a.join(hooks)).unwrap_or_default();
        assert!(!text.contains("forjen"), "no FORJEN hook in {hooks}: {text}");
    }
    assert!(tree(&a).keys().any(|p| p.starts_with(".claude/skills/")), "the rest of the adoption is there");

    // b was installed with hooks: its profile contradicts the policy, which validate names and leaves to a person.
    let validate = w.at_harness(&["harness", "validate"]);
    assert_eq!(validate.code, 1, "{}{}", validate.out, validate.err);
    assert!(validate.out.contains("policy:../ws/b:hooks"), "{}", validate.out);
    assert!(!validate.out.contains("policy:../ws/a:") && !validate.out.contains(" ../ws/a\n"), "the adopted one agrees: {}", validate.out);
}

#[test]
fn a_repository_this_machine_does_not_have_is_said_and_fails_nothing() {
    let w = World::new();
    let a = w.repo("a");
    w.install("a");
    let gone = w.repo("gone");
    let gone_id = id_of(&gone);
    fs::remove_dir_all(&gone).unwrap();
    w.init();
    w.fleet(&format!(
        "\n[[repo]]\npath = \"../ws/a\"\nadopt = \"local\"\n\n[[repo]]\npath = \"../ws/gone\"\nid = \"{gone_id}\"\nadopt = \"local\"\n\n[[repo]]\npath = \"../ws/never\"\n"
    ));
    for args in [&["harness", "plan"][..], &["harness", "status"], &["harness", "validate"], &["harness", "update", "--yes"]] {
        let ran = w.at_harness(args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
        assert!(ran.out.contains("../ws/gone") && ran.out.contains("not on this machine"), "{args:?} says it: {}", ran.out);
    }
    assert!(w.at_harness(&["harness", "status"]).out.contains("2 not on this machine"));
    assert!(!w.ws().join("gone").exists() && !w.ws().join("never").exists(), "nothing is created for them");
    assert!(clean(&a));
    let fleet = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    assert!(fleet.contains("path = \"../ws/gone\""), "its path is not rewritten: {fleet}");

    // What fleet.toml says of it is still judged: a pack outside the organization's namespace fails validate.
    let fleet_text = fs::read_to_string(w.harness().join("fleet.toml")).unwrap();
    fs::write(w.harness().join("fleet.toml"), fleet_text.replace("path = \"../ws/never\"\n", "path = \"../ws/never\"\npacks = [\"globex\"]\n"))
        .unwrap();
    let foreign = w.at_harness(&["harness", "validate"]);
    assert_eq!(foreign.code, 1, "{}{}", foreign.out, foreign.err);
    assert!(foreign.out.contains("outside the namespace"), "{}", foreign.out);
    fs::write(w.harness().join("fleet.toml"), &fleet_text).unwrap();

    // A path that cannot be read is not a repository this machine lacks.
    let locked = w.dir.path().join("work/locked");
    fs::create_dir_all(locked.join("x")).unwrap();
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    fs::write(w.harness().join("fleet.toml"), format!("{fleet_text}\n[[repo]]\npath = \"../locked/x\"\nid = \"{gone_id}\"\n")).unwrap();
    let unreadable = w.at_harness(&["harness", "plan"]);
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_ne!(unreadable.code, 0, "{}{}", unreadable.out, unreadable.err);
    assert!(!unreadable.out.contains("../locked/x: not on this machine") && !unreadable.out.contains("absent ../locked/x"), "{}", unreadable.out);
    fs::write(w.harness().join("fleet.toml"), &fleet_text).unwrap();

    // A directory that is there but is not the repository the fleet names still fails.
    let other = w.repo("other");
    fs::rename(&other, w.ws().join("gone")).unwrap();
    assert_ne!(id_of(&w.ws().join("gone")), gone_id);
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(!ran.out.contains("../ws/gone: nothing at"), "{}", ran.out);
}
