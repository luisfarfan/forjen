//! Agents: who asks FORJEN for work, what it cost and how it went. With the improvement lab (0.4.0) it
//! reads sessions, models and tokens from the lab's report; without it, only what the history of runs
//! records about each requester, and it says that tokens are not known.

use std::collections::BTreeMap;

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::{LabReport, Usage};
use forjen_desktop_core::model::run::Outcome;
use forjen_desktop_core::request::Machine;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::IconName;

use crate::hub::Hub;
use crate::ui::{self, Tone};

pub fn render(hub: &Hub, cx: &App) -> impl IntoElement {
    ui::screen(cx)
        .child(ui::header(
            "Agents",
            match hub.org.org() {
                Some(org) => {
                    format!("What did {}'s AI agents do? Their sessions, models, tokens and tool errors, and the runs each asked for.", org.as_str())
                }
                None => "What did the AI agents do? Their sessions, models, tokens and tool errors, and the runs each asked for.".to_owned(),
            },
            cx,
        ))
        .child(match hub.lab.report.value() {
            Some(r) => lab(r, cx).into_any_element(),
            None => v_flex().gap_3().child(ui::source(&hub.lab.report, cx, |_| div().into_any_element())).into_any_element(),
        })
        .child(ui::section("Runs per requester (history of this machine)", cx))
        .child(requesters(hub, cx))
}

fn lab(r: &LabReport, cx: &App) -> impl IntoElement {
    let t = &r.totals;
    // No session read is not zero sessions: the lab names what it did not see, below.
    if t.sessions == 0 {
        return v_flex()
            .gap_4()
            .child(ui::empty(
                IconName::Bot,
                "No agent session read for this scope",
                "Sessions, models and tokens are unknown here, not zero. `forjen lab ingest` records them; then read again.",
                cx,
            ))
            .children(ui::unknowns(&r.not_seen, cx));
    }
    // A skill-log session is a placeholder: no transcript, so no model, tokens or tool errors. Counted apart,
    // never mixed with the sessions those are known for.
    let skill_logs = r.sources.get(SKILL_LOGS).copied().unwrap_or(0);
    let transcripts = t.sessions.saturating_sub(skill_logs);
    let days = ((r.to - r.from) / 86_400.0).round();
    v_flex()
        .gap_4()
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat(
                    "Sessions with a transcript",
                    transcripts.to_string(),
                    if skill_logs > 0 { format!("{days} days · {skill_logs} more known only from skill logs") } else { format!("{days} days read") },
                    Tone::Muted,
                    cx,
                ))
                // Cache reads are most of a long session's tokens and cost a fraction of the rest: the headline is
                // what was written and generated, the reads beside it.
                .child(ui::stat(
                    "Tokens, without cache reads",
                    fmt::count(t.tokens.without_cache_reads()),
                    format!("input {} · output {} · cache writes {} · plus {} cache reads", fmt::count(t.tokens.input), fmt::count(t.tokens.output), fmt::count(t.tokens.cache_write), fmt::count(t.tokens.cache_read)),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    "Verifications asked",
                    t.verifications.to_string(),
                    format!("by these sessions · {} runs on this machine, every organization", fmt::count(u64::from(t.runs))),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    "Tool errors",
                    t.tool_errors.to_string(),
                    // Over the sessions with a transcript: the ones whose tools the logs record.
                    match transcripts {
                        0 => "reported by the agents' own logs".to_owned(),
                        n => format!("{:.1} per session with a transcript · from the agents' own logs", f64::from(t.tool_errors) / f64::from(n)),
                    },
                    if t.tool_errors > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .child(usage_table("Models", &r.models, false, cx))
        // Only what is unknown about agents; notes about the lab's other findings are said next to them.
        .children(ui::unknowns(&r.not_seen.iter().filter(|n| !n.contains("finding")).cloned().collect::<Vec<_>>(), cx))
        .child(ui::caption(
            "A session's parent or children are not in the lab's report: no session is drawn under another. A run several sessions waited on is not charged to any one of them.",
            cx,
        ))
        .child(ui::muted(format!("Sources read: {}", r.sources.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(" · ")), cx))
}

/// The lab's source for sessions known only from skill logs (`skill-events`): no transcript behind them.
const SKILL_LOGS: &str = "skill-events";

/// `counts_uses`: the lab counts invocations for skills; for models they are not recorded, so none is said.
pub fn usage_table(title: &str, rows: &[Usage], counts_uses: bool, cx: &App) -> impl IntoElement {
    const SHOWN: usize = 40;
    let (used, idle): (Vec<&Usage>, Vec<&Usage>) = rows.iter().partition(|u| u.sessions > 0 || u.invocations > 0);
    ui::card(SharedString::from(format!("usage-{title}")), cx)
        .child(ui::card_title(title.to_owned(), cx))
        .when(used.is_empty(), |this| this.child(ui::muted("None used in the period.", cx)))
        .children(used.iter().take(SHOWN).map(|u| {
            let version = if u.version.is_empty() { String::new() } else { format!(" {}", u.version) };
            // Only what was recorded: a count of 0 that means "not recorded" is left out.
            let mut facts = vec![format!("{} session{}", u.sessions, if u.sessions == 1 { "" } else { "s" })];
            if counts_uses {
                facts.push(format!("used {} time{}", u.invocations, if u.invocations == 1 { "" } else { "s" }));
            }
            if u.tokens.without_cache_reads() > 0 {
                facts.push(format!("{} tokens without cache reads", fmt::count(u.tokens.without_cache_reads())));
            }
            if u.troubled > 0 {
                facts.push(format!("{} ended interrupted or failing", u.troubled));
            }
            ui::kv(format!("{}{version}", u.name), facts.join(" · "), cx)
        }))
        .when(used.len() > SHOWN, |this| this.child(ui::caption(format!("{} more used, fewer sessions each.", used.len() - SHOWN), cx)))
        .when(!idle.is_empty(), |this| {
            let mut names: Vec<&str> = idle.iter().map(|u| u.name.as_str()).collect();
            names.dedup();
            this.child(ui::caption(
                format!("{} available but not used in the period: {}.", idle.len(), names.iter().take(30).copied().collect::<Vec<_>>().join(", "))
                    + if names.len() > 30 { " …" } else { "" },
                cx,
            ))
        })
}

#[derive(Default)]
struct Tally {
    runs: u32,
    failed: u32,
    machine: u32,
    seconds: f64,
    kind: String,
}

fn requesters(hub: &Hub, cx: &App) -> AnyElement {
    let Some(h) = hub.histories.get(&Machine::Local).filter(|h| h.load.value().is_some()) else {
        return ui::muted("The local history is not read yet.", cx).into_any_element();
    };
    let mut by: BTreeMap<String, Tally> = BTreeMap::new();
    for run in h.history.runs() {
        let key = if run.requester.name.is_empty() { run.requester.kind.clone() } else { run.requester.name.clone() };
        let t = by.entry(key).or_default();
        t.kind.clone_from(&run.requester.kind);
        t.runs += 1;
        t.seconds += run.run_seconds;
        if run.outcome() == Outcome::Failed {
            t.failed += 1;
        }
        if run.machine_failure() {
            t.machine += 1;
        }
    }
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1.runs));
    ui::card("agents-2", cx)
        .child(ui::muted(format!(
            "Over the {} runs read from this machine's history, every organization. Tokens are not in the run history. Running time is summed over runs that may overlap: it is not elapsed time.",
            fmt::count(h.history.len() as u64)
        ), cx))
        .children(rows.iter().take(25).map(|(name, t)| {
            ui::kv(
                match (name.is_empty() || name == "unknown", t.kind.is_empty() || t.kind == "unknown") {
                    (true, true) => "requester not recorded".to_owned(),
                    (false, true) => name.clone(),
                    _ => format!("{name} ({})", t.kind),
                },
                format!("{} runs · {} failed · {} machine failures · {} running, summed", t.runs, t.failed, t.machine, fmt::seconds(t.seconds)),
                cx,
            )
        }))
        .into_any_element()
}
