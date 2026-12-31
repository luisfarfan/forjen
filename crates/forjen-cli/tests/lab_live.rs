//! `forjen lab live` and `lab observe` on synthetic organizations: real git, real processes, and records
//! shaped as each agent writes them. No real name, path or record.

mod support;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{World, git_in, head, put, tree};

const SESSION: &str = "11111111-2222-3333-4444-555555555555";

fn real(path: &Path) -> String {
    path.canonicalize().unwrap().display().to_string()
}

/// A session of Claude Code in `cwd` as it registers itself, run by this very process.
fn session(world: &World, cwd: &Path, status: &str) -> PathBuf {
    let claude = world.work().join("claude");
    let here =
        json!({"pid": std::process::id(), "sessionId": SESSION, "cwd": real(cwd), "kind": "interactive", "status": status, "name": "unsaid title"});
    put(&claude, "sessions/1.json", &here.to_string());
    put(
        &claude,
        &format!("projects/p/{SESSION}.jsonl"),
        &format!("{}\n", json!({"cwd": real(cwd), "message": {"model": "claude-x", "content": "unsaid prompt"}})),
    );
    claude
}

fn args(world: &World, more: &[&str]) -> Vec<String> {
    let work = world.work();
    let dirs = [work.join("claude").display().to_string(), work.join("codex").display().to_string()];
    let fixed = ["lab", "live", "--no-orca", "--claude-dir", &dirs[0], "--codex-dir", &dirs[1]];
    fixed.iter().copied().chain(more.iter().copied()).map(str::to_string).collect()
}

fn live(world: &World, org: Option<&str>, more: &[&str]) -> Value {
    let args = args(world, more);
    let ran = world.run_in(&world.work(), org, &args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(ran.code, 0, "{}", ran.all());
    ran.json()
}

fn nodes<'a>(flow: &'a Value, kind: &str) -> Vec<&'a Value> {
    flow["nodes"].as_array().unwrap().iter().filter(|n| n["kind"] == kind).collect()
}

struct Following {
    child: Child,
    lines: Receiver<Value>,
}

impl Following {
    fn start(world: &World, dir: &Path) -> Following {
        let mut child = Command::new(env!("CARGO_BIN_EXE_forjen"))
            .args(args(world, &["--follow", &dir.display().to_string()]))
            .env("FORJEN_HOME", world.home())
            .env("FORJEN_ISOLATED_ENGINE", world.home())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("FORJEN_ORG")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = channel();
        std::thread::spawn(move || out.lines().map_while(Result::ok).try_for_each(|l| send.send(serde_json::from_str(&l).unwrap())));
        Following { child, lines }
    }

    fn until(&self, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(20);
        while let Ok(flow) = self.lines.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if ok(&flow) {
                return flow;
            }
        }
        panic!("never seen: {what}");
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn what_happens_in_a_repository_is_said_as_it_happens_and_nothing_is_written_there() {
    let world = World::new();
    let api = world.repo("api", &[]);
    let claude = session(&world, &api, "idle");
    let follow = Following::start(&world, &api);
    let first = follow.until("the session", |f| nodes(f, "session").iter().any(|n| n["state"] == "idle"));
    assert!(!first.to_string().contains("unsaid"), "neither a title nor a prompt: {first}");

    session(&world, &api, "busy");
    follow.until("it works", |f| nodes(f, "repository").iter().any(|n| n["state"] == "active"));

    let agent = format!("projects/p/{SESSION}/subagents/agent-a1");
    put(&claude, &format!("{agent}.jsonl"), "{}");
    put(&claude, &format!("{agent}.meta.json"), &json!({"agentType": "Explore", "description": "unsaid"}).to_string());
    let seen = follow.until("its agent", |f| nodes(f, "agent").iter().any(|n| n["state"] == "active"));
    assert!(!seen.to_string().contains("unsaid"));

    let apart = world.ws().join("apart");
    git_in(&api, &["worktree", "add", "-q", "-b", "apart", &apart.display().to_string()]);
    let start = head(&apart);
    let seen = follow.until("the working tree", |f| nodes(f, "worktree").iter().any(|n| n["label"] == "apart"));
    let new = nodes(&seen, "worktree").into_iter().find(|n| n["label"] == "apart").unwrap().clone();
    assert!(new.get("commits").is_none_or(|c| c.as_array().unwrap().is_empty()), "{new}");
    git_in(&apart, &["commit", "-q", "--allow-empty", "-m", "made here"]);
    let seen =
        follow.until("its commit", |f| nodes(f, "worktree").iter().any(|n| n["label"] == "apart" && n["commits"][0]["subject"] == "made here"));
    let new = nodes(&seen, "worktree").into_iter().find(|n| n["label"] == "apart").unwrap().clone();
    assert_eq!(
        (new["commits"][0]["commit"].as_str().unwrap(), new["facts"]["started from"].as_str().unwrap()),
        (head(&apart).as_str(), start.as_str())
    );

    let before = tree(&api);
    std::fs::remove_dir_all(&apart).unwrap();
    follow.until("the tree that is gone", |f| nodes(f, "worktree").iter().any(|n| n["label"] == "apart" && n["state"] == "stale"));
    std::fs::remove_file(claude.join("sessions/1.json")).unwrap();
    follow.until("the session that closed", |f| nodes(f, "session").iter().any(|n| n["state"] == "done"));
    assert_eq!(tree(&api), before, "looking writes nothing in a repository");
    assert!(!world.home().join("engine").exists() && !world.home().join("lab").exists(), "nor keeps anything of its own");
}

#[test]
fn what_is_uncommitted_is_said_to_be_counted_until_it_is() {
    let world = World::new();
    let api = world.repo("api", &[]);
    put(&api, "new", "x");
    let follow = Following::start(&world, &api);
    let of = |flow: &Value, kind: &str| nodes(flow, kind)[0]["facts"]["uncommitted"].clone();
    let first = follow.until("a document", |_| true);
    assert_eq!(
        (of(&first, "worktree"), of(&first, "repository")),
        (json!("counting"), json!("counting")),
        "it is not waited for, nor taken as clean"
    );
    let next = follow.until("another", |_| true);
    assert_eq!((of(&next, "worktree"), of(&next, "repository")), (json!("1"), json!("1")));
    assert_eq!(of(&live(&world, None, &["--json", &api.display().to_string()]), "worktree"), "1", "one document alone waits for it");
}

#[test]
fn following_ends_with_whoever_started_it() {
    let world = World::new();
    let api = world.repo("api", &[]);
    let list = args(&world, &["--follow", &api.display().to_string()]).join("' '");
    let script = format!("'{}' '{list}' > '{}' & echo $!; sleep 2", env!("CARGO_BIN_EXE_forjen"), world.work().join("out").display());
    let out = Command::new("sh").args(["-c", &script]).env("FORJEN_HOME", world.home()).env("FORJEN_ISOLATED_ENGINE", world.home()).output().unwrap();
    let pid = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let alive = || Command::new("ps").args(["-p", &pid, "-o", "stat="]).output().is_ok_and(|o| o.status.success() && !o.stdout.starts_with(b"Z"));
    let end = Instant::now() + Duration::from_secs(10);
    while alive() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!alive(), "no process stays behind");
    assert!(std::fs::metadata(world.work().join("out")).unwrap().len() > 0, "it did look");
}

#[test]
fn an_organization_sees_its_own_repositories_and_counts_the_sessions_of_others() {
    let world = World::new();
    world.init("");
    let api = world.repo("api", &[("forjen.toml", "schema = 1\n[harness]\norg = \"acme\"\n")]);
    let theirs = world.repo("theirs", &[("forjen.toml", "schema = 1\n[harness]\norg = \"globex\"\n")]);
    world.fleet("[[repo]]\npath = \"../ws/api\"\n[[repo]]\npath = \"../ws/theirs\"\n[[repo]]\npath = \"../ws/gone\"\n");
    session(&world, &theirs, "busy");
    let flow = live(&world, Some("acme"), &["--json", "harness"]);
    let names: Vec<&str> = nodes(&flow, "repository").iter().map(|n| n["label"].as_str().unwrap()).collect();
    assert!(names.contains(&"api") && !names.contains(&"theirs"), "{names:?}");
    assert!(nodes(&flow, "session").is_empty());
    let unknowns = flow["unknowns"].to_string();
    assert!(
        unknowns.contains("1 repository(ies) left out")
            && !unknowns.contains("theirs")
            && !unknowns.contains("globex")
            && unknowns.contains("gone: ")
            && unknowns.contains("1 session(s)"),
        "{unknowns}"
    );
    assert!(!flow["nodes"].to_string().contains(SESSION), "another organization's session is counted, never named");

    // Nor do another organization's refs or fleet decide what is said of this one.
    git_in(&api, &["update-ref", "refs/remotes/origin/check/x", "HEAD"]);
    let root = world.work().join("globex");
    put(&root, "harness.toml", "schema = 1\norg = \"globex\"\n[flow]\ncandidate = [\"refs/remotes/origin/check/*\"]\n");
    put(&root, "fleet.toml", "schema = 1\n[[repo]]\npath = \"../ws/api\"\n[[repo]]\npath = \"../ws/secret-project\"\n");
    git_in(&root, &["init", "-q"]);
    let flow = live(&world, Some("acme"), &["--json", &api.display().to_string(), "globex"]);
    assert!(nodes(&flow, "candidate").is_empty() && !flow["unknowns"].to_string().contains("secret-project"), "{flow}");
}

#[test]
fn a_candidate_is_found_by_the_refs_the_organization_declares() {
    let world = World::new();
    let api = world.repo("api", &[]);
    git_in(&api, &["remote", "add", "origin", "https://user:secret@example.invalid/acme/api.git"]);
    git_in(&api, &["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    git_in(&api, &["switch", "-q", "-c", "work"]);
    git_in(&api, &["commit", "-q", "--allow-empty", "-m", "offered"]);
    let offered = head(&api);
    git_in(&api, &["update-ref", "refs/remotes/origin/check/work", "HEAD"]);
    let root = world.work().join("root");
    put(&root, "harness.toml", "schema = 1\norg = \"acme\"\n[flow]\nintegration = [\"develop\"]\ncandidate = [\"refs/remotes/origin/check/*\"]\n");
    put(&root, "fleet.toml", "schema = 1\n[[repo]]\npath = \"../ws/api\"\n");
    put(&api, "forjen.toml", "schema = 1\n[harness]\norg = \"acme\"\n");
    git_in(&root, &["init", "-q"]);
    let flow = live(&world, Some("acme"), &["--json", "root"]);
    let found = nodes(&flow, "candidate");
    assert_eq!((found.len(), found[0]["commit"].as_str().unwrap(), found[0]["label"].as_str().unwrap()), (1, offered.as_str(), "work"));
    assert!(!flow.to_string().contains("secret"), "a remote's credentials are not said");
    assert!(nodes(&flow, "branch").iter().any(|n| n["label"] == "origin/develop"));

    git_in(&api, &["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    let flow = live(&world, Some("acme"), &["--json", "root"]);
    assert_eq!(nodes(&flow, "candidate")[0]["state"], "done", "it is integrated once the branch holds its commit");
}

/// What git was asked while the flow of `dir` was read, one command line each, whoever started it.
fn asked_of_git(world: &World, dir: &Path) -> (Value, Vec<String>) {
    let traces = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_forjen"))
        .args(args(world, &["--json", &dir.display().to_string()]))
        .envs([("FORJEN_HOME", world.home()), ("FORJEN_ISOLATED_ENGINE", world.home())])
        .envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_SYSTEM", "/dev/null")])
        .env("GIT_TRACE2_EVENT", traces.path())
        .env_remove("FORJEN_ORG")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let started = |file: std::fs::DirEntry| {
        let text = std::fs::read_to_string(file.path()).unwrap();
        let start = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["event"] == "start").unwrap();
        start["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect::<Vec<_>>().join(" ")
    };
    let asked = std::fs::read_dir(traces.path()).unwrap().map(|f| started(f.unwrap())).collect();
    (serde_json::from_slice(&out.stdout).unwrap(), asked)
}

#[test]
fn what_git_is_asked_grows_with_the_working_trees_and_not_with_what_is_compared() {
    const TREES: usize = 6;
    let world = World::new();
    let api = world.repo("api", &[]);
    for n in 0..TREES {
        let (name, path) = (format!("t{n}"), world.ws().join(format!("t{n}")));
        git_in(&api, &["worktree", "add", "-q", "-b", &name, &path.display().to_string()]);
        put(&path, &name, &name);
        git_in(&path, &["add", "."]);
        git_in(&path, &["commit", "-q", "-m", &name]);
        put(&path, "new", "x");
    }
    git_in(&api, &["merge", "-q", "--no-ff", "-m", "one is in", "t0"]);
    let (flow, asked) = asked_of_git(&world, &api);
    let said = |n: usize, fact: &str| nodes(&flow, "worktree").iter().find(|t| t["label"] == format!("t{n}")).unwrap()["facts"][fact].clone();
    assert!(said(0, "integrated").as_str().unwrap().contains("in its history"), "{flow}");
    assert_eq!((said(1, "integrated"), said(1, "uncommitted")), (json!("not yet"), json!("1")));
    let of = |what: &str| asked.iter().filter(|a| a.contains(what)).count();
    assert_eq!((of("merge-base"), of("--all")), (0, 1), "one reading of the history answers for every pair: {asked:#?}");
    assert_eq!(of("status"), TREES + 1, "each tree is counted once");
    // Of each tree: its commits, how far ahead it is, its filters, its status and a comparison by patch (three).
    assert!(asked.len() <= 16 + 7 * (TREES + 1), "{} runs of git: {asked:#?}", asked.len());
}

#[test]
fn a_repository_cannot_make_looking_at_it_run_hang_or_fill_the_memory() {
    let world = World::new();
    let api = world.repo("api", &[(".gitattributes", "* filter=mine\n"), ("a", "one\n")]);
    let ran = world.work().join("ran");
    let program = format!("touch '{}'; cat", ran.display());
    git_in(&api, &["config", "filter.mine.clean", &program]);
    git_in(&api, &["config", "filter.mine.required", "true"]);
    put(&api, "a", "two\n");
    std::fs::create_dir_all(api.join(".rein/ship")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", api.join(".rein/ship/zero.json")).unwrap();
    assert!(Command::new("mkfifo").arg(api.join(".rein/ship/pipe.json")).status().unwrap().success());
    let start = Instant::now();
    let flow = live(&world, None, &["--json", &api.display().to_string()]);
    assert!(start.elapsed() < Duration::from_secs(10), "neither a device nor a pipe is read");
    assert!(nodes(&flow, "worktree")[0]["facts"]["uncommitted"].is_string(), "and what is uncommitted is still counted: {flow}");
    assert!(!ran.exists(), "no program of the repository ran");
}

#[test]
fn a_number_given_to_another_process_is_not_the_session_that_had_it() {
    let world = World::new();
    let api = world.repo("api", &[]);
    let claude = session(&world, &api, "busy");
    let state = || nodes(&live(&world, None, &["--json", &api.display().to_string()]), "session")[0]["state"].as_str().unwrap().to_string();
    let file = claude.join("sessions/1.json");
    let mut said: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let start = if cfg!(target_os = "linux") {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
        stat.rsplit_once(')').unwrap().1.split_whitespace().nth(19).unwrap().to_string()
    } else {
        let pid = std::process::id().to_string();
        let out = Command::new("ps").args(["-p", &pid, "-o", "lstart="]).envs([("TZ", "UTC"), ("LC_ALL", "C")]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    said["procStart"] = json!(start);
    put(&claude, "sessions/1.json", &said.to_string());
    assert_eq!(state(), "active");
    let gone = if cfg!(target_os = "linux") { "1".to_string() } else { "Thu Jan 1 00:00:00 2026".into() };
    said["procStart"] = json!(gone);
    put(&claude, "sessions/1.json", &said.to_string());
    assert_eq!(state(), "unknown");
    said["procStart"] = json!(start);
    put(&claude, "sessions/2.json", &said.to_string());
    assert_eq!(state(), "active", "a session taken up again is the process that runs, whichever file is read first");
}

#[test]
fn what_a_provider_said_reaches_the_graph_and_is_kept_once() {
    let world = World::new();
    let api = world.repo("api", &[]);
    git_in(&api, &["remote", "add", "origin", "https://example.invalid/acme/api.git"]);
    let commit = head(&api);
    let line = |kind: &str, id: &str, state: &str, environment: &str| {
        json!({"schema": 1, "source": "gitlab", "source_id": id, "kind": kind, "repository": "acme/api", "state": state, "name": id, "commit": commit, "environment": environment, "at": 1_790_000_000.0, "observed": 1_790_000_000.0}).to_string()
    };
    let file = world.work().join("said.jsonl");
    std::fs::write(&file, format!("{}\n{}\n", line("deployment", "9", "succeeded", "prod"), line("served", "prod", "observed", "prod"))).unwrap();
    let observe = || world.forjen(&world.work(), &["lab", "observe", &file.display().to_string()]);
    let first = observe();
    assert_eq!(first.code, 0, "{}", first.all());
    assert!(first.out.starts_with("2 of 2"), "{}", first.out);
    assert!(observe().out.starts_with("Nothing to do"));
    let flow = live(&world, None, &["--json", &api.display().to_string()]);
    assert_eq!((nodes(&flow, "deployment").len(), nodes(&flow, "served").len()), (1, 1));
    std::fs::write(&file, "{\"schema\":1,\"token\":\"x\"}\n").unwrap();
    assert_eq!(observe().code, 126, "what cannot be read is refused whole");
}

/// A provider's command that answers from files and reaches nothing: `gh` and `glab` as the adapters call them.
fn pretend(world: &World, name: &str, script: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let bin = world.work().join("bin");
    put(&bin, name, script);
    std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())
}

fn adapter(world: &World, name: &str, path: &str, repository: &str) -> std::process::Output {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters").join(name);
    Command::new(script).arg(repository).env("PATH", path).current_dir(world.work()).output().unwrap()
}

#[test]
fn gitlabs_answers_become_observations_forjen_keeps() {
    let world = World::new();
    let (head, squash, live) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
    let merged = json!([{"iid": 7, "sha": head, "state": "merged", "merge_commit_sha": null, "squash_commit_sha": squash, "target_branch": "develop", "updated_at": "2026-12-11T05:00:00.123-05:00", "web_url": "https://gitlab.example.invalid/acme/shop/api/-/merge_requests/7", "title": "unsaid"}]);
    let deployed = json!([{"id": 3, "sha": live, "status": "failed", "updated_at": "2026-12-11T10:00:00.000Z", "environment": {"name": "production"}, "deployable": {"web_url": "http://plain.example.invalid"}}, {"id": 2, "sha": live, "status": "success", "updated_at": "2026-12-11T09:00:00Z", "environment": {"name": "production"}, "deployable": null}]);
    let path = pretend(
        &world,
        "glab",
        &format!(
            "#!/bin/sh\ncase \"$2\" in\n projects/acme%2Fshop%2Fapi/merge_requests*) echo '{merged}' ;;\n projects/acme%2Fshop%2Fapi/deployments*) echo '{deployed}' ;;\n *releases*) echo '[]' ;;\n *) exit 1 ;;\nesac\n"
        ),
    );
    let said = adapter(&world, "gitlab-deliveries.sh", &path, "acme/shop/api");
    assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
    let lines: Vec<Value> = String::from_utf8(said.stdout.clone()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.iter().map(|l| l["state"].as_str().unwrap()).collect::<Vec<_>>(), ["merged", "failed", "succeeded"]);
    assert_eq!(
        (lines[0]["merge_commit"].as_str().unwrap(), lines[0]["at"].as_f64().unwrap()),
        (squash.as_str(), 1_796_983_200.0),
        "the zone of the instance is read"
    );
    assert!(!lines[0].to_string().contains("unsaid"), "a title is not asked for");
    std::fs::write(world.work().join("said"), &said.stdout).unwrap();
    let kept = world.forjen(&world.work(), &["lab", "observe", "said"]);
    assert!(kept.out.starts_with("3 of 3"), "{}", kept.all());
    assert!(
        !adapter(&world, "gitlab-deliveries.sh", &path, "acme/other").status.success(),
        "a project that does not answer is not a project with nothing"
    );
    assert!(!adapter(&world, "gitlab-deliveries.sh", &path, "../etc").status.success());
}

#[test]
fn githubs_answers_become_observations_forjen_keeps() {
    let world = World::new();
    let (head, merge) = ("a".repeat(40), "b".repeat(40));
    let answer = json!({"data": {"repository": {
        "pullRequests": {"nodes": [{"number": 4, "state": "MERGED", "headRefOid": head, "baseRefName": "main", "updatedAt": "2026-12-11T10:00:00Z", "url": "https://example.invalid/4", "mergeCommit": {"oid": merge}}]},
        "releases": {"nodes": [{"tagName": "v1", "isDraft": true, "publishedAt": null, "url": "https://example.invalid/v1", "tagCommit": null}]},
        "deployments": {"nodes": [{"databaseId": 1, "commitOid": head, "environment": "prod", "createdAt": "2026-12-11T10:00:00Z", "latestStatus": {"state": "INACTIVE", "createdAt": "2026-12-11T11:00:00Z", "logUrl": ""}}, {"databaseId": 2, "commitOid": merge, "environment": "prod", "createdAt": "2026-12-11T11:00:00Z", "latestStatus": null}]}}}});
    let path = pretend(&world, "gh", &format!("#!/bin/sh\necho '{answer}'\n"));
    let said = adapter(&world, "github-deliveries.sh", &path, "acme/api");
    assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
    let states: Vec<String> = String::from_utf8(said.stdout.clone())
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap()["state"].as_str().unwrap().into())
        .collect();
    assert_eq!(states, ["merged", "superseded", "pending"], "a draft is not a release, and a deployment nobody reported on is pending");
    let replaced: Value = serde_json::from_str(String::from_utf8_lossy(&said.stdout).lines().nth(1).unwrap()).unwrap();
    assert_eq!(replaced["at"], 1_796_983_200, "a deployment happened when it was made, not when it was replaced");
    std::fs::write(world.work().join("said"), &said.stdout).unwrap();
    assert!(world.forjen(&world.work(), &["lab", "observe", "said"]).out.starts_with("3 of 3"));
}

#[test]
fn following_ends_quietly_when_nobody_reads_from_the_start() {
    let world = World::new();
    let api = world.repo("api", &[]);
    let mut follow = Command::new(env!("CARGO_BIN_EXE_forjen"))
        .args(args(&world, &["--follow", &api.display().to_string()]))
        .env("FORJEN_HOME", world.home())
        .env("FORJEN_ISOLATED_ENGINE", world.home())
        .stdout(std::io::pipe().unwrap().1)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while follow.try_wait().unwrap().is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = follow.kill();
    let ended = follow.wait_with_output().unwrap();
    assert_eq!((ended.status.code(), String::from_utf8_lossy(&ended.stderr).as_ref()), (Some(0), ""));
}
