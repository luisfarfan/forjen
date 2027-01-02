//! The screens of the improvement lab (FORJEN 0.4.0): Skills, Governance and Skill Evolution, and the
//! comparison of one experiment file. The desktop shows what the lab measured and what it only associated; reviewing and
//! publishing a proposal stays with a person at a terminal, so nothing here approves itself.

use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr};
use forjen_desktop_core::model::lab::{Basis, ExperimentResult, Insight, NextStep, Proposal};
use forjen_desktop_core::request::Org;
use forjen_desktop_core::source::Source;
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, ControlSize, IconButton, IconName};

use crate::hub::{Hub, LabDoc};
use crate::ui::{self, Tone};
use crate::views::packs::or_unknown;

/// One finding of the lab, with how sure it is.
pub fn insight_row(i: &Insight, cx: &App) -> impl IntoElement {
    let basis = match i.basis {
        Basis::Measured => ui::pill(tr("measured"), Tone::Good, cx),
        Basis::Association => ui::pill(tr("association, not a cause"), Tone::Warn, cx),
        Basis::Other => ui::pill(tr("basis unknown"), Tone::Muted, cx),
    };
    ui::card(SharedString::from(format!("insight-{}-{}", i.kind, i.subject)), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_start()
                .child(ui::title(if i.summary.is_empty() { i.kind.clone() } else { i.summary.clone() }, cx))
                .child(basis)
                .child(div().flex_1())
                .child(ui::muted(format!("{:.1} {}", i.measure, i.unit), cx)),
        )
        .when(!i.subject.is_empty(), |this| this.child(ui::muted(i.subject.clone(), cx)))
        .when(!i.next.is_empty(), |this| this.child(ui::body(trf!("Next: {next}", next = i.next), cx)))
        .children(i.evidence.iter().take(4).map(|e| ui::mono_muted(e.clone(), cx)))
}

pub fn refresh_button(id: &'static str, entity: &Entity<Hub>, busy: bool, doc: LabDoc) -> Button {
    let hub = entity.clone();
    Button::new(id, tr("Read again"))
        .small()
        .outline()
        .icon(IconName::RefreshCw)
        .loading(busy)
        .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.refresh_lab(doc, cx)))
}

pub fn lab_missing(hub: &Hub, what: &str, cx: &App) -> Option<AnyElement> {
    match hub.caps.value() {
        Some(c) if c.lab() => None,
        Some(c) => Some(
            ui::pending(
                &trf!("{what} needs FORJEN 0.4.0", what = what),
                &trf!(
                    "The installed FORJEN is {version} and does not offer the improvement lab. Nothing is shown rather than something made up.",
                    version = c.version
                ),
                cx,
            )
            .into_any_element(),
        ),
        None => Some(ui::muted(tr("FORJEN has not answered yet."), cx).into_any_element()),
    }
}

/// One experiment file compared on its own, whatever folder it is in: with no organization too.
pub fn compared(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let h_pick = entity.clone();
    ui::stack(cx)
        .child(
            h_flex().justify_between().items_center().child(ui::section(tr("Compare one experiment file"), cx)).child(
                Button::new("experiment-pick", tr("Choose the file…"))
                    .small()
                    .outline()
                    .icon(IconName::FolderOpen)
                    .on_click(move |_, _, cx| h_pick.update(cx, |_, cx| crate::state::lab::Lab::pick_experiment(cx))),
            ),
        )
        .child(ui::muted(
            tr("For a file outside the folder above. FORJEN keeps no list of them: the ones compared in this session are shown here."),
            cx,
        ))
        .children(hub.lab.experiments.iter().map(|(file, source)| experiment(entity, file, source, cx)))
}

fn experiment(entity: &Entity<Hub>, file: &std::path::Path, source: &Source<ExperimentResult>, cx: &App) -> AnyElement {
    let (h, f) = (entity.clone(), file.to_path_buf());
    let comparing = source.is_loading();
    let again =
        IconButton::new(SharedString::from(format!("experiment-{}", file.display())), IconName::RefreshCw, tr("Compare this experiment again"))
            .size(ControlSize::Small)
            .disabled(comparing)
            .on_click(move |_, _, cx| {
                h.update(cx, |hub, cx| {
                    let caps = hub.caps.value().cloned();
                    hub.lab.compare(&f, crate::state::lab::EXPERIMENT_DAYS, caps, &mut hub.reader, cx);
                    cx.notify();
                })
            });
    ui::card(SharedString::from(format!("experiment-card-{}", file.display())), cx)
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::mono(file.display().to_string(), cx))
                .child(div().flex_1())
                .when(comparing, |this| this.child(prism_ui::prelude::Spinner::new()))
                .child(again),
        )
        .child(ui::source(source, cx, |e| {
            let (word, tone) = if e.insufficient() {
                (tr("insufficient evidence").to_owned(), Tone::Warn)
            } else {
                match e.verdict.as_str() {
                    "better" | "improved" => (e.verdict.clone(), Tone::Good),
                    "worse" | "regressed" => (e.verdict.clone(), Tone::Bad),
                    _ => (e.verdict.clone(), Tone::Muted),
                }
            };
            v_flex()
                .gap_1()
                .child(h_flex().gap_2().items_start().child(ui::title(e.name(), cx)).child(ui::pill(word, tone, cx)).child(ui::muted(e.metric(), cx)))
                .when(e.insufficient(), |this| {
                    this.child(ui::muted(
                        tr("Too few runs on one side to say anything: this is not \"no difference\". Let more runs happen, then compare again."),
                        cx,
                    ))
                })
                .child(ui::kv(
                    tr("Baseline · candidate"),
                    trf!(
                        "{base} runs, median {base_median} ({base_failed} failed) · {new} runs, median {new_median} ({new_failed} failed)",
                        base = e.baseline_runs,
                        base_median = fmt::opt_seconds(e.baseline_median),
                        base_failed = e.baseline_failed,
                        new = e.candidate_runs,
                        new_median = fmt::opt_seconds(e.candidate_median),
                        new_failed = e.candidate_failed
                    ),
                    cx,
                ))
                .child(ui::kv(
                    tr("p (time) · p (failures)"),
                    format!("{} · {} ({})", opt_p(e.p), opt_p(e.failure_p), or_unknown(&e.failure_verdict)),
                    cx,
                ))
                .when(!e.evidence.is_empty(), |this| this.child(ui::caption(trf!("Runs read: {list}", list = e.evidence.join(", ")), cx)))
                .children(e.confounders.iter().map(|c| ui::status(trf!("confounder: {what}", what = c), Tone::Warn, cx)))
                .into_any_element()
        }))
        .into_any_element()
}

fn opt_p(p: Option<f64>) -> String {
    p.map_or(fmt::UNKNOWN.to_owned(), |p| format!("{p:.3}"))
}

pub fn evolution(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .gap_4()
                .child(
                    ui::lead(tr("Which changes to the agents' skills are proposed, and are they better?"), cx)
                    .flex_1()
                    .min_w_0(),
                )
                .child(refresh_button("proposals-read", entity, hub.lab.proposals.is_loading(), LabDoc::Proposals)),
        )
        .children(lab_missing(hub, tr("Skill proposals"), cx))
        .child(steps(cx))
        .child(ui::source(&hub.lab.proposals, cx, |list| proposals(entity, hub, list, cx).into_any_element()))
        .child(
            ui::card("lab-8", cx)
                .child(ui::card_title(tr("SkillLens and SkillOpt-Sleep"), cx))
                .child(ui::muted(
                    tr("They run as lab extensions under the engine (`forjen lab extend NAME`, declared in $FORJEN_HOME/lab/extensions.toml). What they find arrives here as opportunities in Skills and as proposals above, with the same evaluation and review as any other; their own reports are not a versioned contract, so nothing is shown in their name."),
                    cx,
                ))
                .child(ui::terminal_command("forjen lab extend skilllens   ·   forjen lab extend skillopt-sleep", cx)),
        )
}

/// The order a proposal goes through, and who does each step.
fn steps(cx: &App) -> impl IntoElement {
    let step = |n: &str, title: &str, who: &str, tone: Tone| {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(h_flex().gap_2().child(ui::pill(n.to_owned(), tone, cx)).child(ui::strong(title.to_owned(), cx)))
            .child(ui::muted(who.to_owned(), cx))
    };
    ui::card("lab-9", cx).child(
        h_flex()
            .gap_3()
            .items_start()
            .child(step("1", tr("Draft"), tr("By the agent you gave a brief from Skills, or confirmed here."), Tone::Info))
            .child(step("2", tr("Evaluate"), tr("Against the cases of its pack, by the agent or confirmed here."), Tone::Info))
            .child(step("3", tr("Review"), tr("You, at a terminal, if you did not write it. Never here, never automatic."), Tone::Warn))
            .child(step("4", tr("Publish"), tr("Only once approved, by a person."), Tone::Info)),
    )
}

fn proposals(entity: &Entity<Hub>, hub: &Hub, list: &[Proposal], cx: &App) -> impl IntoElement {
    if list.is_empty() {
        return v_flex().child(ui::empty(
            IconName::Inbox,
            tr("No proposals"),
            tr("In Skills, copy a brief and give it to an agent: what it drafts arrives here."),
            cx,
        ));
    }
    // What waits for a person first, the newest first in each part.
    let (waiting, closed): (Vec<_>, Vec<_>) = list.iter().rev().partition(|p| p.next_step().is_some());
    v_flex().gap_3().children(waiting.into_iter().chain(closed).map(|p| proposal(entity, hub, p, cx)))
}

fn proposal(entity: &Entity<Hub>, hub: &Hub, p: &Proposal, cx: &App) -> impl IntoElement {
    let tone = match p.state.as_str() {
        "published" => Tone::Good,
        "rejected" | "withdrawn" => Tone::Muted,
        "evaluated" | "approved" => Tone::Info,
        _ => Tone::Warn,
    };
    let changes = forjen_desktop_core::governance::proposal_changes(p);
    ui::card(SharedString::from(format!("proposal-{}", p.id)), cx)
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_start()
                .child(ui::title(if p.summary.is_empty() { p.id.clone() } else { p.summary.clone() }, cx))
                .child(ui::pill(p.state.clone(), tone, cx))
                .child(ui::pill(forjen_desktop_core::discovery::kind(&p.kind), Tone::Muted, cx))
                .child(div().flex_1())
                .child(ui::mono_muted(fmt::proposal_id(&p.id), cx)),
        )
        .child(ui::kv(
            tr("Pack · skills"),
            format!("{} · {}", p.pack, if p.skills.is_empty() { fmt::UNKNOWN.to_owned() } else { p.skills.join(", ") }),
            cx,
        ))
        .child(ui::kv(tr("Author"), format!("{} {}", or_unknown(&p.author.kind), or_unknown(&p.author.name)), cx))
        .when(!p.base.is_empty(), |this| this.child(ui::kv(tr("Based on"), p.base.clone(), cx)))
        .when_some(p.opportunity.as_ref(), |this, o| {
            this.child(ui::kv(tr("From"), trf!("{summary} (sessions: {n})", summary = o.summary, n = o.support), cx))
        })
        .when(!p.review.is_empty(), |this| this.child(ui::kv(tr("Reviewed (digest)"), fmt::short_id(&p.review).to_owned(), cx)))
        .child(ui::section(trf!("Changes ({n})", n = changes.len()), cx))
        .children(changes.iter().take(20).map(|c| {
            h_flex()
                .gap_2()
                .child(ui::pill(tr(c.change), if c.change == "removed" { Tone::Bad } else { Tone::Good }, cx))
                .child(ui::mono(c.path.clone(), cx))
        }))
        .child(h_flex().justify_end().child(next(entity, hub, p, cx)))
}

/// What a person does next with a proposal: a button that asks first, or commands for a terminal.
fn next(entity: &Entity<Hub>, hub: &Hub, p: &Proposal, cx: &App) -> AnyElement {
    use forjen_desktop_core::ops::{plan_evaluate, plan_publish};
    let Some(step) = p.next_step() else {
        return ui::muted(tr(if p.state == "published" { later("Published.") } else { later("Closed.") }), cx).into_any_element();
    };
    if step == NextStep::Review {
        return review(hub, p, cx).into_any_element();
    }
    // A change is never made as an organization from here: its step is a command for a terminal.
    if let Some(org) = hub.org.org() {
        return at_terminal(hub, &org, step, p, cx).into_any_element();
    }
    let (id, label, plan) = match step {
        NextStep::Evaluate => ("evaluate", tr("Evaluate…"), plan_evaluate(&p.id)),
        _ => ("publish", tr("Publish…"), plan_publish(&p.id, None)),
    };
    let h = entity.clone();
    Button::new(SharedString::from(format!("{id}-{}", p.id)), label)
        .small()
        .primary()
        .on_click(move |_, window, cx| crate::confirm::ask(&h, plan.clone(), window, cx))
        .into_any_element()
}

/// Where a proposal is judged or reviewed from: the organization's harness, else the project chosen, else the
/// person's folder.
pub(crate) fn review_folder(hub: &Hub) -> std::path::PathBuf {
    let harness = hub.org.harness_root().map(std::path::Path::to_path_buf);
    harness.or_else(|| hub.selected_project.clone()).or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from)).unwrap_or_else(|| "/".into())
}

/// For an organization whose harness Settings does not name: the command cannot go there, so a person does.
fn from_harness(hub: &Hub, cx: &App) -> Option<Div> {
    (hub.org.org().is_some() && hub.org.harness_root().is_none()).then(|| {
        ui::muted(
            tr("Run it from the organization's harness, the folder with `harness.toml` and `fleet.toml`: from another one FORJEN does not find who receives the pack. Name the harness in Settings and this command will go there by itself."),
            cx,
        )
    })
}

/// The command that evaluates or publishes an organization's proposal.
fn at_terminal(hub: &Hub, org: &Org, step: NextStep, p: &Proposal, cx: &App) -> impl IntoElement {
    let id = fmt::shell_word(&p.id);
    let (title, rest) = match step {
        NextStep::Evaluate => (tr("To evaluate it, run this in a terminal."), format!("lab evaluate {id}")),
        _ if p.source.is_empty() => (
            tr("To publish it, run this in a terminal with the folder of the pack's source."),
            format!("lab publish {id} --to {}", fmt::shell_word(tr("FOLDER"))),
        ),
        _ => (tr("To publish it, run this in a terminal."), format!("lab publish {id}")),
    };
    let line = forjen_desktop_core::discovery::command_from(hub.org.harness_root(), Some(org), &rest);
    v_flex().w_full().gap_1().child(ui::muted(title, cx)).children(from_harness(hub, cx)).child(ui::command(
        SharedString::from(format!("next-{}", p.id)),
        line,
        cx,
    ))
}

/// The review step: a person who did not write the proposal, at a terminal. The desktop opens the
/// terminal and gives the commands whole; FORJEN asks the person there.
fn review(hub: &Hub, p: &Proposal, cx: &App) -> impl IntoElement {
    let org = hub.org.org();
    let [approve, reject] = forjen_desktop_core::discovery::review_commands(hub.org.harness_root(), org.as_ref(), &p.id);
    let where_ = review_folder(hub);
    v_flex()
        .w_full()
        .gap_2()
        .child(h_flex().child(ui::status(tr("Waiting for your decision"), Tone::Warn, cx)))
        .child(ui::muted(
            tr("Read the skill's text first: the agent that wrote it shows it to you. Then approve or reject it in a terminal, with your reason. FORJEN approves it only if its evaluation passed, and says so if it did not."),
            cx,
        ))
        .children(from_harness(hub, cx))
        .child(ui::command(SharedString::from(format!("approve-command-{}", p.id)), approve, cx))
        .child(ui::command(SharedString::from(format!("reject-command-{}", p.id)), reject, cx))
        .child(
            h_flex().child(
                Button::new(SharedString::from(format!("terminal-{}", p.id)), tr("Open a terminal"))
                    .small()
                    .outline()
                    .icon(IconName::SquareTerminal)
                    .on_click(move |_, window, cx| {
                        if let Err(e) = crate::system::open_terminal(&where_) {
                            use gpui_kit::component::WindowExt as _;
                            window.push_notification(gpui_kit::component::notification::Notification::warning(e), cx);
                        }
                    }),
            ),
        )
}
