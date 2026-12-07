//! Protected settings: configuration outside the profile that a change may not loosen (a coverage
//! floor, a strict flag, a list of ignored rules, the CI step that runs the verification).
//!
//! The base of the change is the reference: tightening is always allowed, loosening is a finding.
//! Comments do not count: a setting that was commented out is a setting that is gone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use forjen_contract::finding::{Finding, State};
use forjen_contract::profile::{Direction, Protected};
use regex::{Captures, Regex, RegexBuilder};

use crate::packs::Loosening;

type Texts = BTreeMap<String, String>;

/// Files whose comments start with `#`. Everything else is read as `//` and `/* */`.
const HASH_COMMENTS: [&str; 10] = [".yml", ".yaml", ".toml", ".sh", ".cfg", ".ini", ".py", ".coveragerc", ".flake8", "Makefile"];

struct Problem {
    line: u32,
    what: String,
}

fn problem(line: u32, what: impl Into<String>) -> Option<Problem> {
    Some(Problem { line, what: what.into() })
}

/// Expressions match line by line: `^` and `$` are the ends of a line.
fn compile(pattern: &str, owner: &str) -> Result<Regex, String> {
    RegexBuilder::new(pattern).multi_line(true).build().map_err(|e| format!("protected {owner}: {e}"))
}

fn fixed(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a fixed expression compiles"))
}

/// Judges the protected entries of the base policy. `base` and `head` hold the text of the protected
/// files that exist on each side.
pub fn check(entries: &[Protected], base: &Texts, head: &Texts) -> Result<Vec<Finding>, String> {
    let mut out = Vec::new();
    for entry in entries {
        // A file the base did not have is not protected yet: this change may be the one that adds it.
        let Some(before) = base.get(&entry.path).map(|text| code(text, &entry.path)) else {
            continue;
        };
        let after = head.get(&entry.path).map(|text| code(text, &entry.path));
        if let Some(found) = judge(entry, &before, after.as_deref())? {
            out.push(finding(&entry.path, &entry.regex, &entry.why, found));
        }
    }
    Ok(out)
}

fn judge(entry: &Protected, before: &str, after: Option<&str>) -> Result<Option<Problem>, String> {
    let rx = compile(&entry.regex, &entry.path)?;
    let now = after.unwrap_or("");
    match entry.direction {
        Direction::Step => return Ok(step(&rx, before, now)),
        Direction::Absent => {
            let appeared = rx.find(now).filter(|_| !rx.is_match(before));
            return Ok(appeared.and_then(|found| problem(line_of(now, found.start()), "a forbidden setting appeared")));
        }
        _ => {}
    }
    let old: Vec<Captures<'_>> = rx.captures_iter(before).collect();
    if old.is_empty() {
        // A setting the base did not have is not protected yet either.
        return Ok(None);
    }
    let new: Vec<Captures<'_>> = rx.captures_iter(now).collect();
    if new.is_empty() {
        return Ok(problem(1, "the protected setting is gone"));
    }
    match entry.direction {
        Direction::Max | Direction::Min => numbers(entry, &old, &new, now),
        Direction::NoAdditions | Direction::NoRemovals => items(entry, &old, &new, now),
        _ => Ok(None),
    }
}

fn line_of(text: &str, at: usize) -> u32 {
    text[..at].matches('\n').count() as u32 + 1
}

/// The first group of a match, or the whole match when the expression has none.
fn captured<'t>(caps: &Captures<'t>) -> regex::Match<'t> {
    caps.get(1).unwrap_or_else(|| caps.get(0).expect("a match has a group 0"))
}

fn number(caps: &Captures<'_>) -> Option<f64> {
    captured(caps).as_str().trim().replace('_', "").parse().ok()
}

/// Each value against the one it replaces. A value added after them (a second `--fail-under=0`, a
/// repeated key where the last one wins) is held to the loosest value the base had.
fn numbers(entry: &Protected, old: &[Captures<'_>], new: &[Captures<'_>], after: &str) -> Result<Option<Problem>, String> {
    if new.len() < old.len() {
        return Ok(problem(1, format!("{} protected value(s) were removed", old.len() - new.len())));
    }
    let not_a_number = |caps: &Captures<'_>| format!("protected {}: {:?} is not a number", entry.path, captured(caps).as_str());
    let values: Vec<f64> = old.iter().map(|caps| number(caps).ok_or_else(|| not_a_number(caps))).collect::<Result<_, _>>()?;
    let ceiling = entry.direction == Direction::Max;
    let loosest = values.iter().copied().reduce(if ceiling { f64::max } else { f64::min }).unwrap_or(0.0);
    for (i, caps) in new.iter().enumerate() {
        let line = line_of(after, captured(caps).start());
        let Some(now) = number(caps) else {
            return Ok(problem(line, format!("{:?} is not a number any more", captured(caps).as_str())));
        };
        let was = values.get(i).copied().unwrap_or(loosest);
        if (ceiling && now > was) || (!ceiling && now < was) {
            return Ok(problem(line, format!("{was} became {now}: it may only go {}", if ceiling { "down" } else { "up" })));
        }
    }
    Ok(None)
}

fn items(entry: &Protected, old: &[Captures<'_>], new: &[Captures<'_>], after: &str) -> Result<Option<Problem>, String> {
    let rx = if entry.items.is_empty() { None } else { Some(compile(&entry.items, &format!("{}: items", entry.path))?) };
    let all = |blocks: &[Captures<'_>]| -> BTreeSet<String> { blocks.iter().flat_map(|caps| split(captured(caps).as_str(), rx.as_ref())).collect() };
    let (before, now) = (all(old), all(new));
    let (changed, verb): (Vec<&String>, &str) = if entry.direction == Direction::NoAdditions {
        (now.difference(&before).collect(), "added")
    } else {
        (before.difference(&now).collect(), "removed")
    };
    if changed.is_empty() {
        return Ok(None);
    }
    let listed: Vec<&str> = changed.iter().take(8).map(|item| item.as_str()).collect();
    Ok(problem(line_of(after, captured(&new[0]).start()), format!("{verb} {}", listed.join(", "))))
}

/// The items of a captured block. With an expression, each match is an item: every group of it,
/// without whitespace (a key with its values). Without one, the block is a list separated by commas
/// or lines.
fn split(block: &str, items: Option<&Regex>) -> BTreeSet<String> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    match items {
        Some(rx) => rx
            .captures_iter(block)
            .map(|caps| {
                if caps.len() == 1 {
                    return squeezed(&caps[0]);
                }
                caps.iter().skip(1).map(|group| squeezed(group.map_or("", |m| m.as_str()))).collect::<Vec<_>>().join("=")
            })
            .collect(),
        None => block.split([',', '\n']).map(|i| i.trim().trim_matches(['"', '\'', '[', ']']).to_string()).filter(|i| !i.is_empty()).collect(),
    }
}

/// A step of a pipeline the expression hits: where it starts, its text, and the keys of its job that
/// decide whether it runs or blocks.
struct Step {
    line: u32,
    text: String,
    job: String,
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn steps(rx: &Regex, text: &str) -> Vec<Step> {
    static PIN: OnceLock<Regex> = OnceLock::new();
    let pin = fixed(&PIN, r"@[0-9a-f]{40}");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if !rx.is_match(line) {
            continue;
        }
        let mut start = at;
        while start > 0 && !lines[start].trim_start().starts_with("- ") {
            start -= 1;
        }
        let level = indent(lines[start]);
        let mut end = start + 1;
        while end < lines.len() && (lines[end].trim().is_empty() || indent(lines[end]) > level) {
            end += 1;
        }
        // A pinned revision may move: it is the one part of a step that is meant to change.
        let kept: Vec<String> =
            lines[start..end].iter().filter(|l| !l.trim().is_empty()).map(|l| pin.replace_all(l.trim_end(), "@<pin>").into_owned()).collect();
        out.push(Step { line: start as u32 + 1, text: kept.join("\n"), job: job_keys(&lines, start, level) });
    }
    out
}

/// The `if:`, `continue-on-error:` and `needs:` of the job a step belongs to, with their nested
/// lines, wherever in the job they are written: before or after its `steps:`.
fn job_keys(lines: &[&str], step: usize, step_level: usize) -> String {
    static KEYS: OnceLock<Regex> = OnceLock::new();
    let keys = fixed(&KEYS, r"^\s*(?:if|continue-on-error|needs)\s*:");
    let mut up = step;
    while up > 0 && !(lines[up].trim() == "steps:" && indent(lines[up]) < step_level) {
        up -= 1;
    }
    if lines[up].trim() != "steps:" {
        return String::new();
    }
    let level = indent(lines[up]);
    let inside = |line: &str| line.trim().is_empty() || indent(line) >= level;
    let (mut top, mut end) = (up, up + 1);
    while top > 0 && inside(lines[top - 1]) {
        top -= 1;
    }
    while end < lines.len() && inside(lines[end]) {
        end += 1;
    }
    let (mut out, mut keep) = (Vec::new(), false);
    for line in lines[top..end].iter().filter(|line| !line.trim().is_empty()) {
        if indent(line) == level {
            keep = keys.is_match(line);
        }
        if keep {
            out.push(line.trim());
        }
    }
    out.join("\n")
}

/// A protected step keeps its text, is never optional, and nothing new runs before it.
fn step(rx: &Regex, before: &str, after: &str) -> Option<Problem> {
    static SHELL_HOOKS: OnceLock<Regex> = OnceLock::new();
    static OPTIONAL: OnceLock<Regex> = OnceLock::new();
    let hooks = fixed(&SHELL_HOOKS, r"(?m)^\s*(?:BASH_ENV|ENV)\s*:");
    let optional = fixed(&OPTIONAL, r"(?m)^\s*-?\s*continue-on-error\s*:");
    let (old, new) = (steps(rx, before), steps(rx, after));
    if !new.is_empty() && hooks.find_iter(after).count() > hooks.find_iter(before).count() {
        let at = hooks.find(after).map_or(0, |found| found.start());
        return problem(line_of(after, at), "BASH_ENV/ENV would run a script before every shell step, the protected one included");
    }
    if let Some(found) = new.iter().find(|s| optional.is_match(&format!("{}\n{}", s.text, s.job))) {
        return problem(found.line, "the protected step or its job is continue-on-error: it would never block");
    }
    if new.len() < old.len() {
        return problem(1, "a protected step was removed");
    }
    let moved = old.iter().zip(&new).find(|(was, now)| was.text != now.text || was.job != now.job);
    moved.and_then(|(_, now)| problem(now.line, "the protected step changed: its text, its condition or its job's"))
}

/// Settings that loosen a tool wherever they appear: `rules.pattern` may not match more often than in
/// the base in any configuration file the change touched. `head` holds those files; `base`, what they
/// were.
pub fn loosened(rules: &Loosening, base: &Texts, head: &Texts) -> Result<Vec<Finding>, String> {
    let mut out = Vec::new();
    for pattern in &rules.pattern {
        let rx = compile(&pattern.regex, "loosening pattern")?;
        for (path, text) in head {
            let before = base.get(path).map(|old| code(old, path)).unwrap_or_default();
            let after = code(text, path);
            let grown = rx.find_iter(&after).count().saturating_sub(rx.find_iter(&before).count());
            if grown > 0 {
                let at = rx.find(&after).map_or(0, |found| found.start());
                let what = Problem { line: line_of(&after, at), what: format!("{grown} new match(es) of a setting that loosens a tool") };
                out.push(finding(path, &pattern.regex, &pattern.why, what));
            }
        }
    }
    out.sort_by(|a, b| (&a.path, a.line, &a.entity).cmp(&(&b.path, b.line, &b.entity)));
    Ok(out)
}

/// The text without its comments, quotes respected and line numbers kept: `#` in YAML, TOML, INI and
/// shell; `//` and `/* */` in JSON and everything else.
pub fn code(text: &str, path: &str) -> String {
    if HASH_COMMENTS.iter().any(|suffix| path.ends_with(suffix)) {
        return text.split('\n').map(without_hash).collect::<Vec<_>>().join("\n");
    }
    without_slashes(text)
}

fn without_hash(line: &str) -> &str {
    let (mut quote, mut previous) = (None, ' ');
    for (at, ch) in line.char_indices() {
        match quote {
            Some(open) if ch == open && previous != '\\' => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '#' && (at == 0 || previous.is_whitespace()) => return &line[..at],
            None => {}
        }
        previous = ch;
    }
    line
}

fn without_slashes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = &bytes[at..(at + 2).min(bytes.len())];
        let end = match pair {
            b"//" => find(bytes, at + 2, b"\n").unwrap_or(bytes.len()),
            b"/*" => {
                let end = find(bytes, at + 2, b"*/").map_or(bytes.len(), |close| close + 2);
                out.extend(bytes[at..end].iter().filter(|byte| **byte == b'\n'));
                end
            }
            _ => {
                let end = if matches!(bytes[at], b'"' | b'\'' | b'`') { string_end(bytes, at) } else { at + 1 };
                out.extend_from_slice(&bytes[at..end]);
                end
            }
        };
        at = end;
    }
    // Only whole comments were dropped, and they start and end at ASCII characters.
    String::from_utf8(out).unwrap_or_default()
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes.get(from..)?.windows(needle.len()).position(|window| window == needle).map(|at| at + from)
}

fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() && bytes[at] != bytes[start] {
        at += if bytes[at] == b'\\' { 2 } else { 1 };
    }
    (at + 1).min(bytes.len())
}

fn finding(path: &str, expression: &str, why: &str, found: Problem) -> Finding {
    let mut out = Finding::new("protected-setting", path, found.line, expression, State::New);
    out.detail = if why.is_empty() { found.what } else { format!("{} ({why})", found.what) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::LooseningPattern;

    fn run_at(path: &str, regex: &str, direction: Direction, base: &str, head: Option<&str>) -> Vec<Finding> {
        let entry = Protected { path: path.into(), regex: regex.into(), direction, items: String::new(), why: String::new() };
        let base: Texts = [(path.to_string(), base.to_string())].into();
        let head: Texts = head.map(|text| (path.to_string(), text.to_string())).into_iter().collect();
        check(&[entry], &base, &head).unwrap()
    }

    fn run(regex: &str, direction: Direction, base: &str, head: Option<&str>) -> Vec<Finding> {
        run_at("ci.sh", regex, direction, base, head)
    }

    #[test]
    fn numbers_may_only_move_the_safe_way() {
        let floor = r"fail_under\s*=\s*(\d+)";
        assert_eq!(run(floor, Direction::Min, "fail_under = 80", Some("fail_under = 85")).len(), 0);
        assert_eq!(run(floor, Direction::Min, "fail_under = 80", Some("fail_under = 79")).len(), 1);
        assert_eq!(run(floor, Direction::Min, "fail_under = 80", Some("")).len(), 1, "removing it is loosening it");
        assert_eq!(run(floor, Direction::Min, "fail_under = 80", None).len(), 1, "so is deleting the file");
        assert_eq!(run(floor, Direction::Min, "", Some("fail_under = 10")).len(), 0, "a new setting has no past");
        let ceiling = r"max-complexity\s*=\s*(\d+)";
        assert_eq!(run(ceiling, Direction::Max, "max-complexity = 10", Some("max-complexity = 12")).len(), 1);
        assert_eq!(run(ceiling, Direction::Max, "max-complexity = 10", Some("max-complexity = 8")).len(), 0);
    }

    #[test]
    fn every_value_is_held_to_the_one_it_replaces() {
        let budget = r#""maximumError":\s*"(\d+)"#;
        let base = "\"maximumError\": \"500\"\n\"maximumError\": \"20\"";
        assert_eq!(run(budget, Direction::Max, base, Some("\"maximumError\": \"500\"\n\"maximumError\": \"20\"")).len(), 0);
        let second = run(budget, Direction::Max, base, Some("\"maximumError\": \"500\"\n\"maximumError\": \"400\""));
        assert_eq!((second.len(), second[0].line), (1, 2), "the second budget grew, under the first one's value");
        assert_eq!(run(budget, Direction::Max, base, Some("\"maximumError\": \"500\"")).len(), 1, "a value was removed");
        // A value added after the others is held to the loosest the base had.
        let floor = r"--fail-under=(\d+)";
        assert_eq!(run(floor, Direction::Min, "t --fail-under=67", Some("t --fail-under=67 --fail-under=0")).len(), 1);
        assert_eq!(run(floor, Direction::Min, "t --fail-under=67", Some("t --fail-under=67 --fail-under=70")).len(), 0);
    }

    #[test]
    fn numbers_are_read_with_their_separators() {
        let ceiling = r"CEILING\s*=\s*([\d_]+)";
        assert_eq!(run_at("a.ts", ceiling, Direction::Max, "const CEILING = 317_000;", Some("const CEILING = 317_000;")).len(), 0);
        assert_eq!(run_at("a.ts", ceiling, Direction::Max, "const CEILING = 317_000;", Some("const CEILING = 318_000;")).len(), 1);
        assert_eq!(run_at("a.ts", ceiling, Direction::Max, "const CEILING = 317_000;", Some("const CEILING = 99_000;")).len(), 0);
    }

    #[test]
    fn a_protected_value_that_was_never_a_number_is_a_broken_profile() {
        let entry =
            Protected { path: "cfg".into(), regex: r"level = (\w+)".into(), direction: Direction::Min, items: String::new(), why: String::new() };
        let texts: Texts = [("cfg".to_string(), "level = high".to_string())].into();
        assert!(check(&[entry], &texts, &texts).unwrap_err().contains("is not a number"));
    }

    #[test]
    fn comments_do_not_count() {
        let wired = r"verify\.sh";
        let base = "jobs:\n  - run: sh verify.sh\n";
        assert_eq!(run_at("hooks.yml", wired, Direction::Present, base, Some("jobs:\n  # - run: sh verify.sh\n")).len(), 1);
        assert_eq!(run_at("hooks.yml", wired, Direction::Present, base, Some("jobs:\n  - run: sh verify.sh # the gate\n")).len(), 0);
        let strict = r#""strict":\s*true"#;
        let json = "{\n  \"strict\": true\n}";
        assert_eq!(run_at("tsconfig.json", strict, Direction::Present, json, Some("{\n  // \"strict\": true\n}")).len(), 1);
        assert_eq!(run_at("tsconfig.json", strict, Direction::Present, json, Some("{\n  /* off\n \"strict\": true */\n}")).len(), 1);
        // A `#` inside quotes is not a comment: the lower floor after it is still read.
        let floor = r"--fail-under=(\d+)";
        let quoted = "t --fail-under=67 --junit=\"r #1.xml\" --fail-under=0";
        assert_eq!(run(floor, Direction::Min, "t --fail-under=67", Some(quoted)).len(), 1);
        assert_eq!(code("a = \"http://x\" // note\nb", "x.json"), "a = \"http://x\" \nb");
        assert_eq!(code("a /* one\ntwo */ b", "x.json"), "a \n b", "line numbers survive a block comment");
    }

    #[test]
    fn a_forbidden_setting_may_not_appear() {
        let skip = r"skip:\s*true";
        assert_eq!(run_at("hooks.yml", skip, Direction::Absent, "jobs: []", Some("jobs:\n  - run: x\n    skip: true")).len(), 1);
        assert_eq!(run_at("hooks.yml", skip, Direction::Absent, "skip: true", Some("skip: true")).len(), 0, "it was already there");
        assert_eq!(run_at("hooks.yml", skip, Direction::Absent, "jobs: []", Some("jobs: []")).len(), 0);
    }

    #[test]
    fn lists_may_only_move_the_safe_way() {
        let ignores = r"(?s)ignore\s*=\s*\[(.*?)\]";
        assert_eq!(run_at("p.toml", ignores, Direction::NoAdditions, "ignore = [\"E501\"]", Some("ignore = [\n \"E501\",\n]")).len(), 0);
        let grown = run_at("p.toml", ignores, Direction::NoAdditions, "ignore = [\"E501\"]", Some("ignore = [\"E501\", \"F401\"]"));
        assert!(grown[0].detail.contains("F401"));
        let required = r"(?s)required\s*=\s*\[(.*?)\]";
        assert_eq!(run_at("p.toml", required, Direction::NoRemovals, "required = [a, b]", Some("required = [a]")).len(), 1);
    }

    #[test]
    fn an_item_is_a_key_with_its_values() {
        let entry = |direction| Protected {
            path: "baseline.json".into(),
            regex: r"([\s\S]+)".into(),
            direction,
            items: r#""([^"]+)"\s*:\s*\[([^\]]*)\]"#.into(),
            why: String::new(),
        };
        let texts = |text: &str| -> Texts { [("baseline.json".to_string(), text.to_string())].into() };
        let base = texts("{\"a.ts\": [\"x\"], \"b.ts\": [\"y\"]}");
        let judge = |direction, head: &str| check(&[entry(direction)], &base, &texts(head)).unwrap().len();
        assert_eq!(judge(Direction::NoAdditions, "{\"a.ts\": [ \"x\" ]}"), 0, "an entry left, the other was only reformatted");
        assert_eq!(judge(Direction::NoAdditions, "{\"a.ts\": [\"x\", \"z\"], \"b.ts\": [\"y\"]}"), 1, "a value joined a key");
        assert_eq!(judge(Direction::NoAdditions, "{\"a.ts\": [\"x\"], \"b.ts\": [\"y\"], \"c.ts\": [\"w\"]}"), 1);
    }

    const PIPELINE: &str = "jobs:
  unit:
    runs-on: x
    steps:
      - uses: actions/checkout@v4
      - name: Verify
        uses: org/verify@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
        with:
          base: x
      - run: next
";

    fn pipeline(head: &str) -> usize {
        run_at("ci.yml", r"org/verify@", Direction::Step, PIPELINE, Some(head)).len()
    }

    #[test]
    fn a_protected_step_keeps_its_text_and_only_its_pin_moves() {
        assert_eq!(pipeline(PIPELINE), 0);
        assert_eq!(pipeline(&PIPELINE.replace(&"a".repeat(40), &"b".repeat(40))), 0, "bumping the pinned revision is the point");
        assert_eq!(pipeline(&PIPELINE.replace("          base: x\n", "          base: y\n")), 1);
        assert_eq!(
            pipeline(&PIPELINE.replace("      - name: Verify\n", "      # - name: Verify\n").replace("        uses: org", "        # uses: org")),
            1
        );
        assert_eq!(pipeline("jobs: {}\n"), 1, "the step is gone");
    }

    #[test]
    fn a_protected_step_cannot_become_optional() {
        let step = "      - name: Verify\n";
        assert_eq!(pipeline(&PIPELINE.replace("          base: x\n", "          base: x\n        continue-on-error: true\n")), 1);
        assert_eq!(pipeline(&PIPELINE.replace(step, "      - continue-on-error: true\n        name: Verify\n")), 1, "written first");
        assert_eq!(pipeline(&PIPELINE.replace("          base: x\n", "          base: x\n        if: false\n")), 1);
        assert_eq!(pipeline(&PIPELINE.replace("    runs-on: x\n", "    runs-on: x\n    continue-on-error: true\n")), 1, "its job");
        assert_eq!(pipeline(&PIPELINE.replace("    runs-on: x\n", "    runs-on: x\n    if: false\n")), 1);
        assert_eq!(pipeline(&PIPELINE.replace("    runs-on: x\n", "    runs-on: x\n    needs: [other]\n")), 1, "a job that can skip it");
        assert_eq!(pipeline(&format!("{PIPELINE}    continue-on-error: true\n")), 1, "written after the steps");
        assert_eq!(pipeline(&format!("{PIPELINE}    if: false\n")), 1);
        assert_eq!(pipeline(&format!("env:\n  BASH_ENV: ./noop.sh\n{PIPELINE}")), 1, "a script before every shell step");
        assert_eq!(pipeline(&PIPELINE.replace("    runs-on: x\n", "    runs-on: y\n")), 0, "another key of the job is free to change");
    }

    #[test]
    fn a_hook_job_cannot_be_skipped() {
        let hooks = "pre-push:\n  jobs:\n    - run: sh verify.sh\n";
        let judge = |head: &str| run_at("hooks.yml", r"verify\.sh", Direction::Step, hooks, Some(head)).len();
        assert_eq!(judge(hooks), 0);
        assert_eq!(judge("pre-push:\n  jobs: []\n"), 1);
        assert_eq!(judge("pre-push:\n  jobs:\n    # - run: sh verify.sh\n"), 1);
        assert_eq!(judge("pre-push:\n  jobs:\n    - run: sh verify.sh\n      skip: true\n"), 1);
        assert_eq!(judge("pre-push:\n  jobs:\n    - run: sh other.sh\n    - run: sh verify.sh\n"), 0, "a job beside it is free");
    }

    #[test]
    fn a_loosening_setting_may_not_gain_matches() {
        let rules =
            Loosening { files: Vec::new(), pattern: vec![LooseningPattern { regex: "per-file-ignores".into(), why: "switches rules off".into() }] };
        let texts = |text: &str| -> Texts { [("sub/ruff.toml".to_string(), text.to_string())].into() };
        let added = loosened(&rules, &Texts::new(), &texts("[lint.per-file-ignores]\n\"x.py\" = [\"E501\"]\n")).unwrap();
        assert_eq!((added.len(), added[0].path.as_str(), added[0].line), (1, "sub/ruff.toml", 1));
        assert!(added[0].detail.contains("switches rules off"));
        let same = texts("[lint.per-file-ignores]\n");
        assert_eq!(loosened(&rules, &same, &same).unwrap().len(), 0, "what was already there is the base's");
        assert_eq!(loosened(&rules, &same, &texts("# [lint.per-file-ignores]\n")).unwrap().len(), 0);
        assert_eq!(loosened(&rules, &Texts::new(), &texts("# per-file-ignores would go here\n")).unwrap().len(), 0, "a comment is not a setting");
    }
}
