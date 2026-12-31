//! The Spanish of every text, by the part of the window that says it. Words: `desktop/docs/glossary.md`.

mod agents;
mod appearance;
mod machines;
mod ops;
mod reports;
mod runs;
mod settings;
mod shell;
mod skills;
mod window;

pub(super) const TABLES: &[&[(&str, &str)]] = &[agents::TEXTS, appearance::TEXTS, machines::TEXTS, ops::TEXTS, reports::TEXTS, runs::TEXTS, settings::TEXTS, shell::TEXTS, skills::TEXTS, window::TEXTS];
