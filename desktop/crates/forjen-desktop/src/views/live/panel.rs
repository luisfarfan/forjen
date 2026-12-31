//! The story of one change: each step, what is on record of it and where to read more.

use forjen_contract::live::{LiveFlow, LiveKind, LiveNode, LiveState};
use forjen_desktop_core::i18n::{tr, trn};
use forjen_desktop_core::live::board::{self, Part, STEPS, Step, Work};
use forjen_desktop_core::live::state_name;
use forjen_desktop_core::trf;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, IconButton, IconName, Text, TextRole, ToHsla as _};

use super::{LiveView, ago, goes, node, track};
use crate::ui::{self, Tone};

/// Commits and checks told before the rest is counted.
const ROWS: usize = 6;

pub fn render(work: &Work, part: &Part, flow: &LiveFlow, cx: &Context<LiveView>) -> AnyElement {
    let spacing = cx.prism().tokens().spacing;
    let one = node(flow, &part.id);
    let of = |ids: &[String]| ids.iter().filter_map(|id| node(flow, id)).collect::<Vec<_>>();
    let stories = [
        code(one, cx),
        checks(&of(&part.checks), one, cx),
        proposed(&of(&part.proposed), cx),
        reached(&of(&part.merged), cx),
        reached(&of(&part.released), cx),
    ];
    v_flex()
        .gap(px(spacing.md))
        .child(
            h_flex()
                .items_start()
                .gap(px(spacing.sm))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(spacing.xxs))
                        .child(Text::new(work.title.clone()).role(TextRole::Title2))
                        .child(ui::muted(if work.parts.is_empty() { work.needs.clone() } else { work.who.clone() }, cx)),
                )
                .child(
                    IconButton::new("live-close", IconName::X, tr("Close"))
                        .shortcut("esc")
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.select(None, cx))),
                ),
        )
        .when(work.parts.len() > 1, |this| {
            this.child(h_flex().flex_wrap().gap(px(spacing.xxs)).children(work.parts.iter().enumerate().map(|(i, p)| {
                let id = p.id.clone();
                let same = work.parts.iter().filter(|o| o.repo == p.repo).count() > 1;
                let name = if same { format!("{} {}", p.repo, p.branch) } else { p.repo.clone() };
                Button::new(("live-part", i), name)
                    .small()
                    .ghost()
                    .selected(p.id == part.id)
                    .on_click(cx.listener(move |this, _, _, cx| this.select(Some(id.clone()), cx)))
            })))
        })
        .child(v_flex().child(ui::strong(part.says.clone(), cx)).child(ui::mono_muted(format!("{} {}", part.repo, part.branch), cx)))
        .child(v_flex().children(stories.into_iter().enumerate().map(|(i, story)| step(i, part.steps[i], story, cx))))
        .children(
            one.and_then(|n| n.facts.get("path"))
                .map(|path| v_flex().gap(px(spacing.xxs)).child(ui::caption(tr("Where it is"), cx)).child(ui::mono_muted(path.clone(), cx))),
        )
        .into_any_element()
}

/// A step with its mark, the line to the next one and what is known of it.
fn step(i: usize, state: Step, story: Vec<AnyElement>, cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    let last = i + 1 == STEPS.len();
    let line = div().w(px(2.)).flex_1().bg(cx.prism().colors().separator.hsla());
    let empty = story.is_empty();
    h_flex()
        .items_stretch()
        .gap(px(spacing.md))
        .child(v_flex().items_center().flex_shrink_0().child(track::mark(state, cx)).when(!last, |rail| rail.child(line)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(spacing.xxs))
                .pb(px(spacing.lg))
                .child(ui::strong(tr(STEPS[i]), cx))
                .children(story)
                .when(empty, |this| this.child(ui::muted(tr("Nothing on record yet."), cx))),
        )
}

fn code(tree: Option<&LiveNode>, cx: &App) -> Vec<AnyElement> {
    let Some(tree) = tree else { return vec![] };
    let mut out = Vec::new();
    if board::uncounted(tree) {
        out.push(ui::muted(tr("Counting files not committed"), cx).into_any_element());
    }
    let dirty: usize = tree.facts.get("uncommitted").and_then(|n| n.parse().ok()).unwrap_or(0);
    if dirty > 0 {
        out.push(ui::muted(trn(dirty, "{n} file not committed", "{n} files not committed"), cx).into_any_element());
    }
    if let Some(last) = tree.commits.first() {
        out.push(
            ui::muted(trf!("{commits}, the last {ago}", commits = trn(tree.commits.len(), "{n} commit", "{n} commits"), ago = ago(last.at)), cx)
                .into_any_element(),
        );
    }
    out.extend(tree.commits.iter().take(ROWS).map(|c| ui::body(c.subject.clone(), cx).into_any_element()));
    if tree.commits.len() > ROWS {
        out.push(ui::caption(trf!("and {n} earlier", n = tree.commits.len() - ROWS), cx).into_any_element());
    }
    out
}

fn tone(state: LiveState) -> Tone {
    match state {
        LiveState::Failed | LiveState::Blocked => Tone::Bad,
        LiveState::Active | LiveState::Waiting => Tone::Info,
        _ => Tone::Muted,
    }
}

fn checks(all: &[&LiveNode], tree: Option<&LiveNode>, cx: &App) -> Vec<AnyElement> {
    let here = tree.map_or("", |t| t.commit.as_str());
    let rows = all.iter().take(ROWS).enumerate().map(|(i, c)| {
        let old = !here.is_empty() && !c.commit.is_empty() && c.commit != here;
        let when = c.at.map_or_else(String::new, ago);
        let when = if old { trf!("{when}, on an earlier commit", when = when) } else { when };
        v_flex()
            .pb(px(cx.prism().tokens().spacing.xs))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(ui::body(board::check_name(&c.label), cx).flex_1().min_w_0())
                    .child(div().flex_shrink_0().child(ui::pill(state_name(c.state), if old { Tone::Muted } else { tone(c.state) }, cx))),
            )
            .child(h_flex().items_center().justify_between().child(ui::caption(when, cx)).children(goes(("live-check", i), c).map(Button::ghost)))
            .into_any_element()
    });
    let mut out: Vec<AnyElement> = rows.collect();
    if all.len() > ROWS {
        out.push(ui::caption(trf!("and {n} more", n = all.len() - ROWS), cx).into_any_element());
    }
    out
}

fn proposed(all: &[&LiveNode], cx: &App) -> Vec<AnyElement> {
    let row = |(i, one): (usize, &&LiveNode)| {
        let what = if one.kind == LiveKind::Pull {
            trf!("Pull request {name}", name = one.label)
        } else {
            trf!("Branch {name} offered to be merged", name = one.label)
        };
        v_flex()
            .items_start()
            .child(ui::body(what, cx))
            .child(ui::muted(one.why.clone(), cx))
            .children(goes(("live-proposed", i), one).map(Button::ghost))
            .into_any_element()
    };
    all.iter().enumerate().map(row).collect()
}

/// The branches or places that have it.
fn reached(all: &[&LiveNode], cx: &App) -> Vec<AnyElement> {
    all.iter().map(|one| ui::body(trf!("In {place}", place = one.label), cx).into_any_element()).collect()
}
