//! How far a change has come, as one line of steps: done, now, failed or not yet. The same marks stand
//! beside each step's story in the panel.

use forjen_desktop_core::i18n::tr;
use forjen_desktop_core::live::board::{STEPS, Step};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Icon, IconName, ToHsla as _};

use crate::ui::{self, Tone};

/// The room of a step: with its name over it, and without.
pub const WIDE: f32 = 66.;
pub const NARROW: f32 = 24.;
const MARK: f32 = 18.;

pub fn word(step: Step) -> &'static str {
    match step {
        Step::NotYet => tr("not yet"),
        Step::Now => tr("now"),
        Step::Done => tr("done"),
        Step::Failed => tr("failed"),
    }
}

/// A step's mark: told by its shape, and by colour only when it moves or asks for something.
pub fn mark(step: Step, cx: &App) -> Div {
    let c = cx.prism().colors();
    let base = div().flex().flex_shrink_0().items_center().justify_center().size(px(MARK)).rounded_full();
    let filled = |color: Hsla, icon| base.bg(color).child(Icon::new(icon).size(12.).color(c.background));
    match step {
        Step::Done => filled(c.text_secondary.hsla(), IconName::Check),
        Step::Failed => filled(ui::tone_color(Tone::Bad, cx), IconName::X),
        Step::Now => {
            let accent = ui::tone_color(Tone::Info, cx);
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(MARK))
                .rounded_full()
                .border_2()
                .border_color(accent)
                .child(div().size(px(6.)).rounded_full().bg(accent))
        }
        Step::NotYet => div().flex_shrink_0().size(px(MARK)).rounded_full().border_1().border_color(c.border_strong.hsla()),
    }
}

pub fn track(steps: &[Step; 5], room: f32, cx: &App) -> Stateful<Div> {
    let c = cx.prism().colors();
    let said: Vec<String> = STEPS.iter().zip(steps).map(|(name, step)| format!("{} {}", tr(name), word(*step))).collect();
    h_flex().id("track").role(Role::Image).aria_label(said.join(", ")).flex_shrink_0().children(steps.iter().enumerate().map(|(i, step)| {
        // The line that leads to a step is as sure as the step is.
        let reached = *step != Step::NotYet;
        let line = |on: bool| div().flex_1().h(px(2.)).bg(if on { c.text_tertiary.hsla() } else { c.separator.hsla() });
        let next = steps.get(i + 1).is_some_and(|s| *s != Step::NotYet);
        h_flex()
            .w(px(room))
            .items_center()
            .map(|cell| if i == 0 { cell.child(div().flex_1()) } else { cell.child(line(reached)) })
            .child(mark(*step, cx))
            .map(|cell| if i + 1 == steps.len() { cell.child(div().flex_1()) } else { cell.child(line(next)) })
    }))
}

/// The names of the steps, over the tracks of a card.
pub fn names(before: Pixels, cx: &App) -> Div {
    let spacing = cx.prism().tokens().spacing;
    h_flex()
        .gap(px(spacing.md))
        .px(px(spacing.lg))
        .pb(px(spacing.xs))
        .child(div().w(before).flex_shrink_0())
        .child(h_flex().flex_shrink_0().children(STEPS.iter().map(|name| div().w(px(WIDE)).flex().justify_center().child(ui::caption(tr(name), cx)))))
}
