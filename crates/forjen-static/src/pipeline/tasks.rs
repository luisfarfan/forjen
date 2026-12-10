//! The tasks a repository's runners declare (`mise.toml`, `Makefile`, `package.json`, `justfile`), read
//! as text: what each runs and what it depends on.

use forjen_contract::pipeline::{StepKind, Task};

use super::Repo;
use super::classify::{bounded, lines, name_kind};

pub fn read(repo: &mut Repo<'_>) -> Vec<Task> {
    let mut out = Vec::new();
    for file in ["mise.toml", ".mise.toml", "mise/config.toml", ".config/mise.toml"] {
        if let Some(text) = repo.read(file) {
            mise(&text, file, &mut out);
        }
    }
    for dir in [".mise/tasks", "mise-tasks", ".config/mise/tasks", "mise/tasks"] {
        for name in repo.list(dir) {
            out.push(task("mise", &name, &format!("{dir}/{name}"), &format!("{dir}/{name}"), Vec::new()));
        }
    }
    for file in ["Makefile", "makefile", "GNUmakefile"] {
        if let Some(text) = repo.read(file) {
            make(&text, file, "make", &mut out);
        }
    }
    for file in ["justfile", "Justfile", ".justfile"] {
        if let Some(text) = repo.read(file) {
            make(&text, file, "just", &mut out);
        }
    }
    if let Some(text) = repo.read("package.json")
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(scripts) = json.get("scripts").and_then(|s| s.as_object())
    {
        for (name, run) in scripts {
            out.push(task("npm", name, "package.json", run.as_str().unwrap_or_default(), Vec::new()));
        }
    }
    out.sort_by(|a, b| (&a.runner, &a.name).cmp(&(&b.runner, &b.name)));
    out.dedup_by(|a, b| a.runner == b.runner && a.name == b.name);
    out
}

fn task(runner: &str, name: &str, file: &str, run: &str, depends: Vec<String>) -> Task {
    Task { runner: runner.into(), name: name.into(), file: file.into(), run: bounded(run), depends, kind: StepKind::Other, resolves: Vec::new() }
}

fn mise(text: &str, file: &str, out: &mut Vec<Task>) {
    let Ok(table) = toml::from_str::<toml::Table>(text) else {
        return;
    };
    let Some(tasks) = table.get("tasks").and_then(|t| t.as_table()) else {
        return;
    };
    let strings = |v: Option<&toml::Value>| -> Vec<String> {
        match v {
            Some(toml::Value::String(s)) => vec![s.clone()],
            Some(toml::Value::Array(items)) => items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        }
    };
    for (name, def) in tasks {
        let (run, depends) = match def {
            toml::Value::String(run) => (run.clone(), Vec::new()),
            toml::Value::Array(_) => (strings(Some(def)).join("\n"), Vec::new()),
            toml::Value::Table(t) => {
                let mut run = strings(t.get("run")).join("\n");
                if run.is_empty()
                    && let Some(script) = t.get("file").and_then(|f| f.as_str())
                {
                    run = script.to_string();
                }
                (run, strings(t.get("depends")))
            }
            _ => continue,
        };
        out.push(task("mise", name, file, &run, depends));
    }
}

/// Make and just: a target at the start of a line, its prerequisites after the colon, and the indented
/// recipe under it.
fn make(text: &str, file: &str, runner: &str, out: &mut Vec<Task>) {
    let target = regex::Regex::new(r"^([A-Za-z0-9_.:-]+?)(?:\s+[^:=\n]*)?:(?:\s+([^=\n#]*))?$").expect("a valid expression");
    let mut lines_iter = text.lines().peekable();
    while let Some(line) = lines_iter.next() {
        if line.starts_with([' ', '\t', '#', '.']) {
            continue;
        }
        let Some(caps) = target.captures(line.trim_end()) else {
            continue;
        };
        let name = caps[1].trim_end_matches(':').to_string();
        let depends: Vec<String> = caps.get(2).map(|m| m.as_str().split_whitespace().map(str::to_string).collect()).unwrap_or_default();
        let mut body = Vec::new();
        while let Some(next) = lines_iter.peek() {
            if next.starts_with([' ', '\t']) {
                body.push(next.trim().trim_start_matches(['@', '-']).to_string());
                lines_iter.next();
            } else {
                break;
            }
        }
        out.push(task(runner, &name, file, &body.join("\n"), depends));
    }
}

/// Each task's kind and references, now that every task is known: a task that only calls others takes
/// their kind.
pub fn classify(repo: &mut Repo<'_>, tasks: &mut [Task]) {
    for i in 0..tasks.len() {
        let text = super::classify::shell_text(&tasks[i].runner, &tasks[i].run);
        let (kind, resolves) = repo.command(&text, &tasks[i].file, tasks);
        let by_name = name_kind(&tasks[i].name);
        let task = &mut tasks[i];
        task.kind = match (kind, by_name) {
            (StepKind::Other | StepKind::Script, Some(named)) => named,
            (kind, _) => kind,
        };
        task.resolves = resolves;
    }
    // A task that runs only its dependencies (`ci = { depends = ["lint", "test"] }`) is as strong as them.
    for i in 0..tasks.len() {
        if tasks[i].kind == StepKind::Other && lines(&tasks[i].run).is_empty() && !tasks[i].depends.is_empty() {
            let kinds: Vec<StepKind> =
                tasks[i].depends.iter().filter_map(|d| tasks.iter().find(|t| t.runner == tasks[i].runner && &t.name == d)).map(|t| t.kind).collect();
            tasks[i].kind = super::classify::strongest(kinds);
        }
    }
}
