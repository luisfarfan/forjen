//! The shape of a shell command: the program and the words that choose what it does (`cargo test`,
//! `git rebase`), and nothing else. Arguments, paths, values and anything that could hold a secret never
//! survive, by construction: a word is kept only when it is one of those in [`known`].

mod known;

use forjen_contract::lab::CommandKind;

/// Wrappers: what they run is the command that matters.
const WRAPPERS: &[&str] = &["env", "time", "nice", "timeout", "nohup", "sudo", "npx", "bunx", "xargs", "exec", "command"];

/// Two-word wrappers: `uv run x`, `forjen run -- x`, `poetry run x`, `bundle exec x`, `python -m x`.
const RUNNERS: &[(&str, &str)] = &[
    ("uv", "run"),
    ("poetry", "run"),
    ("forjen", "run"),
    ("bundle", "exec"),
    ("pnpm", "exec"),
    ("python", "-m"),
    ("python3", "-m"),
    ("mise", "exec"),
    ("mise", "x"),
];

fn plain(word: &str) -> bool {
    let first = word.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    first && word.len() <= 32 && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | ':' | '.'))
}

/// The last part of a word with a `/` (`/usr/bin/git` is `git`), except of a relative launcher.
fn program(word: &str) -> String {
    if word.starts_with("./") && !word[2..].contains('/') {
        return word.to_string();
    }
    word.rsplit('/').next().unwrap_or(word).to_string()
}

/// Splits a command line into the simple commands it chains (`&&`, `||`, `;`, `|`, new lines). Quotes are
/// respected so that a separator inside a string does not split.
/// The terminator of a here-document a line opens (`<<EOF`, `<<-'EOF'`, `<< "END"`), if it opens one.
fn heredoc(line: &str) -> Option<String> {
    let (_, after) = line.split_once("<<")?;
    if after.starts_with('<') {
        return None; // `<<<`: a here-string, on its own line.
    }
    let word: String = after
        .trim_start_matches('-')
        .trim_start()
        .trim_start_matches(['\'', '"'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!word.is_empty()).then_some(word)
}

/// The lines that are commands: the body of a here-document is text handed to a program, never a
/// command of its own (and may hold anything).
fn without_heredocs(line: &str) -> String {
    let mut out = String::new();
    let mut until: Option<String> = None;
    for text in line.lines() {
        match &until {
            Some(end) if text.trim() == end => until = None,
            Some(_) => {}
            None => {
                until = heredoc(text);
                out.push_str(text.split("<<").next().unwrap_or(text));
                out.push('\n');
            }
        }
    }
    out
}

/// A command line with each `$(…)` replaced by a placeholder, and the commands those held. What a
/// substitution produces is an argument of the command around it, never the start of another.
fn substitutions(line: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let (mut outer, mut inner, mut i) = (String::new(), Vec::new(), 0);
    while i < chars.len() {
        if chars[i] == '$' && chars.get(i + 1) == Some(&'(') {
            let mut depth = 0;
            let close = (i + 1..chars.len()).find(|&j| {
                depth += match chars[j] {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                depth == 0
            });
            if let Some(close) = close {
                let body: String = chars[i + 2..close].iter().collect();
                // `$((1 + 2))` is arithmetic, not a command.
                if !body.starts_with('(') {
                    inner.push(body);
                }
                outer.push('_');
                i = close + 1;
                continue;
            }
        }
        outer.push(chars[i]);
        i += 1;
    }
    (outer, inner)
}

fn simple_commands(line: &str) -> Vec<Vec<String>> {
    let (line, inner) = substitutions(&without_heredocs(line));
    let mut nested: Vec<Vec<String>> = inner.iter().flat_map(|body| simple_commands(body)).collect();
    let mut out = vec![Vec::new()];
    let (mut word, mut quote) = (String::new(), None::<char>);
    let line = line.as_str();
    let flush = |word: &mut String, out: &mut Vec<Vec<String>>| {
        if !word.is_empty() {
            out.last_mut().expect("there is always a current command").push(std::mem::take(word));
        }
    };
    let chars: Vec<char> = line.chars().collect();
    // `2>&1`, `&>file`: an ampersand of a redirection joins nothing.
    let redirection = |i: usize| (i > 0 && chars[i - 1] == '>') || chars.get(i + 1) == Some(&'>');
    for (i, &c) in chars.iter().enumerate() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, ' ' | '\t') => flush(&mut word, &mut out),
            (None, '&') if redirection(i) => word.push(c),
            (None, ';' | '&' | '|' | '\n' | '(' | ')') => {
                flush(&mut word, &mut out);
                if !out.last().is_some_and(Vec::is_empty) {
                    out.push(Vec::new());
                }
            }
            (None, c) => word.push(c),
        }
    }
    flush(&mut word, &mut out);
    nested.extend(out.into_iter().filter(|c| !c.is_empty()));
    nested
}

/// Drops what comes before the program: variable assignments and wrappers with their options.
fn unwrap(words: &[String]) -> &[String] {
    let mut rest = words;
    loop {
        let Some(first) = rest.first() else { return rest };
        let name = program(first);
        let assignment = first.contains('=') && !first.starts_with('-');
        if assignment || WRAPPERS.contains(&name.as_str()) || KEYWORDS.contains(&name.as_str()) || first.starts_with('-') && rest.len() < words.len()
        {
            rest = &rest[1..];
            // `timeout 30 x`: a wrapper's number is its argument.
            while rest.first().is_some_and(|w| w.chars().all(|c| c.is_ascii_digit() || c == '.' || c == 's' || c == 'm')) && name == "timeout" {
                rest = &rest[1..];
            }
            continue;
        }
        if let Some(second) = rest.get(1)
            && RUNNERS.contains(&(name.as_str(), second.as_str()))
        {
            rest = &rest[2..];
            // Its own options come first; with `--`, the command is what follows it.
            if let Some(dash) = rest.iter().position(|w| w == "--") {
                rest = &rest[dash + 1..];
            }
            continue;
        }
        return rest;
    }
}

/// Words of the shell that come before a command (`if cargo test; then`): the command is what follows.
const KEYWORDS: &[&str] = &["if", "then", "else", "elif", "do", "while", "until", "!", "time", "{"];
/// Words that end a construct, navigate or print: no command of their own.
const NOT_COMMANDS: &[&str] = &[
    "cd", "pushd", "popd", "echo", "printf", "true", "false", "export", "set", ":", "source", ".", "fi", "done", "esac", "for", "case", "in", "}",
    "[", "[[", "test", "read", "local", "return", "exit", "break", "continue", "shift", "unset",
];

/// What stands for a command whose program is not a known one.
const SCRIPT: &str = "(script)";

/// Whether a directory is one of programs: `/usr/bin`, `node_modules/.bin`, a build's `target/release`.
fn of_programs(dir: &str) -> bool {
    let built = dir.split('/').any(|part| part == "target") && (dir.ends_with("/release") || dir.ends_with("/debug"));
    dir.ends_with("bin") || built
}

/// The program as a shape names it. A path that is not of a directory of programs is a script of its own.
fn named(word: &str) -> &str {
    let name = match word.rsplit_once('/') {
        Some((".", _)) => word,
        Some((dir, name)) if of_programs(dir) => name,
        Some(_) => return SCRIPT,
        None => word,
    };
    if known::program(name) { name } else { SCRIPT }
}

/// The program and the known words that say what it was asked. An unknown word ends the shape, unless it
/// may be an option's (`true`).
fn asked<'a>(program: &'a str, words: impl Iterator<Item = (&'a str, bool)>) -> String {
    let mut shape = vec![program];
    for (word, of_an_option) in words {
        if known::follows(&shape, word) {
            shape.push(word);
        } else if !of_an_option {
            break;
        }
    }
    shape.join(" ")
}

/// The shape of one simple command, or `None` when it is only navigation (`cd`, `echo`, `true`), and the
/// names of its options.
fn shape_of(words: &[String]) -> Option<(String, Vec<String>)> {
    let words = unwrap(words);
    let first = words.first()?;
    if NOT_COMMANDS.contains(&program(first).as_str()) {
        return None;
    }
    let first = named(first);
    if first == SCRIPT {
        return Some((SCRIPT.into(), Vec::new()));
    }
    let option = |word: &str| word.starts_with('-');
    let pairs = words.iter().map(String::as_str).zip(words[1..].iter().map(String::as_str));
    let rest = pairs.filter(|(before, _)| !known::takes_a_value(first, before)).map(|(before, word)| (word, option(word) || option(before)));
    let flags = words[1..].iter().filter(|word| option(word)).filter_map(|word| word.trim_start_matches('-').split('=').next());
    Some((asked(first, rest), flags.map(str::to_string).collect()))
}

/// A shape kept before only known words were, as it is kept now, with its kind; `None` when it is as it
/// should be. An unknown word in it was an argument or an option's value: what follows may still count.
///
/// The names of the options were not kept, and `git pull --rebase` is what it is by one. So a kind the old
/// words do not give came from an option, and stays; one they give is worked out again from the words left
/// (a container named `test` verified nothing, and a stray `verify` read as a program was no command).
pub fn cleaned(shape: &str, kept: CommandKind) -> Option<(String, CommandKind)> {
    let words: Vec<&str> = shape.split(' ').collect();
    let first = named(words[0]);
    if first == SCRIPT {
        return (shape != SCRIPT).then(|| (SCRIPT.into(), CommandKind::Other));
    }
    let from = |at: usize| asked(first, words[at..].iter().map(|word| (*word, true)));
    let mut clean = from(1);
    // `pnpm --filter api test` was kept as `pnpm api test`: a package may be named as a task is. The task
    // is the word that gives the kind.
    if kind(&clean, &[]) != kept && words.len() > 2 && !known::subcommand(first, words[1]) && kind(&from(2), &[]) == kept {
        clean = from(2);
    }
    let by_an_option = kind(shape, &[]) != kept;
    let kind = if by_an_option { kept } else { kind(&clean, &[]) };
    (clean != shape).then_some((clean, kind))
}

/// Whether a shape is one that would be kept now.
pub fn current(shape: &str) -> bool {
    cleaned(shape, kind(shape, &[])).is_none()
}

/// Words that name a check: a command holding one proves something about the code.
const VERIFY: &[&str] = &[
    "test",
    "tests",
    "pytest",
    "jest",
    "vitest",
    "clippy",
    "lint",
    "eslint",
    "ruff",
    "mypy",
    "pyright",
    "tsc",
    "check",
    "verify",
    "mutate",
    "typecheck",
    "nextest",
    "playwright",
    "deny",
    "audit",
];

/// What a `git` command does to the work: replay it, add a worktree, or move history around.
fn git_kind(sub: &str, rebase_flag: bool) -> CommandKind {
    match sub {
        "rebase" | "merge" | "cherry-pick" => CommandKind::Rebase,
        "pull" if rebase_flag => CommandKind::Rebase,
        "worktree" => CommandKind::Worktree,
        _ => CommandKind::Vcs,
    }
}

/// A check by its words, or a formatter asked only to check.
fn verifies(words: &[&str], check_flag: bool) -> bool {
    words.iter().any(|w| VERIFY.contains(w)) || (check_flag && (words.contains(&"fmt") || words[0] == "prettier"))
}

/// What a shaped command does, from its words and the names of its flags.
pub fn kind(shape: &str, flags: &[String]) -> CommandKind {
    let words: Vec<&str> = shape.split(' ').collect();
    let flag = |f: &str| flags.iter().any(|x| x == f);
    if words[0] == "sleep" || words.iter().any(|w| matches!(*w, "wait" | "watch")) {
        return CommandKind::Wait;
    }
    if words[0] == "git" {
        return git_kind(words.get(1).copied().unwrap_or(""), flag("rebase"));
    }
    if verifies(&words, flag("check")) {
        return CommandKind::Verify;
    }
    if words.iter().any(|w| matches!(*w, "build" | "compile" | "bundle")) {
        return CommandKind::Build;
    }
    if words.iter().skip(1).any(|w| matches!(*w, "install" | "add" | "sync" | "ci" | "i")) {
        return CommandKind::Install;
    }
    if matches!(words[0], "gh" | "hg" | "svn") {
        return CommandKind::Vcs;
    }
    CommandKind::Other
}

/// Every shaped command of a command line, with its kind.
pub fn shapes(line: &str) -> Vec<(String, CommandKind)> {
    simple_commands(line)
        .iter()
        .filter_map(|words| shape_of(words))
        .map(|(shape, flags)| {
            let kind = kind(&shape, &flags);
            (shape, kind)
        })
        .collect()
}

/// The skill a command reads, when it opens a `skills/<name>/SKILL.md` (how agents without a skill tool
/// use one).
pub fn skill_read(line: &str) -> Option<String> {
    let at = line.find("/SKILL.md")?;
    let before = &line[..at];
    let name = before.rsplit('/').next()?;
    let parent = before[..before.len() - name.len()].trim_end_matches('/');
    (parent.ends_with("skills") && plain(name)).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(line: &str) -> Vec<String> {
        shapes(line).into_iter().map(|(s, _)| s).collect()
    }

    #[test]
    fn keeps_the_program_and_its_subcommands_only() {
        assert_eq!(only("cargo test -p forjen-lab --locked"), ["cargo test"]);
        assert_eq!(only("git rebase -i origin/main"), ["git rebase"]);
        assert_eq!(only("cd crates/x && FOO=bar npm run lint -- --fix"), ["npm run lint"]);
        assert_eq!(only("forjen run -- cargo clippy --workspace"), ["cargo clippy"]);
        assert_eq!(only("forjen run --label build --timeout 60 -- cargo build -p x"), ["cargo build"]);
        assert_eq!(only("mise exec node@20 -- npm test"), ["npm test"]);
        assert_eq!(only("uv run pytest tests/test_a.py -k 'x and y'"), ["pytest"]);
        assert_eq!(only("timeout 30 sleep 5; echo done"), ["sleep"]);
        assert_eq!(only("/usr/bin/git status | head -5"), ["git status", "head"]);
    }

    #[test]
    fn never_keeps_a_value() {
        let line = "curl -H 'Authorization: Bearer ghp_abcdefghijklmnopqrstuvwxyz' https://example.com/x?token=s3cr3t";
        assert_eq!(only(line), ["curl"]);
        assert_eq!(only("export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz && gh pr create --body 'x'"), ["gh pr create"]);
        assert_eq!(only("psql postgres://user:pass@host/db"), ["psql"]);
        assert_eq!(only("git commit -m 'Secret: Hunter2'"), ["git commit"]);
    }

    #[test]
    fn an_argument_that_looks_like_a_subcommand_is_not_kept() {
        for (line, shape) in [
            ("git add src", "git add"),
            ("git diff public", "git diff"),
            ("git push origin main", "git push"),
            ("git checkout acme-redesign", "git checkout"),
            ("git config acme.queue on", "git config"),
            ("docker exec acme-db psql", "docker exec"),
            ("docker compose -f acme.yml up -d", "docker compose up"),
            ("docker compose -p acme exec db sh", "docker compose exec"),
            ("docker run --rm acme", "docker run"),
            ("uv add acme-sdk", "uv add"),
            ("npm view acme", "npm view"),
            ("pnpm run publish:acme", "pnpm run"),
            ("make deploy-acme", "make"),
            ("forjen verify 1a2b3c4", "forjen verify"),
            // The value of an option that comes before the subcommand.
            ("git -C acme-api status", "git status"),
            ("git -C /work/acme log", "git log"),
            ("pnpm --filter api test", "pnpm test"),
            ("npm --workspace web run test", "npm run test"),
            ("npm -w web test", "npm test"),
            ("pnpm -w test", "pnpm test"),
            ("kubectl -n test --context api get pods", "kubectl get"),
            ("docker compose -p test --profile web up", "docker compose up"),
        ] {
            assert_eq!(only(line), [shape], "{line}");
        }
        assert_eq!(only("pnpm run test:unit && make lint && git stash pop"), ["pnpm run test:unit", "make lint", "git stash pop"]);
    }

    #[test]
    fn a_word_that_only_stands_where_a_program_would_is_not_kept() {
        for line in [
            "acme-control start",
            "/work/acme/deploy.sh now",
            "./deploy-acme.sh",
            "sudo -u hunter2 ls",
            "docker run \\\n  acme-image",
            "case $x in acme) ls;; esac",
            "names=(acme hunter2)",
            "git commit -m \"say \\\"hi; hunter2 \\\" there\"",
            "python3 -m acme.migrate",
        ] {
            let kept = only(line).join(" ");
            assert!(!kept.contains("acme") && !kept.contains("hunter2"), "{line}: {kept}");
        }
        assert_eq!(only(".venv/bin/pytest -q && /opt/homebrew/bin/gh pr view 7"), ["pytest", "gh pr view"]);
        assert_eq!(only("target/release/forjen verify; ./target/debug/forjen lab ingest"), ["forjen verify", "forjen lab ingest"]);
        assert_eq!(only("/work/target/acme/release/acme-control x; acme/release/make"), ["(script)", "(script)"]);
    }

    #[test]
    fn a_shape_kept_before_is_cleaned_and_a_clean_one_is_left_alone() {
        let clean = |shape: &str| cleaned(shape, kind(shape, &[])).map(|(shape, _)| shape);
        assert_eq!(clean("git add src").as_deref(), Some("git add"));
        assert_eq!(clean("git acme-api grep").as_deref(), Some("git grep"));
        assert_eq!(clean("docker compose acme.yml").as_deref(), Some("docker compose"));
        assert_eq!(cleaned("hunter2", CommandKind::Other), Some(("(script)".into(), CommandKind::Other)));
        for line in ["git worktree add ../x", "pnpm run test:unit", "docker compose up", "cargo test", "ls -la", "./gradlew test", "display: flex"] {
            assert_eq!(clean(&only(line)[0]), None, "{line}");
        }
    }

    #[test]
    fn a_cleaned_shape_keeps_the_kind_an_option_gave_and_not_the_one_a_dropped_word_gave() {
        use CommandKind::{Other, Rebase, Vcs, Verify};
        for (shape, kept, now) in [
            // `git pull --rebase origin`: the words alone never said it.
            ("git pull origin", Rebase, ("git pull", Rebase)),
            ("git acme-api pull", Rebase, ("git pull", Rebase)),
            ("git pull origin", Vcs, ("git pull", Vcs)),
            ("cargo fmt acme", Verify, ("cargo fmt", Verify)),
            ("pnpm api test", Verify, ("pnpm test", Verify)),
            ("pnpm acme test", Verify, ("pnpm test", Verify)),
            // A dropped word gave it: a container, a package, a word of a message.
            ("docker exec test", Verify, ("docker exec", Other)),
            ("npm view test", Verify, ("npm view", Other)),
            ("verify", Verify, ("(script)", Other)),
        ] {
            assert_eq!(cleaned(shape, kept), Some((now.0.to_string(), now.1)), "{shape}");
        }
        assert_eq!(cleaned("git pull", Rebase), None, "a clean shape is left as it is, kind and all");
    }

    #[test]
    fn the_body_of_a_here_document_is_not_a_command() {
        let line = "cat > page.css <<'EOF'\ndisplay: flex;\npassword: hunter2\nrm -rf /\nEOF\ncargo test";
        assert_eq!(only(line), ["cat", "cargo test"]);
        assert_eq!(only("python3 - <<EOF\nimport http.client\nhttp.get(url)\nEOF"), ["python3"]);
        assert_eq!(only("git commit -F - <<-END\n\tfix: x\n\tEND\ngit push"), ["git commit", "git push"]);
        assert_eq!(only("grep -c x <<< \"$text\""), ["grep"], "a here-string opens nothing");
    }

    #[test]
    fn the_shell_around_a_command_is_not_one() {
        assert_eq!(only("if cargo test; then echo ok; fi"), ["cargo test"]);
        assert_eq!(only("for f in a b; do cargo check -p $f; done"), ["cargo check"]);
        assert_eq!(only("while ! curl -s x; do sleep 1; done"), ["curl", "sleep"]);
        assert_eq!(only("display: flex;"), ["(script)"]);
        assert_eq!(only("cargo build 2>&1 &> log | tail -3 & wait"), ["cargo build", "tail", "wait"]);
        assert_eq!(only("image_ref::text"), ["(script)"]);
        assert_eq!(only("launchctl print gui/$(id -u)/com.example.watch"), ["id", "launchctl"]);
        assert_eq!(only("echo $((1 + 2)) && kill $(cat pid)"), ["cat", "kill"]);
        assert_eq!(only("docker tag registry/app:latest x"), ["docker tag"]);
        assert_eq!(only("pnpm run test:unit -- --ci"), ["pnpm run test:unit"]);
    }

    #[test]
    fn tells_what_a_command_does() {
        let kind_of = |line: &str| shapes(line)[0].1;
        assert_eq!(kind_of("cargo test --workspace"), CommandKind::Verify);
        assert_eq!(kind_of("cargo fmt --all --check"), CommandKind::Verify);
        assert_eq!(kind_of("cargo fmt --all"), CommandKind::Other);
        assert_eq!(kind_of("forjen verify --static"), CommandKind::Verify);
        assert_eq!(kind_of("git pull --rebase"), CommandKind::Rebase);
        assert_eq!(kind_of("git worktree add ../x"), CommandKind::Worktree);
        assert_eq!(kind_of("pnpm install"), CommandKind::Install);
        assert_eq!(kind_of("npm run build"), CommandKind::Build);
        assert_eq!(kind_of("sleep 30"), CommandKind::Wait);
        assert_eq!(kind_of("ls -la"), CommandKind::Other);
    }

    #[test]
    fn finds_a_skill_read_from_a_shell() {
        assert_eq!(skill_read("cat .agents/skills/forjen-improve/SKILL.md"), Some("forjen-improve".into()));
        assert_eq!(skill_read("sed -n 1,80p /repo/.claude/skills/rein-plan/SKILL.md"), Some("rein-plan".into()));
        assert_eq!(skill_read("cat docs/SKILL.md"), None);
    }
}
