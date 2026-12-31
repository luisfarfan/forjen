//! Reads the desktop's sources: every text marked for translation must have its Spanish, and every
//! Spanish text must still be asked for.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::*;

/// The literal that starts `code` (after blanks), and what follows it.
fn literal(code: &str) -> Option<(String, &str)> {
    let mut chars = code.trim_start().strip_prefix('"')?.char_indices();
    let text = code.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &text[i + 1..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                // A line that goes on: the blanks that lead the next one are not part of it.
                '\n' => {
                    let mut ahead = chars.clone();
                    while ahead.next().is_some_and(|(_, c)| c.is_whitespace()) {
                        chars.next();
                    }
                }
                'u' => {
                    let hex: String = chars.by_ref().map(|(_, c)| c).skip(1).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

/// Every text the code marks: the literal of `tr(`, `trf!(` and `later(`, and both of `trn(`.
fn marked(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (call, literals) in [("tr(", 1), ("trf!(", 1), ("later(", 1), ("trn(", 2)] {
        for (at, _) in code.match_indices(call) {
            // Not `str(`, `.key(` or a definition.
            let before = code[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == ':') || code[..at].ends_with("fn ") {
                continue;
            }
            let mut rest = &code[at + call.len()..];
            if call == "trn(" {
                // The count comes first: skip to the comma that ends it.
                let mut depth = 0;
                let Some(comma) = rest.char_indices().find(|(_, c)| {
                    match c {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => depth -= 1,
                        _ => {}
                    }
                    *c == ',' && depth == 0
                }) else {
                    continue;
                };
                rest = &rest[comma.0 + 1..];
            }
            for _ in 0..literals {
                let Some((text, after)) = literal(rest) else { break };
                found.push(text);
                rest = after.trim_start().strip_prefix(',').unwrap_or(after);
            }
        }
    }
    found
}

fn sources(dir: &Path, found: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("i18n") {
                sources(&path, found);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            let code = std::fs::read_to_string(&path).unwrap();
            for text in marked(&code) {
                found.insert(text, path.display().to_string());
            }
        }
    }
}

fn used() -> BTreeMap<String, String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = BTreeMap::new();
    sources(&crates.join("forjen-desktop-core/src"), &mut found);
    sources(&crates.join("forjen-desktop/src"), &mut found);
    found
}

fn names(text: &str) -> BTreeSet<&str> {
    text.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(n, _)| n)).collect()
}

#[test]
fn every_marked_text_has_its_spanish() {
    let used = used();
    let missing: Vec<String> =
        used.iter().filter(|(k, _)| !SPANISH_TEXTS.contains_key(k.as_str())).map(|(k, f)| format!("{f}: {k:?}")).collect();
    assert!(missing.is_empty(), "add these to i18n/es:\n{}", missing.join("\n"));
}

#[test]
fn no_spanish_text_is_left_over_or_said_twice_and_each_keeps_its_values() {
    let used = used();
    let mut seen = BTreeSet::new();
    for (english, spanish) in es::TABLES.iter().flat_map(|t| t.iter()) {
        assert!(seen.insert(*english), "translated twice: {english:?}");
        assert!(used.contains_key(*english), "nothing asks for {english:?}");
        assert_eq!(names(english), names(spanish), "{english:?} and {spanish:?} do not take the same values");
    }
}

#[test]
fn the_reader_of_the_sources_knows_each_form() {
    let code = "tr(\"a\"); str(\"no\"); x.key(\"no\"); trf!(\n \"b {x}\", x = 1); trn(v.len(), \"one\", \"many\"); later(\"c \\\n   d\")";
    let mut found = marked(code);
    found.sort();
    assert_eq!(found, ["a", "b {x}", "c d", "many", "one"]);
}

#[test]
fn a_text_without_a_translation_shows_its_english() {
    isolate();
    set(Lang::Spanish);
    // Not marked through `tr(\"…\")`, so no translation is asked for it.
    let unknown: &'static str = "nobody has translated this";
    assert_eq!(tr(unknown), unknown);
}

#[test]
fn values_go_where_each_language_wants_them_and_counts_agree() {
    assert_eq!(fill("{b} then {a} {c}", &[("a", &"{b}"), ("b", &2)]), "2 then {b} {c}");
    assert_eq!(trn(1, "{n} run", "{n} runs"), "1 run");
    assert_eq!(trn(0, "{n} run", "{n} runs"), "0 runs");
}

#[test]
fn the_system_language_is_spanish_only_when_it_is_asked_first() {
    assert_eq!(first_language("(\n    \"es-PE\",\n    \"en-US\"\n)\n").as_deref(), Some("es-PE"));
    assert_eq!(of_locale("es-PE"), Lang::Spanish);
    assert_eq!(of_locale("es_ES.UTF-8"), Lang::Spanish);
    assert_eq!(of_locale("en-US"), Lang::English);
    assert_eq!(of_locale(""), Lang::English);
    isolate();
    assert_eq!(resolve(Language::System), Lang::English);
    assert_eq!(resolve(Language::Spanish), Lang::Spanish);
}
