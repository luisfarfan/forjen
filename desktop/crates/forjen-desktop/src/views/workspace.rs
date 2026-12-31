//! The workspace chosen in Organization → Harness: every checkout of its repositories (`harness
//! checkouts`) and what each repository is made of (`harness inventory`, with `--tasks` beside it). Each is
//! read only when asked, for the organization chosen. FORJEN's words are kept: what it could not read is
//! said so, never shown as zero or clean, and a suite that passed here is not called certified.

use forjen_contract::harness::{CheckoutRepo, CheckoutState, DiscoveryState};
use forjen_contract::inventory::{InventoryEntry, InventoryReport, InventoryTasks, RecordState};
use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::model::CheckoutReport;
use forjen_desktop_core::org::OrgDoc;
use forjen_desktop_core::source::Source;
use forjen_desktop_core::trf;
use forjen_desktop_core::workspace::{self as ws, SuiteGroup};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, IconName};

use super::organization::{CARDS_SHOWN, ROWS_IN_VIEW, more, row_height};
use crate::hub::Hub;
use crate::state::org as reads;
use crate::ui::{self, Tone};

/// Lines of one list inside a repository's card (suites, unknown tools) drawn before the rest is counted.
const LINES_SHOWN: usize = 20;

const CHECKOUTS: &[OrgDoc] = &[OrgDoc::Checkouts];
const INVENTORY: &[OrgDoc] = &[OrgDoc::Inventory, OrgDoc::InventoryTasks];

/// A button that reads `docs` of the workspace chosen, or asks for one first.
fn read_button(entity: &Entity<Hub>, hub: &Hub, id: &'static str, (read, pick): (&'static str, &'static str), docs: &'static [OrgDoc]) -> Button {
    let chosen = reads::workspace_or_default(hub).is_some();
    let loading = docs.iter().any(|d| match d {
        OrgDoc::Checkouts => hub.org.docs.checkouts.is_loading(),
        OrgDoc::Inventory => hub.org.docs.inventory.is_loading(),
        _ => hub.org.docs.inventory_tasks.is_loading(),
    });
    let h = entity.clone();
    Button::new(id, if chosen { read } else { pick })
        .small()
        .outline()
        .icon(IconName::Search)
        .loading(loading)
        .on_click(move |_, _, cx| h.update(cx, |hub, cx| reads::read_workspace(hub, docs, cx)))
}

// Checkouts

pub fn checkouts(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let source = &hub.org.docs.checkouts;
    ui::stack(cx)
        .child(ui::section(tr("Where each repository is checked out"), cx))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(read_button(entity, hub, "org-checkouts", (tr("Show every checkout"), tr("Checkouts of a workspace…")), CHECKOUTS))
                .child(ui::caption(tr("Every copy (worktree) git knows of each repository, with its branch and uncommitted work. Only read: nothing is created, moved or removed."), cx)),
        )
        .when(!matches!(source, Source::Idle), |this| this.child(ui::source(source, cx, |r| checkout_report(entity, r, cx).into_any_element())))
}

fn checkout_report(entity: &Entity<Hub>, r: &CheckoutReport, cx: &App) -> Div {
    let row = row_height(cx);
    let total = ws::checkout_count(&r.repos);
    let (h_repos, h_list) = (entity.clone(), entity.clone());
    ui::stack(cx)
        .child(ui::muted(
            trf!(
                "{root}: {repos}, {checkouts}.",
                root = r.root,
                repos = trn(r.repos.len(), "{n} repository", "{n} repositories"),
                checkouts = trn(total, "{n} checkout", "{n} checkouts")
            ),
            cx,
        ))
        .when(!r.repos.is_empty(), |this| {
            this.child(
                div().h(row * r.repos.len().min(ROWS_IN_VIEW) as f32).child(
                    uniform_list("org-checkout-repos", r.repos.len(), move |range, _, cx| {
                        let Some(found) = h_repos.read(cx).org.docs.checkouts.value() else { return Vec::new() };
                        found.repos.get(range).unwrap_or_default().iter().map(|repo| repo_summary(repo, row, cx)).collect()
                    })
                    .h_full(),
                ),
            )
        })
        .when(total > 0, |this| {
            this.child(ui::section(trf!("Checkouts ({total})", total = total), cx)).child(
                div().h(row * total.min(ROWS_IN_VIEW) as f32).child(
                    uniform_list("org-checkouts", total, move |range, _, cx| {
                        let Some(found) = h_list.read(cx).org.docs.checkouts.value() else { return Vec::new() };
                        range.filter_map(|i| ws::checkout_at(&found.repos, i)).map(|(repo, c)| checkout_row(repo, c, row, cx)).collect()
                    })
                    .h_full(),
                ),
            )
        })
        .children(ui::unknowns(&r.unknowns, cx))
}

fn repo_summary(repo: &CheckoutRepo, height: Pixels, cx: &App) -> Div {
    let summary = ws::checkout_summary(&repo.checkouts);
    let text = ws::checkout_text(&summary).unwrap_or_else(|| tr("no checkout listed: not read").to_owned());
    let tone = if summary.total == 0 || summary.unreadable + summary.harness_unknown > 0 {
        Tone::Muted
    } else if summary.uncommitted + summary.harness_differs + summary.missing > 0 {
        Tone::Warn
    } else {
        Tone::Good
    };
    h_flex()
        .w_full()
        .h(height)
        .gap_3()
        .items_center()
        .child(ui::body(repo.path.clone(), cx).w(px(220.)).flex_shrink_0().truncate())
        .child(div().w(px(110.)).flex_shrink_0().child(ui::pill(trn(summary.total as usize, "{n} checkout", "{n} checkouts"), tone, cx)))
        .child(ui::caption(text, cx).flex_1().min_w_0().truncate())
}

fn checkout_row(repo: &CheckoutRepo, c: &CheckoutState, height: Pixels, cx: &App) -> Div {
    let (changes_level, changes) = ws::changes_text(c);
    let (drift_level, drift) = ws::drift_text(c.harness);
    let at = if c.branch.is_empty() {
        trf!("detached {commit}", commit = fmt::short_id(&c.head))
    } else {
        format!("{} {}", c.branch, fmt::short_id(&c.head))
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    let runs = match (c.runs, c.last_run) {
        (0, _) => tr("no run in 30 days").to_owned(),
        (n, Some(last)) => trf!("{runs} in 30 days, last {ago}", runs = trn(n as usize, "{n} run", "{n} runs"), ago = fmt::ago(last as f64, now)),
        (n, None) => trf!("{runs} in 30 days", runs = trn(n as usize, "{n} run", "{n} runs")),
    };
    let facts: Vec<String> = [
        c.main.then(|| tr("main").to_owned()),
        c.locked.then(|| tr("locked").to_owned()),
        (!c.rein_change.is_empty()).then(|| format!("rein {}", c.rein_change)),
    ]
    .into_iter()
    .flatten()
    .chain([runs, c.path.clone()])
    .collect();
    h_flex()
        .w_full()
        .h(height)
        .gap_3()
        .items_center()
        .child(ui::body(repo.path.clone(), cx).w(px(140.)).flex_shrink_0().truncate())
        .child(ui::mono_muted(at, cx).w(px(180.)).flex_shrink_0().truncate())
        .child(div().w(px(120.)).flex_shrink_0().child(ui::pill(changes, ui::level_tone(changes_level), cx)))
        .child(div().w(px(130.)).flex_shrink_0().child(ui::pill(drift, ui::level_tone(drift_level), cx)))
        .child(ui::caption(facts.join(" · "), cx).flex_1().min_w_0().truncate())
}

// Inventory

pub fn inventory(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let docs = &hub.org.docs;
    ui::stack(cx)
        .child(ui::section(tr("What each repository is made of"), cx))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(read_button(entity, hub, "org-inventory", (tr("Show what each is made of"), tr("Inventory a workspace…")), INVENTORY))
                .child(ui::caption(
                    tr("Each repository's stacks, tasks, test suites and the tools they need, from its own files. Only read: nothing is run."),
                    cx,
                )),
        )
        .when(!matches!(docs.inventory, Source::Idle), |this| {
            this.child(ui::source(&docs.inventory, cx, |r| report(r, &docs.inventory_tasks, cx).into_any_element()))
        })
}

fn report(r: &InventoryReport, tasks: &Source<InventoryTasks>, cx: &App) -> Div {
    let reading = tasks.value();
    let t = ws::totals(r, reading);
    let suites_hint = if reading.is_some() { tr("distinct by what they test, added up") } else { tr("each name apart: identities not read") };
    ui::stack(cx)
        .child(
            ui::figures(cx)
                .child(ui::stat(
                    tr("Repositories"),
                    t.repos.to_string(),
                    trf!("under {root} · FORJEN {version}", root = r.root, version = r.forjen),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(tr("Tasks"), t.tasks.to_string(), tr("declared by their runners"), Tone::Muted, cx))
                .child(ui::stat(
                    tr("Unknown tools"),
                    t.unknown_tools.to_string(),
                    tr("distinct: no stack or manifest accounts for them"),
                    if t.unknown_tools > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                ))
                .child(ui::stat(tr("Suites"), t.suites.to_string(), suites_hint, Tone::Muted, cx)),
        )
        .children(match tasks {
            Source::Loading => Some(ui::reading(cx).into_any_element()),
            _ => tasks.problem().map(|p| ui::problem(p, cx).into_any_element()),
        })
        .children(r.repos.iter().take(CARDS_SHOWN).map(|e| repo_card(e, reading.and_then(|x| ws::tasks_of(x, &e.path)), cx)))
        .children(more(r.repos.len(), "forjen harness inventory", cx))
}

fn record_text(record: RecordState) -> (Tone, &'static str) {
    match record {
        RecordState::New => (Tone::Info, tr("not recorded before")),
        RecordState::Changed => (Tone::Warn, tr("changed since recorded")),
        RecordState::Unchanged => (Tone::Good, tr("as recorded")),
        RecordState::Unrecorded => (Tone::Muted, tr("nowhere to record it")),
    }
}

fn repo_card(e: &InventoryEntry, reading: Option<&forjen_contract::inventory::TasksOfRepo>, cx: &App) -> impl IntoElement {
    let inv = &e.inventory;
    let found = e.state == DiscoveryState::Found;
    let (record_tone, record) = record_text(e.record);
    let tasks = match reading {
        Some(r) => {
            let shapes: Vec<String> = ws::by_shape(r).into_iter().map(|(s, n)| format!("{n} {}", ws::shape_text(s))).collect();
            let dynamic = match ws::dynamic_count(r) {
                0 => String::new(),
                n => trf!(" · {n} dynamic: what they run is known only when they run", n = n),
            };
            format!("{}: {}{dynamic}", inv.tasks.len(), shapes.join(" · "))
        }
        None => trf!("{n}: shapes not read", n = inv.tasks.len()),
    };
    let declared = reading.map_or_else(|| tr("not read").to_owned(), |r| join_or(&ws::declared(r), tr("none")));
    let groups = ws::suite_groups(e, reading);
    let unknown = ws::unknown_tools(inv);
    ui::card(SharedString::from(format!("inventory-{}", e.path)), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(ui::strong(e.path.clone(), cx))
                .child(ui::pill(if found { tr("found") } else { tr("not judged") }, if found { Tone::Good } else { Tone::Muted }, cx))
                .child(ui::pill(record, record_tone, cx))
                .when(inv.truncated, |this| this.child(ui::pill(tr("too many files: may be incomplete"), Tone::Warn, cx))),
        )
        .children(e.problems.iter().map(|p| ui::caption(p.clone(), cx)))
        .child(ui::kv(tr("Tasks"), tasks, cx))
        .child(ui::muted(if groups.is_empty() { tr("Suites: none found").to_owned() } else { trf!("Suites ({n})", n = groups.len()) }, cx))
        .children(groups.iter().take(LINES_SHOWN).map(|g| suite_line(g, cx)))
        .children(lines_more(groups.len(), cx))
        .child(ui::kv(tr("Tools its manifests declare"), declared, cx))
        .when(!unknown.is_empty(), |this| {
            this.child(ui::muted(trf!("Unknown tools ({n})", n = unknown.len()), cx))
                .children(unknown.iter().take(LINES_SHOWN).map(|u| {
                    v_flex()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(ui::mono(u.tool.clone(), cx))
                                .child(ui::caption(trf!("in {task}", task = u.task), cx)),
                        )
                        .when(!u.hint.is_empty(), |this| this.child(ui::caption(u.hint.clone(), cx)))
                }))
                .children(lines_more(unknown.len(), cx))
        })
}

fn suite_line(g: &SuiteGroup, cx: &App) -> Div {
    let first = g.names.first().cloned().unwrap_or_default();
    let variants = g.names.iter().skip(1).cloned().collect::<Vec<_>>();
    let passed = match (g.verified.len(), g.names.len()) {
        (0, _) => None,
        (v, n) if v == n => Some(tr("passed here on this commit").to_owned()),
        _ => Some(trf!("passed here on this commit: {names}", names = g.verified.join(", "))),
    };
    h_flex()
        .gap_2()
        .items_center()
        .flex_wrap()
        .child(ui::mono(first, cx))
        .when(!variants.is_empty(), |this| this.child(ui::caption(trf!("variants: {names}", names = variants.join(", ")), cx)))
        .children(passed.map(|p| ui::pill(p, Tone::Good, cx)))
}

fn lines_more(total: usize, cx: &App) -> Option<Div> {
    (total > LINES_SHOWN).then(|| ui::caption(trf!("{n} more: `forjen harness inventory` lists them all.", n = total - LINES_SHOWN), cx))
}

fn join_or(list: &[String], none: &str) -> String {
    if list.is_empty() { none.to_owned() } else { list.join(", ") }
}
