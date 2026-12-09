//! The confirmation every change goes through: what will happen, how to take it back, and the exact
//! command. Nothing is sent until the person presses the button that names the change. What it asks is
//! proportional to the risk: a high-risk operation (it cannot be undone) needs the person to tick that
//! they understand before the button works, and the record keeps that they did.

use std::cell::Cell;
use std::rc::Rc;

use forjen_desktop_core::ops::{Plan, Risk};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, WindowExt as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hub::Hub;
use crate::ui::{self, Tone};

fn risk_badge(risk: Risk, cx: &App) -> impl IntoElement {
    let (tone, text) = match risk {
        Risk::Low => (Tone::Muted, "Low risk: another operation undoes it"),
        Risk::Medium => (Tone::Warn, "Medium risk: starts work or writes files; it can be undone or run again"),
        Risk::High => (Tone::Bad, "High risk: it cannot be undone"),
    };
    ui::pill(text, tone, cx)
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
        let confirm = if high { Button::new("confirm").danger() } else { Button::new("confirm").primary() };
        dialog
            .title(plan.title.clone())
            .w(px(580.))
            .child(
                v_flex()
                    .gap_3()
                    .child(risk_badge(plan.risk, cx))
                    .child(div().text_sm().child(plan.effect.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_start()
                            .child(Icon::new(if high { IconName::TriangleAlert } else { IconName::Undo2 }).text_color(if high {
                                cx.theme().red
                            } else {
                                cx.theme().muted_foreground
                            }))
                            .child(ui::muted(plan.undo.clone(), cx)),
                    )
                    .when_some(plan.preview.clone(), |this, preview| {
                        this.child(ui::section("What FORJEN says it will do", cx))
                            .child(div().p_2().rounded(cx.theme().radius).bg(cx.theme().muted).child(ui::mono(preview, cx)))
                    })
                    .child(ui::section("Command", cx))
                    .child(ui::terminal_command(plan.command_line(), cx))
                    .when_some(plan.acknowledgement(), |this, sentence| {
                        let ack = ack.clone();
                        this.child(
                            Checkbox::new("acknowledge").label(sentence.clone()).accessibility_label(sentence).checked(acknowledged.get()).on_click(
                                move |checked, window, _| {
                                    ack.set(*checked);
                                    window.refresh();
                                },
                            ),
                        )
                    })
                    .child(ui::muted(
                        format!("Recorded in the desktop's log of operations, with its risk ({}), before it is sent.", plan.risk.as_str()),
                        cx,
                    )),
            )
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                    .child(DialogAction::new().child(confirm.label(plan.title.clone()).disabled(!ready))),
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
