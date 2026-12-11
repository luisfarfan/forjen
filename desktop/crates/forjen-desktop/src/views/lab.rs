//! The screens of the improvement lab (FORJEN 0.4.0): Skills, Governance, Performance and Skill
//! Evolution. The desktop shows what the lab measured and what it only associated; reviewing and
//! publishing a proposal stays with a person at a terminal, so nothing here approves itself.

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::{Basis, ExperimentResult, Group, Insight, PerfReport, Proposal};
use forjen_desktop_core::source::Source;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Card, ControlSize, IconButton, IconName, Text, ToHsla as _};

use crate::hub::{Hub, LabDoc};
use crate::ui::{self, Tone};
use crate::views::packs::or_unknown;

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
                    "Performance",
                    "Where does each check's time go: waiting in the queue or running? Group and rank it as you need. Percentiles count measured runs only.",
                    cx,
                ))
                .child(refresh_button("perf-read", entity, hub.lab.perf.is_loading(), LabDoc::Perf)),
        )
        .children(lab_missing(hub, "The performance lab", cx))
        .child(ui::section("By day on this machine, up to 14 days, from the history read", cx))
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

/// Groups drawn in the table; the section's title says how many there are.
const GROUPS_SHOWN: usize = 25;

/// One row per group: how many runs, how they ended, how long they waited and ran (p50 and p95), and
/// their peak memory. A blank key is the runs that recorded no value for the grouping.
fn group_table(groups: &[&Group], cx: &App) -> Card {
    let p = |a: Option<f64>, b: Option<f64>| format!("{} / {}", fmt::opt_seconds(a), fmt::opt_seconds(b));
    let any_peak = groups.iter().any(|g| g.peak_rss_mb.is_some());
    let mut columns = vec![
        ui::Column::text("Group"),
        ui::Column::number("Runs", 56.),
        ui::Column::number("Failed", 150.),
        ui::Column::number("Queue p50 / p95", 130.),
        ui::Column::number("Run p50 / p95", 130.),
    ];
    if any_peak {
        columns.push(ui::Column::number("Peak", 80.));
    }
    let rows = groups
        .iter()
        .take(GROUPS_SHOWN)
        .map(|g| {
            let enough = forjen_desktop_core::perf::enough(g);
            let key = if g.key.is_empty() { "no value recorded".to_owned() } else { g.key.clone() };
            let mut name = v_flex().min_w_0().child(ui::body_child(cx).truncate().child(key));
            if let Some(facts) = resource_facts(g) {
                name = name.child(ui::caption(facts, cx).truncate());
            }
            if !enough {
                name = name.child(ui::caption("too few runs for a percentile", cx));
            }
            let failed = format!(
                "{}{}",
                g.failed,
                if g.oom + g.timed_out > 0 {
                    {
                        // Only the kinds that happened: "3 · 2 timed out", never "0 oom".
                        let kinds: Vec<String> = [(g.oom, "out of memory"), (g.timed_out, "timed out")]
                            .iter()
                            .filter(|(n, _)| *n > 0)
                            .map(|(n, w)| format!("{n} {w}"))
                            .collect();
                        format!(" · {}", kinds.join(", "))
                    }
                } else {
                    String::new()
                }
            );
            let tone = if g.runs > 0 && g.failed * 5 > g.runs { Tone::Bad } else { Tone::Muted };
            let mut row = vec![
                name.into_any_element(),
                ui::body_child(cx).child(g.runs.to_string()).into_any_element(),
                Text::body(failed).tone(tone.ink()).into_any_element(),
                ui::body_child(cx).child(p(g.queue_p50, g.queue_p95)).into_any_element(),
                ui::body_child(cx).child(p(g.run_p50, g.run_p95)).into_any_element(),
            ];
            if any_peak {
                row.push(ui::body_child(cx).child(fmt::opt_megabytes(g.peak_rss_mb)).into_any_element());
            }
            row
        })
        .collect();
    ui::table("perf-groups", &columns, rows, cx)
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
        .child(ui::section(
            match groups.len() {
                n if n > GROUPS_SHOWN => {
                    format!("Runs by {} · the first {GROUPS_SHOWN} of {n} · failures in red above 1 in 5 runs", by.clone().unwrap_or_default())
                }
                n => format!("Runs by {} · {n} · failures in red above 1 in 5 runs", by.clone().unwrap_or_default()),
            },
            cx,
        ))
        .child(if groups.is_empty() {
            ui::muted("No runs in the period.", cx).into_any_element()
        } else {
            group_table(&groups, cx).into_any_element()
        })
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
                .gap_4()
                .child(
                    ui::header(
                        "Skill proposals",
                        "Which changes to the agents' skills are proposed, and are they better? Each is drafted, tested against past sessions, reviewed by someone who did not write it, then published.",
                        cx,
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(refresh_button("proposals-read", entity, hub.lab.proposals.is_loading(), LabDoc::Proposals)),
        )
        .children(lab_missing(hub, "Skill proposals", cx))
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
