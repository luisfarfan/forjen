//! The static gate replayed over the last commits: what it would have said about each, judged as that
//! commit against its parent. For calibrating a policy on a project's own history before it blocks
//! anything. Nothing is checked out and nothing of the project is run.

use std::collections::BTreeMap;
use std::path::PathBuf;

use forjen_contract::exit;
use forjen_contract::report::{BacktestCommit, BacktestReport, Tool, Verdict};

use crate::context::{self, Ctx, VERSION};
use crate::engine::Never;
use crate::verify::{Alone, Options, Verifier};

pub struct Args {
    pub last: u32,
    pub profile: Option<PathBuf>,
    pub json: bool,
}

fn judge(ctx: &Ctx, commit: &str, parent: &str, subject: &str, profile: Option<PathBuf>) -> BacktestCommit {
    let profile = context::Given { path: profile, sha256: None };
    let opts = Options { static_only: true, head: Some(commit.to_string()), base: Some(parent.to_string()), profile, ..Options::default() };
    let report = Verifier { ctx, exec: &Never, home: context::home(), opts, record: &Alone }.verify();
    let mut by_rule: BTreeMap<String, u32> = BTreeMap::new();
    for finding in report.quality.findings.iter().filter(|f| f.blocks()) {
        *by_rule.entry(finding.rule.clone()).or_default() += 1;
    }
    BacktestCommit {
        commit: commit.to_string(),
        base: parent.to_string(),
        subject: subject.to_string(),
        verdict: report.verdict,
        findings: by_rule.values().sum(),
        by_rule,
        reasons: if report.verdict == Verdict::Unable { report.reasons } else { Vec::new() },
    }
}

pub fn run(ctx: &Ctx, args: Args) -> Result<i32, String> {
    let repo = ctx.repo.as_ref().ok_or("backtest reads history: it needs a git repository")?;
    let history = repo.history(args.last);
    if history.is_empty() {
        return Err("no commit with a parent to judge here".into());
    }
    let commits: Vec<BacktestCommit> =
        history.iter().map(|(commit, parent, subject)| judge(ctx, commit, parent, subject, args.profile.clone())).collect();
    let count = |verdict: Verdict| commits.iter().filter(|c| c.verdict == verdict).count() as u32;
    let mut by_rule: BTreeMap<String, u32> = BTreeMap::new();
    for (rule, found) in commits.iter().flat_map(|c| &c.by_rule) {
        *by_rule.entry(rule.clone()).or_default() += found;
    }
    let report = BacktestReport {
        schema: forjen_contract::SCHEMA,
        tool: Tool { name: "forjen".into(), version: VERSION.into() },
        pass: count(Verdict::Pass),
        fail: count(Verdict::Fail),
        unable: count(Verdict::Unable),
        by_rule,
        commits,
    };
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print!("{}", text(&report));
    }
    Ok(exit::PASS)
}

fn text(report: &BacktestReport) -> String {
    let mut out = String::new();
    for commit in &report.commits {
        let verdict = match commit.verdict {
            Verdict::Pass => "pass  ",
            Verdict::Fail => "FAIL  ",
            Verdict::Unable => "unable",
        };
        let subject: String = commit.subject.chars().take(60).collect();
        let rules = commit.by_rule.iter().map(|(rule, found)| format!("{rule} {found}")).collect::<Vec<_>>().join(", ");
        let why = if commit.verdict == Verdict::Unable { commit.reasons.join("; ") } else { rules };
        out.push_str(&format!(
            "{verdict} {}  {subject}{}\n",
            &commit.commit[..commit.commit.len().min(9)],
            if why.is_empty() { String::new() } else { format!("  [{why}]") }
        ));
    }
    let total = report.commits.len();
    out.push_str(&format!(
        "\n{total} commit(s): {} would pass, {} would be stopped, {} could not be judged\n",
        report.pass, report.fail, report.unable
    ));
    let mut rules: Vec<(&String, &u32)> = report.by_rule.iter().collect();
    rules.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (rule, found) in rules {
        out.push_str(&format!("  {rule:<24}{found}\n"));
    }
    out
}
