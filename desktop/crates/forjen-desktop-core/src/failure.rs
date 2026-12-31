//! Where a failed run broke, read from what it printed: the tests, compiler errors or last message its
//! own tools name. Nothing is inferred: each is a line of the log, and a log no form is known in has none.

use crate::i18n::{tr, trn};
use crate::trf;
use std::ops::Range;

use crate::fmt;
use crate::model::run::{LogRecord, Outcome, Run};
use crate::request::Machine;

/// Lines kept of one break, from the one that names it.
const LINES: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Test,
    /// Code a compiler or a linter refused.
    Code,
    /// The last thing a program said before it ended.
    Message,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Break {
    pub kind: Kind,
    /// The test, or where in the code; empty when the tool does not say.
    pub what: String,
    /// What the tool says went wrong.
    pub why: String,
    /// Its lines in the log.
    pub lines: Range<usize>,
}

impl Break {
    /// What a person calls it by, and what else is said of it: a test by its name, an error by what it says.
    pub fn told(&self) -> (&str, &str) {
        match self.kind {
            Kind::Test => (&self.what, &self.why),
            Kind::Code | Kind::Message => (&self.why, &self.what),
        }
    }
}

/// A line as it reads, without the codes that colour a terminal.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next() == Some('[') {
            // The parameters of the code, up to the letter that ends it.
            chars.by_ref().find(|c| ('@'..='~').contains(c));
        }
    }
    out
}

/// What broke, in the order it was printed: the failed tests, else the code that was refused, else the last
/// error said.
pub fn read(log: &[LogRecord]) -> Vec<Break> {
    let lines: Vec<String> = log.iter().map(|r| plain(&r.text)).collect();
    for find in [section, test, refused] {
        let mut found: Vec<Break> = Vec::new();
        for i in 0..lines.len() {
            // A tool that names the same one twice (as it fails and in its summary) is heard once.
            if let Some(one) = find(&lines, i).filter(|b| !found.iter().any(|f| (&f.what, &f.why) == (&b.what, &b.why))) {
                found.push(one);
            }
        }
        if !found.is_empty() {
            for i in 1..found.len() {
                let (one, next) = (found[i - 1].lines.start, found[i].lines.start);
                // Named one right after the other, they share what is said next.
                if next > one + 1 {
                    found[i - 1].lines.end = found[i - 1].lines.end.min(next);
                }
            }
            return found;
        }
    }
    (0..lines.len()).rev().find_map(|i| message(&lines, i)).into_iter().collect()
}

/// The line said right after, past the other tests that failed for the same.
fn after(lines: &[String], i: usize) -> String {
    let said = lines[i + 1..].iter().map(|l| l.trim()).filter(|l| !l.starts_with("FAIL "));
    said.take(3).find(|l| !l.is_empty()).unwrap_or("").to_owned()
}

/// From the line that names a break to the rule or the blank lines that end what is said of it.
fn block(lines: &[String], i: usize) -> Range<usize> {
    let ends = |j: &usize| lines[*j].starts_with("⎯⎯⎯") || (lines[*j].trim().is_empty() && lines.get(j + 1).is_none_or(|l| l.trim().is_empty()));
    let limit = lines.len().min(i + LINES);
    i..(i + 1..limit).find(ends).unwrap_or(limit)
}

/// What pytest puts in the title of a section: `____ test_total ____`, `_ ERROR at setup of test_total _`.
fn title(line: &str) -> Option<&str> {
    let name = line.trim().strip_prefix('_')?.strip_suffix('_')?.trim_matches('_').strip_prefix(' ')?.strip_suffix(' ')?;
    let name = name.strip_prefix("ERROR at ").and_then(|l| l.split_once(" of ")).map_or(name, |(_, name)| name);
    Some(name.strip_prefix("ERROR collecting ").unwrap_or(name)).filter(|n| n.contains(char::is_alphanumeric))
}

/// A failed test, or a file that could not be read, as pytest tells it: a titled section whose lines marked `E`
/// say what went wrong. Those are what is kept of it, with what led to them.
fn section(lines: &[String], i: usize) -> Option<Break> {
    let what = title(&lines[i])?.to_owned();
    let end = (i + 1..lines.len()).find(|j| title(&lines[*j]).is_some() || lines[*j].starts_with("====")).unwrap_or(lines.len());
    let (at, why) = (i + 1..end).find_map(|j| Some((j, lines[j].strip_prefix("E  ")?.trim().to_owned())))?;
    let from = i.max(at.saturating_sub(LINES / 2));
    Some(Break { kind: Kind::Test, what, why, lines: from..end.min(from + LINES) })
}

/// A failed test, as Vitest and Jest (`FAIL file > test`), Rust (`thread 'test' panicked at`) and pytest's
/// summary (`FAILED file::test - why`, `ERROR file.py - why`) name it.
fn test(lines: &[String], i: usize) -> Option<Break> {
    let line = lines[i].trim();
    let (what, why) = if let Some(name) = line.strip_prefix("FAIL ") {
        (name.rsplit(" > ").next().unwrap_or(name).trim().to_owned(), after(lines, i))
    } else if line.starts_with("thread 'main'") {
        return None;
    } else if let Some((name, _)) = line.strip_prefix("thread '").filter(|l| l.contains(" panicked at ")).and_then(|l| l.split_once('\'')) {
        (name.to_owned(), after(lines, i))
    } else {
        let failed = line.strip_prefix("FAILED ").filter(|l| l.contains("::"));
        let unread = || line.strip_prefix("ERROR ").filter(|l| l.split(' ').next().is_some_and(|w| w.contains(".py")));
        let said = failed.or_else(unread)?;
        let (name, why) = said.split_once(" - ").unwrap_or((said, ""));
        (name.to_owned(), why.to_owned())
    };
    Some(Break { kind: Kind::Test, what, why, lines: block(lines, i) })
}

/// Code refused, as rustc and clippy (`error: why`, then `--> where`), TypeScript (`where error TS1: why`) and
/// esbuild (`✘ [ERROR] why`, then `where:` on a line of its own) say it.
fn refused(lines: &[String], i: usize) -> Option<Break> {
    let line = lines[i].trim();
    let (what, why) = if let Some(at) = line.find("error TS") {
        (line[..at].trim_end_matches([' ', '-', ':']).to_owned(), line[at..].split_once(": ")?.1.to_owned())
    } else if let Some(why) = line.strip_prefix("✘ [ERROR] ") {
        let place = |l: &&String| l.starts_with("    ") && l.ends_with(':') && l.matches(':').count() >= 3;
        let at = lines[i + 1..].iter().take(LINES).take_while(|l| !l.starts_with('✘')).find(place);
        (at.map(|l| l.trim().trim_end_matches(':').to_owned()).unwrap_or_default(), why.to_owned())
    } else {
        let why = line.strip_prefix("error").filter(|l| l.starts_with(':') || l.starts_with('['))?.split_once(": ")?.1;
        (lines.get(i + 1)?.trim().strip_prefix("--> ")?.to_owned(), why.to_owned())
    };
    Some(Break { kind: Kind::Code, what, why, lines: block(lines, i) })
}

/// A line that says an error by its first word (`Error: …`, `fatal: …`, `ValueError: …`, pytest's
/// `E   ImportError: …`), or a program's panic.
fn message(lines: &[String], i: usize) -> Option<Break> {
    if lines[i].starts_with("thread 'main'") && lines[i].contains(" panicked at ") {
        return Some(Break { kind: Kind::Message, what: String::new(), why: after(lines, i), lines: block(lines, i) });
    }
    let (word, why) = lines[i].strip_prefix("E  ").unwrap_or(&lines[i]).trim().split_once(": ")?;
    let names = matches!(word.to_ascii_lowercase().as_str(), "error" | "fatal")
        || (word.ends_with("Error") || word.ends_with("Exception")) && !word.contains(' ');
    // What led to it is above the last message.
    names.then(|| Break { kind: Kind::Message, what: String::new(), why: why.trim().to_owned(), lines: i.saturating_sub(8)..i + 1 })
}

/// How a run went, in a sentence a person reads first. `log` is what was read of what it printed, once it was.
pub fn verdict(run: &Run, log: Option<&[LogRecord]>, breaks: &[Break]) -> String {
    if run.machine_failure() {
        return tr("The machine failed, not the code. Running it again is right.").into();
    }
    match run.outcome() {
        Outcome::Waiting => tr("It is waiting for its turn.").into(),
        Outcome::Active => tr("It is running.").into(),
        Outcome::Passed => tr("It passed.").into(),
        Outcome::Reused => tr("It did not run again: the same code had passed already.").into(),
        Outcome::NotRun => tr("It never ran.").into(),
        Outcome::Stopped if run.state_text() == "cancelled" => tr("Someone stopped it before it ended.").into(),
        Outcome::Stopped => tr("It was stopped before it ended.").into(),
        Outcome::Unknown => tr("It did not pass, and FORJEN does not know why.").into(),
        Outcome::Failed => broke(log, breaks),
    }
}

/// What a failed run says of itself: how much broke, or why that is not known.
fn broke(log: Option<&[LogRecord]>, breaks: &[Break]) -> String {
    match (breaks.first().map(|b| b.kind), log) {
        (Some(Kind::Test), _) => trn(breaks.len(), "{n} test failed.", "{n} tests failed."),
        (Some(Kind::Code), _) => trn(breaks.len(), "{n} error in the code.", "{n} errors in the code."),
        (Some(Kind::Message), _) => tr("It ended with an error.").into(),
        (None, None) => tr("It failed.").into(),
        (None, Some([])) => tr("It failed, and nothing it printed was kept.").into(),
        (None, Some(_)) => tr("It failed. FORJEN could not tell where from what it printed.").into(),
    }
}

/// What to hand an agent so that it can start: which run, on which code, all that broke and what was printed
/// of the one a person looks at.
pub fn handover(machine: &Machine, run: &Run, breaks: &[Break], which: usize, log: &[LogRecord]) -> String {
    let all: String =
        breaks.iter().map(|b| b.told()).map(|(name, more)| format!("- {name}{}{more}\n", if more.is_empty() { "" } else { ": " })).collect();
    let lines = breaks.get(which).map_or(log.len().saturating_sub(LINES)..log.len(), |b| b.lines.clone());
    let said: Vec<String> = log.get(lines).unwrap_or_default().iter().map(|r| plain(&r.text)).collect();
    let (code, id) = (&run.code, fmt::short_id(&run.id));
    let remote: String = machine.args().iter().map(|a| format!(" {a}")).collect();
    let dirty = if code.dirty { tr(", with changes not committed") } else { "" };
    trf!(
        "The run \"{label}\" failed in {repo} on {branch} (commit {commit}{dirty}).\nWorking tree: {worktree}\n\n{all}\n```\n{said}\n```\n\nEverything it printed: forjen runs logs {id}{remote}\n",
        label = run.label,
        repo = code.repo,
        branch = code.branch,
        commit = fmt::short_id(&code.commit),
        dirty = dirty,
        worktree = code.worktree,
        all = all,
        said = said.join("\n"),
        id = id,
        remote = remote
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(text: &str) -> Vec<LogRecord> {
        text.lines().map(|l| LogRecord { seq: None, ms: 0, stream: "out".into(), text: l.into() }).collect()
    }

    fn said(text: &str) -> Vec<(Kind, String, String)> {
        read(&log(text)).into_iter().map(|b| (b.kind, b.what, b.why)).collect()
    }

    #[test]
    fn colours_of_a_terminal_are_left_out() {
        assert_eq!(plain("\u{1b}[31m\u{1b}[1mred\u{1b}[0m and plain"), "red and plain");
    }

    #[test]
    fn failed_tests_are_named_with_what_was_said_of_each() {
        let vitest = "ERROR ReferenceError: noise of a test that passed\n \u{1b}[41m FAIL \u{1b}[49m |web| src/cart.spec.ts > cart > adds up\nAssertionError: expected 1 to be 2\n\n- 2\n+ 1\n\n⎯⎯⎯⎯[1/2]⎯\n FAIL  src/cart.spec.ts > cart > empties\nTypeError: no\n";
        let found = read(&log(vitest));
        assert_eq!(
            found.iter().map(|b| (b.what.as_str(), b.why.as_str())).collect::<Vec<_>>(),
            [("adds up", "AssertionError: expected 1 to be 2"), ("empties", "TypeError: no")]
        );
        assert_eq!(found[0].lines, 1..7);
        let rust = "test a ... ok\nthread 'limits::burst' (12) panicked at src/l.rs:88:9:\nassertion failed: x\n  left: 200\n";
        assert_eq!(said(rust), [(Kind::Test, "limits::burst".into(), "assertion failed: x".into())]);
        let pytest = "FAILED tests/test_a.py::test_total - assert 1 == 2\nFAILED (failures=1)\n";
        assert_eq!(said(pytest), [(Kind::Test, "tests/test_a.py::test_total".into(), "assert 1 == 2".into())]);
    }

    #[test]
    fn tests_that_share_an_error_share_its_lines_and_a_program_that_panics_is_not_a_test() {
        let found = read(&log(" FAIL  a.ts > one\n FAIL  a.ts > two\nAssertionError: no\n"));
        assert_eq!(
            found.iter().map(|b| (b.why.as_str(), b.lines.clone())).collect::<Vec<_>>(),
            [("AssertionError: no", 0..3), ("AssertionError: no", 1..3)]
        );
        assert_eq!(said("thread 'main' (1) panicked at src/main.rs:3:\nno config\n"), [(Kind::Message, String::new(), "no config".into())]);
    }

    #[test]
    fn refused_code_says_where_and_what_follows_from_it_is_not_another_error() {
        let clippy = "error: redundant closure\n   --> src/o.rs:212:43\n    |\n\nerror: could not compile `lab` (lib) due to 1 previous error\n";
        assert_eq!(said(clippy), [(Kind::Code, "src/o.rs:212:43".into(), "redundant closure".into())]);
        let typescript = "src/a.ts:3:7 - error TS2322: Type 'string' is not assignable.\n";
        assert_eq!(said(typescript), [(Kind::Code, "src/a.ts:3:7".into(), "Type 'string' is not assignable.".into())]);
        let esbuild = "✘ [ERROR] TS2741: Property 'x' is missing. [plugin angular-compiler]\n\n    src/a.ts:10:6:\n      10 │ const A = {\n";
        assert_eq!(said(esbuild), [(Kind::Code, "src/a.ts:10:6".into(), "TS2741: Property 'x' is missing. [plugin angular-compiler]".into())]);
    }

    #[test]
    fn what_pytest_says_in_a_section_is_kept_from_the_lines_it_marks() {
        let sections = "=== FAILURES ===\n____ test_total[a-b] ____\n\n    def test_total():\n\n\n>       assert 1 == 2\nE       assert 1 == 2\n\ntests/a.py:3: AssertionError\n_ _ _ _ _ _\n_ ERROR at setup of test_other _\nE       NameError: name 'x'\n__ ERROR collecting tests/b.py __\nE   ImportError: no\n==== short test summary info ====\nFAILED tests/a.py::test_total[a-b] - assert 1 == 2\n";
        let found = read(&log(sections));
        assert_eq!(
            found.iter().map(|b| (b.what.as_str(), b.why.as_str(), b.lines.clone())).collect::<Vec<_>>(),
            [("test_total[a-b]", "assert 1 == 2", 1..11), ("test_other", "NameError: name 'x'", 11..13), ("tests/b.py", "ImportError: no", 13..15)]
        );
        let summary = "FAILED tests/a.py::test_total\nERROR tests/b.py - ImportError: no\nERROR nothing.toml found\n";
        assert_eq!(
            said(summary),
            [(Kind::Test, "tests/a.py::test_total".into(), String::new()), (Kind::Test, "tests/b.py".into(), "ImportError: no".into())]
        );
        let import = "ImportError while loading conftest '/w/tests/conftest.py'.\nsrc/main.py:28: in <module>\nE   ModuleNotFoundError: No module named 'src.x'\nexited 4\n";
        assert_eq!(said(import), [(Kind::Message, String::new(), "No module named 'src.x'".into())]);
    }

    #[test]
    fn without_either_the_last_error_said_is_quoted_and_a_log_without_one_has_none() {
        let emulator = "Error: first\ni  shutting down\nError: Could not start, port taken.\n[ELIFECYCLE] Test failed. See above for more details.\n";
        assert_eq!(said(emulator), [(Kind::Message, String::new(), "Could not start, port taken.".into())]);
        assert_eq!(said("all good\nerrors: none: here\n"), []);
    }

    #[test]
    fn a_run_is_told_by_whose_problem_it_is_and_handed_over_with_its_code() {
        let run = |json: &str| serde_json::from_str::<Run>(json).unwrap();
        let machine = run(r#"{"id":"a1b2","state":"failed","class":"oom-confirmed"}"#);
        assert!(verdict(&machine, None, &[]).starts_with("The machine failed"));
        let failed = run(
            r#"{"id":"a1b2c3d4e5","state":"failed","class":"code","label":"test","code":{"repo":"api","branch":"fix","commit":"29bea771a4","worktree":"/w","dirty":true}}"#,
        );
        let log = log("ok\nthread 'a' panicked at x:\nboom\n");
        let breaks = read(&log);
        assert_eq!(verdict(&failed, Some(&log), &breaks), "1 test failed.");
        assert_eq!(verdict(&failed, None, &[]), "It failed.", "nothing is said of a log that was not read");
        assert!(verdict(&failed, Some(&[]), &[]).contains("nothing it printed was kept"));
        let text = handover(&Machine::Remote("build-box".into()), &failed, &breaks, 0, &log);
        assert!(
            text.contains("in api on fix")
                && text.contains("- a: boom\n")
                && text.contains("not committed")
                && text.contains("--remote build-box")
                && text.contains("boom")
                && !text.contains("\nok\n"),
            "{text}"
        );
    }
}
