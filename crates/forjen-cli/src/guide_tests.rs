//! The guides and skills FORJEN ships send agents to commands: each command, option and guide they name
//! must exist, so a guide cannot drift from the binary it ships in.

use clap::CommandFactory;
use forjen_static::packs::Pack;

/// Each `forjen …` span a text names in backticks, as its words.
fn named(text: &str) -> Vec<Vec<String>> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| span.strip_prefix("forjen "))
        .map(|rest| rest.split_whitespace().map(str::to_string).collect())
        .collect()
}

/// A word that names a subcommand (or several, `a|b`), rather than a value an agent fills in.
fn command_word(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '|') && !word.starts_with('-')
}

/// One step down the tree: the subcommand `word` names (each of `a|b` must exist), `None` when the word
/// is an argument of `here` instead.
fn step(here: &clap::Command, word: &str) -> Result<Option<clap::Command>, String> {
    let mut alts = word.split('|');
    let first = alts.next().unwrap_or_default();
    let Some(sub) = here.find_subcommand(first) else {
        let takes_argument = here.get_subcommands().next().is_none() || here.get_positionals().next().is_some();
        return if takes_argument { Ok(None) } else { Err(format!("no subcommand {first:?}")) };
    };
    match alts.find(|alt| here.find_subcommand(alt).is_none()) {
        Some(alt) => Err(format!("no subcommand {alt:?}")),
        None => Ok(Some(sub.clone())),
    }
}

/// Every `--option` of the words, up to `--`, is one a command of the path takes.
fn options_taken(path: &[clap::Command], words: &[String]) -> Result<(), String> {
    // After `--` the words are another program's.
    let options = words.iter().take_while(|w| *w != "--").filter(|w| w.starts_with("--"));
    for name in options.flat_map(|o| o.split('|')).map(|n| n.trim_start_matches("--").split('=').next().unwrap_or_default()) {
        // clap adds `--help` to every command as it builds it.
        let taken = name == "help" || path.iter().any(|c| c.get_arguments().any(|a| a.get_long() == Some(name)));
        if !taken {
            return Err(format!("no option --{name}"));
        }
    }
    Ok(())
}

/// Follow the words through the command tree; then every `--option` of the span must be one the command
/// reached (or a command above it) takes, and `forjen guide NAME` must name a guide.
fn exists(words: &[String]) -> Result<(), String> {
    let mut path = vec![crate::Cli::command()];
    for word in words.iter().take_while(|w| command_word(w)) {
        let here = path.last().expect("the root");
        if here.get_name() == "guide" {
            let known = crate::harness::GUIDES.iter().chain(&crate::harness::TOPICS).any(|g| g == word);
            return if known { Ok(()) } else { Err(format!("no guide {word:?}")) };
        }
        match step(here, word)? {
            Some(sub) => path.push(sub),
            None => break,
        }
    }
    options_taken(&path, words)
}

#[test]
fn every_command_a_guide_or_skill_names_exists() {
    let core = Pack::embedded("core").unwrap();
    let mut checked = 0;
    for (path, text) in &core.files {
        if !(path.starts_with("guides/") || path.starts_with("agents/")) {
            continue;
        }
        assert!(!text.contains("```"), "{path}: a fence would turn which spans are code inside out");
        for words in named(text) {
            exists(&words).unwrap_or_else(|e| panic!("{path}: `forjen {}`: {e}", words.join(" ")));
            checked += 1;
        }
    }
    assert!(checked > 40, "the guides name commands: {checked} checked");
}

#[test]
fn a_name_that_is_not_a_command_option_or_guide_is_found() {
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert!(exists(&words("lab opportunities --pack NAME --json")).is_ok());
    assert!(exists(&words("lab ingest|analyze")).is_ok());
    assert!(exists(&words("lab review ID --approve|--reject --reason x")).is_ok());
    assert!(exists(&words("lab improve")).is_err());
    assert!(exists(&words("lab ingest|improve")).is_err());
    assert!(exists(&words("lab ingest --json")).is_err(), "an option the command does not take");
    assert!(exists(&words("lab evaluate ID --approve|--nope")).is_err());
    assert!(exists(&words("run -- cargo test --locked")).is_ok(), "what follows `--` is not forjen's");
    assert!(exists(&words("guide evolve")).is_ok());
    assert!(exists(&words("guide evolvee")).is_err(), "a guide that does not exist");
    assert_eq!(named("run `forjen lab propose --from DIR` then `git log`"), vec![words("lab propose --from DIR")]);
}
