use std::fs;
use std::path::Path;

use forjen_contract::inventory::{EntryState, PackageManager, RecordState, RepoInventory};
use forjen_contract::pack::StackDef;

use super::{build, store};

/// A stack an organization's pack adds to resolve a tool the core pack does not know.
const E2E: &str = r#"
name = "e2e"
markers = ["playwright.config.ts"]

[[command]]
id = "e2e"
kind = "test"
run = "{exec}playwright test"

[[tool]]
name = "playwright"
match = '\bplaywright\s+test\b'
"#;

fn put(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }
}

fn core() -> Vec<StackDef> {
    forjen_static::packs::core().stacks().unwrap()
}

fn with_e2e() -> Vec<StackDef> {
    let mut stacks = core();
    stacks.push(toml::from_str(E2E).unwrap());
    stacks
}

fn web(root: &Path) {
    put(
        root,
        &[
            (
                "package.json",
                r#"{"scripts": {"test": "vitest run", "test:e2e": "playwright test", "lint": "eslint .", "ci": "pnpm run lint && pnpm run test", "e2e-down": "docker compose down"}}"#,
            ),
            ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
            ("vitest.config.ts", "export default {}\n"),
            ("playwright.config.ts", "export default {}\n"),
        ],
    );
}

fn of(root: &Path, stacks: &[StackDef]) -> RepoInventory {
    build::inventory(root, "git:abc", stacks).unwrap()
}

fn task<'a>(inv: &'a RepoInventory, name: &str) -> &'a forjen_contract::inventory::TaskEntry {
    inv.tasks.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no task {name}"))
}

#[test]
fn two_test_suites_with_different_runners_in_one_repository() {
    let dir = tempfile::tempdir().unwrap();
    web(dir.path());
    let inv = of(dir.path(), &with_e2e());
    let suites: Vec<(&str, &str, Vec<String>)> = inv.suites.iter().map(|s| (s.name.as_str(), s.run.as_str(), s.tools.clone())).collect();
    assert_eq!(
        suites,
        [("npm:test", "pnpm run test", vec!["vitest".to_string()]), ("npm:test:e2e", "pnpm run test:e2e", vec!["playwright".to_string()])],
        "a suite is what a test tool runs, never a task's name: not `e2e-down`, not `ci`"
    );
    assert!(inv.suites.iter().all(|s| s.state == EntryState::Resolved));
    let ci = task(&inv, "ci");
    assert_eq!((ci.refs.as_slice(), ci.state), (&["npm:lint".to_string(), "npm:test".to_string()][..], EntryState::Discovered));
    assert_eq!(task(&inv, "lint").tools, ["eslint"]);
}

#[test]
fn an_unknown_tool_is_named_with_its_remedy_then_resolved_by_a_pack_stack() {
    let dir = tempfile::tempdir().unwrap();
    web(dir.path());
    let before = of(dir.path(), &core());
    let e2e = task(&before, "test:e2e");
    assert_eq!((e2e.state, e2e.unknown.as_slice()), (EntryState::Unknown, &["playwright".to_string()][..]));
    assert!(e2e.hint.contains(r#"[[tool]] name = "playwright-test" match = '\bplaywright\s+test\b'"#), "{}", e2e.hint);
    assert!(!before.suites.iter().any(|s| s.name == "npm:test:e2e"), "an unknown tool makes no suite");
    assert_eq!(task(&before, "e2e-down").unknown, ["docker"]);

    let after = of(dir.path(), &with_e2e());
    assert_eq!((task(&after, "test:e2e").state, task(&after, "test:e2e").hint.as_str()), (EntryState::Resolved, ""));
    assert!(after.suites.iter().any(|s| s.name == "npm:test:e2e"));
    assert_ne!(before.digest, after.digest, "what the stacks know is part of the inventory");
}

#[test]
fn monorepo_workspaces_are_read_as_declared() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        &[
            ("package.json", r#"{"workspaces": {"packages": ["apps/*", "libs/ui"]}}"#),
            ("pnpm-workspace.yaml", "packages:\n  - 'packages/*'\n  - '!**/test/**'\n"),
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            ("pyproject.toml", "[project]\nname = \"x\"\n[tool.uv.workspace]\nmembers = [\"services/*\"]\n"),
            ("apps/web/package.json", "{}"),
        ],
    );
    let inv = of(dir.path(), &core());
    let found: Vec<(&str, Vec<String>)> = inv.workspaces.iter().map(|w| (w.tool.as_str(), w.members.clone())).collect();
    assert_eq!(
        found,
        [
            ("npm", vec!["apps/*".to_string(), "libs/ui".into()]),
            ("pnpm", vec!["packages/*".into(), "!**/test/**".into()]),
            ("cargo", vec!["crates/*".into()]),
            ("uv", vec!["services/*".into()]),
        ]
    );
    let node = inv.stacks.iter().find(|s| s.name == "node").unwrap();
    assert_eq!(node.markers, ["package.json", "apps/web/package.json"], "the root first, then each project");
}

#[test]
fn package_managers_come_from_the_lockfiles_the_stacks_runners_name() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        &[
            ("web/package.json", "{}"),
            ("web/pnpm-lock.yaml", ""),
            ("api/pyproject.toml", "[project]\nname = \"x\"\n"),
            ("api/uv.lock", ""),
            ("tool/package.json", "{}"),
            ("tool/package-lock.json", "{}"),
            ("Cargo.toml", "[package]\nname = \"x\"\n"),
            ("Cargo.lock", ""),
        ],
    );
    let pm = |name: &str, stack: &str, lockfile: &str| PackageManager { name: name.into(), stack: stack.into(), lockfile: lockfile.into() };
    assert_eq!(
        of(dir.path(), &core()).package_managers,
        [
            pm("npm", "node", "tool/package-lock.json"),
            pm("pnpm", "node", "web/pnpm-lock.yaml"),
            pm("rust", "rust", "Cargo.lock"),
            pm("uv", "python", "api/uv.lock")
        ]
    );
}

#[test]
fn one_tree_gives_one_document_and_every_read_is_a_source() {
    let dir = tempfile::tempdir().unwrap();
    web(dir.path());
    put(
        dir.path(),
        &[
            ("docker-compose.yml", "services:\n  db:\n    image: postgres:16\n  cache: {}\n"),
            ("CODEOWNERS", "* @team\n"),
            (
                ".github/workflows/ci.yml",
                "on: push\njobs:\n  t:\n    runs-on: x\n    services:\n      redis: {image: redis}\n    steps:\n      - run: pnpm run test\n",
            ),
        ],
    );
    let (a, b) = (of(dir.path(), &with_e2e()), of(dir.path(), &with_e2e()));
    assert_eq!(store::to_json(&a), store::to_json(&b));
    assert_eq!(a.digest, build::digest(&a));
    let paths: Vec<&str> = a.sources.iter().map(|s| s.path.as_str()).collect();
    for wanted in ["package.json", "docker-compose.yml", "CODEOWNERS", ".github/workflows/ci.yml"] {
        assert!(paths.contains(&wanted), "{wanted} is not among the sources {paths:?}");
    }
    let services: Vec<(&str, &str)> = a.services.iter().map(|s| (s.name.as_str(), s.image.as_str())).collect();
    assert_eq!(services, [("cache", ""), ("db", "postgres:16"), ("redis", "")]);
    assert_eq!((a.ci.systems.as_slice(), a.ci.verifying_jobs), (&["github-actions".to_string()][..], 1));
    assert_eq!(a.policies.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["CODEOWNERS"]);

    fs::write(dir.path().join("CODEOWNERS"), "* @other\n").unwrap();
    assert_ne!(of(dir.path(), &with_e2e()).digest, a.digest, "a changed file is a new version");
}

#[test]
fn recording_is_idempotent_appends_on_change_and_rebuilds_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let base = dir.path().join("inventory");
    web(&repo);
    let first = of(&repo, &core());
    assert_eq!(store::compare(None, &first), RecordState::Unrecorded);
    assert_eq!(store::compare(Some(&base), &first), RecordState::New);
    store::record(&base, &first).unwrap();
    let file = base.join("git-abc").join(format!("{}.json", first.digest));
    let bytes = fs::read(&file).unwrap();
    store::record(&base, &first).unwrap();
    assert_eq!(store::compare(Some(&base), &first), RecordState::Unchanged);
    assert_eq!(store::history(&base, "git:abc").len(), 1, "nothing changed: nothing appended");

    fs::write(repo.join("package.json"), r#"{"scripts": {"test": "vitest run --coverage"}}"#).unwrap();
    let second = of(&repo, &core());
    assert_eq!(store::compare(Some(&base), &second), RecordState::Changed);
    store::record(&base, &second).unwrap();
    let digests: Vec<String> = store::history(&base, "git:abc").into_iter().map(|l| l.digest).collect();
    assert_eq!(digests, [first.digest.clone(), second.digest.clone()]);

    web(&repo);
    fs::remove_dir_all(&base).unwrap();
    store::record(&base, &of(&repo, &core())).unwrap();
    assert_eq!(fs::read(&file).unwrap(), bytes, "rebuilt from the files, the same bytes");
}

#[test]
fn shell_syntax_and_inline_code_are_not_tools_and_a_wrapper_names_its_runner() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        &[
            ("pyproject.toml", "[project]\nname = \"x\"\n"),
            ("uv.lock", ""),
            ("scripts/with_db.sh", "#!/bin/sh\n"),
            (
                "Makefile",
                "PYTHON := .venv/bin/python\n\nunit:\n\t$(PYTHON) -m pytest tests -q\n\nmigrate:\n\t.venv/bin/alembic upgrade head\n\nserve:\n\tENV=local $(UVICORN) main:app\n",
            ),
            (
                "mise.toml",
                "[tasks.test]\nrun = \"sh scripts/with_db.sh --pytest tests/unit -q\"\n\n[tasks.setup]\nrun = \"\"\"\npython3 - <<'PY'\nimport sys\ns.settimeout(1.5)\nPY\n# it's said once\nif uv run python -c \"\nfrom a import b\ns = 1; s.x()\n\" 2>/dev/null; then { echo no; }; fi\nL=\"$(git rev-parse --git-common-dir)\"\necho \"$(openspec list --json | grep -c x)\"\n\"\"\"\n",
            ),
        ],
    );
    let inv = of(dir.path(), &core());
    assert_eq!((task(&inv, "unit").state, task(&inv, "unit").tools.as_slice()), (EntryState::Resolved, &["pytest".to_string()][..]));
    assert_eq!(task(&inv, "migrate").unknown, ["alembic"]);
    assert_eq!(task(&inv, "serve").state, EntryState::Discovered, "a variable is known only when it runs");
    let setup = task(&inv, "setup");
    assert_eq!(setup.unknown, ["openspec"], "inline code is not a command; a command substitution is");
    let test = task(&inv, "test");
    assert_eq!((test.refs.as_slice(), test.tools.as_slice()), (&["script:scripts/with_db.sh".to_string()][..], &["pytest".to_string()][..]));
    let suites: Vec<&str> = inv.suites.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(suites, ["make:unit", "mise:test"]);
}

#[test]
fn a_wrapped_command_a_member_script_and_a_shift_are_read_for_what_they_run() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        &[
            ("Cargo.toml", "[package]\nname = \"x\"\n"),
            ("Cargo.lock", ""),
            (
                "Makefile",
                "test:\n\tforjen run --profile heavy -- cargo test --workspace\n\nbuild:\n\tcargo build --release\n\nshift:\n\tX=$$((1<<2)); echo $$X\n\tpytest -q\n",
            ),
            ("package.json", r#"{"scripts": {"ci": "pnpm build && yarn workspace web test", "unit": "bun run vitest"}}"#),
            ("pnpm-lock.yaml", ""),
        ],
    );
    let inv = of(dir.path(), &core());
    assert_eq!(task(&inv, "test").tools, ["cargo-test"], "`forjen run -- <command>` runs <command>");
    assert!(inv.suites.iter().any(|s| s.name == "make:test"), "{:?}", inv.suites);
    let build = task(&inv, "build");
    assert_eq!(build.unknown, ["cargo"]);
    assert!(build.hint.contains(r#"match = '\bcargo\s+build\b'"#), "a pattern that does not make every cargo a test runner: {}", build.hint);
    assert_eq!(task(&inv, "shift").tools, ["pytest"], "a shift opens no here-document");
    let ci = task(&inv, "ci");
    assert_eq!((ci.state, ci.unknown.is_empty()), (EntryState::Discovered, true), "a member's script is a reference, not a tool: {ci:?}");
    assert_eq!(task(&inv, "unit").tools, ["vitest"], "a binary the package manager runs");
}
