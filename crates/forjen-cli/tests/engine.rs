//! The engine through the real binary: one `forjen run` client, its supervisor process and the command,
//! as separate processes, the way a person or an agent uses them.
//!
//! Admission is off in these homes (the queue and the capacity rules are tested against a machine the
//! tests control, in the engine crate): what is exercised here is supervision, the record and cleanup.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

struct Home {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Home {
    fn new() -> Home {
        Home::with("")
    }

    fn with(extra: &str) -> Home {
        let home = Home { dir: tempfile::tempdir().unwrap() };
        fs::write(home.path().join("config.toml"), format!("[engine]\nenabled = false\n{extra}")).unwrap();
        home
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path().join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command
            .current_dir(self.path())
            .args(args)
            .env("FORJEN_HOME", self.path())
            .env("FORJEN_ISOLATED_ENGINE", self.path())
            .env_remove("FORJEN_RUN_ID");
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    fn forjen(&self, args: &[&str]) -> Ran {
        finish(self.command(args).output().unwrap())
    }

    fn start(&self, args: &[&str]) -> Child {
        self.command(args).spawn().unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let ran = self.forjen(args);
        serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{args:?} did not print JSON ({e}): {} {}", ran.out, ran.err))
    }

    fn runs(&self) -> Vec<Value> {
        self.json(&["runs", "list", "--json", "--limit", "100"])["runs"].as_array().unwrap().clone()
    }

    /// Waits until some run is in `state` and returns it. A run that ended says so before what it registered
    /// is released: it is returned once that is settled too.
    fn until(&self, state: &str) -> Value {
        let began = Instant::now();
        loop {
            if let Some(run) = self.runs().into_iter().find(|run| run["state"] == state && run["cleanup"] != "cleaning") {
                return run;
            }
            assert!(began.elapsed() < Duration::from_secs(30), "no run became {state}: {:?}", self.runs());
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn finish(output: Output) -> Ran {
    Ran {
        code: output.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn pids(file: &Path) -> Vec<i32> {
    fs::read_to_string(file).unwrap_or_default().lines().filter_map(|line| line.trim().parse().ok()).collect()
}

fn alive(pid: i32) -> bool {
    let state = Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let text = String::from_utf8_lossy(&state.stdout).trim().to_string();
    !text.is_empty() && !text.starts_with('Z')
}

fn gone_within(pids: &[i32], limit: Duration) -> bool {
    let began = Instant::now();
    while pids.iter().any(|pid| alive(*pid)) {
        if began.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

fn signal(pid: u32, name: &str) {
    assert!(Command::new("kill").args([&format!("-{name}"), &pid.to_string()]).status().unwrap().success());
}

#[test]
fn a_run_reports_its_end_and_leaves_its_record_and_its_output() {
    let home = Home::new();
    let report = home.file("report.json");
    let ran = home.forjen(&["run", "--label", "greeting", "--report", report.to_str().unwrap(), "--", "echo out; sleep 0.3; echo err >&2; exit 3"]);
    assert_eq!((ran.code, ran.out.as_str()), (3, "out\n"), "{}", ran.err);
    assert!(ran.err.contains("err\n") && ran.err.contains("forjen: failed"), "{}", ran.err);
    let written: Value = serde_json::from_str(&fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(
        (&written["schema"], &written["exit_code"], &written["run"]["state"], &written["run"]["class"]),
        (&1.into(), &3.into(), &"failed".into(), &"code".into())
    );
    let id = written["run"]["id"].as_str().unwrap();
    let detail = home.json(&["runs", "show", &id[..8], "--json"]);
    let kinds: Vec<&str> = detail["events"].as_array().unwrap().iter().map(|event| event["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["requested", "started", "finished", "failed"]);
    assert_eq!(home.forjen(&["runs", "logs", id]).out, "out\nerr\n");
    let records = home.forjen(&["runs", "logs", id, "--json"]).out;
    assert!(records.contains(r#""stream":"err","text":"err""#), "{records}");
    let explained = home.json(&["runs", "explain", id, "--json"]);
    assert!(explained["verdict"].as_str().unwrap().contains("exit 3"));
    // Several arguments are a program and its arguments, with no shell in between.
    let direct = home.forjen(&["run", "--light", "--", "printf", "%s|", "a b", "$HOME"]);
    assert_eq!((direct.code, direct.out.as_str()), (0, "a b|$HOME|"));
    assert_eq!(home.runs().len(), 2);
}

#[test]
fn a_time_limit_and_an_interrupt_stop_everything_the_command_started() {
    let home = Home::new();
    let list = home.file("pids");
    let script = format!("sleep 300 & echo $! >> {0}; (trap '' TERM; sleep 300) & echo $! >> {0}; echo $$ >> {0}; sleep 300", list.display());
    let ran = home.forjen(&["run", "--timeout", "1", "--", &script]);
    assert_eq!(ran.code, 124, "{}", ran.err);
    assert_eq!(pids(&list).len(), 3);
    assert!(gone_within(&pids(&list), Duration::from_secs(1)), "the tree is gone by the time `forjen run` returns");
    assert_eq!(home.runs()[0]["class"], "timeout");

    fs::remove_file(&list).unwrap();
    let client = home.start(&["run", "--", &script]);
    home.until("running");
    while pids(&list).len() < 3 {
        std::thread::sleep(Duration::from_millis(50));
    }
    signal(client.id(), "INT");
    let ended = ran_child(client);
    assert_eq!(ended.code, 130, "{}", ended.err);
    assert!(gone_within(&pids(&list), Duration::from_secs(1)));
    let cancelled = home.until("cancelled");
    assert_eq!((&cancelled["class"], &cancelled["cleanup"]), (&"cancellation".into(), &"cleaned".into()));
}

/// A signal to the whole process group reaches `forjen run` twice when its parent hands on what it
/// receives: that is one request to stop, and the run still ends with its report.
#[test]
fn a_request_to_stop_heard_twice_still_cancels_the_run_and_writes_its_report() {
    let home = Home::new();
    let (list, report) = (home.file("pids"), home.file("report.json"));
    let script = format!("echo $$ >> {}; sleep 300", list.display());
    let client = home.start(&["run", "--report", report.to_str().unwrap(), "--", &script]);
    home.until("running");
    while pids(&list).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    signal(client.id(), "TERM");
    signal(client.id(), "TERM");
    let ended = ran_child(client);
    assert_eq!(ended.code, 130, "{}", ended.err);
    assert!(gone_within(&pids(&list), Duration::from_secs(1)));
    let written: Value = serde_json::from_str(&fs::read_to_string(&report).expect("the report was written")).unwrap();
    assert_eq!((&written["run"]["state"], &written["run"]["class"]), (&"cancelled".into(), &"cancellation".into()), "{written}");
    assert_eq!(home.until("cancelled")["cleanup"], "cleaned");
}

/// Asked again later than an echo of the first request would come, whoever asks does not want to wait:
/// the client leaves at once, without the report, and the run is cancelled all the same.
#[test]
fn a_second_request_to_stop_after_a_while_ends_the_client_at_once() {
    let home = Home::new();
    let (list, report) = (home.file("pids"), home.file("report.json"));
    // A command that ignores the request: its cancellation takes the whole grace period.
    let script = format!("trap '' TERM INT HUP; echo $$ >> {}; while :; do sleep 1; done", list.display());
    let client = home.start(&["run", "--report", report.to_str().unwrap(), "--", &script]);
    home.until("running");
    while pids(&list).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    signal(client.id(), "TERM");
    std::thread::sleep(Duration::from_millis(1300));
    assert!(!report.exists(), "the run was still being cancelled");
    let asked = std::time::Instant::now();
    signal(client.id(), "TERM");
    // The client's own end: its output stays open for as long as the supervisor it started lives.
    let mut client = client;
    assert_eq!(client.wait().unwrap().code(), Some(130));
    assert!(asked.elapsed() < Duration::from_secs(1), "it waited {:?}", asked.elapsed());
    assert!(!report.exists(), "it left without the report");
    assert_eq!(home.until("cancelled")["cleanup"], "cleaned");
}

fn ran_child(child: Child) -> Ran {
    finish(child.wait_with_output().unwrap())
}

#[test]
fn a_client_that_is_killed_takes_its_run_with_it() {
    let home = Home::new();
    let list = home.file("pids");
    let client = home.start(&["run", "--", &format!("echo $$ >> {}; sleep 300", list.display())]);
    home.until("running");
    while pids(&list).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    signal(client.id(), "KILL");
    let _ = ran_child(client);
    // Nobody is left to ask: the supervisor notices on its own and cleans up.
    let run = home.until("cancelled");
    assert!(run["reason"].as_str().unwrap().contains("went away"), "{run}");
    assert!(gone_within(&pids(&list), Duration::from_secs(5)));
}

#[test]
fn a_supervisor_that_is_killed_leaves_a_run_that_is_closed_as_abandoned_and_cleaned() {
    let home = Home::new();
    let list = home.file("pids");
    let client = home.start(&["run", "--", &format!("echo $$ >> {}; sleep 300", list.display())]);
    home.until("running");
    while pids(&list).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    // The supervisor is the child of the client.
    let children = Command::new("pgrep").args(["-P", &client.id().to_string()]).output().unwrap();
    let supervisor: u32 = String::from_utf8_lossy(&children.stdout).lines().next().expect("the client has a supervisor").trim().parse().unwrap();
    // Give the supervisor the time to write down which processes are the run's.
    std::thread::sleep(Duration::from_millis(1500));
    signal(supervisor, "KILL");
    let ended = ran_child(client);
    assert_eq!(ended.code, 125, "the outcome of the command is unknown: {}", ended.err);
    let run = home.until("abandoned");
    assert_eq!(run["class"], "infrastructure");
    assert!(gone_within(&pids(&list), Duration::from_secs(8)), "its processes were stopped by whoever closed it: they were provably its own");
    let after = home.forjen(&["engine", "reconcile"]);
    assert!(after.out.starts_with("0 run(s) closed as abandoned"), "nothing is left to reconcile: {}", after.out);
    let detail = home.json(&["runs", "show", run["id"].as_str().unwrap(), "--json"]);
    assert!(detail["incidents"].as_array().unwrap().iter().any(|incident| incident["kind"] == "supervisor-lost"), "{detail}");
}

#[test]
fn only_failures_of_the_machine_are_tried_again() {
    let home = Home::new();
    let counter = home.file("count");
    // The first attempt cannot start its program; the second one can.
    let flaky = format!("echo x >> {0}; [ $(wc -l < {0}) -ge 2 ] || exec forjen-no-such-program", counter.display());
    let ran = home.forjen(&["run", "--retries", "2", "--", &flaky]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.err.contains("attempt 1 of 3"), "{}", ran.err);
    let runs = home.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!((&runs[0]["attempt"], &runs[0]["retry_of"], &runs[1]["class"]), (&2.into(), &runs[1]["id"], &"infrastructure".into()));

    let failing = home.forjen(&["run", "--retries", "3", "--test", "--", &format!("echo x >> {}; exit 1", home.file("tests").display())]);
    assert_eq!(failing.code, 1);
    assert_eq!(fs::read_to_string(home.file("tests")).unwrap(), "x\n", "a failing test is a verdict: it ran once");
}

#[test]
fn what_a_run_registers_is_released_when_it_ends_only_if_it_is_provably_its_own() {
    let adapter = "#!/bin/sh\n# A fake service: a file per resource, holding the token of whoever created it.\nfile=\"$STORE/$FORJEN_RESOURCE_NAME\"\ncase \"$1\" in\n  probe) [ -f \"$file\" ] || exit 3; [ \"$(cat \"$file\")\" = \"$FORJEN_RESOURCE_TOKEN\" ] ;;\n  release) rm -f \"$file\" ;;\nesac\n";
    let home = Home::new();
    let tool = home.file("adapter.sh");
    fs::write(&tool, adapter).unwrap();
    let store = home.file("service");
    fs::create_dir_all(&store).unwrap();
    let config = format!(
        "[engine]\nenabled = false\n[engine.resources.fake-db]\nprobe = ['/bin/sh', '{0}', 'probe']\nrelease = ['/bin/sh', '{0}', 'release']\n",
        tool.display()
    );
    fs::write(home.file("config.toml"), config).unwrap();
    let forjen = env!("CARGO_BIN_EXE_forjen");
    // The run creates two databases and a directory. One database it labels with its token; the other
    // carries someone else's label, as a database that was there before and merely shares the name.
    let script = format!(
        "token=$({forjen} resource register --kind fake-db --name mine --memory-mb 512) && echo \"$token\" > {store}/mine\n\
         {forjen} resource register --kind fake-db --name theirs > /dev/null && echo not-our-token > {store}/theirs\n\
         dir=$({forjen} resource tempdir) && echo data > \"$dir/file\" && echo \"$dir\" > {store}/../dir\n\
         {forjen} resource list",
        store = store.display()
    );
    let ran = home.command(&["run", "--", &script]).env("STORE", &store).output().map(finish).unwrap();
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.out.contains("held      fake-db mine") && ran.out.contains("reserved 512 MiB of memory"), "{}", ran.out);
    assert!(!store.join("mine").exists(), "its own database was removed");
    assert!(store.join("theirs").exists(), "the one it cannot prove is its own was left alone");
    let dir = PathBuf::from(fs::read_to_string(home.file("dir")).unwrap().trim());
    assert!(dir.starts_with(home.path().join("tmp")) && !dir.exists(), "its directory is gone");
    let run = &home.runs()[0];
    assert_eq!(run["cleanup"], "pending", "something is left, and the run says so");
    let all = home.json(&["resource", "list", "--all", "--json"]);
    let states: Vec<(&str, &str)> = all.as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap(), r["state"].as_str().unwrap())).collect();
    assert!(states.contains(&("mine", "released")) && states.contains(&("theirs", "pending")), "{states:?}");
    assert!(!serde_json::to_string(&all).unwrap().contains("token"), "tokens are never shown");
    // Reconciling again does not touch it either, and it stays visible.
    let again = home.command(&["engine", "reconcile"]).env("STORE", &store).output().map(finish).unwrap();
    assert!(again.out.contains("1 pending"), "{}", again.out);
    assert!(store.join("theirs").exists());
}

#[test]
fn history_moves_between_machines_and_takes_reports_of_runs_made_elsewhere() {
    let (here, there) = (Home::new(), Home::new());
    assert_eq!(here.forjen(&["run", "--label", "one", "--", "echo from-here"]).code, 0);
    assert_eq!(here.forjen(&["run", "--label", "two", "--", "exit 2"]).code, 2);
    let export = here.file("export.jsonl");
    assert_eq!(here.forjen(&["runs", "export", "--out", export.to_str().unwrap()]).code, 0);
    let first = there.forjen(&["runs", "import", export.to_str().unwrap()]);
    assert!(first.out.starts_with("imported 2 run(s)"), "{} {}", first.out, first.err);
    let second = there.forjen(&["runs", "import", export.to_str().unwrap()]);
    assert!(second.out.starts_with("imported 0 run(s); 2 were already here"), "{}", second.out);
    let imported = there.runs();
    assert_eq!(imported.iter().map(|run| run["label"].as_str().unwrap()).collect::<Vec<_>>(), ["two", "one"]);
    assert_eq!(imported[0]["id"], here.runs()[0]["id"]);
    assert_eq!((&imported[1]["log"], &imported[0]["log"]), (&"remote".into(), &"none".into()), "the output stayed on the machine that ran it");

    let report = r#"{"source":"github-actions","source_id":"99:1:build","label":"build","state":"failed","class":"infrastructure","reason":"the runner lost its connection","requested":1700000000,"ended":1700000090,"code":{"commit":"abc123"}}"#;
    let file = there.file("job.json");
    fs::write(&file, report).unwrap();
    let noted = there.forjen(&["runs", "observe", file.to_str().unwrap()]);
    assert_eq!(noted.code, 0, "{}", noted.err);
    let again = there.forjen(&["runs", "observe", file.to_str().unwrap()]);
    assert_eq!(noted.out, again.out, "the same report twice is one run");
    let observed = there.json(&["runs", "list", "--json", "--class", "infrastructure"]);
    let run = &observed["runs"][0];
    assert_eq!((&run["kind"], &run["label"], &run["code"]["commit"]), (&"observed".into(), &"build".into(), &"abc123".into()));
    assert_eq!(there.forjen(&["runs", "list", "--state", "nonsense"]).code, 126);
}

#[test]
fn secrets_printed_by_a_command_reach_neither_the_log_nor_the_ledger() {
    let home = Home::new();
    let ran = home
        .command(&["run", "--", "echo \"token is $DEPLOY_TOKEN\"; echo api_key=abcdef123456"])
        .env("DEPLOY_TOKEN", "s3cr3t-value-1234567890")
        .output()
        .map(finish)
        .unwrap();
    assert_eq!(ran.code, 0);
    let id = home.runs()[0]["id"].as_str().unwrap().to_string();
    assert_eq!(home.forjen(&["runs", "logs", &id]).out, "token is [redacted]\napi_key=[redacted]\n");
    let mut kept = Vec::new();
    let mut stack = vec![home.path().to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() { stack.push(entry.path()) } else { kept.push(entry.path()) }
        }
    }
    for file in kept {
        let bytes = fs::read(&file).unwrap_or_default();
        assert!(!String::from_utf8_lossy(&bytes).contains("s3cr3t-value"), "{} holds the secret", file.display());
    }
}

#[test]
fn an_operator_pauses_and_the_engine_tells_other_tools_what_it_holds() {
    let home = Home::new();
    let snapshot = home.json(&["engine", "snapshot"]);
    assert_eq!((&snapshot["schema"], &snapshot["ledger"]), (&1.into(), &false.into()), "a machine that never ran anything has a snapshot too");
    assert_eq!(home.json(&["engine", "reservations"]), serde_json::json!({ "schema": 1, "reserved_mb": 0, "workers": 0 }));
    assert_eq!(home.forjen(&["engine", "pause", "--minutes", "5"]).code, 0);
    let paused = home.json(&["engine", "snapshot"]);
    assert!(paused["pause"]["until"].as_f64().unwrap() > paused["captured"].as_f64().unwrap());
    let id = "0123456789abcdef0123456789abcdef";
    let first = home.json(&["engine", "operate", "resume", "--id", id, "--json"]);
    let again = home.json(&["engine", "operate", "resume", "--id", id, "--json"]);
    assert_eq!((first["state"].as_str(), &first), (Some("applied"), &again));
    assert!(home.json(&["engine", "snapshot"])["pause"].is_null());
    let refused = home.forjen(&["runs", "cancel", "abcd1234"]);
    assert_eq!(refused.code, 1, "{}", refused.err);
    assert!(refused.err.contains("not done (unknown)"), "{}", refused.err);
    let profiles = home.forjen(&["engine", "profiles"]).out;
    for name in ["light", "interactive", "heavy", "test-suite", "build", "compile", "container"] {
        assert!(profiles.contains(name), "{name} is a profile of every machine: {profiles}");
    }
}

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

#[test]
fn the_history_and_the_output_of_a_run_outlive_the_working_tree_it_ran_in() {
    let home = Home::new();
    let repo = home.file("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "chore: start"]);
    let tree = home.file("task-tree");
    git(&repo, &["worktree", "add", "-q", "-b", "task", tree.to_str().unwrap()]);
    fs::write(tree.join("a.txt"), "edited, never committed\n").unwrap();

    let ran = finish(home.command(&["run", "--label", "in-the-tree", "--", "echo proof-from-the-tree; exit 3"]).current_dir(&tree).output().unwrap());
    assert_eq!(ran.code, 3, "{}", ran.err);
    let before = home.runs().remove(0);
    assert_eq!(before["code"]["branch"], "task");
    assert_eq!(before["code"]["dirty"], true, "the state of the code is recorded even without a commit");
    assert!(before["code"]["snapshot"].as_str().is_some_and(|s| !s.is_empty()), "{before}");

    // The task ends and its working tree is deleted, branch and all.
    git(&repo, &["worktree", "remove", "--force", tree.to_str().unwrap()]);
    git(&repo, &["branch", "-D", "task"]);
    assert!(!tree.exists());

    let id = before["id"].as_str().unwrap();
    let after = home.json(&["runs", "show", id, "--json"]);
    assert_eq!((&after["run"]["state"], &after["run"]["exit_code"], &after["run"]["code"]), (&"failed".into(), &3.into(), &before["code"]));
    assert!(home.forjen(&["runs", "logs", id]).out.contains("proof-from-the-tree"));
    let by_repo = home.json(&["runs", "list", "--json", "--repo", "repo"]);
    assert_eq!(by_repo["runs"].as_array().unwrap().len(), 1, "it is still found by the repository it belonged to: {by_repo}");
    assert!(home.forjen(&["runs", "explain", id]).out.contains("exit"), "and it can still be explained");
}

#[test]
fn a_panel_that_is_not_there_changes_nothing_and_looking_creates_nothing() {
    // No panel, no service: the engine is the processes of its runs and a file. A machine that never ran
    // anything answers a snapshot without creating its ledger.
    let empty = tempfile::tempdir().unwrap();
    let look = |args: &[&str]| {
        finish(
            Command::new(env!("CARGO_BIN_EXE_forjen"))
                .args(args)
                .env("FORJEN_ISOLATED_ENGINE", empty.path())
                .current_dir(empty.path())
                .output()
                .unwrap(),
        )
    };
    let snapshot: Value = serde_json::from_str(&look(&["engine", "snapshot"]).out).unwrap();
    assert_eq!((&snapshot["ledger"], snapshot["active"].as_array().map(Vec::len)), (&false.into(), Some(0)));
    assert_eq!(fs::read_dir(empty.path()).unwrap().count(), 0, "looking at a machine writes nothing on it");

    // A panel that lost the answer to an order asks again with the same identifier and gets the same answer.
    let home = Home::new();
    let order =
        ["engine", "operate", "pause", "--id", "0123456789abcdef0123456789abcdef", "--params", r#"{"minutes":1,"reason":"maintenance"}"#, "--json"];
    let (first, again) = (home.json(&order), home.json(&order));
    assert_eq!(first["state"], "applied", "{first}");
    assert_eq!(first, again);
    assert_eq!(home.forjen(&["run", "--profile", "light", "--", "true"]).code, 0, "light work goes on with nobody watching");
}

#[test]
fn the_environment_does_not_move_the_queue() {
    let home = Home::new();
    let elsewhere = tempfile::tempdir().unwrap();
    // `FORJEN_HOME`, `HOME` and `XDG_STATE_HOME` place this user's own state. None of them is a queue.
    let ran = home
        .command(&["run", "--label", "moved", "--", "true"])
        .env("FORJEN_HOME", elsewhere.path().join("forjen-home"))
        .env("HOME", elsewhere.path().join("home"))
        .env("XDG_STATE_HOME", elsewhere.path().join("xdg"))
        .output()
        .map(finish)
        .unwrap();
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(home.runs().len(), 1, "the run is in the queue it was in before");
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0, "and nothing was created where the environment pointed");
    // A queue apart is said aloud on every run, and a snapshot says which queue answered.
    assert!(ran.err.contains("queue apart at") && ran.err.contains("FORJEN_ISOLATED_ENGINE"), "{}", ran.err);
    let snapshot = home.json(&["engine", "snapshot"]);
    assert_eq!((&snapshot["queue"]["scope"], snapshot["queue"]["dir"].as_str()), (&"isolated".into(), home.path().to_str()));
    assert!(home.forjen(&["doctor"]).out.contains("it does not see this machine's other runs"));
}

#[test]
fn a_supervisor_serves_the_queue_of_its_machine_and_no_other() {
    use std::io::Write;
    let home = Home::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let request = serde_json::json!({ "id": "0123456789abcdef0123456789abcdef", "home": elsewhere.path(), "argv": ["true"], "cwd": home.path() });
    let mut child = home.command(&["__supervise", "--queue", "whatever"]).stdin(Stdio::piped()).spawn().unwrap();
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let ran = finish(child.wait_with_output().unwrap());
    assert_eq!(ran.code, 125, "{}", ran.err);
    assert!(ran.err.contains("nothing was run"), "{}", ran.err);
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0, "no ledger appeared where the request pointed");
    assert!(home.runs().is_empty());
}

#[test]
fn a_process_learns_which_run_it_is_part_of_from_its_ancestry() {
    let home = Home::new();
    let forjen = env!("CARGO_BIN_EXE_forjen");
    // Asked from a grandchild of the command, with the environment emptied of what names the run.
    let script = format!("env -u FORJEN_RUN_ID sh -c '{forjen} runs current' > {}", home.file("inside").display());
    let ran = home.forjen(&["run", "--label", "outer", "--", &script]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let run = &home.runs()[0];
    assert_eq!(fs::read_to_string(home.file("inside")).unwrap().trim(), run["id"].as_str().unwrap());
    // From outside every run, and with a name in the environment that proves nothing: none.
    let outside = home.command(&["runs", "current"]).env("FORJEN_RUN_ID", run["id"].as_str().unwrap()).output().map(finish).unwrap();
    assert_eq!((outside.code, outside.out.as_str()), (1, ""), "{}", outside.err);
}

#[test]
fn maintenance_runs_on_its_own_and_doctor_says_when_a_schedule_stops_arriving() {
    let home = Home::new();
    assert!(home.forjen(&["doctor"]).out.contains("no periodic maintenance is scheduled"));
    let done = home.forjen(&["engine", "maintain", "--every", "300"]);
    assert_eq!(done.code, 0, "{}", done.err);
    assert!(done.out.contains("0 run(s) closed as abandoned"), "{}", done.out);
    assert_eq!(home.forjen(&["engine", "maintain", "--quiet"]).out, "", "nothing to do, nothing said");
    assert_eq!(home.json(&["engine", "maintain", "--json"])["compacted"], true);
    assert!(home.forjen(&["doctor"]).out.contains("queue maintenance ran"));
    // The same schedule, an hour without a pass.
    let ledger = rusqlite::Connection::open(home.file("ledger-v1.sqlite3")).unwrap();
    assert_eq!(ledger.execute("UPDATE meta SET value = '1000' WHERE key = 'maintained_at'", []).unwrap(), 1);
    drop(ledger);
    let doctor = home.forjen(&["doctor"]);
    assert!(doctor.out.contains("is scheduled every 300s and last ran") && doctor.code != 0, "{}", doctor.out);
}

#[test]
fn the_history_logs_and_queue_of_another_machine_are_read_and_operated_from_here() {
    let forjen = env!("CARGO_BIN_EXE_forjen");
    // The other machine: a queue of its own, with a run that already happened.
    let there = Home::new();
    assert_eq!(there.forjen(&["run", "--label", "built-there", "--", "echo built on the other machine"]).code, 0);
    let run = there.runs()[0].clone();
    let (id, origin) = (run["id"].as_str().unwrap(), run["origin"].as_str().unwrap());
    // This machine reaches it with a command it already has. Here, a shell that finds the other queue.
    let reach = |more: &str| {
        let way = format!("command = ['/usr/bin/env', 'FORJEN_ISOLATED_ENGINE={}', '/bin/sh', '-c']", there.path().display());
        Home::with(&format!("[engine.remotes.other]\n{way}\nbinary = '{forjen}'\n{more}"))
    };
    let here = reach("");
    assert!(here.runs().is_empty());

    let listed = here.json(&["runs", "list", "--json", "--remote", "other"]);
    assert_eq!(listed["runs"][0]["id"], id);
    let log = here.forjen(&["runs", "logs", id, "--remote", "other"]);
    assert!(log.out.contains("built on the other machine"), "{} {}", log.out, log.err);
    assert_eq!(here.json(&["--remote", "other", "engine", "snapshot"])["queue"]["dir"].as_str(), there.path().to_str());

    // Its finished runs are brought here once; their logs stay there.
    let brought = here.forjen(&["runs", "sync"]);
    assert!(brought.out.contains("other: 1 run(s) added"), "{} {}", brought.out, brought.err);
    assert!(here.forjen(&["runs", "sync", "other"]).out.contains("other: 0 run(s) added"));
    let mine = here.runs();
    assert_eq!((mine.len(), &mine[0]["id"], &mine[0]["log"]), (1, &run["id"], &"remote".into()));
    let lost = here.forjen(&["runs", "logs", id]);
    assert_eq!(lost.code, 1);
    assert!(lost.err.contains("is on the machine that ran it") && lost.err.contains("--remote MACHINE"), "{}", lost.err);
    // A queue that knows which machine gives itself that name goes and reads it there.
    let knowing = reach(&format!("origin = '{origin}'\n"));
    assert!(knowing.forjen(&["runs", "sync"]).out.contains("1 run(s) added"));
    assert!(knowing.forjen(&["runs", "logs", id]).out.contains("built on the other machine"));

    // An operator here stops a run there: the order is written in that machine's ledger.
    let mut long = there.start(&["run", "--label", "long", "--", "sleep 60"]);
    let going = there.until("running");
    let stopped = here.forjen(&["runs", "cancel", going["id"].as_str().unwrap(), "--remote", "other"]);
    assert!(stopped.out.contains("applied: cancel"), "{} {}", stopped.out, stopped.err);
    assert_eq!(long.wait().unwrap().code(), Some(143));

    // What is about the machine a command is typed on does not travel, and a machine nobody named is said.
    let refused = here.forjen(&["--remote", "other", "run", "--", "true"]);
    assert!(refused.code != 0 && refused.err.contains("only works where it is typed"), "{}", refused.err);
    assert!(there.runs().iter().all(|run| run["label"] != "true"));
    let unknown = here.forjen(&["runs", "list", "--remote", "elsewhere"]);
    assert!(unknown.code != 0 && unknown.err.contains("this queue knows other"), "{}", unknown.err);
    assert!(Home::new().forjen(&["runs", "sync"]).err.contains("declares none"));
}

/// Two pipes nobody reads any more: whatever is written to them fails from the first byte.
fn nobody() -> (Stdio, Stdio) {
    let end = || Stdio::from(std::io::pipe().unwrap().1);
    (end(), end())
}

#[test]
fn a_reader_who_leaves_ends_the_command_quietly_and_changes_nothing_it_does() {
    let home = Home::new();
    assert_eq!(home.forjen(&["run", "--label", "first", "--", "echo", "said"]).code, 0);
    let id = home.runs()[0]["id"].as_str().unwrap().to_string();
    let unread = |args: &[&str]| {
        let (out, err) = nobody();
        let status = home.command(args).stdout(out).stderr(err).status().unwrap();
        // An abort has no exit code, only its signal.
        status.code().unwrap_or_else(|| panic!("{args:?} was killed: {status}"))
    };
    for args in [
        &["runs", "list"][..],
        &["runs", "list", "--json"],
        &["runs", "show", &id],
        &["runs", "logs", &id],
        &["runs", "logs", &id, "--follow"],
        &["runs", "logs", &id, "--tail", "10"],
        &["runs", "export"],
        &["engine", "status"],
        &["explain"],
        &["--help"],
    ] {
        assert_eq!(unread(args), 0, "{args:?}");
    }
    // The code stays the one the command would have had, whoever listens.
    assert_eq!(unread(&["runs", "show", "ffffffff"]), home.forjen(&["runs", "show", "ffffffff"]).code);
    // What changes state is not cut halfway: the file is whole and the queue is paused.
    let exported = home.file("exported.jsonl");
    assert_eq!(unread(&["runs", "export", "--out", exported.to_str().unwrap()]), 0);
    assert!(fs::read_to_string(&exported).unwrap().ends_with("}\n"));
    assert_eq!(unread(&["engine", "pause"]), 0);
    assert!(home.forjen(&["engine", "status"]).out.contains("paused"));
    assert_eq!(unread(&["engine", "resume"]), 0);
}

#[test]
fn a_run_nobody_reads_is_supervised_to_its_end_and_its_command_has_the_usual_pipes() {
    let home = Home::new();
    let (out, err) = nobody();
    // The command says more than a pipe holds, writes a file at its end, and what it starts in turn
    // still dies of a closed pipe as programs expect to (141 is SIGPIPE).
    let script = "i=0; while [ $i -lt 3000 ]; do echo a line of output that somebody might have read; i=$((i+1)); done; \
                  bash -c 'yes | head -1 >/dev/null; echo ${PIPESTATUS[0]}' > pipes; echo done > finished; exit 7";
    let status = home.command(&["run", "--label", "unread", "--", "sh", "-c", script]).stdout(out).stderr(err).status().unwrap();
    assert_eq!(status.code(), Some(7), "{status}");
    assert_eq!(fs::read_to_string(home.file("finished")).unwrap(), "done\n");
    assert_eq!(fs::read_to_string(home.file("pipes")).unwrap(), "141\n");
    let run = home.runs().into_iter().find(|run| run["label"] == "unread").unwrap();
    assert_eq!((run["state"].as_str(), run["exit_code"].as_i64()), (Some("failed"), Some(7)), "{run}");
    assert_eq!(home.forjen(&["runs", "logs", run["id"].as_str().unwrap()]).out.lines().count(), 3000);
}

#[test]
fn a_log_that_could_not_be_printed_whole_is_not_taken_for_one_that_was() {
    let home = Home::new();
    let script = "i=0; while [ $i -lt 20000 ]; do echo a line of output that fills whatever is between; i=$((i+1)); done";
    assert_eq!(home.forjen(&["run", "--label", "long", "--", "sh", "-c", script]).code, 0);
    let id = home.runs()[0]["id"].as_str().unwrap().to_string();
    for args in [&["runs", "logs", &id][..], &["runs", "logs", &id, "--json", "--tail", "9000000"]] {
        // The reader is there and slow, and its end does not wait: a write fails, and not because it left.
        let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
        writer.set_nonblocking(true).unwrap();
        let ran = finish(home.command(args).stdout(std::os::fd::OwnedFd::from(writer)).output().unwrap());
        assert_eq!(ran.code, 126, "{args:?}: {}", ran.err);
        assert!(ran.err.contains("could not be printed whole"), "{}", ran.err);
        drop(reader);
    }
}
