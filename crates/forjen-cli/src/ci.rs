//! What a CI system shows beside the code: one annotation per finding, and the verdict as a summary of
//! the job. Only GitHub Actions is spoken here; anything else reads the JSON report.

use std::fmt::Write;
use std::io::Write as _;

use forjen_contract::evidence::CheckStatus;
use forjen_contract::finding::Finding;
use forjen_contract::report::{Verdict, VerifyReport};

use crate::render;

/// The most annotations one run writes: past this a job's log is noise, and the summary has them all.
const MAX_ANNOTATIONS: usize = 50;

/// Publishes a report where the CI system looks, when this is one. `to_stdout` is false when stdout
/// carries a document of its own.
pub fn publish(report: &VerifyReport, to_stdout: bool) {
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return;
    }
    if to_stdout {
        print!("{}", annotations(report));
    }
    // The summary is a convenience: a file that cannot be written changes no verdict.
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY")
        && let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(path)
    {
        let _ = file.write_all(summary(report).as_bytes());
    }
}

/// Text after the `::` of a workflow command. What a repository names (a path, a function) is data: it
/// must not be able to end the command or start another.
fn data(text: &str) -> String {
    text.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A")
}

/// A property of a workflow command.
fn property(text: &str) -> String {
    data(text).replace(':', "%3A").replace(',', "%2C")
}

pub fn annotations(report: &VerifyReport) -> String {
    let mut out = String::new();
    for finding in report.quality.findings.iter().take(MAX_ANNOTATIONS) {
        let level = if finding.blocks() { "error" } else { "warning" };
        let place = if finding.path.is_empty() { String::new() } else { format!("file={},line={},", property(&finding.path), finding.line.max(1)) };
        let _ = writeln!(out, "::{level} {place}title={}::{}", property(&format!("forjen [{}]", finding.rule)), data(&render::finding_line(finding)));
    }
    let left = report.quality.findings.len().saturating_sub(MAX_ANNOTATIONS);
    if left > 0 {
        let _ = writeln!(out, "::warning title=forjen::{left} more finding(s) are in the summary of the job");
    }
    out
}

/// A cell of a Markdown table.
fn cell(text: &str) -> String {
    // Text of the repository is text: it does not end a cell, and it does not become a link, an image or a tag.
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '|' | '[' | ']' | '`' | '*' | '_' => out.extend(['\\', c]),
            '<' => out.push_str("&lt;"),
            '\r' | '\n' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn findings_table(title: &str, findings: &[&Finding], out: &mut String) {
    if findings.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n**{title}**\n\n| Where | Rule | What |\n| --- | --- | --- |");
    for finding in findings {
        let place = if finding.path.is_empty() { "(change)".to_string() } else { format!("{}:{}", finding.path, finding.line) };
        let what = render::finding_line(finding);
        let what = what.split_once("  ").map_or(what.as_str(), |(_, rest)| rest);
        let _ = writeln!(out, "| {} | {} | {} |", cell(&place), cell(&finding.rule), cell(what));
    }
}

pub fn summary(report: &VerifyReport) -> String {
    let verdict = match report.verdict {
        Verdict::Pass => "pass",
        Verdict::Fail => "fail",
        Verdict::Unable => "unable to judge (this is not a pass)",
    };
    let mut out = format!("### forjen verify: {verdict}\n");
    for reason in &report.reasons {
        let _ = writeln!(out, "- {}", cell(reason));
    }
    let (blocking, allowed): (Vec<&Finding>, Vec<&Finding>) = report.quality.findings.iter().partition(|f| f.blocks());
    findings_table("Findings this change introduced", &blocking, &mut out);
    findings_table("Noted, not blocking", &allowed, &mut out);
    if !report.checks.is_empty() {
        let _ = writeln!(out, "\n| Check | Result | Seconds |\n| --- | --- | --- |");
        for check in &report.checks {
            let status = serde_json::to_value(check.status).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            let seconds = if check.reused { "reused".to_string() } else { format!("{:.1}", check.duration_ms as f64 / 1000.0) };
            let mark = if check.status == CheckStatus::Failed { "**" } else { "" };
            let _ = writeln!(out, "| {} | {mark}{}{mark} | {seconds} |", cell(&check.id), cell(&status));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use forjen_contract::finding::{Allowed, State};

    use super::*;

    fn report() -> VerifyReport {
        let mut blocking = Finding::new("cyclomatic", "src/a.py", 12, "run", State::New);
        (blocking.value, blocking.limit) = (Some(20.0), Some(15.0));
        let mut noted = Finding::new("diff-coverage", "src/b.py", 0, "", State::New);
        noted.allowed = Some(Allowed::Advisory { reason: "calibrating".into() });
        // A path chosen to break out of the annotation and of the table.
        let hostile = Finding::new("nesting", "a\n::error::owned|x,y:z.py", 3, "f", State::New);
        VerifyReport {
            schema: forjen_contract::SCHEMA,
            tool: forjen_contract::report::Tool { name: "forjen".into(), version: "0".into() },
            verdict: Verdict::Fail,
            exit_code: 1,
            scope: forjen_contract::evidence::Scope::Full,
            head: String::new(),
            base: String::new(),
            quality: forjen_contract::report::Quality { findings: vec![blocking, noted, hostile], ..Default::default() },
            checks: Vec::new(),
            absent: Vec::new(),
            policy: Vec::new(),
            reasons: vec!["2 finding(s) introduced".into()],
            certification: None,
        }
    }

    #[test]
    fn text_of_the_repository_stays_text_in_the_summary() {
        assert_eq!(cell("a|b"), "a\\|b");
        assert_eq!(cell("a\\|b"), "a\\\\\\|b", "an escape in the text does not undo the escape of the bar");
        assert_eq!(cell("![x](http://h/p.png) <img src=x>"), "!\\[x\\](http://h/p.png) &lt;img src=x>");
        assert_eq!(cell("one\ntwo"), "one two");
    }

    #[test]
    fn each_finding_is_an_annotation_at_its_line_and_what_blocks_is_an_error() {
        let text = annotations(&report());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "one line per finding, whatever its path holds: {text}");
        assert!(lines[0].starts_with("::error file=src/a.py,line=12,title=forjen [cyclomatic]::src/a.py:12  run  cyclomatic 20 (limit 15), new"));
        assert!(lines[1].starts_with("::warning file=src/b.py,line=1,title=forjen [diff-coverage]::"));
        assert!(lines[2].starts_with("::error file=a%0A%3A%3Aerror%3A%3Aowned|x%2Cy%3Az.py,line=3,"), "{}", lines[2]);
    }

    #[test]
    fn the_summary_says_the_verdict_and_tables_what_blocks_apart_from_what_does_not() {
        let text = summary(&report());
        assert!(text.starts_with("### forjen verify: fail\n- 2 finding(s) introduced\n"));
        assert!(
            text.contains("**Findings this change introduced**")
                && text.contains("| src/a.py:12 | cyclomatic | run  cyclomatic 20 (limit 15), new |")
        );
        assert!(text.contains("**Noted, not blocking**") && text.contains("| src/b.py:0 | diff-coverage |"));
        assert!(text.contains("a ::error::owned\\|x,y:z.py:3"), "a path cannot add rows or columns: {text}");
    }

    #[test]
    fn a_long_list_is_cut_in_the_log_and_says_so() {
        let mut report = report();
        report.quality.findings = (0..60).map(|i| Finding::new("params", "a.py", i, "f", State::New)).collect();
        let text = annotations(&report);
        assert_eq!(text.lines().count(), MAX_ANNOTATIONS + 1);
        assert!(text.ends_with("10 more finding(s) are in the summary of the job\n"));
    }
}
