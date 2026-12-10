//! CI/CD discovery: what the pipelines of a repository declare, read as untrusted text. No workflow,
//! script, hook or task is run; nothing is fetched; links are not followed. A reference is resolved
//! only to a file that is here (or in another repository read in the same discovery); everything else
//! is listed as unknown with its reason, never guessed.

use std::collections::BTreeSet;
use std::path::Path;

use forjen_contract::pipeline::{Action, Job, Pipeline, Reference, RepoPipelines, Step, StepKind, Summary, Task, Unknown};

use crate::safe;

pub mod classify;
mod github;
mod gitlab;
mod shell;
mod tasks;

/// The most files one repository's discovery reads.
const MAX_READS: usize = 400;

/// A repository being read.
pub struct Repo<'a> {
    root: &'a Path,
    unknowns: Vec<Unknown>,
    resolved: u32,
    reads: usize,
    /// While an action is read: its directory. Its commands run in the checkout of whoever calls it,
    /// except paths under `$GITHUB_ACTION_PATH`, which are its own.
    action: Option<String>,
    /// While a reusable workflow is read: its commands run in the caller's checkout.
    called: bool,
}

impl<'a> Repo<'a> {
    fn new(root: &'a Path) -> Self {
        Repo { root, unknowns: Vec::new(), resolved: 0, reads: 0, action: None, called: false }
    }

    /// A file's text, inside the repository, within the budget of reads.
    fn read(&mut self, path: &str) -> Option<String> {
        if self.reads >= MAX_READS {
            return None;
        }
        let text = safe::read_text(self.root, path, safe::MAX_FILE_BYTES)?;
        self.reads += 1;
        Some(text)
    }

    fn is_file(&self, path: &str) -> bool {
        safe::resolve(self.root, path).ok().and_then(|p| std::fs::symlink_metadata(p).ok()).is_some_and(|m| m.is_file())
    }

    /// Names of the regular files (or, with `dirs`, the directories) directly in `dir`, sorted.
    fn entries(&self, dir: &str, dirs: bool) -> Vec<String> {
        let Ok(full) = safe::resolve(self.root, dir) else {
            return Vec::new();
        };
        let Ok(read) = std::fs::read_dir(full) else {
            return Vec::new();
        };
        let mut out: Vec<String> = read
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| if dirs { t.is_dir() } else { t.is_file() }))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .take(500)
            .collect();
        out.sort();
        out
    }

    fn list(&self, dir: &str) -> Vec<String> {
        self.entries(dir, false)
    }

    fn unknown(&mut self, what: impl Into<String>, file: &str, reason: &str) {
        self.unknowns.push(Unknown { what: what.into(), file: file.into(), reason: reason.into() });
    }

    /// The kind of a command and what it resolves to among the repository's tasks and files.
    fn command(&mut self, run: &str, file: &str, tasks: &[Task]) -> (StepKind, Vec<String>) {
        let mut kinds = Vec::new();
        let mut resolves = Vec::new();
        for line in classify::lines(run) {
            let mut kind = classify::line_kind(&line);
            if kind == StepKind::Script {
                kind = classify::name_kind(&line.words.join(" ")).unwrap_or(StepKind::Script);
            }
            if let Some(reference) = classify::reference(&line) {
                if let Some(found) = self.resolve(&reference, file, tasks) {
                    kind = classify::strongest([kind, found]);
                }
                resolves.push(reference);
            }
            kinds.push(kind);
        }
        let mut seen = BTreeSet::new();
        resolves.retain(|r| seen.insert(r.clone()));
        (classify::strongest(kinds), resolves)
    }

    /// Whether a reference names something here, and the kind of what it names when that is known.
    fn resolve(&mut self, reference: &str, file: &str, tasks: &[Task]) -> Option<StepKind> {
        let (runner, name) = reference.split_once(':')?;
        let own = self.action.as_deref().and_then(|dir| own_path(dir, name));
        if runner == "script" && name.starts_with('$') && own.is_none() {
            self.unknown(name, file, "a path built from a variable when it runs");
            return None;
        }
        if (self.action.is_some() || self.called) && own.is_none() && runner != "forjen" {
            self.unknown(format!("{runner} {name}"), file, "runs in the checkout of the repository that calls it: resolved there, not here");
            return classify::name_kind(name);
        }
        let name = own.as_deref().unwrap_or(name);
        match runner {
            "forjen" => {
                self.resolved += 1;
                None
            }
            "script" => {
                if self.is_file(name) {
                    self.resolved += 1;
                    classify::name_kind(name)
                } else {
                    self.unknown(name, file, "no such file in the repository (it may be created by an earlier step, or live in another directory)");
                    None
                }
            }
            _ => match tasks.iter().find(|t| t.runner == runner && t.name == name) {
                Some(task) => {
                    self.resolved += 1;
                    Some(task.kind)
                }
                None => {
                    self.unknown(format!("{runner} {name}"), file, "the repository's runner files declare no such task");
                    None
                }
            },
        }
    }

    /// A step's `uses`: what kind of reference it is, and whether it is here.
    fn reference(&mut self, target: &str, workflow: bool) -> Reference {
        let target = target.trim();
        let (path, pinned) = match target.rsplit_once('@') {
            Some((p, r)) if r.len() == 40 && r.chars().all(|c| c.is_ascii_hexdigit()) => (p, "sha"),
            Some((p, r)) if r.starts_with('v') && r[1..].starts_with(|c: char| c.is_ascii_digit()) => (p, "tag"),
            Some((p, _)) => (p, "branch"),
            None => (target, ""),
        };
        let mut out = Reference { target: target.into(), kind: String::new(), pinned: pinned.into(), resolved: String::new() };
        if target.starts_with("docker://") {
            out.kind = "docker".into();
        } else if let Some(local) = path.strip_prefix("./") {
            out.kind = if workflow { "local-workflow" } else { "local-action" }.into();
            let here = if workflow {
                self.is_file(local)
            } else {
                self.is_file(&format!("{local}/action.yml")) || self.is_file(&format!("{local}/action.yaml"))
            };
            if here {
                out.resolved = "here".into();
                self.resolved += 1;
            } else {
                self.unknown(target, "", "a local reference to a file that is not in the repository");
            }
        } else {
            out.kind = if workflow { "remote-workflow" } else { "remote-action" }.into();
        }
        out
    }

    fn finish(self, repo: String, remote: String, pipelines: Vec<Pipeline>, actions: Vec<Action>, tasks: Vec<Task>) -> RepoPipelines {
        let mut systems: Vec<String> = pipelines.iter().map(|p| p.system.clone()).collect::<BTreeSet<_>>().into_iter().collect();
        systems.sort();
        RepoPipelines {
            repo,
            id: String::new(),
            remote,
            systems,
            pipelines,
            actions,
            tasks,
            unknowns: self.unknowns,
            summary: Summary { resolved: self.resolved, ..Summary::default() },
        }
    }
}

/// `$GITHUB_ACTION_PATH/x` or `${{ github.action_path }}/x`, inside an action at `dir`: the
/// repository path it names, `..` applied. None when it is not such a path or leaves the repository.
fn own_path(dir: &str, path: &str) -> Option<String> {
    let rest = ["$GITHUB_ACTION_PATH/", "${GITHUB_ACTION_PATH}/", "${{ github.action_path }}/"].iter().find_map(|p| path.strip_prefix(p))?;
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    for segment in rest.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// Every repository given, read; references between them resolved; counts made.
pub fn discover(roots: &[&Path]) -> Vec<RepoPipelines> {
    let mut out: Vec<RepoPipelines> = roots.iter().map(|root| one(root)).collect();
    cross_resolve(&mut out);
    for repo in &mut out {
        summarize(repo);
    }
    out
}

fn one(root: &Path) -> RepoPipelines {
    let name = root.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let mut repo = Repo::new(root);
    let mut tasks = tasks::read(&mut repo);
    tasks::classify(&mut repo, &mut tasks);
    let actions = github::actions(&mut repo, &tasks);
    let mut pipelines = github::workflows(&mut repo, &tasks);
    pipelines.extend(gitlab::pipelines(&mut repo, &tasks));
    for pipeline in &mut pipelines {
        pipeline.depth = depth(&pipeline.jobs);
    }
    repo.finish(name, remote(root), pipelines, actions, tasks)
}

/// The longest chain of `needs`, by jobs; a cycle counts once.
fn depth(jobs: &[Job]) -> u32 {
    fn walk(id: &str, jobs: &[Job], seen: &mut Vec<String>) -> u32 {
        if seen.iter().any(|s| s == id) {
            return 0;
        }
        seen.push(id.to_string());
        let below = jobs.iter().find(|j| j.id == id).map(|j| j.needs.iter().map(|n| walk(n, jobs, seen)).max().unwrap_or(0)).unwrap_or(0);
        seen.pop();
        1 + below
    }
    jobs.iter().map(|j| walk(&j.id, jobs, &mut Vec::new())).max().unwrap_or(0)
}

/// `owner/name` of the `origin` remote, read from the repository's git configuration (a linked
/// worktree's through its common directory). Empty when there is none.
pub fn remote(root: &Path) -> String {
    let dot = root.join(".git");
    let gitdir = match std::fs::symlink_metadata(&dot) {
        Ok(m) if m.is_dir() => dot,
        Ok(m) if m.is_file() => {
            let text = std::fs::read_to_string(&dot).unwrap_or_default();
            let Some(dir) = text.trim().strip_prefix("gitdir:") else {
                return String::new();
            };
            let dir = root.join(dir.trim());
            match std::fs::read_to_string(dir.join("commondir")) {
                Ok(common) => dir.join(common.trim()),
                Err(_) => dir,
            }
        }
        _ => return String::new(),
    };
    let Ok(meta) = std::fs::metadata(gitdir.join("config")) else {
        return String::new();
    };
    if meta.len() > 1024 * 1024 {
        return String::new();
    }
    let config = std::fs::read_to_string(gitdir.join("config")).unwrap_or_default();
    let mut in_origin = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line.replace(' ', "") == "[remote\"origin\"]";
        } else if in_origin && let Some(url) = line.strip_prefix("url").map(|r| r.trim_start().trim_start_matches('=').trim()) {
            return owner_name(url);
        }
    }
    String::new()
}

/// `owner/name` (or `group/sub/name`) of a git URL, without its host or `.git`.
pub fn owner_name(url: &str) -> String {
    let rest = url
        .split_once("://")
        .map(|(_, r)| r.split_once('/').map(|(_, p)| p).unwrap_or(""))
        .or_else(|| url.split_once(':').map(|(_, p)| p))
        .unwrap_or(url);
    rest.trim_matches('/').trim_end_matches(".git").to_string()
}

/// Remote actions and workflows that name another repository read in the same discovery.
fn cross_resolve(repos: &mut [RepoPipelines]) {
    let index: Vec<(String, Vec<Action>)> = repos.iter().map(|r| (r.remote.to_ascii_lowercase(), r.actions.clone())).collect();
    for repo in repos.iter_mut() {
        let mut resolver = Resolver { index: &index, unknown: Vec::new(), resolved: 0 };
        for pipeline in &mut repo.pipelines {
            for job in &mut pipeline.jobs {
                resolver.visit(&mut job.calls, None, &pipeline.file);
                for step in &mut job.steps {
                    resolver.visit(&mut step.uses, Some(&mut step.kind), &pipeline.file);
                }
            }
        }
        for action in &mut repo.actions {
            let file = format!("{}/action.yml", action.path);
            for step in &mut action.steps {
                resolver.visit(&mut step.uses, Some(&mut step.kind), &file);
            }
        }
        repo.summary.resolved += resolver.resolved;
        repo.unknowns.extend(resolver.unknown);
    }
}

/// Resolves a repository's remote references against the other repositories of a discovery.
struct Resolver<'a> {
    /// Each repository's remote (`owner/name`, lower case) and its actions.
    index: &'a [(String, Vec<Action>)],
    unknown: Vec<Unknown>,
    resolved: u32,
}

impl Resolver<'_> {
    /// The action a remote path names in a repository of the discovery: `Some(Some(kind))` an action
    /// found, `Some(None)` the repository is here but holds no such action, `None` no repository here.
    fn find(&self, target: &str) -> Option<Option<StepKind>> {
        let path = target.split('@').next().unwrap_or_default().to_ascii_lowercase();
        self.index.iter().filter(|(remote, _)| !remote.is_empty()).find_map(|(remote, actions)| {
            let inner = path.strip_prefix(remote.as_str())?.strip_prefix('/').unwrap_or_default();
            Some(actions.iter().find(|a| a.path.eq_ignore_ascii_case(inner)).map(|a| classify::strongest(a.steps.iter().map(|s| s.kind))))
        })
    }

    fn visit(&mut self, step: &mut Option<Reference>, kind: Option<&mut StepKind>, file: &str) {
        let Some(reference) = step.as_mut().filter(|r| r.kind.starts_with("remote-") && r.resolved.is_empty()) else {
            return;
        };
        match self.find(&reference.target) {
            Some(Some(action_kind)) => {
                reference.resolved = "workspace".into();
                self.resolved += 1;
                if let Some(kind) = kind.filter(|k| matches!(**k, StepKind::Other | StepKind::Script)) {
                    *kind = action_kind;
                }
            }
            Some(None) if reference.kind == "remote-workflow" => {
                reference.resolved = "workspace".into();
                self.resolved += 1;
            }
            _ if classify::action_kind(&reference.target) != StepKind::Other => reference.resolved = "by-name".into(),
            _ => self.unknown.push(Unknown {
                what: reference.target.clone(),
                file: file.into(),
                reason: "in another repository, not read in this discovery: FORJEN does not fetch".into(),
            }),
        }
    }
}

fn summarize(repo: &mut RepoPipelines) {
    for pipeline in &mut repo.pipelines {
        for job in &mut pipeline.jobs {
            let mut kinds: Vec<StepKind> = job.steps.iter().map(|s| s.kind).collect::<BTreeSet<_>>().into_iter().collect();
            if job.steps.is_empty()
                && let Some(named) = classify::name_kind(&job.id)
            {
                kinds.push(named);
            }
            job.kinds = kinds;
            job.deploys = !job.environment.is_empty() || job.kinds.contains(&StepKind::Deploy);
        }
    }
    repo.unknowns.sort_by(|a, b| (&a.file, &a.what).cmp(&(&b.file, &b.what)));
    repo.unknowns.dedup();
    let jobs = repo.pipelines.iter().flat_map(|p| &p.jobs);
    repo.summary = Summary {
        pipelines: repo.pipelines.len() as u32,
        jobs: jobs.clone().count() as u32,
        steps: jobs.clone().map(|j| j.steps.len() as u32).sum(),
        verifying_jobs: jobs.clone().filter(|j| j.kinds.iter().any(|k| k.verifies())).count() as u32,
        deploying_jobs: jobs.filter(|j| j.deploys).count() as u32,
        resolved: repo.summary.resolved,
        unknown: repo.unknowns.len() as u32,
    };
}

/// A step that runs a command.
fn run_step(repo: &mut Repo<'_>, name: &str, run: &str, file: &str, tasks: &[Task]) -> Step {
    let (kind, resolves) = repo.command(run, file, tasks);
    Step { name: name.into(), uses: None, run: classify::bounded(run), kind, resolves, continue_on_error: false, condition: String::new() }
}

/// Text of a YAML scalar, for fields that may be written as a string, a number or a boolean.
fn text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A field that may be one string or a list of them.
fn strings(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items.iter().map(text).filter(|s| !s.is_empty()).collect(),
        Some(serde_json::Value::Null) | None => Vec::new(),
        Some(other) => vec![text(other)],
    }
}

#[cfg(test)]
mod tests;
