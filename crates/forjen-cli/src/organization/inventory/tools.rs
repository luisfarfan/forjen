//! What each task runs. Its commands are split as `pipeline discover` splits them (quotes, substitutions,
//! `sh -c '…'` and wrappers read through; launchers such as `npx`, `pnpm exec` and `uv run` dropped). A
//! call of another task, script or of an executable the repository builds is a reference; any other
//! program is a tool a stack recognizes, else one a manifest of the repository declares (Native First),
//! else unknown. A tool's kind is the kind of the stack commands it recognizes: a tool is a test runner
//! because a stack runs it as a `test` command, never because of the name of the task that runs it.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::inventory::{EntryState, Suite, TaskEntry, TaskShape};
use forjen_contract::pack::StackDef;
use forjen_contract::pipeline::Task;
use forjen_contract::profile::{CheckDecl, CheckKind};
use forjen_static::pipeline::classify;
use regex::Regex;

use super::native::Native;

/// The shell's grammar and builtins, git, and the interpreters that run a file or inline code: nothing
/// a stack or a manifest declares, nothing to resolve.
const SHELL: &[&str] = &[
    "echo", "printf", "cd", "export", "set", "unset", "true", "false", "exit", "test", "[", "[[", "source", ".", "eval", "shift", "read", "wait",
    "trap", "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "until", "case", "esac", "break", "continue", "return", "local",
    "declare", "readonly", "typeset", "let", "command", "type", "hash", "alias", "unalias", "umask", "ulimit", "times", "getopts", "pushd", "popd",
    "dirs", "builtin", "exec", "function", "select", "git", "sh", "bash", "zsh", "dash", "python", "python3", "node",
];

/// The base system's utilities (POSIX, coreutils, BSD and the network basics every CI image and
/// workstation carries): a task needs them as it needs the shell.
const SYSTEM: &[&str] = &[
    "rm",
    "mkdir",
    "rmdir",
    "cp",
    "mv",
    "cat",
    "touch",
    "ls",
    "chmod",
    "chown",
    "ln",
    "pwd",
    "grep",
    "egrep",
    "fgrep",
    "sed",
    "awk",
    "find",
    "xargs",
    "head",
    "tail",
    "wc",
    "sort",
    "uniq",
    "tr",
    "cut",
    "tee",
    "kill",
    "pkill",
    "pgrep",
    "env",
    "date",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "sleep",
    "seq",
    "mktemp",
    "uname",
    "id",
    "whoami",
    "hostname",
    "which",
    "nohup",
    "setsid",
    "timeout",
    "time",
    "diff",
    "cmp",
    "comm",
    "paste",
    "join",
    "fold",
    "expand",
    "nl",
    "od",
    "xxd",
    "stat",
    "du",
    "df",
    "tar",
    "gzip",
    "gunzip",
    "zip",
    "unzip",
    "shasum",
    "sha256sum",
    "sha1sum",
    "md5sum",
    "md5",
    "base64",
    "cksum",
    "curl",
    "wget",
    "openssl",
    "ssh",
    "scp",
    "rsync",
    "ps",
    "lsof",
    "nc",
    "tput",
    "stty",
    "yes",
    "printenv",
    "install",
    "file",
    "chgrp",
    "sync",
    "open",
    "xdg-open",
    "pbcopy",
    "column",
];

/// Modules of Python's standard library run with `python -m` (the ones a task runs: tests, byte
/// compilation, packaging, servers).
const PYTHON_STDLIB: &[&str] = &[
    "unittest",
    "compileall",
    "py_compile",
    "venv",
    "ensurepip",
    "pip",
    "http",
    "json",
    "doctest",
    "timeit",
    "cprofile",
    "profile",
    "pdb",
    "trace",
    "zipfile",
    "tarfile",
    "site",
    "sqlite3",
    "pydoc",
    "webbrowser",
    "base64",
    "calendar",
    "ast",
    "tokenize",
    "uuid",
];

/// A word that can name a program: anything else (`$engine`, `{`, `--flag`, a fragment of inline code)
/// is shell syntax or a value known only when it runs, never a tool to declare.
fn program_name(word: &str) -> bool {
    word.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && word.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// `docker --version`, `fvm flutter --version`, `cargo help`: asking a tool what it is, not using it.
fn probe(words: &[String]) -> bool {
    let rest: Vec<&str> = words[1..].iter().map(String::as_str).filter(|w| !w.starts_with('-') || !matches!(*w, "-q" | "--quiet")).collect();
    let asks = |w: &str| matches!(w, "--version" | "-v" | "-V" | "version" | "--help" | "-h" | "help");
    rest.last().is_some_and(|w| asks(w)) && rest.len() <= 2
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
                let kinds = commands.iter().filter(|(_, run)| rx.is_match(run)).map(|(kind, _)| *kind).chain(tool.kind).collect();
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
pub fn tasks(tasks: &[Task], known: &Known, native: &Native, script_prefix: &str) -> Vec<TaskEntry> {
    tasks.iter().map(|task| entry(task, tasks, known, native, script_prefix)).collect()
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
    declared: BTreeSet<String>,
    /// Each unknown program, with the subcommand it was first seen with (`cargo` → `build`).
    unknown: BTreeMap<String, Option<String>>,
    /// Commands that count for its shape: tools, calls and unknown programs.
    commands: usize,
    wrapped: bool,
    dynamic: bool,
}

/// `python -m x`, or `$PYTHON -m x` of a make recipe: a module, not a program.
fn module_call(first: &str, words: &[String]) -> bool {
    let python = matches!(first, "python" | "python3") || words[0].starts_with('$');
    python && words.get(1).is_some_and(|w| w == "-m")
}

/// Not a program to resolve: not a name, the shell's grammar or builtins, the base system's utilities,
/// or a version or help probe.
fn nothing_to_resolve(first: &str, words: &[String]) -> bool {
    !program_name(first) || SHELL.contains(&first) || SYSTEM.contains(&first) || probe(words)
}

impl Reached {
    fn line(&mut self, line: &classify::Line, all: &[Task], known: &Known, native: &Native) {
        let words = &line.words;
        if line.wrapper {
            self.wrapped = true;
            return;
        }
        if let Some(reference) = classify::reference(line) {
            self.commands += 1;
            self.reference(reference, words, all, known);
            return;
        }
        let first = words[0].rsplit('/').next().unwrap_or(&words[0]).to_string();
        if module_call(&first, words) {
            return self.module(words, known, native);
        }
        let matched = known.matching(&words.join(" "));
        if !matched.is_empty() {
            self.commands += 1;
            self.tools.extend(matched);
            return;
        }
        if words[0].starts_with('$') || (first == "eval" && words.len() > 1) {
            self.dynamic = true;
            return;
        }
        if nothing_to_resolve(&first, words) {
            return;
        }
        // A launcher (`pnpm install`, `pnpm -F web test`) runs something of the repository: it counts.
        self.commands += 1;
        if !known.launchers.contains(&first) {
            self.program(first, words, native);
        }
    }

    /// A program no stack recognizes: one the repository builds, one its manifests declare, or unknown.
    fn program(&mut self, first: String, words: &[String], native: &Native) {
        if native.builds(&first) {
            self.refs.insert(format!("bin:{first}"));
        } else if native.declares(&first) {
            self.declared.insert(first);
        } else {
            let sub = words.get(1).filter(|w| !w.is_empty() && !w.starts_with('-') && w.chars().all(|c| c.is_ascii_lowercase() || c == '-'));
            self.unknown.entry(first).or_insert_with(|| sub.cloned());
        }
    }

    /// `python -m <module>`: a tool a stack recognizes (`pytest`), a module of the standard library, of
    /// the repository or of a declared dependency, else unknown.
    fn module(&mut self, words: &[String], known: &Known, native: &Native) {
        let Some(module) = words.get(2).filter(|m| program_name(m)) else {
            return;
        };
        let matched = known.matching(&words[2..].join(" "));
        if !matched.is_empty() {
            self.commands += 1;
            self.tools.extend(matched);
            return;
        }
        let top = module.split('.').next().unwrap_or(module).to_ascii_lowercase();
        if PYTHON_STDLIB.contains(&top.as_str()) {
            return;
        }
        self.commands += 1;
        if native.has_module(module) {
            self.declared.insert(top);
        } else {
            self.unknown.entry(top).or_insert(None);
        }
    }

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

    fn shape(&self) -> TaskShape {
        match self.commands {
            0 if self.dynamic => TaskShape::Wrapper,
            0 => TaskShape::Shell,
            1 if self.wrapped || self.dynamic => TaskShape::Wrapper,
            1 if self.tools.is_empty() && self.declared.is_empty() && self.unknown.is_empty() && self.refs.len() == 1 => TaskShape::Alias,
            1 => TaskShape::Command,
            _ => TaskShape::Pipeline,
        }
    }
}

fn entry(task: &Task, all: &[Task], known: &Known, native: &Native, script_prefix: &str) -> TaskEntry {
    let mut reached = Reached::default();
    for line in classify::lines(&classify::shell_text(&task.runner, &task.run)) {
        reached.line(&line, all, known, native);
    }
    let shape = reached.shape();
    let Reached { tools, refs, declared, unknown, dynamic, .. } = reached;
    let hint = hint(&unknown);
    let unknown: Vec<String> = unknown.into_keys().collect();
    let state = if !unknown.is_empty() {
        EntryState::Unknown
    } else if tools.is_empty() && declared.is_empty() {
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
        declared: declared.into_iter().collect(),
        hint,
        unknown,
        state,
        shape: Some(shape),
        dynamic,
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
        "neither a stack nor a manifest of the repository declares {}: declare it where the repository declares its tools \
         (package.json, pyproject.toml, mise.toml [tools]) or add a stack to the organization's pack (stacks/<name>.toml) with \
         [[tool]] name = \"{name}\" match = '\\b{pattern}\\b', and a [[command]] of its kind (kind = \"test\" makes what runs it a suite)",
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
                identity: identity("", &classify::shell_text(&task.runner, &task.run), known),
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
        let identity = identity(&check.cwd, &check.run, known);
        out.push(Suite { name: format!("{}:{}", check.source, check.id), run: check.run.clone(), cwd: check.cwd.clone(), tools, state, identity });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Words that change how a test run is shown, watched or debugged, never what it tests.
const PRESENTATION: &[&str] = &[
    "--headed",
    "--ui",
    "--debug",
    "--watch",
    "--watchAll",
    "--verbose",
    "--color",
    "--colors",
    "--no-color",
    "--quiet",
    "--silent",
    "--reporter",
    "--trace",
    "--open",
    "-v",
    "-vv",
    "-vvv",
    "-q",
    "-qq",
    "-s",
];

/// The canonical text of what a task or command tests (see `Suite::identity`): its test commands, in
/// order, each from its test tool on, without the words in `PRESENTATION` (nor the value a `--reporter`
/// or `--trace` takes as the next word).
fn identity(cwd: &str, text: &str, known: &Known) -> String {
    let mut parts = Vec::new();
    for line in classify::lines(text) {
        let joined = line.words.join(" ");
        if !known.matching(&joined).iter().any(|t| known.is_test(t)) {
            continue;
        }
        let mut kept: Vec<&str> = line.env.iter().map(String::as_str).collect();
        let mut skip_value = false;
        for word in &line.words {
            if std::mem::take(&mut skip_value) && !word.starts_with('-') {
                continue;
            }
            let flag = word.split('=').next().unwrap_or(word);
            if PRESENTATION.contains(&flag) {
                skip_value = !word.contains('=') && matches!(flag, "--reporter" | "--trace");
                continue;
            }
            kept.push(word);
        }
        parts.push(kept.join(" "));
    }
    if parts.is_empty() {
        return String::new();
    }
    let at = if cwd.is_empty() { "." } else { cwd };
    format!("{at}: {}", parts.join(" && "))
}
