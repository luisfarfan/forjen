//! The Spanish of every text, by the part of the window that says it. Words: `desktop/docs/glossary.md`.

mod agents;
mod appearance;
mod discovery;
mod executions;
mod flow;
mod lab;
mod live;
mod machines;
mod ops;
mod organization;
mod overview;
mod quality;
mod reports;
mod runs;
mod screens;
mod settings;
mod shell;
mod skills;
mod state;
mod time;
mod window;
mod workspace;

pub(super) const TABLES: &[&[(&str, &str)]] = &[
    agents::TEXTS,
    appearance::TEXTS,
    discovery::TEXTS,
    executions::TEXTS,
    flow::TEXTS,
    lab::TEXTS,
    live::TEXTS,
    machines::TEXTS,
    ops::TEXTS,
    organization::TEXTS,
    overview::TEXTS,
    quality::TEXTS,
    reports::TEXTS,
    runs::TEXTS,
    screens::TEXTS,
    settings::TEXTS,
    shell::TEXTS,
    skills::TEXTS,
    state::TEXTS,
    time::TEXTS,
    window::TEXTS,
    workspace::TEXTS,
];
