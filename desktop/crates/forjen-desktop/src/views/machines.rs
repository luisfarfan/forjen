//! Machines: every host this queue reaches, as its own FORJEN reports it. Pause and resume go through
//! `engine operate`, after confirmation.

use std::time::SystemTime;

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::snapshot::Snapshot;
use forjen_desktop_core::ops::plan_for_queue;
use forjen_desktop_core::request::{Action, Machine};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions::OpenRun;
use crate::hub::{Hub, kind_of};
use crate::ui::{self, Tone};

fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_5()
        .p_6()
        .child(ui::header("Machines", "Capacity, memory, disk and work of each host, read from its own FORJEN. Add hosts in Settings.", cx))
        .children(hub.machines().into_iter().map(|m| machine(entity, hub, &m, cx)))
        .when(hub.settings.remotes.is_empty(), |this| {
            this.child(ui::pending(
                "Only this machine",
                "Name the remotes this queue declares under [engine.remotes.NAME] (for example legion, ci-vm) in Settings to see them here.",
                cx,
            ))
        })
}

fn machine(entity: &Entity<Hub>, hub: &Hub, m: &Machine, cx: &App) -> Div {
    let source = hub.snapshots.get(m).cloned().unwrap_or_default();
    let max_age = forjen_desktop_core::cadence::max_age(kind_of(m));
    let title = match source.value() {
        Some(s) if !s.host.id.is_empty() => format!("{} · {}", m.name(), s.host.id),
        _ => m.name().to_owned(),
    };
    ui::card(cx)
        .gap_4()
        .child(
            h_flex().justify_between().items_center().child(div().text_lg().font_semibold().child(title)).child(ui::freshness(&source, max_age, cx)),
        )
        .child(ui::source(&source, cx, |s| body(entity, m, s, cx).into_any_element()))
}

fn body(entity: &Entity<Hub>, m: &Machine, s: &Snapshot, cx: &App) -> Div {
    let h = &s.host;
    let c = &s.capacity;
    let paused = s.is_paused(now());
    let (hub_pause, hub_resume, mp, mr) = (entity.clone(), entity.clone(), m.clone(), m.clone());
    let pause =
        Button::new(SharedString::from(format!("pause-{}", m.name()))).small().outline().icon(IconName::Pause).label("Pause 30 min").on_click(
            move |_, window, cx| {
                if let Ok(plan) = plan_for_queue(&mp, Action::Pause, Some(30)) {
                    crate::confirm::ask(&hub_pause, plan, window, cx);
                }
            },
        );
    let resume = Button::new(SharedString::from(format!("resume-{}", m.name()))).small().primary().icon(IconName::Play).label("Resume").on_click(
        move |_, window, cx| {
            if let Ok(plan) = plan_for_queue(&mr, Action::Resume, None) {
                crate::confirm::ask(&hub_resume, plan, window, cx);
            }
        },
    );
    v_flex()
        .gap_4()
        .when(!s.ledger, |this| this.child(ui::muted("FORJEN has never run work here: there is no history yet. Nothing is wrong.", cx)))
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat(
                    "Cores · load",
                    format!("{} · {}", h.cores, h.load1.map_or(fmt::UNKNOWN.into(), |l| format!("{l:.1}"))),
                    h.platform.clone(),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    "Memory available",
                    fmt::opt_megabytes(h.available_mb),
                    format!("of {}", fmt::opt_megabytes(h.total_mb)),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    "Swap used",
                    fmt::opt_megabytes(h.swap_used_mb),
                    if h.pressure.is_some_and(|p| p > 0.0) { "under pressure" } else { "no critical pressure" },
                    if h.pressure.is_some_and(|p| p > 0.0) { Tone::Bad } else { Tone::Muted },
                    cx,
                ))
                .child(ui::stat(
                    "Disk free",
                    fmt::opt_megabytes(h.disk_free_mb),
                    format!("{} promised to runs", fmt::megabytes(c.disk_promised_mb)),
                    Tone::Muted,
                    cx,
                )),
        )
        .child(ui::meter(h.memory_used_share(), cx))
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(ui::section("Capacity", cx))
                        .child(ui::kv("Heavy slots", format!("{}/{}", c.slots_used, c.slots_total), cx))
                        .child(ui::kv("Interactive", format!("{}/{}", c.interactive_used, c.interactive_total), cx))
                        .child(ui::kv("Reserved memory", fmt::megabytes(c.reserved_mb), cx))
                        .child(ui::kv("Held by resources", fmt::megabytes(c.resources_mb), cx))
                        .child(ui::kv("Another engine holds", fmt::megabytes(c.peers_mb), cx))
                        .child(ui::kv("Queue", format!("{} ({})", s.queue.scope, s.role), cx)),
                )
                .child(v_flex().flex_1().gap_1().child(ui::section("What each profile gets now", cx)).children(c.admits.iter().map(
                    |(profile, a)| {
                        ui::kv(
                            profile.clone(),
                            {
                                let workers = if a.workers == 1 { "1 worker".to_owned() } else { format!("{} workers", a.workers) };
                                if a.reason.is_empty() { workers } else { format!("{workers} · {}", a.reason) }
                            },
                            cx,
                        )
                    },
                ))),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::section("Queue", cx))
                .child(div().flex_1())
                .when(paused, |this| this.child(ui::pill("paused", Tone::Warn, cx)).child(resume))
                .when(!paused, |this| this.child(pause)),
        )
        .child(active(m, s, cx))
        .when(!s.resources.is_empty(), |this| {
            this.child(ui::section("Resources held", cx)).children(s.resources.iter().map(|r| {
                let used = r.used.memory_mb.map(|u| format!(" · using {}", fmt::megabytes(u))).unwrap_or_default();
                ui::kv(
                    format!("{} {}", r.kind, r.name),
                    format!("{} mem · {} disk{used}", fmt::megabytes(r.memory_mb), fmt::megabytes(r.disk_mb)),
                    cx,
                )
            }))
        })
        .when(!s.queue.foreign.is_empty(), |this| {
            this.child(ui::pill(format!("{} run(s) of another FORJEN queue here", s.queue.foreign.len()), Tone::Warn, cx))
        })
        .when(!s.operations.is_empty(), |this| {
            this.child(ui::section("Last operations", cx)).children(s.operations.iter().rev().take(5).map(|o| {
                let who = if o.actor.is_empty() { String::new() } else { format!(" by {}", o.actor) };
                ui::kv(format!("{} {}{who}", o.action, fmt::short_id(&o.target)), format!("{} {}", o.state, o.code), cx)
            }))
        })
        .children(ui::unknowns(&h.unknown, cx))
}

fn active(m: &Machine, s: &Snapshot, cx: &App) -> AnyElement {
    if s.active.is_empty() {
        return ui::muted("Nothing running or waiting.", cx).into_any_element();
    }
    v_flex()
        .gap_1()
        .children(s.active.iter().map(|r| {
            let action = OpenRun { machine: m.name().to_owned(), id: r.id.clone() };
            h_flex()
                .id(SharedString::from(format!("active-{}", r.id)))
                .gap_3()
                .px_2()
                .py_1()
                .rounded(cx.theme().radius)
                .cursor_pointer()
                .hover(|st| st.bg(cx.theme().list_hover))
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
                .child(ui::run_state(r, cx))
                .child(div().text_sm().flex_1().child(format!("{} · {}", r.label, r.code.repo)))
                .child(ui::muted(format!("{} · {}", r.requester_text(), fmt::seconds(r.run_seconds.max(r.queue_seconds))), cx))
        }))
        .into_any_element()
}
