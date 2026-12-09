use std::path::Path;

use forjen_contract::pipeline::StepKind;

use super::discover;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
}

const CI: &str = r#"
name: CI
on:
  pull_request:
    branches: [main]
  push:
    branches: [develop]
  schedule:
    - cron: "17 7 * * *"
concurrency:
  group: ci-${{ github.ref }}
  cancel-in-progress: true
jobs:
  evidence:
    runs-on: [self-hosted, fast]
    continue-on-error: true
    steps:
      - uses: actions/checkout@v4
      - run: python3 -I scripts/already_passed.py
  verify:
    needs: evidence
    runs-on: [self-hosted, big]
    timeout-minutes: 130
    services:
      postgres:
        image: pgvector/pgvector:pg16
    strategy:
      matrix:
        py: ["3.12", "3.13"]
        shard: [1, 2, 3]
    steps:
      - uses: actions/checkout@v4
      - uses: astral-sh/setup-uv@v5
        with:
          enable-cache: false
      - run: mise run lint
      - run: sh scripts/ci.sh suite
      - uses: acme/platform/.github/actions/quality-gate@0123456789abcdef0123456789abcdef01234567
      - uses: acme/elsewhere/.github/actions/x@v2
  deploy:
    needs: [verify]
    environment: prod
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/ssm-deploy
      - run: mise run absent
"#;

const ACTION: &str = "name: deploy\nruns:\n  using: composite\n  steps:\n    - run: aws ssm send-command --document x\n      shell: bash\n";
const GATE: &str = "name: gate\nruns:\n  using: composite\n  steps:\n    - run: forjen verify --json\n      shell: bash\n";
const MISE: &str = "[tasks.lint]\nrun = \"ruff check .\"\n\n[tasks.ci]\ndepends = [\"lint\", \"test\"]\n\n[tasks.test]\nrun = [\"pytest -q\"]\n";

fn repo_with_origin(root: &Path, url: &str) {
    write(
        root,
        &[(".git/config", &format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {url}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n"))],
    );
}

#[test]
fn a_github_repository_is_mapped_with_what_resolves_and_what_does_not() {
    let ws = tempfile::tempdir().unwrap();
    let api = ws.path().join("api");
    let platform = ws.path().join("platform");
    write(
        &api,
        &[
            (".github/workflows/ci.yml", CI),
            (".github/actions/ssm-deploy/action.yml", ACTION),
            ("mise.toml", MISE),
            ("scripts/ci.sh", "#!/bin/sh\n"),
            ("scripts/already_passed.py", ""),
        ],
    );
    repo_with_origin(&api, "git@github.com:acme/api.git");
    write(&platform, &[(".github/actions/quality-gate/action.yml", GATE)]);
    repo_with_origin(&platform, "https://github.com/acme/platform.git");

    let repos = discover(&[api.as_path(), platform.as_path()]);
    let api = &repos[0];
    assert_eq!(api.remote, "acme/api");
    assert_eq!(api.systems, ["github-actions"]);
    let ci = &api.pipelines[0];
    assert_eq!(ci.triggers.iter().map(|t| t.event.as_str()).collect::<Vec<_>>(), ["pull_request", "push", "schedule"]);
    assert!(ci.triggers[2].filters.contains(&"cron: 17 7 * * *".to_string()));
    assert!(ci.cancel_in_progress);
    assert_eq!(ci.depth, 3, "evidence → verify → deploy");

    let verify = ci.jobs.iter().find(|j| j.id == "verify").unwrap();
    assert_eq!(verify.needs, ["evidence"]);
    assert_eq!(verify.matrix_size, Some(6));
    assert_eq!(verify.caches, ["setup-uv: disabled"]);
    assert_eq!(verify.services, ["postgres"]);
    let kinds: Vec<StepKind> = verify.steps.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [StepKind::Checkout, StepKind::Setup, StepKind::Lint, StepKind::Test, StepKind::Verify, StepKind::Other]);
    assert_eq!(verify.steps[2].resolves, ["mise:lint"]);
    assert_eq!(verify.steps[4].uses.as_ref().unwrap().resolved, "workspace", "an action of a repository read in the same discovery");
    assert_eq!(verify.steps[4].uses.as_ref().unwrap().pinned, "sha");

    let deploy = ci.jobs.iter().find(|j| j.id == "deploy").unwrap();
    assert!(deploy.deploys);
    assert_eq!(deploy.steps[0].kind, StepKind::Deploy, "the local action's own steps say what it does");
    assert_eq!(deploy.steps[0].uses.as_ref().unwrap().resolved, "here");

    let unknown: Vec<&str> = api.unknowns.iter().map(|u| u.what.as_str()).collect();
    assert!(unknown.contains(&"mise absent"), "{unknown:?}");
    assert!(unknown.contains(&"acme/elsewhere/.github/actions/x@v2"), "{unknown:?}");
    assert_eq!(api.tasks.iter().find(|t| t.name == "ci").unwrap().kind, StepKind::Test, "a task made of its dependencies");
    assert_eq!(api.summary.deploying_jobs, 1);
    assert_eq!(api.summary.verifying_jobs, 2, "verify, and evidence (a script that says it checks a pass)");
}

#[test]
fn a_gitlab_pipeline_resolves_includes_extends_defaults_and_references() {
    let ws = tempfile::tempdir().unwrap();
    let root = ws.path().join("svc");
    let main = r#"
stages: [build, test, deploy]
include:
  - local: ci/templates.yml
  - project: group/shared
    file: /ci/common.yml
  - template: Security/SAST.gitlab-ci.yml
workflow:
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
    - if: $CI_COMMIT_BRANCH == "main" && $CI_PIPELINE_SOURCE == "push"
default:
  image: python:3.12
  before_script:
    - uv sync
unit:
  extends: .tests
  parallel:
    matrix:
      - SUITE: [a, b]
        DB: [pg]
      - SUITE: [c]
  script:
    - !reference [.prepare, script]
    - pytest -q -k $SUITE
lint:
  stage: test
  script: [make lint]
release:
  stage: deploy
  needs: [unit, {job: lint, optional: true}]
  environment:
    name: production
  script: ./deploy.sh
  rules:
    - if: $CI_COMMIT_TAG
downstream:
  trigger:
    project: group/other
"#;
    let templates =
        ".tests:\n  stage: test\n  cache:\n    key: uv\n    paths: [.cache]\n  timeout: 1h 30m\n.prepare:\n  script:\n    - echo prepare\n";
    write(&root, &[(".gitlab-ci.yml", main), ("ci/templates.yml", templates), ("Makefile", "lint:\n\truff check .\n"), ("deploy.sh", "")]);
    let repos = discover(&[root.as_path()]);
    let repo = &repos[0];
    let pipeline = &repo.pipelines[0];
    assert_eq!(pipeline.system, "gitlab-ci");
    assert_eq!(pipeline.stages, ["build", "test", "deploy"]);
    assert_eq!(pipeline.triggers.iter().map(|t| t.event.as_str()).collect::<Vec<_>>(), ["merge_request_event", "push"]);

    let unit = pipeline.jobs.iter().find(|j| j.id == "unit").unwrap();
    assert_eq!(unit.stage, "test", "from the template it extends");
    assert_eq!(unit.timeout_minutes, Some(90.0));
    assert_eq!(unit.caches, ["gitlab: uv"]);
    assert_eq!(unit.matrix_size, Some(3));
    assert_eq!(unit.runner, ["image: python:3.12"], "from default");
    assert_eq!(unit.steps[0].name, "before_script");
    assert!(unit.steps[1].run.starts_with("echo prepare\npytest"), "the reference resolved: {}", unit.steps[1].run);
    assert_eq!(unit.steps[1].kind, StepKind::Test);

    let release = pipeline.jobs.iter().find(|j| j.id == "release").unwrap();
    assert_eq!(release.needs, ["unit", "lint"]);
    assert!(release.deploys);
    assert_eq!(release.environment, "production");
    assert!(release.condition.contains("CI_COMMIT_TAG"));
    assert_eq!(pipeline.jobs.iter().find(|j| j.id == "lint").unwrap().steps[1].resolves, ["make:lint"]);

    let unknown: Vec<&str> = repo.unknowns.iter().map(|u| u.what.as_str()).collect();
    assert!(unknown.iter().any(|u| u.starts_with("include gitlab-project: group/shared")), "{unknown:?}");
    assert!(unknown.iter().any(|u| u.starts_with("include gitlab-template")), "{unknown:?}");
    assert!(unknown.iter().any(|u| u.starts_with("trigger: group/other")), "{unknown:?}");
}

#[test]
fn discovery_is_deterministic_and_reads_no_link() {
    let ws = tempfile::tempdir().unwrap();
    let root = ws.path().join("r");
    write(
        &root,
        &[
            (".github/workflows/a.yml", CI),
            (".github/workflows/b.yaml", "on: push\njobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo test\n"),
        ],
    );
    let outside = ws.path().join("secret.yml");
    std::fs::write(&outside, "on: push\njobs:\n  leak:\n    steps: []\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join(".github/workflows/c.yml")).unwrap();
    let first = serde_json::to_string(&discover(&[root.as_path()])).unwrap();
    let second = serde_json::to_string(&discover(&[root.as_path()])).unwrap();
    assert_eq!(first, second);
    assert!(!first.contains("leak"), "a link is not followed");
}

#[test]
fn a_broken_workflow_is_unknown_not_fatal() {
    let ws = tempfile::tempdir().unwrap();
    let root = ws.path().join("r");
    write(
        &root,
        &[
            (".github/workflows/bad.yml", "on: [push\njobs: {"),
            (".github/workflows/ok.yml", "on: push\njobs:\n  t:\n    steps:\n      - run: npm test\n"),
        ],
    );
    let repos = discover(&[root.as_path()]);
    assert_eq!(repos[0].pipelines.len(), 1);
    assert!(repos[0].unknowns.iter().any(|u| u.file.ends_with("bad.yml") && u.reason.starts_with("not valid YAML")));
    assert!(repos[0].unknowns.iter().any(|u| u.what == "npm test"), "no package.json declares it");
}
