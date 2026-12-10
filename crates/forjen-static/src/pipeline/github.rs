//! GitHub Actions: the workflows of `.github/workflows`, and the composite actions of the repository.

use forjen_contract::pipeline::{Action, Job, MatrixAxis, Pipeline, Step, StepKind, Task, Trigger};
use serde_json::Value;

use super::{Repo, classify, run_step, strings, text};
use crate::yaml;

const WORKFLOWS: &str = ".github/workflows";

pub fn workflows(repo: &mut Repo<'_>, tasks: &[Task]) -> Vec<Pipeline> {
    let mut out = Vec::new();
    for name in repo.list(WORKFLOWS).into_iter().filter(|n| n.ends_with(".yml") || n.ends_with(".yaml")) {
        let file = format!("{WORKFLOWS}/{name}");
        let Some(source) = repo.read(&file) else {
            repo.unknown(&file, &file, "not read: larger than the limit, binary, or past the budget of files");
            continue;
        };
        match yaml::parse(&source) {
            Ok(doc) if doc.get("jobs").is_some_and(Value::is_object) => out.push(workflow(repo, &file, &doc, tasks)),
            Ok(_) => repo.unknown(&file, &file, "no jobs: not a workflow"),
            Err(why) => repo.unknown(&file, &file, &format!("not valid YAML: {why}")),
        }
    }
    out
}

fn workflow(repo: &mut Repo<'_>, file: &str, doc: &Value, tasks: &[Task]) -> Pipeline {
    let triggers = triggers(doc.get("on"));
    let reusable = triggers.iter().any(|t| t.event == "workflow_call");
    let (concurrency, cancel_in_progress) = concurrency(doc.get("concurrency"));
    // Called by another repository's workflow, it runs in that repository's checkout; called only
    // with other triggers too, its commands are this repository's.
    repo.called = reusable && triggers.len() == 1;
    let mut jobs: Vec<Job> = doc["jobs"].as_object().into_iter().flatten().map(|(id, def)| job(repo, file, id, def, tasks)).collect();
    repo.called = false;
    jobs.sort_by(|a, b| a.id.cmp(&b.id));
    Pipeline {
        system: "github-actions".into(),
        file: file.into(),
        name: doc.get("name").map(text).unwrap_or_default(),
        triggers,
        reusable,
        concurrency,
        cancel_in_progress,
        stages: Vec::new(),
        jobs,
        depth: 0,
    }
}

fn triggers(on: Option<&Value>) -> Vec<Trigger> {
    let mut out: Vec<Trigger> = match on {
        Some(Value::String(event)) => vec![Trigger { event: event.clone(), filters: Vec::new() }],
        Some(Value::Array(events)) => events.iter().map(|e| Trigger { event: text(e), filters: Vec::new() }).collect(),
        Some(Value::Object(events)) => events
            .iter()
            .map(|(event, def)| {
                let mut filters = Vec::new();
                for key in ["branches", "branches-ignore", "tags", "tags-ignore", "paths", "paths-ignore", "types", "workflows"] {
                    filters.extend(strings(def.get(key)).into_iter().map(|v| format!("{key}: {v}")));
                }
                if let (true, Value::Array(crons)) = (event == "schedule", def) {
                    filters.extend(crons.iter().filter_map(|c| c.get("cron")).map(|c| format!("cron: {}", text(c))));
                }
                Trigger { event: event.clone(), filters }
            })
            .collect(),
        _ => Vec::new(),
    };
    out.sort_by(|a, b| a.event.cmp(&b.event));
    out
}

fn concurrency(value: Option<&Value>) -> (String, bool) {
    match value {
        Some(Value::Object(c)) => {
            (c.get("group").map(text).unwrap_or_default(), c.get("cancel-in-progress").is_some_and(|v| v == &Value::Bool(true)))
        }
        Some(other) => (text(other), false),
        None => (String::new(), false),
    }
}

fn job(repo: &mut Repo<'_>, file: &str, id: &str, def: &Value, tasks: &[Task]) -> Job {
    let runner = match def.get("runs-on") {
        Some(Value::Object(group)) => {
            let mut labels = strings(group.get("labels"));
            labels.extend(group.get("group").map(|g| format!("group: {}", text(g))));
            labels
        }
        other => strings(other),
    };
    let (matrix, matrix_size) = matrix(def.get("strategy").and_then(|s| s.get("matrix")));
    let environment = match def.get("environment") {
        Some(Value::Object(e)) => e.get("name").map(text).unwrap_or_default(),
        Some(other) => text(other),
        None => String::new(),
    };
    let steps: Vec<Step> = def.get("steps").and_then(Value::as_array).into_iter().flatten().map(|s| step(repo, file, s, tasks)).collect();
    let mut caches: Vec<String> = steps.iter().filter_map(|s| s.uses.as_ref().and_then(|u| cache_of(&u.target))).collect();
    caches.extend(def.get("steps").and_then(Value::as_array).into_iter().flatten().filter_map(cache_input));
    caches.sort();
    caches.dedup();
    Job {
        id: id.into(),
        name: def.get("name").map(text).unwrap_or_default(),
        stage: String::new(),
        needs: strings(def.get("needs")),
        runner,
        condition: def.get("if").map(text).unwrap_or_default(),
        matrix,
        matrix_size,
        environment,
        services: def.get("services").and_then(Value::as_object).map(|s| s.keys().cloned().collect()).unwrap_or_default(),
        timeout_minutes: def.get("timeout-minutes").and_then(Value::as_f64),
        continue_on_error: def.get("continue-on-error").is_some_and(|v| v == &Value::Bool(true)),
        calls: def.get("uses").map(|u| repo.reference(&text(u), true)),
        caches,
        steps,
        kinds: Vec::new(),
        deploys: false,
    }
}

/// The axes of a matrix and the jobs it makes, when every axis is written out.
fn matrix(value: Option<&Value>) -> (Vec<MatrixAxis>, Option<u32>) {
    let Some(value) = value else {
        return (Vec::new(), None);
    };
    let Value::Object(axes) = value else {
        return (vec![MatrixAxis { name: "(computed)".into(), values: Vec::new() }], None);
    };
    let mut out = Vec::new();
    let mut size: Option<u32> = Some(1);
    for (name, values) in axes {
        if name == "include" || name == "exclude" {
            continue;
        }
        match values {
            Value::Array(items) => {
                size = size.map(|s| s.saturating_mul(items.len() as u32));
                out.push(MatrixAxis { name: name.clone(), values: items.iter().map(text).collect() });
            }
            _ => {
                size = None;
                out.push(MatrixAxis { name: name.clone(), values: Vec::new() });
            }
        }
    }
    let extra = axes.get("include").and_then(Value::as_array).map(|i| i.len() as u32).unwrap_or(0);
    let removed = axes.get("exclude").and_then(Value::as_array).map(|i| i.len() as u32).unwrap_or(0);
    let size = size.map(|s| if out.is_empty() { extra } else { s.saturating_sub(removed) + extra });
    (out, size)
}

fn step(repo: &mut Repo<'_>, file: &str, def: &Value, tasks: &[Task]) -> Step {
    let name = def.get("name").map(text).unwrap_or_default();
    let mut step = match (def.get("uses"), def.get("run")) {
        (Some(uses), _) => {
            let reference = repo.reference(&text(uses), false);
            let kind = action_step_kind(&reference.target, &name);
            Step { name, uses: Some(reference), kind, ..Step::default() }
        }
        (None, Some(run)) => {
            let mut step = run_step(repo, &name, &text(run), file, tasks);
            if matches!(step.kind, StepKind::Other | StepKind::Script) {
                step.kind = classify::name_kind(&step.name).unwrap_or(step.kind);
            }
            step
        }
        _ => Step { name, ..Step::default() },
    };
    step.condition = def.get("if").map(text).unwrap_or_default();
    step.continue_on_error = def.get("continue-on-error").is_some_and(|v| v == &Value::Bool(true));
    step
}

fn action_step_kind(target: &str, name: &str) -> StepKind {
    match classify::action_kind(target) {
        StepKind::Other => classify::name_kind(name).unwrap_or(StepKind::Other),
        kind => kind,
    }
}

/// `actions/cache` is a cache whatever it holds.
fn cache_of(target: &str) -> Option<String> {
    target.to_ascii_lowercase().starts_with("actions/cache").then(|| "actions/cache".to_string())
}

/// `setup-*` actions that cache through an input: `cache: pip`, `enable-cache: false`.
fn cache_input(step: &Value) -> Option<String> {
    let uses = step.get("uses").map(text)?;
    let action = uses.split('@').next().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_string();
    let with = step.get("with")?;
    if let Some(enabled) = with.get("enable-cache") {
        return Some(format!("{action}: {}", if text(enabled) == "false" { "disabled".to_string() } else { text(enabled) }));
    }
    with.get("cache").map(|c| format!("{action}: {}", text(c)))
}

/// The actions this repository holds: `.github/actions/<name>/action.yml`, and one at its root.
pub fn actions(repo: &mut Repo<'_>, tasks: &[Task]) -> Vec<Action> {
    let mut dirs: Vec<String> = repo.entries(".github/actions", true).into_iter().map(|d| format!(".github/actions/{d}")).collect();
    dirs.push(String::new());
    let mut out = Vec::new();
    for dir in dirs {
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let Some((file, source)) =
            ["action.yml", "action.yaml"].iter().find_map(|f| repo.read(&format!("{prefix}{f}")).map(|t| (format!("{prefix}{f}"), t)))
        else {
            continue;
        };
        let doc = match yaml::parse(&source) {
            Ok(doc) => doc,
            Err(why) => {
                repo.unknown(&file, &file, &format!("not valid YAML: {why}"));
                continue;
            }
        };
        let runs = doc.get("runs").cloned().unwrap_or(Value::Null);
        repo.action = Some(if dir.is_empty() { ".".into() } else { dir.clone() });
        let steps = runs.get("steps").and_then(Value::as_array).into_iter().flatten().map(|s| step(repo, &file, s, tasks)).collect();
        repo.action = None;
        out.push(Action {
            path: if dir.is_empty() { ".".into() } else { dir },
            name: doc.get("name").map(text).unwrap_or_default(),
            using: runs.get("using").map(text).unwrap_or_default(),
            steps,
        });
    }
    out
}
