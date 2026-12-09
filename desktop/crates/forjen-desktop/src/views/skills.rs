//! Skills: the catalogue of the machine's packs (FORJEN 0.4.1 `pack-catalog`), what the lab saw of their
//! use, and the opportunities it found. A skill is created or changed through a proposal (Skill Evolution),
//! never written from here.

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::{Basis, Opportunity, PackEntry};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hub::{Hub, LabDoc};
use crate::ui::{self, Tone};
use crate::views::lab::{insight_row, lab_missing, refresh_button};

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_5()
        .p_6()
        .child(
            h_flex()
                .justify_between()
                .child(ui::header("Skills", "The packs of this machine and their skills, how agents used them, and what is worth changing.", cx))
                .child(refresh_button("skills-read", entity, hub.lab.report.is_loading() || hub.lab.packs.is_loading(), LabDoc::Packs)),
        )
        .children(lab_missing(hub, "Skills", cx))
        .child(ui::section("Catalogue", cx))
        .child(ui::source(&hub.lab.packs, cx, |c| {
            v_flex().gap_2().children(c.packs.iter().map(|p| pack_card(entity, hub, p, cx))).into_any_element()
        }))
        .child(ui::section("Use in the lab's period", cx))
        .child(ui::source(&hub.lab.report, cx, |r| {
            let skill_insights: Vec<_> = r.insights.iter().filter(|i| i.kind.contains("skill")).collect();
            v_flex()
                .gap_3()
                .child(crate::views::agents::usage_table("Skills in use", &r.skills, cx))
                .children(skill_insights.into_iter().map(|i| insight_row(i, cx)))
                .into_any_element()
        }))
        .child(ui::section(format!("Opportunities{}", hub.lab.opportunity_pack().map(|p| format!(" in {p}")).unwrap_or_default()), cx))
        .child(match (&hub.lab.opportunities, hub.lab.opportunity_pack()) {
            (forjen_desktop_core::source::Source::Idle, None) => {
                ui::muted("FORJEN looks for opportunities in one pack at a time; no installed pack has skills yet.", cx).into_any_element()
            }
            (source, _) => ui::source(source, cx, |o| {
                opportunities(entity, &o.pack, &o.opportunities, hub.caps.value().is_some_and(|c| c.feature("lab-propose-expect")), cx)
            }),
        })
}

fn pack_card(entity: &Entity<Hub>, hub: &Hub, p: &PackEntry, cx: &App) -> impl IntoElement {
    let open = hub.lab.opportunity_pack().as_deref() == Some(p.name.as_str());
    let (h, name) = (entity.clone(), p.name.clone());
    let (h2, name2) = (entity.clone(), p.name.clone());
    ui::card(cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().font_semibold().child(p.name.clone()))
                .child(ui::pill(
                    if p.valid { p.version.clone() } else { "unreadable pack.toml".into() },
                    if p.valid { Tone::Info } else { Tone::Bad },
                    cx,
                ))
                .child(ui::pill(p.origin.clone(), Tone::Muted, cx))
                .child(div().flex_1())
                .child(ui::muted(format!("{} skills · {} rules · {} commands", p.skills.len(), p.rules.len(), p.commands.len()), cx))
                .when(!p.skills.is_empty(), |this| {
                    this.child(
                        Button::new(SharedString::from(format!("pack-opps-{}", p.name)))
                            .xsmall()
                            .map(|b| if open { b.primary() } else { b.ghost() })
                            .label("Opportunities")
                            .on_click(move |_, _, cx| h2.update(cx, |hub, cx| hub.select_pack(name2.clone(), cx))),
                    )
                })
                .child(Button::new(SharedString::from(format!("pack-{}", p.name))).xsmall().ghost().label("Versions and consumers").on_click(
                    move |_, window, cx| {
                        h.update(cx, |hub, cx| hub.select_pack(name.clone(), cx));
                        window.dispatch_action(Box::new(crate::actions::Navigate(crate::actions::Module::Governance)), cx);
                    },
                )),
        )
        .when(!p.description.is_empty(), |this| this.child(ui::muted(p.description.clone(), cx)))
        .child(ui::kv("Owner", if p.owner.is_empty() { fmt::UNKNOWN } else { &p.owner }, cx))
        .when(!p.skills.is_empty(), |this| {
            this.child(h_flex().gap_1().flex_wrap().children(p.skills.iter().map(|s| ui::pill(s.clone(), Tone::Muted, cx))))
        })
}

fn opportunities(entity: &Entity<Hub>, pack: &str, list: &[Opportunity], checked: bool, cx: &App) -> AnyElement {
    if list.is_empty() {
        return ui::muted("The sessions show nothing worth changing in the period.", cx).into_any_element();
    }
    v_flex()
        .gap_2()
        .children(list.iter().enumerate().map(|(i, o)| {
            let basis = match o.basis {
                Basis::Measured => ui::pill("measured", Tone::Good, cx),
                Basis::Association => ui::pill("association, not a cause", Tone::Warn, cx),
                Basis::Other => ui::pill("basis unknown", Tone::Muted, cx),
            };
            // Opportunities are numbered from 1 in the order FORJEN listed them (`lab propose NUMBER`).
            let number = (i + 1) as u32;
            // Where FORJEN can check it, the draft is of the opportunity shown or of none.
            let expect = (checked && !o.printed.is_empty()).then(|| o.printed.clone());
            let plan = forjen_desktop_core::ops::plan_propose(number, (!pack.is_empty()).then_some(pack), &o.summary, expect);
            let hub = entity.clone();
            ui::card(cx)
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(ui::pill(o.kind.clone(), Tone::Info, cx))
                        .child(div().text_sm().font_semibold().flex_1().child(o.summary.clone()))
                        .child(basis)
                        .child(ui::muted(format!("seen {}×", o.support), cx))
                        .child(
                            Button::new(SharedString::from(format!("propose-{number}")))
                                .xsmall()
                                .outline()
                                .label("Draft a proposal…")
                                .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan.clone(), window, cx)),
                        ),
                )
                .when(!o.skills.is_empty(), |this| this.child(ui::muted(format!("Skills: {}", o.skills.join(", ")), cx)))
                .children(o.evidence.iter().take(3).map(|e| ui::mono(e.clone(), cx).text_color(cx.theme().muted_foreground)))
        }))
        .into_any_element()
}
