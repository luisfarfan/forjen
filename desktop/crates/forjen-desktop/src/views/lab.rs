//! The screens of the improvement lab (FORJEN 0.4.0): Skills, Governance, Performance and Skill
//! Evolution. The desktop shows what the lab measured and what it only associated; reviewing and
//! publishing a proposal stays with a person at a terminal, so nothing here approves itself.

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::{Basis, FleetReport, Group, Insight, PerfReport, Proposal};
use forjen_desktop_core::source::Source;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hub::{Hub, LabDoc, Repo};
use crate::ui::{self, Tone};

/// One finding of the lab, with how sure it is.
pub fn insight_row(i: &Insight, cx: &App) -> impl IntoElement {
    let basis = match i.basis {
        Basis::Measured => ui::pill("measured", Tone::Good, cx),
        Basis::Association => ui::pill("association, not a cause", Tone::Warn, cx),
        Basis::Other => ui::pill("basis unknown", Tone::Muted, cx),
    };
    ui::card(cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().text_sm().font_semibold().child(if i.summary.is_empty() { i.kind.clone() } else { i.summary.clone() }))
                .child(basis)
                .child(div().flex_1())
                .child(ui::muted(format!("{:.1} {}", i.measure, i.unit), cx)),
        )
        .when(!i.subject.is_empty(), |this| this.child(ui::muted(i.subject.clone(), cx)))
        .when(!i.next.is_empty(), |this| this.child(div().text_sm().child(format!("Next: {}", i.next))))
        .children(i.evidence.iter().take(4).map(|e| ui::mono(e.clone(), cx).text_color(cx.theme().muted_foreground)))
}

fn refresh_button(id: &'static str, entity: &Entity<Hub>, busy: bool, doc: LabDoc) -> Button {
    let hub = entity.clone();
    Button::new(id)
        .small()
        .ghost()
        .icon(IconName::RefreshCw)
        .loading(busy)
        .label("Read again")
        .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.refresh_lab(doc, cx)))
}

fn lab_missing(hub: &Hub, what: &str, cx: &App) -> Option<AnyElement> {
    match hub.caps.value() {
        Some(c) if c.lab() => None,
        Some(c) => Some(
            ui::pending(
                &format!("{what} needs FORJEN 0.4.0"),
                &format!(
                    "The installed FORJEN is {} and does not offer the improvement lab. Nothing is shown rather than something made up.",
                    c.version
                ),
                cx,
            )
            .into_any_element(),
        ),
        None => Some(ui::muted("FORJEN has not answered yet.", cx).into_any_element()),
    }
}

pub fn skills(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_5()
        .p_6()
        .child(h_flex().justify_between().child(ui::header("Skills", "The skills the agents had, used and got into trouble with, in the lab's period.", cx)).child(refresh_button("skills-read", entity, hub.lab.report.is_loading(), LabDoc::Report)))
        .children(lab_missing(hub, "Skills", cx))
        .child(ui::source(&hub.lab.report, cx, |r| {
            let skill_insights: Vec<_> = r.insights.iter().filter(|i| i.kind.contains("skill")).collect();
            v_flex()
                .gap_4()
                .child(crate::views::agents::usage_table("Catalogue in use", &r.skills, cx))
                .when(!skill_insights.is_empty(), |this| this.child(ui::section("What the lab found about skills", cx)).children(skill_insights.into_iter().map(|i| insight_row(i, cx))))
                .into_any_element()
        }))
        .child(ui::pending("Creating and editing skills", "Skills live in packs. A new or changed skill is a proposal (Skill Evolution) that a person reviews and publishes; the desktop does not write them directly.", cx))
}

pub fn performance(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_5()
        .p_6()
        .child(h_flex().justify_between().child(ui::header("Performance Lab", "Where the time goes: queues, runs, rebases, critical paths. Percentiles are of measured runs only.", cx)).child(refresh_button("perf-read", entity, hub.lab.perf.is_loading(), LabDoc::Perf)))
        .children(lab_missing(hub, "The performance lab", cx))
        .child(ui::source(&hub.lab.perf, cx, |p| perf(p, cx).into_any_element()))
        .when_some(hub.lab.report.value(), |this, r| {
            let measured: Vec<_> = r.insights.iter().filter(|i| !i.kind.contains("skill")).collect();
            this.when(!measured.is_empty(), |this| this.child(ui::section("Bottlenecks", cx)).children(measured.into_iter().map(|i| insight_row(i, cx))))
        })
        .child(ui::pending("Controlled experiments", "A before/after comparison is written down first (TOML) and read with `forjen lab experiment FILE --json` (perf-experiment schema). FORJEN keeps no list of experiments, so the desktop cannot show past ones yet.", cx))
}

fn group_row(g: &Group, cx: &App) -> impl IntoElement {
    let p = |a: Option<f64>, b: Option<f64>| format!("{} / {}", fmt::opt_seconds(a), fmt::opt_seconds(b));
    h_flex()
        .gap_3()
        .child(div().text_sm().w(px(220.)).truncate().child(g.key.clone()))
        .child(ui::muted(format!("{} runs", g.runs), cx).w(px(70.)))
        .child(ui::muted(format!("{} failed · {} oom · {} timed out", g.failed, g.oom, g.timed_out), cx).w(px(220.)))
        .child(ui::muted(format!("queue p50/p95 {}", p(g.queue_p50, g.queue_p95)), cx).w(px(200.)))
        .child(ui::muted(format!("run p50/p95 {}", p(g.run_p50, g.run_p95)), cx).w(px(200.)))
        .child(ui::muted(format!("peak {}", fmt::opt_megabytes(g.peak_rss_mb)), cx))
}

fn perf(p: &PerfReport, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_4()
        .child(ui::muted(format!("Machines: {}", if p.machines.is_empty() { fmt::UNKNOWN.to_owned() } else { p.machines.join(", ") }), cx))
        .children(p.runs.iter().map(|(by, groups)| {
            ui::card(cx).child(ui::card_title(format!("Runs by {by}"), cx)).children(groups.iter().take(15).map(|g| group_row(g, cx)))
        }))
        .children(p.sessions.iter().map(|(by, groups)| {
            ui::card(cx).child(ui::card_title(format!("Sessions by {by}"), cx)).children(groups.iter().take(15).map(|g| {
                ui::kv(
                    g.key.clone(),
                    format!(
                        "{} sessions · {} · {} verifications · {} rebases ({}) · {} oom",
                        g.sessions,
                        fmt::seconds(g.seconds),
                        g.verifications,
                        g.rebases,
                        fmt::seconds(g.rebase_seconds),
                        g.oom
                    ),
                    cx,
                )
            }))
        }))
        .when(!p.critical.is_empty(), |this| {
            this.child(ui::section("Critical paths", cx)).children(p.critical.iter().take(5).map(|c| {
                ui::card(cx)
                    .gap_1()
                    .child(ui::kv(c.label.clone(), format!("{} total · {} waiting", fmt::seconds(c.seconds), fmt::seconds(c.queued)), cx))
                    .children(c.steps.iter().map(|s| {
                        ui::muted(format!("→ {} · queue {} · run {}", s.label, fmt::seconds(s.queue_seconds), fmt::seconds(s.run_seconds)), cx)
                    }))
            }))
        })
}

pub fn evolution(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_5()
        .p_6()
        .child(h_flex().justify_between().child(ui::header("Skill Evolution", "Proposals to change skills, born from what the lab found. Evaluation, independent review and publication are separate steps.", cx)).child(refresh_button("proposals-read", entity, hub.lab.proposals.is_loading(), LabDoc::Proposals)))
        .children(lab_missing(hub, "Skill Evolution", cx))
        .child(ui::source(&hub.lab.proposals, cx, |list| proposals(list, cx).into_any_element()))
        .child(
            ui::card(cx)
                .child(ui::card_title("Why reviewing and publishing are not buttons here", cx))
                .child(ui::muted("A proposal is approved by a person other than its author, with the exact files in front of them. `forjen lab proposals --json` deliberately leaves out the fingerprint that an approval binds to, so the desktop cannot approve anything it showed; it hands the step to a terminal.", cx)),
        )
        .child(ui::pending("SkillLens and SkillOpt-Sleep", "They run as lab extensions under the engine (`forjen lab extend`, declared in $FORJEN_HOME/lab/extensions.toml); what they propose arrives above as proposals. Their own reports are not a versioned contract, so nothing is shown in their name.", cx))
}

fn proposals(list: &[Proposal], cx: &App) -> impl IntoElement {
    if list.is_empty() {
        return v_flex().child(ui::empty(
            IconName::Inbox,
            "No proposals",
            "`forjen lab propose` turns a finding into a proposal; none exists yet.",
            cx,
        ));
    }
    v_flex().gap_3().children(list.iter().map(|p| {
        let tone = match p.state.as_str() {
            "published" => Tone::Good,
            "rejected" | "withdrawn" => Tone::Muted,
            "evaluated" | "reviewed" => Tone::Info,
            _ => Tone::Warn,
        };
        ui::card(cx)
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().font_semibold().child(if p.summary.is_empty() { p.id.clone() } else { p.summary.clone() }))
                    .child(ui::pill(p.state.clone(), tone, cx))
                    .child(ui::pill(p.kind.clone(), Tone::Muted, cx)),
            )
            .child(ui::kv("Pack · skills", format!("{} · {}", p.pack, p.skills.join(", ")), cx))
            .child(ui::kv("Author", format!("{} {}", p.author.kind, p.author.name), cx))
            .child(ui::kv("Files · removes", format!("{} · {}", p.files.len(), p.removes.len()), cx))
            .child(ui::terminal_command(
                format!("forjen lab evaluate {id}   ·   forjen lab review {id}   ·   forjen lab publish {id}", id = fmt::shell_word(&p.id)),
                cx,
            ))
    }))
}

pub fn governance(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let empty = Repo::default();
    let repo_path = hub.settings.governance_repo.clone().or_else(|| hub.selected_project.clone());
    let repo = repo_path.as_ref().and_then(|p| hub.repos.get(p)).unwrap_or(&empty);
    v_flex()
        .gap_5()
        .p_6()
        .child(
            h_flex()
                .justify_between()
                .child(ui::header("Governance", "Packs and their versions across repositories, approvals, rule changes and drift.", cx))
                .child(refresh_button("gov-read", entity, hub.lab.fleet.is_loading(), LabDoc::Fleet)),
        )
        .child(ui::section("Fleet", cx))
        .child(match (&hub.settings.fleet_manifest, &hub.lab.fleet) {
            (None, Source::Failed(p)) => ui::problem(p, cx).into_any_element(),
            (None, _) => ui::pending(
                "No fleet manifest",
                "Name a fleet manifest in Settings to see which packs each repository has, which are locked and what drifted.",
                cx,
            )
            .into_any_element(),
            (Some(_), source) => ui::source(source, cx, |f| fleet(f, cx).into_any_element()),
        })
        .when(!matches!(hub.lab.lint, Source::Idle), |this| {
            this.child(ui::section("Pack lint", cx)).child(ui::source(&hub.lab.lint, cx, |l| {
                ui::card(cx)
                    .child(ui::card_title(format!("{} {}", l.pack, l.version), cx))
                    .children(l.findings.iter().map(|f| {
                        h_flex()
                            .gap_2()
                            .child(ui::pill(f.level.clone(), if f.level == "error" { Tone::Bad } else { Tone::Warn }, cx))
                            .child(ui::muted(format!("{} {}", f.path, f.message), cx))
                    }))
                    .into_any_element()
            }))
        })
        .child(ui::section("Approvals and policy of the repository", cx))
        .child(match &repo_path {
            None => ui::muted("Choose a project (or a governance repository in Settings).", cx).into_any_element(),
            Some(path) => v_flex()
                .gap_3()
                .child(ui::mono(path.display().to_string(), cx))
                .child(ui::source(&repo.approval, cx, |a| {
                    ui::card(cx)
                        .child(ui::kv("Commands approved", if a.approved { "yes" } else { "no" }, cx))
                        .child(ui::kv("How", if a.how.is_empty() { fmt::UNKNOWN } else { &a.how }, cx))
                        .child(ui::kv("Fingerprint", fmt::short_id(&a.fingerprint).to_owned(), cx))
                        .children(a.commands.iter().map(|c| ui::mono(c.clone(), cx)))
                        .into_any_element()
                }))
                .child(ui::source(&repo.lint, cx, |r| {
                    ui::card(cx)
                        .child(ui::card_title("Rule changes in the working tree", cx))
                        .when(r.policy.is_empty(), |this| this.child(ui::muted("None: the rules are as committed.", cx)))
                        .children(r.policy.iter().map(|p| {
                            let tone = match p.direction {
                                forjen_contract::report::PolicyDirection::Loosens => Tone::Bad,
                                forjen_contract::report::PolicyDirection::Tightens => Tone::Good,
                                forjen_contract::report::PolicyDirection::Neutral => Tone::Muted,
                            };
                            h_flex()
                                .gap_2()
                                .child(ui::pill(format!("{:?}", p.direction).to_lowercase(), tone, cx))
                                .child(ui::muted(format!("{}: {}", p.what, p.detail), cx))
                        }))
                        .into_any_element()
                }))
                .child(ui::muted(
                    "Changing a rule or a limit is a person's decision, in its own commit. Rolling back FORJEN's own last change is in Projects.",
                    cx,
                ))
                .into_any_element(),
        })
}

fn fleet(f: &FleetReport, cx: &App) -> impl IntoElement {
    v_flex().gap_2().children(f.repos.iter().map(|r| {
        let tone = match r.state.as_str() {
            "current" | "ok" => Tone::Good,
            "missing" | "error" => Tone::Bad,
            _ => Tone::Warn,
        };
        ui::card(cx)
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().font_semibold().child(r.name.clone()))
                    .child(ui::pill(r.state.clone(), tone, cx))
                    .child(ui::muted(r.path.clone(), cx)),
            )
            .children(r.packs.iter().map(|p| {
                ui::kv(
                    p.name.clone(),
                    format!("installed {} · locked {} · {}", or_unknown(&p.installed), or_unknown(&p.locked), or_unknown(&p.owner)),
                    cx,
                )
            }))
            .children(r.changes.iter().map(|c| ui::muted(format!("would change: {c}"), cx)))
            .children(r.problems.iter().map(|p| ui::pill(p.clone(), Tone::Bad, cx)))
    }))
}

fn or_unknown(s: &str) -> &str {
    if s.is_empty() { fmt::UNKNOWN } else { s }
}
