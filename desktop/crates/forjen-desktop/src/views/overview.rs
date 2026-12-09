//! Overview: is everything all right, and if not, what. Judged only from what FORJEN reported.

use std::time::SystemTime;

use forjen_desktop_core::fmt;
use forjen_desktop_core::overview::{self, Level, Target};
use forjen_desktop_core::request::Machine;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Icon, IconName, ToHsla as _};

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
    let tone = ui::level_tone(o.level);
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .items_end()
                .child(ui::header("Overview", "The machines, the queue and the last day of work, as FORJEN reports them.", cx))
                .child(ui::pill(ui::level_text(o.level), tone, cx).solid()),
        )
        .child(day_stats(o.day.as_ref(), cx))
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(v_flex().flex_1().min_w_0().gap_3().child(ui::section("Alerts", cx)).child(alerts(&o.alerts, cx)))
                .child(
                    v_flex()
                        .w(px(380.))
                        .flex_shrink_0()
                        .gap_3()
                        .child(ui::section("Machines", cx))
                        .children(o.machines.iter().map(|m| machine_card(m, cx))),
                ),
        )
        .child(opportunities(hub, cx))
}

fn day_stats(day: Option<&overview::Day>, cx: &App) -> impl IntoElement {
    let Some(d) = day else {
        return h_flex().child(ui::muted("The history of this machine has not been read yet: no count is shown until it is.", cx));
    };
    let finished = d.passed + d.failed + d.stopped;
    // A reading that ends inside the window gives a floor, never a total.
    let n = |v: usize| if d.complete { v.to_string() } else { format!("≥ {v}") };
    let rate = (finished > 0).then(|| d.passed as f64 / finished as f64);
    h_flex()
        .gap_3()
        .flex_wrap()
        .child(ui::stat(
            "Runs, last 24 h",
            n(d.total),
            if d.complete {
                format!("{} observed, not measured", d.observed)
            } else {
                "the history read ends inside the day: load older runs in Executions".to_owned()
            },
            Tone::Muted,
            cx,
        ))
        .child(ui::stat("Passed", n(d.passed), format!("{} of finished runs", fmt::share(rate)), Tone::Good, cx))
        .child(ui::stat("Failed (the change)", n(d.failed), "class code or test", if d.failed > 0 { Tone::Bad } else { Tone::Muted }, cx))
        .child(ui::stat(
            "Machine failures",
            n(d.machine_failures),
            format!("{} killed for memory", d.oom),
            if d.machine_failures > 0 { Tone::Warn } else { Tone::Muted },
            cx,
        ))
        .child(ui::stat("Reused proof", n(d.reused), format!("{} did not run", d.not_run), Tone::Muted, cx))
}

fn alerts(list: &[overview::Alert], cx: &App) -> AnyElement {
    if list.is_empty() {
        return ui::card("overview-1", cx)
            .child(ui::empty(
                IconName::CircleCheck,
                "Nothing needs attention",
                "No pressure, pause, orphan, pending cleanup or machine failure in what was read.",
                cx,
            ))
            .into_any_element();
    }
    v_flex()
        .gap_2()
        .children(list.iter().enumerate().map(|(i, a)| {
            let status = ui::level_tone(a.level).status().colors(cx);
            let (color, fill) = (status.base, status.subtle.hsla());
            let target = a.target.clone();
            h_flex()
                .id(("alert", i))
                .gap_3()
                .p_3()
                .items_start()
                .rounded(ui::radius(cx))
                .border_1()
                .border_color(color.hsla().opacity(0.35))
                .bg(fill)
                .cursor_pointer()
                .hover(move |s| s.bg(fill.opacity(0.7)))
                .on_click(move |_, window, cx| match &target {
                    Target::Run { machine, id } => window.dispatch_action(Box::new(OpenRun { machine: machine.clone(), id: id.clone() }), cx),
                    Target::Machine(_) => window.dispatch_action(Box::new(Navigate(Module::Machines)), cx),
                    Target::Executions => window.dispatch_action(Box::new(Navigate(Module::Executions)), cx),
                })
                .child(Icon::new(if a.level == Level::Critical { IconName::CircleX } else { IconName::TriangleAlert }).size(16.).color(color))
                .child(
                    v_flex()
                        .gap_0p5()
                        .flex_1()
                        .child(h_flex().gap_2().child(ui::strong_child(cx).child(a.title.clone())).child(ui::pill(
                            a.machine.clone(),
                            Tone::Muted,
                            cx,
                        )))
                        .child(ui::muted(a.detail.clone(), cx)),
                )
        }))
        .into_any_element()
}

fn machine_card(m: &overview::MachineHealth, cx: &App) -> impl IntoElement {
    let count = |v: Option<usize>| v.map_or_else(|| fmt::UNKNOWN.to_owned(), |n| n.to_string());
    let slots = m.slots.map_or_else(|| fmt::UNKNOWN.to_owned(), |(u, t)| format!("{u}/{t}"));
    ui::card(SharedString::from(format!("overview-machine-{}", m.name)), cx)
        .gap_2()
        .child(h_flex().justify_between().child(div().font_semibold().child(m.name.clone())).child(ui::status(
            ui::level_text(m.level),
            ui::level_tone(m.level),
            cx,
        )))
        .child(ui::kv("Running · waiting", format!("{} · {}", count(m.running), count(m.waiting)), cx))
        .child(ui::kv("Heavy slots", slots, cx))
        .child(ui::kv("Memory in use", fmt::share(m.memory_used), cx))
        .child(ui::meter(SharedString::from(format!("overview-memory-{}", m.name)), m.memory_used, None, cx))
        .when(m.paused == Some(true), |this| this.child(ui::pill("queue paused", Tone::Warn, cx)))
}

fn opportunities(hub: &Hub, cx: &App) -> AnyElement {
    let Some(report) = hub.lab.report.value() else {
        let body = if hub.caps.value().is_some_and(|c| c.lab()) {
            "Open Agents to read the improvement lab's report; its findings appear here."
        } else {
            "The improvement lab (FORJEN 0.4.0) finds where time is lost. The installed FORJEN does not offer it yet."
        };
        return v_flex()
            .gap_3()
            .child(ui::section("Opportunities", cx))
            .child(ui::pending("Opportunities for improvement", body, cx))
            .into_any_element();
    };
    let mut insights = report.insights.clone();
    insights.sort_by(|a, b| b.measure.total_cmp(&a.measure));
    v_flex()
        .gap_3()
        .child(ui::section("Opportunities", cx))
        .children(insights.iter().take(5).map(|i| crate::views::lab::insight_row(i, cx)))
        .into_any_element()
}
