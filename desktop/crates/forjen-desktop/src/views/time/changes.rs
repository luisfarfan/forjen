//! The changes' own records (`flow-report`, FORJEN 0.6.0): how this machine's verification is spent from a plan
//! to an integrated change. The planner's gates are one count; the runs the engine supervised and the runs
//! CI reported are counted apart and never added to it, because FORJEN cannot tell which run was which
//! gate. A repeat is "proven" only where FORJEN measured it; each change shows how far its chain is known.

use forjen_contract::flow::{ChangeTrace, FlowReport, Repeat, Scenario, Verification};
use forjen_desktop_core::delivery;
use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::{self, Tone};

/// Changes shown, the costliest first; the rest are counted.
const CHANGES: usize = 25;
/// Checks made again that are shown, the same way.
const REPEATS: usize = 10;

/// The same check made again on code that did not change.
pub fn again(r: &FlowReport, cx: &App) -> Div {
    let mut repeats: Vec<&Repeat> = r.repeats.iter().collect();
    repeats.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    let hidden = repeats.len().saturating_sub(REPEATS);
    ui::stack(cx)
        .child(ui::caption(tr("The same check run again on code that did not change: time that reusing the first pass would save. \"Measured\" when FORJEN proved the code was the same; \"likely\" when it could not."), cx))
        .when(r.repeats.is_empty(), |this| this.child(ui::muted(tr("Nothing was checked again on the same code, as far as the records say."), cx)))
        .children(repeats.iter().take(REPEATS).enumerate().map(|(i, p)| repeat(i, p, cx)))
        .when(hidden > 0, |this| this.child(ui::muted(trf!("{n} more, with less time, not shown.", n = hidden), cx)))
}

/// The checks that took the most time in CI and under FORJEN's supervision, as the flow counts them.
pub fn checks(r: &FlowReport, cx: &App) -> Div {
    ui::stack(cx).children(rows(&delivery::costliest(r, false, 12), tr("No supervised or CI run in the window."), cx))
}

/// How each change went from its plan on, and what the planner's own checks took.
pub fn render(r: &FlowReport, cx: &App) -> Div {
    let changes = delivery::changes_by_cost(r);
    let hidden = changes.len().saturating_sub(CHANGES);
    ui::stack(cx)
        .child(totals(r, cx))
        .child(ui::caption(sources(r), cx))
        .when(!r.changes.is_empty(), |this| this.child(ui::section(tr("How far each step is on record"), cx)).child(process(r, cx)))
        .child(ui::section(trf!("Changes, traced ({n})", n = r.changes.len()), cx))
        .children(changes.into_iter().take(CHANGES).enumerate().map(|(i, c)| change(i, c, cx)))
        .when(hidden > 0, |this| this.child(ui::muted(trn(hidden, "{n} more change, with less time in checks, not shown.", "{n} more changes, with less time in checks, not shown."), cx)))
        .child(ui::section(tr("The planner's checks that took the most time"), cx))
        .child(ui::caption(
            tr("Most time first: times run, time added up, how long it usually takes, how long the slow runs take, reused, failed. Under it, why it ran, in FORJEN's words."),
            cx,
        ))
        .children(rows(&delivery::costliest(r, true, 12), tr("The planner ran no check in the period."), cx))
        .child(ui::section(tr("Runs counted apart from these"), cx))
        .child(apart(r, cx))
        .when(!r.scenarios.is_empty(), |this| {
            this.child(ui::section(tr("If several changes landed at once (estimates, not measured)"), cx)).children(r.scenarios.iter().map(|s| scenario(s, cx)))
        })
}

fn totals(r: &FlowReport, cx: &App) -> Div {
    let t = &r.totals;
    // Absence is not zero: without a planner's records, the gate figures are unknown.
    if !delivery::planner_recorded(r) {
        let unknown = |label: &str| ui::stat(label, fmt::UNKNOWN, tr("not recorded"), Tone::Muted, cx);
        return v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(unknown(tr("Changes")))
                    .child(unknown(tr("Checks run")))
                    .child(unknown(tr("Time in checks")))
                    .child(unknown(tr("Checked again"))),
            )
            .child(ui::pending(
                tr("This machine has no record of the planner's checks"),
                tr("The figures above are unknown, not zero: the runs of this machine and of CI below are all that was read. Record REIN's checks, then read again:"),
                cx,
            ))
            .child(ui::terminal_command(delivery::INGEST_PLANNER, cx));
    }
    let share = delivery::repeated_share(t);
    let repeated_tone = if share.is_some_and(|s| s > 0.1) { Tone::Warn } else { Tone::Muted };
    ui::figures(cx)
        .child(ui::stat(tr("Changes"), t.changes.to_string(), trf!("at most {n} under way at once", n = r.concurrency.max_changes), Tone::Muted, cx))
        .child(ui::stat(
            tr("Checks run"),
            fmt::count(u64::from(t.executions)),
            trf!("{gates} different · {cached} reused · {failed} failed", gates = t.gates, cached = t.cached, failed = t.failed),
            if t.failed > 0 { Tone::Warn } else { Tone::Muted },
            cx,
        ))
        .child(ui::stat(tr("Time in checks"), fmt::seconds(t.seconds), tr("the planner's checks that ran"), Tone::Muted, cx))
        .child(ui::stat(
            tr("Checked again"),
            fmt::seconds(t.repeated_seconds),
            trf!("{share} of the time in checks", share = fmt::share(share)),
            repeated_tone,
            cx,
        ))
}

fn sources(r: &FlowReport) -> String {
    let list: Vec<String> = r
        .sources
        .iter()
        .map(|s| {
            if s.duplicates > 0 {
                trf!("{source} {n} ({twice} seen twice)", source = s.source, n = s.records, twice = s.duplicates)
            } else {
                format!("{} {}", s.source, s.records)
            }
        })
        .collect();
    trf!("Records read: {list}.", list = if list.is_empty() { fmt::UNKNOWN.to_owned() } else { list.join(" · ") })
}

/// The runs FORJEN keeps apart: a gate's check that runs under `forjen run` is in both counts.
fn apart(r: &FlowReport, cx: &App) -> Div {
    let t = &r.totals;
    v_flex()
        .gap_2()
        .child(
            ui::figures(cx).child(ui::stat(tr("Supervised runs"), fmt::count(u64::from(t.supervised)), took(t.supervised, t.supervised_seconds), Tone::Muted, cx))
                .child(ui::stat(tr("CI runs"), fmt::count(u64::from(t.ci)), took(t.ci, t.ci_seconds), Tone::Muted, cx)),
        )
        .child(ui::muted(
            tr("The runs FORJEN supervised and the ones CI reported may be the same as the checks above: nothing on record joins them, so they are not added."),
            cx,
        ))
}

/// What runs took, summed; no run took nothing rather than "0 ms".
fn took(runs: u32, seconds: f64) -> String {
    if runs == 0 { tr("none in the window").to_owned() } else { trf!("{time} summed", time = fmt::seconds(seconds)) }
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
                .child(ui::body(format!("{repo} · {what}"), cx).w(px(320.)).truncate())
                .when(!v.slot.is_empty(), |this| this.child(ui::pill(v.tier.clone(), Tone::Muted, cx)))
                .child(ui::pill(v.source.clone(), Tone::Info, cx))
                .child(ui::muted(
                    trf!(
                        "{runs}× · {time} · usual {usual} · slow runs {slow} · {cached} reused · {failed} failed",
                        runs = v.executions,
                        time = fmt::seconds(v.seconds),
                        usual = fmt::seconds(v.p50),
                        slow = fmt::seconds(v.p95),
                        cached = v.cached,
                        failed = v.failed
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
                .items_start()
                .child(ui::title(format!("{}{change} · {}", r.repo, r.slot), cx))
                .child(ui::pill(basis, if proven { Tone::Good } else { Tone::Warn }, cx))
                .child(div().flex_1())
                .child(ui::muted(format!("{}× · {}", r.executions, fmt::seconds(r.seconds)), cx)),
        )
        .child(ui::body(trf!("Next: {next}", next = r.next_step), cx))
}

fn change(i: usize, c: &ChangeTrace, cx: &App) -> impl IntoElement {
    let chain = delivery::chain(c);
    let tone = |state: &str| if state == "known" { Tone::Good } else { Tone::Muted };
    ui::card(SharedString::from(format!("change-{i}")), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_start()
                .child(ui::title(c.change.clone(), cx))
                .when(!c.phase.is_empty(), |this| this.child(ui::pill(c.phase.clone(), Tone::Muted, cx)))
                .child(div().flex_1())
                .child(ui::muted(
                    trf!(
                        "{gates} checks · {time} in checks · tests {tests} · {span} from first to last",
                        gates = c.gates,
                        time = fmt::seconds(c.gate_seconds),
                        tests = fmt::seconds(c.test_seconds),
                        span = fmt::seconds(c.span_seconds)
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
                    tr("agent sessions not joined").to_owned()
                } else {
                    trf!(
                        "{sessions} · {tokens} tokens",
                        sessions = trn(c.sessions as usize, "{n} agent session", "{n} agent sessions"),
                        tokens = fmt::count(c.tokens)
                    )
                };
                let runs = if c.runs == 0 && !joined("ci") { tr("runs not joined").to_owned() } else { trn(c.runs as usize, "{n} run", "{n} runs") };
                format!("{} · {} · {sessions} · {runs}", c.repos.join(", "), trn(c.tasks.len(), "{n} task", "{n} tasks"))
            },
            cx,
        ))
        .child(h_flex().gap_1().flex_wrap().items_center().children(c.links.iter().enumerate().map(|(i, l)| {
            h_flex().gap_1().items_center().when(i > 0, |this| this.child(ui::caption("→", cx))).child(ui::pill(l.step.clone(), tone(&l.state), cx))
        })))
        .children(c.tasks.iter().map(|t| {
            ui::kv(
                format!("{} · {}", t.id, t.repo),
                trf!(
                    "{agent} {model} · {status} · {attempts} · {gates}, {red} failed · {time}",
                    agent = t.agent,
                    model = t.model,
                    status = t.status,
                    attempts = trn(t.attempts as usize, "{n} attempt", "{n} attempts"),
                    gates = trn(t.gates as usize, "{n} check", "{n} checks"),
                    red = t.red_gates,
                    time = fmt::seconds(t.gate_seconds)
                ),
                cx,
            )
        }))
        .child(ui::muted(
            match chain.gap {
                Some(l) => trf!(
                    "Known through {known} of {total} links; {step}: {detail}",
                    known = chain.known,
                    total = chain.total,
                    step = l.step,
                    detail = l.detail
                ),
                None => trf!("Every link known ({n}).", n = chain.total),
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
            let step = if s.step == "commit" { tr("starting commit") } else { s.step.as_str() };
            h_flex().gap_1().items_center().when(i > 0, |this| this.child(ui::caption("→", cx))).child(ui::pill(
                format!("{step} {}/{}", s.known, s.traced),
                tone,
                cx,
            ))
        })))
        .child(ui::caption(trf!("Each step: in how many of the {n} changes traced a record joins it.", n = r.changes.len()), cx))
        .children(gaps.into_iter().map(|s| {
            ui::kv(
                trf!("{step}: not joined in {n}", step = s.step, n = s.traced - s.known),
                s.why_not.clone().unwrap_or_else(|| fmt::UNKNOWN.to_owned()),
                cx,
            )
        }))
}

fn scenario(s: &Scenario, cx: &App) -> impl IntoElement {
    ui::card(SharedString::from(format!("scenario-{}-{}", s.repo, s.changes)), cx)
        .gap_1()
        .child(ui::strong(
            trf!(
                "{n} changes at once in {repo} (from the usual times of {sample})",
                n = s.changes,
                repo = s.repo,
                sample = trn(s.sample as usize, "{n} change", "{n} changes")
            ),
            cx,
        ))
        .child(ui::kv(tr("As recorded"), fmt::seconds(s.recorded_seconds), cx))
        .child(ui::kv(tr("Certifying the integrated candidate once"), fmt::seconds(s.candidate_seconds), cx))
        .child(ui::kv(tr("The same, if the candidate fails once"), fmt::seconds(s.candidate_with_failure_seconds), cx))
        .children(s.conditions.iter().map(|c| ui::caption(trf!("Holds only if: {condition}", condition = c), cx)))
}
