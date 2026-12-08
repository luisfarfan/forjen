//! `forjen mutate`, end to end: repositories made for each test, tests that are plain `python3` scripts.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

const STOCK: &str = "AUDIT = []\n\n\ndef allow() -> bool:\n    return False\n\n\ndef take(stock: int, qty: int) -> int:\n    if qty <= 0:\n        raise ValueError(\"qty\")\n    if qty > stock and not allow():\n        raise ValueError(\"short\")\n    AUDIT.append(qty)\n    return stock - qty\n";
const IDENT: &str = "\n\ndef ident(x: int) -> int:\n    return x\n";
const PRELUDE: &str = "import sys\nsys.path.insert(0, '.')\nfrom stock import AUDIT, take\n";
const WEAK: &str = "assert take(10, 3) == 7\n";
const STRONG: &str = "AUDIT.clear()\nassert take(5, 1) == 4\nassert take(5, 5) == 0\nassert AUDIT == [1, 5]\nfor qty in (0, 6):\n    try:\n        take(5, qty)\n    except ValueError:\n        continue\n    raise SystemExit('expected ValueError')\n";
const PARTIAL: &str = "AUDIT.clear()\nassert take(5, 1) == 4\nassert AUDIT == [1]\ntry:\n    take(5, 0)\nexcept ValueError:\n    pass\nelse:\n    raise SystemExit('expected ValueError')\n";
const GUARDED: &str = "AUDIT = []\n\n\ndef allow() -> bool:\n    return False\n\n\ndef _guard(stock: int, qty: int) -> None:\n    if qty <= 0:\n        raise ValueError(\"qty\")\n    if qty > stock and not allow():\n        raise ValueError(\"short\")\n\n\ndef take(stock: int, qty: int) -> int:\n    _guard(stock, qty)\n    AUDIT.append(qty)\n    return stock - qty\n";

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("not JSON ({e}):\n{}\n{}", self.out, self.err))
    }
}

struct Lab {
    dir: tempfile::TempDir,
}

fn python3() -> bool {
    Command::new("python3").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// The profile that declares `functions` of `path`, tested by `tests/check.py`.
fn profile(path: &str, functions: &[&str]) -> String {
    let names: Vec<String> = functions.iter().map(|f| format!("{f:?}")).collect();
    format!(
        "schema = 1\n\n[mutation]\nmin_score = 0.8\n\n[[mutation.targets]]\npath = \"{path}\"\nfunctions = [{}]\ntest = \"echo run >> \\\"$COUNTER\\\"; python3 tests/check.py\"\ninvariant = \"stock\"\n",
        names.join(", ")
    )
}

impl Lab {
    /// A repository with one commit on `main` and a branch `work`.
    fn new(source: &str, check: &str, functions: &[&str]) -> Lab {
        let lab = Lab { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(lab.repo()).unwrap();
        // The load of the machine the tests run on must not decide whether they wait.
        fs::create_dir_all(lab.dir.path().join("home")).unwrap();
        fs::write(lab.dir.path().join("home/config.toml"), "[engine]\nenabled = false\n").unwrap();
        lab.git(&["init", "-q"]);
        lab.write("forjen.toml", &profile("stock.py", functions));
        lab.write("stock.py", source);
        lab.write("tests/check.py", &format!("{PRELUDE}{check}"));
        lab.commit("chore: start");
        lab.git(&["checkout", "-q", "-b", "work"]);
        lab
    }

    fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.repo().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let config = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"];
        let out = Command::new("git").current_dir(self.repo()).args(config).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn runs(&self) -> usize {
        fs::read_to_string(self.dir.path().join("counter")).map_or(0, |t| t.lines().count())
    }

    fn forjen(&self, args: &[&str]) -> Ran {
        let out = Command::new(env!("CARGO_BIN_EXE_forjen"))
            .current_dir(self.repo())
            .args(args)
            .env("FORJEN_HOME", self.dir.path().join("home"))
            .env("FORJEN_ISOLATED_ENGINE", self.dir.path().join("home"))
            .env("COUNTER", self.dir.path().join("counter"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            // The tests may themselves run in a pipeline: what they start is not in one unless it says so.
            .env_remove("GITHUB_ACTIONS")
            .env_remove("GITHUB_STEP_SUMMARY")
            .env_remove("CLAUDECODE")
            .env_remove("CODEX_THREAD_ID")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    /// Approves the test commands by the fingerprint of what `forjen trust` shows.
    fn approve(&self) -> Ran {
        let shown = self.forjen(&["trust", "--json"]);
        let status: serde_json::Value = serde_json::from_str(&shown.out).unwrap_or_else(|e| panic!("{e}: {}{}", shown.out, shown.err));
        self.forjen(&["trust", "--fingerprint", status["fingerprint"].as_str().unwrap()])
    }

    fn mutate(&self, args: &[&str]) -> Ran {
        assert_eq!(self.approve().code, 0);
        let mut all = vec!["mutate", "--json"];
        all.extend(args);
        self.forjen(&all)
    }

    /// Every file of the working tree and what it holds, outside `.git`.
    fn snapshot(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.file_name().is_some_and(|n| n == ".git") {
                    continue;
                }
                if path.is_dir() { walk(&path, out) } else { out.push((path.clone(), fs::read(&path).unwrap())) }
            }
        }
        let mut out = Vec::new();
        walk(&self.repo(), &mut out);
        out.sort();
        out
    }
}

fn row<'a>(report: &'a Value, entity: &str) -> &'a Value {
    report["targets"].as_array().unwrap().iter().find(|t| t["entity"] == entity).unwrap_or_else(|| panic!("no row for {entity}: {report}"))
}

#[test]
fn a_well_tested_function_passes_and_the_working_tree_is_left_alone() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, STRONG, &["take"]);
    let before = lab.snapshot();
    let ran = lab.mutate(&[]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let report = ran.json();
    let take = row(&report, "take");
    assert_eq!((take["mutants"].as_u64(), take["killed"].as_u64(), take["score"].as_f64()), (Some(9), Some(9), Some(1.0)));
    assert_eq!((report["verdict"].as_str(), report["exit_code"].as_i64(), report["score"].as_f64()), (Some("pass"), Some(0), Some(1.0)));
    assert_eq!(report["schema"], 1);
    assert_eq!(lab.runs(), 10, "one baseline and nine mutants");
    assert!(before == lab.snapshot(), "no mutant touched the user's tree");
}

#[test]
fn a_weak_test_fails_and_lists_every_survivor() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, WEAK, &["take"]);
    let before = lab.snapshot();
    let text = lab.approve();
    assert_eq!(text.code, 0);
    let ran = lab.forjen(&["mutate"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    let want = "stock.py:9: [mutation] take: the tests still pass with <= → < (compare)\n\
        stock.py:9: [mutation] take: the tests still pass with 0 → 1 (constant)\n\
        stock.py:11: [mutation] take: the tests still pass with > → >= (compare)\n\
        stock.py:11: [mutation] take: the tests still pass with not x → x (boolean)\n\
        stock.py:13: [mutation] take: the tests still pass with remove the call AUDIT.append (statement)\n\
        stock.py:1: [mutation] take: score 0.444 below 0.8 (4 of 9 mutants killed)\n";
    assert_eq!(ran.out, want);
    assert!(ran.err.contains("mutation: score 0.444 overall (minimum 0.8 per function), 9 mutants"), "{}", ran.err);
    assert!(before == lab.snapshot());
}

#[test]
fn json_names_the_survivors_with_their_line_operator_and_description() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, WEAK, &["take"]);
    let report = lab.mutate(&[]).json();
    let survived = row(&report, "take")["survived"].as_array().unwrap().clone();
    assert_eq!(survived.len(), 5);
    assert_eq!(survived[4], serde_json::json!({"line": 13, "operator": "statement", "description": "remove the call AUDIT.append"}));
    assert_eq!(report["verdict"], "fail");
}

#[test]
fn tests_that_fail_without_any_mutant_leave_nothing_to_judge() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, "assert take(10, 3) == 8\n", &["take"]);
    let ran = lab.mutate(&[]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    let report = ran.json();
    assert!(report["error"].as_str().unwrap().contains("the declared tests fail without any mutant"), "{report}");
    assert_eq!(lab.runs(), 1, "no mutant was tried");
}

#[test]
fn commands_nobody_approved_do_not_run() {
    let lab = Lab::new(STOCK, STRONG, &["take"]);
    let ran = lab.forjen(&["mutate"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("forjen trust"), "{}", ran.err);
    assert_eq!(lab.runs(), 0);
    assert_eq!(lab.approve().code, 0);
    lab.write("forjen.toml", &profile("stock.py", &["take"]).replace("check.py", "other.py"));
    assert_eq!(lab.forjen(&["mutate"]).code, 126, "a changed test command is asked about again");
    assert_eq!(lab.runs(), 0);
}

#[test]
fn a_mutant_that_hangs_the_tests_is_killed_by_the_time_limit() {
    if !python3() {
        return;
    }
    let spin = "def drain(n: int) -> int:\n    while n > 0:\n        n = n - 1\n    return n\n";
    let lab = Lab::new(spin, "", &["drain"]);
    lab.write("tests/check.py", "import sys\nsys.path.insert(0, '.')\nfrom stock import drain\nassert drain(3) == 0 and drain(0) == 0\n");
    let report = lab.mutate(&[]).json();
    let drain = row(&report, "drain");
    assert_eq!((drain["mutants"].as_u64(), drain["killed"].as_u64()), (Some(5), Some(5)), "{report}");
    assert!(report["seconds"].as_f64().unwrap() >= 5.0, "the hanging mutant waited for its limit: {report}");
}

#[test]
fn with_a_base_only_the_declared_function_the_change_edits_runs() {
    if !python3() {
        return;
    }
    let lab = Lab::new(&format!("{STOCK}{IDENT}"), "", &["take", "ident"]);
    lab.write("tests/check.py", &format!("{PRELUDE}from stock import ident\n{STRONG}assert ident(2) == 2\n"));
    lab.commit("test: ident");
    lab.git(&["branch", "-f", "main", "HEAD"]);
    lab.write("stock.py", &format!("{STOCK}{IDENT}").replace("return x", "return x + 0"));
    let ran = lab.mutate(&["--base", "main"]);
    let report = ran.json();
    let rows: Vec<&str> = report["targets"].as_array().unwrap().iter().map(|t| t["entity"].as_str().unwrap()).collect();
    assert_eq!(rows, ["ident"], "{report}");
    assert_eq!(report["base"].as_str().unwrap().len(), 40);
    lab.commit("fix: ident");
    let unchanged = lab.forjen(&["mutate", "--base", "HEAD"]);
    assert_eq!((unchanged.code, lab.runs()), (0, 3), "nothing changed: no baseline either. {}", unchanged.err);
    assert!(unchanged.err.contains("no critical function changed"));
}

#[test]
fn a_declared_function_that_moved_away_fails_the_change() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, STRONG, &["take"]);
    lab.write("ledger.py", STOCK);
    lab.write("stock.py", "from ledger import AUDIT, allow, take\n");
    let ran = lab.mutate(&["--base", "main"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    let message = "critical function take left stock.py (moved or renamed: update mutation.targets in the same change; deleted: stop declaring it first, in a change of its own)";
    assert_eq!(ran.json()["missing"][0], serde_json::json!({"path": "stock.py", "entity": "take", "invariant": "stock", "message": message}));
    let text = lab.forjen(&["mutate", "--base", "main"]);
    assert!(text.out.contains(&format!("stock.py:1: [mutation] {message}")), "{}", text.out);
    assert_eq!(lab.runs(), 0, "nothing else was planned");
    lab.write("forjen.toml", &profile("ledger.py", &["take"]));
    let followed = lab.mutate(&["--base", "main"]);
    assert_eq!(followed.code, 0, "declaring the new path is enough: {}{}", followed.out, followed.err);
    assert_eq!(followed.json()["missing"].as_array().unwrap().len(), 0);
}

#[test]
fn a_helper_the_declared_function_calls_is_judged_with_its_tests() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, PARTIAL, &["take"]);
    lab.write("stock.py", GUARDED);
    let partial = lab.mutate(&["--base", "main"]);
    assert_eq!(partial.code, 1, "{}{}", partial.out, partial.err);
    let report = partial.json();
    let guard = row(&report, "_guard");
    assert_eq!(guard["via"], "take");
    assert!(guard["mutants"].as_u64().unwrap() > 0);
    assert!(guard["score"].as_f64().unwrap() < 0.8, "{report}");
    lab.write("tests/check.py", &format!("{PRELUDE}{STRONG}"));
    let strong = lab.mutate(&["--base", "main"]);
    assert_eq!(strong.code, 0, "{}{}", strong.out, strong.err);
    assert_eq!(row(&strong.json(), "_guard")["via"], "take");
}

#[test]
fn a_helper_moved_to_another_file_is_still_judged_with_the_tests_of_its_caller() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, PARTIAL, &["take"]);
    // The change takes the guard out of the declared function, and out of its file.
    lab.write("rules.py", "def guard(stock: int, qty: int, allowed: bool) -> None:\n    if qty <= 0:\n        raise ValueError(\"qty\")\n    if qty > stock and not allowed:\n        raise ValueError(\"short\")\n");
    lab.write("stock.py", "from rules import guard\n\nAUDIT = []\n\n\ndef allow() -> bool:\n    return False\n\n\ndef take(stock: int, qty: int) -> int:\n    guard(stock, qty, allow())\n    AUDIT.append(qty)\n    return stock - qty\n");
    let partial = lab.mutate(&["--base", "main"]);
    assert_eq!(partial.code, 1, "{}{}", partial.out, partial.err);
    let report = partial.json();
    let guard = row(&report, "guard");
    assert_eq!((&guard["path"], &guard["via"]), (&"rules.py".into(), &"take".into()), "{report}");
    assert!(guard["mutants"].as_u64().unwrap() > 0 && guard["score"].as_f64().unwrap() < 0.8, "{report}");
    lab.write("tests/check.py", &format!("{PRELUDE}{STRONG}"));
    let strong = lab.mutate(&["--base", "main"]);
    assert_eq!(strong.code, 0, "{}{}", strong.out, strong.err);
    assert_eq!(fs::read_to_string(lab.repo().join("rules.py")).unwrap().matches("qty > stock and not allowed").count(), 1, "put back as it was");
}

#[test]
fn a_helper_with_nothing_to_mutate_is_a_note_not_a_failure() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, STRONG, &["take"]);
    lab.write(
        "stock.py",
        &format!("{}\n\ndef _as_int(v: int) -> int:\n    return int(v)\n", STOCK.replace("return stock - qty", "return _as_int(stock - qty)")),
    );
    let ran = lab.mutate(&["--base", "main"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let report = ran.json();
    assert!(row(&report, "_as_int")["note"].as_str().unwrap().contains("no mutant"));
    assert!(row(&report, "_as_int").get("error").is_none());
}

#[test]
fn a_target_that_yields_no_mutant_or_names_no_function_fails() {
    if !python3() {
        return;
    }
    let lab = Lab::new(&format!("{STOCK}{IDENT}"), STRONG, &["take", "ident", "nope"]);
    let report = lab.mutate(&[]).json();
    assert_eq!(report["exit_code"], 1);
    assert_eq!(row(&report, "ident")["error"], "ident yields no mutant: declare the function that holds the logic");
    assert!(row(&report, "nope")["error"].as_str().unwrap().contains("names no function found"), "{report}");
    assert_eq!(row(&report, "take")["score"].as_f64(), Some(1.0));
}

#[test]
fn a_profile_without_targets_has_nothing_to_judge_and_the_schema_is_published() {
    let lab = Lab::new(STOCK, STRONG, &["take"]);
    lab.write("forjen.toml", "schema = 1\n");
    let ran = lab.forjen(&["mutate"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("no critical function declared"));
    assert!(lab.forjen(&["schema"]).out.lines().any(|l| l == "mutation-report"));
    let schema = lab.forjen(&["schema", "mutation-report"]).json();
    assert!(schema["properties"]["targets"].is_object());
}

#[test]
fn a_change_is_not_judged_by_a_score_it_lowered_nor_spared_a_function_it_stopped_declaring() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, WEAK, &["take"]);
    // The change edits the critical function and, in the same breath, asks less of its tests.
    lab.write("stock.py", &STOCK.replace("return stock - qty", "left = stock - qty\n    return left"));
    lab.write("forjen.toml", &profile("stock.py", &["take"]).replace("min_score = 0.8", "min_score = 0.1"));
    let lowered = lab.mutate(&["--base", "main"]);
    assert_eq!(lowered.code, 1, "{}{}", lowered.out, lowered.err);
    assert!(lab.forjen(&["mutate", "--base", "main"]).err.contains("(minimum 0.8 per function)"), "the base's score governs");
    // Or stops calling it critical at all, while it is still there.
    let runs = lab.runs();
    lab.write("forjen.toml", "schema = 1\n");
    let dropped = lab.mutate(&["--base", "main"]);
    assert_eq!(dropped.code, 1, "{}{}", dropped.out, dropped.err);
    let said = dropped.json()["missing"][0]["message"].as_str().unwrap().to_string();
    assert!(said.contains("take is still in stock.py and this change stopped declaring it"), "{said}");
    assert_eq!(lab.runs(), runs, "the base's command was approved by nobody here: it did not run");
    // Without a base there is nothing to compare with: the profile at hand is the whole story.
    assert_eq!(lab.mutate(&[]).code, 0);
}

/// A repository that keeps no profile of its own, a strict profile outside it and a lenient one, with the
/// same commands, where local mode keeps its profile. Returns the lab and the path of the strict one.
fn lab_judged_from_outside() -> (Lab, String) {
    let lab = Lab::new(STOCK, WEAK, &["take"]);
    lab.git(&["rm", "-q", "forjen.toml"]);
    lab.commit("chore: keep no profile here");
    let strict = profile("stock.py", &["take"]);
    let given = lab.dir.path().join("given.toml");
    fs::write(&given, &strict).unwrap();
    lab.write(".git/forjen/forjen.toml", &strict.replace("min_score = 0.8", "min_score = 0.0"));
    (lab, given.to_string_lossy().into_owned())
}

/// Approves the commands of the profile at `given` by their fingerprint, and returns its SHA-256.
fn approve_given(lab: &Lab, given: &str) -> String {
    let shown = lab.forjen(&["trust", "--profile", given, "--json"]).json();
    let approved = lab.forjen(&["trust", "--profile", given, "--fingerprint", shown["fingerprint"].as_str().unwrap()]);
    assert_eq!(approved.code, 0, "{}{}", approved.out, approved.err);
    assert_eq!(shown["profile"]["source"], "given");
    shown["profile"]["sha256"].as_str().unwrap().to_string()
}

#[test]
fn a_profile_named_on_the_command_line_judges_alone_and_the_report_says_which() {
    if !python3() {
        return;
    }
    let (lab, given) = lab_judged_from_outside();
    let sha = approve_given(&lab, &given);
    assert_eq!(sha.len(), 64);
    let ran = lab.forjen(&["mutate", "--json", "--profile", &given, "--profile-sha256", &sha]);
    assert_eq!(ran.code, 1, "the strict profile judged: {}{}", ran.out, ran.err);
    let report = ran.json();
    assert_eq!(report["profile"], serde_json::json!({"source": "given", "sha256": sha}));
    assert_eq!(row(&report, "take")["score"].as_f64(), Some(0.444));
    // Without the name, the profile local mode keeps is the one read: same commands, same approval,
    // and a score that asks for nothing.
    let lenient = lab.forjen(&["mutate", "--json"]);
    assert_eq!(lenient.code, 0, "{}{}", lenient.out, lenient.err);
    assert_eq!(lenient.json()["profile"]["source"], "local");
}

/// What a base committed governs the repository's own profile, which a change can lower. A profile named
/// from outside is not the change's: the base's is not read beside it, and nothing is blamed on the change.
#[test]
fn a_profile_named_on_the_command_line_is_not_governed_by_the_one_the_base_committed() {
    if !python3() {
        return;
    }
    let (lab, _) = lab_judged_from_outside();
    // The base (`main`) committed a profile that calls `take` critical; the one given declares another function.
    let given = lab.dir.path().join("other.toml");
    fs::write(&given, profile("stock.py", &["absent_from_the_base"])).unwrap();
    let given = given.to_string_lossy().into_owned();
    let sha = approve_given(&lab, &given);
    let ran = lab.forjen(&["mutate", "--json", "--base", "main", "--profile", &given, "--profile-sha256", &sha]);
    let report = ran.json();
    assert_eq!(report["profile"]["source"], "given", "{}{}", ran.out, ran.err);
    let blamed: Vec<&str> =
        report["missing"].as_array().map(|rows| rows.iter().filter_map(|row| row["entity"].as_str()).collect()).unwrap_or_default();
    assert!(!blamed.contains(&"take"), "the base's profile governed: {report}");
}

#[test]
fn a_given_profile_that_is_not_the_bytes_asked_for_is_refused_before_anything_runs() {
    if !python3() {
        return;
    }
    let (lab, given) = lab_judged_from_outside();
    let sha = approve_given(&lab, &given);
    // Somebody rewrites the file after its SHA-256 was taken: same commands, no score asked.
    let lenient = fs::read_to_string(&given).unwrap().replace("min_score = 0.8", "min_score = 0.0");
    fs::write(&given, lenient).unwrap();
    for command in [vec!["mutate", "--json"], vec!["trust", "--json"], vec!["verify", "--static", "--json"]] {
        let mut args = command.clone();
        args.extend(["--profile", &given, "--profile-sha256", &sha]);
        let ran = lab.forjen(&args);
        assert_eq!(ran.code, 126, "{command:?}: {}{}", ran.out, ran.err);
        assert!(format!("{}{}", ran.out, ran.err).contains("is not the profile that was asked for"), "{command:?}: {}{}", ran.out, ran.err);
    }
    assert_eq!(lab.runs(), 0, "nothing of the project ran");
    let unchecked = lab.forjen(&["mutate", "--json", "--profile", &given]);
    assert_eq!(unchecked.code, 0, "without a SHA-256 the file is taken as it is: {}{}", unchecked.out, unchecked.err);
}

#[test]
fn a_repository_with_its_own_profile_is_not_judged_by_one_given_from_outside() {
    if !python3() {
        return;
    }
    let lab = Lab::new(STOCK, STRONG, &["take"]);
    let given = lab.dir.path().join("given.toml");
    fs::write(&given, profile("stock.py", &["take"])).unwrap();
    let given = given.to_string_lossy().into_owned();
    for command in ["mutate", "trust"] {
        let ran = lab.forjen(&[command, "--json", "--profile", &given]);
        assert_eq!(ran.code, 126, "{command}: {}{}", ran.out, ran.err);
        assert!(ran.err.contains("has its own forjen.toml"), "{command}: {}", ran.err);
    }
    // One that appears in the working tree without being committed is the same case.
    let (lab, given) = lab_judged_from_outside();
    let sha = approve_given(&lab, &given);
    lab.write("forjen.toml", &profile("stock.py", &["take"]).replace("min_score = 0.8", "min_score = 0.0"));
    let ran = lab.forjen(&["mutate", "--json", "--profile", &given, "--profile-sha256", &sha]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert_eq!(lab.runs(), 0);
}
