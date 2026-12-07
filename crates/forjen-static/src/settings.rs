//! Protected settings: values outside the profile that a change may not loosen (a coverage floor, a
//! strict flag, a CI step, a list of ignored paths).

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::finding::{Finding, State};
use forjen_contract::profile::{Direction, Protected};
use regex::Regex;

/// Judges the protected entries of the base policy. `base` and `head` hold the text of the protected
/// files that exist on each side.
pub fn check(
    entries: &[Protected],
    base: &BTreeMap<String, String>,
    head: &BTreeMap<String, String>,
) -> Result<Vec<Finding>, String> {
    let mut out = Vec::new();
    for entry in entries {
        let rx = Regex::new(&entry.regex).map_err(|e| format!("protected {}: {e}", entry.path))?;
        let items = if entry.items.is_empty() {
            None
        } else {
            Some(
                Regex::new(&entry.items)
                    .map_err(|e| format!("protected {}: items: {e}", entry.path))?,
            )
        };
        // A setting the base did not have is not protected yet: this change may be the one that adds it.
        let Some(before) = base.get(&entry.path).and_then(|text| rx.captures(text)) else {
            continue;
        };
        let after_text = head.get(&entry.path);
        let Some(after) = after_text.and_then(|text| rx.captures(text)) else {
            out.push(finding(entry, 1, "the protected setting is gone".into()));
            continue;
        };
        let line = after_text.map_or(1, |text| {
            text[..after.get(0).map_or(0, |m| m.start())]
                .lines()
                .count() as u32
                + 1
        });
        let value = |caps: &regex::Captures<'_>| {
            caps.get(1)
                .or_else(|| caps.get(0))
                .map_or("", |m| m.as_str())
                .to_string()
        };
        let number = |caps: &regex::Captures<'_>| value(caps).trim().parse::<f64>().ok();
        let problem = match entry.direction {
            Direction::Present => None,
            Direction::Step => (before.get(0).map(|m| m.as_str())
                != after.get(0).map(|m| m.as_str()))
            .then(|| "the protected text changed".to_string()),
            Direction::Max | Direction::Min => match (number(&before), number(&after)) {
                (Some(old), Some(new)) => {
                    let worse = if entry.direction == Direction::Max {
                        new > old
                    } else {
                        new < old
                    };
                    worse.then(|| format!("{old} became {new}"))
                }
                _ => Some(format!("{:?} is not a number any more", value(&after))),
            },
            Direction::NoAdditions | Direction::NoRemovals => {
                let (old, new) = (
                    split(&value(&before), items.as_ref()),
                    split(&value(&after), items.as_ref()),
                );
                let (lost, gained): (Vec<_>, Vec<_>) = (
                    old.difference(&new).cloned().collect(),
                    new.difference(&old).cloned().collect(),
                );
                if entry.direction == Direction::NoAdditions {
                    (!gained.is_empty()).then(|| format!("added {}", gained.join(", ")))
                } else {
                    (!lost.is_empty()).then(|| format!("removed {}", lost.join(", ")))
                }
            }
        };
        out.extend(problem.map(|what| finding(entry, line, what)));
    }
    Ok(out)
}

fn split(block: &str, items: Option<&Regex>) -> BTreeSet<String> {
    match items {
        Some(rx) => rx
            .captures_iter(block)
            .map(|c| {
                c.get(1)
                    .or_else(|| c.get(0))
                    .map_or("", |m| m.as_str())
                    .trim()
                    .to_string()
            })
            .collect(),
        None => block
            .split([',', '\n'])
            .map(|i| i.trim().trim_matches(['"', '\'', '[', ']']).to_string())
            .filter(|i| !i.is_empty())
            .collect(),
    }
}

fn finding(entry: &Protected, line: u32, what: String) -> Finding {
    let mut out = Finding::new(
        "protected-setting",
        &entry.path,
        line,
        &entry.regex,
        State::New,
    );
    out.detail = if entry.why.is_empty() {
        what
    } else {
        format!("{what} ({})", entry.why)
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(regex: &str, direction: Direction) -> Protected {
        Protected {
            path: "cfg".into(),
            regex: regex.into(),
            direction,
            items: String::new(),
            why: String::new(),
        }
    }

    fn run(entry: Protected, base: &str, head: Option<&str>) -> Vec<Finding> {
        let files = |text: &str| BTreeMap::from([("cfg".to_string(), text.to_string())]);
        check(&[entry], &files(base), &head.map(files).unwrap_or_default()).unwrap()
    }

    #[test]
    fn numbers_may_only_move_the_safe_way() {
        let floor = || entry(r"fail_under\s*=\s*(\d+)", Direction::Min);
        assert_eq!(
            run(floor(), "fail_under = 80", Some("fail_under = 85")).len(),
            0
        );
        assert_eq!(
            run(floor(), "fail_under = 80", Some("fail_under = 79")).len(),
            1
        );
        assert_eq!(
            run(floor(), "fail_under = 80", Some("")).len(),
            1,
            "removing it is loosening it"
        );
        assert_eq!(
            run(floor(), "fail_under = 80", None).len(),
            1,
            "so is deleting the file"
        );
        assert_eq!(
            run(floor(), "", Some("fail_under = 10")).len(),
            0,
            "a new setting has no past"
        );
        let ceiling = || entry(r"max-complexity\s*=\s*(\d+)", Direction::Max);
        assert_eq!(
            run(
                ceiling(),
                "max-complexity = 10",
                Some("max-complexity = 12")
            )
            .len(),
            1
        );
        assert_eq!(
            run(ceiling(), "max-complexity = 10", Some("max-complexity = 8")).len(),
            0
        );
    }

    #[test]
    fn steps_and_lists() {
        let step = || entry(r"(?m)^\s*- run: forjen verify.*$", Direction::Step);
        assert_eq!(
            run(
                step(),
                "  - run: forjen verify --full",
                Some("  - run: forjen verify --full")
            )
            .len(),
            0
        );
        assert_eq!(
            run(
                step(),
                "  - run: forjen verify --full",
                Some("  - run: forjen verify --full || true")
            )
            .len(),
            1
        );
        assert_eq!(
            run(
                step(),
                "  - run: forjen verify --full",
                Some("  # - run: forjen verify --full")
            )
            .len(),
            1
        );
        let ignores = || entry(r"(?s)ignore\s*=\s*\[(.*?)\]", Direction::NoAdditions);
        assert_eq!(
            run(
                ignores(),
                "ignore = [\"E501\"]",
                Some("ignore = [\n \"E501\",\n]")
            )
            .len(),
            0
        );
        let grown = run(
            ignores(),
            "ignore = [\"E501\"]",
            Some("ignore = [\"E501\", \"F401\"]"),
        );
        assert!(grown[0].detail.contains("F401"));
        let required = || entry(r"(?s)required\s*=\s*\[(.*?)\]", Direction::NoRemovals);
        assert_eq!(
            run(required(), "required = [a, b]", Some("required = [a]")).len(),
            1
        );
    }
}
