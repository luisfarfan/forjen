//! Overview: how the engineering is, what needs a person and why, where verification time goes, what is
//! proven or blocked, and what the improvements tried led to. Every block names the document it comes
//! from and opens the screen with its detail. Nothing is scored; a document not read says so, never 0.

use std::time::SystemTime;

use forjen_desktop_core::brief;
use forjen_desktop_core::fmt;
use forjen_desktop_core::org;
use forjen_desktop_core::overview::{self, Alert, Level, Target};
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::source::Source;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Icon, IconName, Text};

use crate::actions::{Module, Navigate, OpenRun};
use crate::hub::Hub;
use crate::ui::{self, Tone};

fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn render(hub: &Hub, cx: &App) -> impl IntoElement {
    let machines: Vec<(String, &_)> = hub.machines().into_iter().filter_map(|m| hub.snapshots.get(&m).map(|s| (m.name().to_owned(), s))).collect();
    let local = hub.histories.get(&Machine::Local).filter(|h| h.load.value().is_some()).map(|h| &h.history);
    let o = overview::assess(&machines, local, now());
    let org = hub.org.name();
    let mut alerts = o.alerts.clone();
    if let Some(name) = &org {
        if let Some(status) = hub.org.docs.status.value() {
            alerts.extend(brief::harness_alerts(name, status));
        }
        if let Some(set) = hub.certification.set.value().filter(|s| s.org.as_ref() == Some(name)) {
            alerts.extend(brief::certification_alert(name, set));
        }
    }
    alerts.sort_by_key(|a| std::cmp::Reverse(a.level));
    let level = alerts.iter().map(|a| a.level).chain(std::iter::once(o.level)).max().unwrap_or(Level::Unknown);
    let subtitle = match &org {
        Some(name) => format!("{name}, as FORJEN sees it from this machine."),
        None => "This machine, as FORJEN sees it. Choose an organization above to see its repositories, certification and improvements.".to_owned(),
    };
    let facts = brief::Facts {
        org: org.as_deref(),
        status: hub.org.docs.status.value(),
        certification: hub.certification.set.value().filter(|s| s.org == org),
        day: o.day.as_ref(),
        bottlenecks: hub.org.docs.bottlenecks.value(),
        experiments: hub.org.docs.experiments.value(),
    };
    // What the alerts above already say is not said again here.
    let summary: Vec<_> =
        brief::summary(&facts).into_iter().filter(|(l, _)| alerts.is_empty() || !matches!(l, Level::Attention | Level::Critical)).collect();
    ui::screen(cx)
        .child(ui::opening(subtitle, [ui::status(ui::level_text(level), ui::level_tone(level), cx).into_any_element()], cx))
        .child(v_flex().gap_3().child(ui::section("What needs attention, and why", cx)).child(attention(&alerts, cx)))
        .child(v_flex().gap_3().child(ui::section("In short", cx)).child(in_short(&summary, summary_pending(hub), cx)))
        // The machine's runs, whatever organization is chosen; a floor, said once, when the history read
        // ends inside the day.
        .child(
            v_flex()
                .gap_3()
                .child(v_flex().child(ui::section("Last 24 hours on this machine", cx)).child(ui::caption(
                    match o.day.as_ref() {
                        Some(d) if !d.complete => "Every organization. At least: the history read ends inside the day.",
                        _ => "Every organization.",
                    },
                    cx,
                )))
                .child(day_stats(o.day.as_ref(), cx)),
        )
        .child(
            h_flex()
                .gap_4()
                .items_stretch()
                .flex_wrap()
                .child(block("Proven or blocked", "forjen certified, per repository", Module::Certification, certified(hub, cx), cx))
                .child(block("Where verification time goes", "forjen lab bottlenecks", Module::Bottlenecks, time_goes(hub, cx), cx)),
        )
        .child(
            h_flex()
                .gap_4()
                .items_stretch()
                .flex_wrap()
                .child(block("What improvements produced", "forjen lab experiments", Module::Experiments, improvements(hub, cx), cx))
                .child(block("Machines", "forjen engine snapshot", Module::Machines, machines_block(&o.machines, cx), cx)),
        )
        .child(opportunities(hub, cx))
        .child(how_to_read(cx))
}

/// Whether a document the summary is built from is still on its way.
fn summary_pending(hub: &Hub) -> bool {
    let d = &hub.org.docs;
    let history = hub.histories.get(&forjen_desktop_core::request::Machine::Local).is_none_or(|h| h.load.is_loading());
    history || d.status.is_loading() || d.bottlenecks.is_loading() || d.experiments.is_loading() || hub.certification.set.is_loading()
}

/// The Overview in plain sentences, before any figure: what FORJEN's documents say, one line each.
fn in_short(lines: &[(Level, String)], reading: bool, cx: &App) -> AnyElement {
    if lines.is_empty() {
        let said = if reading {
            "Reading what FORJEN knows…"
        } else {
            "Nothing to sum up: no run in the last 24 hours on this machine, and no organization's documents read."
        };
        return ui::muted(said, cx).into_any_element();
    }
    ui::card("overview-in-short", cx)
        .gap_2()
        .children(lines.iter().map(|(level, text)| {
            let icon = match level {
                Level::Ok => IconName::CircleCheck,
                Level::Attention | Level::Critical => IconName::TriangleAlert,
                Level::Unknown => IconName::Info,
            };
            let color = ui::level_tone(*level).status().colors(cx).base;
            h_flex()
                .gap_2()
                .items_start()
                .child(Icon::new(icon).size(14.).color(color))
                .child(div().flex_1().min_w_0().whitespace_normal().child(Text::body(text.clone())))
        }))
        .into_any_element()
}

/// The words every screen uses, once, in plain language.
fn how_to_read(cx: &App) -> impl IntoElement {
    const WORDS: [(&str, &str); 7] = [
        ("Pass", "FORJEN ran the repository's full verification on exactly this code and it passed. Recorded, with the commit."),
        ("FAIL", "It ran and something got worse or a check failed. The finding names what to fix."),
        ("Blocked", "FORJEN could not judge it (a tool missing, a folder it cannot read). The reason is shown; it is not a pass."),
        ("Not on record", "No full verification of this exact code was recorded on this machine yet. Not a failure: `forjen verify` records one."),
        ("—  (unknown)", "FORJEN has no data for it. Never shown as 0."),
        ("≥  (at least)", "Only the newest runs are loaded, so the count can be higher. Runs › Load older reads further back."),
        ("Observed", "A run FORJEN saw but did not supervise (for example, one CI started): counted apart, its time is not measured."),
    ];
    ui::card("overview-words", cx).gap_2().child(ui::strong("How to read these screens", cx)).children(WORDS.iter().map(|(word, meaning)| {
        h_flex().gap_3().items_start().child(div().w(px(130.)).flex_shrink_0().child(ui::strong(*word, cx))).child(ui::muted(*meaning, cx))
    }))
}

/// A block of the overview: its question, where it comes from, what it says, and the way to its detail.
fn block(title: &'static str, from: &'static str, detail: Module, body: AnyElement, cx: &App) -> impl IntoElement {
    ui::card(SharedString::from(format!("overview-{title}")), cx)
        .flex_1()
        .min_w(px(360.))
        .gap_3()
        .child(
            h_flex().justify_between().items_center().child(ui::card_title(title, cx)).child(
                Button::new(SharedString::from(format!("overview-open-{title}")), format!("Open {}", detail.title()))
                    .small()
                    .ghost()
                    .trailing_icon(IconName::ChevronRight)
                    .on_click(move |_, window, cx| window.dispatch_action(Box::new(Navigate(detail)), cx)),
            ),
        )
        .child(body)
        .child(div().flex_1())
        .child(ui::caption(format!("From `{from}`"), cx))
}

/// A block being read: a still line, not a spinner. Several blocks read at once for seconds (a harness's
/// status), and an animation redraws the window on every frame for as long as it runs.
fn reading(cx: &App) -> Div {
    ui::h_row(cx).child(ui::muted("Reading…", cx))
}

/// A block whose document is not read: why, and nothing else (never a zero).
fn not_read<T>(source: &Source<T>, unread: &str, cx: &App) -> Option<AnyElement> {
    match source {
        Source::Ready(_) | Source::Stale { .. } => None,
        Source::Loading => Some(reading(cx).into_any_element()),
        Source::Failed(p) => Some(ui::problem(p, cx).into_any_element()),
        Source::Idle => Some(ui::muted(unread.to_owned(), cx).into_any_element()),
    }
}

fn certified(hub: &Hub, cx: &App) -> AnyElement {
    if hub.certification.want {
        return reading(cx).child(ui::muted("listing the harness's repositories first", cx)).into_any_element();
    }
    if let Some(e) = not_read(&hub.certification.set, "Not read yet: open Certification.", cx) {
        return e;
    }
    let Some(set) = hub.certification.set.value().filter(|s| s.org == hub.org.name()) else { return reading(cx).into_any_element() };
    let t = set.tally();
    let scope = if set.org.is_some() { "repositories of the harness" } else { "projects of this machine" };
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(ui::pill(format!("{} passed", t.proven), if t.proven > 0 { Tone::Good } else { Tone::Muted }, cx))
                .child(ui::pill(format!("{} not on record", t.not_on_record), Tone::Muted, cx))
                .child(ui::pill(format!("{} blocked", t.not_judged), if t.not_judged > 0 { Tone::Warn } else { Tone::Muted }, cx)),
        )
        .child(ui::caption(
            format!("Of {} {scope}, at HEAD's exact tree. Not on record is the absence of a full pass, not a failure.", set.repos.len()),
            cx,
        ))
        .into_any_element()
}

fn time_goes(hub: &Hub, cx: &App) -> AnyElement {
    if hub.org.selected.is_none() {
        return ui::muted("Bottlenecks are read for an organization: choose one above.", cx).into_any_element();
    }
    let docs = &hub.org.docs;
    if let Some(e) = not_read(&docs.bottlenecks, "Not read yet: open Bottlenecks.", cx) {
        return e;
    }
    let Some(r) = docs.bottlenecks.value() else { return reading(cx).into_any_element() };
    if r.bottlenecks.is_empty() {
        return ui::muted(format!("No bottleneck in {} runs read.", r.runs), cx).into_any_element();
    }
    let kinds = brief::hours_by_kind(r);
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .children(kinds.iter().map(|(kind, hours, n)| ui::pill(format!("{kind}: {} in {n}", fmt::seconds(hours * 3600.0)), Tone::Muted, cx))),
        )
        // A check can be slow and failing at once, and its runs overlap: the kinds are not added.
        .child(ui::caption("Hours by kind overlap: one check can be slow and failing at once. Do not add them.", cx))
        .children(r.bottlenecks.iter().take(3).map(|b| {
            let what = if b.check.is_empty() { b.repo.clone() } else { format!("{} · {}", b.repo, b.check) };
            h_flex().gap_2().items_start().child(ui::pill(b.kind.clone(), Tone::Warn, cx)).child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(ui::strong(what, cx).truncate())
                    .child(ui::caption(format!("{} over {} runs · confidence {}", fmt::seconds(b.hours * 3600.0), b.runs, b.confidence), cx)),
            )
        }))
        .child(ui::caption(
            format!("Ranked by FORJEN from {} runs. A slow check can also fail, so the hours of each kind are not added together.", r.runs),
            cx,
        ))
        .into_any_element()
}

fn improvements(hub: &Hub, cx: &App) -> AnyElement {
    if hub.org.selected.is_none() {
        return ui::muted("Experiments are an organization's: choose one above.", cx).into_any_element();
    }
    if hub.org.experiments_dir().is_none() {
        return ui::muted("No experiments folder for this organization: choose one in Experiments.", cx).into_any_element();
    }
    let docs = &hub.org.docs;
    if let Some(e) = not_read(&docs.experiments, "Not read yet: open Experiments.", cx) {
        return e;
    }
    let Some(list) = docs.experiments.value() else { return reading(cx).into_any_element() };
    let o = brief::outcomes(list);
    if o.total() == 0 {
        return ui::muted(
            "No experiment written down yet. Observe → investigate → experiment → certify → adopt → measure again: Evolution explains the loop.",
            cx,
        )
        .into_any_element();
    }
    let count = |label: &str, n: usize, tone: Tone| ui::pill(format!("{n} {label}"), if n > 0 { tone } else { Tone::Muted }, cx);
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(count("adopted", o.adopted, Tone::Good))
                .child(count("running", o.running, Tone::Info))
                .child(count("proposed", o.proposed, Tone::Info))
                .child(count("rejected", o.rejected, Tone::Muted))
                .child(count("rolled back", o.rolled_back, Tone::Warn))
                .child(count("without a record", o.unrecorded, Tone::Muted)),
        )
        .children(list.experiments.iter().take(3).map(|e| {
            let status = e.record.as_ref().map_or("no record", |r| r.status.as_str());
            let after = e.after.as_ref().map_or_else(String::new, |a| format!(" · after adoption: {}", org::verdict_text(&a.verdict)));
            h_flex()
                .gap_2()
                .child(ui::pill(status.to_owned(), Tone::Muted, cx))
                .child(ui::muted(format!("{}: {}{after}", e.result.name(), org::verdict_text(&e.result.verdict)), cx).truncate())
        }))
        .child(ui::caption(format!("{} measured after adoption. A verdict compares runs; it is not a cause.", o.measured_after), cx))
        .into_any_element()
}

fn attention(list: &[Alert], cx: &App) -> AnyElement {
    if list.is_empty() {
        return ui::card("overview-calm", cx)
            .child(ui::empty(
                IconName::CircleCheck,
                "Nothing needs attention",
                "No pressure, pause, orphan, pending cleanup, machine failure, harness drift, conflict or blocked certification in what was read.",
                cx,
            ))
            .into_any_element();
    }
    let t = cx.prism().tokens();
    // One list, not a banner each: five alarms at once are none.
    ui::card("overview-attention", cx)
        .padding(t.spacing.xs)
        .gap_0()
        .children(list.iter().enumerate().map(|(i, a)| {
            let color = ui::level_tone(a.level).status().colors(cx).base;
            let target = a.target.clone();
            // Where a click goes, said: every alert ends in what to do next.
            let action = match &a.target {
                Target::Run { .. } => "Open the run",
                Target::Machine(_) => "Open Machines",
                Target::Executions => "Open Runs, every organization",
                Target::Harness => "Open Harness",
                Target::Certification => "Open Certification",
            };
            h_flex()
                .id(("alert", i))
                .role(Role::Link)
                .aria_label(format!("{}. {action}", a.title))
                .gap_3()
                .p(px(t.spacing.sm))
                .items_start()
                .rounded(ui::radius(cx))
                .cursor_pointer()
                .hover(|s| s.bg(ui::hover_fill(cx)))
                .on_click(move |_, window, cx| match &target {
                    Target::Run { machine, id } => window.dispatch_action(Box::new(OpenRun { machine: machine.clone(), id: id.clone() }), cx),
                    Target::Machine(_) => window.dispatch_action(Box::new(Navigate(Module::Machines)), cx),
                    // The alert counts the machine's runs: Runs opens on the same scope.
                    Target::Executions => window.dispatch_action(Box::new(crate::actions::OpenAllRuns), cx),
                    Target::Harness => window.dispatch_action(Box::new(Navigate(Module::Organization)), cx),
                    Target::Certification => window.dispatch_action(Box::new(Navigate(Module::Certification)), cx),
                })
                .child(Icon::new(if a.level == Level::Critical { IconName::CircleX } else { IconName::TriangleAlert }).size(16.).color(color))
                .child(
                    v_flex()
                        .gap_0p5()
                        .flex_1()
                        .min_w_0()
                        .child(ui::strong(a.title.clone(), cx))
                        .child(ui::caption(format!("{} · {}", a.machine, a.detail), cx)),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_shrink_0()
                        .items_center()
                        .self_center()
                        .child(ui::caption(action, cx))
                        .child(Icon::new(IconName::ChevronRight).size(14.).tone(prism_ui::prelude::Tone::Tertiary)),
                )
        }))
        .into_any_element()
}

fn day_stats(day: Option<&overview::Day>, cx: &App) -> impl IntoElement {
    let Some(d) = day else {
        return div().child(ui::muted("The history of this machine has not been read yet: no count is shown until it is.", cx));
    };
    let finished = d.passed + d.failed + d.stopped;
    // A reading that ends inside the window gives a floor, never a total: the section's title says so once.
    let n = |v: usize| v.to_string();
    let rate = (finished > 0).then(|| d.passed as f64 / finished as f64);
    div().child(
        ui::figures(cx)
            .child(ui::stat("Runs", n(d.total), format!("{} only observed", d.observed), Tone::Muted, cx))
            .child(ui::stat("Passed", n(d.passed), format!("{} of finished runs", fmt::share(rate)), Tone::Good, cx))
            .child(ui::stat("Failed: the code", n(d.failed), "a check or a test failed", if d.failed > 0 { Tone::Bad } else { Tone::Muted }, cx))
            .child(ui::stat(
                "Failed: the machine",
                n(d.machine_failures),
                format!("infrastructure, not the code ({} out of memory)", d.oom),
                if d.machine_failures > 0 { Tone::Warn } else { Tone::Muted },
                cx,
            ))
            .child(ui::stat("Proof reused", n(d.reused), format!("already proven on the same code; {} not run", d.not_run), Tone::Muted, cx)),
    )
}

fn machines_block(list: &[overview::MachineHealth], cx: &App) -> AnyElement {
    let count = |v: Option<usize>| v.map_or_else(|| fmt::UNKNOWN.to_owned(), |n| n.to_string());
    v_flex()
        .gap_2()
        .children(list.iter().map(|m| {
            let slots = m.slots.map_or_else(|| fmt::UNKNOWN.to_owned(), |(u, t)| format!("{u}/{t}"));
            v_flex()
                .gap_1()
                .child(h_flex().justify_between().child(div().font_semibold().child(m.name.clone())).child(ui::status(
                    ui::level_text(m.level),
                    ui::level_tone(m.level),
                    cx,
                )))
                .child(ui::caption(
                    format!(
                        "running {} · waiting {} · heavy slots {slots} · memory {}",
                        count(m.running),
                        count(m.waiting),
                        fmt::share(m.memory_used)
                    ),
                    cx,
                ))
                .child(ui::meter(SharedString::from(format!("overview-memory-{}", m.name)), m.memory_used, None, cx))
                .when(m.paused == Some(true), |this| this.child(ui::pill("queue paused", Tone::Warn, cx)))
        }))
        .into_any_element()
}

fn opportunities(hub: &Hub, cx: &App) -> AnyElement {
    let Some(report) = hub.lab.report.value() else {
        return v_flex()
            .gap_3()
            .child(ui::section("What the agents' work says", cx))
            .child(match hub.lab.report.problem() {
                Some(p) => ui::problem(p, cx).into_any_element(),
                None => ui::muted("Reading what the agents' sessions say…", cx).into_any_element(),
            })
            .into_any_element();
    };
    let mut insights = report.insights.clone();
    insights.sort_by(|a, b| b.measure.total_cmp(&a.measure));
    v_flex()
        .gap_3()
        .child(ui::section("What the agents' work says", cx))
        .children(insights.iter().take(5).map(|i| crate::views::lab::insight_row(i, cx)))
        .into_any_element()
}
