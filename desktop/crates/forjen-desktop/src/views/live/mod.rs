//! Live: what is being developed now, from who works to what is served. Three levels over one graph
//! (the organization, a repository, a session), the same things as a time line and as a list, and a panel
//! with the evidence of what is selected. Everything shown is in the `live-flow` FORJEN printed.

mod graph;
mod lists;
mod measure;
mod panel;

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use forjen_contract::live::{LiveFlow, LiveKind, LiveNode, LiveState};
use forjen_desktop_core::live::layout::{self, Camera, Direction, Layout};
use forjen_desktop_core::live::scene::{self, Level, Only, Scene, View};
use forjen_desktop_core::source::Source;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, IconButton, IconName, ToolbarGroup};

use crate::actions::{CloseDetail, Module, Navigate};
use crate::hub::Hub;
use crate::ui::{self, Tone};

/// How long the picture takes to move to where a person asked to see it from.
const MOVE: f32 = 0.18;
/// The width from which a window has room for the panel beside the whole flow.
const PANEL_FROM: Pixels = px(1120.);
const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Graph,
    Timeline,
    /// The same things as text: for reading, for a screen reader, for when a picture is in the way.
    List,
}

/// What is drawn, and what it was made from: made again only when that changes.
pub struct Drawn {
    made_from: (u64, View),
    pub flow: Arc<LiveFlow>,
    pub scene: Scene,
    pub layout: Layout,
    /// The same as rows, made when first looked at.
    rows: [OnceCell<Rc<Vec<lists::Row>>>; 2],
}

struct Moving {
    from: Camera,
    to: Camera,
    since: Instant,
}

pub struct LiveView {
    hub: Entity<Hub>,
    view: View,
    mode: Mode,
    drawn: Option<Rc<Drawn>>,
    /// A node's id, or a group's.
    selected: Option<String>,
    /// The items on the path of what is selected; empty when nothing is.
    path: Rc<Vec<bool>>,
    camera: Camera,
    moving: Option<Moving>,
    /// Framed by itself, as it grows and as the window does, until a person moves it.
    fit: bool,
    size: Rc<Cell<(f32, f32)>>,
    origin: Point<Pixels>,
    drag: Option<(Point<Pixels>, Camera)>,
    search: Entity<InputState>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    /// Whether its screen was shown at the last look: it takes the keyboard when it opens.
    shown: bool,
    /// What had the keyboard then, to give it back to.
    before: Option<FocusHandle>,
    frames: Option<measure::Frames>,
    _subscriptions: Vec<Subscription>,
}

/// What a state means, as every screen colours it.
pub fn tone(state: LiveState) -> Tone {
    match state {
        LiveState::Active => Tone::Info,
        LiveState::Waiting | LiveState::Stale => Tone::Warn,
        LiveState::Blocked | LiveState::Failed => Tone::Bad,
        LiveState::Passed => Tone::Good,
        LiveState::Idle | LiveState::Done | LiveState::Cancelled | LiveState::Unknown => Tone::Muted,
    }
}

pub fn node<'a>(flow: &'a LiveFlow, id: &str) -> Option<&'a LiveNode> {
    flow.nodes.iter().find(|n| n.id == id)
}

impl LiveView {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a branch, commit, session, pull request…"));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.view.search = search.read(cx).value().to_string();
                    this.fit = true;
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
            view: View::default(),
            mode: Mode::Graph,
            drawn: None,
            selected: None,
            path: Rc::default(),
            camera: Camera::default(),
            moving: None,
            fit: true,
            size: Rc::default(),
            origin: Point::default(),
            drag: None,
            search,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            shown: false,
            before: None,
            frames: measure::Frames::asked(),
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
        let revision = hub.read(cx).live.revision;
        if self.drawn.as_ref().is_none_or(|d| d.made_from.0 != revision) {
            cx.notify();
        }
    }

    /// The scene of the document held, made again only when the document or the question changed.
    fn draw(&mut self, cx: &App) {
        let live = &self.hub.read(cx).live;
        let Some(flow) = live.flow.value().cloned() else {
            self.drawn = None;
            return;
        };
        self.leave_what_is_gone(&flow);
        let key = (live.revision, self.view.clone());
        if self.drawn.as_ref().is_some_and(|d| d.made_from == key) {
            return;
        }
        let scene = scene::build(&flow, &self.view);
        let layout = layout::place(&scene);
        self.drawn = Some(Rc::new(Drawn { made_from: key, flow, scene, layout, rows: Default::default() }));
        self.trace();
    }

    /// A level whose repository or session is no longer there (another organization was chosen) goes back
    /// to the organization.
    fn leave_what_is_gone(&mut self, flow: &LiveFlow) {
        let here = match &self.view.level {
            Level::Organization => true,
            Level::Repository(name) => flow.nodes.iter().any(|n| n.kind == LiveKind::Repository && n.repo == *name),
            Level::Session(id) => node(flow, id).is_some(),
        };
        if !here {
            (self.view.level, self.selected, self.fit) = (Level::Organization, None, true);
        }
    }

    /// Which items the selected thing's work came from and reached.
    fn trace(&mut self) {
        let Some((drawn, selected)) = self.drawn.as_ref().zip(self.selected.as_ref()) else {
            self.path = Rc::default();
            return;
        };
        let from: Vec<&str> = match drawn.scene.items.iter().find(|i| i.id == *selected) {
            Some(item) => item.members.iter().map(String::as_str).collect(),
            None => vec![selected],
        };
        let on: std::collections::BTreeSet<String> = from.into_iter().flat_map(|id| scene::path(&drawn.flow, id)).collect();
        self.path = Rc::new(drawn.scene.items.iter().map(|i| i.members.iter().any(|m| on.contains(m))).collect());
    }

    /// The item that shows what is selected: itself, or the group it is folded in.
    fn selected_item(&self) -> Option<usize> {
        let (drawn, id) = (self.drawn.as_ref()?, self.selected.as_ref()?);
        let items = &drawn.scene.items;
        items.iter().position(|i| i.id == *id).or_else(|| items.iter().position(|i| i.members.contains(id)))
    }

    pub fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected = id;
        self.trace();
        let target = self.selected_item().and_then(|i| self.drawn.as_ref()?.layout.nodes.get(i).copied());
        if let Some(rect) = target.filter(|_| self.mode == Mode::Graph) {
            self.go(self.camera.showing(&rect, self.size.get()), cx);
        }
        cx.notify();
    }

    fn go(&mut self, to: Camera, cx: &mut Context<Self>) {
        if to == self.camera {
            return;
        }
        self.fit = false;
        if cx.prism().motion().reduce_motion || cfg!(test) {
            (self.camera, self.moving) = (to, None);
        } else {
            self.moving = Some(Moving { from: self.camera, to, since: Instant::now() });
        }
        cx.notify();
    }

    /// Where the picture is now on its way; asks for another frame only until it arrives.
    fn advance(&mut self, window: &Window) {
        let Some(moving) = &self.moving else { return };
        let t = (moving.since.elapsed().as_secs_f32() / MOVE).min(1.);
        self.camera = moving.from.between(moving.to, 1. - (1. - t).powi(3));
        if t >= 1. {
            self.moving = None;
        } else {
            window.request_animation_frame();
        }
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        if let Some(drawn) = &self.drawn {
            self.go(Camera::fitting(drawn.layout.size, self.size.get()), cx);
        }
    }

    fn zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let (w, h) = self.size.get();
        self.go(self.camera.zoomed(factor, w / 2., h / 2.), cx);
    }

    pub fn open_level(&mut self, level: Level, cx: &mut Context<Self>) {
        if self.view.level != level {
            (self.view.level, self.selected, self.fit) = (level, None, true);
            self.view.open.clear();
            self.trace();
            cx.notify();
        }
    }

    /// Goes into a thing: a lane's repository, a session's work, the things of a group.
    pub fn enter(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(drawn) = self.drawn.clone() else { return };
        let item = drawn.scene.items.iter().find(|i| i.id == id);
        match (&self.view.level, item, node(&drawn.flow, id)) {
            (Level::Organization, Some(item), _) if item.is_group() => {
                let repo = drawn.scene.lanes[item.lane].repo.clone();
                if repo.is_empty() {
                    self.view.open.insert(item.id.clone());
                    cx.notify();
                } else {
                    self.open_level(Level::Repository(repo), cx);
                }
            }
            (_, Some(item), _) if item.is_group() => {
                self.view.open.insert(item.id.clone());
                cx.notify();
            }
            (_, _, Some(one)) if matches!(one.kind, LiveKind::Session | LiveKind::Change) => self.open_level(Level::Session(one.id.clone()), cx),
            (Level::Organization, _, Some(one)) if !one.repo.is_empty() => {
                let (repo, id) = (one.repo.clone(), one.id.clone());
                self.open_level(Level::Repository(repo), cx);
                self.selected = Some(id);
            }
            _ => {}
        }
    }

    /// Back one step: what is selected, then the level.
    fn back(&mut self, _: &CloseDetail, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_some() {
            self.select(None, cx);
        } else {
            self.open_level(Level::Organization, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let way = match event.keystroke.key.as_str() {
            "left" => Some(Direction::Left),
            "right" => Some(Direction::Right),
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            _ => None,
        };
        match (way, event.keystroke.key.as_str()) {
            (Some(way), _) => self.step(way, cx),
            (_, "enter") => {
                if let Some(id) = self.selected.clone() {
                    self.enter(&id, cx);
                }
            }
            (_, "+" | "=") => self.zoom(1.25, cx),
            (_, "-") => self.zoom(0.8, cx),
            (_, "0") => self.fit(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn step(&mut self, way: Direction, cx: &mut Context<Self>) {
        let Some(drawn) = self.drawn.clone() else { return };
        if self.mode != Mode::Graph {
            return self.step_rows(&drawn, way, cx);
        }
        let next = match self.selected_item() {
            Some(at) => layout::neighbour(&drawn.scene, &drawn.layout, at, way),
            None => (!drawn.scene.items.is_empty()).then_some(0),
        };
        if let Some(item) = next {
            self.select(Some(drawn.scene.items[item].id.clone()), cx);
        }
    }

    /// Up and down through the rows of the time line or the list.
    fn step_rows(&mut self, drawn: &Drawn, way: Direction, cx: &mut Context<Self>) {
        let rows = lists::rows(drawn, self.mode, &self.view);
        let here = self.selected.as_ref().and_then(|id| rows.iter().position(|r| r.id() == Some(id)));
        let next = match (way, here) {
            (Direction::Down, _) => (here.map_or(0, |i| i + 1)..rows.len()).find(|i| rows[*i].id().is_some()),
            (Direction::Up, Some(here)) => (0..here).rev().find(|i| rows[*i].id().is_some()),
            _ => None,
        };
        if let Some(row) = next {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
            self.select(rows[row].id().cloned(), cx);
        }
    }

    fn crumbs(&self, flow: Option<&LiveFlow>, cx: &Context<Self>) -> impl IntoElement {
        let whole = flow.map(|f| f.org.clone()).filter(|o| !o.is_empty()).unwrap_or_else(|| "This machine".into());
        let level = |id: &'static str, label: String, level: Level, here: bool| {
            Button::new(id, label).small().ghost().selected(here).on_click(cx.listener(move |this, _, _, cx| {
                this.open_level(level.clone(), cx);
            }))
        };
        let (repo, session) = match &self.view.level {
            Level::Organization => (None, None),
            Level::Repository(name) => (Some(name.clone()), None),
            Level::Session(id) => {
                let one = flow.and_then(|f| node(f, id));
                (one.map(|n| n.repo.clone()).filter(|r| !r.is_empty()), Some((id.clone(), one.map_or_else(|| id.clone(), |n| n.label.clone()))))
            }
        };
        ui::h_row(cx)
            .child(level("live-org", whole, Level::Organization, self.view.level == Level::Organization))
            .when_some(repo, |this, name| {
                this.child(ui::caption("›", cx)).child(level("live-repo", name.clone(), Level::Repository(name), session.is_none()))
            })
            .when_some(session.clone(), |this, (id, label)| {
                this.child(ui::caption("›", cx)).child(level("live-session", label, Level::Session(id), true))
            })
    }

    /// What is in view and how it is shown.
    fn controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let (only, mode) = (cx.entity(), cx.entity());
        h_flex()
            .gap(px(cx.prism().tokens().spacing.sm))
            .items_center()
            .flex_wrap()
            .child(div().flex_1().min_w(px(160.)).max_w(px(280.)).child(ui::field(&self.search, cx).cleanable(true)))
            .child(ui::choose(
                "live-only",
                &[(Only::Everything, "Everything"), (Only::UnderWay, "Under way"), (Only::Attention, "Needs attention")],
                self.view.only,
                move |value, _, cx| {
                    only.update(cx, |this, cx| {
                        (this.view.only, this.fit) = (value, true);
                        cx.notify();
                    })
                },
            ))
            .child(div().flex_1())
            .child(ui::choose(
                "live-mode",
                &[(Mode::Graph, "Graph"), (Mode::Timeline, "Time line"), (Mode::List, "List")],
                self.mode,
                move |value, window, cx| {
                    mode.update(cx, |this, cx| {
                        (this.mode, this.fit) = (value, true);
                        this.focus.focus(window, cx);
                        cx.notify();
                    })
                },
            ))
    }

    /// The zoom, over the picture it changes.
    fn zooms(&self, cx: &Context<Self>) -> impl IntoElement {
        let inset = px(cx.prism().tokens().spacing.md);
        div().absolute().right(inset).bottom(inset).child(
            ToolbarGroup::new("live-zoom")
                .child(
                    IconButton::new("live-zoom-out", IconName::Minus, "Zoom out")
                        .shortcut("−")
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.zoom(0.8, cx))),
                )
                .child(
                    IconButton::new("live-zoom-in", IconName::Plus, "Zoom in")
                        .shortcut("+")
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.zoom(1.25, cx))),
                )
                .child(
                    IconButton::new("live-fit", IconName::Maximize, "Show everything")
                        .shortcut("0")
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
                ),
        )
    }

    /// What is under way, in numbers, and how fresh it is.
    fn summary(&self, hub: &Hub, cx: &App) -> Div {
        let live = &hub.live;
        let flow = live.flow.value();
        let count = |states: &[LiveState]| {
            let things = flow.into_iter().flat_map(|f| &f.nodes).filter(|n| n.kind != LiveKind::Repository && states.contains(&n.state));
            things.filter(|n| !matches!(&self.view.level, Level::Repository(name) if n.repo != *name)).count()
        };
        let figures = [
            (count(&[LiveState::Active]), "active", Tone::Info),
            (count(&[LiveState::Waiting]), "waiting", Tone::Warn),
            (count(&[LiveState::Blocked, LiveState::Failed]), "blocked or failed", Tone::Bad),
        ];
        let followed = match (&live.flow, live.following()) {
            (Source::Ready(_), true) => ("Following".to_string(), Tone::Good),
            _ if live.started() => ("Reading…".into(), Tone::Info),
            _ => ("Not following: as last read".into(), Tone::Warn),
        };
        ui::h_row(cx)
            .flex_wrap()
            .children(figures.map(|(n, what, tone)| ui::status(format!("{n} {what}"), if n == 0 { Tone::Muted } else { tone }, cx)))
            .child(div().flex_1())
            .when_some(flow, |this, f| this.child(ui::caption(format!("{} · as of {}", f.machine, lists::ago(f.at)), cx)))
            .child(ui::status(followed.0, followed.1, cx))
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(drawn) = self.drawn.clone() else { return div().into_any_element() };
        if drawn.scene.items.is_empty() {
            let asked = self.view.only != Only::Everything || !self.view.search.trim().is_empty();
            let (title, body) = if asked {
                ("Nothing matches", "Nothing in view is as asked: show everything, or look for something else.")
            } else {
                ("Nothing under way", "No session, unfinished working tree, candidate or delivery was seen here in the last day.")
            };
            return div().size_full().flex().items_center().justify_center().child(ui::empty(IconName::Inbox, title, body, cx)).into_any_element();
        }
        match self.mode {
            Mode::Graph => {
                let graph = self.graph(&drawn, window, cx).into_any_element();
                div().relative().size_full().child(graph).child(self.zooms(cx)).into_any_element()
            }
            Mode::Timeline | Mode::List => self.rows(&drawn, cx),
        }
    }
}

/// What CI declares and what verifying cost are other questions, with their own screens.
fn elsewhere() -> impl IntoElement {
    let to = |id: &'static str, label: &'static str, module: Module| {
        Button::new(id, label).small().ghost().on_click(move |_, w, cx| w.dispatch_action(Box::new(Navigate(module)), cx))
    };
    v_flex().items_start().child(to("live-declared", "Declared pipelines", Module::Pipelines)).child(to(
        "live-cost",
        "What verifying cost",
        Module::Flow,
    ))
}

impl Render for LiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw(cx);
        self.advance(window);
        if let Some(camera) = self.frames.as_mut().filter(|_| self.drawn.is_some()).and_then(|f| f.begin(self.camera, self.size.get())) {
            (self.camera, self.fit) = (camera, false);
            window.request_animation_frame();
        }
        let body = self.body(window, cx);
        let hub = self.hub.read(cx);
        let spacing = cx.prism().tokens().spacing;
        let problem = match &hub.live.flow {
            Source::Failed(p) | Source::Stale { problem: p, .. } => Some(ui::problem(p, cx)),
            _ => None,
        };
        let drawn = self.drawn.clone();
        let separator = ui::separator_color(cx);
        // A small window keeps the whole flow in view, and shows the panel for what is selected.
        let panel = self.selected.is_some() || window.viewport_size().width >= PANEL_FROM;
        v_flex()
            .id("live")
            .size_full()
            .on_action(cx.listener(Self::back))
            .child(
                v_flex()
                    .flex_shrink_0()
                    .gap(px(spacing.sm))
                    .px(px(spacing.lg))
                    .pt(px(spacing.xxs))
                    .pb(px(spacing.sm))
                    .border_b_1()
                    .border_color(separator)
                    .child(
                        h_flex()
                            .gap(px(spacing.md))
                            .child(self.crumbs(drawn.as_ref().map(|d| d.flow.as_ref()), cx))
                            .child(self.summary(hub, cx).flex_1()),
                    )
                    .child(self.controls(cx))
                    .children(problem),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(div().id("live-body").flex_1().min_w_0().h_full().track_focus(&self.focus).on_key_down(cx.listener(Self::key)).child(
                        if drawn.is_some() {
                            body
                        } else if hub.live.flow.problem().is_none() {
                            div().p(px(spacing.xl)).child(ui::reading(cx)).into_any_element()
                        } else {
                            div().into_any_element()
                        },
                    ))
                    .when_some(drawn.filter(|_| panel), |this, drawn| {
                        this.child(
                            div()
                                .id("live-panel")
                                .test_support()
                                .w(px(300.))
                                .flex_shrink_0()
                                .h_full()
                                .overflow_y_scroll()
                                .border_l_1()
                                .border_color(separator)
                                .child(panel::render(self, &drawn, hub, cx)),
                        )
                    }),
            )
    }
}
