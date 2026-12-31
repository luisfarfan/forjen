//! Organization: one organization at a time, chosen at the top, and what FORJEN says about it: its
//! harness (where each repository stands, what an update would change, what a workspace holds), where
//! its verification time went (bottlenecks) and the experiments written down against them. Every request
//! is made with `FORJEN_ORG` set to the organization chosen; choosing another forgets what was shown.
//! FORJEN's order and words are kept: nothing is ranked or scored again here, and what it does not
//! measure (what a fix costs, what it could break) is said, never filled in.

use forjen_contract::harness::{Conflict, HarnessRepo};
use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n;
use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::org::{BottleneckReport, ExperimentList, ListedExperiment};
use forjen_desktop_core::model::{HarnessDiscovery, HarnessReport};
use forjen_desktop_core::org::{self, OrgDoc, OrgView};
use forjen_desktop_core::trf;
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

/// Cards of varying height (a plan's repositories, conflicts, experiments) are drawn up to this many; the
/// rest are counted, with the command that lists them all.
pub(super) const CARDS_SHOWN: usize = 50;

/// What is not drawn of `total`, and where to read it all.
pub(super) fn more(total: usize, command: &str, cx: &App) -> Option<Div> {
    (total > CARDS_SHOWN)
        .then(|| ui::muted(trf!("{n} more not shown here: `{command}` lists them all.", n = total - CARDS_SHOWN, command = command), cx))
}
/// Runs of a bottleneck's evidence offered to open.
const RUNS_OFFERED: usize = 2;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = match hub.org.view {
        OrgView::Harness => ui::lead(tr("Is every repository in step with the organization's standard?"), cx),
        OrgView::Bottlenecks => ui::lead(tr("Where is verification time lost?"), cx),
        OrgView::Experiments => ui::lead(tr("Did the changes we tried actually help? A verdict compares runs; it does not prove a cause."), cx),
    };
    if hub.settings.organizations.is_empty() {
        return ui::screen(cx).child(header).child(no_organization(cx));
    }
    // "This machine" chosen: these screens read an organization's harness, so they say which to choose.
    if hub.org.selected.is_none() {
        return ui::screen(cx).child(header).child(ui::empty(
            IconName::Building2,
            tr("Choose an organization"),
            tr("This screen reads an organization's harness (FORJEN_ORG): choose one in the toolbar. With this machine chosen, its projects are in Repositories and its runs in Runs."),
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
            tr("Name an organization"),
            tr("Add it in Settings as name=/path/to/its/harness/root. FORJEN does not list organizations yet, so the desktop asks rather than reading FORJEN's files."),
            cx,
        ))
        .child(h_flex().child(
            Button::new("org-settings", tr("Open Settings"))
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
    let root = entry.and_then(|o| o.harness.as_ref()).map_or_else(|| tr("no harness root").to_owned(), |p| p.display().to_string());
    h_flex()
        .gap_3()
        .items_center()
        .flex_wrap()
        .child(ui::caption(trf!("Organization {name} · its harness: {root}", name = entry.map_or("", |o| o.name.as_str()), root = root), cx))
        .when(hub.org.org().is_none(), |this| this.child(ui::pill(tr("not a name FORJEN accepts: nothing is asked"), Tone::Bad, cx)))
        .child(div().flex_1())
        .child(
            Button::new("org-read", tr("Read again"))
                .small()
                .outline()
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
        return div().child(ui::muted(tr("The harness requires no tool beyond FORJEN ([tools.<name>] in its forjen.toml)."), cx));
    }
    v_flex().gap_1().children(r.tools.iter().map(|t| {
        let tone = match t.state.as_str() {
            "ok" => Tone::Good,
            "missing" | "outdated" => Tone::Bad,
            _ => Tone::Warn,
        };
        let found = t.version.clone().unwrap_or_else(|| fmt::UNKNOWN.to_owned());
        let wanted = t.required.clone().unwrap_or_else(|| tr("any version").to_owned());
        h_flex()
            .gap_2()
            .child(ui::pill(t.state.clone(), tone, cx))
            .child(ui::strong(t.name.clone(), cx))
            .child(ui::caption(trf!("found {found} · requires {wanted} · updates: {update}", found = found, wanted = wanted, update = t.update), cx))
            .when(!t.remedy.is_empty(), |this| this.child(ui::mono_muted(t.remedy.clone(), cx)))
    }))
}

fn harness(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let docs = &hub.org.docs;
    if hub.org.harness_root().is_none() {
        return ui::stack(cx).child(ui::pending(
            tr("No harness root for this organization"),
            tr("Add it in Settings (name=/path/to/its/harness/root): `forjen harness status` runs there."),
            cx,
        ));
    }
    let (h_plan, h_disc) = (entity.clone(), entity.clone());
    ui::stack(cx)
        .child(ui::source(&docs.status, cx, |r| report(r, cx).into_any_element()))
        .child(ui::section(tr("Tools the harness requires"), cx))
        .child(ui::source(&docs.tools, cx, |r| tools(r, cx).into_any_element()))
        .child(ui::section(tr("What an update would change"), cx))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("org-plan", tr("Plan an update"))
                        .small()
                        .outline()
                        .icon(IconName::Search)
                        .loading(docs.plan.is_loading())
                        .on_click(move |_, _, cx| h_plan.update(cx, |hub, cx| reads::read(hub, OrgDoc::Plan, cx))),
                )
                .child(ui::caption(tr("What `forjen harness update` would change in each repository. Writes nothing, but takes a few minutes."), cx)),
        )
        .when(!matches!(docs.plan, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::source(&docs.plan, cx, |r| plan(r, cx).into_any_element()))
        })
        .child(ui::section(tr("What the workspace holds"), cx))
        .children(reads::workspace_or_default(hub).map(|w| {
            let other = entity.clone();
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::caption(trf!("Workspace: {path} (the folder the harness is in)", path = w.display()), cx))
                .child(Button::new("org-other-workspace", tr("Other folder…")).small().ghost().on_click(move |_, _, cx| {
                    other.update(cx, |_, cx| {
                        reads::pick_workspace(&[OrgDoc::Discovery, OrgDoc::Checkouts, OrgDoc::Inventory, OrgDoc::InventoryTasks], cx)
                    })
                }))
        }))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("org-discover", tr("Show its repositories"))
                        .small()
                        .outline()
                        .icon(IconName::Folder)
                        .loading(docs.discovery.is_loading())
                        .on_click(move |_, _, cx| h_disc.update(cx, |hub, cx| reads::read_workspace(hub, &[OrgDoc::Discovery], cx))),
                )
                .child(ui::caption(tr("Each repository's identity and agent files, read; nothing is run."), cx)),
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

/// Where the repositories stand, by state, with the conflicts and problems of the harness; Repositories
/// lists each.
fn report(r: &HarnessReport, cx: &App) -> Div {
    let (tone, word) = state_tone(r.state);
    let waiting = r.conflicts.iter().filter(|c| !c.resolved).count();
    ui::stack(cx)
        .child(
            ui::figures(cx)
                .child(ui::stat(
                    tr("The harness"),
                    capitalized(word),
                    trf!("organization {org} · FORJEN {version}", org = r.org, version = r.forjen),
                    tone,
                    cx,
                ))
                .children(org::by_state(r).into_iter().map(|(s, n)| {
                    let (tone, word) = state_tone(s);
                    ui::stat(&trf!("Repositories {state}", state = word), n.to_string(), tr("of the fleet"), tone, cx)
                }))
                .child(ui::stat(
                    tr("Conflicts"),
                    waiting.to_string(),
                    match r.conflicts.len() - waiting {
                        0 => tr("waiting for a decision").to_owned(),
                        done => trf!("waiting for a decision; {n} decided", n = done),
                    },
                    if waiting > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .children(r.problems.iter().map(|p| ui::pill(p.clone(), Tone::Bad, cx)))
        .when(!r.conflicts.is_empty(), |this| {
            this.child(ui::section(tr("Conflicts"), cx)).children(r.conflicts.iter().take(CARDS_SHOWN).map(|c| conflict(c, cx))).children(more(
                r.conflicts.len(),
                "forjen harness status",
                cx,
            ))
        })
}

fn conflict(c: &Conflict, cx: &App) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(ui::mono(c.id.clone(), cx))
        .child(ui::pill(if c.resolved { tr("resolved") } else { tr("waiting for a decision") }, if c.resolved { Tone::Good } else { Tone::Warn }, cx))
        .child(ui::muted(c.between.join(" · "), cx))
}

/// The height of one row of a repository table.
pub(super) fn row_height(cx: &App) -> Pixels {
    let t = cx.prism().tokens();
    px(t.geometry.control_md + t.spacing.xs)
}

/// The plan: the same report, the repositories it would change first.
fn plan(r: &HarnessReport, cx: &App) -> Div {
    let changing: Vec<&HarnessRepo> = r.repos.iter().filter(|x| !x.changes.is_empty() || x.new_path.is_some()).collect();
    let hidden = more(changing.len(), "forjen harness plan", cx);
    ui::stack(cx)
        .child(ui::muted(
            match changing.len() {
                0 => trf!("Nothing to change: {n} repositories are where the harness wants them.", n = r.repos.len()),
                n => trf!("{n} of {total} repositories would change.", n = n, total = r.repos.len()),
            },
            cx,
        ))
        .children(changing.into_iter().take(CARDS_SHOWN).map(|x| {
            v_flex()
                .gap_0p5()
                .child(ui::strong(x.path.clone(), cx))
                .children(x.new_path.iter().map(|n| ui::caption(trf!("moved: now at {path}", path = n), cx)))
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
            trf!(
                "{root}: {repos} repositories, {unable} not judged (never guessed), {waiting}.",
                root = d.root,
                repos = d.repos.len(),
                unable = unable,
                waiting = trn(d.conflicts.iter().filter(|c| !c.resolved).count(), "{n} conflict waiting", "{n} conflicts waiting")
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
        .w_full()
        .h(height)
        .gap_3()
        .items_center()
        .child(ui::body(r.path.clone(), cx).w(px(220.)).flex_shrink_0().truncate())
        .child(div().w(px(110.)).flex_shrink_0().child(ui::pill(
            if found { tr("found") } else { tr("not judged") },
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
                    trf!(
                        "Ranked by FORJEN over the last {days} days; experiments of {dir} marked against what they answer.",
                        days = hub.settings.lab_days,
                        dir = dir
                    )
                }
                None => trf!(
                    "Ranked by FORJEN over the last {days} days. Choose an experiments folder (Experiments) to see what was tried.",
                    days = hub.settings.lab_days
                ),
            },
            cx,
        ))
        .child(ui::source(&hub.org.docs.bottlenecks, cx, |r| ranking(r, cx).into_any_element()))
}

fn ranking(r: &BottleneckReport, cx: &App) -> Div {
    let window = org::window_days(r).map_or_else(|| fmt::UNKNOWN.to_owned(), |d| trf!("{n} days", n = forjen_desktop_core::delivery::number(d)));
    ui::stack(cx)
        .child(
            ui::figures(cx).child(ui::stat(tr("Runs read"), fmt::count(u64::from(r.runs)), trf!("over {window} of runs", window = window), Tone::Muted, cx))
                .child(ui::stat(tr("Bottlenecks"), r.bottlenecks.len().to_string(), tr("in FORJEN's order: hours weighted by confidence"), Tone::Muted, cx)),
        )
        .child(ui::caption(
            tr("Facts read from the runs, none a cause. Hours are the time these checks took, summed over overlapping runs: not time a fix would give back. What a fix would cost or save, and what it could break, are not measured."),
            cx,
        ))
        .when(r.bottlenecks.is_empty(), |this| this.child(ui::muted(tr("No bottleneck in the window: too few runs or too few hours anywhere."), cx)))
        .when(!r.bottlenecks.is_empty(), |this| this.child(bottleneck_table(r, cx)))
        .children(ui::unknowns(&r.unknowns, cx))
}

/// One row per bottleneck, in FORJEN's order: what, of which kind, how much time, how sure, what was
/// tried, and the runs to check by hand.
fn bottleneck_table(r: &BottleneckReport, cx: &App) -> Card {
    let columns = [
        ui::Column::number("#", 24.),
        ui::Column::text(later("Check")),
        ui::Column::fixed(later("Kind"), 72.),
        ui::Column::number(later("Hours"), 44.),
        ui::Column::number(later("Runs"), 84.),
        ui::Column::fixed(later("Confidence"), 72.),
        ui::Column::fixed(later("Evidence"), 176.),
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
                trf!(" · tried: {list}", list = b.tried.iter().map(|t| format!("{} ({})", t.name, t.status)).collect::<Vec<_>>().join(", "))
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
                        .child(ui::strong(format!("{} · {}", b.repo, b.check), cx).truncate())
                        .child(ui::caption(format!("{}{tried}", b.measure), cx).truncate())
                        .into_any_element()
                },
                ui::pill(b.kind.clone(), Tone::Muted, cx).into_any_element(),
                ui::body(forjen_desktop_core::delivery::number(b.hours), cx).into_any_element(),
                ui::body(b.runs.to_string(), cx).into_any_element(),
                ui::caption(b.confidence.clone(), cx).into_any_element(),
                if runs.is_empty() {
                    ui::caption(tr("no run to open"), cx).into_any_element()
                } else {
                    evidence(&b.id, &runs, cx).into_any_element()
                },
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
    let pick =
        Button::new("org-experiments-pick", if folder.is_some() { tr("Choose another folder…") } else { tr("Choose the experiments folder…") })
            .small()
            .outline()
            .icon(IconName::Folder)
            .on_click(move |_, _, cx| h_pick.update(cx, |_, cx| reads::pick_experiments(cx)));
    let bar = h_flex().gap_2().items_center().child(pick).child(ui::mono_muted(folder.clone().unwrap_or_default(), cx));
    let Some(_) = folder else {
        return ui::stack(cx)
            .child(ui::empty(
                IconName::FileText,
                tr("No experiments folder"),
                tr("Experiments are TOML files kept in the repository that owns the change. Choose their folder: `forjen lab experiments DIR` reads each, and runs nothing."),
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
        (later("Observe"), later("Bottlenecks ranks where verification time goes, with the runs behind each."), "forjen lab bottlenecks"),
        (
            later("Investigate"),
            later(
                "A person asks their agent (Claude Code, Codex…) to work on one bottleneck with the forjen-improve skill, which follows FORJEN's own guide.",
            ),
            "forjen guide improve",
        ),
        (
            later("Experiment"),
            later(
                "Write the hypothesis down before measuring: a TOML file in this folder naming the baseline, the candidate and the runs each needs.",
            ),
            "forjen lab experiment FILE",
        ),
        (later("Certify"), later("The change passes the repository's full verification on its exact tree."), "forjen verify && forjen certified"),
        (later("Adopt"), later("A person merges it and records the decision and the rollback in the file's [record]."), "status = \"adopted\""),
        (
            later("Measure again"),
            later("After adoption the same comparison runs on the runs since; a verdict compares runs, it is not a cause."),
            "forjen lab experiments DIR",
        ),
    ];
    ui::card("evolution-loop", cx)
        .gap_2()
        .child(ui::card_title(tr("The improvement loop"), cx))
        .child(ui::caption(
            tr("Organization process evolves here; packs evolve in Skill proposals (evaluated, reviewed by a person, published); the FORJEN binary evolves by `forjen self check` and `forjen self update`, at a terminal."),
            cx,
        ))
        // One row of steps, each with the command that does it: the experiments, below, are what the
        // screen is for. The sentence of each step is its tooltip.
        .child(h_flex().gap_4().flex_wrap().items_start().children(steps.into_iter().enumerate().map(|(i, (name, what, command))| {
            v_flex()
                .id(SharedString::from(format!("loop-step-{i}")))
                .gap_0p5()
                .tooltip(move |window, cx| prism_ui::components::kit::Tooltip::new(tr(what)).build(window, cx))
                .child(ui::strong(format!("{}. {}", i + 1, tr(name)), cx))
                .child(ui::mono_muted(command.to_owned(), cx))
        })))
}

/// The experiments by where they stand in the loop: under way first, then decided (adopted, rejected,
/// rolled back), each with its record.
fn list(l: &ExperimentList, cx: &App) -> Div {
    const ORDER: [(&str, &str); 5] = [
        ("running", later("Running: measuring the candidate")),
        ("proposed", later("Proposed: written down, not started")),
        ("adopted", later("Adopted: measured again after")),
        ("rejected", later("Rejected")),
        ("rolled-back", later("Rolled back")),
    ];
    let all: Vec<&ListedExperiment> = l.experiments.iter().collect();
    let of = |status: &str| all.iter().copied().filter(|e| org::experiment_status(e).1 == status).collect::<Vec<_>>();
    let other: Vec<&ListedExperiment> = all.iter().copied().filter(|e| !ORDER.iter().any(|(s, _)| org::experiment_status(e).1 == *s)).collect();
    ui::stack(cx)
        .when(l.experiments.is_empty(), |this| this.child(ui::muted(tr("No experiment in this folder."), cx)))
        .children(ORDER.iter().filter_map(|(status, title)| {
            let group = of(status);
            (!group.is_empty()).then(|| {
                let total = group.len();
                v_flex()
                    .gap_2()
                    .child(ui::section(format!("{} ({total})", tr(title)), cx))
                    .children(group.into_iter().take(CARDS_SHOWN).map(|e| experiment(e, cx)))
                    .children(more(total, "forjen lab experiments", cx))
            })
        }))
        .when(!other.is_empty(), |this| {
            this.child(ui::section(tr("Other status"), cx)).children(other.into_iter().take(CARDS_SHOWN).map(|e| experiment(e, cx)))
        })
        .when(!l.problems.is_empty(), |this| {
            this.child(ui::section(tr("Not read as an experiment"), cx)).children(l.problems.iter().map(|p| ui::muted(p.clone(), cx)))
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

/// An experiment's status as a person reads it; one this desktop does not know as it is written.
fn status_word(status: &str) -> String {
    // English shows the file's own word; the keys below only tell the translation which sense is meant.
    if i18n::lang() == i18n::Lang::English {
        return status.to_owned();
    }
    let known = [
        ("proposed", later("proposed experiment")),
        ("running", later("running experiment")),
        ("adopted", later("adopted experiment")),
        ("rejected", later("rejected experiment")),
        ("rolled-back", later("rolled-back experiment")),
    ];
    known.into_iter().find(|(word, _)| *word == status).map_or_else(|| status.to_owned(), |(_, said)| tr(said).to_owned())
}

/// Baseline, candidate and after side by side: each side's median of the experiment's metric as a bar, only where it was
/// measured. A side without a median is said, never drawn as nothing.
fn sides(e: &ListedExperiment, cx: &App) -> Div {
    let r = &e.result;
    let mut list = vec![(later("baseline"), r.baseline_median, r.baseline_runs), (later("candidate"), r.candidate_median, r.candidate_runs)];
    if let Some(a) = &e.after {
        list.push((later("after"), a.median, a.runs));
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
            None => ui::caption(tr("no median: too few runs measured"), cx).into_any_element(),
        };
        h_flex().gap_2().items_center().child(ui::caption(tr(side), cx).w(px(70.)).flex_shrink_0()).child(div().flex_1().child(bar)).child(
            ui::caption(format!("{} · {}", in_unit(&r.metric(), median), trn(runs as usize, "{n} run", "{n} runs")), cx).w(px(150.)).flex_shrink_0(),
        )
    }))
}

fn experiment(e: &ListedExperiment, cx: &App) -> impl IntoElement {
    let r = &e.result;
    let (level, status) = org::experiment_status(e);
    let metric = r.metric();
    // No run compared is "not run yet", never "0 run(s), 0 failed".
    let side = |runs: u32, failed: u32, median: Option<f64>| {
        if runs == 0 {
            tr("not run yet: no run compared").to_owned()
        } else {
            trf!(
                "{runs}, {failed} failed, median {median}",
                runs = trn(runs as usize, "{n} run", "{n} runs"),
                failed = failed,
                median = in_unit(&metric, median)
            )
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
                .child(ui::strong(r.name(), cx))
                .child(ui::pill(status_word(&status), ui::level_tone(level), cx))
                .child(div().flex_1())
                .child(ui::mono_muted(e.file.clone(), cx)),
        )
        .child(ui::kv(trf!("Verdict on {metric}", metric = r.metric_label()), org::verdict_text(&r.verdict).to_owned(), cx))
        .child(sides(e, cx))
        .child(ui::kv(tr("Before (baseline)"), side(r.baseline_runs, r.baseline_failed, r.baseline_median), cx))
        .child(ui::kv(tr("After (candidate)"), side(r.candidate_runs, r.candidate_failed, r.candidate_median), cx))
        .child(ui::kv(tr("Chance it is luck (p) · failures"), format!("{} · {}", p(r.p), org::verdict_text(&r.failure_verdict)), cx))
        .children(r.confounders.iter().map(|c| ui::caption(trf!("Read with: {what} (not a cause)", what = c), cx)))
        .when_some(e.after.as_ref(), |this, a| {
            this.child(ui::kv(
                tr("After adoption"),
                format!("{} · {} · p {}", side(a.runs, a.failed, a.median), org::verdict_text(&a.verdict), p(a.p)),
                cx,
            ))
        })
        .when_some(e.record.as_ref(), |this, rec| {
            let facts = [
                (later("Answers"), &rec.opportunity),
                (later("Owner"), &rec.owner),
                (later("Change"), &rec.change),
                (later("Decision"), &rec.decision),
                (later("Undone by"), &rec.rollback),
            ];
            this.children(facts.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| ui::kv(tr(k), v.clone(), cx)))
        })
        .when(!runs.is_empty(), |this| this.child(evidence(&e.file, &runs, cx)))
}
