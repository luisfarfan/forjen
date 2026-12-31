//! The map of which command prints which document is complete and true: every command with `--json` or
//! `--report` is in it (or said to be unstable), every command it names exists, and every document it
//! names has a schema.

use clap::CommandFactory;
use forjen_contract::index::{COMMAND_OUTPUTS, UNSTABLE_OUTPUTS};

/// Every command, as typed without `forjen`, with the flags it takes.
fn commands(command: &clap::Command, path: &str, out: &mut Vec<(String, Vec<String>)>) {
    for sub in command.get_subcommands() {
        let here = if path.is_empty() { sub.get_name().to_string() } else { format!("{path} {}", sub.get_name()) };
        let flags = sub.get_arguments().filter_map(|a| a.get_long()).map(|l| format!("--{l}")).collect();
        out.push((here.clone(), flags));
        commands(sub, &here, out);
    }
}

#[test]
fn every_document_a_command_prints_is_named_and_has_a_schema() {
    let mut all = Vec::new();
    commands(&crate::Cli::command(), "", &mut all);
    let mapped: Vec<&str> = COMMAND_OUTPUTS.iter().map(|(c, _)| *c).chain(UNSTABLE_OUTPUTS.iter().copied()).collect();
    let mut unmapped = Vec::new();
    for (command, flags) in &all {
        for flag in flags.iter().filter(|f| *f == "--json" || *f == "--report") {
            let typed = format!("{command} {flag}");
            if !mapped.contains(&typed.as_str()) {
                unmapped.push(typed);
            }
        }
    }
    assert!(unmapped.is_empty(), "commands that print a document the index does not name: {unmapped:?}");
    let schemas: Vec<&str> = forjen_contract::schemas().into_iter().map(|(n, _)| n).collect();
    for (typed, document) in COMMAND_OUTPUTS {
        let (command, flag) = typed.rsplit_once(" --").map_or((*typed, None), |(c, f)| (c, Some(format!("--{f}"))));
        let found = all.iter().find(|(c, _)| c == command).unwrap_or_else(|| panic!("{typed}: no such command"));
        assert!(flag.is_none_or(|f| found.1.contains(&f)), "{typed}: no such flag");
        assert!(schemas.contains(document), "{typed}: no schema named {document}");
    }
}

#[test]
fn the_index_names_every_document_with_its_digest() {
    let index = crate::commands::schema_index();
    assert_eq!(index.documents.len(), forjen_contract::schemas().len());
    assert!(index.documents.iter().all(|d| d.sha256.len() == 64 && d.version == forjen_contract::SCHEMA));
    let text = serde_json::to_string(&index).unwrap();
    let back: forjen_contract::index::SchemaIndex = serde_json::from_str(&text).unwrap();
    assert_eq!(back, index, "the index reads back as its own schema says");
}

/// The lab keeps only the subcommands its table has, FORJEN's own included.
#[test]
fn the_lab_knows_every_command_of_forjen() {
    let mut unknown = Vec::new();
    for command in crate::Cli::command().get_subcommands().filter(|c| !c.is_hide_set()) {
        let groups = command.get_subcommands().map(|sub| format!("forjen {} {}", command.get_name(), sub.get_name()));
        for line in groups.chain([format!("forjen {}", command.get_name())]) {
            // What `forjen run` runs is the command that counts.
            let kept = forjen_lab::shape::shapes(&line).pop().map(|(shape, _)| shape);
            if line != "forjen run" && kept.as_ref() != Some(&line) {
                unknown.push(line);
            }
        }
    }
    assert_eq!(unknown, Vec::<String>::new(), "missing from crates/forjen-lab/src/shape/known.rs");
}
