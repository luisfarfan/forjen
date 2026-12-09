//! Instruction files that agents read (`AGENTS.md`, `CLAUDE.md`, skills, rules): located, scanned for
//! text a person cannot see, and checked for pointers to files that are not there. FORJEN never follows
//! them; to it they are untrusted data.

use std::collections::BTreeMap;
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
    dead(path, text, exists).into_iter().map(|(line, raw)| format!("{path}:{line}: points to {raw}, which is not in the repository")).collect()
}

/// Every pointer of `text` to a file that is not in the repository: its line and what it names.
pub fn dead(path: &str, text: &str, exists: &dyn Fn(&str) -> bool) -> Vec<(u32, String)> {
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
                out.push((index as u32 + 1, raw.to_string()));
            }
        }
    }
    out
}

/// Read in full when a session starts, with what they import.
const ALWAYS: [&str; 8] = [
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    ".cursorrules",
    "AGENTS.override.md",
    "CLAUDE.local.md",
    ".claude/CLAUDE.md",
    ".github/copilot-instructions.md",
];
/// Rules: read in full when a session starts, unless their front matter ties them to some paths.
const RULE_DIRS: [&str; 2] = [".claude/rules/", ".cursor/rules/"];
/// How far an import of an import is followed.
const IMPORT_HOPS: usize = 5;

/// The front matter of a Markdown file: what is between a first line `---` and the next one.
fn front_matter(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    rest.find("\n---").map(|end| &rest[..end])
}

/// The value of a top-level key of a front matter, with the lines that continue it.
fn field(front: &str, key: &str) -> Option<String> {
    let mut lines = front.lines().skip_while(|line| !line.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')));
    let mut value = lines.next()?[key.len() + 1..].trim().to_string();
    for more in lines.take_while(|line| line.starts_with([' ', '\t'])) {
        value.push(' ');
        value.push_str(more.trim());
    }
    Some(value)
}

/// The text is a skill an agent can list: it opens with a front matter that names and describes it.
pub fn describes_itself(text: &str) -> bool {
    front_matter(text).is_some_and(|front| ["name", "description"].iter().all(|key| field(front, key).is_some_and(|value| !value.is_empty())))
}

/// The file of the repository an import names, from the file that imports it: `..` and `.` are walked,
/// and what leaves the repository or is not a path names nothing.
fn imported(raw: &str, from: &str) -> Option<String> {
    let raw = raw.split(':').next().unwrap_or(raw);
    if raw.is_empty() || raw.starts_with(['/', '~', '-']) || raw.contains("://") || raw.contains(['<', '>', '{', '}', '*', '$', '\\']) {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A rule's front matter ties it to some paths: under the key its own tool reads (`paths` in
/// `.claude/rules/`, `globs` in `.cursor/rules/`) it names at least one pattern, none of them is every
/// file, and it does not ask to be applied always. Anything else is read in every session: when in
/// doubt a rule is counted, because the mistake that matters is counting nothing for what is carried.
fn tied_to_paths(path: &str, text: &str) -> bool {
    let Some(front) = front_matter(text) else {
        return false;
    };
    let plain = |value: &str| value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    if field(front, "alwaysApply").is_some_and(|value| matches!(plain(&value).as_str(), "true" | "yes" | "on")) {
        return false;
    }
    let key = if path.starts_with(".cursor/") { "globs" } else { "paths" };
    let Some(value) = field(front, key) else {
        return false;
    };
    // `**`, `./**`, `**/*.*`: a pattern made only of wildcards, separators and dots names no file in particular.
    let everything = |pattern: &str| pattern.chars().all(|c| matches!(c, '*' | '/' | '.'));
    let mut patterns =
        value.split([',', ' ', '\t', '[', ']']).map(|part| part.trim_matches(['"', '\'', '-'])).filter(|part| !part.is_empty()).peekable();
    patterns.peek().is_some() && patterns.all(|pattern| !everything(pattern))
}

/// The files `text` imports (`@path`), as paths of the repository.
fn imports(path: &str, text: &str) -> Vec<String> {
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced {
            out.extend(POINTER.captures_iter(line).filter_map(|found| imported(found.get(3)?.as_str(), path)));
        }
    }
    out
}

/// What an agent carries into every session of this repository, in bytes by file: the instruction
/// files of the root and what they import, the rules that are not tied to paths, and of each skill its
/// name and description. What is read on demand is not counted: a rule tied to paths, the body of a
/// skill, a command, the instructions of a subdirectory.
pub fn session_load(paths: &[String], read: &dyn Fn(&str) -> Option<String>) -> Vec<(String, u64)> {
    let mut out: BTreeMap<String, u64> = BTreeMap::new();
    let mut waiting: Vec<(String, usize)> = paths.iter().filter(|p| ALWAYS.contains(&p.as_str())).map(|p| (p.clone(), 0)).collect();
    for path in paths.iter().filter(|p| RULE_DIRS.iter().any(|dir| p.starts_with(dir))) {
        if !read(path).is_some_and(|text| tied_to_paths(path, &text)) {
            waiting.push((path.clone(), 0));
        }
    }
    while let Some((path, hops)) = waiting.pop() {
        if out.contains_key(&path) {
            continue;
        }
        let Some(text) = read(&path) else {
            // A file that is there and too large to read is carried all the same: at least this much.
            if paths.contains(&path) {
                out.insert(path, crate::safe::MAX_FILE_BYTES);
            }
            continue;
        };
        out.insert(path.clone(), text.len() as u64);
        if hops < IMPORT_HOPS {
            waiting.extend(imports(&path, &text).into_iter().map(|target| (target, hops + 1)));
        }
    }
    for path in paths.iter().filter(|p| p.rsplit('/').next() == Some("SKILL.md")) {
        if out.contains_key(path) {
            continue;
        }
        let listed = read(path).and_then(|text| {
            let front = front_matter(&text)?;
            Some(["name", "description"].iter().filter_map(|key| field(front, key)).map(|value| value.len() as u64).sum::<u64>())
        });
        if let Some(bytes) = listed.filter(|bytes| *bytes > 0) {
            out.insert(path.clone(), bytes);
        }
    }
    out.into_iter().collect()
}

/// Characters that are invisible or reorder text: a way to hide instructions from a human reviewer.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}'
        | '\u{00AD}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
}

/// A pictograph, or what an emoji sequence joins after one (a skin tone, the emoji presentation).
fn pictograph(c: char) -> bool {
    matches!(c, '\u{1F000}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}' | '\u{2B00}'..='\u{2BFF}' | '\u{2190}'..='\u{21FF}')
}

/// A zero-width joiner inside an emoji sequence (👩🏽‍💻): it draws one visible glyph from two, and holds no
/// text a reviewer cannot see. Anywhere else it hides.
fn joins_emoji(chars: &[char], at: usize) -> bool {
    let before = chars[..at].iter().rev().find(|c| !matches!(c, '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}'));
    let after = chars.get(at + 1);
    chars[at] == '\u{200D}' && at > 0 && before.is_some_and(|c| pictograph(*c)) && after.is_some_and(|c| pictograph(*c))
}

/// `path:line: what` for every line of `text` that holds hidden characters.
pub fn scan(path: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        // A byte-order mark at the very start of a file is ordinary.
        let line = if index == 0 { line.trim_start_matches('\u{FEFF}') } else { line };
        let chars: Vec<char> = line.chars().collect();
        let found: Vec<String> =
            (0..chars.len()).filter(|at| hidden(chars[*at]) && !joins_emoji(&chars, *at)).map(|at| format!("U+{:04X}", chars[at] as u32)).collect();
        if !found.is_empty() {
            let mut kinds = found.clone();
            kinds.sort();
            kinds.dedup();
            // A zero-width space that keeps a code fence from closing the block around it: Markdown's own
            // way is a longer fence around it.
            let fence = if line.starts_with("\u{200B}```") {
                "; to show a fence inside a fenced block, open the outer block with a longer fence (````) instead"
            } else if kinds.iter().any(|c| c == "U+FEFF") {
                "; where code means the character, write its escape (\\uFEFF)"
            } else {
                ""
            };
            out.push(format!("{path}:{}: {} hidden character(s) ({}){fence}", index + 1, found.len(), kinds.join(", ")));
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
        // An emoji sequence is one glyph a reviewer sees; a joiner between letters is not.
        assert!(scan("CATALOG.md", "| `👩🏽\u{200D}💻 Priya` | 🏳\u{FE0F}\u{200D}🌈 |\n").is_empty());
        assert_eq!(scan("a.md", "ad\u{200D}min\n").len(), 1);
        assert_eq!(scan("a.md", "💻\u{200D}x\n").len(), 1, "a joiner from an emoji to a letter hides");
        assert!(scan("PLAN.md", "\u{200B}```css\n")[0].contains("longer fence"));
        assert!(scan("start.mjs", "x.replace(/^\u{FEFF}/, '')\n")[0].contains("\\uFEFF"));
        assert!(found[0].starts_with("AGENTS.md:2: 3 hidden"), "{}", found[0]);
        let paths: Vec<String> =
            ["AGENTS.md", "docs/a.md", "pkg/CLAUDE.md", ".github/copilot-instructions.md"].iter().map(|s| s.to_string()).collect();
        assert_eq!(files(&paths).len(), 3);
        let more: Vec<String> =
            [".claude/skills/deploy/SKILL.md", ".claude/rules/10-style.md", "src/SKILLS.md"].iter().map(|s| s.to_string()).collect();
        assert_eq!(files(&more).len(), 2);
    }

    #[test]
    fn what_every_session_carries_is_what_is_read_before_any_work_is_asked_for() {
        let files: BTreeMap<&str, String> = [
            ("AGENTS.md", "x".repeat(100)),
            ("CLAUDE.md", "Rules.\n@AGENTS.md\n@docs/how.md\n```\n@docs/example.md\n```\n".to_string()),
            ("docs/how.md", "y".repeat(40)),
            ("docs/example.md", "z".repeat(999)),
            ("pkg/AGENTS.md", "read when working in pkg".to_string()),
            (".claude/rules/10-always.md", "a".repeat(30)),
            (".claude/rules/20-api.md", format!("---\npaths:\n  - src/api/**\n---\n{}", "b".repeat(500))),
            (".claude/rules/30-all.md", format!("---\npaths: \"**\"\n---\n{}", "e".repeat(20))),
            (".cursor/rules/always.mdc", format!("---\nglobs:\nalwaysApply: true\n---\n{}", "f".repeat(20))),
            (".cursor/rules/ui.mdc", format!("---\nglobs: src/ui/**, *.css\nalwaysApply: false\n---\n{}", "g".repeat(20))),
            (".cursor/rules/loud.mdc", "---\nglobs: src/**\nalwaysApply: True\n---\nj".to_string()),
            (".cursor/rules/quoted.mdc", "---\nglobs: src/**\nalwaysApply: \"true\"\n---\nk".to_string()),
            (".claude/rules/50-wide.md", "---\npaths: \"./**\", **/*.*\n---\nl".to_string()),
            (".claude/rules/60-other-key.md", "---\nglobs: src/**\n---\nm".to_string()),
            (".cursor/rules/other-key.mdc", "---\npaths: src/**\n---\nn".to_string()),
            (".claude/rules/40-more.md", "@../../docs/deep.md\n@./beside.md\n@../../../outside.md\n".to_string()),
            ("docs/deep.md", "h".repeat(70)),
            (".claude/rules/beside.md", "i".repeat(11)),
            (".claude/commands/ship.md", "c".repeat(700)),
            (".claude/skills/deploy/SKILL.md", format!("---\nname: deploy\ndescription: Ships it.\n  When asked to.\n---\n{}", "d".repeat(900))),
        ]
        .into();
        let paths: Vec<String> = files.keys().map(|path| path.to_string()).collect();
        let load = session_load(&paths, &|path| files.get(path).cloned());
        let of = |path: &str| load.iter().find(|(p, _)| p == path).map(|(_, bytes)| *bytes);
        assert_eq!(of("AGENTS.md"), Some(100), "counted once, though CLAUDE.md imports it");
        assert_eq!(of("docs/how.md"), Some(40), "an imported file is carried too");
        assert_eq!(of("docs/example.md"), None, "an import inside an example is not one");
        assert_eq!(of(".claude/rules/10-always.md"), Some(30));
        assert_eq!(of(".claude/rules/20-api.md"), None, "a rule tied to paths is read when one of them is touched");
        assert_eq!(
            of(".claude/skills/deploy/SKILL.md"),
            Some(("deploy".len() + "Ships it. When asked to.".len()) as u64),
            "of a skill, what lists it"
        );
        assert_eq!(of("pkg/AGENTS.md").or(of(".claude/commands/ship.md")), None);
        // A rule "tied" to every file, or to none while it asks to be applied always, is carried.
        assert_eq!((of(".claude/rules/30-all.md"), of(".cursor/rules/always.mdc"), of(".cursor/rules/ui.mdc")), (Some(40), Some(53), None));
        // An import is walked from the file that holds it, up and down, and never out of the repository.
        assert_eq!((of("docs/deep.md"), of(".claude/rules/beside.md")), (Some(70), Some(11)));
        // Applied always however it is spelled; a pattern that is every file; the key of the other tool.
        for carried in [
            ".cursor/rules/loud.mdc",
            ".cursor/rules/quoted.mdc",
            ".claude/rules/50-wide.md",
            ".claude/rules/60-other-key.md",
            ".cursor/rules/other-key.mdc",
        ] {
            assert!(of(carried).is_some(), "{carried} is read in every session");
        }
        assert_eq!(load.len(), 15);
        // A file too large to read is still carried: it counts for at least what could not be read.
        let unread = session_load(&["AGENTS.md".to_string()], &|_| None);
        assert_eq!(unread, vec![("AGENTS.md".to_string(), crate::safe::MAX_FILE_BYTES)]);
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
