//! Code Quality: what FORJEN's analysis says about a project (debt, hotspots, spread, repetition), the
//! static verdict of the working tree, the full gate and mutation testing on demand, and the trend of
//! its verifications in the history.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::mutation::MutationReport;
use forjen_contract::report::Verdict;
use forjen_desktop_core::fmt;
use forjen_desktop_core::model::run::Outcome;
use forjen_desktop_core::model::{CheckReport, VerifyReport};
use forjen_desktop_core::ops;
use forjen_desktop_core::request::Machine;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, IconName};

use crate::actions::{Module, OpenProject};
use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header =
        ui::header("Code Quality", "Debt over the limits, hotspots, the static verdict of the working tree, the gate and mutation testing.", cx);
    let Some(path) = hub.selected_project.clone() else {
        return choose_project(hub, header, Module::Quality, "q", cx);
    };
    let empty = Repo::default();
    let repo = hub.repos.get(&path).unwrap_or(&empty);
    ui::screen(cx)
        .child(header)
        .child(project_bar(entity, hub, &path, repo, cx))
        .child(ui::muted(
            "The gate and mutation testing run the repository's approved commands through the engine queue; they change no file and no rule.",
            cx,
        ))
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .child(ui::section("Working tree (static)", cx))
                        .child(ui::source(&repo.lint, cx, |r| verdict(r, cx).into_any_element())),
                )
                .child(v_flex().flex_1().min_w_0().gap_3().child(ui::section("Quality gate", cx)).child(gate(&repo.verdict, cx))),
        )
        .when(!matches!(repo.mutation, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::section("Mutation testing", cx)).child(ui::source(&repo.mutation, cx, |m| mutation(m, cx).into_any_element()))
        })
        .child(ui::section("Debt and structure", cx))
        .child(ui::source(&repo.check, cx, |c| debt(c, cx).into_any_element()))
        .child(ui::section("Verifications in the history", cx))
        .child(trend(hub, &path, cx))
}

/// A screen read per project (Quality, Delivery, Pipelines): the projects to choose from when none is.
/// `prefix` keeps each screen's buttons apart.
pub fn choose_project(hub: &Hub, header: impl IntoElement, module: Module, prefix: &str, cx: &App) -> Div {
    let projects = hub.projects();
    let choices = projects.into_iter().filter_map(|p| p.root().cloned()).take(12).map(|root| {
        let action = OpenProject(root.display().to_string());
        Button::new(
            SharedString::from(format!("{prefix}-{}", root.display())),
            root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        )
        .small()
        .outline()
        .on_click(move |_, window, cx| {
            window.dispatch_action(Box::new(action.clone()), cx);
            window.dispatch_action(Box::new(crate::actions::Navigate(module)), cx);
        })
    });
    ui::screen(cx)
        .child(header)
        .child(ui::empty(
            module.icon(),
            "Choose a project",
            format!("{} is read per project. Pick one discovered from the history, or add one in Projects.", module.title()),
            cx,
        ))
        .child(h_flex().gap_2().flex_wrap().children(choices))
}

/// The project's name and path, and what can be run on it. The gate and mutation testing start work on
/// the machine: they are planned and confirmed like every other change, and recorded.
fn project_bar(entity: &Entity<Hub>, hub: &Hub, path: &std::path::Path, repo: &Repo, cx: &App) -> Div {
    let (h_read, p_read) = (entity.clone(), path.to_path_buf());
    let confirm = |id: &'static str, label: &'static str, plan: forjen_desktop_core::ops::Plan| {
        let hub = entity.clone();
        Button::new(id, label).small().on_click(move |_, window, cx| crate::confirm::ask(&hub, plan.clone(), window, cx))
    };
    h_flex()
        .gap_2()
        .items_center()
        .child(
            v_flex()
                .child(ui::title_child(cx).child(forjen_desktop_core::projects::project_name(&hub.projects(), path)))
                .child(ui::mono_muted(path.display().to_string(), cx)),
        )
        .child(div().flex_1())
        .child(
            Button::new("q-read", "Read again")
                .small()
                .ghost()
                .icon(IconName::RefreshCw)
                .on_click(move |_, _, cx| h_read.update(cx, |hub, cx| hub.repos.refresh(&p_read, &mut hub.reader, cx))),
        )
        .child(confirm("q-gate", "Run the quality gate…", ops::plan_gate(path)).primary().loading(repo.verdict.is_loading()))
        .child(confirm("q-mutate", "Mutation testing…", ops::plan_mutation(path)).outline().loading(repo.mutation.is_loading()))
}

fn verdict_tone(v: Verdict) -> (Tone, &'static str) {
    match v {
        Verdict::Pass => (Tone::Good, "pass"),
        Verdict::Fail => (Tone::Bad, "fail"),
        Verdict::Unable => (Tone::Warn, "could not be judged"),
    }
}

fn verdict(r: &VerifyReport, cx: &App) -> impl IntoElement {
    let (tone, word) = verdict_tone(r.verdict);
    ui::card("quality-1", cx)
        .child(
            h_flex()
                .gap_2()
                .child(ui::pill(word, tone, cx))
                .child(ui::muted(format!("{} changed files · head {}", r.quality.changed_files, fmt::short_id(&r.head)), cx)),
        )
        .children(r.reasons.iter().take(6).map(|t| ui::muted(t.clone(), cx)))
        .when(r.quality.findings.is_empty() && r.verdict == Verdict::Pass, |this| this.child(ui::muted("No finding: nothing got worse.", cx)))
        .children(r.quality.findings.iter().take(40).map(|f| {
            let figure = match (f.value, f.limit) {
                (Some(v), Some(l)) => format!("{v:.0} (limit {l:.0})"),
                _ => String::new(),
            };
            let advisory = f.allowed.is_some();
            h_flex()
                .gap_2()
                .child(ui::pill(f.rule.clone(), if advisory { Tone::Muted } else { Tone::Bad }, cx))
                .child(ui::body_child(cx).flex_1().truncate().child(format!("{}:{} {}", f.path, f.line, f.entity)))
                .child(ui::muted(figure, cx))
        }))
        .when(!r.policy.is_empty(), |this| {
            this.child(ui::section("Rule changes in this change", cx))
                .children(r.policy.iter().map(|p| ui::kv(p.what.clone(), format!("{:?}: {}", p.direction, p.detail).to_lowercase(), cx)))
        })
        .children(ui::unknowns(&r.quality.limitations, cx))
}

fn gate(source: &forjen_desktop_core::source::Source<VerifyReport>, cx: &App) -> AnyElement {
    if matches!(source, forjen_desktop_core::source::Source::Idle) {
        return ui::card("quality-2", cx)
            .child(ui::muted("Not run in this session. `forjen verify` runs the approved checks and judges the change; exit 0 is the only pass.", cx))
            .into_any_element();
    }
    ui::source(source, cx, |r| {
        let (tone, word) = verdict_tone(r.verdict);
        ui::card("quality-3", cx)
            .child(h_flex().gap_2().child(ui::pill(word, tone, cx)).child(ui::muted(format!("exit {}", r.exit_code), cx)))
            .children(r.checks.iter().map(|c| {
                let status = format!("{:?}{}", c.status, if c.reused { " (reused proof)" } else { "" }).to_lowercase();
                ui::kv(format!("{} ({:?})", c.id, c.kind).to_lowercase(), format!("{status} · {}", fmt::seconds(c.duration_ms as f64 / 1000.0)), cx)
            }))
            .when(!r.absent.is_empty(), |this| this.child(ui::kv("Missing kinds", r.absent.join(", "), cx)))
            .children(r.reasons.iter().take(6).map(|t| ui::muted(t.clone(), cx)))
            .into_any_element()
    })
}

fn mutation(m: &MutationReport, cx: &App) -> impl IntoElement {
    let (tone, word) = verdict_tone(m.verdict);
    let killed: u32 = m.targets.iter().map(|t| t.killed).sum();
    let mutants: u32 = m.targets.iter().map(|t| t.mutants).sum();
    ui::card("quality-4", cx)
        .child(
            h_flex()
                .gap_2()
                .child(ui::pill(word, tone, cx))
                .child(ui::muted(format!("score {} · {killed}/{mutants} killed · {}", fmt::share(m.score), fmt::seconds(m.seconds)), cx)),
        )
        .children(
            m.targets
                .iter()
                .take(20)
                .map(|t| ui::kv(format!("{} {}", t.path, t.entity), format!("{}/{} killed, {} skipped", t.killed, t.mutants, t.skipped), cx)),
        )
        .children(m.missing.iter().map(|x| ui::pill(format!("{} {}: {}", x.path, x.entity, x.message), Tone::Warn, cx)))
}

fn debt(c: &CheckReport, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(h_flex().gap_3().flex_wrap().children(c.debt.iter().map(|d| ui::stat(&d.rule, d.count.to_string(), "over the limit now", if d.count > 0 { Tone::Warn } else { Tone::Good }, cx))))
        .when(c.debt.is_empty(), |this| this.child(ui::muted("No debt over the limits.", cx)))
        .child(
            ui::card("quality-5", cx)
                .child(ui::card_title("Hotspots: complex code that changes often", cx))
                .when(c.hotspots.is_empty(), |this| this.child(ui::muted("None found (or the repository has no history to rank by).", cx)))
                .children(c.hotspots.iter().take(12).map(|h| ui::kv(format!("{}:{} {}", h.path, h.line, h.entity), format!("{} {:.0}/{:.0} · {} changes", h.metric, h.value, h.limit, h.changes), cx))),
        )
        .when(!c.spread.is_empty(), |this| {
            this.child(
                ui::card("quality-6", cx)
                    .child(ui::card_title("How the code is spread", cx))
                    .children(c.spread.iter().map(|s| ui::kv(s.metric.clone(), format!("p50 {} · p90 {} · p99 {} · max {} ({} units)", s.p50, s.p90, s.p99, s.max, s.count), cx))),
            )
        })
        .child(ui::kv("Repeated groups · import cycles", format!("{} · {}", c.duplication_groups, c.cycle_count), cx))
        .child(ui::pending("Coverage trend", "FORJEN reports coverage per change, as findings of the coverage rules; a history of coverage needs a contract FORJEN does not offer yet.", cx))
}

/// Verifications of this project per day, from the runs already read: what was measured, nothing guessed.
fn trend(hub: &Hub, path: &Path, cx: &App) -> AnyElement {
    let Some(h) = hub.histories.get(&Machine::Local).filter(|h| h.load.value().is_some()) else {
        return ui::muted("The local history is not read yet.", cx).into_any_element();
    };
    let name = forjen_desktop_core::projects::project_name(&hub.projects(), path);
    let mut days: BTreeMap<i64, (u32, u32)> = BTreeMap::new();
    for run in h.history.runs() {
        if run.code.repo != name || run.check.is_empty() {
            continue;
        }
        let day = (run.requested / 86_400.0).floor() as i64;
        let entry = days.entry(day).or_default();
        match run.outcome() {
            Outcome::Passed | Outcome::Reused => entry.0 += 1,
            Outcome::Failed => entry.1 += 1,
            _ => {}
        }
    }
    if days.is_empty() {
        return ui::muted("No verification of this project in the history read.", cx).into_any_element();
    }
    let recent: Vec<_> = days.into_iter().rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
    let max = recent.iter().map(|(_, (p, f))| p + f).max().unwrap_or(1).max(1) as f32;
    let (green, red) = (ui::tone_color(Tone::Good, cx), ui::tone_color(Tone::Bad, cx));
    ui::card("quality-7", cx)
        .child(ui::card_title(format!("Passed and failed checks per day, last {} days with activity", recent.len()), cx))
        .child(h_flex().h(px(120.)).items_end().gap_1().children(recent.iter().map(|(_, (p, f))| {
            v_flex()
                .flex_1()
                .justify_end()
                .h_full()
                .child(div().w_full().h(relative(*f as f32 / max)).bg(red))
                .child(div().w_full().h(relative(*p as f32 / max)).bg(green))
        })))
        .into_any_element()
}
