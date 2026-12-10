//! What each task runs, by the stacks' declarations alone: its commands split as `pipeline discover`
//! splits them (launchers such as `npx`, `pnpm exec`, `uv run` and `python -m` dropped), a call of another
//! task or script kept as a reference, and every other command matched against each stack's `[[tool]]`.
//! A tool's kind is the kind of the stack commands it recognizes: a tool is a test runner because a
//! stack runs it as a `test` command, never because of the name of the task that runs it.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::inventory::{EntryState, Suite, TaskEntry};
use forjen_contract::pack::StackDef;
use forjen_contract::pipeline::Task;
use forjen_contract::profile::{CheckDecl, CheckKind};
use forjen_static::pipeline::classify;
use regex::Regex;

/// Commands of the shell itself, the system's utilities, git and the interpreters that run a file of the
/// repository: nothing a stack would declare, so nothing to resolve.
const SHELL: &[&str] = &[
    "echo", "printf", "cd", "export", "set", "unset", "true", "false", "exit", "test", "source", "eval", "shift", "read", "sleep", "wait", "trap",
    "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "case", "esac", "rm", "mkdir", "cp", "mv", "cat", "touch", "ls", "chmod", "ln",
    "pwd", "grep", "sed", "awk", "find", "xargs", "head", "tail", "wc", "sort", "uniq", "tr", "cut", "tee", "kill", "env", "date", "basename",
    "dirname", "git", "sh", "bash", "zsh", "python", "python3", "node",
];

/// A word that can name a program: anything else (`$(PYTHON)`, `{`, `--flag`, a fragment of inline code)
/// is shell syntax or a value known only when it runs, never a tool to declare.
fn program_name(word: &str) -> bool {
    word.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && word.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// The commands of a shell text as lines: here-documents and quoted strings that span lines (inline code
/// given to `python -c`) are input, not commands; a command substitution (`L="$(git rev-parse …)"`) is a
/// command of its own.
fn commands(text: &str) -> Vec<classify::Line> {
    classify::lines(&single_line_quotes(&without_heredocs(text)).replace("$(", "\n"))
}

/// A quoted string that spans lines becomes `"_"`.
fn single_line_quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' && c != '\'' {
            out.push(c);
            continue;
        }
        let (mut quoted, mut escaped, mut closed) = (String::new(), false, false);
        for next in chars.by_ref() {
            if next == c && !escaped {
                closed = true;
                break;
            }
            escaped = c == '"' && next == '\\' && !escaped;
            quoted.push(next);
        }
        // An unclosed quote is taken as written.
        let inner = if closed && quoted.contains('\n') { "_" } else { quoted.as_str() };
        out.push(c);
        out.push_str(inner);
        if closed {
            out.push(c);
        }
    }
    out
}

/// The text without the bodies of its here-documents (`python3 - <<EOF … EOF`): they are input to a
/// command, not commands.
fn without_heredocs(text: &str) -> String {
    let mut out = Vec::new();
    let mut until: Option<String> = None;
    for line in text.lines() {
        if let Some(word) = &until {
            if line.trim() == word {
                until = None;
            }
            continue;
        }
        if line.trim_start().starts_with('#') {
            continue;
        }
        out.push(line);
        until = heredoc_word(line);
    }
    out.join("\n")
}

/// The word that ends a here-document a line opens (`<<EOF`, `<<-'END'`). A shift (`$((1<<2))`) and a
/// here-string (`<<<`) open none: the word must start as a name does.
fn heredoc_word(line: &str) -> Option<String> {
    let at = line.find("<<")?;
    let rest = &line[at + 2..];
    if rest.starts_with('<') {
        return None;
    }
    let rest = rest.trim_start_matches(['-', '~']).trim_start().trim_start_matches(['\'', '"', '\\']);
    if !rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    Some(rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect())
}

/// The tools the stacks declare, each with the kinds of the stack commands it recognizes, and the
/// launchers of their runners (`pnpm`, `uv`): package managers, nothing to resolve.
pub struct Known {
    tools: Vec<(String, Regex, BTreeSet<CheckKind>)>,
    launchers: BTreeSet<String>,
}

impl Known {
    pub fn new(stacks: &[StackDef]) -> Result<Known, String> {
        let commands: Vec<(CheckKind, String)> =
            stacks.iter().flat_map(|s| s.commands.iter().map(|c| (c.kind, c.run.replace("{exec}", "")))).collect();
        let mut tools = Vec::new();
        let launchers = stacks
            .iter()
            .flat_map(|s| &s.runners)
            .flat_map(|r| [r.exec.split_whitespace().next(), r.scripts.split_whitespace().next()])
            .flatten()
            .map(str::to_string)
            .collect();
        for stack in stacks {
            for tool in &stack.tools {
                let rx = Regex::new(&tool.pattern).map_err(|e| format!("stack {}: tool {}: {e}", stack.name, tool.name))?;
                let kinds = commands.iter().filter(|(_, run)| rx.is_match(run)).map(|(kind, _)| *kind).collect();
                tools.push((tool.name.clone(), rx, kinds));
            }
        }
        Ok(Known { tools, launchers })
    }

    /// The names of the tools a command line runs.
    fn matching(&self, line: &str) -> Vec<String> {
        self.tools.iter().filter(|(_, rx, _)| rx.is_match(line)).map(|(name, _, _)| name.clone()).collect()
    }

    fn is_test(&self, name: &str) -> bool {
        self.tools.iter().any(|(n, _, kinds)| n == name && kinds.contains(&CheckKind::Test))
    }
}

/// Each task with what it reaches.
pub fn tasks(tasks: &[Task], known: &Known, script_prefix: &str) -> Vec<TaskEntry> {
    tasks.iter().map(|task| entry(task, tasks, known, script_prefix)).collect()
}

fn invocation(task: &Task, script_prefix: &str) -> String {
    match task.runner.as_str() {
        "npm" => format!("{script_prefix}{}", task.name),
        "mise" => format!("mise run {}", task.name),
        runner => format!("{runner} {}", task.name),
    }
}

/// What the commands of one task reach.
#[derive(Default)]
struct Reached {
    tools: BTreeSet<String>,
    refs: BTreeSet<String>,
    /// Each unknown program, with the subcommand it was first seen with (`cargo` → `build`).
    unknown: BTreeMap<String, Option<String>>,
}

impl Reached {
    fn line(&mut self, line: &classify::Line, all: &[Task], known: &Known) {
        if let Some(inner) = wrapped(line) {
            if !inner.words.is_empty() {
                self.line(&inner, all, known);
            }
            return;
        }
        let words = &line.words;
        if let Some(reference) = classify::reference(line) {
            self.reference(reference, words, all, known);
            return;
        }
        let matched = known.matching(&words.join(" "));
        if !matched.is_empty() {
            self.tools.extend(matched);
            return;
        }
        let first = words[0].rsplit('/').next().unwrap_or(&words[0]).to_string();
        if program_name(&first) && !SHELL.contains(&first.as_str()) && !known.launchers.contains(&first) {
            let sub = words.get(1).filter(|w| !w.is_empty() && !w.starts_with('-') && w.chars().all(|c| c.is_ascii_lowercase() || c == '-'));
            self.unknown.entry(first).or_insert_with(|| sub.cloned());
        }
    }
}

impl Reached {
    /// A call of a task or a script. One of this file is a reference. Any other is a script of the
    /// repository (not opened), a script of a workspace member, or a binary the package manager runs
    /// (`pnpm vitest`, `bun run vitest`): a tool its words name is said; otherwise it stays a reference,
    /// never an unknown tool.
    fn reference(&mut self, reference: String, words: &[String], all: &[Task], known: &Known) {
        let declared = reference.split_once(':').is_some_and(|(runner, name)| all.iter().any(|t| t.runner == runner && t.name == name));
        let matched = if declared { Vec::new() } else { known.matching(&words[1..].join(" ")) };
        if matched.is_empty() || reference.starts_with("script:") {
            self.refs.insert(reference);
        }
        self.tools.extend(matched);
    }
}

/// `forjen run [options] -- <command>` runs <command>: what it reaches is what the command reaches.
fn wrapped(line: &classify::Line) -> Option<classify::Line> {
    let w = &line.words;
    if w.len() < 3 || w[0] != "forjen" || w[1] != "run" {
        return None;
    }
    let at = w.iter().position(|x| x == "--")?;
    Some(classify::Line { words: w[at + 1..].to_vec() })
}

fn entry(task: &Task, all: &[Task], known: &Known, script_prefix: &str) -> TaskEntry {
    let mut reached = Reached::default();
    for line in commands(&task.run) {
        reached.line(&line, all, known);
    }
    let Reached { tools, refs, unknown } = reached;
    let hint = hint(&unknown);
    let unknown: Vec<String> = unknown.into_keys().collect();
    let state = if !unknown.is_empty() {
        EntryState::Unknown
    } else if tools.is_empty() {
        EntryState::Discovered
    } else {
        EntryState::Resolved
    };
    TaskEntry {
        runner: task.runner.clone(),
        name: task.name.clone(),
        file: task.file.clone(),
        run: task.run.clone(),
        invocation: invocation(task, script_prefix),
        tools: tools.into_iter().collect(),
        refs: refs.into_iter().collect(),
        hint,
        unknown,
        state,
    }
}

/// How an unknown tool becomes known: a stack of the organization's pack that declares it. The pattern
/// names the subcommand it was seen with (`\bcargo\s+build\b`): a tool takes the kind of every stack
/// command its pattern recognizes, and `\bcargo\b` would also recognize `cargo test` and make every
/// `cargo` a test runner.
fn hint(unknown: &BTreeMap<String, Option<String>>) -> String {
    let Some((first, sub)) = unknown.iter().next() else {
        return String::new();
    };
    let (name, pattern) = match sub {
        Some(sub) => (format!("{first}-{sub}"), format!("{}\\s+{}", regex::escape(first), regex::escape(sub))),
        None => (first.clone(), regex::escape(first)),
    };
    format!(
        "no stack declares {}: add a stack to the organization's pack (stacks/<name>.toml) with [[tool]] name = \"{name}\" match = '\\b{pattern}\\b', \
         and a [[command]] of its kind (kind = \"test\" makes what runs it a suite)",
        unknown.keys().cloned().collect::<Vec<_>>().join(", ")
    )
}

/// The test suites: every task that runs a test tool, and every stack `test` command whose conditions hold
/// and whose tools no such task runs already.
pub fn suites(tasks: &[TaskEntry], proposals: &[CheckDecl], known: &Known) -> Vec<Suite> {
    let mut out: Vec<Suite> = tasks
        .iter()
        .filter_map(|task| {
            let tools: Vec<String> = task.tools.iter().filter(|t| known.is_test(t)).cloned().collect();
            (!tools.is_empty()).then(|| Suite {
                name: format!("{}:{}", task.runner, task.name),
                run: task.invocation.clone(),
                cwd: String::new(),
                tools,
                state: task.state,
            })
        })
        .collect();
    let covered: BTreeSet<String> = out.iter().flat_map(|s| s.tools.clone()).collect();
    for check in proposals.iter().filter(|p| p.kind == CheckKind::Test && p.source.starts_with("pack:")) {
        let tools: Vec<String> = known.matching(&check.run).into_iter().filter(|t| known.is_test(t)).collect();
        if !tools.is_empty() && tools.iter().all(|t| covered.contains(t)) {
            continue;
        }
        let state = if tools.is_empty() { EntryState::Discovered } else { EntryState::Resolved };
        out.push(Suite { name: format!("{}:{}", check.source, check.id), run: check.run.clone(), cwd: check.cwd.clone(), tools, state });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}
