//! The same things without a picture: in the order they happened, and as an outline by repository and
//! stage. Both are plain rows a keyboard and a screen reader go through.

use std::rc::Rc;

use forjen_contract::live::LiveState;
use forjen_desktop_core::fmt;
use forjen_desktop_core::live::scene::{self, Level, STAGES, Scene, View};
use forjen_desktop_core::live::{Moment, kind_name, moments, state_name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::ActivePrism as _;

use super::{Drawn, LiveView, Mode, tone};
use crate::ui;

/// How many of the things one leads to are named in its row.
const NAMED: usize = 4;

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn ago(at: f64) -> String {
    fmt::ago(at, now())
}

pub enum Row {
    Head(String),
    Line { id: String, when: When, text: String, detail: String, state: Option<LiveState> },
}

/// What a row begins with: how long ago, said as it is drawn, or the stage of the cycle.
pub enum When {
    At(f64),
    Stage(&'static str),
}

impl Row {
    pub fn id(&self) -> Option<&String> {
        match self {
            Row::Head(_) => None,
            Row::Line { id, .. } => Some(id),
        }
    }
}

/// The rows of a mode, made once for what is drawn.
pub fn rows(drawn: &Drawn, mode: Mode, view: &View) -> Rc<Vec<Row>> {
    let kept = &drawn.rows[usize::from(mode == Mode::List)];
    kept.get_or_init(|| Rc::new(if mode == Mode::List { outline(drawn) } else { timeline(drawn, view) })).clone()
}

/// What happened in what is in view, the newest first.
fn timeline(drawn: &Drawn, view: &View) -> Vec<Row> {
    let shown: std::collections::BTreeSet<&str> = drawn.scene.items.iter().flat_map(|i| i.members.iter().map(String::as_str)).collect();
    let many = view.level == Level::Organization;
    let moments = moments(&drawn.flow, |n| shown.contains(n.id.as_str())).into_iter();
    let row =
        |m: Moment| Row::Line { id: m.id, when: When::At(m.at), text: m.text, detail: if many { m.repo } else { String::new() }, state: m.state };
    moments.map(row).collect()
}

/// Everything in view, by repository and then by stage, with what each thing leads to.
fn outline(drawn: &Drawn) -> Vec<Row> {
    let scene = &drawn.scene;
    let mut rows = Vec::new();
    for (at, lane) in scene.lanes.iter().enumerate() {
        let name = if lane.repo.is_empty() { "Across repositories" } else { &lane.repo };
        rows.push(Row::Head(format!("{name} · {}: {}", state_name(lane.state), lane.why)));
        let mut mine: Vec<(usize, &scene::Item)> = scene.items.iter().enumerate().filter(|(_, i)| i.lane == at).collect();
        mine.sort_by(|a, b| a.1.stage.cmp(&b.1.stage).then_with(|| drawn.layout.nodes[a.0].y.total_cmp(&drawn.layout.nodes[b.0].y)));
        rows.extend(mine.into_iter().map(|(i, item)| {
            let kind = if item.is_group() || item.label == kind_name(item.kind).0 { String::new() } else { format!("{} ", kind_name(item.kind).0) };
            Row::Line {
                id: item.id.clone(),
                when: When::Stage(STAGES[item.stage]),
                text: format!("{kind}{}{}", item.label, leads(scene, i)),
                detail: item.says(),
                state: Some(item.state),
            }
        }));
    }
    rows
}

/// What a thing leads to, by name: the first ones, and how many more.
fn leads(scene: &Scene, from: usize) -> String {
    let to: Vec<&str> = scene.links.iter().filter(|l| l.from == from).map(|l| scene.items[l.to].label.as_str()).collect();
    let more = to.len().saturating_sub(NAMED);
    match to.len() {
        0 => String::new(),
        _ => format!(" → {}{}", to[..to.len() - more].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }),
    }
}

impl LiveView {
    pub(super) fn rows(&self, drawn: &Drawn, cx: &mut Context<Self>) -> AnyElement {
        let rows = rows(drawn, self.mode, &self.view);
        if rows.is_empty() {
            return ui::muted("Nothing happened in the last day in what is in view.", cx).p(px(cx.prism().tokens().spacing.xl)).into_any_element();
        }
        let id = if self.mode == Mode::List { "live-list-rows" } else { "live-timeline-rows" };
        let (entity, selected, count) = (cx.entity(), self.selected.clone(), rows.len());
        uniform_list(id, count, move |range, _, cx| range.map(|i| row(id, i, &rows[i], selected.as_deref(), &entity, cx)).collect())
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
    }
}

fn row(list: &str, at: usize, row: &Row, selected: Option<&str>, entity: &Entity<LiveView>, cx: &App) -> AnyElement {
    let t = cx.prism().tokens();
    let line =
        div().h(px(34.)).w_full().px(px(t.spacing.xl)).flex().items_center().gap(px(t.spacing.md)).border_b_1().border_color(ui::separator_color(cx));
    match row {
        Row::Head(text) => line.bg(ui::code_fill(cx)).child(ui::strong_child(cx).truncate().child(text.clone())).into_any_element(),
        Row::Line { id, when, text, detail, state } => {
            let when = match when {
                When::At(at) => ago(*at),
                When::Stage(stage) => (*stage).to_string(),
            };
            let (open, enter, chosen) = (id.clone(), id.clone(), selected == Some(id.as_str()));
            let (select, go) = (entity.clone(), entity.clone());
            line.id(SharedString::from(format!("{list}-{at}")))
                .test_support()
                .role(Role::ListItem)
                .aria_selected(chosen)
                .aria_label(format!("{when}, {text}, {}, {detail}", state.map_or("committed", state_name)))
                .cursor_pointer()
                .when(chosen, |r| r.bg(ui::selected_fill(cx)))
                .hover(|s| s.bg(ui::hover_fill(cx)))
                .on_click(move |event, _, cx| {
                    if event.click_count() > 1 {
                        go.update(cx, |this, cx| this.enter(&enter, cx));
                    } else {
                        select.update(cx, |this, cx| this.select(Some(open.clone()), cx));
                    }
                })
                .child(ui::caption(when, cx).w(px(84.)).flex_shrink_0())
                .child(div().flex().w(px(96.)).flex_shrink_0().children(state.map(|s| ui::status(state_name(s), tone(s), cx))))
                .child(ui::body_child(cx).flex_1().min_w_0().truncate().child(text.clone()))
                .child(ui::caption(detail.clone(), cx).max_w(px(320.)).truncate())
                .into_any_element()
        }
    }
}
