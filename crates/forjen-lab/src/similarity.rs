//! Lexical closeness of short texts (the descriptions of skills, a request and a description). Words,
//! not meaning: a pair it finds close is a pair to read, not a pair that does the same.

use std::collections::BTreeSet;

/// Words that say nothing about what a skill is for, in the languages skills are usually written in.
const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "do", "for", "from", "how", "if", "in", "into", "is", "it", "its", "of", "on", "or", "that",
    "the", "this", "to", "use", "used", "uses", "using", "when", "with", "what", "which", "you", "your", "skill", "el", "la", "los", "las", "de",
    "del", "y", "o", "en", "un", "una", "para", "por", "con", "que", "se", "su", "al", "lo", "es", "usa", "cuando",
];

/// The words of a text that carry meaning: lower case, letters and digits, three or more characters,
/// with a plural `s` dropped.
pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(&w.as_str()))
        .map(|w| if w.len() > 4 && w.ends_with('s') && !w.ends_with("ss") { w[..w.len() - 1].to_string() } else { w })
        .collect()
}

/// Shared words over all words of the two texts.
pub fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 { 0.0 } else { a.intersection(b).count() as f64 / union as f64 }
}

/// How much of a request a description covers: shared words over the request's words.
pub fn coverage(request: &BTreeSet<String>, description: &BTreeSet<String>) -> f64 {
    if request.is_empty() { 0.0 } else { request.intersection(description).count() as f64 / request.len() as f64 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_descriptions_are_close_and_others_are_not() {
        let release = words("Prepare a release: bump versions, write the changelog and tag it");
        let changelog = words("Write the changelog for a release and bump the versions");
        let deploy = words("Diagnose a failing deployment on the cluster");
        assert!(jaccard(&release, &changelog) > 0.5);
        assert!(jaccard(&release, &deploy) < 0.1);
    }

    #[test]
    fn stop_words_and_plurals_do_not_count() {
        assert_eq!(words("The tests of the skill"), ["test"].iter().map(|s| s.to_string()).collect());
        assert_eq!(coverage(&words("run tests"), &words("how to run the tests")), 1.0);
    }
}
