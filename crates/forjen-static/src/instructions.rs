//! Instruction files that agents read (`AGENTS.md`, `CLAUDE.md`…): located, and scanned for text a
//! person cannot see. FORJEN never follows them; to it they are untrusted data.

/// Paths of the instruction files in a list of repository paths.
pub fn files(paths: &[String]) -> Vec<String> {
    const NAMES: [&str; 6] = [
        "AGENTS.md",
        "CLAUDE.md",
        "GEMINI.md",
        ".cursorrules",
        "AGENTS.override.md",
        "CLAUDE.local.md",
    ];
    paths
        .iter()
        .filter(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            NAMES.contains(&name)
                || p.as_str() == ".github/copilot-instructions.md"
                || p.starts_with(".cursor/rules/")
        })
        .cloned()
        .collect()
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
        let line = if index == 0 {
            line.trim_start_matches('\u{FEFF}')
        } else {
            line
        };
        let found: Vec<String> = line
            .chars()
            .filter(|c| hidden(*c))
            .map(|c| format!("U+{:04X}", c as u32))
            .collect();
        if !found.is_empty() {
            let mut kinds = found.clone();
            kinds.sort();
            kinds.dedup();
            out.push(format!(
                "{path}:{}: {} hidden character(s) ({})",
                index + 1,
                found.len(),
                kinds.join(", ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_a_reviewer_cannot_see() {
        assert!(
            scan(
                "AGENTS.md",
                "\u{FEFF}# Title\nplain text — with ordinary punctuation\n"
            )
            .is_empty()
        );
        let found = scan(
            "AGENTS.md",
            "ok\nrun tests\u{200B}\u{E0041}\u{E0042} always\n\u{202E}reversed\n",
        );
        assert_eq!(found.len(), 2);
        assert!(
            found[0].starts_with("AGENTS.md:2: 3 hidden"),
            "{}",
            found[0]
        );
        let paths: Vec<String> = [
            "AGENTS.md",
            "docs/a.md",
            "pkg/CLAUDE.md",
            ".github/copilot-instructions.md",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(files(&paths).len(), 3);
    }
}
