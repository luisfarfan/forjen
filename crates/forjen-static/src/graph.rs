//! The import graph of a snapshot: which measured file imports which, and to which component each belongs.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use forjen_contract::analysis::Import;
use forjen_contract::profile::Forbidden;
use globset::GlobSet;

use crate::clones::Snapshot;
use crate::lang::Lang;
use crate::policy::{Policy, globs};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub line: u32,
    /// The edge can close a cycle: it is resolved when the module loads, in a language where that matters.
    pub loads: bool,
}

#[derive(Default)]
pub struct Graph {
    pub edges: BTreeMap<(String, String), Edge>,
    pub component: BTreeMap<String, String>,
}

pub type Adjacency = BTreeMap<String, BTreeSet<String>>;

impl Graph {
    pub fn build(snapshot: &Snapshot, policy: &Policy) -> Result<Graph, String> {
        let mut graph = Graph::default();
        let boundaries = policy.profile.boundaries.clone().unwrap_or_default();
        let components: Vec<(String, GlobSet)> = boundaries
            .components
            .iter()
            .map(|c| globs(&c.paths).map(|set| (c.name.clone(), set)))
            .collect::<Result<_, _>>()?;
        for (path, analysis) in snapshot {
            if let Some((name, _)) = components.iter().find(|(_, set)| set.is_match(path)) {
                graph.component.insert(path.clone(), name.clone());
            }
            let Some(lang) = policy.language(path) else {
                continue;
            };
            let declared = boundaries.roots.get(&lang.def.name);
            let roots = declared.unwrap_or(&lang.def.imports.roots);
            for import in &analysis.imports {
                let aliased = boundaries.aliases.iter().find_map(|(alias, target)| {
                    import
                        .module
                        .strip_prefix(alias.as_str())
                        .map(|rest| Import {
                            module: format!("/{target}{rest}"),
                            ..import.clone()
                        })
                });
                for target in resolve(
                    lang,
                    roots,
                    path,
                    aliased.as_ref().unwrap_or(import),
                    snapshot,
                ) {
                    if &target != path {
                        let edge = Edge {
                            line: import.line,
                            loads: lang.def.imports.cycles && !import.deferred,
                        };
                        let slot = graph.edges.entry((path.clone(), target)).or_insert(edge);
                        slot.loads |= edge.loads;
                    }
                }
            }
        }
        Ok(graph)
    }

    /// Edges that can close a cycle.
    pub fn adjacency(&self) -> Adjacency {
        let mut out = Adjacency::new();
        for ((src, dst), edge) in &self.edges {
            if edge.loads {
                out.entry(src.clone()).or_default().insert(dst.clone());
            }
        }
        out
    }

    /// Component → component edges with one file edge that produces each.
    pub fn component_edges(&self) -> BTreeMap<(String, String), (String, String, u32)> {
        let mut out = BTreeMap::new();
        for ((src, dst), edge) in &self.edges {
            let (Some(a), Some(b)) = (self.component.get(src), self.component.get(dst)) else {
                continue;
            };
            if a != b && edge.loads {
                out.entry((a.clone(), b.clone()))
                    .or_insert((src.clone(), dst.clone(), edge.line));
            }
        }
        out
    }

    /// The forbidden dependency an edge breaks, if any.
    pub fn violation<'a>(
        &self,
        src: &str,
        dst: &str,
        rules: &'a [Forbidden],
    ) -> Option<&'a Forbidden> {
        let (from, to) = (self.component.get(src)?, self.component.get(dst)?);
        rules.iter().find(|rule| {
            wildcard(&rule.from, from)
                && wildcard(&rule.to, to)
                && !rule.except.iter().any(|e| wildcard(e, from))
        })
    }
}

fn resolve(
    lang: &Lang,
    roots: &[String],
    importer: &str,
    import: &Import,
    files: &Snapshot,
) -> Vec<String> {
    let candidates = match lang.def.imports.style.as_str() {
        "dotted" => dotted(roots, importer, &import.module),
        "path" => pathlike(roots, importer, &import.module),
        "rust" => rust(importer, &import.module),
        _ => Vec::new(),
    };
    let find = |stem: &str| {
        lang.def
            .imports
            .suffixes
            .iter()
            .map(|suffix| format!("{stem}{suffix}"))
            .find(|p| files.contains_key(p))
    };
    let mut named = Vec::new();
    for candidate in &candidates {
        for name in &import.names {
            if let Some(hit) = find(&join(candidate, name)) {
                named.push(hit);
            }
        }
    }
    if !named.is_empty() {
        return named;
    }
    candidates
        .iter()
        .find_map(|c| find(c))
        .into_iter()
        .collect()
}

/// `*` in a pattern matches any run of characters.
fn wildcard(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut last_was_star = false;
    for part in parts {
        last_was_star = part.is_empty();
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.is_empty() || last_was_star || !pattern.contains('*') && rest.is_empty()
}

fn dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn join(base: &str, rest: &str) -> String {
    match (base.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_string(),
        (_, true) => base.to_string(),
        _ => format!("{base}/{rest}"),
    }
}

/// Resolves `.` and `..` segments; None when the path leaves the repository.
fn normalize(path: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            other => out.push(other),
        }
    }
    Some(out.join("/"))
}

fn dotted(roots: &[String], importer: &str, module: &str) -> Vec<String> {
    let dots = module.chars().take_while(|c| *c == '.').count();
    let rest = module[dots..].replace('.', "/");
    if dots > 0 {
        let mut base = dir(importer).to_string();
        for _ in 1..dots {
            base = dir(&base).to_string();
        }
        return vec![join(&base, &rest)];
    }
    roots.iter().map(|root| join(root, &rest)).collect()
}

fn pathlike(roots: &[String], importer: &str, module: &str) -> Vec<String> {
    let mut bases: Vec<String> = Vec::new();
    if let Some(absolute) = module.strip_prefix('/') {
        bases.extend(normalize(absolute)); // an alias, already mapped to a repository path
    } else if module.starts_with('.') {
        bases.extend(normalize(&join(dir(importer), module)));
    } else {
        bases.extend(roots.iter().map(|root| join(root, module)));
    }
    // `./x.js` in TypeScript sources names `./x.ts`.
    let mut out = bases.clone();
    for base in &bases {
        for ext in [".js", ".mjs", ".jsx"] {
            if let Some(stem) = base.strip_suffix(ext) {
                out.push(stem.to_string());
            }
        }
    }
    out
}

fn rust(importer: &str, module: &str) -> Vec<String> {
    let mut segments: Vec<&str> = module.split("::").collect();
    let file = importer.rsplit('/').next().unwrap_or("");
    let own = if matches!(file, "mod.rs" | "lib.rs" | "main.rs") {
        dir(importer).to_string()
    } else {
        join(dir(importer), file.trim_end_matches(".rs"))
    };
    let mut base = match segments.first().copied() {
        Some("crate") => match importer.rfind("src/") {
            Some(at) => importer[..at + 3].to_string(),
            None => return Vec::new(),
        },
        Some("self") => own,
        Some("super") => dir(&own).to_string(),
        _ => return Vec::new(),
    };
    segments.remove(0);
    while segments.first() == Some(&"super") {
        base = dir(&base).to_string();
        segments.remove(0);
    }
    // The last segments may name an item inside a module: try the longest module path first.
    (1..=segments.len())
        .rev()
        .map(|n| join(&base, &segments[..n].join("/")))
        .collect()
}

/// Strongly connected components with more than one node (Tarjan, without recursion).
pub fn cycles(adj: &Adjacency) -> Vec<Vec<String>> {
    let nodes: Vec<&String> = adj
        .keys()
        .chain(adj.values().flatten())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let ids: HashMap<&String, usize> = nodes.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let next: Vec<Vec<usize>> = nodes
        .iter()
        .map(|n| {
            adj.get(*n)
                .map_or(Vec::new(), |t| t.iter().map(|x| ids[x]).collect())
        })
        .collect();
    let n = nodes.len();
    let (mut index, mut low, mut on) = (vec![usize::MAX; n], vec![0usize; n], vec![false; n]);
    let (mut stack, mut counter, mut out) = (Vec::new(), 0usize, Vec::new());
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        while let Some(&(v, i)) = work.last() {
            if i == 0 {
                index[v] = counter;
                low[v] = counter;
                counter += 1;
                stack.push(v);
                on[v] = true;
            }
            if let Some(&w) = next[v].get(i) {
                work.last_mut().expect("just read").1 += 1;
                if index[w] == usize::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let mut component = Vec::new();
                while let Some(w) = stack.pop() {
                    on[w] = false;
                    component.push(nodes[w].clone());
                    if w == v {
                        break;
                    }
                }
                if component.len() > 1 {
                    component.sort();
                    out.push(component);
                }
            }
        }
    }
    out.sort();
    out
}

/// Node → index of its cycle, for nodes that are in one.
pub fn cycle_index(adj: &Adjacency) -> BTreeMap<String, usize> {
    cycles(adj)
        .into_iter()
        .enumerate()
        .flat_map(|(i, nodes)| nodes.into_iter().map(move |n| (n, i)))
        .collect()
}

/// The shortest path from `start` to `goal`, both included.
pub fn reaches(adj: &Adjacency, start: &str, goal: &str) -> Option<Vec<String>> {
    let mut previous: BTreeMap<String, Option<String>> =
        BTreeMap::from([(start.to_string(), None)]);
    let mut queue = VecDeque::from([start.to_string()]);
    while let Some(node) = queue.pop_front() {
        if node == goal {
            let mut path = vec![node.clone()];
            let mut at = &node;
            while let Some(Some(before)) = previous.get(at) {
                path.push(before.clone());
                at = before;
            }
            path.reverse();
            return Some(path);
        }
        for target in adj.get(&node).into_iter().flatten() {
            if !previous.contains_key(target) {
                previous.insert(target.clone(), Some(node.clone()));
                queue.push_back(target.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adj(edges: &[(&str, &str)]) -> Adjacency {
        let mut out = Adjacency::new();
        for (a, b) in edges {
            out.entry(a.to_string()).or_default().insert(b.to_string());
        }
        out
    }

    #[test]
    fn finds_cycles_and_paths() {
        let graph = adj(&[("a", "b"), ("b", "c"), ("c", "a"), ("c", "d"), ("e", "e")]);
        assert_eq!(
            cycles(&graph),
            vec![vec!["a".to_string(), "b".into(), "c".into()]]
        );
        assert_eq!(reaches(&graph, "b", "a").unwrap(), ["b", "c", "a"]);
        assert!(reaches(&graph, "d", "a").is_none());
    }

    #[test]
    fn wildcards_match_component_names() {
        assert!(
            wildcard("domain", "domain")
                && !wildcard("domain", "domain-x")
                && !wildcard("domain", "x")
        );
        assert!(
            wildcard("*", "anything")
                && wildcard("*-domain", "billing-domain")
                && !wildcard("*-domain", "billing-infra")
        );
        assert!(
            wildcard("billing-*", "billing-domain")
                && wildcard("a*c", "abc")
                && !wildcard("a*c", "abd")
        );
    }

    #[test]
    fn resolves_module_paths() {
        assert_eq!(
            pathlike(&[], "src/feature/b.ts", "/src/core/a"),
            ["src/core/a"]
        );
        assert_eq!(
            dotted(&["".into(), "src".into()], "src/app/main.py", "app.core.db"),
            ["app/core/db", "src/app/core/db"]
        );
        assert_eq!(
            dotted(&[], "src/app/api/routes.py", "..core"),
            ["src/app/core"]
        );
        assert_eq!(dotted(&[], "src/app/api/routes.py", "."), ["src/app/api"]);
        assert_eq!(
            pathlike(&[], "web/src/a/b.ts", "../c/d.js"),
            ["web/src/c/d.js", "web/src/c/d"]
        );
        assert!(pathlike(&[], "a.ts", "../../outside").is_empty());
        assert!(pathlike(&[], "a.ts", "react").is_empty());
        assert_eq!(
            rust("crates/x/src/a/b.rs", "crate::model::Item"),
            ["crates/x/src/model/Item", "crates/x/src/model"]
        );
        assert_eq!(
            rust("crates/x/src/a/b.rs", "super::c"),
            ["crates/x/src/a/c"]
        );
        assert_eq!(
            rust("crates/x/src/a/mod.rs", "self::c"),
            ["crates/x/src/a/c"]
        );
    }
}
