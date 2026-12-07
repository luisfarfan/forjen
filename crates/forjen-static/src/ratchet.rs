//! The ratchet: what a change does to the code against its exact base.
//!
//! - New code meets the limits. Code that met them keeps meeting them. Code over a limit does not grow.
//! - Code keeps its history when it moves: a renamed file, a function moved elsewhere (same code) or a class
//!   split in parts is compared with where it came from, and the parts together may not exceed the original.
//! - Nothing is compensated: every entity and every rule is judged on its own.
//! - There is no baseline file to edit: the base commit is the baseline, measured with the same analyzer.
//!
//! Everything here is a pure function of two snapshots, a change and a policy.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use forjen_contract::analysis::{Analysis, Entity, EntityKind};
use forjen_contract::finding::{Allowed, Finding, State};

use crate::analyze::MODULE;
use crate::change::Change;
use crate::clones::{self, Snapshot};
use crate::graph::{self, Graph};
use crate::policy::{Kind, Policy};

/// Rule → field of a function entity.
const FUNCTION_METRICS: [(&str, &str); 5] = [
    ("function_code_lines", "code_lines"),
    ("cyclomatic", "cyclomatic"),
    ("cognitive", "cognitive"),
    ("nesting", "nesting"),
    ("params", "params"),
];
const CLASS_METRICS: [(&str, &str); 2] = [
    ("class_code_lines", "code_lines"),
    ("class_methods", "methods"),
];
/// Metrics that add up when code is split: the parts together may not exceed the original.
const ADDITIVE: [&str; 5] = [
    "function_code_lines",
    "class_code_lines",
    "class_methods",
    "file_code_lines",
    "data_file_code_lines",
];
/// A file whose functions hold less than this share of its code is a table of declarations.
const DECLARATIVE_SHARE: f64 = 0.25;
/// A new file or class descends from the one that gave it at least this share of its code.
const DERIVED_SHARE: f64 = 0.5;
const ESCAPE_MIN_LINES: u32 = 3;

/// A base entity: its file and its position in that file's entities.
type BaseRef = (String, usize);

struct Context<'a> {
    policy: &'a Policy,
    base: &'a Snapshot,
    head: &'a Snapshot,
    change: &'a Change,
    /// Head path → the base file it comes from.
    origin: BTreeMap<String, Option<String>>,
    /// Structural hash → base entity, for the base versions of every file the change touched.
    moved: HashMap<String, BaseRef>,
    /// The same entities in a stable order.
    moved_order: Vec<BaseRef>,
}

impl<'a> Context<'a> {
    fn base_entity(&self, at: &BaseRef) -> &'a Entity {
        &self.base[&at.0].entities[at.1]
    }

    fn limit(&self, path: &str, metric: &str) -> Option<f64> {
        self.policy
            .limit(&self.head[path].lang, self.policy.kind(path), metric)
    }
}

/// Every finding of the change. Findings covered by an exception or by an advisory rule carry `allowed`.
pub fn evaluate(
    policy: &Policy,
    base: &Snapshot,
    head: &Snapshot,
    change: &Change,
) -> Result<Vec<Finding>, String> {
    let mut ctx = Context {
        policy,
        base,
        head,
        change,
        origin: BTreeMap::new(),
        moved: HashMap::new(),
        moved_order: Vec::new(),
    };
    index_moved(&mut ctx);
    let touched: Vec<String> = change
        .touched()
        .into_iter()
        .filter(|p| head.contains_key(p))
        .collect();
    for path in &touched {
        let origin = origin_of(&ctx, path);
        ctx.origin.insert(path.clone(), origin);
    }
    let mut findings = Vec::new();
    findings.extend(files(&ctx, &touched));
    findings.extend(entities(&ctx, &touched));
    findings.extend(suppressions(&ctx, &touched));
    findings.extend(relations(&ctx)?);
    findings.extend(duplication(&ctx));
    Ok(findings.into_iter().map(|f| allow(policy, f)).collect())
}

// --- lineage ------------------------------------------------------------------------------------------------

fn index_moved(ctx: &mut Context<'_>) {
    let mut paths: BTreeSet<String> = ctx.change.deleted.clone();
    for path in ctx.change.touched() {
        if let Some(base_path) = ctx.change.base_path(&path) {
            paths.insert(base_path.to_string());
        }
    }
    for path in paths {
        let Some(analysis) = ctx.base.get(&path) else {
            continue;
        };
        for (index, entity) in analysis.entities.iter().enumerate() {
            let at = (path.clone(), index);
            if !ctx.moved.contains_key(&entity.hash) {
                ctx.moved.insert(entity.hash.clone(), at.clone());
                ctx.moved_order.push(at);
            }
        }
    }
}

/// The base file a head file comes from: itself, its rename source, or the file it was split from.
fn origin_of(ctx: &Context<'_>, path: &str) -> Option<String> {
    if let Some(base_path) = ctx.change.base_path(path) {
        return ctx
            .base
            .contains_key(base_path)
            .then(|| base_path.to_string());
    }
    let entities: Vec<&Entity> = ctx.head[path]
        .entities
        .iter()
        .filter(|e| e.is_top_level())
        .collect();
    let total = entities.iter().map(|e| e.code_lines).sum::<u32>().max(1);
    let mut sources: BTreeMap<String, u32> = BTreeMap::new();
    for entity in entities {
        let hit = ctx
            .moved
            .get(&entity.hash)
            .cloned()
            .or_else(|| class_origin(ctx, path, entity));
        if let Some((source, _)) = hit {
            *sources.entry(source).or_default() += entity.code_lines;
        }
    }
    let (best, lines) = sources
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
    (f64::from(lines) / f64::from(total) >= DERIVED_SHARE).then_some(best)
}

/// A base class that gave a head class at least half of its methods (renamed or split classes). Only
/// members that left it count: a constructor both classes happen to share was copied, not moved.
fn class_origin(ctx: &Context<'_>, path: &str, entity: &Entity) -> Option<BaseRef> {
    if entity.kind != EntityKind::Class || entity.member_hashes.is_empty() {
        return None;
    }
    let members: BTreeSet<&String> = entity.member_hashes.iter().collect();
    let mut best: Option<(BaseRef, f64)> = None;
    for at in &ctx.moved_order {
        let candidate = ctx.base_entity(at);
        if candidate.kind != EntityKind::Class {
            continue;
        }
        let still = still_in(ctx, &at.0, &candidate.name, (path, entity));
        let moved = candidate
            .member_hashes
            .iter()
            .filter(|h| members.contains(h) && !still.contains(*h))
            .collect::<BTreeSet<_>>()
            .len();
        let overlap = moved as f64 / members.len() as f64;
        if overlap > best.as_ref().map_or(0.0, |b| b.1) {
            best = Some((at.clone(), overlap));
        }
    }
    best.filter(|(_, share)| *share >= DERIVED_SHARE)
        .map(|(at, _)| at)
}

/// Member hashes the base class still has in the head (in its own file, under its own name).
fn still_in(
    ctx: &Context<'_>,
    base_path: &str,
    name: &str,
    except: (&str, &Entity),
) -> BTreeSet<String> {
    for (path, analysis) in ctx.head {
        if ctx.change.base_path(path) != Some(base_path) {
            continue;
        }
        for other in &analysis.entities {
            let same = path == except.0 && std::ptr::eq(other, except.1);
            if other.kind == EntityKind::Class && other.name == name && !same {
                return other.member_hashes.iter().cloned().collect();
            }
        }
    }
    BTreeSet::new()
}

/// Head entity index → base entity index of the same kind and name in the origin file. Several with one
/// name (overloads, a getter and its setter, repeated handlers) pair by identical code first, then the rest
/// in order: one inserted before the others does not inherit another one's past.
fn namesakes(ctx: &Context<'_>, path: &str) -> HashMap<usize, usize> {
    let Some(Some(origin)) = ctx.origin.get(path) else {
        return HashMap::new();
    };
    let mut olds: BTreeMap<(EntityKind, &str), Vec<usize>> = BTreeMap::new();
    for (index, old) in ctx.base[origin].entities.iter().enumerate() {
        olds.entry((old.kind, old.name.as_str()))
            .or_default()
            .push(index);
    }
    let mut news: BTreeMap<(EntityKind, &str), Vec<usize>> = BTreeMap::new();
    for (index, entity) in ctx.head[path].entities.iter().enumerate() {
        news.entry((entity.kind, entity.name.as_str()))
            .or_default()
            .push(index);
    }
    let (head, base) = (&ctx.head[path].entities, &ctx.base[origin].entities);
    let mut out = HashMap::new();
    for (key, group) in news {
        let mut left = olds.get(&key).cloned().unwrap_or_default();
        for &index in &group {
            if let Some(at) = left
                .iter()
                .position(|&old| base[old].hash == head[index].hash)
            {
                out.insert(index, left.remove(at));
            }
        }
        let rest: Vec<usize> = group
            .iter()
            .copied()
            .filter(|i| !out.contains_key(i))
            .collect();
        for (index, old) in rest.into_iter().zip(left) {
            out.insert(index, old);
        }
    }
    out
}

/// The base entity a head entity continues: its namesake in the origin file, else the same code anywhere
/// the change touched, else the class it was split from.
fn counterpart(
    ctx: &Context<'_>,
    path: &str,
    index: usize,
    named: &HashMap<usize, usize>,
) -> Option<BaseRef> {
    if let (Some(Some(origin)), Some(old)) = (ctx.origin.get(path), named.get(&index)) {
        return Some((origin.clone(), *old));
    }
    let entity = &ctx.head[path].entities[index];
    ctx.moved
        .get(&entity.hash)
        .cloned()
        .or_else(|| class_origin(ctx, path, entity))
}

// --- metrics --------------------------------------------------------------------------------------------------

struct Where<'a> {
    path: &'a str,
    line: u32,
    entity: &'a str,
    origin: Option<String>,
}

/// None when the value is acceptable. `group` holds the values of every part a split left (this one
/// included): the debt may stay in one part that did not grow, or be shared by parts that together do not
/// exceed the original.
fn judge(
    rule: &str,
    value: f64,
    limit: Option<f64>,
    before: Option<f64>,
    group: &[f64],
    at: Where<'_>,
) -> Option<Finding> {
    let limit = limit?;
    if value <= limit {
        return None;
    }
    let split = group.len() > 1 && ADDITIVE.contains(&rule);
    if let Some(before) = before
        && !grew(value, limit, before, split.then_some(group))
    {
        return None;
    }
    let state = match before {
        None => State::New,
        Some(before) if before > limit => State::Grew,
        Some(_) => State::NowExceeds,
    };
    let mut finding = Finding::new(rule, at.path, at.line, at.entity, state);
    finding.value = Some(value);
    finding.limit = Some(limit);
    finding.before = before;
    finding.origin = at.origin;
    if split && before.is_some() {
        finding.group_total = Some(group.iter().sum());
    }
    Some(finding)
}

fn grew(value: f64, limit: f64, before: f64, parts: Option<&[f64]>) -> bool {
    match parts {
        None => value > before,
        // The debt stayed in this part, which did not grow; the others meet the limit.
        Some(parts) if value <= before && parts.iter().filter(|v| **v > limit).count() == 1 => {
            false
        }
        Some(parts) => parts.iter().sum::<f64>() > before,
    }
}

/// Share of the code lines that are function bodies. Route tables, schemas, presets and dictionaries are
/// mostly declarations: a separate, larger size limit applies to them (`data_file_code_lines`).
pub fn logic_share(analysis: &Analysis) -> f64 {
    if analysis.code_lines == 0 {
        return 1.0;
    }
    let mut functions: Vec<&Entity> = analysis
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Function && e.name != MODULE)
        .collect();
    functions.sort_by_key(|e| e.line);
    let mut covered: u32 = analysis
        .entities
        .iter()
        .filter(|e| e.name == MODULE)
        .map(|e| e.code_lines)
        .sum();
    let mut reach = 0;
    for entity in functions {
        if entity.line > reach {
            covered += entity.span_lines.max(entity.code_lines); // outermost only, with what they hold
            reach = entity.end;
        }
    }
    f64::from(covered) / f64::from(analysis.code_lines)
}

pub fn file_rule(analysis: &Analysis) -> &'static str {
    if logic_share(analysis) < DECLARATIVE_SHARE {
        "data_file_code_lines"
    } else {
        "file_code_lines"
    }
}

fn files(ctx: &Context<'_>, touched: &[String]) -> Vec<Finding> {
    let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in touched {
        if let Some(Some(origin)) = ctx.origin.get(path) {
            groups.entry(origin).or_default().push(path);
        }
    }
    let mut out = Vec::new();
    for path in touched {
        let origin = ctx.origin.get(path).cloned().flatten();
        let before = origin.as_ref().map(|o| f64::from(ctx.base[o].code_lines));
        let parts: Vec<f64> = origin
            .as_ref()
            .map(|o| {
                groups[o.as_str()]
                    .iter()
                    .map(|p| f64::from(ctx.head[*p].code_lines))
                    .collect()
            })
            .unwrap_or_default();
        let analysis = &ctx.head[path];
        let rule = file_rule(analysis);
        let at = Where {
            path,
            line: 1,
            entity: "",
            origin: origin.clone(),
        };
        out.extend(judge(
            rule,
            f64::from(analysis.code_lines),
            ctx.limit(path, rule),
            before,
            &parts,
            at,
        ));
    }
    out
}

/// Head path, entity index, base counterpart.
type Pair = (String, usize, Option<BaseRef>);

fn entities(ctx: &Context<'_>, touched: &[String]) -> Vec<Finding> {
    let pairs = judged_pairs(ctx, touched);
    let mut shares: HashMap<&BaseRef, Vec<&Entity>> = HashMap::new();
    for (path, index, matched) in &pairs {
        if let Some(at) = matched {
            shares
                .entry(at)
                .or_default()
                .push(&ctx.head[path].entities[*index]);
        }
    }
    let mut out = Vec::new();
    for (path, index, matched) in &pairs {
        let siblings = matched
            .as_ref()
            .and_then(|at| shares.get(at))
            .map_or(&[][..], Vec::as_slice);
        out.extend(judge_entity(ctx, path, *index, matched.as_ref(), siblings));
    }
    out
}

/// Every entity of the touched files that was edited or descends from a base entity.
fn judged_pairs(ctx: &Context<'_>, touched: &[String]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for path in touched {
        let named = namesakes(ctx, path);
        for (index, entity) in ctx.head[path].entities.iter().enumerate() {
            let matched = counterpart(ctx, path, index, &named);
            // An untouched entity whose lineage was not found is not new code.
            if matched.is_some() || ctx.change.edits(path, entity.line, entity.end) {
                pairs.push((path.clone(), index, matched));
            }
        }
    }
    pairs
}

/// Each metric of one entity against its limit, its base value and, when split, the sum of its parts.
fn judge_entity(
    ctx: &Context<'_>,
    path: &str,
    index: usize,
    matched: Option<&BaseRef>,
    siblings: &[&Entity],
) -> Vec<Finding> {
    let entity = &ctx.head[path].entities[index];
    let metrics: &[(&str, &str)] = if entity.kind == EntityKind::Function {
        &FUNCTION_METRICS
    } else {
        &CLASS_METRICS
    };
    let old = matched.map(|at| ctx.base_entity(at));
    let origin = matched
        .zip(old)
        .map(|(at, old)| format!("{}:{}", at.0, old.name));
    let mut out = Vec::new();
    for (rule, field) in metrics {
        let before = old.map(|o| f64::from(o.metric(field)));
        let group: Vec<f64> = siblings
            .iter()
            .map(|s| f64::from(s.metric(field)))
            .collect();
        let at = Where {
            path,
            line: entity.line,
            entity: &entity.name,
            origin: origin.clone(),
        };
        out.extend(judge(
            rule,
            f64::from(entity.metric(field)),
            ctx.limit(path, rule),
            before,
            &group,
            at,
        ));
    }
    out
}

// --- suppressions ---------------------------------------------------------------------------------------------

fn unjustified<'a>(
    ctx: &Context<'_>,
    analysis: &'a Analysis,
    path: &str,
) -> Vec<&'a forjen_contract::analysis::Suppression> {
    if ctx.policy.kind(path) == Kind::Test || !ctx.policy.rule("suppression").enabled {
        return Vec::new();
    }
    analysis
        .suppressions
        .iter()
        .filter(|s| !s.justified)
        .collect()
}

/// Unjustified suppressions may not grow over the file (or files) they came from. This is the one place
/// where a count is compared, because a suppression has no stable identity beyond its file.
fn suppressions(ctx: &Context<'_>, touched: &[String]) -> Vec<Finding> {
    let mut groups: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for path in touched {
        let key = ctx
            .origin
            .get(path)
            .cloned()
            .flatten()
            .unwrap_or_else(|| format!("\u{0}new:{path}"));
        groups.entry(key).or_default().push(path);
    }
    let mut out = Vec::new();
    for (origin, paths) in groups {
        let before = ctx
            .base
            .get(&origin)
            .map_or(0, |base| unjustified(ctx, base, &origin).len());
        let after: Vec<(&String, &forjen_contract::analysis::Suppression)> = paths
            .iter()
            .flat_map(|p| {
                unjustified(ctx, &ctx.head[*p], p)
                    .into_iter()
                    .map(move |s| (*p, s))
            })
            .collect();
        if after.len() <= before {
            continue;
        }
        let fresh: Vec<_> = after
            .iter()
            .filter(|(p, s)| ctx.change.edits(p, s.line, s.line))
            .cloned()
            .collect();
        let shown = if fresh.is_empty() {
            after.clone()
        } else {
            fresh
        };
        for (path, item) in shown.into_iter().take((after.len() - before).max(1)) {
            let mut finding = Finding::new("suppression", path, item.line, "", State::Grew);
            finding.value = Some(after.len() as f64);
            finding.before = Some(before as f64);
            finding.limit = Some(before as f64);
            finding.detail = item.text.clone();
            out.push(finding);
        }
    }
    out
}

// --- relations ------------------------------------------------------------------------------------------------

/// New import cycles and new forbidden dependencies; an import inside a cycle the base already had is
/// not new.
fn relations(ctx: &Context<'_>) -> Result<Vec<Finding>, String> {
    let head = Graph::build(ctx.head, ctx.policy)?;
    let base = Graph::build(ctx.base, ctx.policy)?;
    let ident = |path: &str| {
        ctx.origin
            .get(path)
            .cloned()
            .flatten()
            .unwrap_or_else(|| path.to_string())
    };
    let adj = head.adjacency();
    let together = graph::cycle_index(&base.adjacency());
    let forbidden = ctx
        .policy
        .profile
        .boundaries
        .as_ref()
        .map_or(&[][..], |b| b.forbidden.as_slice());
    let (cycles_on, layers_on) = (
        ctx.policy.rule("new-cycle").enabled,
        ctx.policy.rule("layer").enabled,
    );
    let mut out = Vec::new();
    for ((src, dst), edge) in &head.edges {
        let (a, b) = (ident(src), ident(dst));
        let known = base.edges.get(&(a.clone(), b.clone()));
        if cycles_on && edge.loads && !known.is_some_and(|k| k.loads) {
            let same = together
                .get(&a)
                .is_some_and(|i| together.get(&b) == Some(i));
            if let Some(cycle) = (!same).then(|| graph::reaches(&adj, dst, src)).flatten() {
                let mut finding = Finding::new("new-cycle", src, edge.line, dst, State::New);
                finding.detail = std::iter::once(src.clone())
                    .chain(cycle)
                    .collect::<Vec<_>>()
                    .join(" → ");
                out.push(finding);
            }
        }
        if !layers_on {
            continue;
        }
        if let Some(rule) = head.violation(src, dst, forbidden) {
            // The base already had this violation: the same import between the same layers. A file moved
            // into another layer, keeping its import, breaks the rule anew.
            let old = known.is_some()
                && base.violation(&a, &b, forbidden).is_some()
                && base.component.get(&a) == head.component.get(src)
                && base.component.get(&b) == head.component.get(dst);
            if !old {
                let mut finding = Finding::new("layer", src, edge.line, dst, State::New);
                finding.detail = format!(
                    "{} may not depend on {}{}",
                    rule.from,
                    rule.to,
                    if rule.why.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", rule.why)
                    }
                );
                out.push(finding);
            }
        }
    }
    if cycles_on {
        let reported: BTreeSet<(String, String)> = out
            .iter()
            .filter(|f| f.rule == "new-cycle")
            .map(|f| (f.path.clone(), f.entity.clone()))
            .collect();
        out.extend(
            component_cycles(&head, &base)
                .into_iter()
                .filter(|f| !reported.contains(&(f.path.clone(), f.entity.clone()))),
        );
    }
    Ok(out)
}

/// A new import between components that closes a cycle between components that had none.
fn component_cycles(head: &Graph, base: &Graph) -> Vec<Finding> {
    let head_edges = head.component_edges();
    let base_edges = base.component_edges();
    let adjacency = |edges: &BTreeMap<(String, String), (String, String, u32)>| {
        let mut adj = graph::Adjacency::new();
        for (a, b) in edges.keys() {
            adj.entry(a.clone()).or_default().insert(b.clone());
        }
        adj
    };
    let adj = adjacency(&head_edges);
    let together = graph::cycle_index(&adjacency(&base_edges));
    let mut out = Vec::new();
    for ((a, b), (src, dst, line)) in &head_edges {
        let same = together.get(a).is_some_and(|i| together.get(b) == Some(i));
        if base_edges.contains_key(&(a.clone(), b.clone())) || same {
            continue;
        }
        if let Some(cycle) = graph::reaches(&adj, b, a) {
            let mut finding = Finding::new("new-cycle", src, *line, dst, State::New);
            finding.detail = format!(
                "components: {}",
                std::iter::once(a.clone())
                    .chain(cycle)
                    .collect::<Vec<_>>()
                    .join(" → ")
            );
            out.push(finding);
        }
    }
    out
}

fn duplication(ctx: &Context<'_>) -> Vec<Finding> {
    let rule = ctx.policy.rule("duplication");
    if !rule.enabled {
        return Vec::new();
    }
    let tests = rule.tests.unwrap_or(false);
    let counted = |snapshot: &Snapshot| -> BTreeSet<String> {
        snapshot
            .keys()
            .filter(|p| tests || ctx.policy.kind(p) != Kind::Test)
            .cloned()
            .collect()
    };
    let min_lines = rule
        .min_lines
        .unwrap_or(ctx.policy.defaults.window_min_lines);
    clones::new_clones(
        ctx.head,
        ctx.base,
        ctx.change,
        &counted(ctx.head),
        &counted(ctx.base),
    )
    .into_iter()
    .filter(|c| c.end - c.line + 1 >= min_lines)
    .map(|c| {
        let mut finding = Finding::new("duplication", &c.path, c.line, &c.other, State::New);
        finding.value = Some(f64::from(c.end - c.line + 1));
        finding.detail = format!(
            "lines {}-{} repeat {}:{}-{}",
            c.line, c.end, c.other, c.other_line, c.other_end
        );
        finding
    })
    .collect()
}

// --- scope ----------------------------------------------------------------------------------------------------

/// Measured source code that leaves for a place where its debt would stop being judged: a file renamed to
/// a path the policy excludes or treats as a test, a file newly marked as generated, or functions and
/// classes that left the measured sources and turn up outside them with the same code.
///
/// `outside` holds the analyses of the head files the change touched that are not measured sources.
pub fn scope_escapes(
    policy: &Policy,
    change: &Change,
    base: &Snapshot,
    head: &Snapshot,
    outside: &Snapshot,
) -> Vec<Finding> {
    let is_source = |path: &str| policy.kind(path) == Kind::Source;
    let mut found: BTreeMap<String, (String, &'static str)> = BTreeMap::new();
    for (new, old) in &change.renames {
        if base.contains_key(old) && is_source(old) {
            if !head.contains_key(new) {
                found.insert(new.clone(), (old.clone(), "excluded"));
            } else if !is_source(new) {
                found.insert(new.clone(), (old.clone(), "test"));
            }
        }
    }
    for path in &change.modified {
        if base.contains_key(path) && is_source(path) && !head.contains_key(path) {
            found
                .entry(path.clone())
                .or_insert((path.clone(), "excluded"));
        }
    }
    let kept: BTreeSet<&String> = head
        .iter()
        .filter(|(p, _)| is_source(p))
        .flat_map(|(_, a)| a.entities.iter().map(|e| &e.hash))
        .collect();
    let gone: HashMap<&String, &String> = base
        .iter()
        .filter(|(p, _)| is_source(p))
        .flat_map(|(p, a)| a.entities.iter().map(move |e| (&e.hash, p)))
        .filter(|(hash, _)| !kept.contains(hash))
        .collect();
    let escaped = outside.iter().chain(
        head.iter()
            .filter(|(p, _)| !is_source(p) && change.touched().contains(*p)),
    );
    for (path, analysis) in escaped {
        if found.contains_key(path) {
            continue;
        }
        let mut hits: BTreeMap<&String, usize> = BTreeMap::new();
        for entity in analysis
            .entities
            .iter()
            .filter(|e| e.code_lines >= ESCAPE_MIN_LINES)
        {
            if let Some(source) = gone.get(&entity.hash) {
                *hits.entry(source).or_default() += 1;
            }
        }
        if let Some((source, _)) = hits
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        {
            let now = if head.contains_key(path) {
                "test"
            } else {
                "excluded"
            };
            found.insert(path.clone(), (source.clone(), now));
        }
    }
    found
        .into_iter()
        .map(|(new, (old, now))| {
            let mut finding = Finding::new("scope-escape", &new, 1, &old, State::New);
            finding.detail = format!("measured code from {old} is now {now}");
            allow(policy, finding)
        })
        .collect()
}

/// Marks a finding that does not block: an exception in force, or a rule that only reports.
pub fn allow(policy: &Policy, mut finding: Finding) -> Finding {
    if let Some(exception) =
        policy.exception(&finding.rule, &finding.path, &finding.entity, finding.value)
    {
        finding.allowed = Some(Allowed::Exception {
            reason: exception.reason.clone(),
            owner: exception.owner.clone(),
            expires: exception.expires.clone(),
        });
    } else {
        let rule = policy.rule(&finding.rule);
        if !rule.blocking {
            finding.allowed = Some(Allowed::Advisory { reason: rule.why });
        }
    }
    finding
}
