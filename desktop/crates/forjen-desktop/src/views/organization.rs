//! Organization: one organization at a time, chosen at the top, and what FORJEN says about it: its
//! harness (where each repository stands, what an update would change, what a workspace holds), where
//! its verification time went (bottlenecks) and the experiments written down against them. Every request
//! is made with `FORJEN_ORG` set to the organization chosen; choosing another forgets what was shown.
//! FORJEN's order and words are kept: nothing is ranked or scored again here, and what it does not
//! measure (what a fix costs, what it could break) is said, never filled in.

use forjen_contract::harness::{Conflict, HarnessRepo};
use forjen_desktop_core::fmt;
use forjen_desktop_core::model::org::{BottleneckReport, ExperimentList, ListedExperiment};
use forjen_desktop_core::model::{HarnessDiscovery, HarnessReport};
use forjen_desktop_core::org::{self, OrgDoc, OrgView};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Card, IconName};

use crate::actions::{Module, Navigate, OpenRun};
use crate::hub::Hub;
use crate::state::org as reads;
use crate::ui::{self, Tone};

/// Rows of a repository table shown before it scrolls; the rows themselves are drawn only when in view.
pub(super) const ROWS_IN_VIEW: usize = 12;

/// Rows of the Harness repository list drawn in the page's own scroll; a longer fleet scrolls inside.
const ROWS_DRAWN: usize = 60;
/// Cards of varying height (a plan's repositories, conflicts, experiments) are drawn up to this many; the
/// rest are counted, with the command that lists them all.
pub(super) const CARDS_SHOWN: usize = 50;

/// What is not drawn of `total`, and where to read it all.
pub(super) fn more(total: usize, command: &str, cx: &App) -> Option<Div> {
    (total > CARDS_SHOWN).then(|| ui::muted(format!("{} more not shown here: `{command}` lists them all.", total - CARDS_SHOWN), cx))
}
/// Runs of a bottleneck's evidence offered to open.
const RUNS_OFFERED: usize = 2;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = match hub.org.view {
        OrgView::Harness => ui::header(
            "Harness",
            "Is every repository in step with the organization's standard? What each one receives, what an update would change, and the conflicts waiting for a decision.",
            cx,
        ),
        OrgView::Bottlenecks => ui::header(
            "Bottlenecks",
            "Where is verification time lost? The slowest, failing and longest-waiting checks, ranked by FORJEN, with the runs behind each.",
            cx,
        ),
        OrgView::Experiments => ui::header(
            "Experiments",
            "Did the changes we tried actually help? Each experiment compares runs before and after a change; a verdict compares runs, it does not prove a cause.",
            cx,
        ),
    };
    if hub.settings.organizations.is_empty() {
        return ui::screen(cx).child(header).child(no_organization(cx));
    }
    // "This machine" chosen: these screens read an organization's harness, so they say which to choose.
    if hub.org.selected.is_none() {
        return ui::screen(cx).child(header).child(ui::empty(
            IconName::Building2,
            "Choose an organization",
            "This screen reads an organization's harness (FORJEN_ORG): choose one in the sidebar. With this machine chosen, its projects are in Repositories and its runs in Efficiency.",
            cx,
        ));
    }
    let view = hub.org.view;
    ui::screen(cx).child(header).child(selector(entity, hub, cx)).child(match view {
        OrgView::Harness => harness(entity, hub, cx).into_any_element(),
        OrgView::Bottlenecks => bottlenecks(hub, cx).into_any_element(),
        OrgView::Experiments => experiments(entity, hub, cx).into_any_element(),
    })
}

/// FORJEN has no command that lists organizations: the person names them.
fn no_organization(cx: &App) -> Div {
    ui::stack(cx)
        .child(ui::empty(
            IconName::Building2,
            "Name an organization",
            "Add it in Settings as name=/path/to/its/harness/root. FORJEN does not list organizations yet, so the desktop asks rather than reading FORJEN's files.",
            cx,
        ))
        .child(h_flex().child(
            Button::new("org-settings", "Open Settings")
                .small()
                .outline()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Settings)), cx)),
        ))
}

/// The organization chosen (changed in the sidebar), what its requests carry, and a button to read the
/// view again.
fn selector(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let h_read = entity.clone();
    let busy = [hub.org.docs.status.is_loading(), hub.org.docs.bottlenecks.is_loading(), hub.org.docs.experiments.is_loading()].contains(&true);
    let entry = hub.org.selected.as_ref();
    let root = entry.and_then(|o| o.harness.as_ref()).map_or_else(|| "no harness root".to_owned(), |p| p.display().to_string());
    h_flex()
        .gap_3()
        .items_center()
        .flex_wrap()
        .child(ui::caption(format!("Organization {} · its harness: {root}", entry.map_or("", |o| o.name.as_str())), cx))
        .when(hub.org.org().is_none(), |this| this.child(ui::pill("not a name FORJEN accepts: nothing is asked", Tone::Bad, cx)))
        .child(div().flex_1())
        .child(
            Button::new("org-read", "Read again")
                .small()
                .ghost()
                .icon(IconName::RefreshCw)
                .loading(busy)
                .on_click(move |_, _, cx| h_read.update(cx, |hub, cx| reads::refresh(hub, true, cx))),
        )
}

// Harness

/// `forjen tools check` in the harness root: each tool on `PATH` against its requirement. Checked, never
/// installed: a missing or older tool names the command that fixes it.
fn tools(r: &forjen_contract::lifecycle::ToolsReport, cx: &App) -> Div {
    if r.tools.is_empty() {
        return div().child(ui::muted("The harness requires no tool beyond FORJEN ([tools.<name>] in its forjen.toml).", cx));
    }
    v_flex().gap_1().children(r.tools.iter().map(|t| {
        let tone = match t.state.as_str() {
            "ok" => Tone::Good,
            "missing" | "outdated" => Tone::Bad,
            _ => Tone::Warn,
        };
        let found = t.version.clone().unwrap_or_else(|| fmt::UNKNOWN.to_owned());
        let wanted = t.required.clone().unwrap_or_else(|| "any version".to_owned());
        h_flex()
            .gap_2()
            .child(ui::pill(t.state.clone(), tone, cx))
            .child(ui::strong_child(cx).child(t.name.clone()))
            .child(ui::caption(format!("found {found} · requires {wanted} · updates: {}", t.update), cx))
            .when(!t.remedy.is_empty(), |this| this.child(ui::mono_muted(t.remedy.clone(), cx)))
    }))
}

fn harness(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let docs = &hub.org.docs;
    if hub.org.harness_root().is_none() {
        return ui::stack(cx).child(ui::pending(
            "No harness root for this organization",
            "Add it in Settings (name=/path/to/its/harness/root): `forjen harness status` runs there.",
            cx,
        ));
    }
    let (h_plan, h_disc) = (entity.clone(), entity.clone());
    ui::stack(cx)
        .child(ui::source(&docs.status, cx, |r| report(entity, r, cx).into_any_element()))
        .child(ui::section("Tools the harness requires", cx))
        .child(ui::source(&docs.tools, cx, |r| tools(r, cx).into_any_element()))
        .child(ui::section("What an update would change", cx))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("org-plan", "Plan an update")
                        .small()
                        .outline()
                        .icon(IconName::Search)
                        .loading(docs.plan.is_loading())
                        .on_click(move |_, _, cx| h_plan.update(cx, |hub, cx| reads::read(hub, OrgDoc::Plan, cx))),
                )
                .child(ui::caption("What `forjen harness update` would change in each repository. Writes nothing, but takes a few minutes.", cx)),
        )
        .when(!matches!(docs.plan, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::source(&docs.plan, cx, |r| plan(r, cx).into_any_element()))
        })
        .child(ui::section("What the workspace holds", cx))
        .children(reads::workspace_or_default(hub).map(|w| {
            let other = entity.clone();
            h_flex().gap_2().items_center().child(ui::caption(format!("Workspace: {} (the folder the harness is in)", w.display()), cx)).child(
                Button::new("org-other-workspace", "Other folder…").small().ghost().on_click(move |_, _, cx| {
                    other.update(cx, |_, cx| {
                        reads::pick_workspace(&[OrgDoc::Discovery, OrgDoc::Checkouts, OrgDoc::Inventory, OrgDoc::InventoryTasks], cx)
                    })
                }),
            )
        }))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("org-discover", "Show its repositories")
                        .small()
                        .outline()
                        .icon(IconName::Folder)
                        .loading(docs.discovery.is_loading())
                        .on_click(move |_, _, cx| h_disc.update(cx, |hub, cx| reads::read_workspace(hub, &[OrgDoc::Discovery], cx))),
                )
                .child(ui::caption("Each repository's identity and agent files, read; nothing is run.", cx)),
        )
        .when(!matches!(docs.discovery, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::source(&docs.discovery, cx, |d| discovery(entity, d, cx).into_any_element()))
        })
        .child(super::workspace::checkouts(entity, hub, cx))
        .child(super::workspace::inventory(entity, hub, cx))
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn state_tone(state: forjen_contract::harness::HarnessState) -> (Tone, &'static str) {
    let (level, word) = org::harness_state(state);
    (ui::level_tone(level), word)
}

/// Where the fleet stands: by state, its conflicts and problems, and every repository (a virtual list).
fn report(entity: &Entity<Hub>, r: &HarnessReport, cx: &App) -> Div {
    let (tone, word) = state_tone(r.state);
    let waiting = r.conflicts.iter().filter(|c| !c.resolved).count();
    ui::stack(cx)
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat_in("status", "The harness", capitalized(word), format!("organization {} · FORJEN {}", r.org, r.forjen), tone, cx))
                .children(org::by_state(r).into_iter().map(|(s, n)| {
                    let (tone, word) = state_tone(s);
                    ui::stat_in("status", &format!("Repositories {word}"), n.to_string(), "of the fleet", tone, cx)
                }))
                .child(ui::stat_in(
                    "status",
                    "Conflicts",
                    waiting.to_string(),
                    match r.conflicts.len() - waiting {
                        0 => "waiting for a decision".to_owned(),
                        done => format!("waiting for a decision; {done} decided"),
                    },
                    if waiting > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .children(r.problems.iter().map(|p| ui::pill(p.clone(), Tone::Bad, cx)))
        .when(!r.conflicts.is_empty(), |this| {
            this.child(ui::section("Conflicts", cx)).children(r.conflicts.iter().take(CARDS_SHOWN).map(|c| conflict(c, cx))).children(more(
                r.conflicts.len(),
                "forjen harness status",
                cx,
            ))
        })
        .child(
            h_flex()
                .gap_3()
                .child(ui::section(format!("Repositories ({})", r.repos.len()), cx))
                .child(ui::caption("state · what it receives (packs, from the harness's fleet) · what an update would do · click to open", cx)),
        )
        // From the harness's status (not the fleet): said once rather than on every row.
        .child({
            let idle = r.repos.iter().filter(|x| x.new_path.is_none() && x.problems.is_empty() && x.changes.is_empty()).count();
            ui::muted(
                match idle {
                    0 => String::new(),
                    n if n == r.repos.len() => format!("The harness's status: an update would change nothing in any of the {n}."),
                    n => format!("The harness's status: an update would change nothing in {n} of the {}.", r.repos.len()),
                },
                cx,
            )
        })
        .child(repo_table(entity, r.repos.len(), cx))
}

fn conflict(c: &Conflict, cx: &App) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(ui::mono(c.id.clone(), cx))
        .child(ui::pill(if c.resolved { "resolved" } else { "waiting for a decision" }, if c.resolved { Tone::Good } else { Tone::Warn }, cx))
        .child(ui::muted(c.between.join(" · "), cx))
}

/// The height of one row of a repository table.
pub(super) fn row_height(cx: &App) -> Pixels {
    let t = cx.prism().tokens();
    px(t.geometry.control_md + t.spacing.xs)
}

/// A virtual list over the repositories of the status: only the rows in view are drawn. Each says where
/// the repository stands, what it receives (its packs, when the harness's fleet is read) and what an
/// update would do there; a click opens it in Repositories.
fn repo_table(entity: &Entity<Hub>, count: usize, cx: &App) -> AnyElement {
    if count == 0 {
        return ui::muted("The fleet lists no repository.", cx).into_any_element();
    }
    let row = row_height(cx);
    let hub = entity.clone();
    div()
        // Every row in the page's own scroll (a list inside a scrolling page hides rows); past a few
        // hundred it scrolls on its own.
        .h(row * count.min(ROWS_DRAWN) as f32)
        .child(
            uniform_list("org-repos", count, move |range, _, cx| {
                let hub = hub.read(cx);
                let root = hub.org.harness_root().map(std::path::Path::to_path_buf);
                let repos: Vec<HarnessRepo> =
                    hub.org.docs.status.value().and_then(|r| r.repos.get(range.clone())).map(<[HarnessRepo]>::to_vec).unwrap_or_default();
                let fleet = hub.lab.fleet.value().filter(|_| crate::state::lab::fleet_of_harness(hub));
                // While the fleet is being read, say so: "—" is kept for what it does not list.
                let reading = fleet.is_none() && hub.lab.fleet.is_loading();
                repos
                    .iter()
                    .zip(range)
                    .map(|(r, i)| {
                        let packs = if reading {
                            Some("reading the fleet…".to_owned())
                        } else {
                            fleet.and_then(|f| f.repos.iter().find(|x| x.path == r.path)).map(|x| receives(&x.packs))
                        };
                        let folder = root.as_ref().map(|root| forjen_desktop_core::certify::under(root, r.new_path.as_deref().unwrap_or(&r.path)));
                        repo_row(i, r, packs, folder, row, cx)
                    })
                    .collect()
            })
            .h_full(),
        )
        .into_any_element()
}

/// What a repository receives from the harness: each pack at the version installed, and the one the
/// harness locks when they differ.
fn receives(packs: &[forjen_desktop_core::model::lab::PackState]) -> String {
    if packs.is_empty() {
        return "no pack".to_owned();
    }
    packs
        .iter()
        .map(|p| {
            if p.installed == p.locked { format!("{} {}", p.name, p.installed) } else { format!("{} {} (locked {})", p.name, p.installed, p.locked) }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn repo_row(i: usize, r: &HarnessRepo, packs: Option<String>, folder: Option<std::path::PathBuf>, height: Pixels, cx: &App) -> Stateful<Div> {
    let (tone, word) = state_tone(r.state);
    let detail = match (&r.new_path, r.problems.first(), r.changes.len()) {
        (Some(new), _, _) => format!("now at {new}"),
        (None, Some(problem), _) => problem.clone(),
        // Said once above the table when it holds for every row; here it would repeat on each.
        (None, None, 0) => String::new(),
        (None, None, n) => format!("an update would: {}", if n == 1 { r.changes[0].clone() } else { r.changes.join("; ") }),
    };
    let name = r.path.rsplit('/').next().unwrap_or(&r.path).to_owned();
    // A repository this machine does not have has no folder to open.
    let open = folder.filter(|_| r.state != forjen_contract::harness::HarnessState::Absent);
    h_flex()
        .id(("org-repo", i))
        .h(height)
        .gap_3()
        .px_1()
        .items_center()
        .rounded(ui::radius(cx))
        .when_some(open, |this, folder| {
            this.cursor_pointer().hover(|s| s.bg(ui::hover_fill(cx))).on_click(move |_, window, cx| {
                window.dispatch_action(Box::new(crate::actions::OpenProject(folder.display().to_string())), cx);
                window.dispatch_action(Box::new(Navigate(Module::Projects)), cx);
            })
        })
        .child(ui::strong_child(cx).w(px(220.)).flex_shrink_0().truncate().child(name))
        .child(div().w(px(110.)).flex_shrink_0().child(ui::pill(word, tone, cx)))
        .child(ui::muted(packs.unwrap_or_else(|| fmt::UNKNOWN.to_owned()), cx).w(px(260.)).flex_shrink_0().truncate())
        .child(ui::caption(detail, cx).flex_1().min_w_0().truncate())
}

/// The plan: the same report, the repositories it would change first.
fn plan(r: &HarnessReport, cx: &App) -> Div {
    let changing: Vec<&HarnessRepo> = r.repos.iter().filter(|x| !x.changes.is_empty() || x.new_path.is_some()).collect();
    let hidden = more(changing.len(), "forjen harness plan", cx);
    ui::stack(cx)
        .child(ui::muted(
            match changing.len() {
                0 => format!("Nothing to change: {} repositories are where the harness wants them.", r.repos.len()),
                n => format!("{n} of {} repositories would change.", r.repos.len()),
            },
            cx,
        ))
        .children(changing.into_iter().take(CARDS_SHOWN).map(|x| {
            v_flex()
                .gap_0p5()
                .child(ui::strong_child(cx).child(x.path.clone()))
                .children(x.new_path.iter().map(|n| ui::caption(format!("moved: now at {n}"), cx)))
                .children(x.changes.iter().map(|c| ui::caption(c.clone(), cx)))
        }))
        .children(hidden)
        .children(r.problems.iter().map(|p| ui::pill(p.clone(), Tone::Bad, cx)))
}

/// A workspace: every repository with its identity, technologies and agent files by class (virtual).
fn discovery(entity: &Entity<Hub>, d: &HarnessDiscovery, cx: &App) -> Div {
    let unable = d.repos.iter().filter(|r| r.state == forjen_contract::harness::DiscoveryState::Unable).count();
    let row = row_height(cx);
    let hub = entity.clone();
    ui::stack(cx)
        .child(ui::muted(
            format!(
                "{}: {} repositories, {} not judged (never guessed), {} conflict(s).",
                d.root,
                d.repos.len(),
                unable,
                d.conflicts.iter().filter(|c| !c.resolved).count()
            ),
            cx,
        ))
        .children(d.conflicts.iter().take(CARDS_SHOWN).map(|c| conflict(c, cx)))
        .children(more(d.conflicts.len(), "forjen harness discover", cx))
        .when(!d.repos.is_empty(), |this| {
            this.child(
                div().h(row * d.repos.len().min(ROWS_IN_VIEW) as f32).child(
                    uniform_list("org-discovered", d.repos.len(), move |range, _, cx| {
                        let Some(found) = hub.read(cx).org.docs.discovery.value() else { return Vec::new() };
                        found.repos.get(range).unwrap_or_default().iter().map(|r| discovered_row(r, row, cx)).collect()
                    })
                    .h_full(),
                ),
            )
        })
}

fn discovered_row(r: &forjen_contract::harness::DiscoveredRepo, height: Pixels, cx: &App) -> Div {
    let found = r.state == forjen_contract::harness::DiscoveryState::Found;
    let files: Vec<String> = org::by_class(r).into_iter().map(|(c, n)| format!("{} {n}", org::class_text(c))).collect();
    let detail = r.problems.first().cloned().unwrap_or_else(|| files.join(" · "));
    h_flex()
        .h(height)
        .gap_3()
        .items_center()
        .child(ui::body_child(cx).w(px(220.)).flex_shrink_0().truncate().child(r.path.clone()))
        .child(div().w(px(110.)).flex_shrink_0().child(ui::pill(
            if found { "found" } else { "not judged" },
            if found { Tone::Good } else { Tone::Muted },
            cx,
        )))
        .child(ui::caption(r.technologies.join(", "), cx).w(px(140.)).flex_shrink_0().truncate())
        .child(ui::caption(detail, cx).flex_1().min_w_0().truncate())
}

// Bottlenecks

fn bottlenecks(hub: &Hub, cx: &App) -> Div {
    let folder = hub.org.experiments_dir().map(|d| d.display().to_string());
    ui::stack(cx)
        .child(ui::muted(
            match folder {
                Some(dir) => {
                    format!("Ranked by FORJEN over the last {} days; experiments of {dir} marked against what they answer.", hub.settings.lab_days)
                }
                None => format!(
                    "Ranked by FORJEN over the last {} days. Choose an experiments folder (Experiments) to see what was tried.",
                    hub.settings.lab_days
                ),
            },
            cx,
        ))
        .child(ui::source(&hub.org.docs.bottlenecks, cx, |r| ranking(r, cx).into_any_element()))
}

fn ranking(r: &BottleneckReport, cx: &App) -> Div {
    let window = org::window_days(r).map_or_else(|| fmt::UNKNOWN.to_owned(), |d| format!("{} days", forjen_desktop_core::delivery::number(d)));
    ui::stack(cx)
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat("Runs read", fmt::count(u64::from(r.runs)), format!("over {window} of runs"), Tone::Muted, cx))
                .child(ui::stat("Bottlenecks", r.bottlenecks.len().to_string(), "in FORJEN's order: hours weighted by confidence", Tone::Muted, cx)),
        )
        .child(ui::caption(
            "Facts read from the runs, none a cause. Hours are the time these checks took, summed over overlapping runs: not time a fix would give back. What a fix would cost or save, and what it could break, are not measured.",
            cx,
        ))
        .when(r.bottlenecks.is_empty(), |this| this.child(ui::muted("No bottleneck in the window: too few runs or too few hours anywhere.", cx)))
        .when(!r.bottlenecks.is_empty(), |this| this.child(bottleneck_table(r, cx)))
        .children(ui::unknowns(&r.unknowns, cx))
}

/// One row per bottleneck, in FORJEN's order: what, of which kind, how much time, how sure, what was
/// tried, and the runs to check by hand.
fn bottleneck_table(r: &BottleneckReport, cx: &App) -> Card {
    let columns = [
        ui::Column::number("#", 24.),
        ui::Column::text("Repository · check, and what was measured"),
        ui::Column::fixed("Kind", 80.),
        ui::Column::number("Hours", 64.),
        ui::Column::number("Runs", 56.),
        ui::Column::fixed("Confidence", 84.),
        ui::Column::fixed("Evidence", 190.),
    ];
    let rows = r
        .bottlenecks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let runs = org::openable_runs(b);
            let tried = if b.tried.is_empty() {
                String::new()
            } else {
                format!(" · tried: {}", b.tried.iter().map(|t| format!("{} ({})", t.name, t.status)).collect::<Vec<_>>().join(", "))
            };
            vec![
                ui::caption(format!("{}", i + 1), cx).into_any_element(),
                {
                    // One line each in the table; the whole of what was measured on hover.
                    let full: SharedString = format!("{} · {}\n{}{tried}", b.repo, b.check, b.measure).into();
                    v_flex()
                        .id(SharedString::from(format!("bottleneck-text-{}", b.id)))
                        .min_w_0()
                        .tooltip(move |window, cx| prism_ui::components::kit::Tooltip::new(full.clone()).build(window, cx))
                        .child(ui::strong_child(cx).truncate().child(format!("{} · {}", b.repo, b.check)))
                        .child(ui::caption(format!("{}{tried}", b.measure), cx).truncate())
                        .into_any_element()
                },
                ui::pill(b.kind.clone(), Tone::Muted, cx).into_any_element(),
                ui::body_child(cx).child(forjen_desktop_core::delivery::number(b.hours)).into_any_element(),
                ui::body_child(cx).child(b.runs.to_string()).into_any_element(),
                ui::caption(b.confidence.clone(), cx).into_any_element(),
                if runs.is_empty() { ui::caption("no run to open", cx).into_any_element() } else { evidence(&b.id, &runs, cx).into_any_element() },
            ]
        })
        .collect();
    ui::table("bottlenecks-table", &columns, rows, cx)
}

/// Runs to check by hand, each opening in Executions.
/// The first runs behind a figure, to open; how many more there are, said, not drawn (a row stays one line).
fn evidence(scope: &str, runs: &[&str], cx: &App) -> Div {
    let more = runs.len().saturating_sub(RUNS_OFFERED);
    h_flex()
        .gap_1()
        .items_center()
        .children(runs.iter().take(RUNS_OFFERED).map(|id| {
            let open = OpenRun { machine: "local".into(), id: (*id).to_owned() };
            Button::new(SharedString::from(format!("run-{scope}-{id}")), fmt::short_id(id).to_owned())
                .small()
                .ghost()
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(open.clone()), cx))
        }))
        .when(more > 0, |this| this.child(ui::caption(format!("+{more}"), cx)))
}

// Experiments

fn experiments(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let h_pick = entity.clone();
    let folder = hub.org.experiments_dir().map(|d| d.display().to_string());
    let pick = Button::new("org-experiments-pick", if folder.is_some() { "Choose another folder…" } else { "Choose the experiments folder…" })
        .small()
        .outline()
        .icon(IconName::Folder)
        .on_click(move |_, _, cx| h_pick.update(cx, |_, cx| reads::pick_experiments(cx)));
    let bar = h_flex().gap_2().items_center().child(pick).child(ui::mono_muted(folder.clone().unwrap_or_default(), cx));
    let Some(_) = folder else {
        return ui::stack(cx)
            .child(ui::empty(
                IconName::FileText,
                "No experiments folder",
                "Experiments are TOML files kept in the repository that owns the change. Choose their folder: `forjen lab experiments DIR` reads each, and runs nothing.",
                cx,
            ))
            .child(bar);
    };
    ui::stack(cx).child(the_loop(cx)).child(bar).child(ui::source(&hub.org.docs.experiments, cx, |l| list(l, cx).into_any_element()))
}

/// How an organization improves, step by step, and who does each step. FORJEN measures and certifies;
/// an agent a person invokes investigates and changes the code; this desktop runs neither.
fn the_loop(cx: &App) -> impl IntoElement {
    let steps: [(&str, &str, &str); 6] = [
        ("Observe", "Bottlenecks ranks where verification time goes, with the runs behind each.", "forjen lab bottlenecks"),
        (
            "Investigate",
            "A person asks their agent (Claude Code, Codex…) to work on one bottleneck with the forjen-improve skill, which follows FORJEN's own guide.",
            "forjen guide improve",
        ),
        (
            "Experiment",
            "Write the hypothesis down before measuring: a TOML file in this folder naming the baseline, the candidate and the runs each needs.",
            "forjen lab experiment FILE",
        ),
        ("Certify", "The change passes the repository's full verification on its exact tree.", "forjen verify && forjen certified"),
        ("Adopt", "A person merges it and records the decision and the rollback in the file's [record].", "status = \"adopted\""),
        (
            "Measure again",
            "After adoption the same comparison runs on the runs since; a verdict compares runs, it is not a cause.",
            "forjen lab experiments DIR",
        ),
    ];
    ui::card("evolution-loop", cx)
        .gap_2()
        .child(ui::card_title("The improvement loop", cx))
        .child(ui::caption(
            "Organization process evolves here; packs evolve in Skill proposals (evaluated, reviewed by a person, published); the FORJEN binary evolves by `forjen self check` and `forjen self update`, at a terminal.",
            cx,
        ))
        // One row of steps, each with the command that does it: the experiments, below, are what the
        // screen is for. The sentence of each step is its tooltip.
        .child(h_flex().gap_4().flex_wrap().items_start().children(steps.into_iter().enumerate().map(|(i, (name, what, command))| {
            v_flex()
                .id(SharedString::from(format!("loop-step-{i}")))
                .gap_0p5()
                .tooltip(move |window, cx| prism_ui::components::kit::Tooltip::new(what).build(window, cx))
                .child(ui::strong_child(cx).child(format!("{}. {name}", i + 1)))
                .child(ui::mono_muted(command.to_owned(), cx))
        })))
}

/// The experiments by where they stand in the loop: under way first, then decided (adopted, rejected,
/// rolled back), each with its record.
fn list(l: &ExperimentList, cx: &App) -> Div {
    const ORDER: [(&str, &str); 5] = [
        ("running", "Running: measuring the candidate"),
        ("proposed", "Proposed: written down, not started"),
        ("adopted", "Adopted: measured again after"),
        ("rejected", "Rejected"),
        ("rolled-back", "Rolled back"),
    ];
    let all: Vec<&ListedExperiment> = l.experiments.iter().collect();
    let of = |status: &str| all.iter().copied().filter(|e| org::experiment_status(e).1 == status).collect::<Vec<_>>();
    let other: Vec<&ListedExperiment> = all.iter().copied().filter(|e| !ORDER.iter().any(|(s, _)| org::experiment_status(e).1 == *s)).collect();
    ui::stack(cx)
        .when(l.experiments.is_empty(), |this| this.child(ui::muted("No experiment in this folder.", cx)))
        .children(ORDER.iter().filter_map(|(status, title)| {
            let group = of(status);
            (!group.is_empty()).then(|| {
                let total = group.len();
                v_flex()
                    .gap_2()
                    .child(ui::section(format!("{title} ({total})"), cx))
                    .children(group.into_iter().take(CARDS_SHOWN).map(|e| experiment(e, cx)))
                    .children(more(total, "forjen lab experiments", cx))
            })
        }))
        .when(!other.is_empty(), |this| {
            this.child(ui::section("Other status", cx)).children(other.into_iter().take(CARDS_SHOWN).map(|e| experiment(e, cx)))
        })
        .when(!l.problems.is_empty(), |this| {
            this.child(ui::section("Not read as an experiment", cx)).children(l.problems.iter().map(|p| ui::muted(p.clone(), cx)))
        })
}

/// A median in its metric's unit: megabytes for `peak_rss_mb`, a duration for the `*_seconds` metrics.
fn in_unit(metric: &str, median: Option<f64>) -> String {
    match median {
        Some(m) if metric.ends_with("_mb") => format!("{m:.0} MB"),
        Some(m) if metric.ends_with("_seconds") || metric.is_empty() => fmt::seconds(m),
        Some(m) => format!("{m:.2}"),
        None => fmt::UNKNOWN.to_owned(),
    }
}

/// Baseline, candidate and after side by side: each side's median of the experiment's metric as a bar, only where it was
/// measured. A side without a median is said, never drawn as nothing.
fn sides(e: &ListedExperiment, cx: &App) -> Div {
    let r = &e.result;
    let mut list = vec![("baseline", r.baseline_median, r.baseline_runs), ("candidate", r.candidate_median, r.candidate_runs)];
    if let Some(a) = &e.after {
        list.push(("after", a.median, a.runs));
    }
    let most = list.iter().filter_map(|(_, m, _)| *m).fold(0.0_f64, f64::max);
    if most <= 0.0 {
        // No side measured: the rows below say so; no bar is drawn for nothing.
        return v_flex();
    }
    let radius = px(cx.prism().tokens().geometry.radius_xs);
    v_flex().gap_1().children(list.into_iter().map(|(side, median, runs)| {
        let bar = match median.filter(|_| most > 0.0) {
            Some(m) => div().h(px(8.)).rounded(radius).w(relative((m / most) as f32)).bg(ui::tone_color(Tone::Muted, cx)).into_any_element(),
            None => ui::caption("no median: too few runs measured", cx).into_any_element(),
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(ui::caption(side, cx).w(px(70.)).flex_shrink_0())
            .child(div().flex_1().child(bar))
            .child(ui::caption(format!("{} · {runs} run(s)", in_unit(&r.metric(), median)), cx).w(px(150.)).flex_shrink_0())
    }))
}

fn experiment(e: &ListedExperiment, cx: &App) -> impl IntoElement {
    let r = &e.result;
    let (level, status) = org::experiment_status(e);
    let metric = r.metric();
    // No run compared is "not run yet", never "0 run(s), 0 failed".
    let side = |runs: u32, failed: u32, median: Option<f64>| {
        if runs == 0 {
            "not run yet: no run compared".to_owned()
        } else {
            format!("{runs} run(s), {failed} failed, median {}", in_unit(&metric, median))
        }
    };
    let p = |p: Option<f64>| p.map_or_else(|| fmt::UNKNOWN.to_owned(), |p| format!("{p:.3}"));
    let runs: Vec<&str> = r.evidence.iter().map(String::as_str).filter(|id| forjen_desktop_core::request::run_id_ok(id)).collect();
    ui::card(SharedString::from(format!("experiment-{}", e.file)), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong_child(cx).child(r.name()))
                .child(ui::pill(status, ui::level_tone(level), cx))
                .child(div().flex_1())
                .child(ui::mono_muted(e.file.clone(), cx)),
        )
        .child(ui::kv(format!("Verdict ({})", r.metric()), org::verdict_text(&r.verdict).to_owned(), cx))
        .child(sides(e, cx))
        .child(ui::kv("Before (baseline)", side(r.baseline_runs, r.baseline_failed, r.baseline_median), cx))
        .child(ui::kv("After (candidate)", side(r.candidate_runs, r.candidate_failed, r.candidate_median), cx))
        .child(ui::kv("Chance it is luck (p) · failures", format!("{} · {}", p(r.p), org::verdict_text(&r.failure_verdict)), cx))
        .children(r.confounders.iter().map(|c| ui::caption(format!("Read with: {c} (not a cause)"), cx)))
        .when_some(e.after.as_ref(), |this, a| {
            this.child(ui::kv(
                "After adoption",
                format!("{} · {} · p {}", side(a.runs, a.failed, a.median), org::verdict_text(&a.verdict), p(a.p)),
                cx,
            ))
        })
        .when_some(e.record.as_ref(), |this, rec| {
            let facts = [
                ("Answers", &rec.opportunity),
                ("Owner", &rec.owner),
                ("Change", &rec.change),
                ("Decision", &rec.decision),
                ("Undone by", &rec.rollback),
            ];
            this.children(facts.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| ui::kv(k, v.clone(), cx)))
        })
        .when(!runs.is_empty(), |this| this.child(evidence(&e.file, &runs, cx)))
}
