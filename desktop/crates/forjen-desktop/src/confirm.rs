//! The confirmation every change goes through: what will happen, how to take it back, and the exact
//! command. Nothing is sent until the person presses the button that names the change. What it asks is
//! proportional to the risk: a high-risk operation (it cannot be undone) needs the person to tick that
//! they understand before the button works, and the record keeps that they did.

use forjen_desktop_core::i18n::{later, tr};
use forjen_desktop_core::trf;
use std::cell::Cell;
use std::rc::Rc;

use forjen_desktop_core::ops::{Plan, Risk};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Banner, Button, Checkbox, Icon, IconName, Status, Text, TextRole, ToHsla as _};

use crate::hub::Hub;
use crate::ui::{self, Tone};

/// What the risk means, said where the person reads first.
fn risk_banner(risk: Risk) -> Banner {
    let (tone, title, message) = match risk {
        Risk::Low => (Tone::Muted, later("Low risk"), later("Another operation undoes it.")),
        Risk::Medium => (Tone::Warn, later("Medium risk"), later("It starts work or writes files; it can be undone or run again.")),
        Risk::High => (Tone::Bad, later("High risk"), later("It cannot be undone.")),
    };
    Banner::new(tone.status(), tr(title)).message(tr(message))
}

pub fn ask(hub: &Entity<Hub>, plan: Plan, window: &mut Window, cx: &mut App) {
    let hub = hub.clone();
    let acknowledged = Rc::new(Cell::new(false));
    window.open_dialog(cx, move |dialog, _, cx| {
        let high = plan.risk.needs_acknowledgement();
        let send = plan.clone();
        let hub = hub.clone();
        let ack = acknowledged.clone();
        let ready = !high || acknowledged.get();
        let confirm = Button::new("confirm", plan.title.clone()).disabled(!ready);
        let confirm = if high { confirm.destructive() } else { confirm.primary() };
        let prism = cx.prism();
        let (c, t) = (prism.colors(), prism.tokens());
        let undo_color = if high { Status::Danger.colors(cx).base } else { c.text_secondary };
        dialog
            .title(plan.title.clone())
            .w(px(580.))
            .child(
                ui::stack(cx)
                    .child(risk_banner(plan.risk))
                    .child(Text::body(plan.effect.clone()))
                    .child(
                        ui::h_row(cx)
                            .items_start()
                            .child(Icon::new(if high { IconName::TriangleAlert } else { IconName::Undo2 }).size(16.).color(undo_color))
                            .child(ui::muted(plan.undo.clone(), cx)),
                    )
                    .when_some(plan.preview.clone(), |this, preview| {
                        this.child(ui::section(tr("What FORJEN says it will do"), cx)).child(
                            div().p(px(t.spacing.sm)).rounded(px(t.geometry.radius_sm)).bg(c.code_background.hsla()).child(ui::mono(preview, cx)),
                        )
                    })
                    .child(ui::section(tr("Command"), cx))
                    .child(ui::terminal_command(plan.command_line(), cx))
                    .when_some(plan.acknowledgement(), |this, sentence| {
                        let ack = ack.clone();
                        this.child(
                            Checkbox::new("acknowledge").label(sentence.clone()).accessibility_label(sentence).checked(acknowledged.get()).on_change(
                                move |checked, window, _| {
                                    ack.set(checked);
                                    window.refresh();
                                },
                            ),
                        )
                    })
                    .child(
                        Text::new(trf!(
                            "Recorded in the desktop's log of operations, with its risk ({risk}), before it is sent.",
                            risk = tr(match plan.risk {
                                Risk::Low => later("low risk"),
                                Risk::Medium => later("medium risk"),
                                Risk::High => later("high risk"),
                            })
                        ))
                        .role(TextRole::Footnote)
                        .tone(prism_ui::prelude::Tone::Tertiary),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().child(Button::new("cancel", tr("Cancel")).outline()))
                    .child(DialogAction::new().child(confirm)),
            )
            .on_ok(move |_, _, cx| {
                let acknowledged = ack.get();
                if send.risk.needs_acknowledgement() && !acknowledged {
                    return false; // stays open: the button does nothing until it is ticked
                }
                let plan = send.clone();
                hub.update(cx, |hub, cx| hub.execute(plan, acknowledged, cx));
                true
            })
    });
}
