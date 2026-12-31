//! The Spanish of every text, by the part of the window that says it. Words: `desktop/docs/glossary.md`.

mod agents;
mod appearance;
mod executions;
mod flow;
mod lab;
mod live;
mod machines;
mod ops;
mod reports;
mod runs;
mod settings;
mod shell;
mod skills;
mod state;
mod window;
mod workspace;

pub(super) const TABLES: &[&[(&str, &str)]] = &[
    agents::TEXTS,
    appearance::TEXTS,
    executions::TEXTS,
    flow::TEXTS,
    lab::TEXTS,
    live::TEXTS,
    machines::TEXTS,
    ops::TEXTS,
    reports::TEXTS,
    runs::TEXTS,
    settings::TEXTS,
    shell::TEXTS,
    skills::TEXTS,
    state::TEXTS,
    window::TEXTS,
    workspace::TEXTS,
];
