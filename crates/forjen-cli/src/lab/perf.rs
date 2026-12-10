//! `forjen lab perf`, `forjen lab experiment`, `forjen lab export` and `forjen lab import`: how the work
//! uses the machines, read from the runs of the engine's ledger (this machine's and those `forjen runs
//! import` brought from others, CI's observed runs included) and the sessions the lab keeps (this
//! machine's and those imported here). It observes; it changes no limit and no pipeline.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::Path;

use forjen_contract::exit;
use forjen_contract::lab::Session;
use forjen_contract::perf::{AfterResult, ExperimentFile, ExperimentList, ExperimentVerdict, Group, ListedExperiment, PerfReport};
use forjen_lab::perf;

use crate::context::VERSION;

fn print_groups(title: &str, groups: &[Group]) {
    println!("{title}:");
    for g in groups.iter().take(8) {
        let key = if g.key.is_empty() { "(none)" } else { &g.key };
        let mut line = format!(
            "  {key}: {} run(s), {} failed, queue p50 {:.0}s p95 {:.0}s, run p50 {:.0}s p95 {:.0}s",
            g.runs, g.failed, g.queue_p50, g.queue_p95, g.run_p50, g.run_p95
        );
        if g.oom > 0 {
            line.push_str(&format!(", {} out of memory", g.oom));
        }
        if g.reused > 0 {
            line.push_str(&format!(", {} reused", g.reused));
        }
        if let Some(mb) = g.peak_rss_mb {
            line.push_str(&format!(", peak {mb} MB"));
        }
        if let Some(cpu) = g.cpu_seconds {
            line.push_str(&format!(", {cpu:.0} cpu-s"));
        }
        line.push_str(&storage(g));
        println!("{line}");
    }
}

/// Disk, temporary resources, what was left behind and what reuse saved, where there is any.
fn storage(g: &Group) -> String {
    let mut line = String::new();
    if let Some(mb) = g.min_host_disk_free_mb {
        line.push_str(&format!(", disk free down to {mb} MB"));
    }
    if let Some(mb) = g.resource_disk_mb.filter(|mb| *mb > 0) {
        line.push_str(&format!(", resources {mb} MB on disk"));
    }
    if let Some(mb) = g.resource_tmpfs_mb.filter(|mb| *mb > 0) {
        line.push_str(&format!(", {mb} MB in tmpfs"));
    }
    if g.temp_dirs > 0 {
        line.push_str(&format!(", {} temporary dir(s)", g.temp_dirs));
    }
    if g.cleanup_pending + g.resources_pending > 0 {
        line.push_str(&format!(", {} left to clean ({} resource(s) not released)", g.cleanup_pending, g.resources_pending));
    }
    if g.reused_seconds_saved > 0.0 {
        line.push_str(&format!(", reuse saved {:.0}s", g.reused_seconds_saved));
    }
    line
}

fn print_correlated(report: &PerfReport) {
    println!("By repository and branch (branch by digest):");
    for c in report.correlated.iter().take(10) {
        println!(
            "  {} {}: {} session(s) in {} worktree(s) ({:.1}h, {} rebase(s)), {} run(s) ({} failed), {} from CI ({} failed), REIN {} run(s) {} session(s), {} reused ({:.0}s saved)",
            c.repo,
            if c.branch.is_empty() { "(none)" } else { &c.branch },
            c.sessions,
            c.worktrees,
            c.session_seconds / 3600.0,
            c.rebases,
            c.runs,
            c.failed,
            c.ci_runs,
            c.ci_failed,
            c.rein_runs,
            c.rein_sessions,
            c.reused,
            c.reused_seconds_saved
        );
    }
}

fn print(report: &PerfReport) {
    println!(
        "{} machine(s), from {} to {}. Observed only: nothing here changes a limit or a pipeline.",
        report.machines.len(),
        crate::context::stamp(report.from),
        crate::context::stamp(report.to)
    );
    for dimension in perf::RUN_DIMENSIONS {
        print_groups(&format!("Runs by {dimension}"), &report.runs[*dimension]);
    }
    for dimension in perf::SESSION_DIMENSIONS {
        println!("Sessions by {dimension}:");
        for g in report.sessions[*dimension].iter().take(8) {
            let key = if g.key.is_empty() { "(none)" } else { &g.key };
            println!(
                "  {key}: {} session(s), {:.1}h, {} verification(s), {} rebase(s) ({:.0}s), {} out of memory",
                g.sessions,
                g.seconds / 3600.0,
                g.verifications,
                g.rebases,
                g.rebase_seconds,
                g.oom
            );
        }
    }
    print_correlated(report);
    println!("Critical paths:");
    for path in &report.critical {
        let chain: Vec<&str> = path.steps.iter().map(|s| s.label.as_str()).collect();
        println!("  {} {:.0}s ({:.0}s queued): {}", path.root, path.seconds, path.queued, chain.join(" → "));
    }
}

pub fn report(since_days: f64, json: bool) -> Result<i32, String> {
    let from = forjen_engine::sys::now() - since_days * 86_400.0;
    let (runs, resources) = (crate::runs::since(from)?, crate::runs::resources_since(from)?);
    let sessions = super::recent(since_days);
    let report = perf::report(&runs, &resources, &sessions, VERSION);
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print(&report);
    }
    Ok(exit::PASS)
}

/// Reads an experiment written down before. Too few runs is said, and is no result: exit 126.
/// An experiment file, read: the experiment and the digest of its text.
fn read_experiment(file: &Path) -> Result<(ExperimentFile, String), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let experiment: ExperimentFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((experiment, forjen_lab::proposal::sha256(&text)))
}

/// The experiment files of a directory, by name: `*.toml` directly in it, never followed links.
fn experiment_files(dir: &Path) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
        .filter(|(name, _)| name.ends_with(".toml"))
        .collect();
    files.sort();
    Ok(files)
}

pub fn experiment(file: &Path, since_days: f64, json: bool) -> Result<i32, String> {
    let (written, digest) = read_experiment(file)?;
    let experiment = written.experiment();
    let runs = crate::runs::since(forjen_engine::sys::now() - since_days * 86_400.0)?;
    let result = perf::experiment(&experiment, &runs, VERSION, &digest)?;
    // What happened after adoption is read beside the result and never changes how it ends: an `[after]`
    // that cannot be read is said as such.
    let after = written.after.as_ref().map(|s| perf::after(&experiment, s, &runs, VERSION, &digest));
    if json {
        println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
    } else {
        let median = |m: Option<f64>| m.map_or("-".to_string(), |v| format!("{v:.1}"));
        println!(
            "{}: {} baseline run(s) (median {}), {} candidate run(s) (median {}), {}: {}",
            experiment.name,
            result.baseline_runs,
            median(result.baseline_median),
            result.candidate_runs,
            median(result.candidate_median),
            experiment.metric,
            match result.verdict {
                ExperimentVerdict::InsufficientEvidence =>
                    format!("insufficient evidence: each side needs {} run(s) that passed", experiment.min_runs),
                ExperimentVerdict::NoDifference => format!("no difference the runs tell from chance (p = {:.3})", result.p.unwrap_or(1.0)),
                ExperimentVerdict::Lower => format!("lower with the candidate (p = {:.3})", result.p.unwrap_or(1.0)),
                ExperimentVerdict::Higher => format!("higher with the candidate (p = {:.3})", result.p.unwrap_or(1.0)),
            }
        );
        // `*_runs` counts the passes that have the measure; failures count every selected run that failed.
        let rate = |failed: u32, passed: u32| format!("{failed} failed beside {passed} measured pass(es)");
        println!(
            "  failures: baseline {}, candidate {}: {}",
            rate(result.baseline_failed, result.baseline_runs),
            rate(result.candidate_failed, result.candidate_runs),
            match (result.failure_verdict, result.failure_p) {
                (ExperimentVerdict::InsufficientEvidence, _) | (_, None) => "too few runs to tell".to_string(),
                (verdict, Some(p)) => format!("{} (p = {p:.3}, Fisher)", verdict_text(verdict)),
            }
        );
        if result.not_comparable > 0 {
            println!("  left out: {} run(s) whose {} the other side never had: not comparable", result.not_comparable, experiment.same.join(", "));
        }
        for confounder in &result.confounders {
            println!("  confounded by {confounder}");
        }
        match &after {
            Some(Ok(after)) => print_after(after),
            Some(Err(why)) => println!("  after adoption: not read: {why}"),
            None => {}
        }
    }
    Ok(if result.verdict == ExperimentVerdict::InsufficientEvidence { exit::UNABLE } else { exit::PASS })
}

fn print_after(after: &AfterResult) {
    let median = after.median.map_or("-".to_string(), |v| format!("{v:.1}"));
    println!("  after adoption: {} run(s) (median {median}) against the baseline: {}", after.runs, verdict_text(after.verdict));
}

/// One experiment file read from the runs: its result, its record, and what happened after adoption.
/// An `[after]` that cannot be read keeps the result and is said apart (the second value).
fn listed(name: String, path: &Path, runs: &[forjen_contract::run::RunView]) -> Result<(ListedExperiment, Option<String>), String> {
    let (written, digest) = read_experiment(path)?;
    let experiment = written.experiment();
    let result = perf::experiment(&experiment, runs, VERSION, &digest)?;
    let (after, problem) = match written.after.as_ref().map(|s| perf::after(&experiment, s, runs, VERSION, &digest)) {
        Some(Ok(after)) => (Some(after), None),
        Some(Err(why)) => (None, Some(format!("{name}: {why}"))),
        None => (None, None),
    };
    Ok((ListedExperiment { file: name, result, record: written.record, after }, problem))
}

fn print_listed(item: &ListedExperiment) {
    let r = &item.result;
    let status = item.record.as_ref().map(|x| x.status).unwrap_or_default();
    println!("\n{} [{}] {}: {}", item.file, status.name(), r.experiment.name, verdict_text(r.verdict));
    println!("  hypothesis: {}", r.experiment.hypothesis);
    println!("  measured: {}; baseline {} run(s), candidate {} run(s)", r.experiment.metric, r.baseline_runs, r.candidate_runs);
    let record = item.record.clone().unwrap_or_default();
    let fields = [
        ("owner", &record.owner),
        ("answers", &record.opportunity),
        ("change", &record.change),
        ("decision", &record.decision),
        ("rollback", &record.rollback),
    ];
    for (what, value) in fields.iter().filter(|(_, v)| !v.is_empty()) {
        println!("  {what}: {value}");
    }
    if !r.confounders.is_empty() {
        println!("  not a cause: confounded by {}", r.confounders.join("; "));
    }
    if let Some(after) = &item.after {
        print_after(after);
    }
}

/// `lab experiments DIR`: each experiment read from the runs, with where it stands.
pub fn experiments(dir: &Path, since_days: f64, json: bool) -> Result<i32, String> {
    let runs = crate::runs::since(forjen_engine::sys::now() - since_days * 86_400.0)?;
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for (name, path) in experiment_files(dir)? {
        match listed(name.clone(), &path, &runs) {
            Ok((item, problem)) => {
                found.push(item);
                problems.extend(problem);
            }
            Err(why) => problems.push(format!("{name}: {why}")),
        }
    }
    let list = ExperimentList { schema: forjen_contract::SCHEMA, forjen: VERSION.into(), experiments: found, problems };
    if json {
        println!("{}", serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?);
    } else {
        println!("{} experiment(s) in {}", list.experiments.len(), dir.display());
        list.experiments.iter().for_each(print_listed);
        for problem in &list.problems {
            println!("\nnot read: {problem}");
        }
    }
    Ok(if list.problems.is_empty() { exit::PASS } else { exit::UNABLE })
}

/// `lab bottlenecks`: where verification time goes, ranked, with what was already tried.
pub fn bottlenecks(since_days: f64, experiments: Option<&Path>, json: bool) -> Result<i32, String> {
    let runs = crate::runs::since(forjen_engine::sys::now() - since_days * 86_400.0)?;
    let (mut tried, mut unread) = (Vec::new(), Vec::new());
    if let Some(dir) = experiments {
        for (name, path) in experiment_files(dir)? {
            match read_experiment(&path) {
                Ok((e, _)) => tried.push((name, e)),
                Err(why) => unread.push(why),
            }
        }
    }
    let report = perf::bottlenecks(&runs, &tried, &unread, VERSION);
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    println!("{} run(s) read; {} bottleneck(s), most costly first (score: hours weighted by confidence)", report.runs, report.bottlenecks.len());
    for (n, b) in report.bottlenecks.iter().enumerate() {
        let confidence = serde_json::to_value(b.confidence).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        println!("\n{:>2}. {}  score {:.2} ({confidence} confidence)", n + 1, b.id, b.score);
        println!("    {}", b.measure);
        if let Some(wall) = b.wall_hours.filter(|w| (b.hours - w).abs() >= 0.01) {
            println!("    elapsed: {wall:.1} h (the runs overlapped: {:.1} h summed)", b.hours);
        }
        if let Some(commands) = b.commands.filter(|n| *n > 1) {
            println!("    {commands} different commands share this name: it groups different work");
        }
        for t in &b.tried {
            println!("    tried: {} ({}) [{}]", t.name, t.file, t.status.name());
        }
    }
    for unknown in &report.unknowns {
        println!("\nunknown: {unknown}");
    }
    Ok(exit::PASS)
}

/// The sessions of the repositories named, as many as were left out. With no names, every session stays.
/// A session with no repository is never selected by a name: it cannot be said to belong to one.
fn select_repos(sessions: Vec<Session>, repos: &[String]) -> (Vec<Session>, usize) {
    if repos.is_empty() {
        return (sessions, 0);
    }
    let total = sessions.len();
    let kept: Vec<Session> = sessions.into_iter().filter(|s| !s.repo.is_empty() && repos.contains(&s.repo)).collect();
    let left_out = total - kept.len();
    (kept, left_out)
}

/// A session kept without its machine (read before machines were recorded, or from the skill log) was
/// read here.
fn name_this_machine(sessions: &mut [Session]) {
    let here = perf::machine(&forjen_engine::sys::hostname());
    for session in sessions.iter_mut().filter(|s| s.machine.is_empty()) {
        session.machine.clone_from(&here);
    }
}

/// The sessions kept here, one JSON document a line, as they are kept: redacted, numbers and shapes.
/// `repos` selects by the repository's name (exactly); none selects every session.
pub fn export(since_days: f64, repos: &[String], out: Option<&Path>) -> Result<i32, String> {
    let (mut sessions, left_out) = select_repos(super::recent(since_days), repos);
    name_this_machine(&mut sessions);
    let mut text = String::new();
    for session in &sessions {
        text.push_str(&serde_json::to_string(session).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    match out {
        Some(path) => crate::materialize::write_atomic(path, text.as_bytes())?,
        None => std::io::stdout().lock().write_all(text.as_bytes()).map_err(|e| e.to_string())?,
    }
    if repos.is_empty() {
        eprintln!("forjen: exported {} session(s)", sessions.len());
    } else {
        eprintln!("forjen: exported {} session(s); {left_out} left out by --repo", sessions.len());
    }
    Ok(exit::PASS)
}

/// Another machine's sessions merged into these. A session already here is kept as it is: importing
/// twice adds nothing. A session that does not say its machine is refused: it could not be told apart.
pub fn import(file: &Path) -> Result<i32, String> {
    let reader = std::io::BufReader::new(std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?);
    let _turn = super::turn()?;
    let mut all: BTreeMap<String, Session> = super::sessions();
    let mut redactor = super::redactor();
    let (mut added, mut skipped, mut dropped) = (0, 0, 0);
    for (index, line) in reader.lines().enumerate() {
        let line = line.map_err(|e| format!("{}: {e}", file.display()))?;
        if line.trim().is_empty() {
            continue;
        }
        let session: Session = serde_json::from_str(&line).map_err(|e| format!("{}:{}: {e}", file.display(), index + 1))?;
        if session.machine.is_empty() {
            return Err(format!("{}:{}: a session that does not say its machine: refused", file.display(), index + 1));
        }
        if all.contains_key(&session.id) {
            skipped += 1;
            continue;
        }
        // Another machine's data enters through the lab's redaction, as a transcript would.
        let Some(session) = super::clean(session, &mut redactor) else {
            dropped += 1;
            continue;
        };
        all.insert(session.id.clone(), session);
        added += 1;
    }
    super::save_sessions(&all)?;
    println!("imported {added} session(s); {skipped} were already here; {dropped} left out by redaction");
    Ok(exit::PASS)
}

fn verdict_text(verdict: ExperimentVerdict) -> &'static str {
    match verdict {
        ExperimentVerdict::InsufficientEvidence => "insufficient evidence",
        ExperimentVerdict::NoDifference => "no difference the runs tell from chance",
        ExperimentVerdict::Lower => "lower with the candidate",
        ExperimentVerdict::Higher => "higher with the candidate",
    }
}
