//! Discovery: which stacks a repository holds and which commands it verifies itself with.
//!
//! Sources, in order of trust: what the repository already declares (scripts of its task runners), then
//! what a pack knows about the stack. Everything found is a proposal with its source: nothing is run
//! here, and a proposal proves nothing until it has been seen working.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::pack::{StackDef, ToolDef};
use forjen_contract::profile::{Canary, CheckDecl, CheckKind, ExecClass, Signature};
use forjen_contract::report::DetectedStack;
use regex::Regex;

/// Kinds a project is expected to verify. The ones nothing was found for are reported as absent.
pub const EXPECTED: [CheckKind; 4] = [
    CheckKind::Test,
    CheckKind::Lint,
    CheckKind::Types,
    CheckKind::Format,
];
/// How deep under the root a project of a monorepo may be.
const MAX_DEPTH: usize = 3;

#[derive(Debug, Default)]
pub struct Discovery {
    pub stacks: Vec<DetectedStack>,
    pub proposals: Vec<CheckDecl>,
    pub absent: Vec<String>,
    /// Lockfiles and toolchain files found: when one changes, what was proven about a command is stale.
    pub lockfiles: Vec<String>,
    /// Commands that CI runs and no proposal covers, as `file: command`. Read as data, never run.
    pub seen_in_ci: Vec<String>,
}

pub struct Input<'a> {
    pub paths: &'a [String],
    pub read: &'a dyn Fn(&str) -> Option<String>,
    pub stacks: &'a [StackDef],
    /// Names of the languages with a structural definition.
    pub languages: &'a [String],
    pub skip: &'a dyn Fn(&str) -> bool,
}

pub fn kind_name(kind: CheckKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn discover(input: &Input<'_>) -> Result<Discovery, String> {
    let present: BTreeSet<&str> = input.paths.iter().map(String::as_str).collect();
    let mut out = Discovery::default();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut covered: BTreeMap<String, BTreeSet<CheckKind>> = BTreeMap::new();
    let tools = compile_tools(input.stacks)?;
    for stack in input.stacks {
        let mut dirs: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in input.paths {
            let (dir, name) = split(path);
            if stack.markers.iter().any(|m| m == name)
                && dir.split('/').filter(|s| !s.is_empty()).count() <= MAX_DEPTH
                && !(input.skip)(path)
            {
                dirs.entry(dir.to_string()).or_default().push(path.clone());
            }
        }
        if dirs.is_empty() {
            continue;
        }
        let support = if stack.languages.iter().any(|l| input.languages.contains(l)) {
            "certified"
        } else {
            "findings-only"
        };
        out.stacks.push(DetectedStack {
            name: stack.name.clone(),
            evidence: dirs.values().flatten().cloned().collect(),
            support: support.into(),
        });
        for dir in dirs.keys() {
            let project = Project {
                dir,
                present: &present,
                read: input.read,
            };
            out.lockfiles.extend(
                stack
                    .lockfiles
                    .iter()
                    .map(|l| project.path(l))
                    .filter(|p| present.contains(p.as_str())),
            );
            let runner = stack
                .runners
                .iter()
                .find(|r| r.when.is_empty() || project.has(&r.when));
            let done = covered.entry(dir.clone()).or_default();
            for (kind, run, source) in declared(&project, runner.map_or("", |r| r.scripts.as_str()))
            {
                if done.insert(kind) {
                    out.proposals
                        .push(proposal(&project, kind, run, source, &tools, &mut taken));
                }
            }
            for template in &stack.commands {
                // A command that needs no sign of its own belongs to the outermost project: the members
                // of a workspace are covered from its root.
                let outermost = !dirs.keys().any(|other| {
                    other != dir && (other.is_empty() || dir.starts_with(&format!("{other}/")))
                });
                let applies = if template.when_any.is_empty() {
                    outermost
                } else {
                    template.when_any.iter().any(|c| project.holds(c))
                };
                if applies && done.insert(template.kind) {
                    let run = template
                        .run
                        .replace("{exec}", runner.map_or("", |r| r.exec.as_str()));
                    let mut check = proposal(
                        &project,
                        template.kind,
                        run,
                        format!("pack:{}", stack.name),
                        &tools,
                        &mut taken,
                    );
                    check.class = template.class;
                    out.proposals.push(check);
                }
            }
        }
    }
    out.lockfiles.sort();
    out.lockfiles.dedup();
    let found: BTreeSet<CheckKind> = out.proposals.iter().map(|p| p.kind).collect();
    out.absent = EXPECTED
        .iter()
        .filter(|k| !found.contains(k))
        .map(|k| kind_name(*k))
        .collect();
    out.seen_in_ci = ci_commands(input, &tools, &out.proposals);
    Ok(out)
}

struct Project<'a> {
    dir: &'a str,
    present: &'a BTreeSet<&'a str>,
    read: &'a dyn Fn(&str) -> Option<String>,
}

impl Project<'_> {
    fn path(&self, name: &str) -> String {
        if self.dir.is_empty() {
            name.to_string()
        } else {
            format!("{}/{name}", self.dir)
        }
    }

    fn has(&self, name: &str) -> bool {
        self.present.contains(self.path(name).as_str())
    }

    /// `file` exists, or `file~text`: the file contains the text.
    fn holds(&self, condition: &str) -> bool {
        match condition.split_once('~') {
            None => self.has(condition),
            Some((file, text)) => {
                self.has(file)
                    && (self.read)(&self.path(file)).is_some_and(|content| content.contains(text))
            }
        }
    }
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

type CompiledTool<'a> = (&'a ToolDef, Regex);

fn compile_tools(stacks: &[StackDef]) -> Result<Vec<CompiledTool<'_>>, String> {
    let mut out = Vec::new();
    for stack in stacks {
        for tool in &stack.tools {
            let rx = Regex::new(&tool.pattern)
                .map_err(|e| format!("stack {}: tool {}: {e}", stack.name, tool.name))?;
            if !tool.signature.is_empty() {
                Regex::new(&tool.signature).map_err(|e| {
                    format!("stack {}: tool {} signature: {e}", stack.name, tool.name)
                })?;
            }
            out.push((tool, rx));
        }
    }
    Ok(out)
}

/// The tool a command line runs and where its name starts in the line: what precedes it is how the
/// project launches its tools (`uv run `, `pnpm exec `).
pub fn tool_match(stacks: &[StackDef], command: &str) -> Option<(ToolDef, usize)> {
    let tools = compile_tools(stacks).ok()?;
    tools
        .iter()
        .find_map(|(tool, rx)| rx.find(command).map(|m| ((*tool).clone(), m.start())))
}

/// The tool a command line runs, as far as the packs can tell.
pub fn tool_for<'a>(tools: &'a [CompiledTool<'a>], command: &str) -> Option<&'a ToolDef> {
    tools
        .iter()
        .find(|(_, rx)| rx.is_match(command))
        .map(|(tool, _)| *tool)
}

fn proposal(
    project: &Project<'_>,
    kind: CheckKind,
    run: String,
    source: String,
    tools: &[CompiledTool<'_>],
    taken: &mut BTreeSet<String>,
) -> CheckDecl {
    let base = if project.dir.is_empty() {
        kind_name(kind)
    } else {
        format!("{}-{}", project.dir.replace('/', "-"), kind_name(kind))
    };
    let mut id: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let mut n = 2;
    while !taken.insert(id.clone()) {
        id = format!("{base}-{n}");
        n += 1;
    }
    // A declared script is recognized by what it runs, not by its name.
    let body = source
        .strip_prefix("script:")
        .and_then(|s| script_body(project, s))
        .unwrap_or_default();
    let tool = tool_for(tools, &run).or_else(|| tool_for(tools, &body));
    let canary = tool.and_then(|t| t.canary.as_ref()).and_then(|template| {
        let dir = template.dirs.iter().find_map(|d| canary_dir(project, d))?;
        let path = if dir.is_empty() {
            template.file.clone()
        } else {
            format!("{dir}/{}", template.file)
        };
        Some(Canary {
            path,
            content: template.content.clone(),
            expect: template.expect.clone(),
        })
    });
    CheckDecl {
        id,
        kind,
        run,
        cwd: project.dir.to_string(),
        required: true,
        class: if matches!(kind, CheckKind::Test | CheckKind::Build) {
            ExecClass::Heavy
        } else {
            ExecClass::Light
        },
        paths: if project.dir.is_empty() {
            Vec::new()
        } else {
            vec![format!("{}/**", project.dir)]
        },
        timeout_secs: None,
        deterministic: true,
        env: Vec::new(),
        signature: tool.filter(|t| !t.signature.is_empty()).map(|t| Signature {
            pattern: t.signature.clone(),
            min: 1,
        }),
        canary,
        quarantine: None,
        accept_exit_code: String::new(),
        source,
    }
}

/// The first directory of the project that matches `pattern` (`tests`, `.`, `crates/*/tests`), as a
/// path relative to the project.
fn canary_dir(project: &Project<'_>, pattern: &str) -> Option<String> {
    if pattern == "." {
        return Some(String::new());
    }
    let prefix = if project.dir.is_empty() {
        String::new()
    } else {
        format!("{}/", project.dir)
    };
    let wanted: Vec<&str> = pattern.split('/').collect();
    project
        .present
        .iter()
        .filter_map(|p| p.strip_prefix(prefix.as_str()))
        .find_map(|rel| {
            let segments: Vec<&str> = rel.split('/').collect();
            let matches = segments.len() > wanted.len()
                && wanted
                    .iter()
                    .zip(&segments)
                    .all(|(w, s)| *w == "*" || w == s);
            matches.then(|| segments[..wanted.len()].join("/"))
        })
}

fn script_body(project: &Project<'_>, source: &str) -> Option<String> {
    let (file, name) = source.split_once('#')?;
    let text = (project.read)(file)?;
    if file.ends_with("package.json") {
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        return json.get("scripts")?.get(name)?.as_str().map(str::to_string);
    }
    // Makefile and justfile: the recipe lines under the target.
    let mut lines = text
        .lines()
        .skip_while(|l| !l.starts_with(&format!("{name}:")) && !l.starts_with(&format!("{name} ")))
        .skip(1);
    let body: Vec<&str> = lines
        .by_ref()
        .take_while(|l| l.starts_with([' ', '\t']) || l.is_empty())
        .collect();
    Some(body.join("\n"))
}

/// Script names that mean a kind of verification, by convention of the task runners.
fn kind_of(name: &str) -> Option<CheckKind> {
    match name {
        "test" | "tests" | "test:unit" | "unit" => Some(CheckKind::Test),
        "lint" | "lint:check" => Some(CheckKind::Lint),
        "typecheck" | "type-check" | "types" | "tsc" | "check-types" | "check:types" => {
            Some(CheckKind::Types)
        }
        "format:check" | "fmt:check" | "format-check" | "fmt-check" | "prettier:check"
        | "check-format" => Some(CheckKind::Format),
        "build" => Some(CheckKind::Build),
        _ => None,
    }
}

/// What the project's own task runners declare: `(kind, command, source)`.
fn declared(project: &Project<'_>, script_prefix: &str) -> Vec<(CheckKind, String, String)> {
    let mut out = Vec::new();
    let mut add = |file: &str, names: Vec<String>, launch: &dyn Fn(&str) -> String| {
        for name in names {
            if let Some(kind) = kind_of(&name) {
                out.push((
                    kind,
                    launch(&name),
                    format!("script:{}#{name}", project.path(file)),
                ));
            }
        }
    };
    if !script_prefix.is_empty()
        && let Some(text) = project
            .has("package.json")
            .then(|| (project.read)(&project.path("package.json")))
            .flatten()
    {
        let scripts = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|json| {
                json.get("scripts")
                    .and_then(|s| s.as_object())
                    .map(|s| s.keys().cloned().collect::<Vec<_>>())
            })
            .unwrap_or_default();
        add("package.json", scripts, &|name| {
            format!("{script_prefix}{name}")
        });
    }
    for file in ["mise.toml", ".mise.toml"] {
        if let Some(text) = project
            .has(file)
            .then(|| (project.read)(&project.path(file)))
            .flatten()
        {
            let tasks = toml::from_str::<toml::Table>(&text)
                .ok()
                .and_then(|table| {
                    table
                        .get("tasks")
                        .and_then(|t| t.as_table())
                        .map(|t| t.keys().cloned().collect::<Vec<_>>())
                })
                .unwrap_or_default();
            add(file, tasks, &|name| format!("mise run {name}"));
        }
    }
    let target = Regex::new(r"(?m)^([A-Za-z0-9_.-]+)(?:\s+[^:=\n]*)?:(?:[^=]|$)")
        .expect("a valid expression");
    for (file, launcher) in [
        ("Makefile", "make"),
        ("makefile", "make"),
        ("justfile", "just"),
        ("Justfile", "just"),
    ] {
        if let Some(text) = project
            .has(file)
            .then(|| (project.read)(&project.path(file)))
            .flatten()
        {
            let names = target
                .captures_iter(&text)
                .map(|c| c[1].to_string())
                .collect();
            add(file, names, &|name| format!("{launcher} {name}"));
        }
    }
    out
}

/// Commands in CI workflow files that run a known tool and that no proposal covers.
fn ci_commands(
    input: &Input<'_>,
    tools: &[CompiledTool<'_>],
    proposals: &[CheckDecl],
) -> Vec<String> {
    let mut out = Vec::new();
    for path in input.paths {
        let workflow = (path.starts_with(".github/workflows/")
            && (path.ends_with(".yml") || path.ends_with(".yaml")))
            || path == ".gitlab-ci.yml";
        if !workflow {
            continue;
        }
        let Some(text) = (input.read)(path) else {
            continue;
        };
        for line in text.lines() {
            let command = line
                .trim()
                .trim_start_matches("- ")
                .trim_start_matches("run:")
                .trim();
            if command.is_empty()
                || command.starts_with('#')
                || command.ends_with(':')
                || command.len() > 200
            {
                continue;
            }
            let known = tool_for(tools, command).is_some();
            let covered = proposals
                .iter()
                .any(|p| p.run == command || command.contains(&p.run));
            if known && !covered {
                out.push(format!("{path}: {command}"));
            }
        }
    }
    out.sort();
    out.dedup();
    out.truncate(20);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs;

    fn run(files: &[(&str, &str)]) -> Discovery {
        let paths: Vec<String> = files.iter().map(|(p, _)| p.to_string()).collect();
        let read = |path: &str| {
            files
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, t)| t.to_string())
        };
        let stacks = packs::core().stacks().unwrap();
        let languages = vec!["python".to_string(), "typescript".into(), "rust".into()];
        discover(&Input {
            paths: &paths,
            read: &read,
            stacks: &stacks,
            languages: &languages,
            skip: &|p| p.contains("node_modules/"),
        })
        .unwrap()
    }

    fn check<'a>(d: &'a Discovery, id: &str) -> &'a CheckDecl {
        d.proposals.iter().find(|p| p.id == id).unwrap_or_else(|| {
            panic!(
                "no {id} in {:?}",
                d.proposals.iter().map(|p| &p.id).collect::<Vec<_>>()
            )
        })
    }

    #[test]
    fn a_python_project_with_uv() {
        let d = run(&[
            (
                "pyproject.toml",
                "[tool.pytest.ini_options]\n[tool.ruff]\nline-length = 100\n",
            ),
            ("uv.lock", ""),
            ("tests/test_a.py", ""),
            ("src/app.py", ""),
        ]);
        assert_eq!(d.stacks[0].name, "python");
        assert_eq!(d.stacks[0].support, "certified");
        let test = check(&d, "test");
        assert_eq!(test.run, "uv run pytest -q");
        assert_eq!(test.source, "pack:python");
        assert_eq!(
            test.canary.as_ref().unwrap().path,
            "tests/test_forjen_canary.py"
        );
        assert!(test.signature.is_some());
        assert_eq!(
            check(&d, "lint").canary.as_ref().unwrap().path,
            "src/forjen_canary.py"
        );
        assert_eq!(d.absent, ["types", "format"]);
        assert_eq!(d.lockfiles, ["uv.lock"]);
    }

    #[test]
    fn declared_scripts_win_over_templates() {
        let d = run(&[
            (
                "package.json",
                r#"{"scripts": {"test": "vitest run --coverage", "lint": "eslint src", "dev": "vite"}}"#,
            ),
            ("pnpm-lock.yaml", ""),
            ("tsconfig.json", "{}"),
            ("vitest.config.ts", ""),
            ("src/main.ts", ""),
        ]);
        let test = check(&d, "test");
        assert_eq!(test.run, "pnpm run test");
        assert_eq!(test.source, "script:package.json#test");
        assert!(
            test.signature.is_some(),
            "recognized as vitest through the script body"
        );
        assert_eq!(
            test.canary.as_ref().unwrap().path,
            "src/forjen-canary.test.js"
        );
        assert_eq!(check(&d, "types").run, "pnpm exec tsc --noEmit");
        assert_eq!(d.absent, ["format"]);
    }

    #[test]
    fn a_monorepo_gets_one_set_per_project() {
        let d = run(&[
            ("services/api/pyproject.toml", "[tool.pytest.ini_options]\n"),
            ("services/api/tests/test_a.py", ""),
            ("apps/web/package.json", r#"{"scripts": {"test": "jest"}}"#),
            ("apps/web/node_modules/x/package.json", "{}"),
            ("Cargo.toml", "[workspace]\n"),
            ("crates/core/tests/it.rs", ""),
            (
                "Makefile",
                "test: build\n\tcargo test\n\nbuild:\n\tcargo build\n",
            ),
        ]);
        let api = check(&d, "services-api-test");
        assert_eq!(
            (api.cwd.as_str(), api.paths.as_slice()),
            ("services/api", &["services/api/**".to_string()][..])
        );
        assert_eq!(
            api.canary.as_ref().unwrap().path,
            "tests/test_forjen_canary.py"
        );
        assert_eq!(check(&d, "apps-web-test").run, "npm run test");
        let root = check(&d, "test");
        assert_eq!(
            (root.run.as_str(), root.source.as_str()),
            ("make test", "script:Makefile#test")
        );
        assert_eq!(
            root.canary.as_ref().unwrap().path,
            "crates/core/tests/forjen_canary.rs",
            "recognized as cargo test through the recipe"
        );
        assert!(d.proposals.iter().all(|p| !p.cwd.contains("node_modules")));
    }

    #[test]
    fn nothing_is_invented() {
        let d = run(&[("README.md", ""), ("notes.txt", "")]);
        assert!(d.stacks.is_empty() && d.proposals.is_empty());
        assert_eq!(d.absent, ["test", "lint", "types", "format"]);
    }

    #[test]
    fn ci_commands_are_read_as_data() {
        let d = run(&[
            ("go.mod", "module x\n"),
            (
                ".github/workflows/ci.yml",
                "jobs:\n  a:\n    steps:\n      - run: golangci-lint run --timeout 5m\n      - run: echo done\n",
            ),
        ]);
        assert_eq!(d.stacks[0].support, "findings-only");
        assert_eq!(
            d.seen_in_ci,
            [".github/workflows/ci.yml: golangci-lint run --timeout 5m"]
        );
    }
}
