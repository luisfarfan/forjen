//! The screens of the improvement lab (FORJEN 0.4.0): Skills, Governance, Performance and Skill
//! Evolution. The desktop shows what the lab measured and what it only associated; reviewing and
//! publishing a proposal stays with a person at a terminal, so nothing here approves itself.

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::{Basis, ExperimentResult, FleetReport, Group, Insight, PerfReport, Proposal};
use forjen_desktop_core::source::Source;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Card, ControlSize, IconButton, IconName, ToHsla as _};

use crate::hub::{Hub, LabDoc, Repo};
use crate::ui::{self, Tone};

/// One finding of the lab, with how sure it is.
pub fn insight_row(i: &Insight, cx: &App) -> impl IntoElement {
    let basis = match i.basis {
        Basis::Measured => ui::pill("measured", Tone::Good, cx),
        Basis::Association => ui::pill("association, not a cause", Tone::Warn, cx),
        Basis::Other => ui::pill("basis unknown", Tone::Muted, cx),
    };
    ui::card(SharedString::from(format!("insight-{}-{}", i.kind, i.subject)), cx)
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(ui::strong_child(cx).child(if i.summary.is_empty() { i.kind.clone() } else { i.summary.clone() }))
                .child(basis)
                .child(div().flex_1())
                .child(ui::muted(format!("{:.1} {}", i.measure, i.unit), cx)),
        )
        .when(!i.subject.is_empty(), |this| this.child(ui::muted(i.subject.clone(), cx)))
        .when(!i.next.is_empty(), |this| this.child(ui::body_child(cx).child(format!("Next: {}", i.next))))
        .children(i.evidence.iter().take(4).map(|e| ui::mono_muted(e.clone(), cx)))
}

pub fn refresh_button(id: &'static str, entity: &Entity<Hub>, busy: bool, doc: LabDoc) -> Button {
    let hub = entity.clone();
    Button::new(id, "Read again")
        .small()
        .ghost()
        .icon(IconName::RefreshCw)
        .loading(busy)
        .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.refresh_lab(doc, cx)))
}

pub fn lab_missing(hub: &Hub, what: &str, cx: &App) -> Option<AnyElement> {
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

pub fn performance(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let h_pick = entity.clone();
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .child(ui::header(
                    "Performance Lab",
                    "Where the time goes: queues, runs, rebases, critical paths, reuse and cleanup. Percentiles are of measured runs only.",
                    cx,
                ))
                .child(refresh_button("perf-read", entity, hub.lab.perf.is_loading(), LabDoc::Perf)),
        )
        .children(lab_missing(hub, "The performance lab", cx))
        .child(ui::section("Last 14 days on this machine, from the history read", cx))
        .child(trend(entity, hub, cx))
        .child(ui::source(&hub.lab.perf, cx, |p| perf(entity, hub, p, cx).into_any_element()))
        .when_some(hub.lab.report.value(), |this, r| {
            let measured: Vec<_> = r.insights.iter().filter(|i| !i.kind.contains("skill")).collect();
            this.when(!measured.is_empty(), |this| this.child(ui::section("Bottlenecks", cx)).children(measured.into_iter().map(|i| insight_row(i, cx))))
        })
        .child(
            h_flex().justify_between().items_center().child(ui::section("Controlled experiments", cx)).child(
                Button::new("experiment-pick", "Compare an experiment…")
                    .small()
                    .outline()
                    .icon(IconName::FolderOpen)
                    .on_click(move |_, _, cx| h_pick.update(cx, |_, cx| crate::state::lab::Lab::pick_experiment(cx))),
            ),
        )
        .child(ui::muted(
            "An experiment is written down before the change (TOML: what is compared, the metric, the periods). FORJEN keeps no list of them: the ones compared in this session are shown here.",
            cx,
        ))
        .children(hub.lab.experiments.iter().map(|(file, source)| experiment(entity, file, source, cx)))
}

/// The machine's runs per day, from the history already read: how many, how many failed, and the median
/// time. A day with too few runs is marked, not compared.
fn trend(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> AnyElement {
    let Some(h) = hub.histories.get(&forjen_desktop_core::request::Machine::Local).filter(|h| h.load.value().is_some()) else {
        return ui::muted("The local history is not read yet.", cx).into_any_element();
    };
    let days = forjen_desktop_core::perf::daily(h.history.runs(), 14, now(), h.complete);
    // Not one whole day read: fourteen empty bars would say nothing. Say what the read covers, and offer
    // to read further back (the same pages as Runs › Load older).
    if days.iter().all(|d| !d.read) {
        let hours = h.history.runs().last().map_or(0.0, |r| (now() - r.requested) / 3_600.0);
        let hub_entity = entity.clone();
        return ui::card("lab-2", cx)
            .child(ui::muted(
                format!(
                    "The history read holds the last {} runs, {:.0} hour(s): not one whole day, so no day is drawn or compared.",
                    h.history.len(),
                    hours
                ),
                cx,
            ))
            .child(h_flex().child(Button::new("perf-older", "Read further back").small().outline().loading(h.paging).on_click(move |_, _, cx| {
                hub_entity.update(cx, |hub, cx| hub.histories.load_more(&forjen_desktop_core::request::Machine::Local, &mut hub.reader, cx))
            })))
            .into_any_element();
    }
    let most = days.iter().map(|d| d.runs).max().unwrap_or(0).max(1);
    let radius = px(cx.prism().tokens().geometry.radius_xs);
    let (neutral, danger, accent, caption) = (
        ui::tone_color(Tone::Muted, cx).opacity(0.4),
        ui::tone_color(Tone::Bad, cx),
        cx.prism().colors().accent.hsla(),
        cx.prism().colors().text_tertiary.hsla(),
    );
    let bars = days.iter().rev().map(|d| {
        let height = 4.0 + 60.0 * f32::from(u16::try_from(d.runs).unwrap_or(u16::MAX)) / f32::from(u16::try_from(most).unwrap_or(u16::MAX));
        let failed = d.failure_share().unwrap_or(0.0);
        let color = if !d.enough() {
            neutral
        } else if failed > 0.2 {
            danger
        } else {
            accent
        };
        // A day the history read does not cover is drawn empty: unknown, not a quiet day.
        let bar = div().w(px(14.)).rounded(radius);
        let bar = if d.read { bar.h(px(height)).bg(color) } else { bar.h(px(64.)).border_1().border_dashed().border_color(neutral) };
        v_flex()
            .items_center()
            .gap_1()
            .flex_1()
            .child(div().h(px(64.)).flex().items_end().child(bar))
            .child(ui::caption("", cx).text_color(caption).child(if d.ago == 0 { "today".to_owned() } else { format!("-{}d", d.ago) }))
    });
    let today = days.first().cloned().unwrap_or_default();
    let others: Vec<_> = days.iter().skip(1).filter(|d| d.enough()).filter_map(|d| d.median_run).collect();
    let usual = if others.is_empty() { None } else { Some(others.iter().sum::<f64>() / others.len() as f64) };
    let unread = days.iter().filter(|d| !d.read).count();
    let compare = match (today.enough(), today.median_run, usual) {
        _ if !today.read => format!(
            "The history read ({} runs) ends inside the last 24 hours: no day is whole, nothing is compared. Runs › Load older reads further back.",
            h.history.len()
        ),
        (false, _, _) => format!("Today: {} runs, too few to compare (fewer than {}).", today.runs, forjen_desktop_core::perf::MIN_RUNS),
        (true, Some(t), Some(u)) => format!("Today's median run {} against {} on the other days.", fmt::seconds(t), fmt::seconds(u)),
        _ => "Not enough days with runs to compare.".to_owned(),
    };
    ui::card("lab-2", cx)
        .child(h_flex().gap_1().items_end().children(bars))
        .child(ui::muted(compare, cx))
        .child(ui::muted(
            if unread > 0 {
                format!("Grey: fewer runs than a percentile needs. Red: more than one run in five failed. Dashed: {unread} day(s) not in the history read, unknown.")
            } else {
                "Grey: fewer runs than a percentile needs. Red: more than one run in five failed.".to_owned()
            },
            cx,
        ))
        .into_any_element()
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn group_row(g: &Group, cx: &App) -> impl IntoElement {
    let p = |a: Option<f64>, b: Option<f64>| format!("{} / {}", fmt::opt_seconds(a), fmt::opt_seconds(b));
    let enough = forjen_desktop_core::perf::enough(g);
    v_flex()
        .gap_0p5()
        .child(
            h_flex()
                .gap_3()
                .child(ui::body_child(cx).w(px(220.)).truncate().child(g.key.clone()))
                .child(ui::muted(format!("{} runs", g.runs), cx).w(px(70.)))
                .child(ui::muted(format!("{} failed · {} oom · {} timed out", g.failed, g.oom, g.timed_out), cx).w(px(220.)))
                .child(ui::muted(format!("queue p50/p95 {}", p(g.queue_p50, g.queue_p95)), cx).w(px(200.)))
                .child(ui::muted(format!("run p50/p95 {}", p(g.run_p50, g.run_p95)), cx).w(px(200.)))
                .child(ui::muted(format!("peak {}", fmt::opt_megabytes(g.peak_rss_mb)), cx))
                .when(!enough, |this| this.child(ui::pill("too few runs", Tone::Muted, cx))),
        )
        .when_some(resource_facts(g), |this, facts| this.child(ui::muted(facts, cx)))
}

/// What the group's runs held and left behind, only what was recorded and is not nothing: a line of
/// zeros and dashes says nothing a person can act on.
fn resource_facts(g: &Group) -> Option<String> {
    let count = |label: &str, n: Option<u32>| n.filter(|n| *n > 0).map(|n| format!("{label} {n}"));
    let size = |label: &str, mb: Option<u64>| mb.filter(|mb| *mb > 0).map(|mb| format!("{label} {}", fmt::opt_megabytes(Some(mb))));
    let facts: Vec<String> = [
        count("temporary dirs", g.temp_dirs),
        size("disk", g.resource_disk_mb),
        size("tmpfs", g.resource_tmpfs_mb),
        count("cleaned", g.cleaned),
        count("cleanup pending", g.cleanup_pending),
        count("resources pending", g.resources_pending),
        g.reused_seconds_saved.filter(|s| *s > 0.0).map(|s| format!("reuse saved {}", fmt::seconds(s))),
        size("host disk free (min)", g.min_host_disk_free_mb),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!facts.is_empty()).then(|| facts.join(" · "))
}

fn perf(entity: &Entity<Hub>, hub: &Hub, p: &PerfReport, cx: &App) -> impl IntoElement {
    use forjen_desktop_core::perf::ranked;
    let by = hub.perf_by.clone().filter(|b| p.runs.contains_key(b)).or_else(|| p.runs.keys().next().cloned());
    let groups = by.as_ref().and_then(|b| p.runs.get(b)).map(|g| ranked(g, "", hub.perf_rank)).unwrap_or_default();
    v_flex()
        .gap_4()
        .child(ui::muted(
            match p.machines.len() {
                0 => format!("Machines: {}", fmt::UNKNOWN),
                n => format!(
                    "{n} machine(s), named by the lab as digests of their names ({}): the report does not say which is which.",
                    p.machines.join(", ")
                ),
            },
            cx,
        ))
        .child(
            h_flex()
                .gap_1()
                .flex_wrap()
                .child(ui::muted("Group", cx))
                .children(grouping_buttons(entity, p, by.as_deref()))
                .child(div().w(px(16.)))
                .child(ui::muted("Rank by", cx))
                .children(rank_buttons(entity, hub)),
        )
        .child(
            ui::card("lab-3", cx)
                .child(ui::card_title(format!("Runs by {}", by.clone().unwrap_or_default()), cx))
                .when(groups.is_empty(), |this| this.child(ui::muted("No runs in the period.", cx)))
                .children(groups.into_iter().take(25).map(|g| group_row(g, cx))),
        )
        .children(correlated(p, cx))
        .children(sessions(p, cx))
        .children(critical_paths(p, cx))
}

/// One button per grouping of the report (by machine, repository, requester…), the one shown marked.
fn grouping_buttons<'a>(entity: &'a Entity<Hub>, p: &'a PerfReport, by: Option<&'a str>) -> impl Iterator<Item = Button> + 'a {
    p.runs.keys().map(move |key| {
        let (h, k) = (entity.clone(), key.clone());
        let on = by == Some(key.as_str());
        Button::new(SharedString::from(format!("perf-by-{key}")), format!("by {key}"))
            .small()
            .map(|b| if on { b.primary() } else { b.ghost() })
            .on_click(move |_, _, cx| {
                h.update(cx, |hub, cx| {
                    hub.perf_by = Some(k.clone());
                    cx.notify();
                })
            })
    })
}

/// One button per measure the groups can be ranked by.
fn rank_buttons<'a>(entity: &'a Entity<Hub>, hub: &'a Hub) -> impl Iterator<Item = Button> + 'a {
    use forjen_desktop_core::perf::Rank;
    Rank::ALL.into_iter().map(|rank| {
        let h = entity.clone();
        let on = hub.perf_rank == rank;
        Button::new(SharedString::from(format!("perf-rank-{}", rank.label())), rank.label())
            .small()
            .map(|b| if on { b.primary() } else { b.ghost() })
            .on_click(move |_, _, cx| {
                h.update(cx, |hub, cx| {
                    hub.perf_rank = rank;
                    cx.notify();
                })
            })
    })
}

/// Repositories and branches seen across supervised runs, agent sessions, REIN and CI.
fn correlated(p: &PerfReport, cx: &App) -> Option<impl IntoElement> {
    if p.correlated.is_empty() {
        return None;
    }
    Some(v_flex().gap_3().child(ui::section("Across agents, REIN and CI", cx)).child(ui::card("lab-4", cx).children(p.correlated.iter().take(20).map(|c| {
                ui::kv(
                    format!("{} · {}", c.repo, if c.branch.is_empty() { fmt::UNKNOWN } else { &c.branch }),
                    format!(
                        "{} runs ({} failed, {} reused, saved {}) · {} sessions ({}) · {} rebases · REIN {} runs / {} sessions · CI {} runs ({} failed) · {} worktrees",
                        c.runs,
                        c.failed,
                        c.reused,
                        fmt::opt_seconds(c.reused_seconds_saved),
                        c.sessions,
                        fmt::opt_seconds(c.session_seconds),
                        c.rebases,
                        c.rein_runs,
                        c.rein_sessions,
                        c.ci_runs,
                        c.ci_failed,
                        c.worktrees
                    ),
                    cx,
                )
            }))))
}

fn sessions<'a>(p: &'a PerfReport, cx: &'a App) -> impl Iterator<Item = Card> + 'a {
    p.sessions.iter().map(|(by, groups)| {
        ui::card(SharedString::from(format!("sessions-{by}")), cx).child(ui::card_title(format!("Sessions by {by}"), cx)).children(
            groups.iter().take(15).map(|g| {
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
            }),
        )
    })
}

fn critical_paths(p: &PerfReport, cx: &App) -> Option<impl IntoElement> {
    if p.critical.is_empty() {
        return None;
    }
    Some(v_flex().gap_3().child(ui::section("Critical paths", cx)).children(p.critical.iter().take(5).map(|c| {
        ui::card("lab-6", cx)
            .gap_1()
            .child(ui::kv(c.label.clone(), format!("{} total · {} waiting", fmt::seconds(c.seconds), fmt::seconds(c.queued)), cx))
            .children(
                c.steps
                    .iter()
                    .map(|s| ui::muted(format!("→ {} · queue {} · run {}", s.label, fmt::seconds(s.queue_seconds), fmt::seconds(s.run_seconds)), cx)),
            )
    })))
}

fn experiment(entity: &Entity<Hub>, file: &std::path::Path, source: &Source<ExperimentResult>, cx: &App) -> AnyElement {
    let (h, f) = (entity.clone(), file.to_path_buf());
    let comparing = source.is_loading();
    let again = IconButton::new(SharedString::from(format!("experiment-{}", file.display())), IconName::RefreshCw, "Compare this experiment again")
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
                .child(ui::tip("experiment-again", "Compare again", again)),
        )
        .child(ui::source(source, cx, |e| {
            let (word, tone) = if e.insufficient() {
                ("insufficient evidence".to_owned(), Tone::Warn)
            } else {
                match e.verdict.as_str() {
                    "better" | "improved" => (e.verdict.clone(), Tone::Good),
                    "worse" | "regressed" => (e.verdict.clone(), Tone::Bad),
                    _ => (e.verdict.clone(), Tone::Muted),
                }
            };
            v_flex()
                .gap_1()
                .child(h_flex().gap_2().child(div().font_semibold().child(e.name())).child(ui::pill(word, tone, cx)).child(ui::muted(e.metric(), cx)))
                .when(e.insufficient(), |this| {
                    this.child(ui::muted(
                        "Too few runs on one side to say anything: this is not \"no difference\". Let more runs happen, then compare again.",
                        cx,
                    ))
                })
                .child(ui::kv(
                    "Baseline · candidate",
                    format!(
                        "{} runs, median {} ({} failed) · {} runs, median {} ({} failed)",
                        e.baseline_runs,
                        fmt::opt_seconds(e.baseline_median),
                        e.baseline_failed,
                        e.candidate_runs,
                        fmt::opt_seconds(e.candidate_median),
                        e.candidate_failed
                    ),
                    cx,
                ))
                .child(ui::kv("p (time) · p (failures)", format!("{} · {} ({})", opt_p(e.p), opt_p(e.failure_p), or_unknown(&e.failure_verdict)), cx))
                .when(!e.evidence.is_empty(), |this| this.child(ui::caption(format!("Runs read: {}", e.evidence.join(", ")), cx)))
                .children(e.confounders.iter().map(|c| ui::status(format!("confounder: {c}"), Tone::Warn, cx)))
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
                .child(ui::header(
                    "Skill Evolution",
                    "Proposals to change skills, born from what the lab found: drafted, evaluated against the sessions, reviewed by a person who did not write them, then published.",
                    cx,
                ))
                .child(refresh_button("proposals-read", entity, hub.lab.proposals.is_loading(), LabDoc::Proposals)),
        )
        .children(lab_missing(hub, "Skill Evolution", cx))
        .child(steps(cx))
        .child(ui::source(&hub.lab.proposals, cx, |list| proposals(entity, hub, list, cx).into_any_element()))
        .child(
            ui::card("lab-8", cx)
                .child(ui::card_title("SkillLens and SkillOpt-Sleep", cx))
                .child(ui::muted(
                    "They run as lab extensions under the engine (`forjen lab extend NAME`, declared in $FORJEN_HOME/lab/extensions.toml). What they find arrives here as opportunities in Skills and as proposals above, with the same evaluation and review as any other; their own reports are not a versioned contract, so nothing is shown in their name.",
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
            .child(h_flex().gap_2().child(ui::pill(n.to_owned(), tone, cx)).child(ui::strong_child(cx).child(title.to_owned())))
            .child(ui::muted(who.to_owned(), cx))
    };
    ui::card("lab-9", cx).child(
        h_flex()
            .gap_3()
            .items_start()
            .child(step("1", "Draft", "From an opportunity in Skills; confirmed here.", Tone::Info))
            .child(step("2", "Evaluate", "Against recorded sessions, under the engine; confirmed here.", Tone::Info))
            .child(step(
                "3",
                "Review",
                "A person other than the author, at a terminal, against the evaluation's fingerprint. Never here, never automatic.",
                Tone::Warn,
            ))
            .child(step("4", "Publish", "Only once reviewed; confirmed here, recorded.", Tone::Info)),
    )
}

fn proposals(entity: &Entity<Hub>, hub: &Hub, list: &[Proposal], cx: &App) -> impl IntoElement {
    if list.is_empty() {
        return v_flex().child(ui::empty(IconName::Inbox, "No proposals", "Draft one from an opportunity in Skills (or `forjen lab propose`).", cx));
    }
    v_flex().gap_3().children(list.iter().rev().map(|p| proposal(entity, hub, p, cx)))
}

fn proposal(entity: &Entity<Hub>, hub: &Hub, p: &Proposal, cx: &App) -> impl IntoElement {
    use forjen_desktop_core::model::lab::NextStep;
    let tone = match p.state.as_str() {
        "published" => Tone::Good,
        "rejected" | "withdrawn" => Tone::Muted,
        "evaluated" | "approved" => Tone::Info,
        _ => Tone::Warn,
    };
    let changes = forjen_desktop_core::governance::proposal_changes(p);
    let next: AnyElement = match p.next_step() {
        Some(NextStep::Evaluate) => {
            let (h, plan) = (entity.clone(), forjen_desktop_core::ops::plan_evaluate(&p.id));
            Button::new(SharedString::from(format!("evaluate-{}", p.id)), "Evaluate…")
                .small()
                .primary()
                .on_click(move |_, window, cx| crate::confirm::ask(&h, plan.clone(), window, cx))
                .into_any_element()
        }
        Some(NextStep::Review) => review(entity, hub, p, cx).into_any_element(),
        Some(NextStep::Publish) => {
            let (h, plan) = (entity.clone(), forjen_desktop_core::ops::plan_publish(&p.id, None));
            Button::new(SharedString::from(format!("publish-{}", p.id)), "Publish…")
                .small()
                .primary()
                .on_click(move |_, window, cx| crate::confirm::ask(&h, plan.clone(), window, cx))
                .into_any_element()
        }
        None => ui::muted(if p.state == "published" { "Published." } else { "Closed." }, cx).into_any_element(),
    };
    ui::card(SharedString::from(format!("proposal-{}", p.id)), cx)
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().font_semibold().child(if p.summary.is_empty() { p.id.clone() } else { p.summary.clone() }))
                .child(ui::pill(p.state.clone(), tone, cx))
                .child(ui::pill(p.kind.clone(), Tone::Muted, cx))
                .child(div().flex_1())
                .child(ui::mono_muted(fmt::short_id(&p.id).to_owned(), cx)),
        )
        .child(ui::kv(
            "Pack · skills",
            format!("{} · {}", p.pack, if p.skills.is_empty() { fmt::UNKNOWN.to_owned() } else { p.skills.join(", ") }),
            cx,
        ))
        .child(ui::kv("Author", format!("{} {}", or_unknown(&p.author.kind), or_unknown(&p.author.name)), cx))
        .when(!p.base.is_empty(), |this| this.child(ui::kv("Based on", p.base.clone(), cx)))
        .when_some(p.opportunity.as_ref(), |this, o| this.child(ui::kv("From", format!("{} (seen {}×)", o.summary, o.support), cx)))
        .when(!p.review.is_empty(), |this| this.child(ui::kv("Reviewed (digest)", fmt::short_id(&p.review).to_owned(), cx)))
        .child(ui::section(format!("Changes ({})", changes.len()), cx))
        .children(changes.iter().take(20).map(|c| {
            h_flex()
                .gap_2()
                .child(ui::pill(c.change, if c.change == "removed" { Tone::Bad } else { Tone::Good }, cx))
                .child(ui::mono(c.path.clone(), cx))
        }))
        .child(h_flex().justify_end().child(next))
}

/// The review step: a person who did not write the proposal, at a terminal. The desktop opens the
/// terminal and says what to type; the fingerprint the approval binds to is printed there by FORJEN.
fn review(entity: &Entity<Hub>, hub: &Hub, p: &Proposal, cx: &App) -> impl IntoElement {
    let id = fmt::shell_word(&p.id);
    let detail = hub.lab.proposal.get(&p.id);
    let (h, pid) = (entity.clone(), p.id.clone());
    let where_ = hub.selected_project.clone().or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from)).unwrap_or_else(|| "/".into());
    v_flex()
        .gap_1()
        .items_end()
        .child(ui::status("Waiting for an independent review", Tone::Warn, cx))
        .child(ui::terminal_command(format!("forjen lab proposals {id}   # prints the evaluation fingerprint\nforjen lab review {id}"), cx))
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new(SharedString::from(format!("proposal-read-{}", p.id)), "Read again")
                        .small()
                        .ghost()
                        .loading(detail.is_some_and(Source::is_loading))
                        .on_click(move |_, _, cx| {
                            h.update(cx, |hub, cx| {
                                let caps = hub.caps.value().cloned();
                                hub.lab.refresh_proposal(&pid, caps, &mut hub.reader, cx);
                                cx.notify();
                            })
                        }),
                )
                .child(
                    Button::new(SharedString::from(format!("terminal-{}", p.id)), "Open a terminal")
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
        .child(ui::muted("FORJEN accepts the review only from a person at a terminal, and never from the proposal's author.", cx))
}

pub fn governance(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let repo_path = hub.settings.governance_repo.clone().or_else(|| hub.selected_project.clone());
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .child(ui::header("Governance", "Packs and their versions across repositories, approvals, rule changes and drift.", cx))
                .child(refresh_button("gov-read", entity, hub.lab.fleet.is_loading(), LabDoc::Fleet)),
        )
        .child(ui::section("Packs", cx))
        .child(packs(entity, hub, cx))
        .child(h_flex().justify_between().items_center().child(ui::section("Fleet", cx)).children(fleet_actions(entity, hub)))
        .children(hub.lab.fleet.value().map(|f| fleet_summary(f, cx)))
        .children(fleet_plan(entity, hub, cx))
        .child(fleet_state(hub, cx))
        .children(pack_lint(hub, cx))
        .child(ui::section("Approvals and policy of the repository", cx))
        .child(repository_policy(repo_path.as_deref(), hub, cx))
}

/// How many repositories of the fleet are as the manifest says, drifted, or could not be judged.
fn fleet_summary(f: &FleetReport, cx: &App) -> impl IntoElement {
    let s = forjen_desktop_core::governance::summary(f);
    h_flex()
        .gap_3()
        .child(ui::stat("Current", s.current.to_string(), "repositories as the manifest says", Tone::Good, cx))
        .child(ui::stat("Drift", s.drift.to_string(), "a version or rule differs", if s.drift > 0 { Tone::Warn } else { Tone::Muted }, cx))
        .child(ui::stat("Could not judge", s.unable.to_string(), "missing or unreadable", if s.unable > 0 { Tone::Bad } else { Tone::Muted }, cx))
}

/// What applying the manifest would change (its dry run), with the confirmed apply under it.
fn fleet_plan(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Option<AnyElement> {
    if matches!(hub.lab.fleet_plan, Source::Idle) {
        return None;
    }
    Some(ui::source(&hub.lab.fleet_plan, cx, |(manifest, text)| {
        // The apply is of the manifest the preview was made of, and only while it is still the one in view.
        let current = crate::state::lab::fleet_manifest(hub).as_ref() == Some(manifest);
        let plan = current.then(|| forjen_desktop_core::ops::plan_fleet_apply(manifest, text));
        let h = entity.clone();
        ui::card("lab-11", cx)
            .child(ui::card_title("What applying the manifest would change (dry run)", cx))
            .child(div().p_2().rounded(ui::radius(cx)).bg(ui::code_fill(cx)).child(ui::mono(text.clone(), cx)))
            .when_some(plan, |this, plan| {
                this.child(
                    h_flex().justify_end().child(
                        Button::new("fleet-apply", "Apply to the fleet…")
                            .small()
                            .primary()
                            .on_click(move |_, window, cx| crate::confirm::ask(&h, plan.clone(), window, cx)),
                    ),
                )
            })
            .into_any_element()
    }))
}

/// The fleet's repositories, or why there are none to show.
fn fleet_state(hub: &Hub, cx: &App) -> AnyElement {
    match (&crate::state::lab::fleet_manifest(hub), &hub.lab.fleet) {
        (None, Source::Failed(p)) => ui::problem(p, cx).into_any_element(),
        (None, _) => ui::pending(
            "No fleet manifest",
            "Choose an organization whose harness declares a fleet.toml, or name a fleet manifest in Settings, to see which packs each repository has, which are locked and what drifted.",
            cx,
        )
        .into_any_element(),
        (Some(_), source) => v_flex()
            .gap_2()
            .when(crate::state::lab::fleet_of_harness(hub), |this| {
                this.child(ui::muted(
                    "The fleet of the organization's harness, read as the organization. `forjen harness update`, at its root, brings these repositories up to date (Foundation › Harness says what it would change).",
                    cx,
                ))
            })
            .child(ui::source(source, cx, |f| fleet(f, cx).into_any_element()))
            .into_any_element(),
    }
}

/// The last pack lint, when one was read.
fn pack_lint(hub: &Hub, cx: &App) -> Option<impl IntoElement> {
    if matches!(hub.lab.lint, Source::Idle) {
        return None;
    }
    Some(v_flex().gap_3().child(ui::section("Pack lint", cx)).child(ui::source(&hub.lab.lint, cx, |l| {
        ui::card("lab-12", cx)
            .child(ui::card_title(format!("{} {}", l.pack, l.version), cx))
            .children(l.findings.iter().map(|f| {
                h_flex()
                    .gap_2()
                    .child(ui::pill(f.level.clone(), if f.level == "error" { Tone::Bad } else { Tone::Warn }, cx))
                    .child(ui::muted(format!("{} {}", f.path, f.message), cx))
            }))
            .into_any_element()
    })))
}

/// The repository's approved commands and the rule changes in its working tree.
fn repository_policy(repo_path: Option<&std::path::Path>, hub: &Hub, cx: &App) -> AnyElement {
    let empty = Repo::default();
    let repo = repo_path.and_then(|p| hub.repos.get(p)).unwrap_or(&empty);
    match repo_path {
        None => ui::muted("Choose a project (or a governance repository in Settings).", cx).into_any_element(),
        Some(path) => v_flex()
            .gap_3()
            .child(ui::mono(path.display().to_string(), cx))
            .child(ui::source(&repo.approval, cx, |a| {
                ui::card("lab-13", cx)
                    .child(ui::kv("Commands approved", if a.approved { "yes" } else { "no" }, cx))
                    .child(ui::kv("How", if a.how.is_empty() { fmt::UNKNOWN } else { &a.how }, cx))
                    .child(ui::kv("Fingerprint", fmt::short_id(&a.fingerprint).to_owned(), cx))
                    .children(a.commands.iter().map(|c| ui::mono(c.clone(), cx)))
                    .into_any_element()
            }))
            .child(ui::source(&repo.lint, cx, |r| {
                ui::card("lab-14", cx)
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
    }
}

fn fleet_actions(entity: &Entity<Hub>, hub: &Hub) -> Option<Button> {
    crate::state::lab::fleet_manifest(hub)?;
    // An organization's harness brings its repositories up to date with `forjen harness update`, at a
    // terminal: no apply is offered for it here.
    if crate::state::lab::fleet_of_harness(hub) {
        return None;
    }
    let h = entity.clone();
    Some(Button::new("fleet-preview", "Preview distribution").small().outline().loading(hub.lab.fleet_plan.is_loading()).on_click(move |_, _, cx| {
        h.update(cx, |hub, cx| {
            if let Some(manifest) = crate::state::lab::fleet_manifest(hub) {
                hub.lab.refresh_fleet_plan(&manifest, &mut hub.reader, cx);
                cx.notify();
            }
        })
    }))
}

/// The packs of this machine; the one open shows its versions, who consumes it and what a rollback
/// would bring back.
fn packs(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> AnyElement {
    ui::source(&hub.lab.packs, cx, |catalog| {
        let tabs = catalog.packs.iter().map(|p| {
            let (h, name) = (entity.clone(), p.name.clone());
            let on = hub.lab.selected_pack.as_deref() == Some(p.name.as_str());
            Button::new(SharedString::from(format!("gov-pack-{}", p.name)), format!("{} {}", p.name, p.version))
                .small()
                .map(|b| if on { b.primary() } else { b.outline() })
                .on_click(move |_, _, cx| h.update(cx, |hub, cx| hub.select_pack(name.clone(), cx)))
        });
        let open = hub.lab.selected_pack.as_ref().and_then(|name| catalog.packs.iter().find(|p| &p.name == name));
        v_flex()
            .gap_3()
            .when(catalog.packs.is_empty(), |this| this.child(ui::muted("No pack is installed on this machine (`forjen pack install`).", cx)))
            .child(h_flex().gap_2().flex_wrap().children(tabs))
            .when_some(open, |this, pack| this.child(pack_detail(entity, hub, pack, cx)))
            .into_any_element()
    })
}

fn pack_detail(entity: &Entity<Hub>, hub: &Hub, pack: &forjen_desktop_core::model::lab::PackEntry, cx: &App) -> impl IntoElement {
    let consumers = hub.lab.fleet.value().map(|f| forjen_desktop_core::governance::consumers(f, &pack.name, &pack.version));
    let history = hub.lab.pack_history.get(&pack.name);
    h_flex()
        .gap_4()
        .items_start()
        .child(v_flex().flex_1().min_w_0().gap_2().child(ui::card_title("Versions kept here", cx)).child(match history {
            None => ui::muted("Not read yet.", cx).into_any_element(),
            Some(source) => ui::source(source, cx, |h| {
                let restorable: Vec<_> = h.restorable().into_iter().map(|e| e.version.clone()).collect();
                ui::card("lab-15", cx)
                    .child(ui::kv("Installed", format!("{} · {}", h.installed.version, fmt::short_id(&h.installed.sha256)), cx))
                    .children(h.entries.iter().rev().take(15).map(|e| {
                        let (hub_e, plan) =
                            (entity.clone(), forjen_desktop_core::ops::plan_pack_rollback(&pack.name, &h.installed.version, Some(&e.version)));
                        let can = restorable.contains(&e.version) && e.sha256 != h.installed.sha256;
                        h_flex()
                            .gap_2()
                            .child(ui::pill(e.event.clone(), Tone::Muted, cx))
                            .child(ui::body_child(cx).child(e.version.clone()))
                            .child(ui::muted(format!("{} · {}", e.at, fmt::short_id(&e.sha256)), cx))
                            .child(div().flex_1())
                            .when(can, |this| {
                                this.child(
                                    Button::new(SharedString::from(format!("rollback-{}-{}", pack.name, e.version)), "Roll back to this…")
                                        .small()
                                        .outline()
                                        .on_click(move |_, window, cx| crate::confirm::ask(&hub_e, plan.clone(), window, cx)),
                                )
                            })
                    }))
                    .when(restorable.is_empty(), |this| this.child(ui::muted("No earlier version is kept whole: nothing to roll back to.", cx)))
                    .into_any_element()
            }),
        }))
        .child(
            v_flex().flex_1().min_w_0().gap_2().child(ui::card_title("Consumers in the fleet", cx)).child(match consumers {
                None => ui::muted("Name a fleet manifest in Settings to see which repositories receive this pack.", cx).into_any_element(),
                Some(list) if list.is_empty() => ui::muted("No repository of the fleet lists this pack.", cx).into_any_element(),
                Some(list) => ui::card("lab-16", cx)
                    .children(list.into_iter().map(|c| {
                        h_flex()
                            .gap_2()
                            .child(ui::body_child(cx).flex_1().child(c.repo.clone()))
                            .child(ui::muted(format!("installed {} · locked {}", or_unknown(&c.installed), or_unknown(&c.locked)), cx))
                            .child(if c.behind { ui::pill("behind", Tone::Warn, cx) } else { ui::pill(c.state.clone(), Tone::Good, cx) })
                    }))
                    .into_any_element(),
            }),
        )
}

fn fleet(f: &FleetReport, cx: &App) -> impl IntoElement {
    v_flex().gap_2().children(f.repos.iter().map(|r| {
        let tone = match r.state.as_str() {
            "current" | "ok" => Tone::Good,
            "missing" | "error" => Tone::Bad,
            _ => Tone::Warn,
        };
        ui::card("lab-17", cx)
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
