//! Where the words of a request lead among the descriptions of the skills: a deterministic stand-in for
//! how an agent picks a skill from the list it sees. It cannot tell what a model would do; it catches a
//! description that no longer says what the skill is for, or one that now claims another's requests.

use std::collections::BTreeMap;

use crate::opportunity::SkillInfo;
use crate::similarity;

use super::{Subject, front_matter};

/// The skill whose name and description cover most of the request's words, if any covers one. Ties go to
/// the first name in order, so the answer is the same every time.
pub fn route(request: &str, skills: &[SkillInfo]) -> Option<String> {
    let words = similarity::words(request);
    let mut best: Option<(f64, &str)> = None;
    for skill in skills {
        let mut said = similarity::words(&skill.description);
        said.extend(similarity::words(&skill.name.replace(['-', '_'], " ")));
        let score = similarity::coverage(&words, &said);
        if score > 0.0 && best.is_none_or(|(top, name)| score > top || (score == top && skill.name.as_str() < name)) {
            best = Some((score, &skill.name));
        }
    }
    best.map(|(_, name)| name.to_string())
}

/// The skills of the pack as the candidate would leave them.
pub fn inventory_after(subject: &Subject) -> Vec<SkillInfo> {
    let mut by_name: BTreeMap<String, SkillInfo> = subject.inventory.iter().map(|s| (s.name.clone(), s.clone())).collect();
    for path in subject.removes.iter().filter(|p| p.ends_with("/SKILL.md")) {
        if let Some(name) = path.strip_prefix("skills/").and_then(|p| p.strip_suffix("/SKILL.md")) {
            by_name.remove(name);
        }
    }
    for (path, text) in subject.files.iter().filter(|(p, _)| p.ends_with("/SKILL.md")) {
        let Some(name) = path.strip_prefix("skills/").and_then(|p| p.strip_suffix("/SKILL.md")) else { continue };
        let description = front_matter(text).map(|(_, d)| d).unwrap_or_default();
        let entry = by_name.entry(name.to_string()).or_insert_with(|| SkillInfo { name: name.to_string(), ..SkillInfo::default() });
        entry.description = description;
        entry.text = text.clone();
    }
    by_name.into_values().collect()
}
