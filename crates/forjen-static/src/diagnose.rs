//! The diagnosis of a repository as it is: stacks, commands, size, debt, hotspots and harness. Read-only
//! by construction: text in, report out.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::analysis::EntityKind;
use forjen_contract::report::{CheckReport, Debt, HarnessState, Hotspot, Tool};

use crate::analyze::analyze_many;
use crate::clones::{self, Snapshot};
use crate::diff::Tree;
use crate::discover::{self, Discovery};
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
    pub version: &'a str,
}

const WORST: usize = 5;
const HOTSPOTS: usize = 10;

/// Every value over its limit in a snapshot: `(rule, path, entity, line, value, limit)`.
fn over_limits(policy: &Policy, snapshot: &Snapshot) -> Vec<Hotspot> {
    let mut out = Vec::new();
    let mut add =
        |rule: &str, path: &str, entity: &str, line: u32, value: u32, kind: Kind, lang: &str| {
            if let Some(limit) = policy
                .limit(lang, kind, rule)
                .filter(|limit| f64::from(value) > *limit)
            {
                out.push(Hotspot {
                    path: path.into(),
                    entity: entity.into(),
                    line,
                    changes: 0,
                    metric: rule.into(),
                    value: f64::from(value),
                    limit,
                });
            }
        };
    for (path, analysis) in snapshot {
        let kind = policy.kind(path);
        add(
            file_rule(analysis),
            path,
            "",
            1,
            analysis.code_lines,
            kind,
            &analysis.lang,
        );
        for entity in &analysis.entities {
            let metrics: &[(&str, &str)] = match entity.kind {
                EntityKind::Function => &[
                    ("function_code_lines", "code_lines"),
                    ("cyclomatic", "cyclomatic"),
                    ("cognitive", "cognitive"),
                    ("nesting", "nesting"),
                    ("params", "params"),
                ],
                EntityKind::Class => &[
                    ("class_code_lines", "code_lines"),
                    ("class_methods", "methods"),
                ],
            };
            for (rule, field) in metrics {
                add(
                    rule,
                    path,
                    &entity.name,
                    entity.line,
                    entity.metric(field),
                    kind,
                    &analysis.lang,
                );
            }
        }
    }
    out
}

pub fn diagnose(input: &Input<'_>) -> Result<CheckReport, String> {
    let policy = input.policy;
    let files: Vec<(String, String)> = input
        .files
        .iter()
        .filter(|(p, _)| policy.measured(p))
        .map(|(p, t)| (p.clone(), t.clone()))
        .collect();
    let all = analyze_many(&policy.languages, &files, &policy.analysis_limits());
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
        limitations.push(format!(
            "{} file(s) not analyzed: {}",
            failed.len(),
            failed
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if generated > 0 {
        limitations.push(format!(
            "{generated} generated file(s) left out of the limits"
        ));
    }
    let stacks = crate::packs::core().stacks()?;
    let languages: Vec<String> = policy
        .languages
        .iter()
        .map(|l| l.def.name.clone())
        .collect();
    let Discovery {
        stacks: detected,
        proposals,
        absent,
        seen_in_ci,
        ..
    } = discover::discover(&discover::Input {
        paths: input.paths,
        read: input.read,
        stacks: &stacks,
        languages: &languages,
        skip: &|path| !policy.outside_dependencies(path),
    })?;
    for stack in detected.iter().filter(|s| s.support != "certified") {
        limitations.push(format!("{}: no structural analysis yet; its commands are discovered and its linters' findings can be ratcheted", stack.name));
    }
    if !seen_in_ci.is_empty() {
        limitations.push(format!(
            "CI runs commands no proposal covers: {}",
            seen_in_ci.join("; ")
        ));
    }
    if !input.git {
        limitations
            .push("not a git repository: no history, so no hotspots and no change to judge".into());
    }
    let mut files_by_lang: BTreeMap<String, u32> = BTreeMap::new();
    let mut lines_by_lang: BTreeMap<String, u32> = BTreeMap::new();
    for analysis in snapshot.values() {
        *files_by_lang.entry(analysis.lang.clone()).or_default() += 1;
        *lines_by_lang.entry(analysis.lang.clone()).or_default() += analysis.code_lines;
    }
    let mut over = over_limits(policy, &snapshot);
    for item in &mut over {
        item.changes = input.churn.get(&item.path).copied().unwrap_or(0);
    }
    let ratio = |h: &Hotspot| h.value / h.limit.max(1.0);
    let mut by_rule: BTreeMap<String, Vec<Hotspot>> = BTreeMap::new();
    for item in &over {
        by_rule
            .entry(item.metric.clone())
            .or_default()
            .push(item.clone());
    }
    let mut debt: Vec<Debt> = by_rule
        .into_iter()
        .map(|(rule, mut items)| {
            items.sort_by(|a, b| ratio(b).total_cmp(&ratio(a)).then(a.path.cmp(&b.path)));
            Debt {
                rule,
                count: items.len() as u32,
                worst: items.into_iter().take(WORST).collect(),
            }
        })
        .collect();
    debt.sort_by(|a, b| b.count.cmp(&a.count).then(a.rule.cmp(&b.rule)));
    // A hotspot is complex code that keeps changing: where an improvement pays first.
    let mut hotspots: Vec<Hotspot> = over
        .into_iter()
        .filter(|h| h.changes > 1 && h.metric != "params")
        .collect();
    hotspots.sort_by(|a, b| {
        (f64::from(b.changes) * ratio(b))
            .total_cmp(&(f64::from(a.changes) * ratio(a)))
            .then(a.path.cmp(&b.path))
    });
    let mut seen = BTreeSet::new();
    hotspots.retain(|h| seen.insert((h.path.clone(), h.entity.clone())));
    hotspots.truncate(HOTSPOTS);
    let counted: BTreeSet<String> = snapshot
        .keys()
        .filter(|p| policy.kind(p) != Kind::Test)
        .cloned()
        .collect();
    let duplication_groups = clones::groups(&clones::index(&snapshot, &counted)).len() as u32;
    let instruction_files = instructions::files(input.paths);
    let warnings = instruction_files
        .iter()
        .flat_map(|path| {
            (input.read)(path)
                .map(|text| instructions::scan(path, &text))
                .unwrap_or_default()
        })
        .collect();
    let has = |prefix: &str| {
        input
            .paths
            .iter()
            .any(|p| p == prefix || p.starts_with(&format!("{prefix}/")))
    };
    let mut agents = Vec::new();
    if has("CLAUDE.md") || has(".claude") {
        agents.push("claude".to_string());
    }
    if has("AGENTS.md") || has(".codex") {
        agents.push("codex".to_string());
    }
    Ok(CheckReport {
        schema: forjen_contract::SCHEMA,
        tool: Tool {
            name: "forjen".into(),
            version: input.version.into(),
        },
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
        harness: HarnessState {
            installed: has("forjen.lock"),
            agents,
            instruction_files,
            warnings,
        },
        limitations,
    })
}
