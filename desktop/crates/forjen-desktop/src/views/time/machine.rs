//! The detail of this machine's runs, whichever organization is chosen: by machine, repository, agent or
//! branch (`perf-report`), and day by day (the run history).

use forjen_desktop_core::fmt;
use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::model::lab::{Correlation, Group, LabReport, PerfReport, SessionGroup};
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Card, ControlSize, Picker, Text, ToHsla as _};

use crate::hub::Hub;
use crate::ui::{self, Tone};
use crate::views::lab::insight_row;

/// What the sessions' commands show of time and failures, as the lab found it.
pub fn insights(r: &LabReport, cx: &App) -> Option<Div> {
    let found: Vec<_> = r.insights.iter().filter(|i| !i.kind.contains("skill")).collect();
    (!found.is_empty())
        .then(|| ui::stack(cx).child(ui::section(tr("What FORJEN noticed"), cx)).children(found.into_iter().map(|i| insight_row(i, cx))))
}

/// The machine's runs per day, from the history already read: how many, how many failed, and the median
/// time. A day with too few runs is marked, not compared.
pub fn trend(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> AnyElement {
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
            trf!("Today a run usually takes {today}; on the other days, {usual}.", today = fmt::seconds(t), usual = fmt::seconds(u))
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
        return tr("Grey: too few runs to compare. Red: more than one run in five failed.").to_owned();
    }
    trn(
        unread,
        "Grey: too few runs to compare. Red: more than one run in five failed. Dashed: {n} day not in the history read, unknown.",
        "Grey: too few runs to compare. Red: more than one run in five failed. Dashed: {n} days not in the history read, unknown.",
    )
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Groups drawn in the table; the section's title says how many there are.
const GROUPS_SHOWN: usize = 12;

/// One row per group: how many runs, how they ended, how long they waited and ran (the usual run and the slow ones), and
/// their peak memory. A blank key is the runs that recorded no value for the grouping.
fn group_table(groups: &[&Group], cx: &App) -> Card {
    let p = |a: Option<f64>, b: Option<f64>| format!("{} / {}", fmt::opt_seconds(a), fmt::opt_seconds(b));
    let any_peak = groups.iter().any(|g| g.peak_rss_mb.is_some());
    let mut columns = vec![
        ui::Column::text(later("Group")),
        ui::Column::number(later("Runs"), 44.),
        ui::Column::number(later("Failed"), 112.),
        ui::Column::number(later("Wait: usual / slow"), 148.),
        ui::Column::number(later("Takes: usual / slow"), 148.),
    ];
    if any_peak {
        columns.push(ui::Column::number(later("Peak"), 52.));
    }
    let rows = groups
        .iter()
        .take(GROUPS_SHOWN)
        .map(|g| {
            let enough = forjen_desktop_core::perf::enough(g);
            let key = named(&g.key);
            let mut name = v_flex().min_w_0().child(ui::body(key, cx).truncate());
            if let Some(facts) = resource_facts(g) {
                name = name.child(ui::caption(facts, cx).truncate());
            }
            if !enough {
                name = name.child(ui::caption(tr("too few runs to say how long they take"), cx));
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

pub fn perf(entity: &Entity<Hub>, hub: &Hub, p: &PerfReport, cx: &App) -> impl IntoElement {
    use forjen_desktop_core::perf::ranked;
    let by = hub.time.by.clone().filter(|b| p.runs.contains_key(b)).or_else(|| p.runs.keys().next().cloned());
    let groups = by.as_ref().and_then(|b| p.runs.get(b)).map(|g| ranked(g, "", hub.time.rank)).unwrap_or_default();
    v_flex()
        .gap_4()
        .child(ui::muted(
            match p.machines.len() {
                0 => trf!("Machines: {list}", list = fmt::UNKNOWN),
                n => trf!(
                    "{machines}. The report gives each a code, not its name ({list}), and does not say which is which.",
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
                hub.time.by = keys.get(i).cloned();
                cx.notify();
            })
        })
}

/// Which measure the groups are ranked by.
fn ranking(entity: &Entity<Hub>, hub: &Hub) -> prism_ui::prelude::SegmentedControl {
    use forjen_desktop_core::perf::Rank;
    let h = entity.clone();
    ui::choose("perf-rank", &Rank::ALL.map(|r| (r, r.label())), hub.time.rank, move |rank, _, cx| {
        h.update(cx, |hub, cx| {
            hub.time.rank = rank;
            cx.notify();
        })
    })
}

/// Lines of each list below the table; the rest are counted.
const LINES: usize = 8;

/// What was recorded of a line, without what is nothing: zeros say nothing a person can act on.
fn recorded(facts: impl IntoIterator<Item = (u32, String)>) -> String {
    let said: Vec<String> = facts.into_iter().filter(|(n, _)| *n > 0).map(|(_, said)| said).collect();
    if said.is_empty() { tr("nothing recorded").to_owned() } else { said.join(" · ") }
}

/// How many lines of a list are not shown, when some are not.
fn rest(all: usize, cx: &App) -> Option<Div> {
    all.checked_sub(LINES).filter(|n| *n > 0).map(|n| ui::caption(trf!("{n} more not shown.", n = n), cx))
}

/// A group's name, or that none was recorded.
fn named(key: &str) -> String {
    if key.is_empty() { tr("no value recorded").to_owned() } else { key.to_owned() }
}

/// Repositories and branches seen across supervised runs, agent sessions, REIN and CI.
fn correlated(p: &PerfReport, cx: &App) -> Option<impl IntoElement> {
    if p.correlated.is_empty() {
        return None;
    }
    let line = |c: &Correlation| {
        recorded([
            (c.runs, trn(c.runs as usize, "{n} run", "{n} runs")),
            (c.failed, trf!("{n} failed", n = c.failed)),
            (c.reused, trf!("{n} reused, which saved {time}", n = c.reused, time = fmt::opt_seconds(c.reused_seconds_saved))),
            (c.ci_runs, trf!("{n} in CI, {failed} of them failed", n = c.ci_runs, failed = c.ci_failed)),
            (c.rein_runs, trf!("{n} of REIN", n = c.rein_runs)),
            (c.sessions, trn(c.sessions as usize, "{n} agent session", "{n} agent sessions")),
            (c.rein_sessions, trn(c.rein_sessions as usize, "{n} session of REIN", "{n} sessions of REIN")),
            (c.rebases, trn(c.rebases as usize, "{n} rebase", "{n} rebases")),
            (c.worktrees, trn(c.worktrees as usize, "{n} worktree", "{n} worktrees")),
        ])
    };
    let lines = p.correlated.iter().take(LINES).map(|c| {
        let label = if c.branch.is_empty() { c.repo.clone() } else { format!("{} · {}", c.repo, c.branch) };
        ui::kv(label, line(c), cx)
    });
    Some(
        v_flex()
            .gap_3()
            .child(ui::section(tr("Across agents, REIN and CI"), cx))
            .child(ui::card("lab-4", cx).children(lines).children(rest(p.correlated.len(), cx))),
    )
}

fn sessions<'a>(p: &'a PerfReport, cx: &'a App) -> impl Iterator<Item = Card> + 'a {
    let line = |g: &SessionGroup| {
        recorded([
            (
                g.sessions,
                trf!("{sessions}, {time}", sessions = trn(g.sessions as usize, "{n} session", "{n} sessions"), time = fmt::seconds(g.seconds)),
            ),
            (g.verifications, trn(g.verifications as usize, "{n} verification", "{n} verifications")),
            (g.rebases, trn(g.rebases as usize, "{n} rebase", "{n} rebases")),
            (g.oom, trf!("{n} out of memory", n = g.oom)),
        ])
    };
    p.sessions.iter().map(move |(by, groups)| {
        ui::card(SharedString::from(format!("sessions-{by}")), cx)
            .child(ui::card_title(trf!("Sessions by {by}", by = by), cx))
            .children(groups.iter().take(LINES).map(|g| ui::kv(named(&g.key), line(g), cx)))
            .children(rest(groups.len(), cx))
    })
}

fn critical_paths(p: &PerfReport, cx: &App) -> Option<impl IntoElement> {
    if p.critical.is_empty() {
        return None;
    }
    Some(v_flex().gap_3().child(ui::section(tr("The longest runs, step by step"), cx)).children(p.critical.iter().take(5).map(|c| {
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
                        "→ {step} · waited {queue} · ran {run}",
                        step = s.label,
                        queue = fmt::seconds(s.queue_seconds),
                        run = fmt::seconds(s.run_seconds)
                    ),
                    cx,
                )
            }))
    })))
}
