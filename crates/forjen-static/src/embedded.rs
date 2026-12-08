//! Code that lives inside another format: a component file whose leading block and script elements are
//! code, and whose markup only uses names. The split keeps every line where it was, so that what the
//! analyzer reports points at the file as it is written.

use std::collections::HashSet;

use forjen_contract::pack::Embedded;
use regex::Regex;

/// An `[[embedded]]` entry of a language definition, compiled.
pub struct Rule {
    fence: String,
    /// The opening tag of a code element alone on its line, one left open, and the closing tag.
    tags: Option<(Regex, Regex, Regex)>,
    data: Option<Regex>,
    word: Regex,
}

/// A file taken apart.
pub struct Split {
    /// The file with every line that is not code left empty.
    pub code: String,
    /// The words of what follows the leading block: a name used only there is used.
    pub words: HashSet<String>,
    /// Lines of the whole file that are not blank.
    pub lines: u32,
    /// Those of them that are not code.
    pub template_lines: u32,
}

impl Rule {
    pub fn compile(def: &Embedded) -> Result<Rule, String> {
        let rx = |text: String| Regex::new(&text).map_err(|e| format!("embedded {:?}: {text:?}: {e}", def.extension));
        let tags = if def.elements.is_empty() {
            None
        } else {
            let names = def.elements.iter().map(|name| regex::escape(name)).collect::<Vec<_>>().join("|");
            Some((rx(format!(r"^\s*<(?:{names})\b[^>]*>\s*$"))?, rx(format!(r"^\s*<(?:{names})\b[^>]*$"))?, rx(format!(r"^\s*</(?:{names})>"))?))
        };
        let data = if def.data_tag.is_empty() { None } else { Some(rx(def.data_tag.clone())?) };
        Ok(Rule { fence: def.fence.clone(), tags, data, word: rx(r"[A-Za-z_$][\w$]*".to_string())? })
    }

    pub fn split(&self, text: &str) -> Split {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut keep = vec![false; lines.len()];
        let markup_from = self.keep_leading_block(&lines, &mut keep);
        self.keep_elements(&lines, &mut keep);
        let blank = |line: &&str| line.trim().is_empty();
        let words = lines[markup_from.min(lines.len())..].iter().flat_map(|line| self.word.find_iter(line)).map(|m| m.as_str().to_string()).collect();
        Split {
            code: lines.iter().zip(&keep).map(|(line, kept)| if *kept { *line } else { "" }).collect::<Vec<_>>().join("\n"),
            words,
            lines: lines.iter().filter(|line| !blank(line)).count() as u32,
            template_lines: lines.iter().zip(&keep).filter(|(line, kept)| !**kept && !blank(line)).count() as u32,
        }
    }

    /// Keeps the block between the fences that open the file. Returns the line the markup starts at.
    fn keep_leading_block(&self, lines: &[&str], keep: &mut [bool]) -> usize {
        if self.fence.is_empty() || lines.first().is_none_or(|line| line.trim() != self.fence) {
            return 0;
        }
        let end = lines.iter().skip(1).position(|line| line.trim() == self.fence).map(|at| at + 1);
        for kept in &mut keep[1..end.unwrap_or(lines.len())] {
            *kept = true;
        }
        // A block that is never closed is all code, and every line may still use a name.
        end.map_or(0, |end| end + 1)
    }

    /// Keeps the lines inside each code element. A tag may span lines: it is open until its first `>`.
    fn keep_elements(&self, lines: &[&str], keep: &mut [bool]) {
        let Some((whole, open, close)) = &self.tags else {
            return;
        };
        let is_code = |tag: &str| !self.data.as_ref().is_some_and(|data| data.is_match(tag));
        let (mut inside, mut tag): (bool, Option<String>) = (false, None);
        for (at, line) in lines.iter().enumerate() {
            if let Some(opening) = tag.as_mut() {
                opening.push(' ');
                opening.push_str(line);
                if line.contains('>') {
                    inside = is_code(opening);
                    tag = None;
                }
            } else if inside && close.is_match(line) {
                inside = false;
            } else if inside {
                keep[at] = true;
            } else if whole.is_match(line) {
                inside = is_code(line);
            } else if open.is_match(line) {
                tag = Some((*line).to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component() -> Rule {
        Rule::compile(&Embedded {
            extension: "astro".into(),
            fence: "---".into(),
            elements: vec!["script".into()],
            data_tag: r#"type=["'][^"']*json"#.into(),
        })
        .unwrap()
    }

    #[test]
    fn the_leading_block_and_the_scripts_are_code_and_every_line_stays_where_it_was() {
        let text = "---\nimport Card from './Card.astro';\nconst title = 'x';\n---\n<Card title={title} />\n<script>\n  const n = 1;\n</script>\n<p>end</p>\n";
        let split = component().split(text);
        assert_eq!(split.code, "\nimport Card from './Card.astro';\nconst title = 'x';\n\n\n\n  const n = 1;\n\n\n");
        assert_eq!(split.code.lines().count(), text.lines().count());
        assert!(split.words.contains("Card") && split.words.contains("title"), "the markup uses them");
        assert!(!split.words.contains("import"), "the leading block is not markup");
        assert_eq!((split.lines, split.template_lines), (9, 6));
    }

    #[test]
    fn data_in_a_script_element_is_not_code_and_a_tag_may_span_lines() {
        let text = "<script type=\"application/ld+json\">\n{\"a\": 1}\n</script>\n<script\n  is:inline\n>\nlet a = 1;\n</script>\n";
        let split = component().split(text);
        assert_eq!(split.code, "\n\n\n\n\n\nlet a = 1;\n\n");
    }

    #[test]
    fn a_file_without_a_leading_block_is_all_markup_and_an_unclosed_block_is_all_code() {
        let markup = component().split("<p>hello</p>\n");
        assert_eq!((markup.code.trim(), markup.template_lines), ("", 1));
        assert!(markup.words.contains("hello"));
        let open = component().split("---\nconst a = 1;\nconst b = a;\n");
        assert_eq!(open.code, "\nconst a = 1;\nconst b = a;\n");
        assert!(open.words.contains("b"));
    }
}
