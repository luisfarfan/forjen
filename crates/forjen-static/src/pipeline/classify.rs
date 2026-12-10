//! What a command or an action does, read from its words: the kind of step, and what it resolves to
//! in the repository (a task of its runner, a script, FORJEN). Nothing is run.

use forjen_contract::pipeline::StepKind;

/// The most characters of a command kept as written.
pub const MAX_RUN_CHARS: usize = 2000;

/// The kinds in the order one step is named by: a step that tests and then deploys is a deployment.
const PRIORITY: &[StepKind] = &[
    StepKind::Deploy,
    StepKind::Release,
    StepKind::Verify,
    StepKind::Test,
    StepKind::Types,
    StepKind::Lint,
    StepKind::Security,
    StepKind::Build,
    StepKind::Artifact,
    StepKind::Cache,
    StepKind::Install,
    StepKind::Setup,
    StepKind::Checkout,
    StepKind::Notify,
    StepKind::Script,
    StepKind::Other,
];

/// The kind that names a set of them.
pub fn strongest(kinds: impl IntoIterator<Item = StepKind>) -> StepKind {
    let kinds: Vec<StepKind> = kinds.into_iter().collect();
    PRIORITY.iter().copied().find(|k| kinds.contains(k)).unwrap_or(StepKind::Other)
}

/// A command as the classification reads it: one logical line, its words.
pub struct Line {
    pub words: Vec<String>,
    /// The words of a wrapper before `--`: the command it starts is the next line.
    pub wrapper: bool,
    /// The assignments before the command (`BASE_URL=x pytest`): the environment it runs in.
    pub env: Vec<String>,
}

impl Line {
    /// A command as written: its leading assignments kept apart, its launchers dropped.
    fn read(words: Vec<String>, wrapper: bool) -> Line {
        let env = words.iter().take_while(|w| assignment(w)).cloned().collect();
        Line { words: strip_prefixes(words), wrapper, env }
    }
}

/// The simple commands of a shell text (`super::shell` splits them: quotes, substitutions, `sh -c`), each
/// read through its launchers. A wrapper that starts a command after `--` (`forjen run -- <command>`, a
/// script given as a variable: `python3 "$engine" run -- <command>`) is two lines: itself and the
/// command it starts.
pub fn lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for words in super::shell::commands(text) {
        let line = Line::read(words, false);
        let words = &line.words;
        let Some(first) = words.first() else { continue };
        let wraps = first == "forjen" && words.get(1).is_some_and(|w| w == "run")
            || matches!(first.as_str(), "python" | "python3" | "node" | "bash" | "sh") && words.get(1).is_some_and(|w| w.starts_with('$'));
        let inner = wraps.then(|| words.iter().position(|w| w == "--")).flatten().filter(|at| words.get(at + 1).is_some_and(|w| !w.starts_with('-')));
        match inner {
            Some(at) => {
                let wrapped = super::shell::commands(&words[at + 1..].iter().map(|w| quote(w)).collect::<Vec<_>>().join(" "));
                out.push(Line { words: words[..at].to_vec(), wrapper: true, env: line.env.clone() });
                out.extend(wrapped.into_iter().map(|w| Line::read(w, false)).filter(|l| !l.words.is_empty()));
            }
            None => out.push(line),
        }
    }
    out
}

/// The shell text of a task as its runner hands it to the shell. Make expands its own variables first:
/// `$(PYTHON)` and `${ARGS}` are values (kept marked by `$`), `$(shell cmd)` is a command, `$$` is `$`.
pub fn shell_text(runner: &str, run: &str) -> String {
    if runner != "make" {
        return run.to_string();
    }
    let variable = regex::Regex::new(r"\$[({]([A-Za-z0-9_.-]+(?::[^)}]*)?)[)}]").expect("a valid expression");
    let shell = regex::Regex::new(r"\$\(shell\s+").expect("a valid expression");
    let text = run.replace("$$", "\u{0}");
    let text = shell.replace_all(&text, "$$(");
    let text = variable.replace_all(&text, |caps: &regex::Captures| format!("${{make:{}}}", &caps[1]));
    make_functions(&text).replace('\u{0}', "$")
}

/// Make's own functions (`$(wildcard *.py)`, `$(notdir $(SRC))`) are values make computes, never commands
/// the shell runs: each becomes `${make:<function>}`. `$(shell …)` was made a command before.
fn make_functions(text: &str) -> String {
    const FUNCTIONS: &[&str] = &[
        "wildcard",
        "notdir",
        "dir",
        "basename",
        "suffix",
        "addprefix",
        "addsuffix",
        "subst",
        "patsubst",
        "strip",
        "findstring",
        "filter",
        "filter-out",
        "sort",
        "word",
        "words",
        "wordlist",
        "firstword",
        "lastword",
        "join",
        "foreach",
        "if",
        "or",
        "and",
        "call",
        "value",
        "eval",
        "origin",
        "flavor",
        "error",
        "warning",
        "info",
        "realpath",
        "abspath",
        "file",
        "let",
    ];
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("$(") {
        let after = &rest[at + 2..];
        let name: String = after.chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
        let called = FUNCTIONS.contains(&name.as_str()) && after[name.len()..].starts_with([' ', '\t']);
        if !called {
            out.push_str(&rest[..at + 2]);
            rest = after;
            continue;
        }
        let mut depth = 1usize;
        let end = after.char_indices().find_map(|(i, c)| {
            depth = match c {
                '(' => depth + 1,
                ')' => depth - 1,
                _ => depth,
            };
            (depth == 0).then_some(i + 1)
        });
        out.push_str(&rest[..at]);
        out.push_str(&format!("${{make:{name}}}"));
        rest = end.map_or("", |end| &after[end..]);
    }
    out.push_str(rest);
    out
}

/// A word as the shell would read it back unchanged.
fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Launchers that run the command after them: the command is what is classified.
fn strip_prefixes(mut words: Vec<String>) -> Vec<String> {
    loop {
        let Some(first) = words.first().map(String::as_str) else {
            return words;
        };
        let skip = match first {
            w if assignment(w) => 1,
            "sudo" | "time" | "exec" | "env" | "nice" | "nohup" | "setsid" | "npx" | "bunx" | "command" => 1,
            // Words of the shell's grammar before a command: `if pytest`, `do docker exec`, `! grep`.
            "!" | "{" | "}" | "if" | "then" | "else" | "elif" | "do" | "while" | "until" => 1,
            "uv" | "poetry" | "pipenv" | "hatch" | "pdm" | "rye" if words.get(1).map(String::as_str) == Some("run") => {
                2 + launcher_flags(&words[2..])
            }
            "pnpm" | "yarn" if words.get(1).map(String::as_str) == Some("exec") => 2,
            "python" | "python3" | "sh" | "bash" | "zsh" | "node" | "deno" | "bun"
                if words.get(1).is_some_and(|w| w.starts_with('-') && w != "-m" && w != "-c" && !(first == "node" && w == "-e")) =>
            {
                // `python3 -I script.py`, `bash -e scripts/x.sh`: drop the flag, keep the interpreter.
                words.remove(1);
                continue;
            }
            "python" | "python3" | "sh" | "bash" | "zsh" | "node" | "deno" | "bun" if words.get(1).is_some_and(|w| is_script(w)) => 1,
            _ => 0,
        };
        if skip == 0 {
            return words;
        }
        words.drain(..skip.min(words.len()));
    }
}

/// `NAME=value` before a command: the environment it runs in, whatever the value holds.
fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// How many words of a launcher's own options come first (`uv run --locked --extra x pytest`): the
/// options that take a value take the next word.
fn launcher_flags(words: &[String]) -> usize {
    const VALUED: &[&str] =
        &["--extra", "--group", "--with", "--package", "--project", "--directory", "--python", "--env-file", "--only-group", "-p"];
    let mut at = 0;
    while let Some(word) = words.get(at).filter(|w| w.starts_with('-') && *w != "--") {
        at += if VALUED.contains(&word.as_str()) { 2 } else { 1 };
    }
    at + usize::from(words.get(at).is_some_and(|w| w == "--"))
}

fn is_script(word: &str) -> bool {
    [".sh", ".bash", ".py", ".js", ".mjs", ".ts", ".rb", ".pl"].iter().any(|ext| word.ends_with(ext))
        || word.starts_with("./")
        || word.starts_with("scripts/")
        || word.starts_with("bin/")
}

/// What one line resolves to in the repository's runners: `mise:test`, `make:lint`, `npm:build`,
/// `just:ci`, `script:path`, `forjen:verify`.
pub fn reference(line: &Line) -> Option<String> {
    let w: Vec<&str> = line.words.iter().map(String::as_str).collect();
    let arg = |i: usize| w.get(i).copied().filter(|a| !a.starts_with('-')).map(str::to_string);
    match w.as_slice() {
        ["mise", "run" | "r", ..] => arg(2).map(|t| format!("mise:{t}")),
        ["mise", "tasks", "run", ..] => arg(3).map(|t| format!("mise:{t}")),
        ["make", ..] => w.iter().skip(1).find(|a| !a.starts_with('-') && !a.contains('=')).map(|t| format!("make:{t}")),
        ["npm" | "bun", "run", ..] => arg(2).map(|t| format!("npm:{t}")),
        ["npm", "test" | "t"] => Some("npm:test".into()),
        ["pnpm" | "yarn", "run", ..] => arg(2).map(|t| format!("npm:{t}")),
        ["pnpm" | "yarn", task, ..] if !matches!(*task, "install" | "i" | "add" | "dlx" | "--version") && !task.starts_with('-') => {
            Some(format!("npm:{task}"))
        }
        ["just", ..] => arg(1).map(|t| format!("just:{t}")),
        ["forjen", sub, ..] if !sub.starts_with('-') => Some(format!("forjen:{sub}")),
        [first, ..] if is_script(first) => Some(format!("script:{}", first.trim_start_matches("./"))),
        _ => None,
    }
}

/// What the words of a line say it does, the first kind that matches winning.
const LINE_RULES: &[(StepKind, &[&str])] = &[
    (
        StepKind::Deploy,
        &[
            "kubectl apply",
            "kubectl rollout",
            "helm upgrade",
            "helm install",
            "terraform apply",
            "tofu apply",
            "aws ecs update-service",
            "aws ssm send-command",
            "aws deploy",
            "aws lambda update-function",
            "fly deploy",
            "flyctl deploy",
            "vercel deploy",
            "vercel --prod",
            "gcloud run deploy",
            "gcloud app deploy",
            "cdk deploy",
            "serverless deploy",
            "sls deploy",
            "wrangler deploy",
            "wrangler publish",
            "netlify deploy",
            "deploy.sh",
            "/deploy",
        ],
    ),
    (
        StepKind::Release,
        &[
            "npm publish",
            "cargo publish",
            "twine upload",
            "gh release",
            "semantic-release",
            "release-please",
            "goreleaser",
            "docker push",
            "uv publish",
        ],
    ),
    (
        StepKind::Test,
        &[
            "pytest",
            "cargo test",
            "cargo nextest",
            "go test",
            "vitest",
            "jest",
            "mocha",
            "playwright test",
            "phpunit",
            "rspec",
            "unittest",
            "ctest",
            "tox",
            "nox",
            "test.sh",
            "smoke",
        ],
    ),
    (StepKind::Types, &["mypy", "pyright", "tsc", "cargo check", "basedpyright", "vue-tsc", "svelte-check", "astro check"]),
    (
        StepKind::Lint,
        &[
            "ruff",
            "eslint",
            "clippy",
            "flake8",
            "pylint",
            "golangci-lint",
            "shellcheck",
            "actionlint",
            "biome",
            "prettier --check",
            "cargo fmt",
            "black --check",
            "stylelint",
            "hadolint",
            "yamllint",
            "markdownlint",
            "oasdiff",
            "lint",
        ],
    ),
    (
        StepKind::Security,
        &["gitleaks", "trivy", "semgrep", "pip-audit", "npm audit", "cargo audit", "cargo deny", "osv-scanner", "bandit", "grype", "snyk", "audit"],
    ),
    (
        StepKind::Build,
        &[
            "docker build",
            "docker buildx",
            "buildx build",
            "cargo build",
            "go build",
            "vite build",
            "next build",
            "astro build",
            "webpack",
            "uv build",
            "python -m build",
        ],
    ),
    (
        StepKind::Install,
        &[
            "pip install",
            "uv sync",
            "uv pip",
            "npm ci",
            "npm install",
            "pnpm install",
            "yarn install",
            "bun install",
            "poetry install",
            "apt-get",
            "brew install",
            "cargo install",
            "mise install",
        ],
    ),
    (StepKind::Notify, &["slack", "discord", "notify"]),
];

/// The kind of one line by its words.
pub fn line_kind(line: &Line) -> StepKind {
    let text = line.words.join(" ").to_ascii_lowercase();
    let first = line.words.first().map(|w| w.to_ascii_lowercase()).unwrap_or_default();
    let has = |needle: &str| text.contains(needle);
    if first == "forjen" {
        return match line.words.get(1).map(String::as_str) {
            Some("verify" | "check" | "mutate" | "certified") => StepKind::Verify,
            Some("run") => line
                .words
                .iter()
                .position(|w| w == "--")
                .map(|i| line_kind(&Line { words: line.words[i + 1..].to_vec(), wrapper: false, env: Vec::new() }))
                .unwrap_or(StepKind::Other),
            _ => StepKind::Other,
        };
    }
    for (kind, needles) in LINE_RULES {
        if needles.iter().any(|n| has(n)) {
            return *kind;
        }
    }
    if is_script(&first) { StepKind::Script } else { StepKind::Other }
}

/// The kind a name says (of a task, a script, an action, a job): `test:unit`, `ci-lint`, `deploy`.
pub fn name_kind(name: &str) -> Option<StepKind> {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let any = |options: &[&str]| words.iter().any(|w| options.contains(w));
    if any(&["deploy", "rollout", "rollback"]) {
        Some(StepKind::Deploy)
    } else if any(&["release", "publish"]) {
        Some(StepKind::Release)
    } else if any(&["verify", "gate", "certify", "certified", "quality", "passed", "evidence"]) {
        Some(StepKind::Verify)
    } else if any(&["test", "tests", "unit", "integration", "e2e", "suite", "smoke", "nightly", "contract", "matrix"]) {
        Some(StepKind::Test)
    } else if any(&["typecheck", "types", "mypy", "tsc"]) {
        Some(StepKind::Types)
    } else if any(&["lint", "format", "fmt", "style", "check", "syntax", "architecture"]) {
        Some(StepKind::Lint)
    } else if any(&["audit", "security", "secrets", "sast", "codeql", "scan"]) {
        Some(StepKind::Security)
    } else if any(&["build", "image", "docker", "bundle", "compile"]) {
        Some(StepKind::Build)
    } else {
        None
    }
}

/// What an action does by its name (`actions/checkout@v4`, `docker/build-push-action`).
pub fn action_kind(target: &str) -> StepKind {
    let name = target.split('@').next().unwrap_or(target).to_ascii_lowercase();
    let known: &[(&str, StepKind)] = &[
        ("actions/checkout", StepKind::Checkout),
        ("actions/cache", StepKind::Cache),
        ("actions/upload-artifact", StepKind::Artifact),
        ("actions/download-artifact", StepKind::Artifact),
        ("docker/build-push-action", StepKind::Build),
        ("github/codeql-action", StepKind::Security),
        ("googleapis/release-please-action", StepKind::Release),
        ("softprops/action-gh-release", StepKind::Release),
        ("codecov/codecov-action", StepKind::Artifact),
    ];
    if let Some((_, kind)) = known.iter().find(|(prefix, _)| name.starts_with(prefix)) {
        return *kind;
    }
    let last = name.trim_end_matches('/').rsplit('/').next().unwrap_or(&name);
    if last.starts_with("setup-")
        || name.contains("/setup-")
        || name.contains("rust-toolchain")
        || name.contains("mise-action")
        || name.contains("configure-")
        || name.contains("-login")
    {
        return StepKind::Setup;
    }
    name_kind(last).unwrap_or(StepKind::Other)
}

/// A command kept as written, bounded.
pub fn bounded(text: &str) -> String {
    if text.chars().count() <= MAX_RUN_CHARS { text.to_string() } else { text.chars().take(MAX_RUN_CHARS).collect::<String>() + "…" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> StepKind {
        strongest(lines(text).iter().map(line_kind))
    }

    #[test]
    fn commands_are_read_through_their_launchers() {
        let cases = [
            ("uv run pytest -q tests/", StepKind::Test),
            ("CI=1 python3 -I scripts/unit_tests_already_passed.py", StepKind::Script),
            ("cargo clippy --all-targets -- -D warnings", StepKind::Lint),
            ("forjen run --label x -- cargo test", StepKind::Test),
            ("forjen verify --json", StepKind::Verify),
            ("pytest -q && aws ecs update-service --force", StepKind::Deploy),
            ("# only a comment\n\n", StepKind::Other),
        ];
        for (command, expected) in cases {
            assert_eq!(kind(command), expected, "{command}");
        }
    }

    #[test]
    fn references_name_the_runner_and_the_task() {
        let refs = |t: &str| lines(t).iter().filter_map(reference).collect::<Vec<_>>();
        assert_eq!(refs("mise run test:unit -- -x"), ["mise:test:unit"]);
        assert_eq!(refs("make -j4 lint"), ["make:lint"]);
        assert_eq!(refs("pnpm test && npm run build"), ["npm:test", "npm:build"]);
        assert_eq!(refs("sh scripts/ci.sh suite"), ["script:scripts/ci.sh"]);
        assert_eq!(refs("bash -e ./scripts/x.sh"), ["script:scripts/x.sh"]);
        assert_eq!(refs("pnpm install --frozen-lockfile"), Vec::<String>::new());
    }

    #[test]
    fn make_variables_are_values_and_shell_calls_commands() {
        let firsts = |t: &str| lines(&shell_text("make", t)).iter().map(|l| l.words[0].clone()).collect::<Vec<_>>();
        assert_eq!(firsts("$(PYTHON) -m pytest $(PYTEST_ARGS)\nV=$(shell git describe) ./x.sh"), ["${…}", "git", "./x.sh"]);
        assert_eq!(firsts("for f in *.py; do echo $$f; done"), ["for", "echo", "done"]);
        assert_eq!(shell_text("mise", "echo $(date)"), "echo $(date)");
        assert_eq!(firsts("pytest $(wildcard tests/*.py) $(addprefix -k ,$(notdir $(SRC)))"), ["pytest"], "make's functions are values");
        assert_eq!(shell_text("make", "cp $(wildcard a/*) $(OUT)"), "cp ${make:wildcard} ${make:OUT}");
    }

    #[test]
    fn wrappers_are_read_through_to_the_command_they_start() {
        let all = lines("exec python3 \"$engine\" run --profile x -- sh -c 'pnpm run gen && pnpm exec ng build'");
        let words: Vec<(String, bool)> = all.iter().map(|l| (l.words.join(" "), l.wrapper)).collect();
        assert_eq!(words[0], ("python3 $engine run --profile x".to_string(), true));
        assert_eq!(words[1].0, "pnpm run gen");
        assert_eq!(words[2].0, "ng build");
        assert_eq!(lines("uv run --locked --extra db pytest -m x")[0].words[0], "pytest");
        assert_eq!(lines("pnpm test -- --watch=false").len(), 1, "an argument separator is not a wrapper");
        assert_eq!(lines("python3 manage.py test -- myapp").len(), 1, "a script's own arguments are not a command");
        assert!(
            lines("repo=\"$(git rev-parse --git-common-dir)/../x\"\ndsn=postgresql://u@h/db")
                .iter()
                .all(|l| !l.words.is_empty() && l.words[0] == "git")
        );
    }

    #[test]
    fn actions_and_names_say_their_kind() {
        assert_eq!(action_kind("actions/checkout@v4"), StepKind::Checkout);
        assert_eq!(action_kind("astral-sh/setup-uv@v5"), StepKind::Setup);
        assert_eq!(action_kind("org/repo/.github/actions/quality-gate@abc"), StepKind::Verify);
        assert_eq!(action_kind("./.github/actions/ssm-deploy"), StepKind::Deploy);
        assert_eq!(name_kind("test:unit"), Some(StepKind::Test));
        assert_eq!(name_kind("dev"), None);
    }
}
