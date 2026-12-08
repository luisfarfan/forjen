//! The diagnosis of a repository as it is: stacks, commands, size, debt, hotspots and harness. Read-only
//! by construction: text in, report out.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::analysis::EntityKind;
use forjen_contract::report::{CheckReport, Debt, HarnessState, Hotspot, Repeated, SessionFile, Spread, Tool};

use crate::analyze::analyze_many;
use crate::clones::{self, Snapshot};
use crate::coverage::{Report, crap, function_share};
use crate::diff::Tree;
use crate::discover::{self, Discovery};
use crate::graph::{self, Graph};
use crate::instructions;
use crate::policy::{Kind, Policy};
use crate::ratchet::file_rule;

pub struct Input<'a> {
    pub policy: &'a Policy,
    /// Every path of the repository.
    pub paths: &'a [String],
    /// The text of the files of known languages.
    pub files: &'a Tree,
    pub read: &'a dyn Fn(&str) -> Option<String>,
    /// Commits that touched each file, when there is history.
    pub churn: &'a BTreeMap<String, u32>,
    pub root: String,
    pub git: bool,
    /// The commit that is read, when it is not the working tree.
    pub head: Option<String>,
    /// A coverage report of this code, when one was given: what is complex and untested is debt too.
    pub coverage: Option<&'a Report>,
    pub version: &'a str,
    /// How projects are recognized: the stacks of every pack in use.
    pub stacks: &'a [forjen_contract::pack::StackDef],
}

const WORST: usize = 5;
const HOTSPOTS: usize = 10;
/// How many cycles and groups of repeated logic are named.
const NAMED: usize = 5;

/// The measures of a function, of a class and of a file: the rule each one answers to and its field.
const OF_FUNCTION: [(&str, &str); 5] =
    [("function_code_lines", "code_lines"), ("cyclomatic", "cyclomatic"), ("cognitive", "cognitive"), ("nesting", "nesting"), ("params", "params")];
const OF_CLASS: [(&str, &str); 2] = [("class_code_lines", "code_lines"), ("class_methods", "methods")];

/// How each measure is spread over the product code. Tests are left out: they have limits of their own.
fn spreads(policy: &Policy, snapshot: &Snapshot) -> Vec<Spread> {
    let mut values: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for analysis in snapshot.iter().filter(|(path, _)| policy.kind(path) != Kind::Test).map(|(_, analysis)| analysis) {
        values.entry("file_code_lines").or_default().push(analysis.code_lines);
        for entity in &analysis.entities {
            let measures: &[(&str, &str)] = if entity.kind == EntityKind::Function { &OF_FUNCTION } else { &OF_CLASS };
            for (rule, field) in measures {
                values.entry(rule).or_default().push(entity.metric(field));
            }
        }
    }
    let spread = |(metric, mut all): (&str, Vec<u32>)| {
        all.sort_unstable();
        // Nearest rank: the value that this share of the code does not exceed.
        let at = |share: f64| all[((share * all.len() as f64).ceil() as usize).clamp(1, all.len()) - 1];
        Spread { metric: metric.into(), count: all.len() as u32, p50: at(0.50), p90: at(0.90), p99: at(0.99), max: all[all.len() - 1] }
    };
    values.into_iter().filter(|(_, all)| !all.is_empty()).map(spread).collect()
}

/// The groups of files that import each other in a circle: how many, and the first of them.
fn import_cycles(policy: &Policy, snapshot: &Snapshot) -> Result<(u32, Vec<Vec<String>>), String> {
    let cycles = graph::cycles(&Graph::build(snapshot, policy)?.adjacency());
    Ok((cycles.len() as u32, cycles.into_iter().take(NAMED).collect()))
}

/// How much logic is written twice outside the tests: how many groups, and the longest.
fn repeated_logic(policy: &Policy, snapshot: &Snapshot) -> (u32, Vec<Repeated>) {
    let counted: BTreeSet<String> = snapshot.keys().filter(|p| policy.kind(p) != Kind::Test).cloned().collect();
    let groups = clones::groups(&clones::index(snapshot, &counted));
    let name = |(a, b): &(clones::Location, clones::Location)| Repeated {
        path: a.0.clone(),
        line: a.1,
        other_path: b.0.clone(),
        other_line: b.1,
        lines: a.2 - a.1 + 1,
    };
    (groups.len() as u32, groups.iter().take(NAMED).map(name).collect())
}

/// Every value over its limit in a snapshot: `(rule, path, entity, line, value, limit)`.
fn over_limits(policy: &Policy, snapshot: &Snapshot) -> Vec<Hotspot> {
    let mut out = Vec::new();
    let mut add = |rule: &str, path: &str, entity: &str, line: u32, value: u32, kind: Kind, lang: &str| {
        if let Some(limit) = policy.limit(lang, kind, rule).filter(|limit| f64::from(value) > *limit) {
            out.push(Hotspot { path: path.into(), entity: entity.into(), line, changes: 0, metric: rule.into(), value: f64::from(value), limit });
        }
    };
    for (path, analysis) in snapshot {
        let kind = policy.kind(path);
        add(file_rule(analysis), path, "", 1, analysis.code_lines, kind, &analysis.lang);
        for entity in &analysis.entities {
            let metrics: &[(&str, &str)] = if entity.kind == EntityKind::Function { &OF_FUNCTION } else { &OF_CLASS };
            for (rule, field) in metrics {
                add(rule, path, &entity.name, entity.line, entity.metric(field), kind, &analysis.lang);
            }
        }
    }
    out
}

/// The agents the repository is set up for, the files they read, and what is wrong in those files.
fn harness_state(input: &Input<'_>) -> HarnessState {
    let instruction_files = instructions::files(input.paths);
    let exists = |path: &str| input.paths.iter().any(|known| known == path) || (input.read)(path).is_some();
    let read_instructions = |path: &String| {
        let text = (input.read)(path)?;
        Some([instructions::scan(path, &text), instructions::dead_pointers(path, &text, &exists)].concat())
    };
    let warnings = instruction_files.iter().filter_map(read_instructions).flatten().collect();
    let has = |prefix: &str| input.paths.iter().any(|p| p == prefix || p.starts_with(&format!("{prefix}/")));
    let mut agents = Vec::new();
    if has("CLAUDE.md") || has(".claude") {
        agents.push("claude".to_string());
    }
    if has("AGENTS.md") || has(".codex") {
        agents.push("codex".to_string());
    }
    let session_load = instructions::session_load(input.paths, input.read).into_iter().map(|(path, bytes)| SessionFile { path, bytes }).collect();
    HarnessState { installed: has("forjen.lock"), agents, instruction_files, warnings, session_load }
}

/// What is over its limits today, by rule, and of that the complex code that keeps changing: where an
/// improvement pays first.
/// Every function whose complexity against its coverage is over the `crap` limit, in the code a report
/// covers. Tests are not judged by it.
fn untested_risk(policy: &Policy, snapshot: &Snapshot, report: &Report) -> Vec<Hotspot> {
    let mut out = Vec::new();
    if !policy.rule("crap").enabled {
        return out;
    }
    for (path, analysis) in snapshot.iter().filter(|(path, _)| policy.kind(path) == Kind::Source) {
        let (Some(lines), Some(limit)) = (report.get(path), policy.limit(&analysis.lang, Kind::Source, "crap")) else {
            continue;
        };
        for entity in analysis.entities.iter().filter(|entity| entity.kind == EntityKind::Function) {
            let score = function_share(entity, lines).map(|share| crap(entity.cyclomatic, share));
            if let Some(value) = score.filter(|score| *score > limit) {
                out.push(Hotspot {
                    path: path.clone(),
                    entity: entity.name.clone(),
                    line: entity.line,
                    changes: 0,
                    metric: "crap".into(),
                    value,
                    limit,
                });
            }
        }
    }
    out
}

fn debt_and_hotspots(policy: &Policy, snapshot: &Snapshot, churn: &BTreeMap<String, u32>, coverage: Option<&Report>) -> (Vec<Debt>, Vec<Hotspot>) {
    let mut over = over_limits(policy, snapshot);
    over.extend(coverage.map(|report| untested_risk(policy, snapshot, report)).unwrap_or_default());
    for item in &mut over {
        item.changes = churn.get(&item.path).copied().unwrap_or(0);
    }
    let ratio = |h: &Hotspot| h.value / h.limit.max(1.0);
    let mut by_rule: BTreeMap<String, Vec<Hotspot>> = BTreeMap::new();
    for item in &over {
        by_rule.entry(item.metric.clone()).or_default().push(item.clone());
    }
    let mut debt: Vec<Debt> = by_rule
        .into_iter()
        .map(|(rule, mut items)| {
            items.sort_by(|a, b| ratio(b).total_cmp(&ratio(a)).then(a.path.cmp(&b.path)));
            Debt { rule, count: items.len() as u32, worst: items.into_iter().take(WORST).collect() }
        })
        .collect();
    debt.sort_by(|a, b| b.count.cmp(&a.count).then(a.rule.cmp(&b.rule)));
    let mut hotspots: Vec<Hotspot> = over.into_iter().filter(|h| h.changes > 1 && h.metric != "params").collect();
    hotspots.sort_by(|a, b| (f64::from(b.changes) * ratio(b)).total_cmp(&(f64::from(a.changes) * ratio(a))).then(a.path.cmp(&b.path)));
    let mut seen = BTreeSet::new();
    hotspots.retain(|h| seen.insert((h.path.clone(), h.entity.clone())));
    hotspots.truncate(HOTSPOTS);
    (debt, hotspots)
}

pub fn diagnose(input: &Input<'_>) -> Result<CheckReport, String> {
    let policy = input.policy;
    let files: Vec<(String, String)> = input.files.iter().filter(|(p, _)| policy.measured(p)).map(|(p, t)| (p.clone(), t.clone())).collect();
    let all = analyze_many(&policy.languages, &files, &policy.analysis_limits(), &policy.cache);
    let mut limitations = Vec::new();
    let mut snapshot = Snapshot::new();
    let (mut generated, mut failed) = (0, Vec::new());
    for (path, analysis) in all {
        match &analysis.error {
            Some(error) => failed.push(format!("{path} ({error})")),
            None if analysis.generated => generated += 1,
            None => {
                snapshot.insert(path, analysis);
            }
        }
    }
    if !failed.is_empty() {
        limitations.push(format!("{} file(s) not analyzed: {}", failed.len(), failed.iter().take(5).cloned().collect::<Vec<_>>().join(", ")));
    }
    if generated > 0 {
        limitations.push(format!("{generated} generated file(s) left out of the limits"));
    }
    let stacks = input.stacks;
    let languages: Vec<String> = policy.languages.iter().map(|l| l.def.name.clone()).collect();
    let Discovery { stacks: detected, proposals, absent, seen_in_ci, .. } = discover::discover(&discover::Input {
        paths: input.paths,
        read: input.read,
        stacks,
        languages: &languages,
        skip: &|path| !policy.outside_dependencies(path),
    })?;
    for stack in detected.iter().filter(|s| s.support != "certified") {
        limitations
            .push(format!("{}: no structural analysis yet; its commands are discovered and its linters' findings can be ratcheted", stack.name));
    }
    if !seen_in_ci.is_empty() {
        limitations.push(format!("CI runs commands no proposal covers: {}", seen_in_ci.join("; ")));
    }
    if !input.git {
        limitations.push("not a git repository: no history, so no hotspots and no change to judge".into());
    }
    let mut files_by_lang: BTreeMap<String, u32> = BTreeMap::new();
    let mut lines_by_lang: BTreeMap<String, u32> = BTreeMap::new();
    for analysis in snapshot.values() {
        *files_by_lang.entry(analysis.lang.clone()).or_default() += 1;
        *lines_by_lang.entry(analysis.lang.clone()).or_default() += analysis.code_lines;
    }
    let (debt, hotspots) = debt_and_hotspots(policy, &snapshot, input.churn, input.coverage);
    if input.coverage.is_some_and(|report| !snapshot.keys().any(|path| report.contains_key(path))) {
        limitations.push("the coverage report names no file that is measured here: nothing was judged with it".into());
    }
    let (duplication_groups, repeated) = repeated_logic(policy, &snapshot);
    let (cycle_count, cycles) = import_cycles(policy, &snapshot)?;
    Ok(CheckReport {
        schema: forjen_contract::SCHEMA,
        tool: Tool { name: "forjen".into(), version: input.version.into() },
        root: input.root.clone(),
        git: input.git,
        stacks: detected,
        proposals,
        absent,
        files: files_by_lang,
        code_lines: lines_by_lang,
        debt,
        hotspots,
        duplication_groups,
        repeated,
        spread: spreads(policy, &snapshot),
        cycle_count,
        cycles,
        head: input.head.clone(),
        harness: harness_state(input),
        limitations,
    })
}
