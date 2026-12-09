//! The specification and the guide of the organizational harness name commands: each one must exist in
//! `forjen harness --help`, and each command that exists must be named in the specification.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const DOCS: &[&str] = &["docs/harness-spec-v1.md", "docs/first-organizational-harness.md"];
/// Documents that describe the change and must name the command, so a reader of any of them finds it.
const DESCRIBING: &[&str] = &["docs/commands.md", "docs/harness.md"];

fn repo_file(path: &str) -> String {
    let full = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

/// The subcommands `forjen harness --help` lists.
fn offered() -> BTreeSet<String> {
    let out = Command::new(env!("CARGO_BIN_EXE_forjen")).args(["harness", "--help"]).output().expect("forjen runs");
    assert!(out.status.success(), "forjen harness --help failed");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut names = BTreeSet::new();
    let section = text.split("Commands:").nth(1).expect("a Commands section");
    for line in section.lines().skip(1).take_while(|l| !l.trim().is_empty()) {
        if let Some(name) = line.split_whitespace().next() {
            names.insert(name.to_string());
        }
    }
    names.remove("help");
    names
}

/// Every word that follows `forjen harness` in a text.
fn named(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in text.lines() {
        let mut rest = line;
        while let Some(at) = rest.find("forjen harness") {
            rest = &rest[at + "forjen harness".len()..];
            let word: String = rest.trim_start().chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
            // `forjen harness …` and `forjen harness.toml`-style prose name no command.
            if rest.starts_with(' ') && !word.is_empty() {
                found.insert(word);
            }
        }
    }
    found
}

#[test]
fn the_cli_offers_the_commands_this_test_expects_to_find() {
    let offered = offered();
    for command in ["init", "discover", "import", "resolve", "plan", "validate", "status", "update"] {
        assert!(offered.contains(command), "forjen harness --help does not list {command}: {offered:?}");
    }
}

#[test]
fn every_command_the_spec_and_the_guide_name_exists() {
    let offered = offered();
    for doc in DOCS {
        let text = repo_file(doc);
        let commands = named(&text);
        assert!(!commands.is_empty(), "{doc} names no `forjen harness` command");
        for command in &commands {
            assert!(offered.contains(command), "{doc} names `forjen harness {command}`, which `forjen harness --help` does not list ({offered:?})");
        }
    }
}

#[test]
fn the_spec_names_every_command_and_the_guide_walks_the_path() {
    let offered = offered();
    let spec = named(&repo_file("docs/harness-spec-v1.md"));
    for command in &offered {
        assert!(spec.contains(command), "docs/harness-spec-v1.md does not name `forjen harness {command}`");
    }
    let guide = named(&repo_file("docs/first-organizational-harness.md"));
    for command in ["init", "discover", "import", "validate", "plan", "update"] {
        assert!(guide.contains(command), "docs/first-organizational-harness.md does not name `forjen harness {command}`");
    }
}

#[test]
fn the_documents_that_describe_the_change_name_it_and_its_limits() {
    for doc in DESCRIBING {
        let text = repo_file(doc);
        assert!(text.contains("forjen harness") || text.contains("harness-spec-v1"), "{doc} does not describe the organizational harness");
    }
    for doc in ["docs/limitations.md", "docs/threat-model.md"] {
        let text = repo_file(doc).to_lowercase();
        assert!(
            text.contains("organizational harness") || text.contains("organization's harness"),
            "{doc} does not describe the organizational harness"
        );
    }
    let changelog = repo_file("CHANGELOG.md");
    let unreleased = changelog.split("\n## ").find(|s| s.starts_with("[Unreleased]")).expect("CHANGELOG.md has an Unreleased section");
    assert!(unreleased.contains("forjen harness"), "the Unreleased section does not describe the harness");
    assert!(repo_file("docs/contracts.md").contains("harness-discovery"));
}

#[test]
fn the_documents_link_the_spec_and_the_guide() {
    let harness = repo_file("docs/harness.md");
    assert!(harness.contains("harness-spec-v1.md") && harness.contains("first-organizational-harness.md"));
    for file in ["docs/harness-spec-v1.md", "docs/first-organizational-harness.md"] {
        assert!(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(file).is_file(), "{file} is missing");
    }
}
