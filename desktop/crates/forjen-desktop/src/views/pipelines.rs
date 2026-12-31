//! Pipelines (`pipeline-map`, FORJEN 0.6.0): what a project's CI/CD declares, read from its files without
//! running anything: pipelines and their triggers, jobs and the order between them, what their steps do,
//! and every reference FORJEN could not resolve, with why. Nothing here is observed: how long a job takes
//! or whether it ran comes from runs.

use forjen_contract::pipeline::{Job, Pipeline, PipelineMap, RepoPipelines, StepKind, Unknown};
use forjen_desktop_core::delivery;
use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions::Module;
use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};
use crate::views::delivery::project_bar;
use crate::views::quality::choose_project;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = ui::lead(tr("What does the repository's CI/CD do? Read from its files; nothing is run."), cx);
    let Some(path) = hub.selected_project.clone() else {
        return choose_project(hub, header, Module::Pipelines, "p", cx);
    };
    let empty = Repo::default();
    let repo = hub.repos.get(&path).unwrap_or(&empty);
    ui::screen(cx)
        .child(header)
        .child(project_bar(entity, hub, &path, "p-read", repo.pipelines.is_loading(), cx))
        .child(ui::muted(tr("Read from the files; nothing was run. How long a job takes, or whether it ran, comes from runs."), cx))
        .child(ui::source(&repo.pipelines, cx, |m| map(m, cx).into_any_element()))
}

fn map(m: &PipelineMap, cx: &App) -> Div {
    if m.repos.is_empty() {
        return ui::stack(cx).child(ui::muted(tr("FORJEN found no repository here."), cx));
    }
    ui::stack(cx).children(m.repos.iter().map(|r| repository(r, cx)))
}

fn repository(r: &RepoPipelines, cx: &App) -> Div {
    let s = &r.summary;
    let kinds = delivery::step_kinds(r);
    ui::stack(cx)
        .child(
            ui::figures(cx)
                .child(ui::stat(tr("Pipelines"), s.pipelines.to_string(), r.systems.join(", "), Tone::Muted, cx))
                .child(ui::stat(
                    tr("Jobs"),
                    s.jobs.to_string(),
                    trf!("{verify} verify · {deploy} deploy", verify = s.verifying_jobs, deploy = s.deploying_jobs),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    tr("Steps"),
                    s.steps.to_string(),
                    trn(r.tasks.len(), "{n} task of the repository's runners", "{n} tasks of the repository's runners"),
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat(
                    tr("References"),
                    s.resolved.to_string(),
                    trf!("resolved · {n} not", n = s.unknown),
                    if s.unknown > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .when(!kinds.is_empty(), |this| {
            this.child(ui::section(tr("Steps by what they do"), cx))
                .child(h_flex().gap_1().flex_wrap().children(kinds.iter().map(|(k, n)| ui::pill(format!("{} {n}", k.name()), kind_tone(*k), cx))))
        })
        .when(r.pipelines.is_empty(), |this| this.child(ui::muted(tr("No pipeline declared (GitHub Actions or GitLab CI)."), cx)))
        .children(r.pipelines.iter().map(|p| pipeline(&r.repo, p, cx)))
        .when(!r.unknowns.is_empty(), |this| this.child(ui::section(tr("Not resolved"), cx)).children(r.unknowns.iter().map(|u| unknown(u, cx))))
}

fn kind_tone(kind: StepKind) -> Tone {
    match kind {
        k if k.verifies() => Tone::Good,
        StepKind::Deploy | StepKind::Release => Tone::Warn,
        _ => Tone::Muted,
    }
}

fn pipeline(repo: &str, p: &Pipeline, cx: &App) -> impl IntoElement {
    let title = if p.name.is_empty() { p.file.clone() } else { p.name.clone() };
    let concurrency = match (p.concurrency.is_empty(), p.cancel_in_progress) {
        (true, _) => None,
        (false, true) => Some(trf!("one at a time per {group} (a newer run cancels the older)", group = p.concurrency)),
        (false, false) => Some(trf!("one at a time per {group}", group = p.concurrency)),
    };
    ui::card(SharedString::from(format!("pipeline-{repo}-{}", p.file)), cx)
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong(title, cx))
                .when(p.reusable, |this| this.child(ui::pill(tr("reusable"), Tone::Info, cx)))
                .children(p.triggers.iter().map(|t| ui::pill(t.event.clone(), Tone::Muted, cx)))
                .child(div().flex_1())
                .child(ui::mono_muted(p.file.clone(), cx)),
        )
        .when_some(concurrency, |this, c| this.child(ui::caption(c, cx)))
        .children(p.jobs.iter().map(|j| job(j, cx)))
}

fn job(j: &Job, cx: &App) -> impl IntoElement {
    let name = if j.name.is_empty() || j.name == j.id { j.id.clone() } else { format!("{} · {}", j.id, j.name) };
    let mut facts: Vec<String> = vec![trn(j.steps.len(), "{n} step", "{n} steps")];
    if !j.needs.is_empty() {
        facts.push(trf!("after {jobs}", jobs = j.needs.join(", ")));
    }
    if let Some(size) = j.matrix_size {
        facts.push(trf!("matrix of {size}", size = size));
    }
    if !j.environment.is_empty() {
        facts.push(trf!("environment {name}", name = j.environment));
    }
    if let Some(minutes) = j.timeout_minutes {
        facts.push(trf!("timeout {minutes} min", minutes = delivery::number(minutes)));
    }
    if let Some(calls) = &j.calls {
        facts.push(trf!("calls {target}", target = calls.target));
    }
    v_flex()
        .gap_0p5()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::body(name, cx).w(px(280.)).truncate())
                .children(j.kinds.iter().map(|k| ui::pill(k.name(), kind_tone(*k), cx)))
                .when(j.deploys, |this| this.child(ui::pill(tr("deploys"), Tone::Warn, cx)))
                .when(j.continue_on_error, |this| this.child(ui::pill(tr("failure allowed"), Tone::Warn, cx))),
        )
        .child(ui::caption(facts.join(" · "), cx))
}

fn unknown(u: &Unknown, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(ui::mono(u.what.clone(), cx).truncate())
        .child(ui::caption(if u.file.is_empty() { u.reason.clone() } else { format!("{}: {}", u.file, u.reason) }, cx))
}
