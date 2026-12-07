//! Findings of external linters: read from their reports, never produced here. Only the new ones block.
//!
//! A finding's identity is the tool, the rule, the file it comes from and the text of the line it sits
//! on — never the line number, so code that shifts or moves keeps its findings.

use std::collections::BTreeMap;

use forjen_contract::finding::{Finding, State, ToolFinding};
use forjen_contract::profile::FindingsFormat;
use serde_json::Value;

use crate::change::Change;
use crate::diff::Tree;

/// Parses a report. `root` is the absolute path of the repository, used to make paths relative.
pub fn parse(
    tool: &str,
    format: FindingsFormat,
    report: &str,
    root: &str,
) -> Result<Vec<ToolFinding>, String> {
    let mut out = match format {
        FindingsFormat::Sarif => sarif(tool, report, root)?,
        FindingsFormat::EslintJson => eslint(tool, report, root)?,
        FindingsFormat::CargoJson => cargo(tool, report, root),
    };
    out.sort();
    out.dedup();
    Ok(out)
}

fn relative(path: &str, root: &str) -> String {
    let path = path.strip_prefix("file://").unwrap_or(path);
    let root = root.trim_end_matches('/');
    path.strip_prefix(root)
        .map_or(path, |rest| rest.trim_start_matches('/'))
        .trim_start_matches("./")
        .replace('\\', "/")
}

fn text<'a>(value: &'a Value, path: &[&str]) -> &'a str {
    path.iter()
        .try_fold(value, |v, key| v.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn sarif(tool: &str, report: &str, root: &str) -> Result<Vec<ToolFinding>, String> {
    let json: Value = serde_json::from_str(report)
        .map_err(|e| format!("{tool}: the report is not SARIF: {e}"))?;
    let mut out = Vec::new();
    for run in json
        .get("runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for result in run
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(location) = result
                .get("locations")
                .and_then(Value::as_array)
                .and_then(|l| l.first())
            else {
                continue;
            };
            let physical = location.get("physicalLocation").unwrap_or(&Value::Null);
            let path = relative(text(physical, &["artifactLocation", "uri"]), root);
            if path.is_empty() {
                continue;
            }
            out.push(ToolFinding {
                tool: tool.into(),
                rule: text(result, &["ruleId"]).to_string(),
                path,
                line: physical
                    .get("region")
                    .and_then(|r| r.get("startLine"))
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u32,
                message: text(result, &["message", "text"])
                    .chars()
                    .take(300)
                    .collect(),
                level: match text(result, &["level"]) {
                    "" => "warning".into(),
                    level => level.into(),
                },
            });
        }
    }
    Ok(out)
}

fn eslint(tool: &str, report: &str, root: &str) -> Result<Vec<ToolFinding>, String> {
    let json: Value = serde_json::from_str(report)
        .map_err(|e| format!("{tool}: the report is not ESLint JSON: {e}"))?;
    let mut out = Vec::new();
    for file in json.as_array().into_iter().flatten() {
        let path = relative(text(file, &["filePath"]), root);
        for message in file
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            out.push(ToolFinding {
                tool: tool.into(),
                rule: match text(message, &["ruleId"]) {
                    "" => "parse-error".into(),
                    rule => rule.into(),
                },
                path: path.clone(),
                line: message.get("line").and_then(Value::as_u64).unwrap_or(1) as u32,
                message: text(message, &["message"]).chars().take(300).collect(),
                level: if message.get("severity").and_then(Value::as_u64) == Some(2) {
                    "error".into()
                } else {
                    "warning".into()
                },
            });
        }
    }
    Ok(out)
}

/// `cargo … --message-format=json`: one JSON object per line; other lines are ignored.
fn cargo(tool: &str, report: &str, root: &str) -> Vec<ToolFinding> {
    let mut out = Vec::new();
    for line in report.lines() {
        let Ok(json) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if text(&json, &["reason"]) != "compiler-message" {
            continue;
        }
        let message = json.get("message").unwrap_or(&Value::Null);
        let rule = text(message, &["code", "code"]);
        let primary = message
            .get("spans")
            .and_then(Value::as_array)
            .and_then(|spans| {
                spans
                    .iter()
                    .find(|s| s.get("is_primary").and_then(Value::as_bool) == Some(true))
            });
        let (Some(span), false) = (primary, rule.is_empty()) else {
            continue;
        };
        out.push(ToolFinding {
            tool: tool.into(),
            rule: rule.into(),
            path: relative(text(span, &["file_name"]), root),
            line: span.get("line_start").and_then(Value::as_u64).unwrap_or(1) as u32,
            message: text(message, &["message"]).chars().take(300).collect(),
            level: text(message, &["level"]).into(),
        });
    }
    out
}

fn rule_id(finding: &ToolFinding) -> String {
    format!("{}:{}", finding.tool, finding.rule)
}

fn as_finding(finding: &ToolFinding) -> Finding {
    let mut out = Finding::new(
        &rule_id(finding),
        &finding.path,
        finding.line,
        "",
        State::New,
    );
    out.detail = finding.message.clone();
    out
}

/// New findings when the tool only ran on the head: the ones on lines the change wrote.
pub fn new_by_lines(head: &[ToolFinding], change: &Change) -> Vec<Finding> {
    let touched = change.touched();
    head.iter()
        .filter(|f| touched.contains(&f.path) && change.edits(&f.path, f.line, f.line))
        .map(as_finding)
        .collect()
}

/// New findings when the tool ran on both sides: the head findings whose identity the base did not have.
/// Identities are counted, so a second instance of the same problem on an identical line is new.
pub fn new_by_identity(
    base: &[ToolFinding],
    head: &[ToolFinding],
    change: &Change,
    base_text: &Tree,
    head_text: &Tree,
) -> Vec<Finding> {
    let line_of = |tree: &Tree, path: &str, line: u32| -> String {
        tree.get(path)
            .and_then(|t| t.lines().nth(line.saturating_sub(1) as usize))
            .map_or(String::new(), |l| l.trim().to_string())
    };
    let mut budget: BTreeMap<(String, String, String), u32> = BTreeMap::new();
    for finding in base {
        *budget
            .entry((
                rule_id(finding),
                finding.path.clone(),
                line_of(base_text, &finding.path, finding.line),
            ))
            .or_default() += 1;
    }
    let mut out = Vec::new();
    for finding in head {
        let origin = change
            .base_path(&finding.path)
            .unwrap_or(&finding.path)
            .to_string();
        let key = (
            rule_id(finding),
            origin,
            line_of(head_text, &finding.path, finding.line),
        );
        match budget.get_mut(&key) {
            Some(left) if *left > 0 => *left -= 1,
            _ => out.push(as_finding(finding)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff;

    const SARIF: &str = r#"{"version":"2.1.0","runs":[{"results":[
      {"ruleId":"F401","level":"error","message":{"text":"unused import"},
       "locations":[{"physicalLocation":{"artifactLocation":{"uri":"file:///repo/src/a.py"},"region":{"startLine":3}}}]},
      {"ruleId":"E501","message":{"text":"line too long"},
       "locations":[{"physicalLocation":{"artifactLocation":{"uri":"src/b.py"},"region":{"startLine":1}}}]}]}]}"#;

    #[test]
    fn reads_the_three_formats() {
        let found = parse("ruff", FindingsFormat::Sarif, SARIF, "/repo").unwrap();
        assert_eq!(
            found
                .iter()
                .map(|f| (f.rule.as_str(), f.path.as_str(), f.line))
                .collect::<Vec<_>>(),
            [("E501", "src/b.py", 1), ("F401", "src/a.py", 3)]
        );
        let eslint = r#"[{"filePath":"/repo/web/a.ts","messages":[{"ruleId":"no-console","severity":2,"message":"no","line":4},{"ruleId":null,"severity":2,"message":"Parsing error","line":1}]}]"#;
        let found = parse("eslint", FindingsFormat::EslintJson, eslint, "/repo").unwrap();
        assert_eq!(
            found.iter().map(|f| f.rule.as_str()).collect::<Vec<_>>(),
            ["no-console", "parse-error"]
        );
        let cargo = "noise\n{\"reason\":\"compiler-message\",\"message\":{\"code\":{\"code\":\"clippy::needless_return\"},\"level\":\"warning\",\"message\":\"unneeded\",\"spans\":[{\"is_primary\":true,\"file_name\":\"src/lib.rs\",\"line_start\":9}]}}\n{\"reason\":\"build-finished\"}\n";
        let found = parse("clippy", FindingsFormat::CargoJson, cargo, "/repo").unwrap();
        assert_eq!(
            (
                found[0].rule.as_str(),
                found[0].path.as_str(),
                found[0].line
            ),
            ("clippy::needless_return", "src/lib.rs", 9)
        );
        assert!(parse("x", FindingsFormat::Sarif, "not json", "/repo").is_err());
    }

    fn at(path: &str, line: u32) -> ToolFinding {
        ToolFinding {
            tool: "t".into(),
            rule: "R1".into(),
            path: path.into(),
            line,
            message: String::new(),
            level: "error".into(),
        }
    }

    #[test]
    fn findings_survive_shifts_and_moves_but_not_copies() {
        let base: Tree = [("a.py".to_string(), "import os\nx = 1\n".to_string())].into();
        let head: Tree = [(
            "b.py".to_string(),
            "# header\n\nimport os\nx = 1\nimport os\n".to_string(),
        )]
        .into();
        let change = diff::compare(&base, &head);
        assert_eq!(change.renames["b.py"], "a.py");
        let fresh = new_by_identity(
            &[at("a.py", 1)],
            &[at("b.py", 3), at("b.py", 5)],
            &change,
            &base,
            &head,
        );
        assert_eq!(
            fresh.iter().map(|f| f.line).collect::<Vec<_>>(),
            [5],
            "the moved one is old; its copy is new"
        );
        assert_eq!(fresh[0].rule, "t:R1");
        let by_lines = new_by_lines(&[at("b.py", 3), at("b.py", 5), at("other.py", 1)], &change);
        assert_eq!(
            by_lines.iter().map(|f| f.line).collect::<Vec<_>>(),
            [5],
            "line 3 was not written by the change"
        );
    }
}
