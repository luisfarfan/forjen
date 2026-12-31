//! Repositories › Setup: what FORJEN reads in one repository (stack, commands, debt, harness), and adopting
//! it step by step, starting in shadow mode.

use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::trf;
use std::path::Path;

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::CheckReport;
use forjen_desktop_core::onboarding::{self, Stage};
use forjen_desktop_core::ops::{plan_adoption, plan_rollback};
use forjen_desktop_core::request::AdoptionMode;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, Icon, IconName};

use crate::actions::Module;
use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};
use crate::views::quality::{choose_project, project_heading};

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = ui::lead(tr("What FORJEN found in the repository, and the steps to use it there. Nothing is run."), cx);
    match &hub.selected_project {
        None => choose_project(hub, header, Module::Setup, "s", cx),
        Some(path) => ui::screen(cx).child(header).child(project(entity, hub, path, cx)),
    }
}

fn project(entity: &Entity<Hub>, hub: &Hub, path: &Path, cx: &App) -> impl IntoElement {
    let empty = Repo::default();
    let repo = hub.repos.get(path).unwrap_or(&empty);
    let (h1, p1) = (entity.clone(), path.to_path_buf());
    v_flex()
        .gap_4()
        .child(
            h_flex().justify_between().child(project_heading(hub, path, cx)).child(
                Button::new("read-project", tr("Read again"))
                    .small()
                    .outline()
                    .icon(IconName::RefreshCw)
                    .on_click(move |_, _, cx| h1.update(cx, |hub, cx| hub.repos.refresh(&p1, &mut hub.reader, cx))),
            ),
        )
        .child(ui::source(&repo.check, cx, |c| overview(c, cx).into_any_element()))
        .child(adoption(entity, repo, path, cx))
        .when_some(repo.check.value(), |this, c| this.child(improvement(c, path, cx)))
}

fn overview(c: &CheckReport, cx: &App) -> impl IntoElement {
    let lines: u32 = c.code_lines.values().sum();
    let debt: u32 = c.debt.iter().map(|d| d.count).sum();
    v_flex()
        .gap_3()
        .when(lines == 0, |this| {
            this.child(ui::pending(
                tr("An empty project"),
                tr("No code yet. Start it so that mistakes are caught by commands from the first change: formatter, linter, types, a first test (`forjen guide start`), then adopt FORJEN below."),
                cx,
            ))
        })
        .child(
            ui::figures(cx).child(ui::stat(
                    tr("Stack"),
                    c.stacks.iter().map(|s| s.name.clone()).collect::<Vec<_>>().join(", ").chars().take(40).collect::<String>(),
                    if c.git { tr("git repository") } else { tr("not a git repository") },
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(tr("Code lines"), fmt::count(u64::from(lines)), trn(c.code_lines.len(), "{n} language", "{n} languages"), Tone::Muted, cx))
                .child(ui::stat(
                    tr("Over the limits now"),
                    debt.to_string(),
                    trn(c.hotspots.len(), "{n} hotspot", "{n} hotspots"),
                    if debt > 0 { Tone::Warn } else { Tone::Good },
                    cx,
                ))
                .child(ui::stat(
                    tr("Import cycles"),
                    c.cycle_count.to_string(),
                    trn(c.duplication_groups as usize, "{n} repeated group", "{n} repeated groups"),
                    if c.cycle_count > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .child(
            ui::card("projects-1", cx)
                .child(ui::card_title(tr("Commands FORJEN found (none was run)"), cx))
                .children(c.proposals.iter().map(|p| ui::kv(format!("{} ({:?})", p.id, p.kind).to_lowercase(), p.run.clone(), cx)))
                .when(!c.absent.is_empty(), |this| this.child(ui::kv(tr("Missing kinds of verification"), c.absent.join(", "), cx))),
        )
        .children(ui::unknowns(&c.limitations, cx))
}

fn adoption(entity: &Entity<Hub>, repo: &Repo, path: &Path, cx: &App) -> impl IntoElement {
    let installed = repo.check.value().map(|c| c.harness.installed);
    let stage = Stage::of(repo.check.value(), repo.approval.value().map(|a| a.approved));
    let show = |id: &'static str, label: &'static str, mode: AdoptionMode| {
        let (hub, path) = (entity.clone(), path.to_path_buf());
        Button::new(id, label)
            .small()
            .outline()
            .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.repos.refresh_plan(&path, mode, &mut hub.reader, cx)))
    };
    let (h_back, p_back) = (entity.clone(), path.to_path_buf());
    let plan_text = repo.plan.value().cloned();
    // A repository an organization's harness manages is adopted through it, whatever its own files say.
    let managed = crate::state::org::in_view(entity.read(cx))
        .and_then(|list| list.into_iter().find(|r| r.path == path).and_then(|r| r.state))
        .zip(entity.read(cx).org.name());
    ui::card("projects-2", cx)
        .child(ui::card_title(tr("Adoption"), cx))
        .when_some(managed, |this, (state, org)| {
            let (_, word) = forjen_desktop_core::org::harness_state(state);
            // A sentence, not a key-value row: a row truncates it.
            this.child(ui::kv(tr("Managed by"), trf!("{org}'s harness ({state})", org = org, state = word), cx))
                .child(ui::caption(tr("`forjen harness update` in the harness keeps it in step. The steps below adopt a repository on its own."), cx))
        })
        .child(stepper(stage, cx))
        .when_some(repo.check.value().map(|c| c.harness.clone()), |this, h| {
            this.child(ui::kv(tr("Agents"), if h.agents.is_empty() { fmt::UNKNOWN.to_owned() } else { h.agents.join(", ") }, cx))
                .children(h.warnings.iter().map(|w| ui::pill(w.clone(), Tone::Warn, cx)))
        })
        .child(
            h_flex()
                .gap_2()
                .child(show("plan-local", tr("What shadow mode would write"), AdoptionMode::Local))
                .child(show("plan-versioned", tr("What versioned mode would write"), AdoptionMode::Versioned))
                .when(installed == Some(true), |this| {
                    this.child(
                        Button::new("rollback", tr("Roll back FORJEN's last change"))
                            .small()
                            .outline()
                            .icon(IconName::Undo2)
                            .on_click(move |_, window, cx| crate::confirm::ask(&h_back, plan_rollback(&p_back), window, cx)),
                    )
                }),
        )
        .when(!matches!(repo.plan, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::source(&repo.plan, cx, |(_, text)| ui::mono(text.clone(), cx).into_any_element()))
        })
        // The adoption offered is the one whose plan is shown: the confirmation previews exactly that.
        .when_some(plan_text, |this, (mode, text)| {
            let (hub, path) = (entity.clone(), path.to_path_buf());
            let label = match mode {
                AdoptionMode::Local => tr("Adopt in shadow mode (local)…"),
                AdoptionMode::Versioned => tr("Adopt versioned…"),
            };
            this.child(
                h_flex().child(
                    Button::new("adopt", label)
                        .small()
                        .primary()
                        .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan_adoption(&path, mode, &text), window, cx)),
                ),
            )
        })
        .child(ui::muted(tr("Approving the repository's commands is a person's decision, at a terminal of their own:"), cx))
        .child(ui::terminal_command(format!("cd {} && forjen trust", fmt::shell_word(&path.display().to_string())), cx))
}

/// The adoption's steps, the ones done ticked and the next one marked.
fn stepper(stage: Stage, cx: &App) -> impl IntoElement {
    h_flex().gap_4().items_start().flex_wrap().children(Stage::STEPS.into_iter().enumerate().map(|(i, (after, title, what))| {
        // A step is done once the project is past the stage it starts from.
        let done = stage > after;
        let next = stage == after;
        let tone = if done {
            Tone::Good
        } else if next {
            Tone::Info
        } else {
            Tone::Muted
        };
        v_flex()
            // Two to a line, or one where two would be crushed.
            .w(relative(0.46))
            .min_w(px(170.))
            .flex_grow(1.)
            .gap_0p5()
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::pill((i + 1).to_string(), tone, cx))
                    .child(ui::strong(tr(title), cx))
                    .when(done, |this| this.child(Icon::new(IconName::Check).size(14.).tone(Tone::Good.ink()))),
            )
            .child(ui::caption(tr(what), cx))
    }))
}

/// What to improve first, from what FORJEN read; each with the guide or rule that explains it.
fn improvement(c: &CheckReport, path: &Path, cx: &App) -> impl IntoElement {
    let steps = onboarding::plan(c);
    let dir = fmt::shell_word(&path.display().to_string());
    ui::card("projects-3", cx)
        .gap_2()
        .child(ui::card_title(tr("Improvement plan"), cx))
        .when(steps.is_empty(), |this| {
            this.child(ui::muted(tr("Nothing stands out: every kind of verification exists, nothing is over its limits."), cx))
        })
        .children(steps.into_iter().take(8).enumerate().map(|(i, s)| {
            v_flex()
                .gap_0p5()
                .child(h_flex().gap_2().child(ui::pill((i + 1).to_string(), Tone::Muted, cx)).child(ui::strong(s.title, cx)))
                .when(!s.why.is_empty(), |this| this.child(ui::muted(s.why, cx)))
                .when_some(s.command, |this, c| this.child(ui::mono_muted(format!("cd {dir} && {c}"), cx)))
        }))
        .child(ui::muted(tr("Each step is a change of its own, judged by `forjen verify` like any other; no limit is raised to get there."), cx))
}
