//! The guides and skills FORJEN ships send agents to commands: each command they name must exist, so a
//! guide cannot drift from the binary it ships in.

use clap::CommandFactory;
use forjen_static::packs::Pack;

/// The words of each `forjen …` command a text names in backticks, up to its first argument.
fn named(text: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for (i, span) in text.split('`').enumerate() {
        if i % 2 == 0 {
            continue;
        }
        let Some(rest) = span.strip_prefix("forjen ") else { continue };
        let words: Vec<String> = rest
            .split_whitespace()
            .take_while(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !w.starts_with('-'))
            .map(str::to_string)
            .collect();
        found.push(words);
    }
    found
}

/// Follow the words through the command tree as far as they are subcommands; `a|b` names each.
fn exists(words: &[String]) -> Result<(), String> {
    let mut command = crate::Cli::command();
    for word in words {
        if word.contains('|') {
            for alt in word.split('|') {
                if command.find_subcommand(alt).is_none() {
                    return Err(format!("no subcommand {alt:?}"));
                }
            }
            return Ok(());
        }
        match command.find_subcommand(word) {
            Some(sub) => command = sub.clone(),
            // A word that is not a subcommand is an argument: what came before must take one.
            None if command.get_subcommands().next().is_none() || command.get_positionals().next().is_some() => return Ok(()),
            None => return Err(format!("no subcommand {word:?}")),
        }
    }
    Ok(())
}

#[test]
fn every_command_a_guide_or_skill_names_exists() {
    let core = Pack::embedded("core").unwrap();
    let mut checked = 0;
    for (path, text) in &core.files {
        if !(path.starts_with("guides/") || path.starts_with("agents/")) {
            continue;
        }
        for words in named(text) {
            exists(&words).unwrap_or_else(|e| panic!("{path}: `forjen {}`: {e}", words.join(" ")));
            checked += 1;
        }
    }
    assert!(checked > 40, "the guides name commands: {checked} checked");
}

#[test]
fn a_name_that_is_not_a_command_is_found() {
    assert!(exists(&["lab".into(), "opportunities".into()]).is_ok());
    assert!(exists(&["lab".into(), "ingest|analyze".into()]).is_ok());
    assert!(exists(&["lab".into(), "improve".into()]).is_err());
    assert!(exists(&["guide".into(), "evolve".into()]).is_ok(), "an argument ends the command");
    assert_eq!(named("run `forjen lab propose --from DIR` then `git log`"), vec![vec!["lab".to_string(), "propose".to_string()]]);
}
