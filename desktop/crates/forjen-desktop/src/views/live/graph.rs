//! The picture: lanes, relations and things painted from PRISM's tokens on one canvas. Only what is in
//! view is painted, text is left out when it would be too small to read, and nothing moves by itself.

use std::rc::Rc;

use forjen_contract::live::{LiveRelation, LiveState};
use forjen_desktop_core::live::layout::{self, Camera, Layout, NODE, Rect};
use forjen_desktop_core::live::scene::{Item, Level, Link, STAGES};
use forjen_desktop_core::live::{kind_name, state_name};
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, ToHsla as _};

use super::{Drawn, LiveView, tone};
use crate::ui::{self, Tone};

/// Below the first zoom a thing has room for its name and its state alone; below the second, for neither.
const DETAIL: f32 = 0.72;
const TEXT: f32 = 0.34;
/// No text is drawn smaller than this, whatever the zoom.
const SMALLEST: f32 = 10.;
/// How far a drag moves before it is not a click.
const SLOP: f32 = 3.;

struct Ink {
    text: Hsla,
    second: Hsla,
    surface: Hsla,
    sunken: Hsla,
    border: Hsla,
    line: Hsla,
    accent: Hsla,
    selected: Hsla,
    font: Font,
    size: f32,
    small: f32,
    radius: f32,
}

impl Ink {
    fn of(window: &Window, cx: &App) -> Ink {
        let prism = cx.prism();
        let (c, t) = (prism.colors(), prism.tokens());
        Ink {
            text: c.text.hsla(),
            second: c.text_secondary.hsla(),
            surface: c.surface_raised.hsla(),
            sunken: c.surface_sunken.hsla(),
            border: c.border.hsla(),
            line: c.border_strong.hsla(),
            accent: c.accent.hsla(),
            selected: c.selection.hsla(),
            font: window.text_style().font(),
            size: t.typography.callout.size,
            small: t.typography.caption.size,
            radius: t.geometry.radius_sm,
        }
    }
}

/// Everything a frame is painted from.
struct Frame {
    drawn: Rc<Drawn>,
    camera: Camera,
    path: Rc<Vec<bool>>,
    selected: Option<usize>,
    level: Level,
    ink: Ink,
    origin: Point<Pixels>,
    view: (f32, f32),
}

impl LiveView {
    pub(super) fn graph(&mut self, drawn: &Rc<Drawn>, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.fit {
            (self.camera, self.moving) = (Camera::reading(drawn.layout.size, self.size.get()), None);
        }
        let frame = Frame {
            drawn: drawn.clone(),
            camera: self.camera,
            path: self.path.clone(),
            selected: self.selected_item(),
            level: self.view.level.clone(),
            ink: Ink::of(window, cx),
            origin: Point::default(),
            view: (0., 0.),
        };
        let said = frame.said();
        let (entity, measured) = (cx.entity(), self.frames.is_some().then(|| cx.entity()));
        div()
            .id("live-canvas")
            .test_support()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .aria_label(said)
            .cursor(if self.drag.is_some() { CursorStyle::ClosedHand } else { CursorStyle::Arrow })
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::scrolled))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                let (x, y) = this.local(event.position);
                (this.camera, this.moving, this.fit) = (this.camera.zoomed(1. + event.delta, x, y), None, false);
                cx.notify();
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
            .on_mouse_move(cx.listener(Self::dragged))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::released))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        if entity.update(cx, |this, _| this.placed(bounds.origin, size)) {
                            // The place it is framed in is known once laid out: framed again in the next frame.
                            window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                        }
                        (bounds, size)
                    },
                    move |_, (bounds, size), window, cx| {
                        let frame = Frame { origin: bounds.origin, view: size, ..frame };
                        window.with_content_mask(Some(ContentMask { bounds }), |window| frame.paint(window, cx));
                        if let Some(view) = &measured {
                            view.update(cx, |this, _| this.measured());
                        }
                    },
                )
                .size_full(),
            )
    }

    fn measured(&mut self) {
        if let Some((frames, drawn)) = self.frames.as_mut().zip(self.drawn.as_ref()) {
            frames.painted(drawn.made_from.0, drawn.flow.at);
        }
    }

    /// Says whether its size is another than before.
    fn placed(&mut self, origin: Point<Pixels>, size: (f32, f32)) -> bool {
        self.origin = origin;
        self.size.replace(size) != size
    }

    fn local(&self, at: Point<Pixels>) -> (f32, f32) {
        (f32::from(at.x - self.origin.x), f32::from(at.y - self.origin.y))
    }

    /// Two fingers move the picture; with ⌘ (or ctrl) they zoom it about the pointer, as a wheel does.
    fn scrolled(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        (self.moving, self.fit) = (None, false);
        self.camera = if event.modifiers.platform || event.modifiers.control {
            let (x, y) = self.local(event.position);
            self.camera.zoomed((dy * 0.005).exp(), x, y)
        } else {
            Camera { x: self.camera.x + dx, y: self.camera.y + dy, ..self.camera }
        };
        cx.notify();
        cx.stop_propagation();
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        (self.drag, self.moving) = (Some((event.position, self.camera)), None);
    }

    fn dragged(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((from, camera)) = self.drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        let (dx, dy) = (f32::from(event.position.x - from.x), f32::from(event.position.y - from.y));
        if dx.abs().max(dy.abs()) > SLOP {
            self.fit = false;
            self.camera = Camera { x: camera.x + dx, y: camera.y + dy, ..camera };
            cx.notify();
        }
    }

    /// A press that did not move selects what is under it, a second one goes into it.
    fn released(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((from, _)) = self.drag.take() else { return };
        cx.notify();
        let moved = f32::from(event.position.x - from.x).abs().max(f32::from(event.position.y - from.y).abs()) > SLOP;
        let Some(drawn) = self.drawn.clone().filter(|_| !moved) else { return };
        let (x, y) = self.local(event.position);
        let (x, y) = self.camera.to_picture(x, y);
        if let Some(item) = drawn.layout.nodes.iter().position(|r| r.contains(x, y)) {
            let id = drawn.scene.items[item].id.clone();
            if event.click_count > 1 {
                self.enter(&id, cx);
            } else {
                self.select(Some(id), cx);
            }
            return;
        }
        let head = drawn.layout.lanes.iter().position(|r| Rect { h: layout::LANE_HEAD, ..*r }.contains(x, y));
        match head.map(|lane| drawn.scene.lanes[lane].repo.clone()).filter(|repo| !repo.is_empty()) {
            Some(repo) if self.view.level == Level::Organization => self.open_level(Level::Repository(repo), cx),
            _ => self.select(None, cx),
        }
    }
}

impl Frame {
    /// The picture in a sentence, and what is selected in it: what a screen reader says.
    fn said(&self) -> String {
        let scene = &self.drawn.scene;
        let whole = format!(
            "Graph of {} things in {} lanes. Arrow keys move, Enter opens, List shows the same as text.",
            scene.items.len(),
            scene.lanes.len()
        );
        match self.selected.map(|i| &scene.items[i]) {
            Some(i) => format!("{}, {}, {}: {}. {whole}", kind_name(i.kind).0, i.label, state_name(i.state), i.detail),
            None => whole,
        }
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let (x, y) = self.camera.to_screen(x, y);
        point(self.origin.x + px(x), self.origin.y + px(y))
    }

    fn bounds(&self, r: &Rect) -> Bounds<Pixels> {
        Bounds { origin: self.at(r.x, r.y), size: size(px(r.w * self.camera.zoom), px(r.h * self.camera.zoom)) }
    }

    /// The part of the picture in view.
    fn window(&self) -> Rect {
        let (x, y) = self.camera.to_picture(0., 0.);
        Rect { x, y, w: self.view.0 / self.camera.zoom, h: self.view.1 / self.camera.zoom }
    }

    fn lit(&self, item: usize) -> bool {
        self.selected.is_none() || self.path.get(item).copied().unwrap_or(false)
    }

    fn paint(&self, window: &mut Window, cx: &mut App) {
        let Layout { nodes, lanes, .. } = &self.drawn.layout;
        let seen = self.window();
        for (lane, rect) in lanes.iter().enumerate().filter(|(_, r)| r.touches(&seen)) {
            self.lane(lane, rect, window, cx);
        }
        self.links(&seen, window);
        for (item, rect) in nodes.iter().enumerate().filter(|(_, r)| r.touches(&seen)) {
            self.thing(item, rect, window, cx);
        }
        self.columns(window, cx);
    }

    fn lane(&self, lane: usize, rect: &Rect, window: &mut Window, cx: &mut App) {
        let said = &self.drawn.scene.lanes[lane];
        let radius = px(self.ink.radius * 2. * self.camera.zoom);
        window.paint_quad(quad(self.bounds(rect), radius, self.ink.sunken, px(1.), self.ink.border.opacity(0.5), BorderStyle::default()));
        if self.camera.zoom < TEXT {
            return;
        }
        let name = if said.repo.is_empty() { "Across repositories" } else { &said.repo };
        let open = if self.level == Level::Organization && !said.repo.is_empty() { "  ›" } else { "" };
        let end = self.write(&format!("{name}{open}"), (rect.x + 12., rect.y + 7.), rect.w * 0.4, (self.ink.size, self.ink.text, true), window, cx);
        // That nothing happens in most of them is said in a word.
        let brief = self.level == Level::Organization && said.state == LiveState::Idle;
        let why = if brief { state_name(said.state).to_string() } else { format!("{}: {}", state_name(said.state), said.why) };
        self.write(&why, (end + 12., rect.y + 9.), rect.x + rect.w - end - 24., (self.ink.small, self.state_ink(said.state, cx), false), window, cx);
    }

    /// The stages, held at the top while the picture moves under them.
    fn columns(&self, window: &mut Window, cx: &mut App) {
        let bar = Bounds { origin: self.origin, size: size(px(self.view.0), px(24.)) };
        window.paint_quad(fill(bar, cx.prism().colors().background.hsla().opacity(0.92)));
        for (stage, x) in &self.drawn.layout.columns {
            let (left, _) = self.camera.to_screen(*x, 0.);
            let wide = self.drawn.layout.nodes.first().map_or(NODE.0, |r| r.w);
            let room = (wide + layout::COLUMN_GAP) * self.camera.zoom - 4.;
            let run = self.shape(STAGES[*stage], self.ink.small, self.ink.second, true, room, window);
            let _ = run.paint(point(self.origin.x + px(left), self.origin.y + px(5.)), px(14.), TextAlign::Left, None, window, cx);
        }
    }

    /// The relations, all of one look in one path; who started what is dashed, apart from where the work
    /// went. What is on the path of what is selected is painted last, over the rest.
    fn links(&self, seen: &Rect, window: &mut Window) {
        for (lit, dashed) in [(false, true), (false, false), (true, true), (true, false)] {
            let picked = self.selected.is_some() && lit;
            let path = PathBuilder::stroke(px(if picked { 2. } else { 1.2 }));
            let mut path = if dashed { path.dash_array(&[px(4.), px(3.)]) } else { path };
            let alike = self.in_view(seen).filter(|l| (l.relation == LiveRelation::Started) == dashed && (self.lit(l.from) && self.lit(l.to)) == lit);
            let nodes = &self.drawn.layout.nodes;
            let drawn = alike.map(|l| self.curve(&mut path, &nodes[l.from], &nodes[l.to])).count();
            let color = if picked { self.ink.accent } else { self.ink.line.opacity(if lit { 0.9 } else { 0.25 }) };
            if let Some(path) = path.build().ok().filter(|_| drawn > 0) {
                window.paint_path(path, color);
            }
        }
    }

    fn in_view(&self, seen: &Rect) -> impl Iterator<Item = &Link> {
        let nodes = &self.drawn.layout.nodes;
        self.drawn.scene.links.iter().filter(move |link| {
            let (a, b) = (&nodes[link.from], &nodes[link.to]);
            let around = Rect { x: a.x.min(b.x) - 40., y: a.y.min(b.y), w: (a.x - b.x).abs() + NODE.0 + 80., h: (a.y - b.y).abs() + NODE.1 };
            around.touches(seen)
        })
    }

    /// From the right of one thing to the left of the next, or along the left side between two of one column.
    fn curve(&self, path: &mut PathBuilder, a: &Rect, b: &Rect) {
        let (ay, by) = (a.y + a.h / 2., b.y + b.h / 2.);
        if a.x < b.x {
            let (from, to) = (a.x + a.w, b.x);
            let bend = ((to - from) / 2.).min(80.);
            path.move_to(self.at(from, ay));
            path.cubic_bezier_to(self.at(to, by), self.at(from + bend, ay), self.at(to - bend, by));
        } else {
            path.move_to(self.at(a.x, ay));
            path.cubic_bezier_to(self.at(b.x, by), self.at(a.x - 28., ay), self.at(b.x - 28., by));
        }
    }

    fn state_ink(&self, state: LiveState, cx: &App) -> Hsla {
        match tone(state) {
            Tone::Muted => self.ink.second,
            other => other.status().colors(cx).text.hsla(),
        }
    }

    fn thing(&self, at: usize, rect: &Rect, window: &mut Window, cx: &mut App) {
        let item = &self.drawn.scene.items[at];
        let (zoom, chosen) = (self.camera.zoom, self.selected == Some(at));
        let fade = if self.lit(at) { 1. } else { 0.35 };
        let bounds = self.bounds(rect);
        let radius = px(self.ink.radius * zoom);
        if item.is_group() {
            let under = Bounds { origin: point(bounds.origin.x + px(4. * zoom), bounds.origin.y + px(4. * zoom)), ..bounds };
            window.paint_quad(quad(under, radius, self.ink.sunken.opacity(fade), px(1.), self.ink.border.opacity(fade), BorderStyle::default()));
        }
        let border = if chosen { self.ink.accent } else { self.ink.border.opacity(fade) };
        window.paint_quad(quad(bounds, radius, self.ink.surface.opacity(fade), px(if chosen { 2. } else { 1. }), border, BorderStyle::default()));
        if chosen {
            window.paint_quad(quad(bounds, radius, self.ink.selected, px(0.), self.ink.accent, BorderStyle::default()));
        }
        let strip = Bounds {
            origin: point(bounds.origin.x + px(5. * zoom), bounds.origin.y + px(8. * zoom)),
            size: size(px(3. * zoom), bounds.size.height - px(16. * zoom)),
        };
        window.paint_quad(quad(
            strip,
            px(1.5 * zoom),
            ui::tone_color(tone(item.state), cx).opacity(fade),
            px(0.),
            self.ink.border,
            BorderStyle::default(),
        ));
        if zoom >= TEXT {
            self.words(item, rect, fade, window, cx);
        }
    }

    /// The name, the state in a word (never in colour alone), and under them what is most its own.
    fn words(&self, item: &Item, rect: &Rect, fade: f32, window: &mut Window, cx: &mut App) {
        let (left, room) = (rect.x + 14., rect.w - 22.);
        if self.camera.zoom < DETAIL {
            let line = SMALLEST * 1.25 / self.camera.zoom;
            let top = rect.y + (rect.h - 2. * line) / 2.;
            self.write(&item.label, (left, top), room, (self.ink.small, self.ink.text.opacity(fade), true), window, cx);
            let state = (self.ink.small, self.state_ink(item.state, cx).opacity(fade), false);
            let end = self.write(state_name(item.state), (left, top + line), room, state, window, cx);
            if !self.drawn.scene.counts {
                let more = (self.ink.small, self.ink.second.opacity(fade), false);
                self.write(&format!("· {}", under(item)), (end + 4. / self.camera.zoom, top + line), left + room - end - 8., more, window, cx);
            }
            return;
        }
        let state =
            self.shape(state_name(item.state), self.scaled(self.ink.small), self.state_ink(item.state, cx).opacity(fade), false, f32::MAX, window);
        let taken = f32::from(state.width()) / self.camera.zoom;
        let end = self.at(rect.x + rect.w - 8. - taken, rect.y + 9.);
        let _ = state.paint(end, px(self.scaled(14.)), TextAlign::Left, None, window, cx);
        self.write(&item.label, (left, rect.y + 7.), room - taken - 8., (self.ink.size, self.ink.text.opacity(fade), true), window, cx);
        self.write(&under(item), (left, rect.y + 28.), room, (self.ink.small, self.ink.second.opacity(fade), false), window, cx);
    }

    /// Writes one line at a place of the picture, cut to `room`. Returns where it ends.
    fn write(&self, text: &str, at: (f32, f32), room: f32, (size, color, strong): (f32, Hsla, bool), window: &mut Window, cx: &mut App) -> f32 {
        let line = self.shape(text, self.scaled(size), color, strong, room * self.camera.zoom, window);
        let _ = line.paint(self.at(at.0, at.1), px(self.scaled(size * 1.35)), TextAlign::Left, None, window, cx);
        at.0 + f32::from(line.width()) / self.camera.zoom
    }

    /// A size at this zoom, in halves of a point: shapes are kept by size, and a zoom passes through many.
    fn scaled(&self, size: f32) -> f32 {
        ((size * self.camera.zoom * 2.).round() / 2.).max(SMALLEST)
    }

    fn shape(&self, text: &str, size: f32, color: Hsla, strong: bool, room: f32, window: &Window) -> ShapedLine {
        let font = Font { weight: if strong { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, ..self.ink.font.clone() };
        let shape = |text: String| {
            let run = TextRun { len: text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(text.into(), px(size), &[run], None)
        };
        let text: String = text.chars().take(160).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let line = shape(text.clone());
        let width = f32::from(line.width());
        if width <= room || text.is_empty() {
            return line;
        }
        let end = line.index_for_x(px((room - size * 0.8).max(0.))).unwrap_or(0);
        shape(format!("{}…", text[..end].trim_end()))
    }
}

fn under(item: &Item) -> String {
    let [passed, failed, open] = item.checks;
    let checks = [(passed, "passed"), (failed, "not passed"), (open, "running")];
    let checks: Vec<String> = checks.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
    let mut parts = Vec::new();
    if item.certified {
        parts.push("certified".to_string());
    }
    if !checks.is_empty() {
        parts.push(format!("checks: {}", checks.join(", ")));
    }
    parts.push(item.detail.clone());
    parts.join(" · ")
}
