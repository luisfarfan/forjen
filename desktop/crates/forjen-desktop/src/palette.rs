//! ⌘K: one search over the screens, the projects and the runs already read. It searches what is in
//! memory; it never asks FORJEN anything.

use std::cell::Cell;
use std::rc::Rc;

use forjen_desktop_core::fmt;
use gpui_kit::*;
use prism_ui::components::kit::{Command, CommandGroup, CommandItem, CommandState, WindowExt as _};
use prism_ui::prelude::{ActivePrism as _, IconName};

use crate::actions::{Module, Navigate, OpenPack, OpenProject, OpenRun};
use crate::hub::Hub;

/// Every screen, named with its area (`Efficiency › Runs`) and found by the question its area answers.
fn screens() -> CommandGroup {
    CommandGroup::new().label("Screens").items(Module::ALL.iter().map(|m| {
        let area = m.area();
        let label = if area.title() == m.title() { m.title().to_owned() } else { format!("{} › {}", area.title(), m.title()) };
        CommandItem::new().label(label).icon(m.icon()).keywords([area.question().to_owned()]).action(Box::new(Navigate(*m)))
    }))
}

fn projects(hub: &Hub) -> CommandGroup {
    let items: Vec<CommandItem> = hub
        .projects()
        .into_iter()
        .filter_map(|p| {
            let root = p.root()?.clone();
            Some(
                CommandItem::new()
                    .label(p.name.clone())
                    .icon(IconName::Folder)
                    .keywords([root.display().to_string()])
                    .action(Box::new(OpenProject(root.display().to_string()))),
            )
        })
        .take(200)
        .collect();
    CommandGroup::new().label("Projects").items(items)
}

/// The most recent runs of every history read, searchable by id, repository, branch, agent and labels.
fn runs(hub: &Hub) -> CommandGroup {
    let mut items = Vec::new();
    for (machine, hist) in hub.histories.iter() {
        for run in hist.history.runs().iter().take(400) {
            let label = format!("{} · {} · {} · {}", run.label, fmt::short_id(&run.id), run.state_text(), machine.name());
            let mut keywords = vec![run.id.clone(), run.code.repo.clone(), run.code.branch.clone(), run.requester.name.clone()];
            keywords.extend(run.requester.labels.values().cloned());
            items.push(
                CommandItem::new()
                    .label(label)
                    .icon(IconName::SquareTerminal)
                    .keywords(keywords)
                    .action(Box::new(OpenRun { machine: machine.name().to_owned(), id: run.id.clone() })),
            );
        }
    }
    CommandGroup::new().label("Runs").items(items)
}

/// The packs of the machine, found by their skills too; the lab's proposals; the machines.
fn governance(hub: &Hub) -> CommandGroup {
    let mut items = Vec::new();
    if let Some(catalog) = hub.lab.packs.value() {
        for p in &catalog.packs {
            let mut keywords = p.skills.clone();
            keywords.extend([p.owner.clone(), p.description.clone()]);
            items.push(
                CommandItem::new()
                    .label(format!("{} {} · pack · {} skills", p.name, p.version, p.skills.len()))
                    .icon(IconName::Inbox)
                    .keywords(keywords)
                    .action(Box::new(OpenPack(p.name.clone()))),
            );
        }
    }
    if let Some(list) = hub.lab.proposals.value() {
        for p in list.iter().rev().take(100) {
            let mut keywords = p.skills.clone();
            keywords.extend([p.id.clone(), p.pack.clone()]);
            items.push(
                CommandItem::new()
                    .label(format!("{} · proposal · {}", if p.summary.is_empty() { &p.id } else { &p.summary }, p.state))
                    .icon(IconName::Inbox)
                    .keywords(keywords)
                    .action(Box::new(Navigate(Module::Evolution))),
            );
        }
    }
    for m in hub.machines() {
        let host = hub.snapshots.get(&m).and_then(|s| s.value()).map(|s| s.host.id.clone()).unwrap_or_default();
        items.push(
            CommandItem::new()
                .label(format!("{} · machine", m.name()))
                .icon(IconName::LayoutDashboard)
                .keywords([host])
                .action(Box::new(Navigate(Module::Machines))),
        );
    }
    CommandGroup::new().label("Packs, proposals and machines").items(items)
}

pub fn open(hub: &Entity<Hub>, window: &mut Window, cx: &mut App) {
    let state = cx.new(|cx| CommandState::new(window, cx));
    let hub = hub.clone();
    let focus_on_mount = Rc::new(Cell::new(true));
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus_on_mount.replace(false) {
            let state = state.clone();
            window.defer(cx, move |window, cx| state.update(cx, |s, cx| s.focus(window, cx)));
        }
        let h = hub.read(cx);
        let command = Command::new(&state)
            .bordered(false)
            .rounded(px(cx.prism().tokens().geometry.popover_radius))
            .placeholder("Search screens, projects, runs, packs, skills, proposals and machines…")
            .min_h(px(360.))
            .max_h(px(420.))
            .group(screens())
            .group(projects(h))
            .group(governance(h))
            .group(runs(h));
        dialog.close_button(false).p_0().w(px(640.)).child(command)
    });
}
