//! What a person (or an agent) reads: the reports as text.

use std::collections::BTreeSet;
use std::fmt::Write;

use forjen_contract::evidence::{CheckResult, CheckStatus, Scope};
use forjen_contract::finding::{Allowed, Finding, State};
use forjen_contract::pack::Remediation;
use forjen_contract::report::{CheckReport, PolicyDirection, Verdict, VerifyReport};

fn number(value: f64) -> String {
    if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.2}") }
}

fn short(rev: &str) -> &str {
    if rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()) { &rev[..9] } else { rev }
}

pub fn finding_line(f: &Finding) -> String {
    let place = if f.path.is_empty() { "(change)" } else { f.path.as_str() };
    let mut line = format!("{place}:{}", f.line);
    if !f.entity.is_empty() {
        let _ = write!(line, "  {}", f.entity);
    }
    let _ = write!(line, "  {}", f.rule);
    match (f.value, f.limit) {
        (Some(value), Some(limit)) => {
            let _ = write!(line, " {} (limit {})", number(value), number(limit));
        }
        (Some(value), None) => {
            let _ = write!(line, " {}", number(value));
        }
        _ => {}
    }
    match (f.state, f.before) {
        (State::New, _) => line.push_str(", new"),
        (State::NowExceeds, Some(before)) => {
            let _ = write!(line, ", was {} and within the limit", number(before));
        }
        (State::Grew, Some(before)) => {
            let _ = write!(line, ", was already {} and grew", number(before));
        }
        _ => {}
    }
    if let Some(origin) = &f.origin {
        let _ = write!(line, " (from {origin})");
    }
    if !f.detail.is_empty() {
        let _ = write!(line, " — {}", f.detail);
    }
    line
}

fn check_line(c: &CheckResult) -> String {
    let mark = match c.status {
        CheckStatus::Passed => "ok  ",
        CheckStatus::Failed => "FAIL",
        CheckStatus::Skipped => "-   ",
        _ => "??  ",
    };
    let status = serde_json::to_value(c.status).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    let mut line = format!("  {mark} {:<18} {status}", c.id);
    if c.reused {
        line.push_str(" (proven earlier on this same content)");
    } else if c.duration_ms > 0 {
        let _ = write!(line, " in {:.1}s", c.duration_ms as f64 / 1000.0);
    }
    if !c.required {
        line.push_str(" [advisory]");
    }
    if !c.reason.is_empty() {
        let _ = write!(line, " — {}", c.reason);
    }
    line
}

fn indent(text: &str, by: &str) -> String {
    text.lines().map(|l| format!("{by}{l}\n")).collect()
}

pub fn verify(report: &VerifyReport, remediation: &Remediation) -> String {
    let mut out = String::new();
    let verdict = match report.verdict {
        Verdict::Pass => "PASS",
        Verdict::Fail => "FAIL",
        Verdict::Unable => "UNABLE TO JUDGE (this is not a pass)",
    };
    let _ = writeln!(out, "forjen verify: {verdict}");
    let scope = if report.scope == Scope::Full { "full" } else { "partial" };
    if !report.head.is_empty() {
        let _ = writeln!(
            out,
            "  {} against base {} · {} code file(s) changed · {scope} run",
            short(&report.head),
            short(&report.base),
            report.quality.changed_files
        );
    }
    for reason in &report.reasons {
        let _ = writeln!(out, "  - {reason}");
    }
    let (blocking, allowed): (Vec<&Finding>, Vec<&Finding>) = report.quality.findings.iter().partition(|f| f.blocks());
    if !blocking.is_empty() {
        let _ = writeln!(out, "\nFindings this change introduced:");
        for finding in &blocking {
            let _ = writeln!(out, "  x {}", finding_line(finding));
        }
    }
    if !allowed.is_empty() {
        let _ = writeln!(out, "\nNoted, not blocking:");
        for finding in &allowed {
            let why = match &finding.allowed {
                Some(Allowed::Advisory { reason }) => format!("advisory: {reason}"),
                Some(Allowed::Exception { reason, owner, expires }) => format!("exception until {expires} by {owner}: {reason}"),
                None => String::new(),
            };
            let _ = writeln!(out, "  ~ {} [{why}]", finding_line(finding));
        }
    }
    if !report.checks.is_empty() {
        let _ = writeln!(out, "\nChecks:");
        for check in &report.checks {
            let _ = writeln!(out, "{}", check_line(check));
            if !check.output_tail.is_empty() {
                let lines: Vec<&str> = check.output_tail.lines().collect();
                let shown = &lines[lines.len().saturating_sub(25)..];
                out.push_str(&indent(&shown.join("\n"), "         | "));
            }
        }
    }
    let loosened: Vec<_> = report.policy.iter().filter(|d| d.direction == PolicyDirection::Loosens).collect();
    if !loosened.is_empty() {
        let _ = writeln!(out, "\nThe policy is loosened by this change:");
        for delta in loosened {
            let _ = writeln!(out, "  {}: {}", delta.what, delta.detail);
        }
    }
    for note in &report.quality.limitations {
        let _ = writeln!(out, "\nNot seen: {note}");
    }
    let rules: BTreeSet<&str> = blocking.iter().map(|f| f.rule.as_str()).collect();
    let known: Vec<&str> = rules.into_iter().filter(|r| remediation.contains_key(*r)).collect();
    if !known.is_empty() {
        let _ = writeln!(out, "\nHow to fix:");
        for rule in known {
            let _ = writeln!(out, "\n  {rule}");
            out.push_str(&indent(remediation[rule].trim(), "    "));
        }
    }
    if let Some(certification) = &report.certification {
        let _ = writeln!(out, "\nCertified: tree {} (commit {}).", short(&certification.tree), short(&certification.commit));
    }
    out
}

/// The shape of the code as a whole: how its measures are spread, what repeats and what goes in circles.
fn check_shape(report: &CheckReport, out: &mut String) {
    for (i, spread) in report.spread.iter().enumerate() {
        let _ = writeln!(
            out,
            "{:<12}{:<20} half within {}, nine in ten within {}, 99 in 100 within {}, the largest {}  ({} measured)",
            if i == 0 { "Spread" } else { "" },
            spread.metric,
            spread.p50,
            spread.p90,
            spread.p99,
            spread.max,
            spread.count
        );
    }
    if report.duplication_groups > 0 {
        let _ = writeln!(out, "{:<12}{} group(s) of repeated logic", "Duplication", report.duplication_groups);
    }
    for repeated in &report.repeated {
        let _ = writeln!(
            out,
            "{:<12}{}:{} is {}:{} again ({} lines)",
            "", repeated.path, repeated.line, repeated.other_path, repeated.other_line, repeated.lines
        );
    }
    if report.cycle_count > 0 {
        let _ = writeln!(out, "{:<12}{} group(s) of files that import each other in a circle", "Cycles", report.cycle_count);
    }
    for cycle in &report.cycles {
        let _ = writeln!(out, "{:<12}{}", "", cycle.join(" → "));
    }
}

pub fn check(report: &CheckReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "forjen check: {}", report.root);
    if let Some(head) = &report.head {
        let _ = writeln!(out, "  as it was at commit {}", head.get(..9).unwrap_or(head));
    }
    let _ = writeln!(out, "  read-only: nothing of this repository was executed\n");
    if report.stacks.is_empty() {
        let _ = writeln!(out, "Stacks      none recognized");
    }
    for (i, stack) in report.stacks.iter().enumerate() {
        let support = if stack.support == "certified" { "structural analysis" } else { "commands and linter findings only" };
        let _ = writeln!(
            out,
            "{:<12}{} ({}) · {support}",
            if i == 0 { "Stacks" } else { "" },
            stack.name,
            stack.evidence.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
        );
    }
    let code: Vec<String> = report
        .files
        .iter()
        .map(|(lang, files)| format!("{lang}: {files} files, {} lines", report.code_lines.get(lang).copied().unwrap_or(0)))
        .collect();
    let _ = writeln!(out, "{:<12}{}", "Code", if code.is_empty() { "nothing measurable found".to_string() } else { code.join(" · ") });
    for (i, proposal) in report.proposals.iter().enumerate() {
        let kind = serde_json::to_value(proposal.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let place = if proposal.cwd.is_empty() { String::new() } else { format!(" (in {})", proposal.cwd) };
        let _ = writeln!(out, "{:<12}{kind:<7} {}{place}  [{}]", if i == 0 { "Commands" } else { "" }, proposal.run, proposal.source);
    }
    if !report.absent.is_empty() {
        let _ = writeln!(out, "{:<12}no command found for: {}", "Missing", report.absent.join(", "));
    }
    if report.debt.is_empty() {
        let _ = writeln!(out, "{:<12}nothing over the limits", "Debt");
    } else {
        let summary: Vec<String> = report.debt.iter().map(|d| format!("{} {}", d.rule, d.count)).collect();
        let _ = writeln!(out, "{:<12}{}", "Debt", summary.join(" · "));
        let _ = writeln!(out, "{:<12}(existing code over its limits: it does not block; making it worse does)", "");
    }
    for (i, spot) in report.hotspots.iter().enumerate() {
        let _ = writeln!(
            out,
            "{:<12}{}:{} {}  {} {} (limit {}), {} recent changes",
            if i == 0 { "Hotspots" } else { "" },
            spot.path,
            spot.line,
            spot.entity,
            spot.metric,
            number(spot.value),
            number(spot.limit),
            spot.changes
        );
    }
    check_shape(report, &mut out);
    let harness = if report.harness.installed {
        "installed".to_string()
    } else {
        "not installed (forjen init --dry-run shows what it would write)".to_string()
    };
    let _ = writeln!(out, "{:<12}{harness}", "Harness");
    if !report.harness.instruction_files.is_empty() {
        let _ = writeln!(out, "{:<12}{}", "Agent files", report.harness.instruction_files.join(", "));
    }
    if let Some(largest) = report.harness.session_load.iter().max_by_key(|file| file.bytes) {
        let total: u64 = report.harness.session_load.iter().map(|file| file.bytes).sum();
        let files = report.harness.session_load.len();
        let _ = writeln!(out, "{:<12}{total} bytes in every session, {files} file(s); the largest: {} ({})", "Carried", largest.path, largest.bytes);
    }
    for warning in &report.harness.warnings {
        let _ = writeln!(out, "{:<12}{warning}", "Warning");
    }
    for note in &report.limitations {
        let _ = writeln!(out, "{:<12}{note}", "Note");
    }
    out
}
