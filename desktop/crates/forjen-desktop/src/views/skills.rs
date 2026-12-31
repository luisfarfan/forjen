//! Skills: the catalogue of the machine's packs (FORJEN 0.4.1 `pack-catalog`), what the lab saw of their
//! use, and the opportunities it found. A skill is created or changed through a proposal (Skill Evolution),
//! never written from here.

use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::lab::{Basis, Opportunity, PackEntry};
use forjen_desktop_core::trf;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::Button;

use crate::hub::{Hub, LabDoc};
use crate::ui::{self, Tone};
use crate::views::lab::{insight_row, lab_missing, refresh_button};
use forjen_desktop_core::request::Org;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .child(ui::lead(tr("Which skills do the agents have, which do they use, and which are worth improving?"), cx))
                .child(refresh_button("skills-read", entity, hub.lab.report.is_loading() || hub.lab.packs.is_loading(), LabDoc::Packs)),
        )
        .children(lab_missing(hub, tr("Skills"), cx))
        // What is worth improving first: the action of this screen.
        .child(ui::section(
            hub.lab.opportunity_pack().map_or_else(|| tr("Worth improving").to_owned(), |p| trf!("Worth improving in {pack}", pack = p)),
            cx,
        ))
        .child(match (&hub.lab.opportunities, hub.lab.opportunity_pack()) {
            (forjen_desktop_core::source::Source::Idle, None) => {
                ui::muted(tr("FORJEN looks for opportunities in one pack at a time; no installed pack has skills yet."), cx).into_any_element()
            }
            (source, _) => ui::source(source, cx, |o| {
                opportunities(entity, hub.org.org(), &o.pack, &o.opportunities, hub.caps.value().is_some_and(|c| c.feature("lab-propose-expect")), cx)
            }),
        })
        .child(ui::section(tr("Every skill, by use in the lab's period"), cx))
        .child(catalogue(hub, cx))
        .child(ui::section(tr("Packs"), cx))
        .child(ui::source(&hub.lab.packs, cx, |c| {
            v_flex().gap_2().children(c.packs.iter().map(|p| pack_card(entity, hub, p, cx))).into_any_element()
        }))
        .child(ui::source(&hub.lab.report, cx, |r| {
            let skill_insights: Vec<_> = r.insights.iter().filter(|i| i.kind.contains("skill")).collect();
            v_flex().gap_3().children(skill_insights.into_iter().map(|i| insight_row(i, cx))).into_any_element()
        }))
}

/// One row per skill: the packs installed say which exist, the lab says how each was used. A skill the
/// lab has not seen is "not seen", never 0; tokens are those of the sessions that used it, which overlap.
fn catalogue(hub: &Hub, cx: &App) -> AnyElement {
    let catalog = hub.lab.packs.value();
    let report = hub.lab.report.value();
    let packs = catalog.into_iter().flat_map(|c| c.packs.iter().map(|p| (p.name.as_str(), p.skills.as_slice())));
    let rows = forjen_desktop_core::skills::rows(packs, report.map_or(&[][..], |r| r.skills.as_slice()));
    if rows.is_empty() {
        return ui::source(&hub.lab.packs, cx, |_| ui::muted(tr("No skill installed in a pack, and none seen in use."), cx).into_any_element());
    }
    let total = rows.len();
    let used = rows.iter().filter(|r| r.use_.as_ref().is_some_and(|u| u.used())).count();
    let added = rows.iter().any(|r| r.use_.as_ref().is_some_and(|u| u.versions > 1 && u.used()));
    // Not in the report is "not seen"; the report not read is "not read": neither is 0.
    let absent = tr(if report.is_some() { later("not seen") } else { later("not read") });
    let n = |v: Option<String>, missing: &'static str| -> AnyElement {
        match v {
            Some(v) => ui::body(v, cx).into_any_element(),
            None => ui::caption(missing, cx).into_any_element(),
        }
    };
    const SHOWN: usize = 60;
    let columns = [
        ui::Column::text(later("Skill")),
        ui::Column::fixed(later("Pack"), 150.).optional(),
        ui::Column::number(later("Sessions"), 72.),
        ui::Column::number(later("Uses"), 56.),
        ui::Column::number(later("Their sessions' tokens"), 150.).optional(),
        ui::Column::number(later("Troubled"), 70.),
    ];
    let body: Vec<Vec<AnyElement>> = rows
        .iter()
        .take(SHOWN)
        .map(|r| {
            let u = r.use_.as_ref();
            vec![
                ui::strong(r.name.clone(), cx).truncate().into_any_element(),
                ui::caption(r.pack.clone().unwrap_or_else(|| tr("pack not known").into()), cx).truncate().into_any_element(),
                n(u.map(|u| u.sessions.to_string()), absent),
                n(u.map(|u| u.invocations.to_string()), absent),
                n(
                    u.filter(|u| u.tokens.without_cache_reads() > 0).map(|u| fmt::count(u.tokens.without_cache_reads())),
                    if u.is_some() { tr("not recorded") } else { absent },
                ),
                n(u.map(|u| u.troubled.to_string()), absent),
            ]
        })
        .collect();
    v_flex()
        .gap_2()
        .child(ui::caption(
            trf!(
                "{used} of {total} skills used in the period{listed}. Tokens are those of whole sessions that used the skill, without cache reads: they overlap and are not its own cost.{added}",
                used = used,
                total = total,
                listed = if total > SHOWN { trf!("; the {n} most used are listed", n = SHOWN) } else { String::new() },
                added = if added { tr(" A skill used at several versions adds them: a session that used two counts twice.") } else { "" }
            ),
            cx,
        ))
        .child(ui::table("skills-table", &columns, body, cx))
        .into_any_element()
}

fn pack_card(entity: &Entity<Hub>, hub: &Hub, p: &PackEntry, cx: &App) -> impl IntoElement {
    let open = hub.lab.opportunity_pack().as_deref() == Some(p.name.as_str());
    let (h, name) = (entity.clone(), p.name.clone());
    let (h2, name2) = (entity.clone(), p.name.clone());
    ui::card(SharedString::from(format!("pack-card-{}", p.name)), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().font_semibold().child(p.name.clone()))
                .child(ui::pill(
                    if p.valid { p.version.clone() } else { tr("unreadable pack.toml").into() },
                    if p.valid { Tone::Info } else { Tone::Bad },
                    cx,
                ))
                .child(ui::pill(p.origin.clone(), Tone::Muted, cx))
                .child(div().flex_1())
                .child(ui::muted(
                    format!(
                        "{} · {} · {}",
                        trn(p.skills.len(), "{n} skill", "{n} skills"),
                        trn(p.rules.len(), "{n} rule", "{n} rules"),
                        trn(p.commands.len(), "{n} command", "{n} commands")
                    ),
                    cx,
                ))
                .when(!p.skills.is_empty(), |this| {
                    this.child(
                        Button::new(SharedString::from(format!("pack-opps-{}", p.name)), tr("Opportunities"))
                            .small()
                            .ghost()
                            .selected(open)
                            .on_click(move |_, _, cx| h2.update(cx, |hub, cx| hub.select_pack(name2.clone(), cx))),
                    )
                })
                .child(Button::new(SharedString::from(format!("pack-{}", p.name)), tr("Versions and consumers")).small().ghost().on_click(
                    move |_, window, cx| {
                        h.update(cx, |hub, cx| hub.select_pack(name.clone(), cx));
                        window.dispatch_action(Box::new(crate::actions::Navigate(crate::actions::Module::Governance)), cx);
                    },
                )),
        )
        .when(!p.description.is_empty(), |this| this.child(ui::muted(p.description.clone(), cx)))
        .when(!p.owner.is_empty(), |this| this.child(ui::kv(tr("Owner"), p.owner.clone(), cx)))
}

fn opportunities(entity: &Entity<Hub>, org: Option<Org>, pack: &str, list: &[Opportunity], checked: bool, cx: &App) -> AnyElement {
    if list.is_empty() {
        return ui::muted(tr("The sessions show nothing worth changing in the period."), cx).into_any_element();
    }
    v_flex()
        .gap_2()
        .children(list.iter().enumerate().map(|(i, o)| {
            let basis = match o.basis {
                // How it was found, not a verdict: no tone says good or bad.
                Basis::Measured => ui::pill(tr("measured"), Tone::Muted, cx),
                Basis::Association => ui::pill(tr("association, not a cause"), Tone::Warn, cx),
                Basis::Other => ui::pill(tr("basis unknown"), Tone::Muted, cx),
            };
            // Opportunities are numbered from 1 in the order FORJEN listed them (`lab propose NUMBER`).
            let number = (i + 1) as u32;
            // Where FORJEN can check it, the draft is of the opportunity shown or of none.
            let expect = (checked && !o.printed.is_empty()).then(|| o.printed.clone());
            let plan = forjen_desktop_core::ops::plan_propose(number, (!pack.is_empty()).then_some(pack), &o.summary, expect);
            let hub = entity.clone();
            ui::card(SharedString::from(format!("opportunity-{pack}-{i}")), cx)
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(ui::pill(o.kind.clone(), Tone::Info, cx))
                        .child(ui::strong(o.summary.clone(), cx).flex_1())
                        .child(basis)
                        .child(ui::muted(trf!("seen {n}×", n = o.support), cx))
                        // A change is never made as an organization from here (only reads are): the
                        // organization's list is drafted from at a terminal, where FORJEN_ORG is the person's.
                        .when(org.is_none(), |this| {
                            this.child(
                                Button::new(SharedString::from(format!("propose-{number}")), tr("Draft a proposal…"))
                                    .small()
                                    .outline()
                                    .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan.clone(), window, cx)),
                            )
                        }),
                )
                .when_some(org.as_ref(), |this, org| {
                    this.child(ui::terminal_command(
                        format!(
                            "FORJEN_ORG={} forjen lab propose {number}{}",
                            org.as_str(),
                            if pack.is_empty() { String::new() } else { format!(" --pack {}", forjen_desktop_core::fmt::shell_word(pack)) }
                        ),
                        cx,
                    ))
                })
                .when(!o.skills.is_empty(), |this| this.child(ui::muted(trf!("Skills: {names}", names = o.skills.join(", ")), cx)))
                // Session ids are evidence to look up, not to read: how many, and the first one.
                .when_some(o.evidence.first(), |this, first| this.child(ui::caption(trf!("For example, session {id}", id = first), cx)))
        }))
        .into_any_element()
}
