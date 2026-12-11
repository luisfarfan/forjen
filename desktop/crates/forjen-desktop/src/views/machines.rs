//! Machines: every host this queue reaches, as its own FORJEN reports it. Pause and resume go through
//! `engine operate`, after confirmation.

use std::time::SystemTime;

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::snapshot::Snapshot;
use forjen_desktop_core::ops::plan_for_queue;
use forjen_desktop_core::request::{Action, Machine};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, Card, IconName};

use crate::actions::OpenRun;
use crate::hub::{Hub, kind_of};
use crate::ui::{self, Tone};

fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    ui::screen(cx)
        .child(ui::header("Machines", "Is each machine healthy, and how busy is it? Memory, disk, queue and work, read from each machine's own FORJEN. Add machines in Settings.", cx))
        .children(hub.machines().into_iter().map(|m| machine(entity, hub, &m, cx)))
        .child(reservations(hub, cx))
        .when(hub.machines().len() == 1, |this| {
            this.child(ui::pending(
                "Only this machine",
                "Name the remotes this queue declares under [engine.remotes.NAME] (for example legion, ci-vm) in Settings to see them here.",
                cx,
            ))
        })
}

fn machine(entity: &Entity<Hub>, hub: &Hub, m: &Machine, cx: &App) -> Card {
    let source = hub.snapshots.get(m).cloned().unwrap_or_default();
    let max_age = forjen_desktop_core::cadence::max_age(kind_of(m));
    let title = match source.value() {
        Some(s) if !s.host.id.is_empty() => format!("{} · {}", m.name(), s.host.id),
        _ => m.name().to_owned(),
    };
    ui::card(SharedString::from(format!("machine-{}", m.name())), cx)
        .gap_4()
        .child(h_flex().justify_between().items_center().child(ui::title_child(cx).child(title)).child(ui::freshness(&source, max_age, cx)))
        .child(ui::source(&source, cx, |s| body(entity, m, s, cx).into_any_element()))
}

fn body(entity: &Entity<Hub>, m: &Machine, s: &Snapshot, cx: &App) -> Div {
    v_flex()
        .gap_4()
        .when(!s.ledger, |this| this.child(ui::muted("FORJEN has never run work here: there is no history yet. Nothing is wrong.", cx)))
        .child(host_stats(m, s, cx))
        .child(ui::meter(
            SharedString::from(format!("memory-{}", m.name())),
            s.host.memory_used_share(),
            Some(format!("Memory in use · {}", fmt::share(s.host.memory_used_share())).into()),
            cx,
        ))
        .child(capacity(s, cx))
        .child(queue_controls(entity, m, s, cx))
        .child(active(m, s, cx))
        .children(resources(s, cx))
        .when(!s.queue.foreign.is_empty(), |this| {
            this.child(ui::pill(format!("{} run(s) of another FORJEN queue here", s.queue.foreign.len()), Tone::Warn, cx))
        })
        .children(last_operations(s, cx))
        .children(ui::unknowns(&s.host.unknown, cx))
}

/// Cores and load, memory, swap and pressure, disk.
fn host_stats(m: &Machine, s: &Snapshot, cx: &App) -> Div {
    let scope = m.name();
    let (h, c) = (&s.host, &s.capacity);
    h_flex()
        .gap_3()
        .flex_wrap()
        .child(ui::stat_in(
            scope,
            "Cores · load",
            format!("{} · {}", h.cores, h.load1.map_or(fmt::UNKNOWN.into(), |l| format!("{l:.1}"))),
            // A load at or above the cores is a machine with no room: said, not left neutral.
            match h.load1 {
                Some(l) if h.cores > 0 && l >= f64::from(h.cores) => format!("{} · load at or above its cores", h.platform),
                _ => h.platform.clone(),
            },
            if h.load1.is_some_and(|l| h.cores > 0 && l >= f64::from(h.cores)) { Tone::Warn } else { Tone::Muted },
            cx,
        ))
        .child(ui::stat_in(
            scope,
            "Memory available",
            fmt::opt_megabytes(h.available_mb),
            format!("of {}", fmt::opt_megabytes(h.total_mb)),
            Tone::Muted,
            cx,
        ))
        .child(ui::stat_in(
            scope,
            "Swap used",
            fmt::opt_megabytes(h.swap_used_mb),
            if h.pressure.is_some_and(|p| p > 0.0) { "under pressure" } else { "no critical pressure" },
            if h.pressure.is_some_and(|p| p > 0.0) { Tone::Bad } else { Tone::Muted },
            cx,
        ))
        .child(ui::stat_in(
            scope,
            "Disk free",
            fmt::opt_megabytes(h.disk_free_mb),
            format!("{} promised to runs", fmt::megabytes(c.disk_promised_mb)),
            Tone::Muted,
            cx,
        ))
}

/// What is taken, and what each profile would get if it asked now.
fn capacity(s: &Snapshot, cx: &App) -> Div {
    let c = &s.capacity;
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
        .child(v_flex().flex_1().gap_1().child(ui::section("What each profile gets now", cx)).children(c.admits.iter().map(|(profile, a)| {
            ui::kv(
                profile.clone(),
                {
                    let workers = if a.workers == 1 { "1 worker".to_owned() } else { format!("{} workers", a.workers) };
                    if a.reason.is_empty() { workers } else { format!("{workers} · {}", a.reason) }
                },
                cx,
            )
        })))
}

/// The queue's state, with the operation that changes it (confirmed first).
fn queue_controls(entity: &Entity<Hub>, m: &Machine, s: &Snapshot, cx: &App) -> Div {
    let paused = s.is_paused(now());
    let (action, minutes, label, icon) =
        if paused { (Action::Resume, None, "Resume", IconName::Play) } else { (Action::Pause, Some(30), "Pause 30 min", IconName::Pause) };
    let (hub, machine) = (entity.clone(), m.clone());
    let id = format!("{}-{}", if paused { "resume" } else { "pause" }, m.name());
    let button = Button::new(SharedString::from(id), label).small().icon(icon).on_click(move |_, window, cx| {
        if let Ok(plan) = plan_for_queue(&machine, action, minutes) {
            crate::confirm::ask(&hub, plan, window, cx);
        }
    });
    let button = if paused { button.primary() } else { button.outline() };
    h_flex()
        .gap_2()
        .items_center()
        .child(ui::section("Queue", cx))
        .child(div().flex_1())
        .when(paused, |this| this.child(ui::pill("paused", Tone::Warn, cx)))
        .child(button)
}

/// Temporary resources (services, databases, scratch disks) registered under the engine, with what each
/// holds; the engine cleans them up when their run ends or their lease lapses.
fn resources(s: &Snapshot, cx: &App) -> Option<Div> {
    (!s.resources.is_empty()).then(|| {
        let disk: u64 = s.resources.iter().map(|r| r.disk_mb).sum();
        let memory: u64 = s.resources.iter().map(|r| r.memory_mb).sum();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::section("Temporary resources", cx))
                    .child(ui::muted(format!("{} held · {} memory · {} disk", s.resources.len(), fmt::megabytes(memory), fmt::megabytes(disk)), cx)),
            )
            .children(s.resources.iter().map(|r| {
                let used = r.used.memory_mb.map(|u| format!(" · using {}", fmt::megabytes(u))).unwrap_or_default();
                ui::kv(
                    format!("{} {}", r.kind, r.name),
                    format!("{} mem · {} disk{used}", fmt::megabytes(r.memory_mb), fmt::megabytes(r.disk_mb)),
                    cx,
                )
            }))
            .child(ui::muted("Released and cleaned by the engine when their run ends; nothing to do here.", cx))
    })
}

/// What this machine's engine holds for another engine sharing the host (`engine reservations`).
fn reservations(hub: &Hub, cx: &App) -> AnyElement {
    match &hub.reservations {
        forjen_desktop_core::source::Source::Idle => div().into_any_element(),
        source => ui::card("machines-2", cx)
            .child(ui::card_title("Held for other engines on this host", cx))
            .child(ui::source(source, cx, |r| {
                if r.workers == 0 && r.reserved_mb == 0 {
                    ui::muted("Nothing: no other engine shares this host's memory now.", cx).into_any_element()
                } else {
                    ui::kv("Reserved", format!("{} for {} worker(s)", fmt::megabytes(r.reserved_mb), r.workers), cx).into_any_element()
                }
            }))
            .into_any_element(),
    }
}

fn last_operations(s: &Snapshot, cx: &App) -> Option<Div> {
    (!s.operations.is_empty()).then(|| {
        v_flex().gap_1().child(ui::section("Last operations", cx)).children(s.operations.iter().rev().take(5).map(|o| {
            let who = if o.actor.is_empty() { String::new() } else { format!(" by {}", o.actor) };
            ui::kv(format!("{} {}{who}", o.action, fmt::short_id(&o.target)), format!("{} {}", o.state, o.code), cx)
        }))
    })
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
                .rounded(ui::radius(cx))
                .cursor_pointer()
                .hover(|st| st.bg(ui::hover_fill(cx)))
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
                .child(ui::run_state(r, cx))
                .child(ui::body_child(cx).flex_1().child(format!("{} · {}", r.label, r.code.repo)))
                .child(ui::muted(format!("{} · {}", r.requester_text(), fmt::seconds(r.run_seconds.max(r.queue_seconds))), cx))
        }))
        .into_any_element()
}
