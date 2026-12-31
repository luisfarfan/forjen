//! One run: how it went and where it broke, before everything that is merely true of it. Every action on
//! it is planned, shown and confirmed before it is sent.

use forjen_desktop_core::failure::{self, Break};
use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::run::{Explanation, Outcome, Provenance, Run, RunDetail};
use forjen_desktop_core::ops::{self, PRIORITIES};
use forjen_desktop_core::request::{Action, Machine};
use forjen_desktop_core::trf;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, IconButton, IconName, Text, TextRole, ToHsla as _};

use super::{Executions, now};
use crate::actions::{CloseDetail, OpenRun};
use crate::hub::{Focus, Hub};
use crate::state::focus::{Follow, RECONNECTS};
use crate::ui::{self, Tone};

/// Breaks named before the rest is counted.
const NAMED: usize = 6;
/// Lines shown of a log nothing was found in.
const LAST: usize = 12;

/// What is open in the panel, for the run it shows.
#[derive(Default)]
pub struct Panel {
    run: String,
    /// The break whose lines are shown.
    which: usize,
    /// Whether the whole log is shown; by itself, only while the run goes on.
    log: Option<bool>,
    technical: bool,
    scroll: UniformListScrollHandle,
}

impl Panel {
    /// Another run starts as if nothing had been opened.
    pub fn follow(&mut self, focus: Option<&Focus>) {
        let run = focus.map_or("", |f| f.id.as_str());
        if self.run != run {
            *self = Panel { run: run.to_owned(), ..Panel::default() };
        }
    }
}

impl Executions {
    pub(super) fn detail(&self, f: &Focus, cx: &Context<Self>) -> AnyElement {
        let spacing = cx.prism().tokens().spacing;
        let body = ui::source(&f.detail, cx, |d| {
            let run = &d.run;
            v_flex()
                .gap(px(spacing.lg))
                .child(head(run, cx))
                .children(actions(&self.hub, &f.machine, run, self.hub.read(cx).home_of(&f.machine).as_deref(), cx))
                .child(self.went(f, run, cx))
                .child(self.printed(f, run, cx))
                .child(figures(run, cx))
                .when(!d.children.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .gap(px(spacing.xs))
                            .child(ui::strong(tr("Runs it started"), cx))
                            .children(d.children.iter().map(|c| child_row(&f.machine, c, cx))),
                    )
                })
                .child(self.technical(f, d, cx))
                .into_any_element()
        });
        v_flex()
            .id("run-detail")
            .size_full()
            .overflow_y_scroll()
            .p(px(spacing.lg))
            .border_l_1()
            .border_color(ui::separator_color(cx))
            .child(body)
            .into_any_element()
    }

    /// How it went and, when it broke, each thing that did.
    fn went(&self, f: &Focus, run: &Run, cx: &Context<Self>) -> impl IntoElement {
        let spacing = cx.prism().tokens().spacing;
        let log = f.log_state.value().map(|_| f.log.as_slice());
        let breaks = broke(f, run);
        v_flex()
            .gap(px(spacing.xs))
            .child(Text::new(failure::verdict(run, log, breaks)).role(TextRole::Headline))
            .when(!run.reason.is_empty(), |this| this.child(ui::body(run.reason.clone(), cx)))
            .when(says_more(run, breaks), |this| this.children(f.explanation.value().map(|e| evidence(e, cx))))
            .when(breaks.len() == 1, |this| this.child(named(&breaks[0], cx)))
            .when(breaks.len() > 1, |this| {
                let rows = breaks.iter().take(NAMED).enumerate().map(|(i, one)| {
                    // A line each: what was said of the chosen one is in its lines of the log, below.
                    ui::body(one.told().0.to_owned(), cx)
                        .id(("run-break", i))
                        .w_full()
                        .truncate()
                        .px(px(spacing.sm))
                        .py(px(spacing.xs))
                        .rounded(ui::radius(cx))
                        .cursor_pointer()
                        .when(i == self.panel.which, |row| row.bg(ui::selected_fill(cx)))
                        .hover(|s| s.bg(ui::hover_fill(cx)))
                        .on_click(cx.listener(move |this, _, _, cx| this.show(i, cx)))
                });
                this.children(rows)
            })
            .when(breaks.len() > NAMED, |this| this.child(ui::caption(trf!("and {n} more, in the full log", n = breaks.len() - NAMED), cx)))
    }

    fn show(&mut self, which: usize, cx: &mut Context<Self>) {
        self.panel.which = which;
        self.go_to_break(cx);
        cx.notify();
    }

    /// Brings what is shown of the break into view in the whole log.
    fn go_to_break(&self, cx: &App) {
        let at = self.hub.read(cx).focus.as_ref().and_then(|f| f.breaks.get(self.panel.which)).map(|b| b.lines.start);
        if let Some(at) = at {
            self.panel.scroll.scroll_to_item(at, ScrollStrategy::Top);
        }
    }

    /// What it printed: the lines where it broke, or its last ones, and all of it when asked for.
    fn printed(&self, f: &Focus, run: &Run, cx: &Context<Self>) -> AnyElement {
        let spacing = cx.prism().tokens().spacing;
        if let Some(problem) = f.log_state.problem() {
            return ui::problem(problem, cx).into_any_element();
        }
        if f.log_state.value().is_none() {
            return ui::reading(cx).into_any_element();
        }
        if f.log.is_empty() {
            let none = tr(if run.is_open() { later("It has printed nothing yet.") } else { later("Nothing it printed was kept.") });
            return ui::muted(none, cx).into_any_element();
        }
        let one = broke(f, run).get(self.panel.which);
        let whole = self.panel.log.unwrap_or(run.is_open());
        let failed = run.outcome() == Outcome::Failed;
        let title = match one {
            _ if whole => tr("Everything it printed"),
            Some(_) => tr("Where it broke"),
            None => tr("The last it printed"),
        };
        let lines = one.map_or(f.log.len().saturating_sub(LAST)..f.log.len(), |b| b.lines.clone());
        let handed = failed.then(|| failure::handover(&f.machine, run, broke(f, run), self.panel.which, &f.log));
        v_flex()
            .gap(px(spacing.sm))
            .child(
                h_flex()
                    .gap(px(spacing.sm))
                    .items_center()
                    .child(ui::strong(title, cx))
                    .children(follow_status(f, cx))
                    .child(div().flex_1())
                    .child(ui::caption(trn(f.log.len(), "{n} line", "{n} lines"), cx)),
            )
            .child(
                h_flex()
                    .gap(px(spacing.sm))
                    .children(handed.map(|text| {
                        Button::new("run-handover", tr("Copy for the agent")).small().icon(IconName::Copy).on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        })
                    }))
                    .child(Button::new("run-log", if whole { tr("Show less") } else { tr("Open the full log") }).small().outline().on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.panel.log = Some(!whole);
                            this.go_to_break(cx);
                            cx.notify();
                        }),
                    )),
            )
            // What was printed can be long: what to do with it stays in view above it.
            .child(if whole { self.whole(f.log.len(), cx) } else { excerpt(f, lines, one, cx) })
            .into_any_element()
    }

    fn whole(&self, count: usize, cx: &App) -> AnyElement {
        let (hub, look) = (self.hub.clone(), Look::of(cx));
        // Rows read the hub's log directly: nothing is copied on each frame.
        let rows = uniform_list("log-lines", count, move |range, _, cx| {
            let log = hub.read(cx).focus.as_ref().map(|f| &f.log);
            let line = |r: &forjen_desktop_core::model::run::LogRecord| {
                let gap = r.stream == "gap";
                let text = failure::plain(&r.text);
                look.line(if gap { format!("[forjen: {text}]") } else { text }, gap).whitespace_nowrap()
            };
            range.filter_map(|i| log.and_then(|l| l.get(i))).map(line).collect()
        });
        code_block(cx)
            .h(px(360.))
            .child(rows.track_scroll(&self.panel.scroll).with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained).h_full())
            .into_any_element()
    }

    /// Everything else that is recorded of it, for who needs it.
    fn technical(&self, f: &Focus, d: &RunDetail, cx: &Context<Self>) -> impl IntoElement {
        let open = self.panel.technical;
        let icon = if open { IconName::ChevronDown } else { IconName::ChevronRight };
        v_flex()
            .items_start()
            .child(Button::new("run-technical", tr("Technical details")).small().ghost().icon(icon).on_click(cx.listener(|this, _, _, cx| {
                this.panel.technical = !this.panel.technical;
                cx.notify();
            })))
            .when(open, |this| this.child(v_flex().w_full().child(facts(f, &d.run, cx)).children(events(d, cx))))
    }
}

/// What broke, for a run that failed: an error in the log of one that passed is not news.
fn broke<'a>(f: &'a Focus, run: &Run) -> &'a [Break] {
    if run.outcome() == Outcome::Failed { &f.breaks } else { &[] }
}

/// Whether FORJEN's own evidence says something the log does not.
fn says_more(run: &Run, breaks: &[Break]) -> bool {
    breaks.is_empty() && !matches!(run.outcome(), Outcome::Passed | Outcome::Reused)
}

/// What broke and what else is said of it.
fn named(one: &Break, cx: &App) -> Div {
    let (name, more) = one.told();
    let more = (!more.is_empty()).then(|| ui::muted(more.to_owned(), cx));
    v_flex().w_full().child(ui::body(name.to_owned(), cx)).children(more)
}

fn code_block(cx: &App) -> Div {
    div().w_full().rounded(ui::radius(cx)).bg(ui::code_fill(cx)).p(px(cx.prism().tokens().spacing.sm))
}

/// How a line of a log is drawn.
struct Look {
    font: SharedString,
    size: Pixels,
    ink: Hsla,
    bad: Hsla,
}

impl Look {
    fn of(cx: &App) -> Self {
        let prism = cx.prism();
        Look {
            font: prism.mono_font(),
            size: px(prism.tokens().typography.mono.size),
            ink: prism.colors().text.hsla(),
            bad: prism.colors().danger.text.hsla(),
        }
    }

    fn line(&self, text: String, bad: bool) -> Div {
        // An empty line keeps its height.
        let text = if text.is_empty() { " ".to_owned() } else { text };
        div().font_family(self.font.clone()).text_size(self.size).text_color(if bad { self.bad } else { self.ink }).child(SharedString::from(text))
    }
}

/// Some lines of the log, whole; what names the break and what was said of it stand out.
fn excerpt(f: &Focus, lines: std::ops::Range<usize>, one: Option<&Break>, cx: &App) -> AnyElement {
    let look = Look::of(cx);
    let tells = |text: &str| one.is_some_and(|b| (!b.why.is_empty() && text.contains(&b.why)) || (!b.what.is_empty() && text.contains(&b.what)));
    let rows = f.log.get(lines).unwrap_or_default().iter().map(|r| {
        let text = failure::plain(&r.text);
        let bad = tells(&text);
        look.line(text, bad)
    });
    code_block(cx).children(rows).into_any_element()
}

fn head(run: &Run, cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    let place = [run.code.repo.as_str(), run.code.branch.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
    let asked = trf!("asked by {who}, {when}", who = run.requester_text(), when = fmt::ago(run.requested, now()));
    h_flex()
        .items_start()
        .gap(px(spacing.sm))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(spacing.xxs))
                .child(Text::new(run.label.clone()).role(TextRole::Title2))
                .child(ui::muted(place, cx))
                .child(ui::muted(asked, cx))
                .when(run.provenance == Provenance::Observed, |this| {
                    this.child(ui::muted(tr("Reported by another system: FORJEN did not supervise or measure it."), cx))
                }),
        )
        .child(ui::run_state(run, cx))
        .child(
            IconButton::new("run-close", IconName::X, tr("Close"))
                .shortcut("esc")
                .small()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CloseDetail), cx)),
        )
}

/// What can be done to it; nothing for a run that ended.
fn actions(hub: &Entity<Hub>, machine: &Machine, run: &Run, home: Option<&str>, cx: &App) -> Option<AnyElement> {
    if let Err(blocked) = ops::guard(run, home) {
        return run.is_open().then(|| ui::pending(tr("Not acted on from here"), &blocked.message(), cx).into_any_element());
    }
    let available = ops::offered(run, home);
    if available.is_empty() {
        return None;
    }
    let mut row = h_flex().gap_2().flex_wrap();
    for action in available {
        row = match action {
            Action::Priority => row.children(PRIORITIES.iter().map(|(word, _)| priority_button(hub, machine, run, word))),
            _ => row.child(action_button(hub, machine, run, action)),
        };
    }
    Some(row.into_any_element())
}

/// Opens the confirmation for `action` on `run`; nothing is sent from here.
fn ask(
    hub: &Entity<Hub>,
    machine: &Machine,
    run: &Run,
    action: Action,
    value: Option<&'static str>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let (hub, machine, run) = (hub.clone(), machine.clone(), run.clone());
    move |_, window, cx| {
        let home = hub.read(cx).home_of(&machine);
        match ops::plan_for_run(&machine, &run, home.as_deref(), action, value) {
            Ok(plan) => crate::confirm::ask(&hub, plan, window, cx),
            Err(why) => window.push_notification(gpui_kit::component::notification::Notification::warning(why), cx),
        }
    }
}

fn priority_button(hub: &Entity<Hub>, machine: &Machine, run: &Run, word: &'static str) -> Button {
    Button::new(SharedString::from(format!("priority-{word}")), trf!("Priority {word}", word = ops::priority_label(word)))
        .small()
        .outline()
        .on_click(ask(hub, machine, run, Action::Priority, Some(word)))
}

fn action_button(hub: &Entity<Hub>, machine: &Machine, run: &Run, action: Action) -> Button {
    let label = match action {
        Action::Cancel => tr("Cancel"),
        Action::Withdraw => tr("Withdraw"),
        Action::Suspend => tr("Suspend"),
        Action::Continue => tr("Continue"),
        _ => action.as_str(),
    };
    let button = Button::new(SharedString::from(format!("op-{}", action.as_str())), label).small();
    let button = if matches!(action, Action::Cancel | Action::Withdraw) { button.destructive() } else { button.outline() };
    button.on_click(ask(hub, machine, run, action, None))
}

/// What it took, in the words of who waited for it.
fn figures(run: &Run, cx: &App) -> impl IntoElement {
    let commit = format!("{}{}", fmt::short_id(&run.code.commit), if run.code.dirty { tr(", with changes not committed") } else { "" });
    v_flex()
        .gap(px(cx.prism().tokens().spacing.xxs))
        .when(run.started.is_some(), |this| this.child(ui::kv(tr("Ran for"), fmt::seconds(run.run_seconds), cx)))
        .child(ui::kv(tr("Waited for its turn"), fmt::seconds(run.queue_seconds), cx))
        .when_some(run.usage.peak_rss_mb, |this, mb| this.child(ui::kv(tr("Memory"), fmt::megabytes(mb), cx)))
        .when(!run.code.commit.is_empty(), |this| this.child(ui::kv(tr("Commit"), commit, cx)))
}

fn facts(f: &Focus, run: &Run, cx: &App) -> impl IntoElement {
    let opt = |v: Option<String>| v.unwrap_or_else(|| fmt::UNKNOWN.to_owned());
    let labels: Vec<String> = run.requester.labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let told = says_more(run, broke(f, run));
    v_flex()
        .gap_1()
        .child(ui::section(tr("Run"), cx))
        .child(ui::kv(tr("Identifier"), run.id.clone(), cx))
        .child(ui::kv(tr("Known by"), if run.provenance == Provenance::Observed { tr("another system's report") } else { tr("FORJEN ran it") }, cx))
        .child(ui::kv(tr("Working tree"), run.code.worktree.clone(), cx))
        .child(ui::kv(tr("Asked by"), format!("{} {}", run.requester.kind, run.requester.name), cx))
        .when(!run.requester.session.is_empty(), |this| this.child(ui::kv(tr("Session (digest)"), run.requester.session.clone(), cx)))
        .when(!labels.is_empty(), |this| this.child(ui::kv(tr("Labels"), labels.join(" "), cx)))
        .child(ui::kv(
            tr("Exit code · signal"),
            format!("{} · {}", opt(run.exit_code.map(|c| c.to_string())), opt(run.signal.map(|s| s.to_string()))),
            cx,
        ))
        .child(ui::kv(tr("Profile · workers"), format!("{} · {}", run.profile, opt(run.workers.map(|w| w.to_string()))), cx))
        .child(ui::kv(tr("Memory reserved"), fmt::opt_megabytes(run.memory_mb), cx))
        .child(ui::kv(tr("Processor time"), fmt::opt_seconds(run.usage.cpu_seconds), cx))
        .child(ui::kv(tr("Priority · attempt"), format!("{} · {}", ops::priority_label(&ops::priority_word(run.priority)), run.attempt), cx))
        .when(run.usage.pressure_seconds.is_some(), |this| {
            this.child(ui::kv(tr("Short of memory for"), fmt::opt_seconds(run.usage.pressure_seconds), cx))
        })
        .child(ui::kv(tr("Cleanup"), run.cleanup.clone(), cx))
        .when_some(run.reused_from.clone(), |this, r| this.child(ui::kv(tr("Reused proof of"), fmt::short_id(&r).to_owned(), cx)))
        .when_some(run.retry_of.clone(), |this, r| this.child(ui::kv(tr("Retry of"), fmt::short_id(&r).to_owned(), cx)))
        .when(f.duplicates_dropped > 0, |this| this.child(ui::kv(tr("Log lines received twice"), f.duplicates_dropped.to_string(), cx)))
        .children(f.explanation.value().map(|e| explained(e, told, cx)))
        .children(f.explanation.problem().map(|p| ui::problem(p, cx)))
}

/// What FORJEN holds about how it ended, a line each.
fn evidence(e: &Explanation, cx: &App) -> impl IntoElement {
    v_flex()
        .children(e.evidence.iter().map(|t| ui::muted(t.clone(), cx)))
        .children(e.waits.iter().map(|w| ui::muted(trf!("Waited {time}: {reason}", time = fmt::seconds(w.seconds), reason = w.reason), cx)))
}

/// The rest of the explanation; its evidence too, unless it was told above.
fn explained(e: &Explanation, told: bool, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .when(!told, |this| this.child(ui::section(tr("What FORJEN recorded"), cx)).child(ui::muted(e.verdict.clone(), cx)).child(evidence(e, cx)))
        .when(!e.neighbours.is_empty(), |this| {
            this.child(ui::section(tr("Ran at the same time"), cx)).children(e.neighbours.iter().take(8).map(|n| {
                ui::kv(
                    format!("{} ({})", n.label, n.state),
                    trf!("{time} together · {memory}", time = fmt::seconds(n.overlap_seconds), memory = fmt::opt_megabytes(n.peak_rss_mb)),
                    cx,
                )
            }))
        })
        .children(ui::unknowns(&e.unknown, cx))
}

fn events(d: &RunDetail, cx: &App) -> Option<Div> {
    let start = d.events.first()?.at;
    let rows = d.events.iter().map(|e| ui::kv(e.kind.clone(), format!("+{}", fmt::seconds(e.at - start)), cx));
    Some(v_flex().gap_1().child(ui::section(tr("Events"), cx)).children(rows))
}

fn child_row(machine: &Machine, run: &Run, cx: &App) -> impl IntoElement {
    let action = OpenRun { machine: machine.name().to_owned(), id: run.id.clone() };
    h_flex()
        .id(SharedString::from(format!("child-{}", run.id)))
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
        .child(ui::run_state(run, cx))
        .child(ui::body(run.label.clone(), cx))
}

/// What the follow of the log is doing, in words.
fn follow_status(f: &Focus, cx: &App) -> Option<AnyElement> {
    let (text, tone) = match f.follow {
        Follow::Running => (tr("following live").to_owned(), Tone::Good),
        Follow::Wanted => (tr("starting to follow").to_owned(), Tone::Info),
        Follow::Waiting { attempt } => {
            (trf!("connection lost: reconnecting (attempt {attempt} of {total})", attempt = attempt, total = RECONNECTS), Tone::Warn)
        }
        Follow::GaveUp => (tr("could not follow the log: reopen the run to try again").to_owned(), Tone::Bad),
        Follow::Idle | Follow::Ended => return None,
    };
    Some(ui::status(text, tone, cx).into_any_element())
}
