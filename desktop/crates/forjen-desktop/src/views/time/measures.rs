//! Every measure FORJEN took of the checks (`bottleneck-report`), in its order and words with how sure it
//! is and the runs to check by hand.

use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::org::BottleneckReport;
use forjen_desktop_core::org;
use forjen_desktop_core::trf;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use prism_ui::prelude::Card;

use crate::ui::{self, Tone};
use crate::views::organization::evidence;

pub fn render(r: &BottleneckReport, cx: &App) -> Div {
    ui::stack(cx)
        .child(ui::caption(trf!("Read from {runs}.", runs = trn(r.runs as usize, "{n} run", "{n} runs")), cx))
        .child(ui::caption(
            tr("In FORJEN's order: hours weighted by how sure it is. Facts read from the runs, none a cause. What a fix would cost or save, and what it could break, are not measured."),
            cx,
        ))
        .child(bottleneck_table(r, cx))
}

/// One row per bottleneck, in FORJEN's order: what, of which kind, how much time, how sure, what was
/// tried, and the runs to check by hand.
fn bottleneck_table(r: &BottleneckReport, cx: &App) -> Card {
    let columns = [
        ui::Column::number("#", 24.),
        ui::Column::text(later("Check")),
        ui::Column::fixed(later("Kind"), 72.),
        ui::Column::number(later("Hours"), 44.),
        ui::Column::number(later("Runs"), 84.),
        ui::Column::fixed(later("Confidence"), 72.),
        ui::Column::fixed(later("Evidence"), 176.),
    ];
    let rows = r
        .bottlenecks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let runs = org::openable_runs(b);
            let tried = if b.tried.is_empty() {
                String::new()
            } else {
                trf!(" · tried: {list}", list = b.tried.iter().map(|t| format!("{} ({})", t.name, t.status)).collect::<Vec<_>>().join(", "))
            };
            vec![
                ui::caption(format!("{}", i + 1), cx).into_any_element(),
                {
                    // One line each in the table; the whole of what was measured on hover.
                    let full: SharedString = format!("{} · {}\n{}{tried}", b.repo, b.check, b.measure).into();
                    v_flex()
                        .id(SharedString::from(format!("bottleneck-text-{}", b.id)))
                        .min_w_0()
                        .tooltip(move |window, cx| prism_ui::components::kit::Tooltip::new(full.clone()).build(window, cx))
                        .child(ui::strong(format!("{} · {}", b.repo, b.check), cx).truncate())
                        .child(ui::caption(format!("{}{tried}", b.measure), cx).truncate())
                        .into_any_element()
                },
                ui::pill(b.kind.clone(), Tone::Muted, cx).into_any_element(),
                ui::body(forjen_desktop_core::delivery::number(b.hours), cx).into_any_element(),
                ui::body(b.runs.to_string(), cx).into_any_element(),
                ui::caption(b.confidence.clone(), cx).into_any_element(),
                if runs.is_empty() {
                    ui::caption(tr("no run to open"), cx).into_any_element()
                } else {
                    evidence(&b.id, &runs, cx).into_any_element()
                },
            ]
        })
        .collect();
    ui::table("bottlenecks-table", &columns, rows, cx)
}
