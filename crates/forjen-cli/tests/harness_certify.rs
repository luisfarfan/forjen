//! Certification of the organizational harness: each scenario runs end to end on a synthetic organization
//! made in a temporary directory, through the binary. Nothing here names a real company, path or content.

mod support;

use std::fs;
use std::path::Path;
use std::process::Command;

use support::{World, clean, context_of, git_in, head, id_of, put, skill_of, text, tree};

const REVIEW: &str = "---\nname: review\ndescription: Review a diff.\n---\nRead the diff first.\n";
const SHIP: &str = "---\ndescription: Ship it.\n---\nRun the checks.\n";
const STYLE: &str = "Keep functions short.\n";
const TOKEN: &str = concat!("sk_", "live_", "0123456789abcdefghijklmnop");

/// The four stacks of a multi-stack company, as the files that name them (TypeScript is the `node` technology).
const STACKS: [(&str, &str, &str); 4] = [
    ("rust", "Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\n"),
    ("python", "pyproject.toml", "[project]\nname = \"x\"\nversion = \"0.1.0\"\n"),
    ("node", "package.json", "{\"name\":\"x\",\"devDependencies\":{\"typescript\":\"^5.0.0\"}}\n"),
    ("go", "go.mod", "module example.invalid/x\n\ngo 1.22\n"),
];

fn ok(ran: &support::Ran) {
    assert_eq!(ran.code, 0, "{}", ran.all());
}

fn repos_of(doc: &serde_json::Value) -> Vec<(String, String)> {
    doc["repos"].as_array().unwrap().iter().map(|r| (r["path"].as_str().unwrap().into(), r["state"].as_str().unwrap().into())).collect()
}

#[test]
fn a_single_repository_goes_from_nothing_to_current() {
    let w = World::new();
    let a = w.repo("only", &[("Cargo.toml", STACKS[0].2)]);
    w.init("");
    ok(&w.import());
    let fleet = text(&w.harness(), "fleet.toml");
    assert!(fleet.contains("path = \"../ws/only\"") && fleet.contains(&id_of(&a)), "{fleet}");
    w.fleet(&format!("\n[[repo]]\npath = \"../ws/only\"\nid = \"{}\"\nadopt = \"local\"\n", id_of(&a)));
    ok(&w.at_harness(&["harness", "update", "--yes"]));
    ok(&w.at_harness(&["harness", "plan"]));
    ok(&w.at_harness(&["harness", "validate"]));
    let status = w.at_harness(&["harness", "status"]);
    ok(&status);
    assert!(clean(&a), "nothing of the harness is in version control: {}", git_in(&a, &["status", "--porcelain"]));
    assert!(w.home().join("orgs/acme/packs/acme/pack.toml").is_file());
}

#[test]
fn a_multi_project_workspace_is_found_in_order_and_keeps_product_and_team() {
    let w = World::new();
    for rel in ["platform/api", "platform/web", "data/etl", "data/lake/ingest", "tools"] {
        w.repo(rel, &[]);
    }
    let found = w.forjen(&w.work(), &["harness", "discover", "ws", "--json"]);
    ok(&found);
    let paths: Vec<String> = repos_of(&found.json()).into_iter().map(|(p, _)| p).collect();
    assert_eq!(paths, ["data/etl", "data/lake/ingest", "platform/api", "platform/web", "tools"], "sorted, and nested ones found");
    assert_eq!(found.out, w.forjen(&w.work(), &["harness", "discover", "ws", "--json"]).out, "the same tree gives the same bytes");

    w.init("");
    ok(&w.import());
    let api = id_of(&w.ws().join("platform/api"));
    let fleet =
        text(&w.harness(), "fleet.toml").replace(&format!("id = \"{api}\"\n"), &format!("id = \"{api}\"\nproduct = \"platform\"\nteam = \"core\"\n"));
    fs::write(w.harness().join("fleet.toml"), &fleet).unwrap();
    ok(&w.at_harness(&["harness", "update", "--yes"]));
    let status = w.at_harness(&["harness", "status", "--json"]);
    assert_eq!(status.json()["repos"].as_array().unwrap().len(), 5, "{}", status.out);
    assert!(text(&w.harness(), "fleet.toml").contains("team = \"core\""), "product and team survive an update");
}

#[test]
fn a_multi_stack_company_is_told_apart_by_its_technologies() {
    let w = World::new();
    for (name, file, body) in STACKS {
        w.repo(&format!("svc-{name}"), &[(file, body)]);
    }
    let found = w.forjen(&w.work(), &["harness", "discover", "ws", "--json"]);
    ok(&found);
    for (name, _, _) in STACKS {
        let repo = found.json()["repos"].as_array().unwrap().iter().find(|r| r["path"] == format!("svc-{name}")).cloned().unwrap();
        let tech: Vec<&str> = repo["technologies"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
        assert!(tech.contains(&name), "svc-{name} holds {tech:?}");
    }
    w.init("");
    ok(&w.import());
    let fleet = text(&w.harness(), "fleet.toml");
    for (name, _, _) in STACKS {
        assert!(fleet.contains(&format!("\"{name}\"")), "{name} is a tag in {fleet}");
    }
}

fn legacy(w: &World) {
    let leaky = format!("---\nname: leaky\n---\nSet the key:\n\napi_key = \"{TOKEN}\"\n");
    let shared = [(".claude/skills/review/SKILL.md", REVIEW), (".claude/commands/ship.md", SHIP), (".claude/rules/style.md", STYLE)];
    let mut a = shared.to_vec();
    a.extend([
        ("Cargo.toml", STACKS[0].2),
        (".claude/settings.json", "{\"hooks\": {}}\n"),
        (".claude/skills/review/scripts/run.sh", "#!/bin/sh\necho hi\n"),
        ("AGENTS.md", "Specific to a.\n"),
        (".claude/skills/leaky/SKILL.md", leaky.as_str()),
    ]);
    w.repo("a", &a);
    w.repo("b", &shared);
}

#[test]
fn a_legacy_harness_is_migrated_without_adapters_secrets_or_writes_to_the_sources() {
    let w = World::new();
    legacy(&w);
    let before = tree(&w.ws());
    w.init("");
    let ran = w.import();
    ok(&ran);
    let after = tree(&w.ws());
    let diff: Vec<_> = before.keys().chain(after.keys()).filter(|k| before.get(*k) != after.get(*k)).collect();
    assert!(before == after, "the repositories were not written to: {diff:?}");
    let pack = tree(&w.harness().join("packs/acme"));
    let names: Vec<&String> = pack.keys().collect();
    assert_eq!(names, ["commands/ship.md", "pack.toml", "rules/style.md", "skills/review/SKILL.md"], "{names:?}");
    let (a, b) = (id_of(&w.ws().join("a")), id_of(&w.ws().join("b")));
    let pack_toml = text(&w.harness(), "packs/acme/pack.toml");
    let line = pack_toml.lines().find(|l| l.starts_with("consumers")).unwrap_or_default();
    for consumer in [a.as_str(), b.as_str(), "\"a\"", "\"b\""] {
        assert!(line.contains(consumer), "identities and names of both holders: {pack_toml}");
    }
    assert!(!ran.all().contains(TOKEN) && !tree(&w.harness()).values().any(|b| String::from_utf8_lossy(b).contains(TOKEN)), "the secret is nowhere");
    assert!(ran.all().contains("leaky"), "and the file holding it is named: {}", ran.all());

    // A name held with different content is a conflict that blocks only itself, until a person decides.
    put(&w.ws().join("b"), ".claude/skills/review/SKILL.md", "---\nname: review\ndescription: Another.\n---\nOther.\n");
    git_in(&w.ws().join("b"), &["commit", "-q", "-am", "diverge"]);
    fs::remove_dir_all(w.harness().join("packs/acme/skills")).unwrap();
    let blocked = w.import();
    assert_eq!(blocked.code, 1, "{}", blocked.all());
    assert!(blocked.out.contains("skill:review"), "{}", blocked.out);
    ok(&w.at_harness(&["harness", "resolve", "skill:review", "take=a"]));
    ok(&w.import());
    assert_eq!(text(&w.harness(), "packs/acme/skills/review/SKILL.md"), REVIEW);
}

#[test]
fn two_organizations_share_a_machine_and_share_nothing_else() {
    let w = World::new();
    let (a, b) = (w.repo("one", &[]), w.repo("two", &[]));
    let acme = w.init_at("harness-acme", "acme", "");
    let globex = w.init_at("harness-globex", "globex", "");
    put(&acme, "fleet.toml", &format!("schema = 1\n\n[[repo]]\npath = \"../ws/one\"\nid = \"{}\"\nadopt = \"local\"\n", id_of(&a)));
    put(&globex, "fleet.toml", &format!("schema = 1\n\n[[repo]]\npath = \"../ws/two\"\nid = \"{}\"\nadopt = \"local\"\n", id_of(&b)));
    ok(&w.forjen(&acme, &["harness", "update", "--yes"]));
    ok(&w.forjen(&globex, &["harness", "update", "--yes"]));

    assert!(w.home().join("orgs/acme/packs/acme").is_dir() && w.home().join("orgs/globex/packs/globex").is_dir());
    assert!(!w.home().join("orgs/acme/packs/globex").exists() && !w.home().join("orgs/globex/packs/acme").exists());
    assert!(!w.home().join("packs").exists(), "nothing at the paths of a machine without organizations");
    assert!(text(&a, ".git/forjen/forjen.toml").contains("org = \"acme\""));
    assert!(text(&b, ".git/forjen/forjen.toml").contains("org = \"globex\""));

    // One organization's fleet does not touch the other's repository, and the two names never mix.
    let wrong = w.run_in(&a, Some("globex"), &["pack", "list"]);
    assert_eq!(wrong.code, 126, "{}", wrong.all());
    let own = w.run_in(&a, Some("acme"), &["pack", "list"]);
    ok(&own);
    assert!(own.out.contains("acme") && !own.out.contains("globex"), "{}", own.out);
    put(&globex, "fleet.toml", &format!("schema = 1\n\n[[repo]]\npath = \"../ws/one\"\nid = \"{}\"\n", id_of(&a)));
    let across = w.forjen(&globex, &["harness", "plan"]);
    assert_eq!(across.code, 126, "a repository of another organization is not judged: {}", across.all());
}

fn adopt_all(w: &World, names: &[&str]) {
    let mut fleet = String::new();
    for name in names {
        fleet += &format!("\n[[repo]]\npath = \"../ws/{name}\"\nid = \"{}\"\nadopt = \"local\"\n", id_of(&w.ws().join(name)));
    }
    w.fleet(&fleet);
    ok(&w.at_harness(&["harness", "update", "--yes"]));
}

#[test]
fn policy_conflicts_name_their_repository_and_block_only_it_until_decided() {
    let w = World::new();
    w.repo("a", &[]);
    w.repo("b", &[]);
    w.init("");
    adopt_all(&w, &["a", "b"]);
    let manifest = text(&w.harness(), "harness.toml");
    put(&w.harness(), "harness.toml", &format!("{manifest}\n[policy]\nmode = \"versioned\"\n"));
    let report = w.at_harness(&["harness", "validate", "--json"]);
    assert_eq!(report.code, 1, "{}", report.all());
    let ids: Vec<String> = report.json()["conflicts"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, ["policy:../ws/a:mode", "policy:../ws/b:mode"], "{}", report.out);
    ok(&w.at_harness(&["harness", "resolve", "policy:../ws/a:mode", "skip"]));
    assert_eq!(w.at_harness(&["harness", "validate"]).code, 1, "the other conflict still stands");
    ok(&w.at_harness(&["harness", "resolve", "policy:../ws/b:mode", "skip"]));
    ok(&w.at_harness(&["harness", "validate"]));
}

#[test]
fn a_renamed_repository_is_found_by_its_identity_and_the_fleet_follows_it() {
    let w = World::new();
    let a = w.repo("a", &[]);
    w.init("");
    adopt_all(&w, &["a"]);
    let id = id_of(&a);
    fs::rename(&a, w.ws().join("a-renamed")).unwrap();
    let plan = w.at_harness(&["harness", "plan", "--json"]);
    assert_eq!(plan.code, 1, "{}", plan.all());
    let repo = &plan.json()["repos"][0];
    assert_eq!((repo["state"].as_str(), repo["new_path"].as_str(), repo["id"].as_str()), (Some("moved"), Some("../ws/a-renamed"), Some(id.as_str())));
    ok(&w.at_harness(&["harness", "update", "--yes"]));
    assert!(text(&w.harness(), "fleet.toml").contains("path = \"../ws/a-renamed\""));
    ok(&w.at_harness(&["harness", "plan"]));
}

#[test]
fn worktrees_belong_to_their_repository_and_get_the_agent_files_when_asked() {
    let w = World::new();
    let a = w.repo("a", &[]);
    w.init("");
    adopt_all(&w, &["a"]);
    let side = w.work().join("a-side");
    git_in(&a, &["worktree", "add", "-q", "-b", "side", side.to_str().unwrap()]);
    let found = w.forjen(&w.work(), &["harness", "discover", ".", "--json"]);
    ok(&found);
    let ids: Vec<String> = found.json()["repos"].as_array().unwrap().iter().map(|r| r["identity"].as_str().unwrap().into()).collect();
    assert_eq!(ids, [id_of(&a)], "a linked worktree is its repository, not a second one: {}", found.out);
    assert!(!side.join(".claude").exists());
    ok(&w.at_harness(&["harness", "update", "--yes", "--worktrees"]));
    assert!(tree(&side).keys().any(|p| p.starts_with(".claude/skills/")), "the working tree has the agent files");
    assert!(clean(&side));
}

#[test]
fn a_repository_that_fails_does_not_stop_the_others_and_a_rerun_converges() {
    let w = World::new();
    for name in ["a", "b", "c"] {
        w.repo(name, &[]);
    }
    w.init("");
    adopt_all(&w, &["a", "b", "c"]);
    let gone = skill_of(&w.ws().join("c"));
    fs::remove_file(w.ws().join("c").join(&gone)).unwrap();
    let broken = w.ws().join("a/.git/forjen/forjen.toml");
    let good = fs::read_to_string(&broken).unwrap();
    fs::write(&broken, "schema = \n").unwrap();
    let ran = w.at_harness(&["harness", "update", "--yes"]);
    assert_eq!(ran.code, 1, "{}", ran.all());
    assert!(ran.err.contains("../ws/a"), "{}", ran.err);
    assert!(w.ws().join("c").join(&gone).is_file(), "the others were brought up to date: {}", ran.out);
    fs::write(&broken, good).unwrap();
    ok(&w.at_harness(&["harness", "update", "--yes"]));
    let last = w.at_harness(&["harness", "update", "--yes"]);
    assert!(last.code == 0 && last.out.contains("Nothing to do."), "{}", last.all());
}

#[test]
fn rollback_undoes_the_harness_root_and_each_repository_separately() {
    let w = World::new();
    let a = w.repo("a", &[]);
    w.init("github");
    let before = tree(&w.harness());
    adopt_all(&w, &["a"]);
    let adopted = skill_of(&a);
    assert_ne!(tree(&w.harness()), before);

    ok(&w.at_harness(&["rollback"]));
    assert!(a.join(&adopted).is_file(), "rolling back the root leaves the repository as it is");
    let repo = w.forjen(&a, &["rollback"]);
    ok(&repo);
    assert!(!a.join(&adopted).exists(), "{}", repo.out);
    assert!(clean(&a));
}

#[test]
fn what_exists_is_kept_in_a_repository_and_in_the_harness_root() {
    let w = World::new();
    let a = w.repo("a", &[("AGENTS.md", "mine\n"), ("CLAUDE.md", "also mine\n"), (".claude/settings.json", "{\"mine\": 1}\n")]);
    let (root_readme, root_ci) = ("My own readme.\n", "my: pipeline\n");
    fs::create_dir_all(w.harness()).unwrap();
    put(&w.harness(), "README.md", root_readme);
    put(&w.harness(), ".gitlab-ci.yml", root_ci);
    w.init("gitlab");
    assert_eq!(text(&w.harness(), "README.md"), root_readme, "an existing README of the harness root is kept");
    assert_eq!(text(&w.harness(), ".gitlab-ci.yml"), root_ci, "and so is a CI file a person owns");

    // `a` adopts in local mode, `b` in versioned mode: both hold instructions of their own already.
    let b = w.repo("b", &[("AGENTS.md", "mine too\n")]);
    let fleet = |repo: &str, mode: &str| format!("\n[[repo]]\npath = \"../ws/{repo}\"\nid = \"{}\"\nadopt = \"{mode}\"\n", id_of(&w.ws().join(repo)));
    w.fleet(&(fleet("a", "local") + &fleet("b", "versioned")));
    ok(&w.at_harness(&["harness", "update", "--yes"]));
    assert_eq!(text(&a, "AGENTS.md"), "mine\n", "a tracked file is not touched in local mode");
    assert!(text(&b, "AGENTS.md").starts_with("mine too\n"), "the instructions already there stay first");
    assert_eq!(text(&b, "AGENTS.md").matches("forjen:begin").count(), 1);
    assert_eq!(text(&a, "CLAUDE.md"), "also mine\n");
    assert!(text(&a, ".claude/settings.json").contains("\"mine\""), "{}", text(&a, ".claude/settings.json"));
    let again = w.at_harness(&["harness", "update", "--yes"]);
    assert!(again.out.contains("Nothing to do."), "{}", again.all());
    assert_eq!(text(&b, "AGENTS.md").matches("forjen:begin").count(), 1, "a second run does not add a second block");
}

#[test]
fn the_github_and_gitlab_integrations_are_opt_in_read_only_and_hold_no_secret() {
    let w = World::new();
    let plain = w.init_at("plain", "acme", "");
    assert!(!plain.join(".github").exists() && !plain.join(".gitlab-ci.yml").exists(), "nothing unless asked");
    let both = w.init_at("both", "globex", "github,gitlab");
    let github = text(&both, ".github/workflows/forjen-harness.yml");
    let gitlab = text(&both, ".gitlab-ci.yml");
    assert!(github.contains("contents: read") && !github.contains("write"), "{github}");
    for (name, body) in [("github", &github), ("gitlab", &gitlab)] {
        assert!(body.contains("forjen harness validate"), "{name} validates the harness");
        for banned in ["secrets.", "token", "password", "TOKEN", "git push"] {
            assert!(!body.contains(banned), "{name} holds {banned:?}");
        }
    }
    let ran = w.forjen(&both, &["harness", "validate"]);
    ok(&ran);
    for rel in tree(&both).into_keys().filter(|p| !p.starts_with(".forjen/")) {
        assert!(!text(&both, &rel).contains(TOKEN), "{rel}");
    }
}

#[test]
fn the_generated_job_passes_in_a_checkout_that_holds_only_the_harness_root() {
    let w = World::new();
    w.repo("a", &[("Cargo.toml", STACKS[0].2)]);
    w.init("github");
    ok(&w.import());
    assert!(text(&w.harness(), "fleet.toml").contains("id = "), "import wrote the identity");
    let alone = w.work().join("elsewhere").join("ci-checkout");
    for (rel, bytes) in tree(&w.harness()).into_iter().filter(|(p, _)| !p.starts_with(".git/")) {
        put(&alone, &rel, &String::from_utf8_lossy(&bytes));
    }
    assert!(text(&alone, ".github/workflows/forjen-harness.yml").contains("forjen harness validate --harness-only"));
    ok(&w.forjen(&alone, &["harness", "validate", "--harness-only"]));
    // The full validation names each repository it does not find, and a machine without them is no failure.
    let full = w.forjen(&alone, &["harness", "validate"]);
    assert_eq!(full.code, 0, "{}", full.all());
    assert!(full.out.contains("not on this machine"), "{}", full.all());
}

#[test]
fn nothing_is_committed_pushed_or_run() {
    let w = World::new();
    let a = w.repo("a", &[("Makefile", "test:\n\ttouch ../marker\n")]);
    w.init("github");
    let heads = head(&a);
    adopt_all(&w, &["a"]);
    ok(&w.at_harness(&["harness", "plan"]));
    assert_eq!(head(&a), heads, "nothing was committed");
    assert!(!w.ws().join("marker").exists(), "a script of the repository ran");
    assert!(git_in(&a, &["remote"]).is_empty());
}

fn many(w: &World, n: usize) {
    for i in 0..n {
        let (_, file, body) = STACKS[i % 4];
        w.repo(&format!("team-{}/svc-{i}", i % 3), &[(file, body)]);
    }
}

#[test]
fn a_workspace_of_many_repositories_is_found_whole_and_in_the_same_order_each_time() {
    let w = World::new();
    many(&w, 60);
    let first = w.forjen(&w.work(), &["harness", "discover", "ws", "--json"]);
    ok(&first);
    let listed = repos_of(&first.json());
    assert_eq!(listed.len(), 60);
    let mut sorted = listed.clone();
    sorted.sort();
    assert_eq!(listed, sorted);
    assert_eq!(first.out, w.forjen(&w.work(), &["harness", "discover", "ws", "--json"]).out);
}

#[test]
fn an_agent_loads_little_from_the_harness_root_and_from_a_managed_repository() {
    let w = World::new();
    let a = w.repo("a", &[]);
    w.init("claude,codex");
    let root = context_of(&w.harness());
    assert!(root.claude > 0 && root.claude < 1024, "the harness root costs a skill's description: {} bytes", root.claude);
    assert!(root.codex > 0 && root.codex < 1024, "{} bytes", root.codex);
    adopt_all(&w, &["a"]);
    let repo = context_of(&a);
    assert!(repo.claude > root.claude && repo.claude < 8 * 1024, "a managed repository costs {} bytes for Claude", repo.claude);
    assert!(repo.codex > root.codex && repo.codex < 8 * 1024, "{} bytes for Codex", repo.codex);
}

fn checkout() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

#[test]
fn certify_sh_reproduces_the_evidence_with_its_timings_and_its_bytes() {
    let out = tempfile::tempdir().unwrap();
    let ran = Command::new("sh")
        .arg(checkout().join("scripts/evidence/harness/certify.sh"))
        .env("FORJEN", env!("CARGO_BIN_EXE_forjen"))
        .env("REPOS", "12")
        .env("OUT", out.path())
        .env("SKIP_SCENARIOS", "1")
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    assert!(ran.status.success(), "{stdout}\n{stderr}");
    let evidence = fs::read_to_string(out.path().join("evidence.md")).unwrap();
    for line in ["| harness discover (12 repositories) |", "| harness plan (12 repositories) |", "| harness root |", "| managed repository |"] {
        assert!(evidence.contains(line), "{line:?} is missing from:\n{evidence}");
    }
}

#[test]
fn the_default_size_of_the_certification_is_at_least_200_repositories() {
    let script = fs::read_to_string(checkout().join("scripts/evidence/harness/certify.sh")).unwrap();
    assert!(script.contains("REPOS=\"${REPOS:-200}\""));
}
