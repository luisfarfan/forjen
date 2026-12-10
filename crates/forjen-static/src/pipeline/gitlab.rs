//! GitLab CI: `.gitlab-ci.yml` with its local includes, `extends`, `default` and `!reference` resolved
//! as GitLab does; includes from another project, a URL, a template or a component are unknown.

use forjen_contract::pipeline::{Job, MatrixAxis, Pipeline, Reference, Step, StepKind, Task, Trigger};
use serde_json::{Map, Value};

use super::{Repo, classify, run_step, strings, text};
use crate::yaml;

const ROOT: &str = ".gitlab-ci.yml";
/// Keys at the top of a GitLab file that are not jobs.
const RESERVED: &[&str] =
    &["image", "services", "stages", "types", "before_script", "after_script", "variables", "cache", "include", "workflow", "default", "spec"];
/// Keys `default:` gives a job that lacks them.
const DEFAULTS: &[&str] =
    &["image", "services", "before_script", "after_script", "cache", "tags", "timeout", "retry", "interruptible", "artifacts", "hooks", "id_tokens"];
const MAX_INCLUDES: usize = 50;
const MAX_EXTENDS: usize = 11;

pub fn pipelines(repo: &mut Repo<'_>, tasks: &[Task]) -> Vec<Pipeline> {
    let Some(source) = repo.read(ROOT) else {
        return Vec::new();
    };
    let doc = match yaml::parse(&source) {
        Ok(Value::Object(doc)) => doc,
        Ok(_) => return Vec::new(),
        Err(why) => {
            repo.unknown(ROOT, ROOT, &format!("not valid YAML: {why}"));
            return Vec::new();
        }
    };
    let mut seen = vec![ROOT.to_string()];
    let doc = with_includes(repo, doc, ROOT, &mut seen);
    let root = Value::Object(doc.clone());
    let defaults = doc.get("default").cloned().unwrap_or(Value::Null);
    let mut jobs = Vec::new();
    for (id, def) in &doc {
        if RESERVED.contains(&id.as_str()) || id.starts_with('.') || !def.is_object() {
            continue;
        }
        let mut def = extended(repo, &doc, def, 0);
        for key in DEFAULTS {
            if let (Some(obj), Some(value)) = (def.as_object_mut(), defaults.get(*key)) {
                obj.entry(key.to_string()).or_insert_with(|| value.clone());
            }
        }
        let def = references(repo, &root, &def);
        jobs.push(job(repo, id, &def, tasks));
    }
    jobs.sort_by(|a, b| a.id.cmp(&b.id));
    vec![Pipeline {
        system: "gitlab-ci".into(),
        file: ROOT.into(),
        name: doc.get("workflow").and_then(|w| w.get("name")).map(text).unwrap_or_default(),
        triggers: triggers(doc.get("workflow")),
        reusable: doc.contains_key("spec"),
        concurrency: String::new(),
        cancel_in_progress: doc.get("workflow").and_then(|w| w.get("auto_cancel")).is_some(),
        stages: strings(doc.get("stages")),
        jobs,
        depth: 0,
    }]
}

/// The file with the local files it includes merged under it: what it says itself wins.
fn with_includes(repo: &mut Repo<'_>, mut doc: Map<String, Value>, file: &str, seen: &mut Vec<String>) -> Map<String, Value> {
    let includes: Vec<Value> = match doc.remove("include") {
        Some(Value::Array(items)) => items,
        Some(one) => vec![one],
        None => return doc,
    };
    let mut merged = Map::new();
    for include in includes {
        let (kind, target) = include_target(&include);
        if kind != "gitlab-local" {
            repo.unknown(format!("include {kind}: {target}"), file, "outside this repository: FORJEN does not fetch");
            continue;
        }
        let path = target.trim_start_matches('/').to_string();
        if path.contains('*') {
            repo.unknown(format!("include local: {target}"), file, "a pattern of files: not expanded");
            continue;
        }
        if seen.contains(&path) || seen.len() >= MAX_INCLUDES {
            continue;
        }
        seen.push(path.clone());
        match repo.read(&path).map(|t| yaml::parse(&t)) {
            Some(Ok(Value::Object(inner))) => {
                let inner = with_includes(repo, inner, &path, seen);
                deep_merge(&mut merged, inner);
            }
            Some(Err(why)) => repo.unknown(format!("include local: {target}"), file, &format!("not valid YAML: {why}")),
            _ => repo.unknown(format!("include local: {target}"), file, "no such file in the repository"),
        }
    }
    deep_merge(&mut merged, doc);
    merged
}

fn include_target(include: &Value) -> (&'static str, String) {
    match include {
        Value::String(s) if s.starts_with("http://") || s.starts_with("https://") => ("gitlab-remote", s.clone()),
        Value::String(s) => ("gitlab-local", s.clone()),
        Value::Object(map) => {
            for (key, kind) in [
                ("local", "gitlab-local"),
                ("project", "gitlab-project"),
                ("remote", "gitlab-remote"),
                ("template", "gitlab-template"),
                ("component", "gitlab-component"),
            ] {
                if let Some(v) = map.get(key) {
                    let mut target = text(v);
                    if key == "project" {
                        target = format!("{target} {}", strings(map.get("file")).join(","));
                    }
                    return (kind, target);
                }
            }
            ("gitlab-unknown", Value::Object(map.clone()).to_string())
        }
        other => ("gitlab-unknown", text(other)),
    }
}

/// Mappings merged key by key; anything else replaced.
fn deep_merge(base: &mut Map<String, Value>, over: Map<String, Value>) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(Value::Object(inner)), Value::Object(value)) => deep_merge(inner, value),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// A job with what it `extends` merged under it, deepest first.
fn extended(repo: &mut Repo<'_>, doc: &Map<String, Value>, def: &Value, depth: usize) -> Value {
    let Value::Object(own) = def else {
        return def.clone();
    };
    let parents = strings(own.get("extends"));
    if parents.is_empty() {
        return def.clone();
    }
    if depth >= MAX_EXTENDS {
        repo.unknown(format!("extends: {}", parents.join(",")), ROOT, "deeper than GitLab allows (11)");
        return def.clone();
    }
    let mut merged = Map::new();
    for parent in parents {
        match doc.get(&parent) {
            Some(p) => {
                if let Value::Object(p) = extended(repo, doc, p, depth + 1) {
                    deep_merge(&mut merged, p);
                }
            }
            None => repo.unknown(format!("extends: {parent}"), ROOT, "no such job or template in the files read"),
        }
    }
    let mut own = own.clone();
    own.remove("extends");
    deep_merge(&mut merged, own);
    Value::Object(merged)
}

/// `!reference [job, key, ...]` replaced by what it names; a list inside a list is flattened, as GitLab
/// does in scripts.
fn references(repo: &mut Repo<'_>, root: &Value, value: &Value) -> Value {
    match value {
        Value::Object(map) if map.len() == 1 && map.contains_key(yaml::REFERENCE) => {
            let path = strings(map.get(yaml::REFERENCE));
            let found = path.iter().try_fold(root, |node, key| node.get(key));
            match found {
                Some(v) => references(repo, root, v),
                None => {
                    repo.unknown(format!("!reference [{}]", path.join(", ")), ROOT, "names nothing in the files read");
                    Value::Null
                }
            }
        }
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), references(repo, root, v))).collect()),
        Value::Array(items) => Value::Array(items.iter().map(|v| references(repo, root, v)).collect()),
        other => other.clone(),
    }
}

/// Script lines, nested lists flattened.
fn script(value: Option<&Value>) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(items) => items.iter().for_each(|i| walk(i, out)),
            Value::Null => {}
            other => out.push(text(other)),
        }
    }
    let mut out = Vec::new();
    if let Some(v) = value {
        walk(v, &mut out);
    }
    out
}

fn environment(value: Option<&Value>) -> String {
    match value {
        Some(Value::Object(e)) => e.get("name").map(text).unwrap_or_default(),
        Some(other) => text(other),
        None => String::new(),
    }
}

/// A downstream pipeline the job starts.
fn trigger(value: &Value) -> Reference {
    let target = match value {
        Value::Object(m) => m.get("project").map(text).or_else(|| m.get("include").map(|i| i.to_string())).unwrap_or_default(),
        other => text(other),
    };
    Reference { target, kind: "gitlab-trigger".into(), pinned: String::new(), resolved: String::new() }
}

fn needs(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(|n| if n.is_object() { n.get("job").map(text) } else { Some(text(n)) }).collect(),
        _ => Vec::new(),
    }
}

/// Steps whose commands say nothing take the kind the job's name says, when it says one.
fn name_steps(steps: &mut [Step], id: &str) {
    let silent = !steps.is_empty() && steps.iter().all(|s| matches!(s.kind, StepKind::Other | StepKind::Script));
    if let Some(named) = classify::name_kind(id).filter(|_| silent) {
        for step in steps {
            step.kind = named;
        }
    }
}

fn job(repo: &mut Repo<'_>, id: &str, def: &Value, tasks: &[Task]) -> Job {
    let mut steps: Vec<Step> = Vec::new();
    for section in ["before_script", "script", "after_script"] {
        let lines = script(def.get(section));
        if !lines.is_empty() {
            steps.push(run_step(repo, section, &lines.join("\n"), ROOT, tasks));
        }
    }
    let mut runner = strings(def.get("tags"));
    if let Some(image) = def.get("image") {
        runner.push(format!("image: {}", def.get("image").and_then(|i| i.get("name")).map(text).unwrap_or_else(|| text(image))));
    }
    let (matrix, matrix_size) = parallel(def.get("parallel"));
    let environment = environment(def.get("environment"));
    let calls = def.get("trigger").map(trigger);
    if let Some(call) = &calls {
        repo.unknown(format!("trigger: {}", call.target), ROOT, "a downstream pipeline: its jobs are not read");
    }
    let needs = needs(def.get("needs"));
    name_steps(&mut steps, id);
    Job {
        id: id.into(),
        name: String::new(),
        stage: def.get("stage").map(text).unwrap_or_else(|| "test".into()),
        needs,
        runner,
        condition: condition(def),
        matrix,
        matrix_size,
        environment,
        services: strings(def.get("services")),
        timeout_minutes: def.get("timeout").map(text).and_then(|t| minutes(&t)),
        continue_on_error: def.get("allow_failure").is_some_and(|v| v != &Value::Bool(false)),
        calls,
        caches: cache(def.get("cache")),
        steps,
        kinds: Vec::new(),
        deploys: false,
    }
}

fn condition(def: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(Value::Array(rules)) = def.get("rules") {
        parts.extend(rules.iter().filter_map(|r| r.get("if")).map(|c| format!("if {}", text(c))));
    }
    for key in ["only", "except"] {
        if let Some(v) = def.get(key) {
            parts.push(format!("{key}: {}", if v.is_object() { v.to_string() } else { strings(Some(v)).join(",") }));
        }
    }
    parts.join(" | ")
}

fn parallel(value: Option<&Value>) -> (Vec<MatrixAxis>, Option<u32>) {
    match value {
        Some(Value::Number(n)) => (vec![MatrixAxis { name: "parallel".into(), values: Vec::new() }], n.as_u64().map(|n| n as u32)),
        Some(Value::Object(p)) => {
            let Some(Value::Array(entries)) = p.get("matrix") else {
                return (Vec::new(), None);
            };
            let mut axes: Vec<MatrixAxis> = Vec::new();
            let mut size = 0u32;
            for entry in entries.iter().filter_map(Value::as_object) {
                let mut product = 1u32;
                for (name, values) in entry {
                    let values = strings(Some(values));
                    product = product.saturating_mul(values.len().max(1) as u32);
                    match axes.iter_mut().find(|a| &a.name == name) {
                        Some(axis) => axis.values.extend(values),
                        None => axes.push(MatrixAxis { name: name.clone(), values }),
                    }
                }
                size = size.saturating_add(product);
            }
            (axes, Some(size))
        }
        _ => (Vec::new(), None),
    }
}

fn cache(value: Option<&Value>) -> Vec<String> {
    let entries: Vec<&Value> = match value {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(one @ Value::Object(_)) => vec![one],
        _ => Vec::new(),
    };
    entries
        .into_iter()
        .map(|c| {
            let key = c.get("key").map(|k| if k.is_object() { k.to_string() } else { text(k) }).unwrap_or_default();
            let policy = c.get("policy").map(text).unwrap_or_default();
            format!("gitlab: {key}{}", if policy.is_empty() { String::new() } else { format!(" ({policy})") })
        })
        .collect()
}

/// `1h 30m`, `90 minutes`, `2h`: minutes.
fn minutes(value: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut number = String::new();
    let mut any = false;
    for token in value.split_whitespace().flat_map(|t| {
        let split = t.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(t.len());
        [t[..split].to_string(), t[split..].to_string()]
    }) {
        if token.is_empty() {
            continue;
        }
        if let Ok(n) = token.parse::<f64>() {
            number = n.to_string();
            continue;
        }
        let n: f64 = number.parse().ok()?;
        let unit = token.to_ascii_lowercase();
        total += if unit.starts_with('h') {
            n * 60.0
        } else if unit.starts_with("m") {
            n
        } else if unit.starts_with('s') {
            n / 60.0
        } else if unit.starts_with('d') {
            n * 1440.0
        } else {
            return None;
        };
        any = true;
        number.clear();
    }
    any.then_some(total)
}

/// `workflow: rules:` say which sources start a pipeline; without them GitLab's defaults apply.
fn triggers(workflow: Option<&Value>) -> Vec<Trigger> {
    let Some(Value::Array(rules)) = workflow.and_then(|w| w.get("rules")) else {
        return vec![Trigger { event: "default".into(), filters: Vec::new() }];
    };
    let source = regex::Regex::new(r#"\$CI_PIPELINE_SOURCE\s*==\s*["']([a-z_]+)["']"#).expect("a valid expression");
    let mut out: Vec<Trigger> = Vec::new();
    for rule in rules {
        let condition = rule.get("if").map(text).unwrap_or_default();
        if rule.get("when").map(text).as_deref() == Some("never") {
            continue;
        }
        let events: Vec<String> = source.captures_iter(&condition).map(|c| c[1].to_string()).collect();
        let events = if events.is_empty() { vec!["rules".to_string()] } else { events };
        for event in events {
            match out.iter_mut().find(|t| t.event == event) {
                Some(t) => t.filters.push(condition.clone()),
                None => out.push(Trigger { event, filters: vec![condition.clone()] }),
            }
        }
    }
    out.sort_by(|a, b| a.event.cmp(&b.event));
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn timeouts_read_as_gitlab_writes_them() {
        assert_eq!(super::minutes("1h 30m"), Some(90.0));
        assert_eq!(super::minutes("2 hours"), Some(120.0));
        assert_eq!(super::minutes("45m"), Some(45.0));
        assert_eq!(super::minutes("soon"), None);
    }
}
