//! The same things without a picture: in the order they happened, and as an outline by repository and
//! stage. Both are plain rows a keyboard and a screen reader go through.

use std::rc::Rc;

use forjen_contract::live::LiveState;
use forjen_desktop_core::fmt;
use forjen_desktop_core::live::scene::{self, Level, STAGES, View};
use forjen_desktop_core::live::{kind_name, moments, state_name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::ActivePrism as _;

use super::{Drawn, LiveView, tone};
use crate::ui;

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn ago(at: f64) -> String {
    fmt::ago(at, now())
}

#[derive(Clone)]
enum Row {
    Head(String),
    Line { id: String, when: String, text: String, detail: String, state: Option<LiveState> },
}

/// What happened in what is in view, the newest first.
pub fn timeline(drawn: &Rc<Drawn>, view: &View, selected: Option<&str>, cx: &mut Context<LiveView>) -> AnyElement {
    let shown: std::collections::BTreeSet<&str> = drawn.scene.items.iter().flat_map(|i| i.members.iter().map(String::as_str)).collect();
    let many = view.level == Level::Organization;
    let rows = moments(&drawn.flow, |n| shown.contains(n.id.as_str())).into_iter().map(|m| Row::Line {
        id: m.id,
        when: ago(m.at),
        text: m.text,
        detail: if many { m.repo } else { String::new() },
        state: m.state,
    });
    rows_of("live-timeline-rows", rows.collect(), selected, cx)
}

/// Everything in view, by repository and then by stage, with what each thing leads to.
pub fn outline(drawn: &Rc<Drawn>, selected: Option<&str>, cx: &mut Context<LiveView>) -> AnyElement {
    let scene = &drawn.scene;
    let mut rows = Vec::new();
    for (at, lane) in scene.lanes.iter().enumerate() {
        let name = if lane.repo.is_empty() { "Across repositories" } else { &lane.repo };
        rows.push(Row::Head(format!("{name} · {}: {}", state_name(lane.state), lane.why)));
        let mut mine: Vec<(usize, &scene::Item)> = scene.items.iter().enumerate().filter(|(_, i)| i.lane == at).collect();
        mine.sort_by(|a, b| a.1.stage.cmp(&b.1.stage).then_with(|| drawn.layout.nodes[a.0].y.total_cmp(&drawn.layout.nodes[b.0].y)));
        rows.extend(mine.into_iter().map(|(i, item)| {
            let to: Vec<&str> = scene.links.iter().filter(|l| l.from == i).map(|l| scene.items[l.to].label.as_str()).take(4).collect();
            let kind = if item.is_group() { String::new() } else { format!("{} ", kind_name(item.kind).0) };
            let leads = if to.is_empty() { String::new() } else { format!(" → {}", to.join(", ")) };
            Row::Line {
                id: item.id.clone(),
                when: STAGES[item.stage].into(),
                text: format!("{kind}{}{leads}", item.label),
                detail: item.detail.clone(),
                state: Some(item.state),
            }
        }));
    }
    rows_of("live-list-rows", rows, selected, cx)
}

fn rows_of(id: &'static str, rows: Vec<Row>, selected: Option<&str>, cx: &mut Context<LiveView>) -> AnyElement {
    if rows.is_empty() {
        return ui::muted("Nothing happened in the last day in what is in view.", cx).p(px(cx.prism().tokens().spacing.xl)).into_any_element();
    }
    let (entity, selected, count) = (cx.entity(), selected.map(str::to_string), rows.len());
    uniform_list(id, count, move |range, _, cx| range.map(|i| row(id, i, &rows[i], selected.as_deref(), &entity, cx)).collect())
        .size_full()
        .into_any_element()
}

fn row(list: &str, at: usize, row: &Row, selected: Option<&str>, entity: &Entity<LiveView>, cx: &App) -> AnyElement {
    let t = cx.prism().tokens();
    let line =
        div().h(px(34.)).w_full().px(px(t.spacing.xl)).flex().items_center().gap(px(t.spacing.md)).border_b_1().border_color(ui::separator_color(cx));
    match row {
        Row::Head(text) => line.bg(ui::code_fill(cx)).child(ui::strong_child(cx).truncate().child(text.clone())).into_any_element(),
        Row::Line { id, when, text, detail, state } => {
            let (open, enter, chosen) = (id.clone(), id.clone(), selected == Some(id.as_str()));
            let (select, go) = (entity.clone(), entity.clone());
            line.id(SharedString::from(format!("{list}-{at}")))
                .test_support()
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
                .child(ui::caption(when.clone(), cx).w(px(84.)).flex_shrink_0())
                .child(div().flex().w(px(96.)).flex_shrink_0().children(state.map(|s| ui::status(state_name(s), tone(s), cx))))
                .child(ui::body_child(cx).flex_1().min_w_0().truncate().child(text.clone()))
                .child(ui::caption(detail.clone(), cx).max_w(px(320.)).truncate())
                .into_any_element()
        }
    }
}
