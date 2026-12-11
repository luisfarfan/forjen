//! Executions: the queue and the history of a machine, a run's detail, its explanation and its log as
//! it is written. Every action on a run is planned, shown and confirmed before it is sent.

use std::sync::Arc;

use forjen_desktop_core::fmt;
use forjen_desktop_core::history::Filter;
use forjen_desktop_core::model::run::{Outcome, Provenance, Run};
use forjen_desktop_core::ops::{self, PRIORITIES};
use forjen_desktop_core::request::{Action, Machine};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableEvent, TableState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, IconName, ToHsla as _};

use crate::actions::OpenRun;
use crate::hub::{Focus, Hub, kind_of};
use crate::state::focus::{Follow, RECONNECTS};
use crate::ui::{self, Tone};
use gpui_kit::component::WindowExt as _;

const COLUMNS: [(&str, &str, f32); 8] = [
    ("state", "State", 170.),
    ("run", "Run", 200.),
    ("repo", "Repository · branch", 240.),
    ("who", "Who", 150.),
    ("requested", "Asked", 90.),
    ("queue", "Queue", 80.),
    ("time", "Run time", 90.),
    ("rss", "Peak RSS", 90.),
];

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// The rows of the table: the runs that pass the filter, shared with the history.
pub struct RunTable {
    rows: Vec<Arc<Run>>,
    loading: bool,
}

impl TableDelegate for RunTable {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let (key, name, width) = COLUMNS[ix];
        let column = Column::new(key, name).width(px(width));
        if ix >= 5 { column.text_right() } else { column }
    }

    fn loading(&self, _: &App) -> bool {
        self.loading && self.rows.is_empty()
    }

    fn render_td(&mut self, row: usize, col: usize, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let Some(run) = self.rows.get(row) else { return div().into_any_element() };
        let text = |t: String| ui::body_child(cx).truncate().child(t).into_any_element();
        match col {
            0 => h_flex()
                .gap_1()
                .child(ui::run_state(run, cx))
                .when(run.provenance == Provenance::Observed, |this| this.child(ui::pill("obs", Tone::Info, cx)))
                .into_any_element(),
            1 => text(if run.check.is_empty() { run.label.clone() } else { format!("{} ({})", run.label, run.check) }),
            2 => text(if run.code.branch.is_empty() { run.code.repo.clone() } else { format!("{} · {}", run.code.repo, run.code.branch) }),
            3 => text(run.requester_text()),
            4 => text(fmt::ago(run.requested, now())),
            5 => text(fmt::seconds(run.queue_seconds)),
            6 => text(if run.started.is_some() { fmt::seconds(run.run_seconds) } else { fmt::UNKNOWN.into() }),
            _ => text(fmt::opt_megabytes(run.usage.peak_rss_mb)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let run = self.rows.get(row)?;
        Some(
            match col {
                0 => run.state_text().to_owned(),
                1 => run.label.clone(),
                2 => run.code.repo.clone(),
                3 => run.requester_text(),
                _ => return None,
            }
            .into(),
        )
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        ui::empty(
            IconName::Inbox,
            "No runs",
            "Nothing in this history matches. FORJEN records a run for every `forjen run`, verification and observed CI job.",
            cx,
        )
    }
}

pub struct Executions {
    hub: Entity<Hub>,
    search: Entity<InputState>,
    outcome: Option<Outcome>,
    provenance: Option<Provenance>,
    table: Entity<TableState<RunTable>>,
    seen: (u64, usize, Option<String>),
    _subscriptions: Vec<Subscription>,
}

impl Executions {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by id, label, repository, branch, agent, task…"));
        let table = cx.new(|cx| TableState::new(RunTable { rows: vec![], loading: true }, window, cx).col_movable(false).sortable(false));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.rebuild(cx);
                }
            }),
            cx.subscribe_in(&table, window, |this, table, event, _, cx| {
                if let TableEvent::SelectRow(ix) = event {
                    let id = table.read(cx).delegate().rows.get(*ix).map(|r| r.id.clone());
                    if let Some(id) = id {
                        let machine = this.hub.read(cx).selected_machine.clone();
                        this.hub.update(cx, |hub, cx| hub.select_run(machine, id, cx));
                    }
                }
            }),
            cx.observe(&hub, |this, _, cx| this.sync(cx)),
        ];
        Executions { hub, search, outcome: None, provenance: None, table, seen: (u64::MAX, 0, None), _subscriptions: subscriptions }
    }

    fn filter(&self, cx: &App) -> Filter {
        let hub = self.hub.read(cx);
        Filter {
            text: self.search.read(cx).value().to_string(),
            outcome: self.outcome,
            provenance: self.provenance,
            repo: None,
            // With an organization chosen, its repositories' runs, unless the person asked for every one.
            repos: if hub.runs_every_org { None } else { org_repos(hub) },
        }
    }

    /// Rebuilds the rows when the history changed: a revision that did not move costs nothing.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let machine = hub.selected_machine.clone();
        let revision = hub.histories.get(&machine).map_or(0, |h| h.history.revision());
        let key = (revision, machine_key(&machine), scope_key(hub));
        if key != self.seen {
            self.rebuild(cx);
        } else {
            cx.notify();
        }
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter(cx);
        let hub = self.hub.read(cx);
        let machine = hub.selected_machine.clone();
        let (rows, revision, loading) = match hub.histories.get(&machine) {
            Some(h) => {
                (h.history.select(&filter).into_iter().map(|i| h.history.runs()[i].clone()).collect(), h.history.revision(), h.load.is_loading())
            }
            None => (vec![], 0, true),
        };
        self.seen = (revision, machine_key(&machine), scope_key(hub));
        self.table.update(cx, |t, cx| {
            t.delegate_mut().rows = rows;
            t.delegate_mut().loading = loading;
            t.refresh(cx);
        });
        cx.notify();
    }

    fn set_outcome(&mut self, outcome: Option<Outcome>, cx: &mut Context<Self>) {
        self.outcome = outcome;
        self.rebuild(cx);
    }

    fn set_machine(&mut self, machine: Machine, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.selected_machine = machine.clone();
            hub.focus = None;
            hub.ensure_history(&machine, false, cx);
            hub.schedule(cx);
        });
        self.rebuild(cx);
    }

    fn toolbar(&self, hub: &Hub, cx: &Context<Self>) -> impl IntoElement {
        let machines = hub.machines().into_iter().map(|m| {
            let selected = m == hub.selected_machine;
            Button::new(SharedString::from(format!("machine-{}", m.name())), m.name().to_owned())
                .small()
                .when(selected, |b| b.primary())
                .when(!selected, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| this.set_machine(m.clone(), cx)))
        });
        let outcomes = [
            (None, "All"),
            (Some(Outcome::Active), "Running"),
            (Some(Outcome::Waiting), "Waiting"),
            (Some(Outcome::Failed), "Failed"),
            (Some(Outcome::Stopped), "Stopped or cancelled"),
            (Some(Outcome::Passed), "Passed"),
        ];
        let chips = outcomes.into_iter().map(|(o, label)| {
            let selected = self.outcome == o;
            Button::new(SharedString::from(format!("outcome-{label}")), label)
                .small()
                .when(selected, |b| b.primary())
                .when(!selected, |b| b.outline())
                .on_click(cx.listener(move |this, _, _, cx| this.set_outcome(o, cx)))
        });
        let observed = self.provenance == Some(Provenance::Observed);
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(ui::muted("Machine", cx))
                    .children(machines)
                    .when_some(hub.org.name(), |this, org| {
                        let every = hub.runs_every_org;
                        this.child(ui::muted("Repositories", cx))
                            .child(
                                Button::new("runs-scope-org", format!("{org}'s"))
                                    .small()
                                    .when(!every, |b| b.primary())
                                    .when(every, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hub.update(cx, |hub, cx| {
                                            hub.runs_every_org = false;
                                            cx.notify();
                                        });
                                        this.rebuild(cx);
                                    })),
                            )
                            .child(
                                Button::new("runs-scope-all", "Every organization")
                                    .small()
                                    .when(every, |b| b.primary())
                                    .when(!every, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hub.update(cx, |hub, cx| {
                                            hub.runs_every_org = true;
                                            cx.notify();
                                        });
                                        this.rebuild(cx);
                                    })),
                            )
                    })
                    .child(div().flex_1())
                    // Wraps under the controls when the window is narrow, never clipped.
                    .child(self.history_note(hub, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(380.)).child(Input::new(&self.search).small().cleanable(true)))
                    .children(chips)
                    .child(
                        Button::new("observed", "Observed only").small().when(observed, |b| b.primary()).when(!observed, |b| b.outline()).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.provenance = if observed { None } else { Some(Provenance::Observed) };
                                this.rebuild(cx);
                            }),
                        ),
                    ),
            )
    }

    fn history_note(&self, hub: &Hub, cx: &Context<Self>) -> impl IntoElement {
        let machine = hub.selected_machine.clone();
        let Some(h) = hub.histories.get(&machine) else { return h_flex() };
        let shown = self.table.read(cx).delegate().rows.len();
        let m = machine.clone();
        h_flex()
            .gap_2()
            .items_center()
            .child(ui::freshness(&h.load, forjen_desktop_core::cadence::max_age(kind_of(&machine)), cx))
            .child(ui::muted(format!("showing {} of the {} newest runs", fmt::count(shown as u64), fmt::count(h.history.len() as u64)), cx))
            .child(ui::muted(
                if h.complete {
                    "whole history".to_owned()
                } else if h.cursors {
                    "older runs can be loaded".to_owned()
                } else {
                    "older runs can be loaded (this FORJEN reads them by asking for more)".to_owned()
                },
                cx,
            ))
            .when(h.let_go > 0 || h.history.len() >= crate::state::histories::HELD, |this| {
                this.child(ui::pill(
                    format!("holding the newest {}: filter by repository or state to look further", fmt::count(h.history.len() as u64)),
                    Tone::Warn,
                    cx,
                ))
            })
            .when(!h.complete && h.history.len() < crate::state::histories::HELD, |this| {
                this.child(
                    Button::new("more", "Load older")
                        .small()
                        .outline()
                        .loading(h.paging)
                        .on_click(cx.listener(move |this, _, _, cx| this.hub.update(cx, |hub, cx| hub.histories.load_more(&m, &mut hub.reader, cx)))),
                )
            })
            .when_some(h.load.problem(), |this, p| this.child(ui::pill(p.message(), Tone::Bad, cx)))
    }
}

/// The names of the chosen organization's repositories, once its harness was read; `None` without one.
fn org_repos(hub: &Hub) -> Option<std::collections::BTreeSet<String>> {
    hub.org.selected.as_ref()?;
    Some(crate::state::org::in_view(hub)?.into_iter().map(|r| r.name).collect())
}

/// What the organization filter depends on: the organization, and whether its repositories are known.
fn scope_key(hub: &Hub) -> Option<String> {
    hub.org.name().map(|n| format!("{n}:{}:{}", hub.org.docs.status.value().map_or(0, |s| s.repos.len()), hub.runs_every_org))
}

fn machine_key(machine: &Machine) -> usize {
    match machine {
        Machine::Local => 0,
        Machine::Remote(name) => 1 + name.len() + name.bytes().map(usize::from).sum::<usize>(),
    }
}

impl Render for Executions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub_entity = self.hub.clone();
        let hub = hub_entity.read(cx);
        let toolbar = self.toolbar(hub, cx);
        let table = DataTable::new(&self.table).stripe(true).small();
        let detail = hub.focus.as_ref().map(|f| detail(&hub_entity, f, cx));
        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .child(ui::header(
                "Runs",
                "Every check FORJEN ran or saw on the chosen machine, newest first. Select a run to see why it waited, what it used and, while it waits or runs, to change its priority or stop it. \"obs\" marks a run started outside FORJEN: only observed, not measured.",
                cx,
            ))
            .child(toolbar)
            .child(
            div().flex_1().min_h(px(400.)).h(px(640.)).child(
                h_resizable("executions")
                    .child(resizable_panel().child(div().size_full().child(table)))
                    .when_some(detail, |this, d| this.child(resizable_panel().size(px(480.)).size_range(px(360.)..px(900.)).child(d))),
            ),
        )
    }
}

fn detail(hub: &Entity<Hub>, f: &Focus, cx: &App) -> AnyElement {
    let body = ui::source(&f.detail, cx, |d| {
        let run = &d.run;
        v_flex()
            .gap_3()
            .child(head(run, cx))
            .child(actions(hub, &f.machine, run, hub.read(cx).home_of(&f.machine).as_deref(), cx))
            .child(facts(run, cx))
            .child(ui::source(&f.explanation, cx, |e| explanation(e, cx).into_any_element()))
            .when(!d.children.is_empty(), |this| {
                this.child(ui::section("Runs it started", cx)).children(d.children.iter().map(|c| child_row(&f.machine, c, cx)))
            })
            .when(!d.events.is_empty(), |this| {
                let start = d.events.first().map_or(0.0, |e| e.at);
                this.child(ui::section("Events", cx))
                    .children(d.events.iter().map(|e| ui::kv(e.kind.clone(), format!("+{}", fmt::seconds(e.at - start)), cx)))
            })
            .into_any_element()
    });
    v_flex()
        .id("run-detail")
        .size_full()
        .overflow_y_scroll()
        .p_4()
        .gap_3()
        .border_l_1()
        .border_color(ui::separator_color(cx))
        .child(body)
        .child(log(hub, f, cx))
        .into_any_element()
}

fn head(run: &Run, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::title_child(cx).child(run.label.clone()))
                .child(ui::run_state(run, cx))
                .child(ui::provenance(run, cx)),
        )
        .child(ui::mono_muted(run.id.clone(), cx))
        .when(!run.reason.is_empty(), |this| this.child(ui::muted(run.reason.clone(), cx)))
        .when(run.provenance == Provenance::Observed, |this| {
            this.child(ui::muted("Reported by another system: FORJEN did not supervise or measure it.", cx))
        })
}

fn actions(hub: &Entity<Hub>, machine: &Machine, run: &Run, home: Option<&str>, cx: &App) -> AnyElement {
    if let Err(blocked) = ops::guard(run, home) {
        return ui::pending("Not acted on from here", &blocked.message(), cx).into_any_element();
    }
    let available = ops::offered(run, home);
    if available.is_empty() {
        let retry = if run.machine_failure() { "The machine failed, not the change: running it again is right. " } else { "" };
        return ui::pending(
            "No operation applies",
            &format!("{retry}A finished run cannot be changed. Retrying from here needs a retry operation in the engine-operation contract (pending, see docs/contract-extensions.md)."),
            cx,
        )
        .into_any_element();
    }
    let mut row = h_flex().gap_2().flex_wrap();
    for action in available {
        row = match action {
            Action::Priority => row.children(PRIORITIES.iter().map(|(word, _)| priority_button(hub, machine, run, word))),
            _ => row.child(action_button(hub, machine, run, action)),
        };
    }
    row.into_any_element()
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
    Button::new(SharedString::from(format!("priority-{word}")), format!("Priority {word}")).small().outline().on_click(ask(
        hub,
        machine,
        run,
        Action::Priority,
        Some(word),
    ))
}

fn action_button(hub: &Entity<Hub>, machine: &Machine, run: &Run, action: Action) -> Button {
    let label = match action {
        Action::Cancel => "Cancel",
        Action::Withdraw => "Withdraw",
        Action::Suspend => "Suspend",
        Action::Continue => "Continue",
        _ => action.as_str(),
    };
    let button = Button::new(SharedString::from(format!("op-{}", action.as_str())), label).small();
    let button = if matches!(action, Action::Cancel | Action::Withdraw) { button.destructive() } else { button.outline() };
    button.on_click(ask(hub, machine, run, action, None))
}

fn facts(run: &Run, cx: &App) -> impl IntoElement {
    let opt = |v: Option<String>| v.unwrap_or_else(|| fmt::UNKNOWN.to_owned());
    let labels: Vec<String> = run.requester.labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
    v_flex()
        .gap_1()
        .child(ui::section("Code", cx))
        .child(ui::kv("Repository", run.code.repo.clone(), cx))
        .child(ui::kv("Branch", format!("{}{}", run.code.branch, if run.code.dirty { " (uncommitted changes)" } else { "" }), cx))
        .child(ui::kv("Commit", fmt::short_id(&run.code.commit).to_owned(), cx))
        .child(ui::kv("Working tree", run.code.worktree.clone(), cx))
        .child(ui::section("Who asked", cx))
        .child(ui::kv("Requester", format!("{} {}", run.requester.kind, run.requester.name), cx))
        .when(!run.requester.session.is_empty(), |this| this.child(ui::kv("Session (digest)", run.requester.session.clone(), cx)))
        .when(!labels.is_empty(), |this| this.child(ui::kv("Labels (task, plan, worker…)", labels.join(" "), cx)))
        .child(ui::section("Admission and use", cx))
        .child(ui::kv(
            "Profile · workers · memory",
            format!("{} · {} · {}", run.profile, opt(run.workers.map(|w| w.to_string())), fmt::opt_megabytes(run.memory_mb)),
            cx,
        ))
        .child(ui::kv("Priority · attempt", format!("{} · {}", ops::priority_word(run.priority), run.attempt), cx))
        .child(ui::kv("Queue · run", format!("{} · {}", fmt::seconds(run.queue_seconds), fmt::seconds(run.run_seconds)), cx))
        .child(ui::kv("Exit · signal", format!("{} · {}", opt(run.exit_code.map(|c| c.to_string())), opt(run.signal.map(|s| s.to_string()))), cx))
        .child(ui::kv("Peak RSS · CPU", format!("{} · {}", fmt::opt_megabytes(run.usage.peak_rss_mb), fmt::opt_seconds(run.usage.cpu_seconds)), cx))
        .when(run.usage.pressure_seconds.is_some(), |this| {
            this.child(ui::kv("Under memory pressure", fmt::opt_seconds(run.usage.pressure_seconds), cx))
        })
        .child(ui::kv("Cleanup", run.cleanup.clone(), cx))
        .when_some(run.reused_from.clone(), |this, r| this.child(ui::kv("Reused proof of", fmt::short_id(&r).to_owned(), cx)))
        .when_some(run.retry_of.clone(), |this, r| this.child(ui::kv("Retry of", fmt::short_id(&r).to_owned(), cx)))
        .children(ui::unknowns(&run.usage.unmeasured, cx))
}

fn explanation(e: &forjen_desktop_core::model::run::Explanation, cx: &App) -> impl IntoElement {
    let bullet = |t: &String, tone: Tone| {
        h_flex()
            .gap_2()
            .items_start()
            .child(div().mt(px(7.)).size_1p5().rounded_full().flex_shrink_0().bg(ui::tone_color(tone, cx)))
            .child(ui::body_child(cx).flex_1().min_w_0().child(t.clone()))
    };
    v_flex()
        .gap_1()
        .child(ui::section("Why it ended so", cx))
        .child(ui::strong_child(cx).child(e.verdict.clone()))
        .children(e.evidence.iter().map(|t| bullet(t, Tone::Info)))
        .when(!e.waits.is_empty(), |this| this.children(e.waits.iter().map(|w| ui::kv(format!("waited: {}", w.reason), fmt::seconds(w.seconds), cx))))
        .when(!e.neighbours.is_empty(), |this| {
            this.child(ui::section("Overlapping runs", cx)).children(e.neighbours.iter().take(8).map(|n| {
                ui::kv(
                    format!("{} ({})", n.label, n.state),
                    format!("{} together · {}", fmt::seconds(n.overlap_seconds), fmt::opt_megabytes(n.peak_rss_mb)),
                    cx,
                )
            }))
        })
        .when(!e.unknown.is_empty(), |this| this.child(ui::section("Not known", cx)).children(e.unknown.iter().map(|t| bullet(t, Tone::Muted))))
}

fn child_row(machine: &Machine, run: &Run, cx: &App) -> impl IntoElement {
    let action = OpenRun { machine: machine.name().to_owned(), id: run.id.clone() };
    h_flex()
        .id(SharedString::from(format!("child-{}", run.id)))
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
        .child(ui::run_state(run, cx))
        .child(ui::body_child(cx).child(run.label.clone()))
}

/// What the follow of the log is doing, in words.
fn follow_status(f: &Focus, cx: &App) -> Option<AnyElement> {
    let (text, tone) = match f.follow {
        Follow::Running => ("following live".to_owned(), Tone::Good),
        Follow::Wanted => ("starting to follow".to_owned(), Tone::Info),
        Follow::Waiting { attempt } => (format!("connection lost: reconnecting (attempt {attempt} of {RECONNECTS})"), Tone::Warn),
        Follow::GaveUp => ("could not follow the log: reopen the run to try again".to_owned(), Tone::Bad),
        Follow::Idle | Follow::Ended => return None,
    };
    Some(ui::status(text, tone, cx).into_any_element())
}

fn log(hub: &Entity<Hub>, f: &Focus, cx: &App) -> impl IntoElement {
    let count = f.log.len();
    let prism = cx.prism();
    let (red, fg) = (prism.colors().danger.text.hsla(), prism.colors().text.hsla());
    let mono = prism.mono_font();
    let mono_size = px(prism.tokens().typography.mono.size);
    let hub = hub.clone();
    let exact = if f.offsets {
        "positions: no line lost or repeated across reconnections"
    } else {
        "this FORJEN gives no positions: the log is followed from its beginning"
    };
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::section("Log", cx))
                .children(follow_status(f, cx))
                .child(div().flex_1())
                .when(f.duplicates_dropped > 0, |this| this.child(ui::muted(format!("{} repeated dropped", f.duplicates_dropped), cx)))
                .child(ui::muted(format!("{count} lines"), cx)),
        )
        .when(f.follow != Follow::Idle, |this| this.child(ui::muted(exact, cx)))
        .child(match (&f.log_state, count) {
            (s, 0) if s.problem().is_some() => ui::problem(s.problem().expect("checked"), cx).into_any_element(),
            (_, 0) => ui::muted("No log was kept for this run, or it printed nothing.", cx).into_any_element(),
            _ => {
                div()
                    .h(px(320.))
                    .rounded(ui::radius(cx))
                    .bg(ui::code_fill(cx))
                    .p_2()
                    .child(
                        // Rows read the hub's log directly: nothing is copied on each frame.
                        uniform_list("log-lines", count, move |range, _, cx| {
                            let log = hub.read(cx).focus.as_ref().map(|f| &f.log);
                            range
                                .filter_map(|i| log.and_then(|l| l.get(i)))
                                .map(|r| {
                                    let err = matches!(r.stream.as_str(), "err" | "stderr");
                                    let gap = r.stream == "gap";
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(mono_size)
                                        .whitespace_nowrap()
                                        .text_color(if err || gap { red } else { fg })
                                        .child(if gap {
                                            SharedString::from(format!("[forjen: {}]", r.text))
                                        } else {
                                            SharedString::from(r.text.clone())
                                        })
                                })
                                .collect()
                        })
                        .h_full(),
                    )
                    .into_any_element()
            }
        })
}
