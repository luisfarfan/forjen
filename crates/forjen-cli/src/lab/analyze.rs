//! `forjen lab analyze` and `forjen lab opportunities`: the report of the sessions and runs kept, and the
//! changes to a pack's skills it points to. Each finding says whether it was measured or only goes
//! together with something; an association is never shown as a cause.

use forjen_contract::exit;
use forjen_contract::lab::{Basis, LabReport, OpportunityList};
use forjen_lab::opportunity::{self, Thresholds};

use crate::context::{self, VERSION};

pub(crate) fn report(since_days: f64) -> Result<LabReport, String> {
    let sessions = super::recent(since_days);
    let runs = crate::runs::since(forjen_engine::sys::now() - since_days * 86_400.0)?;
    Ok(forjen_lab::analyze::report(&sessions, &runs, VERSION))
}

fn tokens(n: u64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.1}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

fn print(report: &LabReport) {
    let t = &report.totals;
    println!(
        "{} session(s), {} run(s) from {} to {}: {:.1}h of sessions, {} tokens, {} command(s), {} verification(s), {} tool error(s).",
        t.sessions,
        t.runs,
        context::stamp(report.from),
        context::stamp(report.to),
        t.seconds / 3600.0,
        tokens(t.tokens.total()),
        t.commands,
        t.verifications,
        t.tool_errors
    );
    for (title, list) in [("Models", &report.models), ("Skills", &report.skills)] {
        if !list.is_empty() {
            println!("\n{title}:");
        }
        for usage in list.iter().take(15) {
            println!(
                "  {:<32} {:>5} session(s) {:>9} tokens  {} with trouble",
                usage.name,
                usage.sessions,
                tokens(usage.tokens.total()),
                usage.troubled
            );
        }
    }
    if !report.insights.is_empty() {
        println!("\nFindings:");
    }
    for insight in &report.insights {
        let basis = match insight.basis {
            Basis::Measured => "measured",
            Basis::Association => "association, not a cause",
        };
        println!("  [{}] {} ({basis})", insight.kind, insight.summary);
        println!("      next: {}", insight.next);
        if !insight.evidence.is_empty() {
            println!("      evidence: {}", insight.evidence.join(", "));
        }
    }
    if !report.not_seen.is_empty() {
        println!("\nNot in this report: {}", report.not_seen.join("; "));
    }
}

pub fn analyze(since_days: f64, json: bool) -> Result<i32, String> {
    let report = report(since_days)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print(&report);
    }
    Ok(exit::PASS)
}

pub fn opportunities(pack: &str, source: Option<&std::path::Path>, since_days: f64, json: bool) -> Result<i32, String> {
    let files = match source {
        Some(dir) => crate::pack::source::read(dir)?,
        None => crate::pack::local_pack(pack)?,
    };
    let skills = super::skills_of(pack, &files);
    let report = report(since_days)?;
    let (list, left_out) = opportunity::find(&super::recent(since_days), &skills, &report.insights, &Thresholds::default());
    // The last list is kept, so that a proposal can name one by its number.
    let found = OpportunityList { schema: forjen_contract::SCHEMA, pack: pack.into(), opportunities: list.clone() };
    super::write_json(&super::dir().join("opportunities.json"), &found)?;
    let more = format!("{left_out} more repeated sequence(s), run by no more sessions than those listed, were left out");
    if json {
        println!("{}", serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?);
        // The document was released closed: what the list leaves out is said beside it.
        if left_out > 0 {
            eprintln!("forjen: {more}");
        }
        return Ok(exit::PASS);
    }
    if list.is_empty() {
        println!("Nothing in {} session(s) points to a change in the skills of {pack}.", report.totals.sessions);
    }
    for (index, found) in list.iter().enumerate() {
        let basis = if found.basis == Basis::Association { ", an association" } else { "" };
        println!("{:>3}. {:?} {}: {} ({} session(s){basis})", index + 1, found.kind, found.skills.join(" + "), found.summary, found.support);
    }
    if left_out > 0 {
        println!("\n{more}.");
    }
    if !list.is_empty() {
        println!("\nDraft one: forjen lab propose <number>. A draft changes nothing a repository uses.");
    }
    Ok(exit::PASS)
}
