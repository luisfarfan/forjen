//! The screens of the improvement lab (FORJEN 0.4.0): Skills, Governance, Performance and Skill
//! Evolution. The desktop shows what the lab measured and what it only associated; reviewing and
//! publishing a proposal stays with a person at a terminal, so nothing here approves itself.

use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::lab::{Basis, ExperimentResult, Group, Insight, NextStep, PerfReport, Proposal};
use forjen_desktop_core::request::Org;
use forjen_desktop_core::source::Source;
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Card, ControlSize, IconButton, IconName, Picker, Text, ToHsla as _};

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

pub fn performance(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let h_pick = entity.clone();
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .child(ui::lead(tr("Where does each check's time go: waiting in the queue or running?"), cx))
                .child(refresh_button("perf-read", entity, hub.lab.perf.is_loading(), LabDoc::Perf)),
        )
        .children(lab_missing(hub, tr("The performance lab"), cx))
        .child(ui::section(tr("By day on this machine, up to 14 days, from the history read"), cx))
        .child(trend(entity, hub, cx))
        .child(ui::source(&hub.lab.perf, cx, |p| perf(entity, hub, p, cx).into_any_element()))
        .when_some(hub.lab.report.value(), |this, r| {
            let measured: Vec<_> = r.insights.iter().filter(|i| !i.kind.contains("skill")).collect();
            this.when(!measured.is_empty(), |this| this.child(ui::section(tr("Bottlenecks"), cx)).children(measured.into_iter().map(|i| insight_row(i, cx))))
        })
        .child(
            h_flex().justify_between().items_center().child(ui::section(tr("Controlled experiments"), cx)).child(
                Button::new("experiment-pick", tr("Compare an experiment…"))
                    .small()
                    .outline()
                    .icon(IconName::FolderOpen)
                    .on_click(move |_, _, cx| h_pick.update(cx, |_, cx| crate::state::lab::Lab::pick_experiment(cx))),
            ),
        )
        .child(ui::muted(
            tr("An experiment is written down before the change (TOML: what is compared, the metric, the periods). FORJEN keeps no list of them: the ones compared in this session are shown here."),
            cx,
        ))
        .children(hub.lab.experiments.iter().map(|(file, source)| experiment(entity, file, source, cx)))
}

/// The machine's runs per day, from the history already read: how many, how many failed, and the median
/// time. A day with too few runs is marked, not compared.
fn trend(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> AnyElement {
    let Some(h) = hub.histories.get(&forjen_desktop_core::request::Machine::Local).filter(|h| h.load.value().is_some()) else {
        return ui::muted(tr("The local history is not read yet."), cx).into_any_element();
    };
    let days = forjen_desktop_core::perf::daily(h.history.runs(), 14, now(), h.complete);
    // Not one whole day read: fourteen empty bars would say nothing. Say what the read covers, and offer
    // to read further back (the same pages as Runs › Load older).
    if days.iter().all(|d| !d.read) {
        let hours = h.history.runs().last().map_or(0.0, |r| (now() - r.requested) / 3_600.0);
        let hub_entity = entity.clone();
        return ui::card("lab-2", cx)
            .child(ui::muted(
                trf!(
                    "The history read holds the last {n} runs, {hours} h: not one whole day, so no day is drawn or compared.",
                    n = h.history.len(),
                    hours = format!("{hours:.0}")
                ),
                cx,
            ))
            .child(h_flex().child(Button::new("perf-older", tr("Read further back")).small().outline().loading(h.paging).on_click(
                move |_, _, cx| {
                    hub_entity.update(cx, |hub, cx| hub.histories.load_more(&forjen_desktop_core::request::Machine::Local, &mut hub.reader, cx))
                },
            )))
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
            .child(ui::caption("", cx).text_color(caption).child(if d.ago == 0 { tr("today").to_owned() } else { format!("-{}d", d.ago) }))
    });
    let today = days.first().cloned().unwrap_or_default();
    let others: Vec<_> = days.iter().skip(1).filter(|d| d.enough()).filter_map(|d| d.median_run).collect();
    let usual = if others.is_empty() { None } else { Some(others.iter().sum::<f64>() / others.len() as f64) };
    let unread = days.iter().filter(|d| !d.read).count();
    let compare = match (today.enough(), today.median_run, usual) {
        _ if !today.read => trf!(
            "The history read ({n} runs) ends inside the last 24 hours: no day is whole, nothing is compared. Runs › Load older reads further back.",
            n = h.history.len()
        ),
        (false, _, _) => trf!("Today: {n} runs, too few to compare (fewer than {min}).", n = today.runs, min = forjen_desktop_core::perf::MIN_RUNS),
        (true, Some(t), Some(u)) => {
            trf!("Today's median run {today} against {usual} on the other days.", today = fmt::seconds(t), usual = fmt::seconds(u))
        }
        _ => tr("Not enough days with runs to compare.").to_owned(),
    };
    ui::card("lab-2", cx)
        .child(h_flex().gap_1().items_end().children(bars))
        .child(ui::muted(compare, cx))
        .child(ui::muted(legend(unread), cx))
        .into_any_element()
}

/// What the bars' colours mean, and how many days the history read does not cover.
fn legend(unread: usize) -> String {
    if unread == 0 {
        return tr("Grey: fewer runs than a percentile needs. Red: more than one run in five failed.").to_owned();
    }
    trn(
        unread,
        "Grey: fewer runs than a percentile needs. Red: more than one run in five failed. Dashed: {n} day not in the history read, unknown.",
        "Grey: fewer runs than a percentile needs. Red: more than one run in five failed. Dashed: {n} days not in the history read, unknown.",
    )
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
        ui::Column::text(later("Group")),
        ui::Column::number(later("Runs"), 44.),
        ui::Column::number(later("Failed"), 112.),
        ui::Column::number(later("Queue p50 / p95"), 104.),
        ui::Column::number(later("Run p50 / p95"), 112.),
    ];
    if any_peak {
        columns.push(ui::Column::number(later("Peak"), 52.));
    }
    let rows = groups
        .iter()
        .take(GROUPS_SHOWN)
        .map(|g| {
            let enough = forjen_desktop_core::perf::enough(g);
            let key = if g.key.is_empty() { tr("no value recorded").to_owned() } else { g.key.clone() };
            let mut name = v_flex().min_w_0().child(ui::body(key, cx).truncate());
            if let Some(facts) = resource_facts(g) {
                name = name.child(ui::caption(facts, cx).truncate());
            }
            if !enough {
                name = name.child(ui::caption(tr("too few runs for a percentile"), cx));
            }
            let failed = format!(
                "{}{}",
                g.failed,
                if g.oom + g.timed_out > 0 {
                    {
                        // Only the kinds that happened: "3 · 2 timed out", never "0 oom".
                        let kinds: Vec<String> = [(g.oom, tr("out of memory")), (g.timed_out, tr("timed out"))]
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
                ui::body(g.runs.to_string(), cx).into_any_element(),
                Text::body(failed).tone(tone.ink()).into_any_element(),
                ui::body(p(g.queue_p50, g.queue_p95), cx).into_any_element(),
                ui::body(p(g.run_p50, g.run_p95), cx).into_any_element(),
            ];
            if any_peak {
                row.push(ui::body(fmt::opt_megabytes(g.peak_rss_mb), cx).into_any_element());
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
        count(tr("temporary dirs"), g.temp_dirs),
        size(tr("disk"), g.resource_disk_mb),
        size("tmpfs", g.resource_tmpfs_mb),
        count(tr("cleaned"), g.cleaned),
        count(tr("cleanup pending"), g.cleanup_pending),
        count(tr("resources pending"), g.resources_pending),
        g.reused_seconds_saved.filter(|s| *s > 0.0).map(|s| trf!("reuse saved {time}", time = fmt::seconds(s))),
        size(tr("host disk free (min)"), g.min_host_disk_free_mb),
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
                0 => trf!("Machines: {list}", list = fmt::UNKNOWN),
                n => trf!(
                    "{machines}, named by the lab as digests of their names ({list}): the report does not say which is which.",
                    machines = trn(n, "{n} machine", "{n} machines"),
                    list = p.machines.join(", ")
                ),
            },
            cx,
        ))
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .items_end()
                .child(v_flex().flex_1().child(ui::section(tr("Runs"), cx)).child(ui::caption(
                    match groups.len() {
                        n if n > GROUPS_SHOWN => {
                            trf!("The first {shown} of {n}. Failures in red above 1 in 5 runs.", shown = GROUPS_SHOWN, n = n)
                        }
                        _ => tr("Failures in red above 1 in 5 runs.").to_owned(),
                    },
                    cx,
                )))
                .child(grouping(entity, p, by.as_deref()))
                .child(ranking(entity, hub)),
        )
        .child(if groups.is_empty() {
            ui::muted(tr("No runs in the period."), cx).into_any_element()
        } else {
            group_table(&groups, cx).into_any_element()
        })
        .children(correlated(p, cx))
        .children(sessions(p, cx))
        .children(critical_paths(p, cx))
}

/// Which grouping of the report is shown (by machine, repository, requester…).
fn grouping(entity: &Entity<Hub>, p: &PerfReport, by: Option<&str>) -> Picker {
    let (h, keys) = (entity.clone(), p.runs.keys().cloned().collect::<Vec<_>>());
    Picker::new("perf-by", tr("By"))
        .size(ControlSize::Small)
        .options(keys.clone())
        .selected(keys.iter().position(|k| by == Some(k.as_str())))
        .on_select(move |i, _, cx| {
            h.update(cx, |hub, cx| {
                hub.perf_by = keys.get(i).cloned();
                cx.notify();
            })
        })
}

/// Which measure the groups are ranked by.
fn ranking(entity: &Entity<Hub>, hub: &Hub) -> prism_ui::prelude::SegmentedControl {
    use forjen_desktop_core::perf::Rank;
    let h = entity.clone();
    ui::choose("perf-rank", &Rank::ALL.map(|r| (r, r.label())), hub.perf_rank, move |rank, _, cx| {
        h.update(cx, |hub, cx| {
            hub.perf_rank = rank;
            cx.notify();
        })
    })
}

/// Repositories and branches seen across supervised runs, agent sessions, REIN and CI.
fn correlated(p: &PerfReport, cx: &App) -> Option<impl IntoElement> {
    if p.correlated.is_empty() {
        return None;
    }
    Some(v_flex().gap_3().child(ui::section(tr("Across agents, REIN and CI"), cx)).child(ui::card("lab-4", cx).children(p.correlated.iter().take(20).map(|c| {
                ui::kv(
                    format!("{} · {}", c.repo, if c.branch.is_empty() { fmt::UNKNOWN } else { &c.branch }),
                    trf!(
                        "{runs} runs ({failed} failed, {reused} reused, saved {saved}) · {sessions} sessions ({time}) · {rebases} rebases · REIN {rein_runs} runs / {rein_sessions} sessions · CI {ci_runs} runs ({ci_failed} failed) · {worktrees}",
                        runs = c.runs,
                        failed = c.failed,
                        reused = c.reused,
                        saved = fmt::opt_seconds(c.reused_seconds_saved),
                        sessions = c.sessions,
                        time = fmt::opt_seconds(c.session_seconds),
                        rebases = c.rebases,
                        rein_runs = c.rein_runs,
                        rein_sessions = c.rein_sessions,
                        ci_runs = c.ci_runs,
                        ci_failed = c.ci_failed,
                        worktrees = trn(c.worktrees as usize, "{n} worktree", "{n} worktrees")
                    ),
                    cx,
                )
            }))))
}

fn sessions<'a>(p: &'a PerfReport, cx: &'a App) -> impl Iterator<Item = Card> + 'a {
    p.sessions.iter().map(|(by, groups)| {
        ui::card(SharedString::from(format!("sessions-{by}")), cx).child(ui::card_title(trf!("Sessions by {by}", by = by), cx)).children(
            groups.iter().take(15).map(|g| {
                ui::kv(
                    g.key.clone(),
                    trf!(
                        "{sessions} sessions · {time} · {verifications} verifications · {rebases} rebases ({rebase_time}) · {oom} out of memory",
                        sessions = g.sessions,
                        time = fmt::seconds(g.seconds),
                        verifications = g.verifications,
                        rebases = g.rebases,
                        rebase_time = fmt::seconds(g.rebase_seconds),
                        oom = g.oom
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
    Some(v_flex().gap_3().child(ui::section(tr("Critical paths"), cx)).children(p.critical.iter().take(5).map(|c| {
        ui::card("lab-6", cx)
            .gap_1()
            .child(ui::kv(
                c.label.clone(),
                trf!("{total} total · {waiting} waiting", total = fmt::seconds(c.seconds), waiting = fmt::seconds(c.queued)),
                cx,
            ))
            .children(c.steps.iter().map(|s| {
                ui::muted(
                    trf!(
                        "→ {step} · queue {queue} · run {run}",
                        step = s.label,
                        queue = fmt::seconds(s.queue_seconds),
                        run = fmt::seconds(s.run_seconds)
                    ),
                    cx,
                )
            }))
    })))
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
