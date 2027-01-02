//! Overview: what needs a person, first and in one list; then how the last day's checks went, whether the
//! current code is proven and where the checks' time goes. Each answer opens the screen with its detail.
//! Nothing is scored; what was not read says so, never 0.

use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::trf;
use std::time::SystemTime;

use forjen_desktop_core::brief;
use forjen_desktop_core::certify::{CertificationSet, Certified};
use forjen_desktop_core::fmt;
use forjen_desktop_core::model::org::BottleneckReport;
use forjen_desktop_core::overview::{self, Alert, Day, Level, Target};
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::source::Source;
use forjen_desktop_core::time;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Icon, IconName, ProgressBar, Text, TextRole, ToHsla as _};

use crate::actions::{Module, Navigate, OpenAllRuns, OpenRun};
use crate::hub::Hub;
use crate::ui::{self, Tone};

/// How many rows a card of the Overview lists; its screen lists the rest.
const ROWS: usize = 3;

fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn render(hub: &Hub, cx: &App) -> impl IntoElement {
    let machines: Vec<(String, &_)> = hub.machines().into_iter().filter_map(|m| hub.snapshots.get(&m).map(|s| (m.name().to_owned(), s))).collect();
    let local = hub.histories.get(&Machine::Local).filter(|h| h.load.value().is_some()).map(|h| &h.history);
    let seen = overview::assess(&machines, local, now());
    let mut alerts = seen.alerts;
    alerts.extend(organization_alerts(hub));
    // The most serious first; within one level, the machines' and then the organization's, as they came.
    alerts.sort_by_key(|a| std::cmp::Reverse(a.level));
    ui::screen(cx)
        .child(headline(hub, alerts.len(), cx))
        .when(!alerts.is_empty(), |this| this.child(needs_you(&alerts, cx)))
        .child(last_day(seen.day.as_ref(), cx))
        .child(
            h_flex()
                .pt(px(cx.prism().tokens().spacing.sm))
                .gap_4()
                .items_stretch()
                .flex_wrap()
                .child(block("proven", tr("Is the current code proven?").into(), Module::Repositories, proven(hub, cx), cx))
                .child(block("time", time_title(hub.org.docs.bottlenecks.value()), Module::Time, time_goes(hub, cx), cx)),
        )
}

/// What the chosen organization's documents ask of a person, a harness that could not be read included.
fn organization_alerts(hub: &Hub) -> Vec<Alert> {
    let Some(org) = hub.org.name() else { return Vec::new() };
    let status = &hub.org.docs.status;
    let mut alerts = status.value().map(|s| brief::harness_alerts(&org, s)).unwrap_or_default();
    if let Some(problem) = status.problem() {
        let title = trf!("The harness of {org} could not be read", org = org);
        alerts.push(Alert { level: Level::Attention, machine: org.clone(), title, detail: problem.message(), target: Target::Repositories });
    }
    if let Some(set) = certification(hub) {
        alerts.extend(brief::certification_alerts(&org, set, status.value()));
    }
    alerts
}

/// The certification read, if it is of the organization in view.
fn certification(hub: &Hub) -> Option<&CertificationSet> {
    hub.certification.set.value().filter(|s| s.org == hub.org.name())
}

/// The answer, in the largest type of the screen. "Nothing" is said only of what was read.
fn headline(hub: &Hub, needs: usize, cx: &App) -> impl IntoElement {
    let history = hub.histories.get(&Machine::Local);
    let reading = history.is_none_or(|h| h.load.is_loading())
        || hub.snapshots.values().any(Source::is_loading)
        || hub.org.docs.status.is_loading()
        || hub.certification.set.is_loading()
        || hub.certification.want;
    let unread = hub.certification.set.problem().is_some() || history.is_some_and(|h| h.load.problem().is_some());
    let title = match needs {
        0 if reading => tr("Reading what needs you…").to_owned(),
        0 if unread => tr("Nothing needs you in what could be read").to_owned(),
        0 => tr("Nothing needs you").to_owned(),
        n => trn(n, "{n} thing needs you", "{n} things need you"),
    };
    let scope = match hub.org.name() {
        Some(org) => trf!("From {org}’s repositories and the machines FORJEN reads.", org = org),
        None => tr("From the machines FORJEN reads. Choose an organization in the sidebar to see its repositories too.").to_owned(),
    };
    let scope = if needs > 1 { format!("{scope} {}", tr("The most important is first.")) } else { scope };
    v_flex().gap(px(cx.prism().tokens().spacing.xs)).child(Text::new(title).role(TextRole::Title1)).child(ui::lead(scope, cx))
}

/// One list, not a banner each: five alarms at once are none.
fn needs_you(list: &[Alert], cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    // One child: the card puts its own space between its children, and the rows are parted by a line.
    let rows = v_flex().children(list.iter().enumerate().map(|(i, a)| {
        let icon = if a.level == Level::Critical { IconName::CircleX } else { IconName::TriangleAlert };
        h_flex()
            .gap(px(spacing.md))
            .px(px(spacing.lg))
            .py(px(spacing.md))
            .items_center()
            .when(i > 0, |this| this.border_t_1().border_color(ui::separator_color(cx)))
            .child(Icon::new(icon).size(18.).color(ui::level_tone(a.level).status().colors(cx).base))
            .child(v_flex().flex_1().min_w_0().gap_0p5().child(ui::strong(a.title.clone(), cx)).child(ui::muted(detail(a), cx)))
            .child(go(i, a))
    }));
    ui::card("overview-attention", cx).padding(0.).child(rows)
}

/// What happened, with the machine it happened on when the title does not name it.
fn detail(a: &Alert) -> String {
    let of_a_machine = matches!(a.target, Target::Machine(_) | Target::Run { .. } | Target::Executions);
    match a.machine.as_str() {
        _ if !of_a_machine || a.title.contains(&a.machine) || a.title.contains(tr("this machine")) => a.detail.clone(),
        "local" => trf!("On this machine. {detail}", detail = a.detail),
        other => trf!("On {machine}. {detail}", machine = other, detail = a.detail),
    }
}

/// Where to act on it. Only the first is the primary button: it is the one to start with.
fn go(i: usize, a: &Alert) -> Button {
    let label = match &a.target {
        Target::Run { .. } => tr("Open the run"),
        Target::Machine(_) => tr("Open Machines"),
        Target::Executions => tr("Open Runs"),
        Target::Repositories => tr("Open Repositories"),
    };
    let target = a.target.clone();
    let button = Button::new(("alert", i), label).small().accessibility_label(format!("{label}: {}", a.title)).on_click(move |_, window, cx| {
        let action: Box<dyn Action> = match &target {
            Target::Run { machine, id } => Box::new(OpenRun { machine: machine.clone(), id: id.clone() }),
            Target::Machine(_) => Box::new(Navigate(Module::Machines)),
            // The alert counts the machine's runs: Runs opens on the same scope.
            Target::Executions => Box::new(OpenAllRuns),
            Target::Repositories => Box::new(Navigate(Module::Repositories)),
        };
        window.dispatch_action(action, cx);
    });
    if i == 0 { button.primary() } else { button }
}

/// The machine's runs, whatever organization is chosen; a floor when the history read ends inside the day.
fn last_day(day: Option<&Day>, cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    let counted = day.map(|d| {
        let runs = trn(d.total, "{n} run", "{n} runs");
        let runs = if d.complete { runs } else { trf!("At least {runs}", runs = runs) };
        trf!("{runs} on this machine, every organization", runs = runs)
    });
    v_flex()
        .gap(px(spacing.sm))
        .child(
            h_flex()
                .justify_between()
                .items_end()
                .gap(px(spacing.md))
                .child(ui::section(tr("Checks in the last 24 hours"), cx))
                .children(counted.map(|c| ui::caption(c, cx))),
        )
        .child(match day {
            None => ui::muted(tr("The runs of this machine have not been read: no count is shown until they are."), cx).into_any_element(),
            Some(d) if d.total == 0 => ui::muted(tr("No check ran."), cx).into_any_element(),
            Some(d) => day_bar(d, cx).into_any_element(),
        })
}

fn day_bar(d: &Day, cx: &App) -> impl IntoElement {
    let (c, spacing) = (cx.prism().colors(), cx.prism().tokens().spacing);
    let finished = d.passed + d.failed + d.stopped;
    let rate = (finished > 0).then(|| d.passed as f64 / finished as f64);
    let count = |n: usize, said: String, tone: Tone| (n > 0).then(|| Text::new(said).role(TextRole::Callout).tone(tone.ink()));
    h_flex()
        .gap(px(spacing.xl))
        .items_center()
        .child(
            div().flex_shrink_0().child(
                Text::new(if finished > 0 { trf!("{share} passed", share = fmt::share(rate)) } else { tr("None finished").to_owned() })
                    .role(TextRole::Title2),
            ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(spacing.xs))
                .child(ui::segments(
                    &[(d.passed, c.text_tertiary.hsla()), (d.failed, ui::tone_color(Tone::Bad, cx)), (d.stopped, ui::tone_color(Tone::Warn, cx))],
                    cx,
                ))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_x(px(spacing.lg))
                        .children(count(d.passed, trf!("{n} passed", n = d.passed), Tone::Muted))
                        .children(count(d.failed, trf!("{n} failed", n = d.failed), Tone::Bad))
                        .children(count(d.stopped, trf!("{n} stopped before the end", n = d.stopped), Tone::Warn))
                        .children(count(d.reused, trf!("{n} already proven, not run again", n = d.reused), Tone::Muted))
                        .children(count(d.not_run, trf!("{n} never started", n = d.not_run), Tone::Muted))
                        .children(count(d.unknown, trf!("{n} with no known result", n = d.unknown), Tone::Muted)),
                ),
        )
        .child(
            Button::new("overview-open-runs", tr("Open Runs"))
                .small()
                .outline()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenAllRuns), cx)),
        )
}

/// A question, its answer and the way to its detail.
fn block(id: &'static str, title: String, detail: Module, body: AnyElement, cx: &App) -> impl IntoElement {
    ui::card(SharedString::from(format!("overview-{id}")), cx)
        .flex_1()
        .min_w(px(340.))
        .gap_3()
        .child(
            // The title wraps where there is no room; the link stays whole.
            h_flex().items_center().gap_2().child(div().flex_1().min_w_0().child(ui::card_title(title, cx))).child(
                div().flex_shrink_0().child(
                    Button::new(SharedString::from(format!("overview-open-{id}")), tr("See all"))
                        .small()
                        .ghost()
                        .trailing_icon(IconName::ChevronRight)
                        .accessibility_label(trf!("See all: {screen}", screen = detail.title()))
                        .on_click(move |_, window, cx| window.dispatch_action(Box::new(Navigate(detail)), cx)),
                ),
            ),
        )
        .child(body)
}

/// A block being read: a still line, not a spinner. Several blocks read at once for seconds (a harness's
/// status), and an animation redraws the window on every frame for as long as it runs.
fn reading(cx: &App) -> AnyElement {
    ui::muted(tr("Reading…"), cx).into_any_element()
}

/// A block whose document is not read: why, and nothing else (never a zero).
fn not_read<T>(source: &Source<T>, unread: &str, cx: &App) -> Option<AnyElement> {
    match source {
        Source::Ready(_) | Source::Stale { .. } => None,
        Source::Loading => Some(reading(cx)),
        Source::Failed(p) => Some(ui::problem(p, cx).into_any_element()),
        Source::Idle => Some(ui::muted(unread.to_owned(), cx).into_any_element()),
    }
}

fn proven(hub: &Hub, cx: &App) -> AnyElement {
    if hub.certification.want {
        return reading(cx);
    }
    if let Some(e) = not_read(&hub.certification.set, tr("Not read yet: Repositories reads it."), cx) {
        return e;
    }
    let Some(set) = certification(hub) else { return reading(cx) };
    if set.repos.is_empty() {
        return ui::muted(tr("No repository to check here."), cx).into_any_element();
    }
    let (t, c) = (set.tally(), cx.prism().colors());
    let (mut done, mut open) = (Vec::new(), Vec::new());
    for r in set.ordered() {
        match r.state {
            Certified::Proven(_) => done.push(r.name.clone()),
            Certified::NotOnRecord => open.push((r, tr("Not checked yet"), Tone::Muted)),
            Certified::NotJudged(_) => open.push((r, tr("Can’t be checked"), Tone::Warn)),
        }
    }
    let rest: Vec<String> = open.iter().skip(ROWS).map(|(r, ..)| r.name.clone()).collect();
    let more = (!rest.is_empty()).then(|| trf!("Not proven either: {names}.", names = brief::names(&rest)));
    let good = (!done.is_empty()).then(|| trf!("Proven: {names}.", names = brief::names(&done)));
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_baseline()
                .child(Text::new(trf!("{a} of {b}", a = t.proven, b = set.repos.len())).role(TextRole::Title2))
                .child(ui::muted(tr("repositories"), cx)),
        )
        .child(ui::segments(
            &[(t.proven, c.text_secondary.hsla()), (t.not_on_record, c.border_strong.hsla()), (t.not_judged, ui::tone_color(Tone::Warn, cx))],
            cx,
        ))
        .children(open.iter().take(ROWS).map(|(r, word, tone)| {
            h_flex()
                .justify_between()
                .gap_2()
                .child(ui::body(r.name.clone(), cx).min_w_0().truncate())
                .child(div().flex_shrink_0().child(ui::pill(*word, *tone, cx)))
        }))
        .children(more.into_iter().chain(good).map(|text| ui::caption(text, cx)))
        .into_any_element()
}

fn time_title(report: Option<&BottleneckReport>) -> String {
    match report.map(|r| ((r.to - r.from) / 86_400.0).round()) {
        Some(days) if days >= 1.0 => trf!("Where time goes, last {days} days", days = days),
        _ => tr("Where time goes").to_owned(),
    }
}

fn time_goes(hub: &Hub, cx: &App) -> AnyElement {
    if hub.org.selected.is_none() {
        return ui::muted(tr("Read for an organization: choose one in the sidebar."), cx).into_any_element();
    }
    if let Some(e) = not_read(&hub.org.docs.bottlenecks, tr("Not read yet: Where time goes reads it."), cx) {
        return e;
    }
    let Some(r) = hub.org.docs.bottlenecks.value() else { return reading(cx) };
    let found = time::read(r, hub.org.docs.experiments.value(), hub.org.experiments_dir().is_some());
    if found.checks.is_empty() {
        return ui::muted(trf!("No check stands out in {runs} read.", runs = trn(r.runs as usize, "{n} run", "{n} runs")), cx).into_any_element();
    }
    let most = found.checks[0].hours;
    v_flex()
        .gap_3()
        .children(found.checks.iter().take(ROWS).map(|c| {
            let share = if most > 0.0 { (c.hours / most) as f32 } else { 0.0 };
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(ui::strong(format!("{} · {}", c.name(), c.repo), cx).min_w_0().truncate())
                        .child(ui::strong(time::hours(c.hours), cx).flex_shrink_0()),
                )
                .child(ProgressBar::new(SharedString::from(format!("overview-time-{}", c.id)), share).animate(false))
                .child(ui::caption(format!("{}. {}", c.wrong.word(), c.says), cx))
        }))
        .into_any_element()
}
