//! Delivery (`velocity-report`, FORJEN 0.6.0): what a project delivered over the period, measured from its
//! integration branch's history and the lab's records. A measure FORJEN could not take is shown absent,
//! with FORJEN's reason, never as 0; each figure says what it rests on.

use std::path::Path;

use forjen_contract::flow::{Measure, VelocityReport};
use forjen_desktop_core::delivery;
use forjen_desktop_core::fmt;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, IconName};

use crate::actions::Module;
use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};
use crate::views::quality::choose_project;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = ui::header(
        "Delivery",
        "How fast do changes reach the main branch, and how often do they break something? Measured from the repository's own git history.",
        cx,
    );
    let Some(path) = hub.selected_project.clone() else {
        return choose_project(hub, header, Module::Delivery, "d", cx);
    };
    let empty = Repo::default();
    let repo = hub.repos.get(&path).unwrap_or(&empty);
    ui::screen(cx).child(header).child(project_bar(entity, hub, &path, "d-read", repo.velocity.is_loading(), cx)).child(ui::source(
        &repo.velocity,
        cx,
        |r| report(r, cx).into_any_element(),
    ))
}

/// The project open and a button to read it again; shared with Pipelines.
pub fn project_bar(entity: &Entity<Hub>, hub: &Hub, path: &Path, id: &'static str, busy: bool, cx: &App) -> Div {
    let hub_entity = entity.clone();
    h_flex()
        .gap_2()
        .items_center()
        .child(crate::views::quality::project_heading(hub, path, cx))
        .child(div().flex_1())
        .child(crate::views::quality::other_repository(entity, if id == "d-read" { "d-other" } else { "p-other" }))
        .child(
            Button::new(id, "Read again")
                .small()
                .ghost()
                .icon(IconName::RefreshCw)
                .loading(busy)
                .on_click(move |_, _, cx| hub_entity.update(cx, |hub, cx| crate::hub::refresh_repo_doc(hub, true, cx))),
        )
}

fn report(r: &VelocityReport, cx: &App) -> Div {
    let days = ((r.until - r.since) / 86_400.0).max(0.0);
    let (known, absent): (Vec<&Measure>, Vec<&Measure>) = r.measures.iter().partition(|m| delivery::figure(m).is_some());
    ui::stack(cx)
        .child(ui::muted(format!("{} on {} (its first-parent history), over the last {} days.", r.repo, r.branch, delivery::number(days)), cx))
        .child(h_flex().gap_3().flex_wrap().children(known.iter().map(|m| measured(m, cx))))
        .children(known.iter().map(|m| basis(m, cx)))
        .when(!absent.is_empty(), |this| this.child(ui::section("Absent, and why", cx)).children(absent.iter().map(|m| missing(m, cx))))
}

fn measured(m: &Measure, cx: &App) -> impl IntoElement {
    let hint = match delivery::spread(m) {
        Some(spread) => format!("{spread} · from {} observed", m.count),
        None => format!("from {} observed", m.count),
    };
    ui::stat(&delivery::measure_title(&m.name), delivery::figure(m).unwrap_or_else(|| fmt::UNKNOWN.to_owned()), hint, Tone::Muted, cx)
}

fn basis(m: &Measure, cx: &App) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_start()
        .child(ui::strong_child(cx).w(px(220.)).flex_shrink_0().child(delivery::measure_title(&m.name)))
        .child(ui::muted(m.basis.clone(), cx).flex_1().min_w_0())
}

fn missing(m: &Measure, cx: &App) -> impl IntoElement {
    ui::card(SharedString::from(format!("absent-{}", m.name)), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong_child(cx).child(delivery::measure_title(&m.name)))
                .child(ui::pill(if delivery::not_recorded(m) { "not on record" } else { "absent" }, Tone::Muted, cx))
                .child(div().flex_1())
                .child(ui::muted(format!("{} ({})", fmt::UNKNOWN, m.unit), cx)),
        )
        .child(ui::muted(delivery::why_absent(m), cx))
        .when(delivery::not_recorded(m), |this| this.child(ui::caption(format!("What it measures: {}", m.basis), cx)))
}
