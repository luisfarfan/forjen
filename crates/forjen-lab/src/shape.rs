//! The shape of a shell command: the program and the words that choose what it does (`cargo test`,
//! `git rebase`), and nothing else. Arguments, paths, values and anything that could hold a secret never
//! survive, by construction: only plain words of a known form are kept.

use forjen_contract::lab::CommandKind;

/// Programs whose first plain words choose what they do, and how many of them are kept.
const SUBCOMMANDS: &[(&str, usize)] = &[
    ("git", 2),
    ("cargo", 1),
    ("npm", 2),
    ("pnpm", 2),
    ("yarn", 2),
    ("bun", 2),
    ("uv", 2),
    ("poetry", 2),
    ("pip", 1),
    ("pip3", 1),
    ("go", 1),
    ("make", 1),
    ("just", 1),
    ("gh", 2),
    ("docker", 2),
    ("kubectl", 1),
    ("terraform", 1),
    ("forjen", 2),
    ("python", 0),
    ("python3", 0),
    ("node", 0),
    ("nx", 1),
    ("turbo", 1),
    ("dotnet", 1),
    ("mvn", 1),
    ("gradle", 1),
    ("./gradlew", 1),
];

/// Wrappers: what they run is the command that matters.
const WRAPPERS: &[&str] = &["env", "time", "nice", "timeout", "nohup", "sudo", "npx", "bunx", "xargs", "exec", "command"];

/// Two-word wrappers: `uv run x`, `forjen run -- x`, `poetry run x`, `bundle exec x`, `python -m x`.
const RUNNERS: &[(&str, &str)] =
    &[("uv", "run"), ("poetry", "run"), ("forjen", "run"), ("bundle", "exec"), ("pnpm", "exec"), ("python", "-m"), ("python3", "-m")];

fn plain(word: &str) -> bool {
    let first = word.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    first && word.len() <= 32 && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | ':' | '.'))
}

/// A word with a `/` keeps only its last part (`/usr/bin/git` is `git`), except a relative launcher.
fn program(word: &str) -> String {
    if word.starts_with("./") && !word[2..].contains('/') {
        return word.to_string();
    }
    word.rsplit('/').next().unwrap_or(word).to_string()
}

/// Splits a command line into the simple commands it chains (`&&`, `||`, `;`, `|`, new lines). Quotes are
/// respected so that a separator inside a string does not split.
fn simple_commands(line: &str) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    let (mut word, mut quote) = (String::new(), None::<char>);
    let flush = |word: &mut String, out: &mut Vec<Vec<String>>| {
        if !word.is_empty() {
            out.last_mut().expect("there is always a current command").push(std::mem::take(word));
        }
    };
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, ' ' | '\t') => flush(&mut word, &mut out),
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
    out.into_iter().filter(|c| !c.is_empty()).collect()
}

/// Drops what comes before the program: variable assignments and wrappers with their options.
fn unwrap(words: &[String]) -> &[String] {
    let mut rest = words;
    loop {
        let Some(first) = rest.first() else { return rest };
        let name = program(first);
        let assignment = first.contains('=') && !first.starts_with('-');
        if assignment || WRAPPERS.contains(&name.as_str()) || first.starts_with('-') && rest.len() < words.len() {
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
            if rest.first().is_some_and(|w| w == "--") {
                rest = &rest[1..];
            }
            continue;
        }
        return rest;
    }
}

/// The shape of one simple command, or `None` when it is only navigation (`cd`, `echo`, `true`).
fn shape_of(words: &[String]) -> Option<(String, Vec<String>)> {
    let words = unwrap(words);
    let first = program(words.first()?);
    if matches!(first.as_str(), "cd" | "pushd" | "popd" | "echo" | "printf" | "true" | "false" | "export" | "set" | ":" | "source" | ".") {
        return None;
    }
    if !plain(&first) && !first.starts_with("./") {
        return Some(("(script)".into(), Vec::new()));
    }
    let keep = SUBCOMMANDS.iter().find(|(name, _)| *name == first).map_or(0, |(_, n)| *n);
    let mut shape = vec![first];
    let mut flags = Vec::new();
    for word in &words[1..] {
        if let Some(flag) = word.strip_prefix("--").or_else(|| word.strip_prefix('-')) {
            flags.push(flag.split('=').next().unwrap_or(flag).to_string());
        } else if shape.len() <= keep && plain(word) {
            shape.push(word.clone());
        } else if shape.len() <= keep {
            break;
        }
    }
    Some((shape.join(" "), flags))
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
