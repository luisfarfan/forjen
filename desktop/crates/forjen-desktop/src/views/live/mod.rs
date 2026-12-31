//! Live: what is being worked on now, by whom, how far each change has come and what it needs. A piece of
//! work is a card with a line per repository; the panel tells the story of the one selected. Everything
//! shown is in the `live-flow` FORJEN printed ([`board`]).

mod panel;
mod track;

use forjen_desktop_core::brief;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use forjen_contract::live::{LiveFlow, LiveNode};
use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{self, later, tr, trn};
use forjen_desktop_core::live::board::{self, Board, Group, Part, Work};
use forjen_desktop_core::source::Source;
use forjen_desktop_core::trf;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Icon, IconName, Text, TextRole, Tone as Ink};

use crate::actions::{CloseDetail, Module, OpenRun};
use crate::hub::Hub;
use crate::ui::{self, Tone};

/// The width from which a window has room for the panel beside the work.
pub(super) const PANEL_FROM: Pixels = px(1160.);
pub(super) const PANEL: Pixels = px(360.);
const REPO: Pixels = px(168.);
const MINUTE: Duration = Duration::from_secs(60);
/// How long something that changed is said to have just changed, in seconds.
const JUST: f64 = 120.;
/// Repositories a card lists, and rows a list shows, until all are asked for.
const PARTS: usize = 4;
const ROWS: usize = 6;
const SEARCH_HINT: &str = later("Find a change or a repository");

/// What is drawn, and what it was made from: made again only when that changes.
struct Drawn {
    revision: u64,
    lang: i18n::Lang,
    flow: Arc<LiveFlow>,
    board: Board,
}

pub struct LiveView {
    hub: Entity<Hub>,
    drawn: Option<Rc<Drawn>>,
    /// The part that is open in the panel.
    selected: Option<String>,
    /// The cards and lists that show everything they have.
    open: std::collections::BTreeSet<String>,
    search: Entity<InputState>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Whether its screen was shown at the last look: it takes the keyboard when it opens.
    shown: bool,
    /// What had the keyboard then, to give it back to.
    before: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

/// What is laid out down the screen, and which parts each block shows: for the keyboard to go through.
#[derive(Default)]
struct Blocks {
    drawn: Vec<AnyElement>,
    parts: Vec<(usize, String)>,
}

fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.)
}

fn ago(at: f64) -> String {
    fmt::ago(at, now())
}

fn node<'a>(flow: &'a LiveFlow, id: &str) -> Option<&'a LiveNode> {
    flow.nodes.iter().find(|n| n.id == id)
}

fn repos(work: &Work) -> String {
    let mut names: Vec<String> = work.parts.iter().map(|p| p.repo.clone()).collect();
    names.dedup();
    forjen_desktop_core::brief::names(&names)
}

impl LiveView {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr(SEARCH_HINT)));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe_in(&hub, window, Self::on_hub),
        ];
        // Ages are said in words, and go on when nothing else happens.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(MINUTE).await;
                if this.update(cx, |this, cx| this.shown.then(|| cx.notify())).is_err() {
                    return;
                }
            }
        })
        .detach();
        LiveView {
            hub,
            drawn: None,
            selected: None,
            open: Default::default(),
            search,
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            shown: false,
            before: None,
            _subscriptions: subscriptions,
        }
    }

    fn on_hub(&mut self, hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) {
        let shown = hub.read(cx).module == Module::Live;
        match (std::mem::replace(&mut self.shown, shown), shown) {
            (false, true) => {
                self.before = window.focused(cx);
                self.focus.focus(window, cx);
            }
            // The keyboard is not left on what is no longer drawn: nothing would hear it.
            (true, false) if self.focus.contains_focused(window, cx) || self.search.focus_handle(cx).is_focused(window) => {
                if let Some(before) = self.before.take() {
                    before.focus(window, cx);
                }
            }
            _ => {}
        }
        if self.drawn.as_ref().is_none_or(|d| d.revision != hub.read(cx).live.revision || d.lang != i18n::lang()) {
            cx.notify();
        }
    }

    /// The board of the document held, made again only when the document or the language changed.
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drawn.as_ref().is_some_and(|d| d.lang != i18n::lang()) {
            self.search.update(cx, |s, cx| s.set_placeholder(tr(SEARCH_HINT), window, cx));
        }
        let live = &self.hub.read(cx).live;
        let Some(flow) = live.flow.value().cloned() else {
            (self.drawn, self.selected) = (None, None);
            return;
        };
        if self.drawn.as_ref().is_some_and(|d| d.revision == live.revision && d.lang == i18n::lang()) {
            return;
        }
        let board = board::build(&flow);
        self.selected.take_if(|id| board.part(id).is_none());
        self.drawn = Some(Rc::new(Drawn { revision: live.revision, lang: i18n::lang(), flow, board }));
    }

    fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected = id;
        cx.notify();
    }

    fn back(&mut self, _: &CloseDetail, _: &mut Window, cx: &mut Context<Self>) {
        self.select(None, cx);
    }

    /// Up and down through what is shown.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(drawn) = self.drawn.clone() else { return };
        let parts = self.blocks(&drawn, cx).parts;
        let here = self.selected.as_ref().and_then(|id| parts.iter().position(|(_, p)| p == id));
        let next = match here {
            None => 0,
            Some(at) if down => at + 1,
            Some(at) => at.saturating_sub(1),
        };
        if let Some((block, id)) = parts.get(next) {
            self.scroll.scroll_to_item(*block);
            self.select(Some(id.clone()), cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "down" => self.step(true, cx),
            "up" => self.step(false, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Whether something of this part changed while a person looks.
    fn just_changed(&self, work: &Work, part: &Part, cx: &App) -> bool {
        let since = now() - JUST;
        let live = &self.hub.read(cx).live;
        live.changes
            .iter()
            .take_while(|c| c.at >= since)
            .any(|c| c.id == part.id || c.id == work.id || part.checks.contains(&c.id) || part.proposed.contains(&c.id))
    }

    fn blocks(&self, drawn: &Drawn, cx: &Context<Self>) -> Blocks {
        let mut out = Blocks::default();
        let search = self.search.read(cx).value().to_string();
        let of = |group: Group| drawn.board.of(group).filter(|w| w.matches(&search)).collect::<Vec<_>>();
        out.drawn.push(self.headline(&drawn.board, cx).into_any_element());
        for (group, one, many, says) in [
            (Group::NeedsYou, later("Needs you"), later("Need you"), tr("Stopped until somebody acts.")),
            (Group::Working, later("Moving on its own"), later("Moving on their own"), tr("Somebody is on it, or a check is running.")),
        ] {
            let work = of(group);
            if !work.is_empty() {
                let title = tr(if work.len() == 1 { one } else { many });
                out.drawn.push(heading(title, work.len(), says, cx).into_any_element());
            }
            for one in work {
                self.card(one, drawn, &mut out, cx);
            }
        }
        let mut stopped = of(Group::Stopped);
        if self.open.contains("stopped") {
            stopped.extend(drawn.board.older.iter().filter(|w| w.matches(&search)));
        }
        let older = drawn.board.older.iter().filter(|w| w.matches(&search)).count();
        self.list("stopped", (tr("Left halfway"), tr("Not merged, and nobody is on it.")), &stopped, older, &mut out, cx);
        self.list("merged", (tr("Merged in the last day"), ""), &of(Group::Merged), 0, &mut out, cx);
        if out.drawn.len() == 1 {
            let (title, body) = if search.trim().is_empty() {
                (tr("Nothing under way"), tr("No session and no change that is not merged were seen here."))
            } else {
                (tr("Nothing matches"), tr("No change and no repository here is called that."))
            };
            out.drawn.push(ui::empty(IconName::Inbox, title, body, cx).into_any_element());
        }
        out.drawn.push(foot(drawn, cx).into_any_element());
        out
    }

    /// The answer, in the largest type of the screen.
    fn headline(&self, board: &Board, cx: &App) -> impl IntoElement {
        let spacing = cx.prism().tokens().spacing;
        let count = |group| board.of(group).count();
        let (needs, working) = (count(Group::NeedsYou), count(Group::Working));
        let title = match (needs, working) {
            (0, 0) => tr("Nothing is moving right now").to_string(),
            (0, n) => trn(n, "{n} change is moving, and nothing needs you", "{n} changes are moving, and nothing needs you"),
            (n, _) => trn(n, "{n} thing needs you", "{n} things need you"),
        };
        let said = said_of_the_rest(needs, working, count(Group::Stopped), count(Group::Merged));
        let live = &self.hub.read(cx).live;
        let (word, tone) = match (&live.flow, live.following()) {
            (Source::Ready(_), true) => (tr("Live"), Tone::Good),
            _ if live.started() => (tr("Reading…"), Tone::Info),
            _ => (tr("Not live: as last read"), Tone::Warn),
        };
        h_flex()
            .items_start()
            .gap(px(spacing.lg))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(spacing.xs))
                    .child(Text::new(title).role(TextRole::Title1))
                    .children((!said.is_empty()).then(|| ui::lead(said, cx))),
            )
            .child(
                v_flex()
                    .w(px(240.))
                    .flex_shrink_0()
                    .items_end()
                    .gap(px(spacing.sm))
                    .child(ui::status(word, tone, cx))
                    .child(div().w_full().child(ui::field(&self.search, cx).cleanable(true))),
            )
    }

    /// A piece of work somebody has to look at or is on: who, and a line per repository.
    fn card(&self, work: &Work, drawn: &Drawn, out: &mut Blocks, cx: &Context<Self>) {
        let spacing = cx.prism().tokens().spacing;
        let block = out.drawn.len();
        let needs = work.group == Group::NeedsYou;
        let all = self.open.contains(&work.id) || work.parts.len() <= PARTS + 1;
        let shown = if all { work.parts.len() } else { PARTS };
        let icon = match work.group {
            Group::NeedsYou => Icon::new(IconName::TriangleAlert).color(Tone::Bad.status().colors(cx).base),
            _ => Icon::new(IconName::Bot).color(Tone::Info.status().colors(cx).base),
        };
        let mark = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded_full()
            .bg(ui::tone_color(if needs { Tone::Bad } else { Tone::Info }, cx).opacity(0.12))
            .child(icon.size(18.));
        let who = if needs { work.needs.clone() } else { work.who.clone() };
        let head = h_flex()
            .gap(px(spacing.md))
            .items_center()
            .px(px(spacing.lg))
            .py(px(spacing.md))
            .child(mark)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(Text::new(work.title.clone()).role(TextRole::Title3))
                    .child(Text::new(who).role(TextRole::Callout).tone(if needs { Ink::Danger } else { Ink::Secondary })),
            )
            .child(div().flex_shrink_0().child(ui::caption(ago(work.at), cx)))
            .children(node(&drawn.flow, &work.id).filter(|_| work.parts.is_empty()).and_then(|n| goes(("live-go", block), n)));
        let mut card = v_flex().child(head);
        if !work.parts.is_empty() {
            card = card.child(track::names(REPO, cx));
        }
        for part in &work.parts[..shown] {
            card = card.child(self.line(work, part, out.parts.len(), cx));
            out.parts.push((block, part.id.clone()));
        }
        let mut rest = Vec::new();
        if work.merged > 0 {
            rest.push(trn(work.merged, "{n} other part already merged", "{n} other parts already merged"));
        }
        let hidden = work.parts.len() - shown;
        if hidden > 0 || !rest.is_empty() {
            let id = work.id.clone();
            card = card.child(
                h_flex()
                    .items_center()
                    .gap(px(spacing.md))
                    .px(px(spacing.lg))
                    .py(px(spacing.xs))
                    .border_t_1()
                    .border_color(ui::separator_color(cx))
                    .when(hidden > 0, |row| {
                        row.child(self.more(("live-more", block), trn(hidden, "Show {n} more repository", "Show {n} more repositories"), id, cx))
                    })
                    .children(rest.into_iter().map(|text| ui::caption(text, cx))),
            );
        }
        out.drawn.push(ui::card(SharedString::from(format!("live-{}", work.id)), cx).padding(0.).child(card.pb(px(spacing.xs))).into_any_element());
    }

    fn more(&self, id: impl Into<ElementId>, label: String, what: String, cx: &Context<Self>) -> Button {
        Button::new(id, label).small().ghost().on_click(cx.listener(move |this, _, _, cx| {
            this.open.insert(what.clone());
            cx.notify();
        }))
    }

    /// What opens a part in the panel.
    fn row(&self, part: &Part, at: usize, name: String, cx: &Context<Self>) -> Stateful<Div> {
        let spacing = cx.prism().tokens().spacing;
        let id = part.id.clone();
        let selected = self.selected.as_ref() == Some(&part.id);
        h_flex()
            .id(("live-row", at))
            .role(Role::Button)
            .aria_label(name)
            .items_center()
            .gap(px(spacing.md))
            .px(px(spacing.lg))
            .py(px(spacing.sm))
            .cursor_pointer()
            .border_t_1()
            .border_color(ui::separator_color(cx))
            .hover(|s| s.bg(ui::hover_fill(cx)))
            .when(selected, |row| row.bg(ui::selected_fill(cx)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus.focus(window, cx);
                this.select(Some(id.clone()), cx);
            }))
    }

    /// A repository's part of a piece of work: its name, how far it is and where that leaves it.
    fn line(&self, work: &Work, part: &Part, at: usize, cx: &Context<Self>) -> impl IntoElement {
        let failed = part.steps[1] == board::Step::Failed;
        // Two trees of one repository are told apart by their branch.
        let twice = work.parts.iter().filter(|p| p.repo == part.repo).count() > 1;
        self.row(part, at, format!("{}, {}: {}", work.title, part.repo, part.says), cx)
            .child(
                v_flex()
                    .w(REPO)
                    .flex_shrink_0()
                    .child(ui::strong(part.repo.clone(), cx).truncate())
                    .when(twice, |name| name.child(ui::caption(part.branch.clone(), cx).truncate())),
            )
            .child(track::track(&part.steps, track::WIDE, cx))
            .child(div().flex_1().min_w_0().child(Text::new(part.says.clone()).role(TextRole::Callout).tone(if failed {
                Ink::Danger
            } else {
                Ink::Secondary
            })))
            .when(self.just_changed(work, part, cx), |row| row.child(div().flex_shrink_0().child(ui::pill(tr("Just now"), Tone::Info, cx))))
            .child(Icon::new(IconName::ChevronRight).size(14.).color(cx.prism().colors().text_tertiary))
            .test_support()
    }

    /// What asks for nothing now, a line each.
    fn list(&self, id: &'static str, (title, says): (&str, &str), work: &[&Work], older: usize, out: &mut Blocks, cx: &Context<Self>) {
        if work.is_empty() && older == 0 {
            return;
        }
        let spacing = cx.prism().tokens().spacing;
        let all = self.open.contains(id);
        let shown = if all { work.len() } else { work.len().min(ROWS) };
        out.drawn.push(heading(title, work.len(), says, cx).into_any_element());
        let block = out.drawn.len();
        let mut rows = v_flex();
        for one in &work[..shown] {
            let Some(part) = one.parts.first() else { continue };
            let says =
                if one.parts.len() > 1 { trf!("{n} in each, the last: {what}", n = one.parts.len(), what = part.says) } else { part.says.clone() };
            let says = if id == "merged" { part.says.clone() } else { says };
            rows = rows.child(
                self.row(part, out.parts.len(), format!("{}, {}: {says}", one.title, repos(one)), cx)
                    .child(track::track(&part.steps, track::NARROW, cx))
                    .child(
                        v_flex().flex_1().min_w_0().child(ui::strong(one.title.clone(), cx).truncate()).child(ui::caption(repos(one), cx).truncate()),
                    )
                    .child(div().max_w(px(300.)).child(Text::new(says).role(TextRole::Callout).tone(Ink::Secondary)))
                    .child(div().w(px(84.)).flex_shrink_0().flex().justify_end().child(ui::caption(ago(one.at), cx)))
                    .child(Icon::new(IconName::ChevronRight).size(14.).color(cx.prism().colors().text_tertiary))
                    .test_support(),
            );
            out.parts.push((block, part.id.clone()));
        }
        let hidden = work.len() - shown + if all { 0 } else { older };
        if hidden > 0 {
            rows = rows.child(div().px(px(spacing.lg)).py(px(spacing.xs)).border_t_1().border_color(ui::separator_color(cx)).child(self.more(
                (id, 0usize),
                trf!("Show {n} more", n = hidden),
                id.to_string(),
                cx,
            )));
        }
        out.drawn.push(ui::card(SharedString::from(format!("live-{id}")), cx).padding(0.).child(rows).into_any_element());
    }
}

/// What the headline leaves out, in a sentence; a part with nothing to count is not said.
fn said_of_the_rest(needs: usize, working: usize, stopped: usize, merged: usize) -> String {
    let mut parts = Vec::new();
    if needs > 0 && working > 0 {
        parts.push(trn(working, "{n} moving on its own", "{n} moving on their own"));
    }
    if stopped > 0 {
        parts.push(trn(stopped, "1 left halfway", "{n} left halfway"));
    }
    if merged > 0 {
        parts.push(trn(merged, "1 merged in the last day", "{n} merged in the last day"));
    }
    if parts.is_empty() { String::new() } else { format!("{}.", brief::names(&parts)) }
}

/// Where a node is told in full: its run here, or its page.
fn goes(id: impl Into<ElementId>, one: &LiveNode) -> Option<Button> {
    let (run, url) = (one.evidence.clone(), one.url.clone());
    if url.starts_with("https://") {
        return Some(Button::new(id, tr("Open its page")).small().on_click(move |_, _, cx| cx.open_url(&url)));
    }
    (one.source == "ledger").then(|| {
        Button::new(id, tr("Open the run")).small().on_click(move |_, window, cx| {
            window.dispatch_action(Box::new(OpenRun { machine: "local".into(), id: run.clone() }), cx);
        })
    })
}

fn heading(title: &str, count: usize, says: &str, cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    h_flex()
        .items_baseline()
        .gap(px(spacing.sm))
        .pt(px(spacing.md))
        .child(Text::new(title.to_string()).role(TextRole::Title3))
        .child(Text::new(count.to_string()).role(TextRole::Title3).tone(Ink::Tertiary))
        .when(!says.is_empty(), |row| row.child(ui::muted(says.to_string(), cx)))
}

/// What is not in the lists, and where this was read.
fn foot(drawn: &Drawn, cx: &App) -> impl IntoElement {
    let flow = &drawn.flow;
    let read: Vec<String> = flow.sources.iter().filter(|s| s.state == "read").map(|s| s.name.clone()).collect();
    let bad = flow
        .sources
        .iter()
        .filter(|s| s.state == "unreadable")
        .map(|s| trf!("{source} could not be read: {detail}", source = s.name, detail = s.detail));
    let not: Vec<String> = bad.chain(drawn.board.left_out.iter().cloned()).chain(flow.unknowns.iter().cloned()).collect();
    v_flex().gap(px(cx.prism().tokens().spacing.xs)).children(ui::unknowns(&not, cx)).child(ui::caption(
        trf!("Read {ago} on {machine} from {sources}.", ago = ago(flow.at), machine = flow.machine, sources = read.join(", ")),
        cx,
    ))
}

impl Render for LiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw(window, cx);
        let hub = self.hub.read(cx);
        let spacing = cx.prism().tokens().spacing;
        let problem = match &hub.live.flow {
            Source::Failed(p) | Source::Stale { problem: p, .. } => Some(ui::problem(p, cx)),
            _ => None,
        };
        let drawn = self.drawn.clone();
        let open = drawn.as_ref().zip(self.selected.as_ref()).and_then(|(d, id)| d.board.part(id).map(|(w, p)| panel::render(w, p, &d.flow, cx)));
        // A small window shows one or the other: the way back is in the panel.
        let alone = open.is_some() && window.viewport_size().width < PANEL_FROM;
        let blocks = match &drawn {
            Some(drawn) => self.blocks(drawn, cx).drawn,
            None if problem.is_some() => vec![],
            None => vec![
                ui::reading(cx).into_any_element(),
                ui::muted(tr("The first reading goes through every repository and session: it can take some seconds."), cx).into_any_element(),
            ],
        };
        let board = div()
            .id("live-board")
            .test_support()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(ui::screen(cx).children(problem).children(blocks));
        h_flex()
            .id("live")
            .size_full()
            .items_stretch()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(Self::back))
            .when(!alone, |this| this.child(board))
            .when_some(open, |this, panel| {
                this.child(
                    div()
                        .id("live-panel")
                        .test_support()
                        .map(|p| if alone { p.flex_1() } else { p.w(PANEL).flex_shrink_0().border_l_1().border_color(ui::separator_color(cx)) })
                        .h_full()
                        .overflow_y_scroll()
                        .p(px(spacing.lg))
                        .child(panel),
                )
            })
    }
}
