//! One repository: what it needs and the command that settles it, whether its current code is proven,
//! what it receives, and the way to its pages.

use forjen_desktop_core::i18n::tr;
use forjen_desktop_core::trf;
use std::path::Path;

use forjen_contract::harness::HarnessState;
use forjen_desktop_core::certify::{Certified, under};
use forjen_desktop_core::fmt;
use forjen_desktop_core::repositories::Row;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, IconButton, IconName, Text, TextRole};

use super::RepositoriesView;
use crate::actions::{CloseDetail, Module, Navigate};
use crate::hub::Hub;
use crate::ui::{self, Tone};

pub fn render(hub: &Hub, path: &Path, row: Option<&Row>, activity: Option<String>, cx: &Context<RepositoriesView>) -> AnyElement {
    let spacing = cx.prism().tokens().spacing;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let name = row.map_or_else(|| forjen_desktop_core::projects::project_name(&hub.projects(), path), |r| r.name.clone());
    v_flex()
        .gap(px(spacing.md))
        .child(
            h_flex()
                .items_start()
                .gap(px(spacing.sm))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(Text::new(name).role(TextRole::Title2))
                        .child(ui::mono_muted(fmt::home_path(path, home.as_deref()), cx)),
                )
                .child(
                    IconButton::new("repository-close", IconName::X, tr("Close"))
                        .shortcut("esc")
                        .small()
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(CloseDetail), cx)),
                ),
        )
        .child(h_flex().flex_wrap().gap(px(spacing.xs)).children(Module::OF_A_REPOSITORY.map(|m| {
            Button::new(SharedString::from(format!("repository-open-{m:?}")), m.title())
                .small()
                .outline()
                .icon(m.icon())
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(Navigate(m)), cx))
        })))
        .children(row.and_then(|r| standard(hub, r, cx)))
        .child(ui::section(tr("Current code"), cx))
        .child(code(path, row.and_then(|r| r.code.as_ref()), hub.certification.set.is_loading() || hub.certification.want, cx))
        .children(
            receives(hub, path)
                .map(|packs| v_flex().child(ui::section(tr("Packs it receives"), cx)).children(packs.into_iter().map(|p| ui::body(p, cx)))),
        )
        .children(activity.map(|a| v_flex().child(ui::section(tr("Checks on this machine"), cx)).child(ui::muted(format!("{a}."), cx))))
        .into_any_element()
}

/// A command to run at a terminal, whole however narrow the panel is, and a button that copies it.
fn command(id: &'static str, text: String, cx: &App) -> impl IntoElement {
    let copied = text.clone();
    v_flex()
        .gap(px(cx.prism().tokens().spacing.xs))
        .child(v_flex().p_2().rounded(ui::radius(cx)).bg(ui::code_fill(cx)).children(text.lines().map(|l| ui::mono(l.to_owned(), cx))))
        .child(
            h_flex().child(
                Button::new(id, tr("Copy"))
                    .small()
                    .outline()
                    .icon(IconName::Copy)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
            ),
        )
}

/// Where it stands against the organization's standard, and what settles it.
fn standard(hub: &Hub, r: &Row, cx: &App) -> Option<Div> {
    let state = r.standard?;
    let spacing = cx.prism().tokens().spacing;
    let update = || {
        let root = hub.org.harness_root()?;
        let text = format!("forjen harness update -C {}", fmt::shell_word(&root.display().to_string()));
        Some(
            v_flex()
                .gap(px(spacing.sm))
                .child(ui::muted(tr("To settle it, run this in a terminal. It updates every repository that is behind, not only this one."), cx))
                .child(command("repository-update", text, cx)),
        )
    };
    let body = v_flex().gap(px(spacing.sm));
    Some(match state {
        HarnessState::Drift => body
            .child(ui::section(tr("What an update would change"), cx))
            .children(r.changes.iter().map(|c| ui::body(c.clone(), cx)))
            .when(r.changes.is_empty(), |this| this.child(ui::muted(tr("FORJEN does not say what differs."), cx)))
            .children(update()),
        HarnessState::Moved => body
            .child(ui::section(tr("It moved to another folder"), cx))
            .child(ui::muted(
                trf!("The organization’s list still has {folder}.", folder = r.listed_at.as_deref().unwrap_or(tr("its old folder"))),
                cx,
            ))
            .children(update()),
        HarnessState::Unable => body
            .child(ui::section(tr("Why it can’t be read"), cx))
            .children(r.problems.iter().map(|p| ui::body(p.clone(), cx)))
            .when(r.problems.is_empty(), |this| this.child(ui::muted(tr("FORJEN gives no reason."), cx))),
        HarnessState::Current => body.child(ui::section(tr("Standard"), cx)).child(ui::muted(tr("It follows the organization’s standard."), cx)),
        HarnessState::Absent => return None,
    })
}

fn code(path: &Path, state: Option<&Certified>, reading: bool, cx: &App) -> Div {
    let body = v_flex().gap(px(cx.prism().tokens().spacing.sm));
    match state {
        Some(Certified::Proven(c)) => body.child(ui::body(tr("This exact version passed its full check."), cx)).child(ui::muted(
            trf!(
                "{when}, commit {commit}, FORJEN {version}.",
                when = fmt::moment(&c.certified_at),
                commit = fmt::short_id(&c.commit),
                version = c.forjen
            ),
            cx,
        )),
        Some(Certified::NotOnRecord) => {
            let path = fmt::shell_word(&path.display().to_string());
            body.child(ui::body(tr("No full check of this exact version is on record here. That is not a failure."), cx))
                .child(ui::muted(
                    tr("To prove it, approve its commands (once, your decision) and check it. A pass in CI, on another machine or in a worktree does not count here."),
                    cx,
                ))
                .child(command("repository-prove", format!("forjen trust -C {path}\nforjen verify -C {path}"), cx))
        }
        Some(Certified::NotJudged(why)) => body
            .child(div().flex().child(ui::pill(tr("Can’t be checked"), Tone::Bad, cx)))
            .child(ui::muted(trf!("FORJEN says: {why}", why = why), cx)),
        None if reading => body.child(ui::muted(tr("Reading…"), cx)),
        None => body.child(ui::muted(tr("Not read for this repository."), cx)),
    }
}

/// Each pack at the version it has, and the one the organization gives when they differ.
fn receives(hub: &Hub, path: &Path) -> Option<Vec<String>> {
    let fleet = hub.lab.fleet.value().filter(|_| crate::state::lab::fleet_of_harness(hub))?;
    let root = hub.org.harness_root()?;
    let packs = &fleet.repos.iter().find(|r| under(root, &r.path) == path)?.packs;
    let one = |p: &forjen_desktop_core::model::lab::PackState| {
        if p.installed == p.locked {
            format!("{} {}", p.name, p.installed)
        } else {
            trf!("{name} {installed}, to update to {locked}", name = p.name, installed = p.installed, locked = p.locked)
        }
    };
    (!packs.is_empty()).then(|| packs.iter().map(one).collect())
}
