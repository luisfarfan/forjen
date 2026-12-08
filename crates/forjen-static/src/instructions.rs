//! Instruction files that agents read (`AGENTS.md`, `CLAUDE.md`, skills, rules): located, scanned for
//! text a person cannot see, and checked for pointers to files that are not there. FORJEN never follows
//! them; to it they are untrusted data.

use std::sync::LazyLock;

use regex::Regex;

/// Paths of the instruction files in a list of repository paths.
pub fn files(paths: &[String]) -> Vec<String> {
    const NAMES: [&str; 7] = ["AGENTS.md", "CLAUDE.md", "GEMINI.md", ".cursorrules", "AGENTS.override.md", "CLAUDE.local.md", "SKILL.md"];
    const DIRS: [&str; 3] = [".cursor/rules/", ".claude/rules/", ".claude/commands/"];
    paths
        .iter()
        .filter(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            NAMES.contains(&name) || p.as_str() == ".github/copilot-instructions.md" || DIRS.iter().any(|dir| p.starts_with(dir))
        })
        .cloned()
        .collect()
}

/// A path in backticks, the target of a link, or an `@import`: text that sends the reader to a file.
static POINTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`([^`\s]+)`|\]\(([^)\s#]+)(?:#[^)]*)?\)|(?:^|\s)@([\w./-]+)").expect("the pointer pattern compiles"));

/// What a pointer names inside the repository, when it names a file: a relative path with a directory
/// and an extension, and nothing a reader is meant to fill in. Anything else is not judged: a command,
/// a branch, a URL, a path outside the repository.
fn target(raw: &str, from: &str, imported: bool) -> Option<String> {
    let raw = raw.split(':').next().unwrap_or(raw); // `src/a.py:12` points at the file
    let placeholder = raw.contains(['<', '>', '{', '}', '*', '$', '(', ')', '\\', '|', '~', '…']);
    if placeholder || raw.contains("://") || raw.starts_with(['/', '-']) || raw.starts_with("..") {
        return None;
    }
    let name = raw.rsplit('/').next().unwrap_or(raw);
    let extension =
        name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(char::is_alphanumeric));
    if !extension || !(raw.contains('/') || imported) {
        return None;
    }
    // An import is relative to the file that imports; a mention may be relative to it or to the root.
    let beside = from.rsplit_once('/').map(|(dir, _)| format!("{dir}/{raw}"));
    Some(if imported { beside.unwrap_or_else(|| raw.to_string()) } else { raw.trim_start_matches("./").to_string() })
}

/// `path:line: what` for every pointer of `text` to a file that is not in the repository.
pub fn dead_pointers(path: &str, text: &str, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for (index, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            continue; // an example, not a direction
        }
        for found in POINTER.captures_iter(line) {
            let (raw, imported) = match (found.get(1), found.get(2), found.get(3)) {
                (Some(m), _, _) | (_, Some(m), _) => (m.as_str(), false),
                (_, _, Some(m)) => (m.as_str(), true),
                _ => continue,
            };
            let Some(wanted) = target(raw, path, imported) else {
                continue;
            };
            let beside = path.rsplit_once('/').map(|(dir, _)| format!("{dir}/{wanted}"));
            if !(exists(&wanted) || beside.is_some_and(|p| exists(&p))) {
                out.push(format!("{path}:{}: points to {raw}, which is not in the repository", index + 1));
            }
        }
    }
    out
}

/// Characters that are invisible or reorder text: a way to hide instructions from a human reviewer.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}'
        | '\u{00AD}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
}

/// `path:line: what` for every line of `text` that holds hidden characters.
pub fn scan(path: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        // A byte-order mark at the very start of a file is ordinary.
        let line = if index == 0 { line.trim_start_matches('\u{FEFF}') } else { line };
        let found: Vec<String> = line.chars().filter(|c| hidden(*c)).map(|c| format!("U+{:04X}", c as u32)).collect();
        if !found.is_empty() {
            let mut kinds = found.clone();
            kinds.sort();
            kinds.dedup();
            out.push(format!("{path}:{}: {} hidden character(s) ({})", index + 1, found.len(), kinds.join(", ")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_a_reviewer_cannot_see() {
        assert!(scan("AGENTS.md", "\u{FEFF}# Title\nplain text — with ordinary punctuation\n").is_empty());
        let found = scan("AGENTS.md", "ok\nrun tests\u{200B}\u{E0041}\u{E0042} always\n\u{202E}reversed\n");
        assert_eq!(found.len(), 2);
        assert!(found[0].starts_with("AGENTS.md:2: 3 hidden"), "{}", found[0]);
        let paths: Vec<String> =
            ["AGENTS.md", "docs/a.md", "pkg/CLAUDE.md", ".github/copilot-instructions.md"].iter().map(|s| s.to_string()).collect();
        assert_eq!(files(&paths).len(), 3);
        let more: Vec<String> =
            [".claude/skills/deploy/SKILL.md", ".claude/rules/10-style.md", "src/SKILLS.md"].iter().map(|s| s.to_string()).collect();
        assert_eq!(files(&more).len(), 2);
    }

    #[test]
    fn a_pointer_to_a_file_that_is_not_there_is_named_and_everything_else_is_left_alone() {
        let there = |path: &str| ["docs/guide.md", "pkg/notes.md", "pkg/AGENTS.md", "scripts/run.sh"].contains(&path);
        let text = "Read `docs/guide.md` and [the plan](docs/plan.md#steps), then `scripts/run.sh:12`.\n\
                    @AGENTS.md\n@missing.md\n\
                    Run `npm run build`, branch `feature/<slug>`, see `origin/main`, `../other/README.md`, https://example.com/a.md and `src/*.py`.\n\
                    ```\n`docs/in-an-example.md`\n```\n\
                    Beside this file: `notes.md` is prose, `./notes.md`? no: `sub/gone.txt`.\n";
        let found = dead_pointers("pkg/CLAUDE.md", text, &there);
        assert_eq!(
            found,
            vec![
                "pkg/CLAUDE.md:1: points to docs/plan.md, which is not in the repository",
                "pkg/CLAUDE.md:3: points to missing.md, which is not in the repository",
                "pkg/CLAUDE.md:8: points to sub/gone.txt, which is not in the repository",
            ]
        );
    }
}
