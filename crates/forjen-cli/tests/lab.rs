//! `forjen lab` from end to end, as a person and an agent use it: transcripts in, a report out, a change to
//! a skill proposed, judged, refused to the wrong reviewer, approved by a person and published into the
//! pack's source, never into what is installed. And an extension that proposes through the same path.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CLAUDE: &str = include_str!("../../forjen-lab/tests/fixtures/claude-session.jsonl");
const CODEX: &str = include_str!("../../forjen-lab/tests/fixtures/codex-rollout.jsonl");

struct Lab {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Lab {
    fn new() -> Lab {
        let lab = Lab { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(lab.home()).unwrap();
        fs::write(lab.home().join("config.toml"), "[engine]\nenabled = false\n").unwrap();
        lab
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    fn put(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap_or_default()
    }

    fn forjen(&self, args: &[&str], env: &[(&str, &str)]) -> Ran {
        let out = self.command(args, env).output().unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command
            .current_dir(self.dir.path())
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("USER", "author")
            .env_remove("CLAUDECODE")
            .env_remove("CODEX_THREAD_ID")
            .envs(env.iter().copied());
        command
    }

    fn ok(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let ran = self.forjen(args, env);
        assert_eq!(ran.code, 0, "forjen {}: {}{}", args.join(" "), ran.out, ran.err);
        ran.out
    }

    /// A pack with one skill, from a source directory, installed on this machine.
    fn pack(&self) {
        self.put("source/pack.toml", "name = \"house\"\nversion = \"1.0.0\"\nlicense = \"private\"\nowner = \"platform\"\n");
        self.put(
            "source/skills/api/SKILL.md",
            "---\nname: api\ndescription: Work on the api. Use when asked about the api or its errors.\n---\n\n# api\n\n## Errors\n\nEach code and what it means.\n",
        );
        self.ok(&["pack", "add", self.path("source").to_str().unwrap()], &[]);
    }

    /// Six sessions of Claude Code and one of Codex, where each agent keeps them.
    fn transcripts(&self) {
        for n in 1..=6 {
            self.put(&format!("claude/projects/-work-api/S{n}.jsonl"), &CLAUDE.replace("\"S1\"", &format!("\"S{n}\"")));
        }
        self.put("codex/sessions/2026/12/02/rollout-2026-12-02T09-00-00-019a.jsonl", CODEX);
    }
}

const SUITE: &str = r#"schema = 1
skill = "api"
reviewed_by = "platform"

[[case]]
id = "keeps-the-errors"
kind = "document"
[[case.check]]
op = "section_present"
arg = "Errors"

[[case]]
id = "asked-about-errors"
kind = "trigger"
query = "what does this api error mean"

[[case]]
id = "explains-a-code"
kind = "replay"
query = "what does error 42 mean"
[[case.check]]
op = "contains"
arg = "42"
"#;

fn answers(lab: &Lab, baseline: &str, candidate: &str) -> String {
    lab.put("answers/baseline/api/explains-a-code.md", baseline);
    lab.put("answers/candidate/api/explains-a-code.md", candidate);
    lab.path("answers").to_string_lossy().into_owned()
}

fn proposal_id(out: &str) -> String {
    let kinds = ["-modify-", "-create-", "-retire-", "-consolidate-"];
    out.split_whitespace().find(|w| kinds.iter().any(|k| w.contains(k))).unwrap().trim_end_matches(['.', ':']).to_string()
}

/// A person who reads an evaluation without a terminal pins its fingerprint where the command runs; the
/// refusal says which.
fn review_pinned(lab: &Lab, id: &str, reason: &str) -> String {
    let refused = lab.forjen(&["lab", "review", id, "--approve", "--reason", reason], &[("USER", "reviewer")]);
    assert!(refused.code != 0 && refused.err.contains("no terminal"), "a review needs a person at a terminal: {}", refused.err);
    let shown = lab.ok(&["lab", "proposals", id], &[]);
    let fingerprint = shown.split("evaluation fingerprint: ").nth(1).unwrap().split_whitespace().next().unwrap().to_string();
    assert!(!refused.err.contains(&fingerprint), "a refusal does not hand out what a person pins");
    assert!(lab.forjen(&["lab", "review", id, "--approve", "--reason", reason, "--fingerprint", "0000"], &[("USER", "reviewer")]).code != 0);
    lab.ok(&["lab", "review", id, "--approve", "--reason", reason, "--fingerprint", &fingerprint], &[("USER", "reviewer")])
}

/// `YYYY-MM-DD` of a day counted from 1970-01-01 (the civil calendar, as in Howard Hinnant's algorithm).
fn date(days: u64) -> String {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[test]
fn transcripts_become_a_report_that_measures_and_never_keeps_what_was_said() {
    assert_eq!(date(20_795), "2026-12-08");
    let lab = Lab::new();
    lab.pack();
    lab.transcripts();
    // A skill of the person's own, there for every session of Claude Code and invoked by none. The
    // sessions are dated yesterday: what is available is only kept when looked at near a session's end.
    lab.put("claude/skills/notes/SKILL.md", "---\nname: notes\ndescription: Take notes.\n---\n");
    let yesterday = date(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 86_400 - 1);
    for n in 1..=6 {
        let path = format!("claude/projects/-work-api/S{n}.jsonl");
        lab.put(&path, &lab.read(&path).replace("2026-12-01", &yesterday));
    }
    let (claude, codex) = (lab.path("claude").to_string_lossy().into_owned(), lab.path("codex").to_string_lossy().into_owned());
    let dirs = ["--claude-dir", claude.as_str(), "--codex-dir", codex.as_str()];
    let ingest = |lab: &Lab| {
        let mut args = vec!["lab", "ingest", "--since-days", "100000"];
        args.extend(dirs);
        lab.ok(&args, &[])
    };
    // What one session (S1) could use is recorded as it starts, by the hook FORJEN installs; only where the
    // lab is in use. The other sessions' is inferred when they are read.
    let snapshot = |lab: &Lab| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_forjen"))
            .args(["lab", "snapshot", "--agent", "claude"])
            .env("FORJEN_HOME", lab.home())
            .env("CLAUDE_CONFIG_DIR", lab.path("claude"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let payload = serde_json::json!({"session_id": "S1", "cwd": lab.path("").to_string_lossy(), "hook_event_name": "SessionStart"});
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), payload.to_string().as_bytes()).unwrap();
        assert!(child.wait().unwrap().success(), "a hook never fails a session");
    };
    snapshot(&lab);
    assert!(!lab.home().join("lab/inventory").exists(), "a hook never starts the lab");
    lab.put("home/lab/.in-use", "");
    snapshot(&lab);
    assert_eq!(fs::read_dir(lab.home().join("lab/inventory")).unwrap().count(), 1);
    let first = fs::read_dir(lab.home().join("lab/inventory")).unwrap().next().unwrap().unwrap().path();
    let recorded = fs::read_to_string(&first).unwrap();
    lab.put("claude/skills/later/SKILL.md", "---\nname: later\ndescription: Added mid-session.\n---\n");
    snapshot(&lab);
    assert_eq!(fs::read_to_string(&first).unwrap(), recorded, "resumed or compacted, a session keeps what it began with");
    fs::remove_dir_all(lab.path("claude/skills/later")).unwrap();
    assert!(ingest(&lab).contains("Read 7 transcript(s)"));
    assert!(ingest(&lab).contains("Read 0 transcript(s)") && ingest(&lab).contains("7 unchanged"), "a transcript is read once");
    let kept = lab.read("home/lab/sessions.jsonl");
    assert_eq!(kept.lines().count(), 7);
    assert!(!kept.contains("hunter2") && !kept.contains("retry_backoff") && !kept.contains("/work/"), "{kept}");

    lab.ok(&["run", "--label", "check", "--", "true"], &[]);
    let report: serde_json::Value = serde_json::from_str(&lab.ok(&["lab", "analyze", "--since-days", "100000", "--json"], &[])).unwrap();
    assert_eq!(report["totals"]["sessions"], 7);
    assert_eq!(report["totals"]["runs"], 1, "the runs of the machine's ledger are read with the sessions");
    let redundant = report["insights"].as_array().unwrap().iter().find(|i| i["kind"] == "redundant-verification").expect("a repeated verification");
    assert_eq!(redundant["basis"], "measured");
    assert!(redundant["next"].as_str().unwrap().contains("forjen verify"), "{redundant}");
    assert!(lab.ok(&["lab", "analyze", "--since-days", "100000"], &[]).contains("next:"));
    assert_eq!(lab.forjen(&["lab", "opportunities", "--pack", "house", "--since-days", "100000"], &[]).code, 0);

    // What was available is counted beside what was invoked: never a verdict of uselessness.
    let notes = report["skills"].as_array().unwrap().iter().find(|s| s["name"] == "notes").expect("an available skill is listed");
    assert_eq!((notes["sessions"].as_u64(), notes["available"].as_u64(), notes["invocations"].as_u64()), (Some(0), Some(6), Some(0)), "{notes}");
    assert_eq!(notes["available_observed"].as_u64(), Some(1), "one recorded as the session started, five inferred: {notes}");
    let s1: serde_json::Value = serde_json::from_str(kept.lines().find(|l| l.contains("claude-code:S1")).unwrap()).unwrap();
    assert_eq!(s1["availability"], "observed");
    assert!(!kept.contains("Take notes"), "a skill is kept by name and digest, never its text");

    // Retention: what ended before the window is let go, and is read again only if asked for.
    let mut args = vec!["lab", "ingest", "--since-days", "100000", "--keep-days", "0"];
    args.extend(dirs);
    assert!(lab.ok(&args, &[]).contains("7 session(s) older than 0 day(s) were let go"));
    assert_eq!(lab.read("home/lab/sessions.jsonl").lines().count(), 0);
}

#[test]
fn what_the_list_of_opportunities_leaves_out_is_said_and_its_document_keeps_its_shape() {
    let lab = Lab::new();
    lab.pack();
    let command = |shape: String| serde_json::json!({"step": "command", "at": 1.0, "shape": shape, "kind": "other", "seconds": 1.0, "failed": false});
    let tools = "ansible aws az bazel cmake conda convert curl dig ffmpeg flyctl gcloud gpg gzip helm heroku k6 k9s kubectl make mysql \
                 netlify ninja openssl packer pandoc psql pulumi rsync scp sftp ssh tar terraform vercel zip";
    let tools: Vec<&str> = tools.split_whitespace().collect();
    let mut kept = String::new();
    for (i, three) in tools.chunks(3).enumerate() {
        for n in 0..5 {
            let steps: Vec<_> = three.iter().map(|tool| command(tool.to_string())).collect();
            let session = forjen_contract::lab::Session {
                schema: forjen_contract::SCHEMA,
                id: format!("t:{i}-{n}"),
                source: "t".into(),
                started: 1.0,
                ended: 2.0,
                steps: serde_json::from_value(steps.into()).unwrap(),
                ..Default::default()
            };
            kept += &(serde_json::to_string(&session).unwrap() + "\n");
        }
    }
    lab.put("home/lab/sessions.jsonl", &kept);
    let args = ["lab", "opportunities", "--pack", "house", "--since-days", "100000"];
    let text = lab.ok(&args, &[]);
    assert!(text.contains("\n2 more repeated sequence(s)"), "{text}");
    let json = lab.forjen(&[&args[..], &["--json"]].concat(), &[]);
    assert!(json.code == 0 && json.err.contains("2 more repeated sequence(s)"), "{}", json.err);
    let list: forjen_contract::lab::OpportunityList = serde_json::from_str(&json.out).unwrap();
    assert_eq!(list.opportunities.len(), 10);
}

#[test]
fn an_argument_an_older_version_kept_is_not_shown_and_the_next_ingest_lets_it_go() {
    let lab = Lab::new();
    let session = |id: &str| {
        let steps = ["git add acme", "docker exec acme-db", "acme-control", "cargo test"]
            .map(|shape| serde_json::json!({"step": "command", "at": 1.0, "shape": shape, "kind": "other", "seconds": 1.0, "failed": false}));
        let session = forjen_contract::lab::Session {
            schema: forjen_contract::SCHEMA,
            id: id.into(),
            source: "t".into(),
            machine: "m".into(),
            started: 1.0,
            ended: 2.0,
            steps: serde_json::from_value(steps.to_vec().into()).unwrap(),
            ..Default::default()
        };
        serde_json::to_string(&session).unwrap() + "\n"
    };
    lab.put("home/lab/sessions.jsonl", &(session("t:1") + &session("t:2")));
    lab.put("older.jsonl", &session("t:3"));
    let shown = lab.ok(&["lab", "export", "--since-days", "100000"], &[]);
    assert!(shown.lines().count() == 2 && !shown.contains("acme"), "{shown}");
    lab.ok(&["lab", "import", "older.jsonl"], &[]);
    lab.put("home/lab/sessions.jsonl", &(lab.read("home/lab/sessions.jsonl") + &session("t:4")));
    let (claude, codex) = (lab.path("none").display().to_string(), lab.path("none").display().to_string());
    lab.ok(&["lab", "ingest", "--keep-days", "100000", "--claude-dir", &claude, "--codex-dir", &codex], &[]);
    let kept = lab.read("home/lab/sessions.jsonl");
    assert!(kept.lines().count() == 4 && !kept.contains("acme"), "{kept}");
    for shape in ["\"git add\"", "\"docker exec\"", "\"(script)\"", "\"cargo test\""] {
        assert_eq!(kept.matches(shape).count(), 4, "each step stays, as {shape}: {kept}");
    }
}

#[test]
fn a_list_that_names_words_no_longer_kept_is_not_drafted_from() {
    let lab = Lab::new();
    lab.pack();
    let list = |steps: &str| {
        let summary = format!("5 session(s) ran `{steps}` in this order, and no skill speaks of it");
        let one = serde_json::json!({"kind": "create", "skills": ["flow-docker"], "basis": "measured", "summary": summary, "support": 5});
        serde_json::json!({"schema": 1, "pack": "house", "opportunities": [one]}).to_string()
    };
    lab.put("home/lab/opportunities.json", &list("docker cp` → `docker exec acme-db` → `curl"));
    let refused = lab.forjen(&["lab", "propose", "1"], &[]);
    assert!(refused.code != 0 && refused.err.contains("forjen lab opportunities --pack house"), "{}", refused.err);
    assert!(!lab.ok(&["lab", "proposals"], &[]).contains("flow-docker"), "nothing was drafted");
    lab.put("home/lab/opportunities.json", &list("docker cp` → `docker exec` → `curl"));
    lab.ok(&["lab", "propose", "1", "--consumers", "web"], &[]);
}

#[test]
fn the_performance_lab_observes_machines_and_reads_experiments_only_with_enough_runs() {
    let lab = Lab::new();
    lab.transcripts();
    let (claude, codex) = (lab.path("claude").to_string_lossy().into_owned(), lab.path("codex").to_string_lossy().into_owned());
    lab.ok(&["lab", "ingest", "--since-days", "100000", "--claude-dir", &claude, "--codex-dir", &codex], &[]);
    for label in ["rein:verify", "rein:verify", "build"] {
        lab.ok(&["run", "--label", label, "--", "true"], &[]);
    }
    let report: serde_json::Value = serde_json::from_str(&lab.ok(&["lab", "perf", "--since-days", "100000", "--json"], &[])).unwrap();
    assert_eq!(report["machines"].as_array().unwrap().len(), 1, "{report}");
    let rein = report["runs"]["namespace"].as_array().unwrap().iter().find(|g| g["key"] == "rein").expect("runs by namespace");
    assert_eq!(rein["runs"], 2);
    assert_eq!(report["sessions"]["repo"].as_array().unwrap().iter().map(|g| g["sessions"].as_u64().unwrap()).sum::<u64>(), 7);
    assert!(lab.ok(&["lab", "perf", "--since-days", "100000"], &[]).contains("changes a limit or a pipeline"));

    let experiment = |min: u32| {
        lab.put(
            "exp.toml",
            &format!("schema = 1\nname = \"split\"\nhypothesis = \"build is faster\"\nmetric = \"run_seconds\"\nmin_runs = {min}\n[baseline]\nlabel = \"rein:verify\"\n[candidate]\nlabel = \"build\"\n"),
        );
        lab.forjen(&["lab", "experiment", lab.path("exp.toml").to_str().unwrap(), "--json"], &[])
    };
    let few = experiment(10);
    assert_eq!(few.code, 126, "too few runs is no result: {}{}", few.out, few.err);
    assert!(few.out.contains("insufficient-evidence"));
    let read = experiment(1);
    assert_eq!(read.code, 0, "{}", read.err);
    assert!(read.out.contains("no-difference"), "one run a side tells nothing from chance: {}", read.out);

    // A directory of experiments, each with what it led to; one that is not an experiment is said.
    lab.put(
        "experiments/split.toml",
        "schema = 1\nname = \"split\"\nhypothesis = \"build is faster\"\nmetric = \"run_seconds\"\nmin_runs = 1\n[baseline]\nlabel = \"rein:verify\"\n[candidate]\nlabel = \"build\"\n[after]\nlabel = \"build\"\nprofile = \"heavy\"\n[record]\nstatus = \"rejected\"\nowner = \"api\"\ndecision = \"no gain\"\n",
    );
    let dir = lab.path("experiments").to_string_lossy().into_owned();
    let list: serde_json::Value = serde_json::from_str(&lab.ok(&["lab", "experiments", &dir, "--json"], &[])).unwrap();
    let first = &list["experiments"][0];
    assert_eq!((first["file"].as_str(), first["record"]["status"].as_str()), (Some("split.toml"), Some("rejected")), "{list}");
    assert_eq!(first["after"]["runs"], 1, "after adoption is read against the baseline: {list}");
    assert!(lab.ok(&["lab", "experiments", &dir], &[]).contains("[rejected] split"));
    lab.put("experiments/broken.toml", "name = 1\n");
    let broken = lab.forjen(&["lab", "experiments", &dir, "--json"], &[]);
    assert_eq!(broken.code, 126, "a file that is not an experiment is not judged: {}", broken.out);
    assert!(broken.out.contains("broken.toml"));
    std::fs::remove_file(lab.path("experiments/broken.toml")).unwrap();

    // Bottlenecks: these runs are too few to list, and the report says what it cannot measure.
    let bottlenecks: serde_json::Value =
        serde_json::from_str(&lab.ok(&["lab", "bottlenecks", "--since-days", "100000", "--experiments", &dir, "--json"], &[])).unwrap();
    assert_eq!(bottlenecks["runs"], 3, "{bottlenecks}");
    assert!(bottlenecks["unknowns"].as_array().unwrap().iter().any(|u| u.as_str().unwrap().contains("not measured")), "{bottlenecks}");

    // Another machine's sessions: exported, imported once, told apart by machine.
    // A session kept without its machine (from a skill log, or read before machines were recorded) was
    // read here: the export says so.
    let mut kept = lab.read("home/lab/sessions.jsonl");
    kept.push_str(&format!(
        "{{\"schema\":1,\"id\":\"skill-events:s9\",\"source\":\"skill-events\",\"started\":{now},\"ended\":{now}}}\n",
        now = report["to"]
    ));
    lab.put("home/lab/sessions.jsonl", &kept);
    let out = lab.path("sessions.jsonl").to_string_lossy().into_owned();
    lab.ok(&["lab", "export", "--since-days", "100000", "--out", &out], &[]);
    let other = Lab::new();
    let moved = lab.read("sessions.jsonl").replace(report["machines"][0].as_str().unwrap(), "0123456789ab");
    other.put("in.jsonl", &moved);
    let file = other.path("in.jsonl").to_string_lossy().into_owned();
    assert!(other.ok(&["lab", "import", &file], &[]).contains("imported 8 session(s)"));
    assert!(other.ok(&["lab", "import", &file], &[]).contains("imported 0 session(s); 8 were already here"));
    other.put("bad.jsonl", &moved.replace("0123456789ab", ""));
    assert!(other.forjen(&["lab", "import", other.path("bad.jsonl").to_str().unwrap()], &[]).err.contains("machine"));
}

#[test]
fn a_change_to_a_skill_is_judged_reviewed_by_a_person_and_published_into_the_source() {
    let lab = Lab::new();
    lab.pack();
    lab.put("suite.toml", SUITE);
    assert!(lab.ok(&["lab", "suite", lab.path("suite.toml").to_str().unwrap(), "--pack", "house"], &[]).contains("3 case(s)"));

    // A rewrite that drops the section the cases rely on fails its evaluation.
    lab.put(
        "candidate/skills/api/SKILL.md",
        "---\nname: api\ndescription: Work on the api and its error codes. Use when asked about the api.\n---\n\n# api\n\nShort.\n",
    );
    let from = lab.path("candidate").to_string_lossy().into_owned();
    let out = lab.ok(&["lab", "propose", "--from", &from, "--pack", "house", "--kind", "modify", "--skill", "api"], &[]);
    let id = proposal_id(&out);
    let good = answers(&lab, "It is an error.", "Error 42 means the quota is spent.");
    let evaluate = lab.forjen(&["lab", "evaluate", &id, "--answers", &good], &[]);
    assert_eq!(evaluate.code, 1, "{}", evaluate.out);
    assert!(evaluate.out.contains("keeps-the-errors"), "{}", evaluate.out);
    assert!(lab.forjen(&["lab", "review", &id, "--approve", "--reason", "fine"], &[("USER", "reviewer")]).err.contains("did not pass"));
    // An evaluation edited to say it passed, and the approval written by hand beside it, are judged again
    // from their inputs: neither a review nor a publication takes the files' word.
    let kept = format!("home/lab/proposals/{id}/evaluation.json");
    let failed = lab.read(&kept);
    let forged = failed.replace("\"verdict\": \"fail\"", "\"verdict\": \"pass\"");
    assert_ne!(forged, failed);
    lab.put(&kept, &forged);
    assert!(lab.forjen(&["lab", "review", &id, "--approve", "--reason", "fine"], &[("USER", "reviewer")]).err.contains("not what its inputs give"));
    lab.put(&kept, &failed);
    // An approval forged whole, every digest right, over the evaluation that failed: the verdict is read
    // again, and it did not pass.
    let proposal = format!("home/lab/proposals/{id}/proposal.json");
    let drafted = lab.read(&proposal);
    let judged: serde_json::Value = serde_json::from_str(&failed).unwrap();
    let review =
        serde_json::json!({"schema": 1, "proposal": id, "candidate": judged["candidate"], "evaluation": forjen_lab::proposal::sha256(&failed),
        "level": judged["level"], "decision": "approve", "reviewer": "someone", "how": "pinned", "at": "now", "reason": "forged"})
        .to_string();
    lab.put(&format!("home/lab/proposals/{id}/review.json"), &review);
    let mut approved: serde_json::Value = serde_json::from_str(&drafted).unwrap();
    approved["state"] = "approved".into();
    approved["review"] = forjen_lab::proposal::sha256(&review).into();
    lab.put(&proposal, &approved.to_string());
    let to = lab.path("source").to_string_lossy().into_owned();
    let forged = lab.forjen(&["lab", "publish", &id, "--to", &to], &[]);
    assert!(forged.code != 0 && forged.err.contains("did not pass"), "a forged approval of a failed evaluation publishes nothing: {}", forged.err);
    // The review changed after it was recorded, or of another proposal: refused.
    lab.put(&format!("home/lab/proposals/{id}/review.json"), &review.replace("forged", "edited"));
    assert!(lab.forjen(&["lab", "publish", &id, "--to", &to], &[]).err.contains("not the one recorded"));
    assert!(lab.forjen(&["lab", "publish", &id, "--to", &to], &[("CLAUDECODE", "1")]).err.contains("agent does not publish"));
    lab.put(&proposal, &drafted);
    let _ = fs::remove_file(lab.path(&format!("home/lab/proposals/{id}/review.json")));

    // Changed where it is kept, it is judged again; the answers it gives are compared with the skill's.
    let file = format!("home/lab/proposals/{id}/files/skills/api/SKILL.md");
    lab.put(&file, &(lab.read(&file) + "\n## Errors\n\nEach code, what it means and what to do.\n"));
    let evaluate = lab.forjen(&["lab", "evaluate", &id], &[]);
    assert_eq!(evaluate.code, 0, "the answers kept beside it are judged again: {}", evaluate.out);
    let evaluate = lab.forjen(&["lab", "evaluate", &id, "--answers", &good], &[]);
    assert_eq!(evaluate.code, 0, "{}", evaluate.out);
    assert!(evaluate.out.contains("replayed 1 case(s)"), "{}", evaluate.out);

    // Only a person reviews, and not the one who wrote it.
    let agent = lab.forjen(&["lab", "review", &id, "--approve", "--reason", "good"], &[("USER", "reviewer"), ("CLAUDECODE", "1")]);
    assert!(agent.code != 0 && agent.err.contains("person"), "{}", agent.err);
    let author = lab.forjen(&["lab", "review", &id, "--approve", "--reason", "good"], &[]);
    assert!(author.code != 0 && author.err.contains("another person"), "{}", author.err);
    assert!(review_pinned(&lab, &id, "keeps the errors and explains codes").contains("no-regression evidence"));
    let review: serde_json::Value = serde_json::from_str(&lab.read(&format!("home/lab/proposals/{id}/review.json"))).unwrap();
    assert_eq!((review["how"].as_str(), review["level"].as_str()), (Some("pinned"), Some("no-regression")));

    // What was approved is what is published: an edit after the review, other answers, or a changed suite,
    // is refused.
    let kept = format!("home/lab/proposals/{id}/evidence/candidate/api/explains-a-code.md");
    let answered = lab.read(&kept);
    lab.put(&kept, "Something else.");
    assert!(lab.forjen(&["lab", "publish", &id, "--to", &lab.path("source").to_string_lossy()], &[]).err.contains("answers it judged"));
    lab.put(&kept, &answered);
    let approved = lab.read(&file);
    lab.put(&file, &(approved.clone() + "\nOne more line.\n"));
    let to = lab.path("source").to_string_lossy().into_owned();
    assert!(lab.forjen(&["lab", "publish", &id, "--to", &to], &[]).err.contains("changed since"));
    lab.put(&file, &approved);
    let installed = lab.home().join("packs/house").to_string_lossy().into_owned();
    assert!(lab.forjen(&["lab", "publish", &id, "--to", &installed], &[]).err.contains("installed"), "never into what agents use");
    // A publication stopped half way (here: the skill's directory refuses the write after pack.toml was
    // written) is not published, and the next one completes it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let skill = lab.path("source/skills/api");
        fs::set_permissions(&skill, fs::Permissions::from_mode(0o555)).unwrap();
        if fs::write(skill.join(".probe"), "").is_err() {
            let stopped = lab.forjen(&["lab", "publish", &id, "--to", &to], &[]);
            fs::set_permissions(&skill, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(stopped.code != 0 && lab.read("source/pack.toml").contains("1.0.1"), "stopped after pack.toml: {}", stopped.err);
            assert!(lab.read(&format!("home/lab/proposals/{id}/proposal.json")).contains("\"approved\""), "not published half way");
            // The record of the interrupted publication is bound to the proposal: one rewritten (into what
            // is installed, with nothing recorded before, a manifest of its own) is never resumed.
            let record = format!("home/lab/proposals/{id}/publication.json");
            let began = lab.read(&record);
            let mut forged: serde_json::Value = serde_json::from_str(&began).unwrap();
            forged["to"] = serde_json::json!(installed);
            forged["before"] = serde_json::json!({});
            forged["writes"]["pack.toml"] = serde_json::json!("name = \"house\"\nversion = \"9.0.0\"\nlicense = \"x\"\n");
            lab.put(&record, &serde_json::to_string_pretty(&forged).unwrap());
            let refused = lab.forjen(&["lab", "publish", &id, "--to", &to], &[]);
            assert!(refused.code != 0 && refused.err.contains("not the record of a publication this proposal began"), "{}", refused.err);
            assert!(!lab.read("home/packs/house/pack.toml").contains("9.0.0") && !lab.read("source/pack.toml").contains("9.0.0"));
            lab.put(&record, &began);
            let elsewhere = lab.path("elsewhere");
            fs::create_dir_all(&elsewhere).unwrap();
            let moved = lab.forjen(&["lab", "publish", &id, "--to", &elsewhere.to_string_lossy()], &[]);
            assert!(moved.code != 0 && moved.err.contains("was being published into"), "{}", moved.err);
            // Two at once: they take turns; one completes it, the other finds it published.
            let runs: Vec<Ran> = std::thread::scope(|s| {
                let both: Vec<_> = (0..2).map(|_| s.spawn(|| lab.forjen(&["lab", "publish", &id, "--to", &to], &[]))).collect();
                both.into_iter().map(|h| h.join().unwrap()).collect()
            });
            let done: Vec<&Ran> = runs.iter().filter(|r| r.code == 0).collect();
            assert_eq!(done.len(), 1, "{:?}", runs.iter().map(|r| &r.err).collect::<Vec<_>>());
            assert!(done[0].out.contains("interrupted publication, completed"), "{}", done[0].out);
        } else {
            fs::set_permissions(&skill, fs::Permissions::from_mode(0o755)).unwrap();
            let _ = fs::remove_file(skill.join(".probe"));
            lab.ok(&["lab", "publish", &id, "--to", &to], &[]);
        }
    }
    #[cfg(not(unix))]
    lab.ok(&["lab", "publish", &id, "--to", &to], &[]);
    assert_eq!(lab.read("source/skills/api/SKILL.md"), approved);
    assert!(lab.read("source/pack.toml").contains("version = \"1.0.1\""));
    assert!(
        lab.read("home/packs/house/skills/api/SKILL.md").contains("## Errors\n\nEach code and what it means."),
        "the installed pack is as it was"
    );
    assert!(lab.forjen(&["lab", "publish", &id, "--to", &to], &[]).code != 0, "published once");
    let listed: serde_json::Value = serde_json::from_str(&lab.ok(&["lab", "proposals", "--json"], &[])).unwrap();
    assert_eq!((listed["schema"].as_u64(), &listed["proposals"][0]["state"]), (Some(1), &serde_json::json!("published")));
}

#[test]
fn an_extension_proposes_through_the_same_path_with_nothing_but_what_it_was_given() {
    let lab = Lab::new();
    lab.pack();
    lab.put("suite.toml", SUITE);
    lab.ok(&["lab", "suite", lab.path("suite.toml").to_str().unwrap(), "--pack", "house"], &[]);
    // A stand-in for SkillOpt-Sleep: it rewrites the copy it was given, stages it with its digest, and
    // reports that its own gate accepted the change. It fails if it sees what it was not given.
    lab.put(
        "sleep.sh",
        r#"[ -z "$NOT_GIVEN" ] || exit 9
[ "$GIVEN" = "yes" ] || exit 8
echo "working on it" >&2
out="$1"; skill="$2"; mkdir -p "$out/staging"
sed 's/Work on the api\./Work on the api and its error codes./' "$skill" > "$out/staging/SKILL.md"
sum=$( (sha256sum "$out/staging/SKILL.md" 2>/dev/null || shasum -a 256 "$out/staging/SKILL.md") | cut -d' ' -f1)
printf '{"skills":[{"proposed_file":"staging/SKILL.md","sha256":"%s"}]}' "$sum" > "$out/staging/manifest.json"
printf '{"accepted": true, "gate_action": "accept", "baseline": 0.5, "candidate": 0.75, "staging_dir": "%s"}\n' "$out/staging"
"#,
    );
    let script = lab.path("sleep.sh").to_string_lossy().into_owned();
    lab.put(
        "home/lab/extensions.toml",
        &format!("[[extension]]\nname = \"sleep\"\nstage = \"modify\"\nformat = \"skillopt-sleep\"\ncommand = [\"sh\", {script:?}, \"{{out}}\", \"{{skill}}\"]\ntimeout = 60\nenv = [\"GIVEN\"]\n"),
    );
    let env = [("NOT_GIVEN", "secret"), ("GIVEN", "yes")];
    // Nobody reads what the program says on standard error: what it proposes is kept all the same.
    let unread = std::io::pipe().unwrap().1;
    let out = lab.command(&["lab", "extend", "sleep", "--pack", "house", "--skill", "api"], &env).stderr(unread).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", out.status);
    let id = proposal_id(&String::from_utf8_lossy(&out.stdout));
    let proposal: serde_json::Value = serde_json::from_str(&lab.read(&format!("home/lab/proposals/{id}/proposal.json"))).unwrap();
    assert_eq!(proposal["author"]["kind"], "extension");
    assert!(lab.read(&format!("home/lab/proposals/{id}/files/skills/api/SKILL.md")).contains("its error codes"));
    assert!(lab.read("home/packs/house/skills/api/SKILL.md").contains("Work on the api."), "the extension worked on a copy");
    let good = answers(&lab, "An error.", "Error 42: the quota is spent.");
    assert_eq!(lab.forjen(&["lab", "evaluate", &id, "--answers", &good], &[]).code, 0, "FORJEN judges it again");
    assert!(Path::new(&lab.path("home/lab/proposals").join(&id)).is_dir());
}

#[test]
fn an_extension_that_waits_for_answers_is_resumed_in_its_own_home_and_held_to_its_budget() {
    let lab = Lab::new();
    lab.pack();
    lab.put("suite.toml", SUITE);
    lab.ok(&["lab", "suite", lab.path("suite.toml").to_str().unwrap(), "--pack", "house"], &[]);
    // A stand-in for SkillOpt-Sleep's handoff backend: it reads its configuration where the real one does
    // (~/.skillopt-sleep), asks for an answer, and stages a change once the answer is there.
    lab.put(
        "sleep.sh",
        r#"grep -q '"evolve_memory": false' "$HOME/.skillopt-sleep/config.json" || exit 7
out="$1"; skill="$2"; answers="$out/answers"
if [ ! -f "$answers/a.md" ]; then printf '{"handoff_pending": 1, "answers_dir": "%s"}\n' "$answers"; exit 3; fi
mkdir -p "$out/staging"; sed 's/Work on the api\./Work on the api and its error codes./' "$skill" > "$out/staging/SKILL.md"
sum=$( (sha256sum "$out/staging/SKILL.md" 2>/dev/null || shasum -a 256 "$out/staging/SKILL.md") | cut -d' ' -f1)
printf '{"skills":[{"proposed_file":"staging/SKILL.md","sha256":"%s"}]}' "$sum" > "$out/staging/manifest.json"
printf '{"accepted": true, "gate_action": "accept", "baseline": 0.5, "candidate": 0.75, "staging_dir": "%s"}\n' "$out/staging"
"#,
    );
    let script = lab.path("sleep.sh").to_string_lossy().into_owned();
    let declare = |backend: &str| {
        let command = format!("[\"sh\", {script:?}, \"{{out}}\", \"{{skill}}\", \"--backend\", \"{backend}\"]");
        lab.put(
            "home/lab/extensions.toml",
            &format!("[[extension]]\nname = \"sleep\"\nstage = \"modify\"\nformat = \"skillopt-sleep\"\ncommand = {command}\n"),
        );
    };
    declare("claude");
    let refused = lab.forjen(&["lab", "extend", "sleep", "--pack", "house", "--skill", "api"], &[]);
    assert!(refused.code != 0 && refused.err.contains("no cap"), "a budget of 0 is no model, whatever the program reads: {}", refused.err);

    declare("handoff");
    let waits = lab.forjen(&["lab", "extend", "sleep", "--pack", "house", "--skill", "api"], &[]);
    assert_eq!(waits.code, 126, "{}{}", waits.out, waits.err);
    let work = waits.out.split("--resume ").nth(1).unwrap().trim().to_string();
    assert!(Path::new(&work).join("home/.skillopt-sleep/config.json").is_file(), "its configuration is in the run's own home");
    assert!(
        lab.forjen(&["lab", "extend", "sleep", "--pack", "house", "--skill", "api", "--resume", &lab.path("source").to_string_lossy()], &[]).code
            != 0
    );
    fs::create_dir_all(Path::new(&work).join("out/answers")).unwrap();
    fs::write(Path::new(&work).join("out/answers/a.md"), "an answer").unwrap();
    let id = proposal_id(&lab.ok(&["lab", "extend", "sleep", "--pack", "house", "--skill", "api", "--resume", &work], &[]));
    assert!(lab.read(&format!("home/lab/proposals/{id}/files/skills/api/SKILL.md")).contains("its error codes"));
}

/// A skill created for the repositories a person named, folded with another, and retired, in a pack that
/// is not installed on this machine: each publication writes the entries of `pack.toml` reviewed with it.
#[test]
fn the_life_of_a_skill_respects_who_receives_it() {
    let lab = Lab::new();
    lab.put(
        "source/pack.toml",
        "# House rules.\nname = \"house\"\nversion = \"1.0.0\"\nlicense = \"private\"\n\n[skills.api]\nconsumers = [\"backend\"]\ncritical = true\n",
    );
    lab.put("source/skills/api/SKILL.md", "---\nname: api\ndescription: Work on the api and its errors.\n---\n\n# api\n");
    lab.put("source/skills/web/SKILL.md", "---\nname: web\ndescription: Build screens of the web.\n---\n\n# web\n");
    let source = lab.path("source").to_string_lossy().into_owned();
    let trigger = "schema = 1\nskill = \"release\"\n[[case]]\nid = \"r\"\nkind = \"trigger\"\nquery = \"prepare a release and tag it\"\n";
    lab.put("suite.toml", trigger);
    let suite = lab.path("suite.toml").to_string_lossy().into_owned();
    assert!(lab.forjen(&["lab", "suite", &suite, "--pack", "house", "--source", &source], &[]).err.contains("--new"));
    lab.ok(&["lab", "suite", &suite, "--pack", "house", "--source", &source, "--new"], &[]);

    // Created: for the repositories named, never for every repository by default.
    lab.put("new/skills/release/SKILL.md", "---\nname: release\ndescription: Prepare a release and tag it.\n---\n\n# release\n");
    let new = lab.path("new").to_string_lossy().into_owned();
    let propose = ["lab", "propose", "--from", &new, "--pack", "house", "--source", &source, "--kind", "create", "--skill", "release"];
    assert!(lab.forjen(&propose, &[]).err.contains("reaches nobody by default"));
    assert!(lab.forjen(&[&propose[..], &["--consumers", "_all"]].concat(), &[]).err.contains("change of its own"));
    let id = proposal_id(&lab.ok(&[&propose[..], &["--consumers", "backend,proxima-api"]].concat(), &[]));
    // Its requests alone do not judge it: a new skill needs a replayed case of its own, and its answers.
    let evaluate = lab.forjen(&["lab", "evaluate", &id], &[]);
    assert_eq!(evaluate.code, 126, "{}", evaluate.out);
    assert!(evaluate.out.contains("a new skill needs a replayed case of its own"), "{}", evaluate.out);
    lab.put(
        "suite.toml",
        &format!("{trigger}[[case]]\nid = \"tags\"\nkind = \"replay\"\nquery = \"release it\"\n[[case.check]]\nop = \"contains\"\narg = \"tag\"\n"),
    );
    lab.ok(&["lab", "suite", &suite, "--pack", "house", "--source", &source, "--new"], &[]);
    lab.put("answers/baseline/release/tags.md", "It is out.");
    lab.put("answers/candidate/release/tags.md", "It has its tag.");
    let given = lab.path("answers").to_string_lossy().into_owned();
    let evaluate = lab.forjen(&["lab", "evaluate", &id, "--answers", &given], &[]);
    assert_eq!(evaluate.code, 0, "{}", evaluate.out);
    assert!(evaluate.out.contains("evidence: no-regression"), "{}", evaluate.out);
    review_pinned(&lab, &id, "named consumers only");
    lab.ok(&["lab", "publish", &id], &[]);
    let manifest = lab.read("source/pack.toml");
    assert!(manifest.starts_with("# House rules.\nname = \"house\"\nversion = \"1.1.0\"\n"), "{manifest}");
    assert!(manifest.contains("[skills.release]\nstatus = \"active\"\nconsumers = [\"backend\", \"proxima-api\"]"), "{manifest}");
    let lint = |tags: &str| lab.ok(&["pack", "lint", &source, "--repo", "web-app", "--tags", tags, "--json"], &[]);
    assert!(!lint("frontend").contains("skills/release/SKILL.md"), "a repository nobody named does not receive it");
    assert!(lint("backend").contains("skills/release/SKILL.md"));

    // Folded together: the skill that stays keeps every repository either reached.
    lab.put(
        "both/skills/release/SKILL.md",
        "---\nname: release\ndescription: Prepare a release and tag it; build screens of the web.\n---\n\n# release\n",
    );
    let both = lab.path("both").to_string_lossy().into_owned();
    let consolidate = ["lab", "propose", "--from", &both, "--pack", "house", "--source", &source, "--kind", "consolidate", "--skill", "release,web"];
    let id = proposal_id(&lab.ok(&consolidate, &[]));
    assert_eq!(lab.forjen(&["lab", "evaluate", &id, "--answers", &given], &[]).code, 0);
    review_pinned(&lab, &id, "one skill for both");
    lab.ok(&["lab", "publish", &id], &[]);
    let manifest = lab.read("source/pack.toml");
    assert!(
        manifest.contains("[skills.release]\nstatus = \"active\"\nconsumers = [\"_all\"]") && manifest.contains("[skills.web]\nstatus = \"retired\""),
        "{manifest}"
    );
    assert!(!lab.path("source/skills/web").exists());

    // Retired: never a critical skill.
    fs::create_dir_all(lab.path("empty")).unwrap();
    let empty = lab.path("empty").to_string_lossy().into_owned();
    let retire = ["lab", "propose", "--from", &empty, "--pack", "house", "--source", &source, "--kind", "retire", "--skill", "api"];
    let critical = lab.forjen(&retire, &[]);
    assert!(critical.err.contains("critical"), "{}", critical.err);
    lab.put("source/pack.toml", &lab.read("source/pack.toml").replace("critical = true\n", ""));
    let id = proposal_id(&lab.ok(&retire, &[]));
    let evaluate = lab.forjen(&["lab", "evaluate", &id], &[]);
    assert_eq!(evaluate.code, 0, "{}", evaluate.out);
    review_pinned(&lab, &id, "nobody uses it");
    lab.ok(&["lab", "publish", &id], &[]);
    assert!(lab.read("source/pack.toml").contains("[skills.api]\nstatus = \"retired\"\nconsumers = [\"backend\"]"));
    lab.ok(&["pack", "add", &source], &[]);
    assert!(lab.ok(&["pack", "show", "house"], &[]).contains("1.3.0"));
}

#[test]
fn an_extension_of_an_organization_finds_exactly_its_namespace() {
    let lab = Lab::new();
    let org = [("FORJEN_ORG", "acme")];
    lab.put("source/pack.toml", "name = \"house\"\nversion = \"1.0.0\"\nlicense = \"private\"\nowner = \"platform\"\n");
    lab.put(
        "source/skills/api/SKILL.md",
        "---\nname: api\ndescription: Work on the api. Use when asked about the api.\n---\n\n# api\n\n## Errors\n\nEach code.\n",
    );
    lab.ok(&["pack", "add", lab.path("source").to_str().unwrap()], &org);
    lab.put("suite.toml", SUITE);
    lab.ok(&["lab", "suite", lab.path("suite.toml").to_str().unwrap(), "--pack", "house"], &org);
    let seen = lab.path("seen");
    lab.put("sleep.sh", &format!("printf '%s|%s' \"$FORJEN_HOME\" \"$FORJEN_ORG\" > {}\nexit 3\n", seen.display()));
    let script = lab.path("sleep.sh").to_string_lossy().into_owned();
    lab.put(
        "home/orgs/acme/lab/extensions.toml",
        &format!("[[extension]]\nname = \"sleep\"\nstage = \"modify\"\nformat = \"skillopt-sleep\"\ncommand = [\"sh\", {script:?}, \"{{out}}\", \"{{skill}}\"]\ntimeout = 60\n"),
    );
    lab.forjen(&["lab", "extend", "sleep", "--pack", "house", "--skill", "api"], &org);
    let found = lab.read("seen");
    assert_eq!(found, format!("{}|acme", lab.home().display()), "the child gets the base home and the organization, which it resolves itself");
    assert!(!lab.home().join("orgs/acme/orgs").exists(), "no namespace inside the namespace");
}

/// Sessions of three repositories and one that names none, kept on this machine.
fn lab_with_sessions_of_repos() -> Lab {
    let lab = Lab::new();
    let line = |id: &str, repo: &str| {
        format!(
            "{{\"schema\":1,\"id\":\"{id}\",\"source\":\"skill-events\",\"started\":1000000000.0,\"ended\":1000000100.0,\"machine\":\"0123456789ab\",\"repo\":\"{repo}\"}}\n"
        )
    };
    let kept = [("s1", "web"), ("s2", "web"), ("s3", "billing"), ("s4", "docs"), ("s5", "")];
    lab.put("home/lab/sessions.jsonl", &kept.iter().map(|(id, repo)| line(id, repo)).collect::<String>());
    lab
}

/// What `lab export` printed to stdout, and what it said on stderr.
fn export_repos(lab: &Lab, repos: &[&str]) -> (Vec<String>, String) {
    let mut args = vec!["lab", "export", "--since-days", "100000"];
    for repo in repos {
        args.extend(["--repo", repo]);
    }
    let ran = lab.forjen(&args, &[]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let mut ids: Vec<String> =
        ran.out.lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["id"].as_str().unwrap().to_string()).collect();
    ids.sort();
    (ids, ran.err)
}

#[test]
fn export_without_repo_keeps_every_session() {
    let lab = lab_with_sessions_of_repos();
    let (ids, err) = export_repos(&lab, &[]);
    assert_eq!(ids, ["s1", "s2", "s3", "s4", "s5"]);
    assert!(err.contains("exported 5 session(s)") && !err.contains("left out"), "{err}");
}

#[test]
fn export_repo_selects_one_repository_and_says_how_many_it_left_out() {
    let lab = lab_with_sessions_of_repos();
    let (ids, err) = export_repos(&lab, &["web"]);
    assert_eq!(ids, ["s1", "s2"]);
    assert!(err.contains("exported 2 session(s); 3 left out by --repo"), "{err}");
}

#[test]
fn export_repo_is_repeatable_and_matches_the_name_exactly() {
    let lab = lab_with_sessions_of_repos();
    let (ids, err) = export_repos(&lab, &["web", "billing"]);
    assert_eq!(ids, ["s1", "s2", "s3"]);
    assert!(err.contains("3 session(s); 2 left out"), "{err}");
    let (ids, err) = export_repos(&lab, &["we"]);
    assert!(ids.is_empty(), "a prefix is not a name: {ids:?}");
    assert!(err.contains("exported 0 session(s); 5 left out"), "{err}");
}

#[test]
fn export_repo_leaves_out_a_session_that_names_no_repository() {
    let lab = lab_with_sessions_of_repos();
    let (ids, _) = export_repos(&lab, &["web", "billing", "docs"]);
    assert_eq!(ids, ["s1", "s2", "s3", "s4"], "s5 names no repository");
}

#[test]
fn a_repository_exported_by_name_lands_alone_in_the_organizations_lab() {
    let lab = lab_with_sessions_of_repos();
    let out = lab.path("web.jsonl").to_string_lossy().into_owned();
    lab.ok(&["lab", "export", "--since-days", "100000", "--repo", "web", "--out", &out], &[]);
    let said = lab.ok(&["lab", "import", &out], &[("FORJEN_ORG", "acme")]);
    assert!(said.contains("imported 2 session(s)"), "{said}");
    let org = lab.read("home/orgs/acme/lab/sessions.jsonl");
    assert_eq!(org.lines().count(), 2, "{org}");
    assert!(org.lines().all(|l| l.contains("\"repo\":\"web\"")), "{org}");
    // The global lab is left as it was.
    assert_eq!(lab.read("home/lab/sessions.jsonl").lines().count(), 5);
}
