//! Pipelines (`pipeline-map`, FORJEN 0.6.0): what a project's CI/CD declares, read from its files without
//! running anything: pipelines and their triggers, jobs and the order between them, what their steps do,
//! and every reference FORJEN could not resolve, with why. Nothing here is observed: how long a job takes
//! or whether it ran comes from runs.

use forjen_contract::pipeline::{Job, Pipeline, PipelineMap, RepoPipelines, StepKind, Unknown};
use forjen_desktop_core::delivery;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions::Module;
use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};
use crate::views::delivery::project_bar;
use crate::views::quality::choose_project;

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = ui::header(
        "Pipelines",
        "What the project's CI/CD declares: triggers, jobs and their order, what each step does, and what could not be resolved.",
        cx,
    );
    let Some(path) = hub.selected_project.clone() else {
        return choose_project(hub, header, Module::Pipelines, "p", cx);
    };
    let empty = Repo::default();
    let repo = hub.repos.get(&path).unwrap_or(&empty);
    ui::screen(cx)
        .child(header)
        .child(project_bar(entity, hub, &path, "p-read", repo.pipelines.is_loading(), cx))
        .child(ui::muted("Read from the files; nothing was run. How long a job takes, or whether it ran, comes from runs.", cx))
        .child(ui::source(&repo.pipelines, cx, |m| map(m, cx).into_any_element()))
}

fn map(m: &PipelineMap, cx: &App) -> Div {
    if m.repos.is_empty() {
        return ui::stack(cx).child(ui::muted("FORJEN found no repository here.", cx));
    }
    ui::stack(cx).children(m.repos.iter().map(|r| repository(r, cx)))
}

fn repository(r: &RepoPipelines, cx: &App) -> Div {
    let s = &r.summary;
    let kinds = delivery::step_kinds(r);
    ui::stack(cx)
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat("Pipelines", s.pipelines.to_string(), r.systems.join(", "), Tone::Muted, cx))
                .child(ui::stat("Jobs", s.jobs.to_string(), format!("{} verify · {} deploy", s.verifying_jobs, s.deploying_jobs), Tone::Muted, cx))
                .child(ui::stat("Steps", s.steps.to_string(), format!("{} task(s) of the repository's runners", r.tasks.len()), Tone::Muted, cx))
                .child(ui::stat(
                    "References",
                    s.resolved.to_string(),
                    format!("resolved · {} not", s.unknown),
                    if s.unknown > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .when(!kinds.is_empty(), |this| {
            this.child(ui::section("Steps by what they do", cx))
                .child(h_flex().gap_1().flex_wrap().children(kinds.iter().map(|(k, n)| ui::pill(format!("{} {n}", k.name()), kind_tone(*k), cx))))
        })
        .when(r.pipelines.is_empty(), |this| this.child(ui::muted("No pipeline declared (GitHub Actions or GitLab CI).", cx)))
        .children(r.pipelines.iter().map(|p| pipeline(&r.repo, p, cx)))
        .when(!r.unknowns.is_empty(), |this| this.child(ui::section("Not resolved", cx)).children(r.unknowns.iter().map(|u| unknown(u, cx))))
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
        (false, true) => Some(format!("one at a time per {} (a newer run cancels the older)", p.concurrency)),
        (false, false) => Some(format!("one at a time per {}", p.concurrency)),
    };
    ui::card(SharedString::from(format!("pipeline-{repo}-{}", p.file)), cx)
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong_child(cx).child(title))
                .when(p.reusable, |this| this.child(ui::pill("reusable", Tone::Info, cx)))
                .children(p.triggers.iter().map(|t| ui::pill(t.event.clone(), Tone::Muted, cx)))
                .child(div().flex_1())
                .child(ui::mono_muted(p.file.clone(), cx)),
        )
        .when_some(concurrency, |this, c| this.child(ui::caption(c, cx)))
        .children(p.jobs.iter().map(|j| job(j, cx)))
}

fn job(j: &Job, cx: &App) -> impl IntoElement {
    let name = if j.name.is_empty() || j.name == j.id { j.id.clone() } else { format!("{} · {}", j.id, j.name) };
    let mut facts: Vec<String> = vec![format!("{} step(s)", j.steps.len())];
    if !j.needs.is_empty() {
        facts.push(format!("after {}", j.needs.join(", ")));
    }
    if let Some(size) = j.matrix_size {
        facts.push(format!("matrix of {size}"));
    }
    if !j.environment.is_empty() {
        facts.push(format!("environment {}", j.environment));
    }
    if let Some(minutes) = j.timeout_minutes {
        facts.push(format!("timeout {} min", delivery::number(minutes)));
    }
    if let Some(calls) = &j.calls {
        facts.push(format!("calls {}", calls.target));
    }
    v_flex()
        .gap_0p5()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::body_child(cx).w(px(280.)).truncate().child(name))
                .children(j.kinds.iter().map(|k| ui::pill(k.name(), kind_tone(*k), cx)))
                .when(j.deploys, |this| this.child(ui::pill("deploys", Tone::Warn, cx)))
                .when(j.continue_on_error, |this| this.child(ui::pill("failure allowed", Tone::Warn, cx))),
        )
        .child(ui::caption(facts.join(" · "), cx))
}

fn unknown(u: &Unknown, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(ui::mono(u.what.clone(), cx).truncate())
        .child(ui::caption(if u.file.is_empty() { u.reason.clone() } else { format!("{}: {}", u.file, u.reason) }, cx))
}
