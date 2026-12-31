//! Agents: who asks FORJEN for work, what it cost and how it went. With the improvement lab (0.4.0) it
//! reads sessions, models and tokens from the lab's report; without it, only what the history of runs
//! records about each requester, and it says that tokens are not known.

use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::trf;
use std::collections::BTreeMap;

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::{LabReport, Usage};
use forjen_desktop_core::model::run::Outcome;
use forjen_desktop_core::request::Machine;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::IconName;

use crate::hub::Hub;
use crate::ui::{self, Tone};

pub fn render(hub: &Hub, cx: &App) -> impl IntoElement {
    ui::screen(cx)
        .child(ui::lead(
            match hub.org.org() {
                Some(org) => {
                    trf!(
                        "What did {org}'s AI agents do? Their sessions, models, tokens and tool errors, and the runs each asked for.",
                        org = org.as_str()
                    )
                }
                None => tr("What did the AI agents do? Their sessions, models, tokens and tool errors, and the runs each asked for.").to_owned(),
            },
            cx,
        ))
        .child(match hub.lab.report.value() {
            Some(r) => lab(r, cx).into_any_element(),
            None => v_flex().gap_3().child(ui::source(&hub.lab.report, cx, |_| div().into_any_element())).into_any_element(),
        })
        .child(ui::section(tr("Runs per requester (history of this machine)"), cx))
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
                tr("No agent session read for this scope"),
                tr("Sessions, models and tokens are unknown here, not zero. `forjen lab ingest` records them; then read again."),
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
            ui::figures(cx).child(ui::stat(
                    tr("Sessions with a transcript"),
                    transcripts.to_string(),
                    if skill_logs > 0 {
                        trf!("{days} days · {n} more known only from skill logs", days = days, n = skill_logs)
                    } else {
                        trf!("{days} days read", days = days)
                    },
                    Tone::Muted,
                    cx,
                ))
                // Cache reads are most of a long session's tokens and cost a fraction of the rest: the headline is
                // what was written and generated, the reads beside it.
                .child(ui::stat(
                    tr("Tokens, without cache reads"),
                    fmt::count(t.tokens.without_cache_reads()),
                    trf!(
                        "input {input} · output {output} · cache writes {write} · plus {read} cache reads",
                        input = fmt::count(t.tokens.input),
                        output = fmt::count(t.tokens.output),
                        write = fmt::count(t.tokens.cache_write),
                        read = fmt::count(t.tokens.cache_read)
                    ),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    tr("Verifications asked"),
                    t.verifications.to_string(),
                    trf!("by these sessions · {n} runs on this machine, every organization", n = fmt::count(u64::from(t.runs))),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    tr("Tool errors"),
                    t.tool_errors.to_string(),
                    // Over the sessions with a transcript: the ones whose tools the logs record.
                    match transcripts {
                        0 => tr("reported by the agents' own logs").to_owned(),
                        n => trf!("{rate} per session with a transcript · from the agents' own logs", rate = format!("{:.1}", f64::from(t.tool_errors) / f64::from(n))),
                    },
                    if t.tool_errors > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .child(usage_table(tr("Models"), &r.models, false, cx))
        // Only what is unknown about agents; notes about the lab's other findings are said next to them.
        .children(ui::unknowns(&r.not_seen.iter().filter(|n| !n.contains("finding")).cloned().collect::<Vec<_>>(), cx))
        .child(ui::caption(
            tr("A session's parent or children are not in the lab's report: no session is drawn under another. A run several sessions waited on is not charged to any one of them."),
            cx,
        ))
        .child(ui::muted(trf!("Sources read: {list}", list = r.sources.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(" · ")), cx))
}

/// The lab's source for sessions known only from skill logs (`skill-events`): no transcript behind them.
const SKILL_LOGS: &str = "skill-events";

/// `counts_uses`: the lab counts invocations for skills; for models they are not recorded, so none is said.
pub fn usage_table(title: &str, rows: &[Usage], counts_uses: bool, cx: &App) -> impl IntoElement {
    const SHOWN: usize = 40;
    let (used, idle): (Vec<&Usage>, Vec<&Usage>) = rows.iter().partition(|u| u.sessions > 0 || u.invocations > 0);
    ui::card(SharedString::from(format!("usage-{title}")), cx)
        .child(ui::card_title(title.to_owned(), cx))
        .when(used.is_empty(), |this| this.child(ui::muted(tr("None used in the period."), cx)))
        .children(used.iter().take(SHOWN).map(|u| {
            let version = if u.version.is_empty() { String::new() } else { format!(" {}", u.version) };
            // Only what was recorded: a count of 0 that means "not recorded" is left out.
            let mut facts = vec![trn(u.sessions as usize, "{n} session", "{n} sessions")];
            if counts_uses {
                facts.push(trn(u.invocations as usize, "used {n} time", "used {n} times"));
            }
            if u.tokens.without_cache_reads() > 0 {
                facts.push(trf!("{n} tokens without cache reads", n = fmt::count(u.tokens.without_cache_reads())));
            }
            if u.troubled > 0 {
                facts.push(trf!("{n} ended interrupted or failing", n = u.troubled));
            }
            ui::kv(format!("{}{version}", u.name), facts.join(" · "), cx)
        }))
        .when(used.len() > SHOWN, |this| this.child(ui::caption(trf!("{n} more used, fewer sessions each.", n = used.len() - SHOWN), cx)))
        .when(!idle.is_empty(), |this| {
            let mut names: Vec<&str> = idle.iter().map(|u| u.name.as_str()).collect();
            names.dedup();
            this.child(ui::caption(
                trf!(
                    "{n} available but not used in the period: {names}.",
                    n = idle.len(),
                    names = names.iter().take(30).copied().collect::<Vec<_>>().join(", ")
                ) + if names.len() > 30 { " …" } else { "" },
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
        return ui::muted(tr("The local history is not read yet."), cx).into_any_element();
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
        .child(ui::muted(
            trf!(
                "Over the {n} runs read from this machine's history, every organization. Tokens are not in the run history. Running time is summed over runs that may overlap: it is not elapsed time.",
                n = fmt::count(h.history.len() as u64)
            ),
            cx,
        ))
        .children(rows.iter().take(25).map(|(name, t)| {
            ui::kv(
                match (name.is_empty() || name == "unknown", t.kind.is_empty() || t.kind == "unknown") {
                    (true, true) => tr("requester not recorded").to_owned(),
                    (false, true) => name.clone(),
                    _ => format!("{name} ({})", t.kind),
                },
                trf!(
                    "{runs} runs · {failed} failed · {machine} machine failures · {time} running, summed",
                    runs = t.runs,
                    failed = t.failed,
                    machine = t.machine,
                    time = fmt::seconds(t.seconds)
                ),
                cx,
            )
        }))
        .into_any_element()
}
