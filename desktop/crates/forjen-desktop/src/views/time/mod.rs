//! Where time goes: the checks that take the most time, what is wrong with each and where its fix stands;
//! how long each takes; and whether waiting for a turn is the problem. What is said is decided in
//! `forjen_desktop_core::time`. The records behind it are folded below, each read when it is opened.

mod changes;
mod machine;
mod measures;

use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr};
use forjen_desktop_core::model::FlowReport;
use forjen_desktop_core::source::Source;
use forjen_desktop_core::time::{self, Check, FIRST, Length, WhereTimeGoes};
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Icon, IconName, ProgressBar, Text, TextRole, ToHsla as _, Tone as Ink};

use crate::actions::{Module, Navigate, OpenRun};
use crate::hub::Hub;
use crate::state::time::{Fold, toggle};
use crate::ui::{self, Tone};
use crate::views::lab::lab_missing;

const HOURS: Pixels = px(72.);
const FIX: Pixels = px(232.);
/// Checks whose times are compared before every check is asked for.
const LENGTHS: usize = 5;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    ui::screen(cx).child(answer(entity, hub, cx)).child(folds(entity, hub, cx))
}

/// The screen's answer, or what is missing for one.
fn answer(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> AnyElement {
    if hub.settings.organizations.is_empty() {
        return super::organization::no_organization(cx).into_any_element();
    }
    if hub.org.selected.is_none() {
        return ui::empty(
            IconName::Building2,
            tr("Choose an organization"),
            tr("The checks that take the most time are read for one: choose it at the top. What this machine ran is below."),
            cx,
        )
        .into_any_element();
    }
    let folder = hub.org.experiments_dir().is_some();
    ui::source(&hub.org.docs.bottlenecks, cx, |r| {
        let found = time::read(r, hub.org.docs.experiments.value(), folder);
        found_checks(entity, hub, &found, cx).into_any_element()
    })
}

fn found_checks(entity: &Entity<Hub>, hub: &Hub, t: &WhereTimeGoes, cx: &App) -> Div {
    let spacing = cx.prism().tokens().spacing;
    let (loud, waiting) = t.waiting();
    let every = hub.time.every_check;
    let shown = if every { t.checks.len() } else { FIRST.min(t.checks.len()) };
    let compared = if every { t.checks.len() } else { LENGTHS.min(t.checks.len()) };
    v_flex()
        .gap(px(spacing.md))
        .child(v_flex().gap(px(spacing.xs)).child(Text::new(t.title()).role(TextRole::Title1)).child(ui::lead(t.lead(), cx)))
        .when(loud, |this| this.child(wait(true, waiting.clone(), cx)))
        .when(!t.checks.is_empty(), |this| {
            this.child(checks(entity, t, shown, cx))
                .child(ui::caption(
                    tr("Hours are the time the runs took, without their wait, added up also when they ran at the same time. A CI job and a check that runs inside it are listed apart, so these hours are not added together."),
                    cx,
                ))
                .child(lengths(&hub.lab.flow, &t.checks[..compared], cx))
        })
        .when(!loud, |this| this.child(wait(false, waiting, cx)))
}

/// The checks, the most hours first.
fn checks(entity: &Entity<Hub>, t: &WhereTimeGoes, shown: usize, cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    let most = t.checks.first().map_or(0.0, |c| c.hours);
    let more = (t.checks.len() > FIRST).then(|| {
        let left = t.checks.len() - shown;
        let label = if left > 0 { trf!("Show {n} more", n = left) } else { tr("Show less").to_owned() };
        let hub = entity.clone();
        let button = Button::new("time-more", label).small().ghost().on_click(move |_, _, cx| {
            hub.update(cx, |hub, cx| {
                hub.time.every_check = !hub.time.every_check;
                cx.notify();
            })
        });
        h_flex().px(px(spacing.lg)).py(px(spacing.xs)).border_t_1().border_color(ui::separator_color(cx)).child(button)
    });
    // One child: the card puts its own space between its children, and the rows are parted by a line.
    let rows = v_flex()
        .children(
            t.checks[..shown]
                .iter()
                .enumerate()
                .map(|(i, c)| check(i, c, most, cx).when(i > 0, |this| this.border_t_1().border_color(ui::separator_color(cx)))),
        )
        .children(more);
    ui::card("time-checks", cx).padding(0.).child(rows)
}

fn check(i: usize, c: &Check, most: f64, cx: &App) -> Div {
    let spacing = cx.prism().tokens().spacing;
    let share = if most > 0.0 { (c.hours / most) as f32 } else { 0.0 };
    h_flex()
        .gap(px(spacing.lg))
        .px(px(spacing.lg))
        .py(px(spacing.md))
        .items_start()
        .child(ui::muted((i + 1).to_string(), cx).w(px(18.)).flex_shrink_0())
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(spacing.xs))
                .child(
                    h_flex()
                        .gap(px(spacing.sm))
                        .items_baseline()
                        .child(ui::strong(c.name(), cx).min_w_0().truncate())
                        .child(ui::muted(c.repo.clone(), cx).flex_shrink_0())
                        .child(div().flex_1())
                        .child(ui::muted(c.wrong.word(), cx).flex_shrink_0()),
                )
                .child(ProgressBar::new(SharedString::from(format!("time-{}", c.id)), share).animate(false))
                .child(ui::muted(c.says.clone(), cx)),
        )
        .child(h_flex().w(HOURS).flex_shrink_0().justify_end().child(Text::new(time::hours(c.hours)).role(TextRole::Title3)))
        .child(
            v_flex()
                .w(FIX)
                .flex_shrink_0()
                .gap(px(spacing.xxs))
                .items_start()
                .child(ui::strong(c.fix.title.clone(), cx).w_full())
                .when(!c.fix.detail.is_empty(), |this| this.child(ui::muted(c.fix.detail.clone(), cx).w_full()))
                .children(act(i, c)),
        )
}

/// The one thing to do about a check: see its experiment, or a run that shows what is wrong.
fn act(i: usize, c: &Check) -> Option<Button> {
    let id = SharedString::from(format!("time-open-{}", c.id));
    let (label, action): (&str, Box<dyn Action>) = match (c.fix.written, &c.open) {
        (true, _) => (tr("Open Experiments"), Box::new(Navigate(Module::Experiments))),
        (false, Some(run)) => (tr("Open the run"), Box::new(OpenRun { machine: "local".into(), id: run.clone() })),
        (false, None) => return None,
    };
    let button = Button::new(id, label)
        .small()
        .accessibility_label(format!("{label}: {}", c.name()))
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx));
    Some(if i == 0 { button.primary() } else { button.outline() })
}

/// Whether waiting for a turn is the problem: quiet when it is not.
fn wait(loud: bool, said: String, cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    let (icon, ink) = if loud { (IconName::TriangleAlert, Tone::Warn.ink()) } else { (IconName::Clock, Ink::Secondary) };
    let text = if loud { ui::strong(said, cx) } else { ui::muted(said, cx) };
    h_flex().gap(px(spacing.sm)).items_center().child(Icon::new(icon).size(18.).tone(ink)).child(text.flex_1().min_w_0()).when(loud, |this| {
        this.child(
            Button::new("time-open-machines", tr("Open Machines"))
                .small()
                .outline()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Machines)), cx)),
        )
    })
}

/// How long the runs of each check take: the usual one beside the slow ones.
fn lengths(flow: &Source<FlowReport>, checks: &[Check], cx: &App) -> Div {
    let of = |r: &FlowReport| {
        let list = time::lengths(checks, r);
        if list.is_empty() {
            return ui::muted(tr("The records do not say how long the runs of these checks take."), cx).into_any_element();
        }
        length_table(&list, cx).into_any_element()
    };
    ui::stack(cx).child(ui::section(tr("How long each check takes"), cx)).child(ui::source(flow, cx, of)).child(ui::caption(
        tr("Usual: half the runs take less. Slow runs: one in twenty takes longer than this. The bar shows both, on one scale."),
        cx,
    ))
}

fn length_table(list: &[Length], cx: &App) -> impl IntoElement {
    let columns = [
        ui::Column::text(later("Check")),
        ui::Column::number(later("Runs"), 56.),
        ui::Column::number(later("Usual"), 80.),
        ui::Column::number(later("Slow runs"), 92.),
        ui::Column::fixed("", 300.).optional(),
    ];
    let c = cx.prism().colors();
    let most = list.iter().map(|l| l.slowest).fold(0.0, f64::max);
    let tenths = |seconds: f64| (seconds * 10.0) as usize;
    let rows = list
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let of = l.place.map_or_else(|| l.repo.clone(), |place| format!("{} · {place}", l.repo));
            vec![
                h_flex()
                    .gap_2()
                    .min_w_0()
                    .child(ui::body(l.name.clone(), cx).min_w_0().truncate())
                    .child(ui::muted(of, cx).flex_shrink_0())
                    .into_any_element(),
                ui::muted(fmt::count(u64::from(l.runs)), cx).into_any_element(),
                ui::body(fmt::seconds(l.usual), cx).into_any_element(),
                ui::muted(fmt::seconds(l.slowest), cx).into_any_element(),
                div()
                    .id(SharedString::from(format!("time-length-{i}")))
                    .role(Role::Image)
                    .aria_label(trf!(
                        "{check}: usually {usual}, its slow runs {slow}",
                        check = l.name,
                        usual = fmt::seconds(l.usual),
                        slow = fmt::seconds(l.slowest)
                    ))
                    .w_full()
                    .child(ui::segments(
                        &[
                            (tenths(l.usual), c.accent.hsla()),
                            (tenths(l.slowest - l.usual), c.border_strong.hsla()),
                            (tenths(most - l.slowest), transparent_black()),
                        ],
                        cx,
                    ))
                    .into_any_element(),
            ]
        })
        .collect();
    ui::table("time-lengths", &columns, rows, cx)
}

fn fold_title(fold: Fold) -> &'static str {
    match fold {
        Fold::Again => tr("Checks made again on code that had not changed"),
        Fold::Changes => tr("Each change, from its plan to production"),
        Fold::Machine => tr("This machine’s runs, by repository, agent or machine"),
        Fold::Days => tr("This machine’s runs, day by day"),
        Fold::Measures => tr("Every measure, with the runs behind it"),
        Fold::Unknown => tr("What these figures leave out"),
    }
}

/// The records behind the answer, closed until they are asked for.
fn folds(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    v_flex().items_start().child(ui::section(tr("More detail"), cx).pb(px(cx.prism().tokens().spacing.sm))).children(Fold::ALL.map(|fold| {
        let open = hub.time.open.contains(&fold);
        let icon = if open { IconName::ChevronDown } else { IconName::ChevronRight };
        let hub_entity = entity.clone();
        v_flex()
            .w_full()
            .items_start()
            .child(
                Button::new(SharedString::from(format!("time-fold-{fold:?}")), fold_title(fold))
                    .small()
                    .ghost()
                    .icon(icon)
                    .on_click(move |_, _, cx| hub_entity.update(cx, |hub, cx| toggle(hub, fold, cx))),
            )
            .when(open, |this| {
                let spacing = cx.prism().tokens().spacing;
                this.child(div().w_full().pt(px(spacing.xs)).pb(px(spacing.lg)).child(unfolded(entity, hub, fold, cx)))
            })
    }))
}

fn unfolded(entity: &Entity<Hub>, hub: &Hub, fold: Fold, cx: &App) -> AnyElement {
    match fold {
        Fold::Again => ui::source(&hub.lab.flow, cx, |r| changes::again(r, cx).into_any_element()),
        Fold::Changes => ui::source(&hub.lab.flow, cx, |r| changes::render(r, cx).into_any_element()),
        Fold::Machine => ui::stack(cx)
            .children(lab_missing(hub, tr("This machine’s report"), cx))
            .child(ui::source(&hub.lab.perf, cx, |p| machine::perf(entity, hub, p, cx).into_any_element()))
            .children(hub.lab.report.value().and_then(|r| machine::insights(r, cx)))
            .into_any_element(),
        Fold::Days => machine::trend(entity, hub, cx),
        Fold::Measures => ui::stack(cx)
            .when(hub.org.selected.is_some(), |this| {
                this.child(ui::source(&hub.org.docs.bottlenecks, cx, |r| measures::render(r, cx).into_any_element()))
            })
            .child(ui::section(tr("The checks that took the most time in CI and here"), cx))
            .child(ui::source(&hub.lab.flow, cx, |r| changes::checks(r, cx).into_any_element()))
            .into_any_element(),
        Fold::Unknown => unknown(hub, cx),
    }
}

/// What the documents say they cannot tell, in FORJEN's words.
fn unknown(hub: &Hub, cx: &App) -> AnyElement {
    let said = |list: Option<&Vec<String>>| list.cloned().unwrap_or_default();
    let list = [said(hub.org.docs.bottlenecks.value().map(|r| &r.unknowns)), said(hub.lab.flow.value().map(|r| &r.unknowns))].concat();
    match list.is_empty() {
        true => ui::muted(tr("FORJEN names nothing left out of what was read."), cx).into_any_element(),
        false => ui::stack(cx).children(list.into_iter().map(|u| ui::muted(u, cx))).into_any_element(),
    }
}
