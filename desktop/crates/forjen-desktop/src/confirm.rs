//! The confirmation every change goes through: what will happen, how to take it back, and the exact
//! command. Nothing is sent until the person presses the button that names the change.

use forjen_desktop_core::ops::{Plan, Reversibility};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, WindowExt as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hub::Hub;
use crate::ui;

pub fn ask(hub: &Entity<Hub>, plan: Plan, window: &mut Window, cx: &mut App) {
    let hub = hub.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let final_ = plan.reversibility == Reversibility::Final;
        let send = plan.clone();
        let hub = hub.clone();
        let confirm = if final_ { Button::new("confirm").danger() } else { Button::new("confirm").primary() };
        dialog
            .title(plan.title.clone())
            .w(px(560.))
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_sm().child(plan.effect.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_start()
                            .child(Icon::new(if final_ { IconName::TriangleAlert } else { IconName::Undo2 }).text_color(if final_ {
                                cx.theme().red
                            } else {
                                cx.theme().muted_foreground
                            }))
                            .child(ui::muted(plan.undo.clone(), cx)),
                    )
                    .when_some(plan.preview.clone(), |this, preview| {
                        this.child(ui::section("What FORJEN will write", cx))
                            .child(div().p_2().rounded(cx.theme().radius).bg(cx.theme().muted).child(ui::mono(preview, cx)))
                    })
                    .child(ui::section("Command", cx))
                    .child(ui::terminal_command(plan.command_line(), cx))
                    .child(ui::muted("Recorded in the desktop's log of operations before it is sent.", cx)),
            )
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().child(Button::new("cancel").label("Cancel").outline()))
                    .child(DialogAction::new().child(confirm.label(plan.title.clone()))),
            )
            .on_ok(move |_, _, cx| {
                let plan = send.clone();
                hub.update(cx, |hub, cx| hub.ops.execute(plan, &mut hub.reader, cx));
                true
            })
    });
}
