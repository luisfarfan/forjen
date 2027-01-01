//! Skills: the catalogue of the machine's packs (FORJEN 0.4.1 `pack-catalog`), what the lab saw of their
//! use, and the opportunities it found. A skill is created or changed by an agent a person hands a brief to,
//! through a proposal (Skill proposals): never written from here, and no agent is started from here.

use forjen_desktop_core::discovery::{self, Place};
use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::lab::{Basis, Opportunities, Opportunity, PackEntry};
use forjen_desktop_core::trf;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, IconName};

use crate::hub::{Hub, LabDoc};
use crate::ui::{self, Tone};
use crate::views::lab::{insight_row, lab_missing, refresh_button};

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
            hub.lab.opportunity_pack().map_or_else(|| tr("Worth a skill").to_owned(), |p| trf!("Worth a skill in {pack}", pack = p)),
            cx,
        ))
        // What a person asks for says more than the commands that followed: it goes first.
        .children(hub.lab.opportunity_pack().map(|pack| search(entity, pack, cx)))
        .child(match (&hub.lab.opportunities, hub.lab.opportunity_pack()) {
            (forjen_desktop_core::source::Source::Idle, None) => {
                ui::muted(tr("FORJEN looks for opportunities in one pack at a time; no installed pack has skills yet."), cx).into_any_element()
            }
            (source, _) => ui::source(source, cx, |o| opportunities(entity, hub, o, cx)),
        })
        .child(ui::section(tr("Every skill, by use in the lab's period"), cx))
        .child(catalogue(entity, hub, cx))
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
fn catalogue(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> AnyElement {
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
        ui::Column::number(later("Their sessions' tokens"), 176.).optional(),
        ui::Column::number(later("Troubled"), 112.),
        ui::Column::fixed(later("Improve it"), 120.),
    ];
    // A proposal is of a pack a person keeps: what ships inside FORJEN is not changed from here.
    let kept = |pack: &str| catalog.is_some_and(|c| c.packs.iter().any(|p| p.name == pack && p.origin != "embedded"));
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
                match r.pack.clone().filter(|p| kept(p)) {
                    Some(pack) => {
                        let row = r.clone();
                        let id = SharedString::from(format!("improve-{pack}-{}", r.name));
                        copy_brief(id, tr("Copy brief"), entity, move |hub| {
                            let org = hub.org.org();
                            Some(discovery::of_skill(
                                Place { org: org.as_ref(), pack: &pack, days: hub.settings.lab_days, harness: hub.org.harness_root() },
                                &row,
                            ))
                        })
                        .ghost()
                        .into_any_element()
                    }
                    None => div().into_any_element(),
                },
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

/// A button that copies a brief for an agent, written when it is pressed, and says where it goes next.
fn copy_brief(id: impl Into<ElementId>, label: &'static str, entity: &Entity<Hub>, write: impl Fn(&Hub) -> Option<String> + 'static) -> Button {
    let hub = entity.clone();
    Button::new(id, label).small().icon(IconName::Copy).on_click(move |_, window, cx| {
        let Some(text) = write(hub.read(cx)) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        use gpui_kit::component::WindowExt as _;
        window.push_notification(
            gpui_kit::component::notification::Notification::success(tr(
                "Brief copied. Paste it in Claude Code or Codex, in the repository you work in.",
            )),
            cx,
        );
    })
}

/// What FORJEN cannot count: the brief that has an agent look for it.
fn search(entity: &Entity<Hub>, pack: String, cx: &App) -> impl IntoElement {
    ui::card("brief-search-card", cx).child(
        h_flex()
            .gap_3()
            .items_center()
            .child(
                v_flex().flex_1().min_w_0().child(ui::strong(tr("What you ask for again and again"), cx)).child(ui::muted(
                    tr("FORJEN counts commands and does not keep what you ask. This brief has an agent read your sessions and show you what you repeat, before writing anything."),
                    cx,
                )),
            )
            .child(
                copy_brief("brief-search", tr("Copy the brief"), entity, move |hub| {
                    let org = hub.org.org();
                    Some(discovery::of_search(Place { org: org.as_ref(), pack: &pack, days: hub.settings.lab_days, harness: hub.org.harness_root() }))
                })
                .primary(),
            ),
    )
}

fn opportunities(entity: &Entity<Hub>, hub: &Hub, found: &Opportunities, cx: &App) -> AnyElement {
    let list = &found.opportunities;
    if list.is_empty() {
        return ui::muted(tr("The commands of the sessions show nothing worth a skill in the period."), cx).into_any_element();
    }
    const SHOWN: usize = 5;
    let order = discovery::reading_order(list);
    let shown = if hub.lab.every_opportunity { order.len() } else { SHOWN.min(order.len()) };
    let spacing = cx.prism().tokens().spacing;
    let more = (order.len() > SHOWN).then(|| {
        let label = if shown < order.len() { trf!("Show {n} more", n = order.len() - shown) } else { tr("Show less").to_owned() };
        let hub = entity.clone();
        let button = Button::new("opportunities-more", label).small().ghost().on_click(move |_, _, cx| {
            hub.update(cx, |hub, cx| {
                hub.lab.every_opportunity = !hub.lab.every_opportunity;
                cx.notify();
            })
        });
        h_flex().px(px(spacing.lg)).py(px(spacing.xs)).border_t_1().border_color(ui::separator_color(cx)).child(button)
    });
    // One child: the card puts its own space between its children, and the rows are parted by a line.
    let rows =
        v_flex()
            .children(order[..shown].iter().enumerate().map(|(row, &i)| {
                opportunity(entity, hub, found, i, cx).when(row > 0, |this| this.border_t_1().border_color(ui::separator_color(cx)))
            }))
            .children(more);
    v_flex()
        .gap_2()
        .when(list.iter().any(|o| o.kind == "create"), |this| {
            this.child(ui::caption(
                tr("A sequence many sessions repeat may be ordinary work: the brief asks the agent to decide first whether it deserves a skill."),
                cx,
            ))
        })
        .child(ui::card("opportunities", cx).padding(0.).child(rows))
        .into_any_element()
}

/// One opportunity in two lines: what it is and what repeats, then how much, where and when. `i` is its place in
/// FORJEN's list, whatever row it is drawn in.
fn opportunity(entity: &Entity<Hub>, hub: &Hub, found: &Opportunities, i: usize, cx: &App) -> Div {
    let o = &found.opportunities[i];
    let basis = match o.basis {
        // Counted: nothing to warn of.
        Basis::Measured => None,
        Basis::Association => Some(ui::pill(tr("association, not a cause"), Tone::Warn, cx)),
        Basis::Other => Some(ui::pill(tr("basis unknown"), Tone::Muted, cx)),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let brief = copy_brief(SharedString::from(format!("brief-{i}")), tr("Copy brief"), entity, move |hub| {
        let found = hub.lab.opportunities.value()?;
        let org = hub.org.org();
        let at = Place { org: org.as_ref(), pack: &found.pack, days: hub.settings.lab_days, harness: hub.org.harness_root() };
        // Opportunities are numbered from 1 in the order FORJEN listed them (`lab propose NUMBER`).
        Some(discovery::of_opportunity(at, i + 1, found.opportunities.get(i)?, &found.seen))
    });
    let spacing = cx.prism().tokens().spacing;
    let title = discovery::title(o);
    // One line in the row; the whole sentence on hover, and in the brief.
    let whole: SharedString = title.clone().into();
    h_flex()
        .gap(px(spacing.md))
        .px(px(spacing.lg))
        .py(px(spacing.sm))
        .items_center()
        .child(
            v_flex()
                .id(SharedString::from(format!("opportunity-{i}")))
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .tooltip(move |window, cx| prism_ui::components::kit::Tooltip::new(whole.clone()).build(window, cx))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(ui::pill(discovery::kind(&o.kind), Tone::Info, cx))
                        .children(basis)
                        .child(ui::strong(title, cx).flex_1().min_w_0().truncate()),
                )
                .children(discovery::seen_line(o, &found.seen, now).map(|line| ui::caption(line, cx).truncate())),
        )
        .children(draft(entity, hub, &found.pack, i, o))
        .child(brief.outline())
}

/// Drafting it from here: only where FORJEN can do it whole. A new skill needs who receives it, which the
/// brief has the agent propose; and a change is never made as an organization from here (only reads are).
fn draft(entity: &Entity<Hub>, hub: &Hub, pack: &str, i: usize, o: &Opportunity) -> Option<Button> {
    if o.kind == "create" || hub.org.org().is_some() {
        return None;
    }
    let number = (i + 1) as u32;
    // Where FORJEN can check it, the draft is of the opportunity shown or of none.
    let checked = hub.caps.value().is_some_and(|c| c.feature("lab-propose-expect"));
    let expect = (checked && !o.printed.is_empty()).then(|| o.printed.clone());
    let plan = forjen_desktop_core::ops::plan_propose(number, (!pack.is_empty()).then_some(pack), &o.summary, expect);
    let hub = entity.clone();
    Some(
        Button::new(SharedString::from(format!("propose-{number}")), tr("Draft a proposal…"))
            .small()
            .ghost()
            .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan.clone(), window, cx)),
    )
}
