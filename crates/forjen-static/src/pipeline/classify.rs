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
}

/// The logical lines of a shell text: continuations joined, comments and blank lines dropped, `&&`,
/// `||`, `;` and `|` splitting commands.
pub fn lines(text: &str) -> Vec<Line> {
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut out = Vec::new();
    for raw in joined.lines() {
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        for part in raw.split("&&").flat_map(|p| p.split("||")).flat_map(|p| p.split(';')).flat_map(|p| p.split('|')) {
            let words = strip_prefixes(part.split_whitespace().map(|w| w.trim_matches(|c| c == '"' || c == '\'').to_string()).collect());
            if !words.is_empty() {
                out.push(Line { words });
            }
        }
    }
    out
}

/// Launchers that run the command after them: the command is what is classified.
fn strip_prefixes(mut words: Vec<String>) -> Vec<String> {
    loop {
        let Some(first) = words.first().map(String::as_str) else {
            return words;
        };
        let skip = match first {
            w if w.contains('=') && !w.starts_with('-') && !w.contains('/') => 1,
            "sudo" | "time" | "exec" | "env" | "nice" | "npx" | "bunx" | "command" => 1,
            "uv" | "poetry" | "pipenv" | "hatch" | "pdm" | "rye" if words.get(1).map(String::as_str) == Some("run") => 2,
            "pnpm" | "yarn" if words.get(1).map(String::as_str) == Some("exec") => 2,
            "python" | "python3" if words.get(1).map(String::as_str) == Some("-m") => 2,
            "python" | "python3" | "sh" | "bash" | "zsh" | "node" | "deno" | "bun"
                if words.get(1).is_some_and(|w| w.starts_with('-') && w != "-m") =>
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

/// The kind of one line by its words.
pub fn line_kind(line: &Line) -> StepKind {
    let text = line.words.join(" ").to_ascii_lowercase();
    let first = line.words.first().map(|w| w.to_ascii_lowercase()).unwrap_or_default();
    let has = |needle: &str| text.contains(needle);
    if first == "forjen" {
        return match line.words.get(1).map(String::as_str) {
            Some("verify" | "check" | "mutate" | "certified") => StepKind::Verify,
            Some("run") => {
                line.words.iter().position(|w| w == "--").map(|i| line_kind(&Line { words: line.words[i + 1..].to_vec() })).unwrap_or(StepKind::Other)
            }
            _ => StepKind::Other,
        };
    }
    let rules: &[(StepKind, &[&str])] = &[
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
            &[
                "gitleaks",
                "trivy",
                "semgrep",
                "pip-audit",
                "npm audit",
                "cargo audit",
                "cargo deny",
                "osv-scanner",
                "bandit",
                "grype",
                "snyk",
                "audit",
            ],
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
    for (kind, needles) in rules {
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
        assert_eq!(kind("uv run pytest -q tests/"), StepKind::Test);
        assert_eq!(kind("CI=1 python3 -I scripts/unit_tests_already_passed.py"), StepKind::Script);
        assert_eq!(kind("cargo clippy --all-targets -- -D warnings"), StepKind::Lint);
        assert_eq!(kind("forjen run --label x -- cargo test"), StepKind::Test);
        assert_eq!(kind("forjen verify --json"), StepKind::Verify);
        assert_eq!(kind("pytest -q && aws ecs update-service --force"), StepKind::Deploy);
        assert_eq!(kind("# only a comment\n\n"), StepKind::Other);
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
    fn actions_and_names_say_their_kind() {
        assert_eq!(action_kind("actions/checkout@v4"), StepKind::Checkout);
        assert_eq!(action_kind("astral-sh/setup-uv@v5"), StepKind::Setup);
        assert_eq!(action_kind("org/repo/.github/actions/quality-gate@abc"), StepKind::Verify);
        assert_eq!(action_kind("./.github/actions/ssm-deploy"), StepKind::Deploy);
        assert_eq!(name_kind("test:unit"), Some(StepKind::Test));
        assert_eq!(name_kind("dev"), None);
    }
}
