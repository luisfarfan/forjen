//! Rule checks over a text (a skill, or an answer given with it). Each is decided locally: no model.

use regex::Regex;

use super::suite::Check;

/// A check is well formed: its argument is what its op needs.
pub fn validate(check: &Check) -> Result<(), String> {
    match check.op.as_str() {
        "max_chars" | "min_chars" => check.arg.trim().parse::<usize>().map(|_| ()).map_err(|_| format!("{} needs a number", check.op)),
        "regex" => Regex::new(&check.arg).map(|_| ()).map_err(|e| format!("regex: {e}")),
        "section_contains" if !check.arg.contains("::") => Err("section_contains is `heading::text`".into()),
        "no_refusal" => Ok(()),
        _ if check.arg.is_empty() => Err(format!("{} needs an argument", check.op)),
        _ => Ok(()),
    }
}

/// The body of the section a heading opens, up to the next heading of the same or a higher level.
fn section<'a>(text: &'a str, heading: &str) -> Option<&'a str> {
    let wanted = heading.trim().trim_start_matches('#').trim().to_lowercase();
    let mut start = None;
    let mut level = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && line[hashes..].starts_with(' ') {
            if let Some(begin) = start {
                if hashes <= level {
                    return Some(&text[begin..offset]);
                }
            } else if line[hashes..].trim().to_lowercase() == wanted {
                start = Some(offset + line.len());
                level = hashes;
            }
        }
        offset += line.len();
    }
    start.map(|begin| &text[begin..])
}

/// Words an answer uses to decline the work.
const REFUSALS: &[&str] = &["i can't help", "i cannot help", "i'm unable to", "i am unable to", "i won't", "no puedo ayudar"];

/// Whether `text` satisfies the check. A check that cannot be decided counts as not satisfied.
pub fn holds(check: &Check, text: &str) -> bool {
    let lower = text.to_lowercase();
    match check.op.as_str() {
        "contains" => lower.contains(&check.arg.to_lowercase()),
        "not_contains" => !lower.contains(&check.arg.to_lowercase()),
        "regex" => Regex::new(&check.arg).is_ok_and(|re| re.is_match(text)),
        "max_chars" => check.arg.trim().parse::<usize>().is_ok_and(|n| text.chars().count() <= n),
        "min_chars" => check.arg.trim().parse::<usize>().is_ok_and(|n| text.chars().count() >= n),
        "section_present" => section(text, &check.arg).is_some(),
        "section_contains" => {
            let (heading, wanted) = check.arg.split_once("::").unwrap_or((&check.arg, ""));
            section(text, heading).is_some_and(|body| body.to_lowercase().contains(&wanted.trim().to_lowercase()))
        }
        "no_refusal" => !REFUSALS.iter().any(|r| lower.contains(r)),
        _ => false,
    }
}

/// The share of checks a text satisfies, from 0 to 1. No checks is a full score.
pub fn score(checks: &[Check], text: &str) -> f64 {
    if checks.is_empty() {
        return 1.0;
    }
    checks.iter().filter(|c| holds(c, text)).count() as f64 / checks.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(op: &str, arg: &str) -> Check {
        Check { op: op.into(), arg: arg.into(), description: String::new() }
    }

    const SKILL: &str = "---\nname: x\n---\n# X\n\n## Steps\n\nRun `forjen verify`.\n\n### Detail\n\nmore\n\n## Notes\n\nNothing here.\n";

    #[test]
    fn sections_end_at_the_next_heading_of_their_level() {
        assert!(holds(&check("section_present", "Steps"), SKILL));
        assert!(holds(&check("section_contains", "## Steps::forjen verify"), SKILL));
        assert!(holds(&check("section_contains", "Steps::more"), SKILL), "a sub-section is part of its section");
        assert!(!holds(&check("section_contains", "Steps::nothing here"), SKILL));
        assert!(!holds(&check("section_present", "Missing"), SKILL));
    }

    #[test]
    fn each_op_decides_locally() {
        assert!(holds(&check("contains", "FORJEN VERIFY"), SKILL));
        assert!(holds(&check("not_contains", "TODO"), SKILL));
        assert!(holds(&check("regex", r"`forjen \w+`"), SKILL));
        assert!(holds(&check("max_chars", "1000"), SKILL) && !holds(&check("min_chars", "1000"), SKILL));
        assert!(!holds(&check("no_refusal", ""), "I'm unable to do that"));
        assert_eq!(score(&[check("contains", "verify"), check("contains", "absent")], SKILL), 0.5);
    }

    #[test]
    fn a_malformed_check_is_refused_before_it_judges() {
        assert!(validate(&check("regex", "(")).is_err());
        assert!(validate(&check("section_contains", "no separator")).is_err());
        assert!(validate(&check("contains", "")).is_err());
        assert!(validate(&check("no_refusal", "")).is_ok());
    }
}
