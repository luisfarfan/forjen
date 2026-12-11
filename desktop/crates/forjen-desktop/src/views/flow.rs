//! Verification Flow (`flow-report`, FORJEN 0.6.0): how this machine's verification is spent from a plan
//! to an integrated change. The planner's gates are one count; the runs the engine supervised and the runs
//! CI reported are counted apart and never added to it, because FORJEN cannot tell which run was which
//! gate. A repeat is "proven" only where FORJEN measured it; each change shows how far its chain is known.

use forjen_contract::flow::{ChangeTrace, FlowReport, Repeat, Scenario, Verification};
use forjen_desktop_core::delivery;
use forjen_desktop_core::fmt;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hub::{Hub, LabDoc};
use crate::ui::{self, Tone};
use crate::views::lab::refresh_button;

/// Changes shown, the costliest first; the rest are counted.
const CHANGES: usize = 25;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let subtitle = format!(
        "How does a change go from plan to production, and where does its verification time go? From the planner's records (REIN) and this machine's runs, last {} days.",
        hub.settings.lab_days
    );
    ui::screen(cx)
        .child(h_flex().justify_between().child(ui::header("Verification", subtitle, cx)).child(refresh_button(
            "flow-read",
            entity,
            hub.lab.flow.is_loading(),
            LabDoc::Flow,
        )))
        .child(ui::source(&hub.lab.flow, cx, |r| report(r, cx).into_any_element()))
}

fn report(r: &FlowReport, cx: &App) -> Div {
    let changes = delivery::changes_by_cost(r);
    let hidden = changes.len().saturating_sub(CHANGES);
    ui::stack(cx)
        .child(totals(r, cx))
        .child(ui::caption(sources(r), cx))
        .when(!r.changes.is_empty(), |this| this.child(ui::section("The process, as the changes' records join it", cx)).child(process(r, cx)))
        .child(ui::section("Where the planner's gates go", cx))
        .child(ui::caption(
            "Each gate, most time first: times run · time summed · p50 (half the runs took less) · p95 (the slow ones) · served from cache · failed. Under it, why it ran: after a red, again after a green, the gate itself.",
            cx,
        ))
        .children(rows(&delivery::costliest(r, true, 12), "No gate of the planner in the window.", cx))
        .child(ui::section("Counted apart, never added", cx))
        .child(apart(r, cx))
        .children(rows(&delivery::costliest(r, false, 5), "No supervised or CI run in the window.", cx))
        .child(ui::section("Proofs made again", cx))
        .child(ui::caption("The same check run again on code that did not change: time that reusing the first pass would save. \"Measured\" when FORJEN proved the code was the same; \"likely\" when it could not.", cx))
        .when(r.repeats.is_empty(), |this| this.child(ui::muted("No pass was made again on the same code, as far as the records say.", cx)))
        .children(r.repeats.iter().enumerate().map(|(i, p)| repeat(i, p, cx)))
        .child(ui::section(format!("Changes, traced ({})", r.changes.len()), cx))
        .children(changes.into_iter().take(CHANGES).enumerate().map(|(i, c)| change(i, c, cx)))
        .when(hidden > 0, |this| this.child(ui::muted(format!("{hidden} more change(s), with less time in gates, not shown."), cx)))
        .when(!r.scenarios.is_empty(), |this| {
            this.child(ui::section("Scenarios (estimates from medians, not measurements)", cx)).children(r.scenarios.iter().map(|s| scenario(s, cx)))
        })
        .children(ui::unknowns(&r.unknowns, cx))
}

fn totals(r: &FlowReport, cx: &App) -> Div {
    let t = &r.totals;
    // Absence is not zero: without a planner's records, the gate figures are unknown.
    if !delivery::planner_recorded(r) {
        let unknown = |label: &str| ui::stat(label, fmt::UNKNOWN, "not recorded", Tone::Muted, cx);
        return v_flex()
            .gap_2()
            .child(h_flex().gap_3().flex_wrap().child(unknown("Changes")).child(unknown("Gate executions")).child(unknown("Time in gates")).child(unknown("Proved again")))
            .child(ui::pending(
                "No planner's gates were recorded on this machine",
                "The figures above are unknown, not zero: the engine's and CI's runs below are all that was read. Record REIN's gates, then read again:",
                cx,
            ))
            .child(ui::terminal_command(delivery::INGEST_PLANNER, cx));
    }
    let share = delivery::repeated_share(t);
    let repeated_tone = if share.is_some_and(|s| s > 0.1) { Tone::Warn } else { Tone::Muted };
    h_flex()
        .gap_3()
        .flex_wrap()
        .child(ui::stat("Changes", t.changes.to_string(), format!("at most {} under way at once", r.concurrency.max_changes), Tone::Muted, cx))
        .child(ui::stat(
            "Gate executions",
            fmt::count(u64::from(t.executions)),
            format!("{} gates · {} served from cache · {} failed", t.gates, t.cached, t.failed),
            if t.failed > 0 { Tone::Warn } else { Tone::Muted },
            cx,
        ))
        .child(ui::stat("Time in gates", fmt::seconds(t.seconds), "the planner's checks that ran", Tone::Muted, cx))
        .child(ui::stat("Proved again", fmt::seconds(t.repeated_seconds), format!("{} of the time in gates", fmt::share(share)), repeated_tone, cx))
}

fn sources(r: &FlowReport) -> String {
    let list: Vec<String> = r
        .sources
        .iter()
        .map(|s| {
            if s.duplicates > 0 { format!("{} {} ({} seen twice)", s.source, s.records, s.duplicates) } else { format!("{} {}", s.source, s.records) }
        })
        .collect();
    format!("Records read: {}.", if list.is_empty() { fmt::UNKNOWN.to_owned() } else { list.join(" · ") })
}

/// The runs FORJEN keeps apart: a gate's check that runs under `forjen run` is in both counts.
fn apart(r: &FlowReport, cx: &App) -> Div {
    let t = &r.totals;
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat("Supervised runs", fmt::count(u64::from(t.supervised)), took(t.supervised, t.supervised_seconds), Tone::Muted, cx))
                .child(ui::stat("CI runs", fmt::count(u64::from(t.ci)), took(t.ci, t.ci_seconds), Tone::Muted, cx)),
        )
        .child(ui::muted(
            "Runs the engine supervised and runs CI reported may be the same executions as the gates above: no identifier joins them, so they are never added.",
            cx,
        ))
}

/// What runs took, summed; no run took nothing rather than "0 ms".
fn took(runs: u32, seconds: f64) -> String {
    if runs == 0 { "none in the window".to_owned() } else { format!("{} summed", fmt::seconds(seconds)) }
}

fn rows(list: &[&Verification], none: &'static str, cx: &App) -> Vec<AnyElement> {
    if list.is_empty() {
        return vec![ui::muted(none, cx).into_any_element()];
    }
    list.iter().map(|v| verification(v, cx).into_any_element()).collect()
}

fn verification(v: &Verification, cx: &App) -> impl IntoElement {
    let what = if v.slot.is_empty() { v.tier.clone() } else { v.slot.clone() };
    let repo = if v.repo.is_empty() { fmt::UNKNOWN } else { v.repo.as_str() };
    let why: Vec<String> = v.reasons.iter().map(|r| format!("{} {}× ({})", r.reason, r.executions, fmt::seconds(r.seconds))).collect();
    v_flex()
        .gap_0p5()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .child(ui::body_child(cx).w(px(320.)).truncate().child(format!("{repo} · {what}")))
                .when(!v.slot.is_empty(), |this| this.child(ui::pill(v.tier.clone(), Tone::Muted, cx)))
                .child(ui::pill(v.source.clone(), Tone::Info, cx))
                .child(ui::muted(
                    format!(
                        "{}× · {} · p50 {} · p95 {} · {} cached · {} failed",
                        v.executions,
                        fmt::seconds(v.seconds),
                        fmt::seconds(v.p50),
                        fmt::seconds(v.p95),
                        v.cached,
                        v.failed
                    ),
                    cx,
                )),
        )
        .when(!why.is_empty(), |this| this.child(ui::caption(why.join(" · "), cx)))
}

fn repeat(i: usize, r: &Repeat, cx: &App) -> impl IntoElement {
    let (basis, proven) = delivery::repeat_basis(&r.basis);
    let change = if r.change.is_empty() { String::new() } else { format!(" · {}", r.change) };
    ui::card(SharedString::from(format!("repeat-{i}")), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong_child(cx).child(format!("{}{change} · {}", r.repo, r.slot)))
                .child(ui::pill(basis, if proven { Tone::Good } else { Tone::Warn }, cx))
                .child(div().flex_1())
                .child(ui::muted(format!("{}× · {}", r.executions, fmt::seconds(r.seconds)), cx)),
        )
        .child(ui::body_child(cx).child(format!("Next: {}", r.next_step)))
}

fn change(i: usize, c: &ChangeTrace, cx: &App) -> impl IntoElement {
    let chain = delivery::chain(c);
    let tone = |state: &str| if state == "known" { Tone::Good } else { Tone::Muted };
    ui::card(SharedString::from(format!("change-{i}")), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong_child(cx).child(c.change.clone()))
                .when(!c.phase.is_empty(), |this| this.child(ui::pill(c.phase.clone(), Tone::Muted, cx)))
                .child(div().flex_1())
                .child(ui::muted(
                    format!(
                        "{} gates · {} in gates · tests {} · {} from first to last",
                        c.gates,
                        fmt::seconds(c.gate_seconds),
                        fmt::seconds(c.test_seconds),
                        fmt::seconds(c.span_seconds)
                    ),
                    cx,
                )),
        )
        .child(ui::caption(
            {
                // A 0 where the step it is joined through is unknown is not zero: it was not joined.
                let joined = |step: &str| c.links.iter().any(|l| l.step == step && l.state == "known");
                // Sessions are joined by the working tree's digest (FORJEN's `worktree` step), runs by the
                // integrated commit (`ci`).
                let sessions = if c.sessions == 0 && !joined("worktree") {
                    "agent sessions not joined".to_owned()
                } else {
                    format!("{} agent session(s) · {} tokens", c.sessions, fmt::count(c.tokens))
                };
                let runs = if c.runs == 0 && !joined("ci") { "runs not joined".to_owned() } else { format!("{} run(s)", c.runs) };
                format!("{} · {} task(s) · {sessions} · {runs}", c.repos.join(", "), c.tasks.len())
            },
            cx,
        ))
        .child(h_flex().gap_1().flex_wrap().items_center().children(c.links.iter().enumerate().map(|(i, l)| {
            h_flex().gap_1().items_center().when(i > 0, |this| this.child(ui::caption("→", cx))).child(ui::pill(l.step.clone(), tone(&l.state), cx))
        })))
        .children(c.tasks.iter().map(|t| {
            ui::kv(
                format!("{} · {}", t.id, t.repo),
                format!(
                    "{} {} · {} · {} attempt(s) · {} gate(s), {} red · {}",
                    t.agent,
                    t.model,
                    t.status,
                    t.attempts,
                    t.gates,
                    t.red_gates,
                    fmt::seconds(t.gate_seconds)
                ),
                cx,
            )
        }))
        .child(ui::muted(
            match chain.gap {
                Some(l) => format!("Known through {} of {} links; {}: {}", chain.known, chain.total, l.step, l.detail),
                None => format!("Every link known ({}).", chain.total),
            },
            cx,
        ))
}

/// Plan → task → agent → worktree → commit → integration → CI → release → production, as far as the
/// records of the changes traced join each step: counted, never judged. A step no record joins says why.
fn process(r: &FlowReport, cx: &App) -> impl IntoElement {
    let steps = delivery::steps(r);
    let gaps: Vec<_> = steps.iter().filter(|s| s.known < s.traced).collect();
    ui::card("flow-process", cx)
        .child(h_flex().gap_1().flex_wrap().items_center().children(steps.iter().enumerate().map(|(i, s)| {
            let tone = match s.known {
                0 => Tone::Muted,
                k if k == s.traced => Tone::Good,
                _ => Tone::Warn,
            };
            // The engine's "commit" is the commit a change started from; the one it produced is not recorded.
            let step = if s.step == "commit" { "starting commit" } else { s.step.as_str() };
            h_flex().gap_1().items_center().when(i > 0, |this| this.child(ui::caption("→", cx))).child(ui::pill(
                format!("{step} {}/{}", s.known, s.traced),
                tone,
                cx,
            ))
        })))
        .child(ui::caption(format!("Each step: in how many of the {} changes traced a record joins it.", r.changes.len()), cx))
        .children(gaps.into_iter().map(|s| {
            ui::kv(format!("{}: not joined in {}", s.step, s.traced - s.known), s.why_not.clone().unwrap_or_else(|| fmt::UNKNOWN.to_owned()), cx)
        }))
}

fn scenario(s: &Scenario, cx: &App) -> impl IntoElement {
    ui::card(SharedString::from(format!("scenario-{}-{}", s.repo, s.changes)), cx)
        .gap_1()
        .child(ui::strong_child(cx).child(format!("{} changes at once in {} (medians of {} change(s))", s.changes, s.repo, s.sample)))
        .child(ui::kv("As recorded", fmt::seconds(s.recorded_seconds), cx))
        .child(ui::kv("Certifying the integrated candidate once", fmt::seconds(s.candidate_seconds), cx))
        .child(ui::kv("The same, if the candidate fails once", fmt::seconds(s.candidate_with_failure_seconds), cx))
        .children(s.conditions.iter().map(|c| ui::caption(format!("Holds only if: {c}"), cx)))
}
