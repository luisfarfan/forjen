//! Code Quality: what FORJEN's analysis says about a project (debt, hotspots, spread, repetition), the
//! static verdict of the working tree, the full gate and mutation testing on demand, and the trend of
//! its verifications in the history.

use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::trf;
use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::mutation::MutationReport;
use forjen_contract::report::Verdict;
use forjen_desktop_core::fmt;
use forjen_desktop_core::model::run::{Outcome, Provenance};
use forjen_desktop_core::model::{CheckReport, VerifyReport};
use forjen_desktop_core::ops;
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::source::Source;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, IconName};

use crate::actions::{Module, OpenProject};
use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let header = ui::lead(tr("How healthy is a repository's code, and do its tests catch real mistakes?"), cx);
    let Some(path) = hub.selected_project.clone() else {
        return choose_project(hub, header, Module::Quality, "q", cx);
    };
    let empty = Repo::default();
    let repo = hub.repos.get(&path).unwrap_or(&empty);
    ui::screen(cx)
        .child(header)
        .child(project_bar(entity, hub, &path, repo, cx))
        .child(certified(hub, &path, cx))
        .child(ui::muted(
            tr("The gate and mutation testing run the repository's approved commands through the engine queue; they change no file and no rule."),
            cx,
        ))
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(v_flex().flex_1().min_w_0().gap_3().child(ui::section(tr("Working tree (static)"), cx)).child(ui::source(
                    &repo.lint,
                    cx,
                    |r| verdict(r, cx).into_any_element(),
                )))
                .child(v_flex().flex_1().min_w_0().gap_3().child(ui::section(tr("Quality gate"), cx)).child(gate(&repo.verdict, cx))),
        )
        .when(!matches!(repo.mutation, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::section(tr("Mutation testing"), cx)).child(ui::source(&repo.mutation, cx, |m| mutation(m, cx).into_any_element()))
        })
        .child(ui::section(tr("Debt and structure"), cx))
        .child(ui::source(&repo.check, cx, |c| debt(c, cx).into_any_element()))
        .child(ui::section(tr("Verifications in the history"), cx))
        .child(trend(hub, &path, cx))
}

/// A screen read per repository (Quality, Delivery, Pipelines): the repositories in view to choose from
/// when none is (the organization's, or this machine's projects).
/// `prefix` keeps each screen's buttons apart.
pub fn choose_project(hub: &Hub, header: impl IntoElement, module: Module, prefix: &str, cx: &App) -> Div {
    let screen = ui::screen(cx).child(header);
    let Some(repos) = crate::state::org::in_view(hub) else {
        // The organization's repositories come from its harness status: reading, or why it could not.
        return screen.child(match &hub.org.docs.status {
            Source::Failed(p) => ui::problem(p, cx).into_any_element(),
            _ => ui::muted(tr("Reading the organization's repositories…"), cx).into_any_element(),
        });
    };
    let whose = hub.org.name().map_or_else(|| tr("this machine's projects").to_owned(), |o| trf!("{org}'s repositories on this machine", org = o));
    let choices = repos.into_iter().map(|r| {
        let action = OpenProject(r.path.display().to_string());
        Button::new(SharedString::from(format!("{prefix}-{}", r.path.display())), r.name).small().outline().on_click(move |_, window, cx| {
            window.dispatch_action(Box::new(action.clone()), cx);
            window.dispatch_action(Box::new(crate::actions::Navigate(module)), cx);
        })
    });
    screen
        .child(ui::empty(
            module.icon(),
            tr("Choose a repository"),
            trf!("{screen} is read per repository. One of {whose}:", screen = module.title(), whose = whose),
            cx,
        ))
        .child(h_flex().gap_2().flex_wrap().justify_center().children(choices))
}

/// Whether HEAD's exact tree of this repository has a full pass on record, as Repositories read it.
fn certified(hub: &Hub, path: &Path, cx: &App) -> Div {
    use forjen_desktop_core::certify::Certified;
    let found = hub.certification.set.value().and_then(|s| s.repos.iter().find(|r| r.path == path));
    match found.map(|r| &r.state) {
        Some(Certified::Proven(c)) => ui::h_row(cx).child(ui::pill(tr("Pass"), Tone::Good, cx)).child(ui::muted(
            trf!(
                "HEAD's tree {tree} (commit {commit}) passed its full verification {when}: {checks}",
                tree = fmt::short_id(&c.tree),
                commit = fmt::short_id(&c.commit),
                when = fmt::moment(&c.certified_at),
                checks = trn(c.checks.len(), "{n} check", "{n} checks")
            ),
            cx,
        )),
        Some(Certified::NotOnRecord) => ui::h_row(cx)
            .child(ui::pill(tr("Not on record"), Tone::Muted, cx))
            .child(ui::muted(tr("No full pass of HEAD's tree recorded on this machine: run the quality gate to record one."), cx)),
        Some(Certified::NotJudged(why)) => ui::h_row(cx).child(ui::pill(tr("Blocked"), Tone::Warn, cx)).child(ui::muted(why.clone(), cx)),
        None => ui::h_row(cx).child(ui::muted(tr("Whether its current code is proven: not read for this repository (Repositories reads it)."), cx)),
    }
}

/// The repository open: its name, then why it was opened when nobody chose it, else where it is.
pub fn project_heading(hub: &Hub, path: &Path, cx: &App) -> Div {
    let name = forjen_desktop_core::projects::project_name(&hub.projects(), path);
    v_flex().min_w_0().child(ui::title_child(cx).child(name)).child(match &hub.project_reason {
        Some(why) => ui::caption(trf!("Opened for you · {why}", why = why), cx),
        None => ui::mono_muted(path.display().to_string(), cx),
    })
}

/// Goes back to the repositories in view, to open another.
pub fn other_repository(entity: &Entity<Hub>, id: &'static str) -> Button {
    let hub = entity.clone();
    Button::new(id, tr("All repositories")).small().ghost().icon(IconName::ChevronLeft).on_click(move |_, _, cx| {
        hub.update(cx, |hub, cx| {
            hub.selected_project = None;
            hub.project_reason = None;
            hub.choosing_project = true;
            cx.notify();
        })
    })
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
        // In a small window the actions take a line of their own.
        .flex_wrap()
        .child(crate::views::quality::project_heading(hub, path, cx).flex_1().min_w(px(320.)))
        .child(
            Button::new("q-read", tr("Read again"))
                .small()
                .outline()
                .icon(IconName::RefreshCw)
                .on_click(move |_, _, cx| h_read.update(cx, |hub, cx| hub.repos.refresh(&p_read, &mut hub.reader, cx))),
        )
        .child(confirm("q-gate", tr("Run the quality gate…"), ops::plan_gate(path)).primary().loading(repo.verdict.is_loading()))
        .child(confirm("q-mutate", tr("Mutation testing…"), ops::plan_mutation(path)).outline().loading(repo.mutation.is_loading()))
}

fn verdict_tone(v: Verdict) -> (Tone, &'static str) {
    match v {
        Verdict::Pass => (Tone::Good, tr("Pass")),
        Verdict::Fail => (Tone::Bad, tr("FAIL")),
        // FORJEN could not judge it (exit 126): BLOCKED, never a pass.
        Verdict::Unable => (Tone::Warn, tr("Blocked: could not be judged")),
    }
}

/// A pass over only the checks a change touches is PARTIAL (the constitution's word): the contract says
/// such a scope is never a certification.
fn report_tone(r: &VerifyReport) -> (Tone, &'static str) {
    match (r.verdict, r.scope) {
        (Verdict::Pass, forjen_contract::evidence::Scope::Selected) => (Tone::Warn, tr("PARTIAL")),
        (v, _) => verdict_tone(v),
    }
}

fn verdict(r: &VerifyReport, cx: &App) -> impl IntoElement {
    let (tone, word) = report_tone(r);
    ui::card("quality-1", cx)
        .child(
            h_flex()
                .gap_2()
                .child(ui::pill(word, tone, cx))
                .child(ui::muted(trf!("{files} · head {head}", files = trn(r.quality.changed_files as usize, "{n} changed file", "{n} changed files"), head = fmt::short_id(&r.head)), cx)),
        )
        // From the contract's `absent` (kinds the approved profile has no command for), first: the
        // commands Setup lists are not run until a person approves them.
        .when(!r.absent.is_empty(), |this| {
            this.child(ui::strong(
                trf!(
                    "Not verified: {kinds}. FORJEN runs only approved commands; Setup lists the ones it found, and a person approves them at a terminal (`forjen trust`).",
                    kinds = r.absent.join(", ")
                ),
                cx,
            ))
        })
        // FORJEN's own notes: in full when they are the explanation, one quiet line when the sentence above
        // already says it.
        .when(r.absent.is_empty(), |this| this.children(r.reasons.iter().take(6).map(|t| ui::muted(t.clone(), cx))))
        .when(!r.absent.is_empty() && !r.reasons.is_empty(), |this| {
            this.child(ui::caption(trf!("FORJEN's notes: {notes}", notes = r.reasons.iter().take(6).cloned().collect::<Vec<_>>().join(" · ")), cx))
        })
        .when(r.quality.findings.is_empty() && r.verdict == Verdict::Pass, |this| {
            this.child(ui::muted(tr("No finding: nothing got worse in what was judged."), cx))
        })
        .children(r.quality.findings.iter().take(40).map(|f| {
            let figure = match (f.value, f.limit) {
                (Some(v), Some(l)) => trf!("{value} (limit {limit})", value = format!("{v:.0}"), limit = format!("{l:.0}")),
                _ => String::new(),
            };
            let advisory = f.allowed.is_some();
            h_flex()
                .gap_2()
                .child(ui::pill(f.rule.clone(), if advisory { Tone::Muted } else { Tone::Bad }, cx))
                .child(ui::body(format!("{}:{} {}", f.path, f.line, f.entity), cx).flex_1().truncate())
                .child(ui::muted(figure, cx))
        }))
        .when(!r.policy.is_empty(), |this| {
            this.child(ui::section(tr("Rule changes in this change"), cx))
                .children(r.policy.iter().map(|p| ui::kv(p.what.clone(), format!("{:?}: {}", p.direction, p.detail).to_lowercase(), cx)))
        })
        .children(ui::unknowns(&r.quality.limitations, cx))
}

fn gate(source: &forjen_desktop_core::source::Source<VerifyReport>, cx: &App) -> AnyElement {
    if matches!(source, forjen_desktop_core::source::Source::Idle) {
        return ui::card("quality-2", cx)
            .child(ui::muted(
                tr("Not run in this session. `forjen verify` runs the approved checks and judges the change; exit 0 is the only pass."),
                cx,
            ))
            .into_any_element();
    }
    ui::source(source, cx, |r| {
        let (tone, word) = report_tone(r);
        ui::card("quality-3", cx)
            .child(h_flex().gap_2().child(ui::pill(word, tone, cx)).child(ui::muted(trf!("exit {code}", code = r.exit_code), cx)))
            .children(r.checks.iter().map(|c| {
                let status = format!("{:?}{}", c.status, if c.reused { tr(" (reused proof)") } else { "" }).to_lowercase();
                ui::kv(format!("{} ({:?})", c.id, c.kind).to_lowercase(), format!("{status} · {}", fmt::seconds(c.duration_ms as f64 / 1000.0)), cx)
            }))
            .when(!r.absent.is_empty(), |this| this.child(ui::kv(tr("Missing kinds"), r.absent.join(", "), cx)))
            .children(r.reasons.iter().take(6).map(|t| ui::muted(t.clone(), cx)))
            .into_any_element()
    })
}

fn mutation(m: &MutationReport, cx: &App) -> impl IntoElement {
    let (tone, word) = verdict_tone(m.verdict);
    let killed: u32 = m.targets.iter().map(|t| t.killed).sum();
    let mutants: u32 = m.targets.iter().map(|t| t.mutants).sum();
    ui::card("quality-4", cx)
        .child(h_flex().gap_2().child(ui::pill(word, tone, cx)).child(ui::muted(
            trf!(
                "score {score} · {killed}/{mutants} killed · {time}",
                score = fmt::share(m.score),
                killed = killed,
                mutants = mutants,
                time = fmt::seconds(m.seconds)
            ),
            cx,
        )))
        .children(m.targets.iter().take(20).map(|t| {
            ui::kv(
                format!("{} {}", t.path, t.entity),
                trf!("{killed}/{mutants} killed, {skipped} skipped", killed = t.killed, mutants = t.mutants, skipped = t.skipped),
                cx,
            )
        }))
        .children(m.missing.iter().map(|x| ui::pill(format!("{} {}: {}", x.path, x.entity, x.message), Tone::Warn, cx)))
}

fn debt(c: &CheckReport, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(h_flex().gap_3().flex_wrap().children(c.debt.iter().map(|d| ui::stat(&d.rule, d.count.to_string(), tr("over the limit now"), if d.count > 0 { Tone::Warn } else { Tone::Good }, cx))))
        .when(c.debt.is_empty(), |this| this.child(ui::muted(tr("No debt over the limits."), cx)))
        .child(
            ui::card("quality-5", cx)
                .child(ui::card_title(tr("Hotspots: complex code that changes often"), cx))
                .when(c.hotspots.is_empty(), |this| this.child(ui::muted(tr("None found (or the repository has no history to rank by)."), cx)))
                .children(c.hotspots.iter().take(12).map(|h| ui::kv(format!("{}:{} {}", h.path, h.line, h.entity), trf!("{metric} {value}/{limit} · {changes}", metric = h.metric, value = format!("{:.0}", h.value), limit = format!("{:.0}", h.limit), changes = trn(h.changes as usize, "{n} change", "{n} changes")), cx))),
        )
        .when(!c.spread.is_empty(), |this| {
            this.child(
                ui::card("quality-6", cx)
                    .child(ui::card_title(tr("How the code is spread"), cx))
                    .children(c.spread.iter().map(|s| ui::kv(s.metric.clone(), trf!("p50 {p50} · p90 {p90} · p99 {p99} · max {max} ({n} units)", p50 = s.p50, p90 = s.p90, p99 = s.p99, max = s.max, n = s.count), cx))),
            )
        })
        .child(ui::kv(tr("Repeated groups · import cycles"), format!("{} · {}", c.duplication_groups, c.cycle_count), cx))
        .child(ui::pending(tr("Coverage trend"), tr("FORJEN reports coverage per change, as findings of the coverage rules; a history of coverage needs a contract FORJEN does not offer yet."), cx))
}

/// Verifications of this project per day, from the runs already read: what was measured, nothing guessed.
/// Supervised runs (FORJEN ran them) are passed or failed; observed ones (FORJEN only saw them) are
/// counted apart, never as a verdict.
fn trend(hub: &Hub, path: &Path, cx: &App) -> AnyElement {
    let Some(h) = hub.histories.get(&Machine::Local).filter(|h| h.load.value().is_some()) else {
        return ui::muted(tr("The local history is not read yet."), cx).into_any_element();
    };
    let name = forjen_desktop_core::projects::project_name(&hub.projects(), path);
    let mut days: BTreeMap<i64, (u32, u32)> = BTreeMap::new();
    let mut observed = 0;
    for run in h.history.runs() {
        if run.code.repo != name || run.check.is_empty() {
            continue;
        }
        if run.provenance != Provenance::Supervised {
            observed += 1;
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
    let n = h.history.len();
    let read = if h.complete {
        trf!("From the {n} runs of this machine's history read.", n = n)
    } else {
        trf!(
            "From the {n} runs of this machine's history read, which may end before this repository's older runs: Runs › Load older reads further.",
            n = n
        )
    };
    if days.is_empty() {
        return ui::muted(trf!("No verification of this repository in the history read. {read}", read = read), cx).into_any_element();
    }
    let recent: Vec<_> = days.into_iter().rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
    let max = recent.iter().map(|(_, (p, f))| p + f).max().unwrap_or(1).max(1) as f32;
    let (green, red) = (ui::tone_color(Tone::Good, cx), ui::tone_color(Tone::Bad, cx));
    let (passed, failed): (u32, u32) = recent.iter().fold((0, 0), |(a, b), (_, (p, f))| (a + p, b + f));
    ui::card("quality-7", cx)
        .child(ui::card_title(trf!("Checks FORJEN ran, per day: the last {n} days with activity", n = recent.len()), cx))
        .child(h_flex().h(px(120.)).items_end().gap_1().children(recent.iter().map(|(_, (p, f))| {
            v_flex()
                .flex_1()
                .justify_end()
                .h_full()
                .child(div().w_full().h(relative(*f as f32 / max)).bg(red))
                .child(div().w_full().h(relative(*p as f32 / max)).bg(green))
        })))
        .child(
            h_flex()
                .gap_3()
                .child(ui::pill(trf!("{n} passed (a reused proof counts)", n = passed), Tone::Good, cx))
                .child(ui::pill(trf!("{n} failed", n = failed), Tone::Bad, cx))
                .when(observed > 0, |this| this.child(ui::pill(trf!("{n} observed, not judged", n = observed), Tone::Muted, cx))),
        )
        .child(ui::muted(read, cx))
        .into_any_element()
}
