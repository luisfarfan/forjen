//! Coverage reports: what a test run executed, per file and line, and the numbers built from it.
//!
//! Two formats are read, told apart by their first character: coverage.py JSON (`coverage json`) and LCOV.
//! Only the lines each report lists as executed or missing are used. A line a report does not list is not
//! executable as far as FORJEN knows (comments, signatures, lines excluded from measurement), and a file
//! the report does not name is not scored as uncovered: leaving a file out of coverage is a setting of the
//! coverage tool, which a project protects with `[[protected]]`.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::analysis::Entity;
use serde::Deserialize;

/// Executable lines of one file: the ones that ran and the ones that did not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub executed: BTreeSet<u32>,
    pub missing: BTreeSet<u32>,
}

/// A coverage report: repository-relative path → its executable lines.
pub type Report = BTreeMap<String, Lines>;

/// Both reports a judgement may use, and whether only coverage is to be judged.
#[derive(Clone, Debug, Default)]
pub struct Coverage {
    /// The report of the head.
    pub head: Report,
    /// The report the base's own run produced. Without it only the lines a change wrote are judged.
    pub base: Option<Report>,
    /// Judge only the coverage rules: `crap` and `diff-coverage`.
    pub only: bool,
}

/// Coverage rules, as they appear in findings.
pub const RULES: [&str; 2] = ["crap", "diff-coverage"];

#[derive(Deserialize)]
struct PyFile {
    #[serde(default)]
    executed_lines: Vec<u32>,
    #[serde(default)]
    missing_lines: Vec<u32>,
}

#[derive(Deserialize)]
struct PyReport {
    #[serde(default)]
    files: BTreeMap<String, PyFile>,
}

/// Reads a report. `root` is the absolute path of the repository: paths in the report are made relative to
/// it, whatever they were written as.
pub fn parse(text: &str, root: &str) -> Result<Report, String> {
    let mut report = Report::new();
    if text.trim_start().starts_with('{') {
        let parsed: PyReport = serde_json::from_str(text).map_err(|e| format!("not valid coverage JSON: {e}"))?;
        for (path, file) in parsed.files {
            let lines = report.entry(relative(&path, root)).or_default();
            lines.executed.extend(file.executed_lines);
            lines.missing.extend(file.missing_lines);
        }
    } else {
        lcov(text, root, &mut report)?;
    }
    Ok(report)
}

fn lcov(text: &str, root: &str, report: &mut Report) -> Result<(), String> {
    let mut current: Option<String> = None;
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if let Some(path) = line.strip_prefix("SF:") {
            let path = relative(path, root);
            report.entry(path.clone()).or_default();
            current = Some(path);
        } else if line == "end_of_record" {
            current = None;
        } else if let (Some(data), Some(path)) = (line.strip_prefix("DA:"), &current) {
            let mut parts = data.split(',');
            let (Some(at), Some(hits)) = (parts.next(), parts.next()) else {
                return Err(format!("LCOV line {}: {raw:?} is not a DA record", number + 1));
            };
            let (Ok(at), Ok(hits)) = (at.trim().parse::<u32>(), hits.trim().parse::<f64>()) else {
                return Err(format!("LCOV line {}: {raw:?} is not a DA record", number + 1));
            };
            let lines = report.entry(path.clone()).or_default();
            if hits > 0.0 {
                lines.executed.insert(at)
            } else {
                lines.missing.insert(at)
            };
        }
    }
    Ok(())
}

/// The path as the repository knows it: relative to its root, without `.` or `..` segments. A path that
/// leaves the repository is kept as written, so that it matches nothing.
pub fn relative(path: &str, root: &str) -> String {
    let joined = if path.starts_with('/') { path.to_string() } else { format!("{}/{path}", root.trim_end_matches('/')) };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let inside: Vec<&str> = root.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.len() > inside.len() && parts[..inside.len()] == inside[..] {
        return parts[inside.len()..].join("/");
    }
    path.to_string()
}

/// Share of the executable lines of the function's body that ran, 0 to 1. None when the report lists no
/// executable line there. Lines of nested functions count too: they are inside the span.
pub fn function_share(entity: &Entity, lines: &Lines) -> Option<f64> {
    let from = if entity.body_line == 0 { entity.line } else { entity.body_line };
    let hit = lines.executed.range(from..=entity.end).count();
    let total = hit + lines.missing.range(from..=entity.end).count();
    (total > 0).then(|| hit as f64 / total as f64)
}

/// Change risk of a function: `cc² (1 − cov)³ + cc`. Complex code is only as risky as it is untested.
pub fn crap(cyclomatic: u32, covered: f64) -> f64 {
    let cc = f64::from(cyclomatic);
    let score = cc * cc * (1.0 - covered).powi(3) + cc;
    (score * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_and_lcov_say_the_same() {
        let json = r#"{"files":{"app/a.py":{"executed_lines":[1,2],"missing_lines":[3]}}}"#;
        let lcov = "TN:\nSF:app/a.py\nDA:1,4\nDA:2,1,abc\nDA:3,0\nLF:3\nend_of_record\n";
        assert_eq!(parse(json, "/repo").unwrap(), parse(lcov, "/repo").unwrap());
    }

    #[test]
    fn repeated_lcov_records_merge() {
        let text = "SF:a.py\nDA:1,1\nend_of_record\nSF:a.py\nDA:2,0\nend_of_record\n";
        let report = parse(text, "/repo").unwrap();
        assert_eq!(report["a.py"].executed.len() + report["a.py"].missing.len(), 2);
    }

    #[test]
    fn paths_are_made_relative_to_the_root() {
        assert_eq!(relative("/repo/src/a.py", "/repo"), "src/a.py");
        assert_eq!(relative("./src/../src/a.py", "/repo"), "src/a.py");
        assert_eq!(relative("/repo/src/a.py", "/repo/"), "src/a.py");
        assert_eq!(relative("/other/src/a.py", "/repo"), "/other/src/a.py");
        assert_eq!(relative("/repository/a.py", "/repo"), "/repository/a.py");
        assert_eq!(relative("../a.py", "/repo"), "../a.py");
    }

    #[test]
    fn a_report_that_is_not_one_is_an_error() {
        assert!(parse("{not json", "/repo").is_err());
        assert!(parse("SF:a.py\nDA:x,1\n", "/repo").is_err());
    }

    #[test]
    fn crap_follows_the_formula() {
        assert_eq!(crap(5, 0.0), 30.0);
        assert_eq!(crap(5, 1.0), 5.0);
        assert_eq!(crap(3, 2.0 / 13.0), 8.45);
    }
}
