//! What is known of the thing selected and why: its state and the reason, the identifiers, each relation
//! with the identifier that makes it, and where to read more. With nothing selected: what just changed,
//! where this comes from and what it cannot say.

use forjen_contract::live::{LiveCertified, LiveFlow, LiveKind, LiveNode, LiveRelation};
use forjen_desktop_core::fmt;
use forjen_desktop_core::live::{kind_name, state_name};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Text};

use super::{Drawn, LiveView, lists, node, tone};
use crate::actions::OpenRun;
use crate::hub::Hub;
use crate::ui::{self, Tone};

const CHANGES: usize = 12;
const ROWS: usize = 60;

pub fn render(view: &LiveView, drawn: &Drawn, hub: &Hub, cx: &Context<LiveView>) -> AnyElement {
    let spacing = cx.prism().tokens().spacing;
    let body = v_flex().p(px(spacing.lg)).gap(px(spacing.md));
    let selected = view.selected.as_deref();
    if let Some(one) = selected.and_then(|id| node(&drawn.flow, id)) {
        return thing(body, one, &drawn.flow, cx).into_any_element();
    }
    let group = selected.and_then(|id| drawn.scene.items.iter().find(|i| i.id == id));
    match group {
        Some(group) => {
            let members = group.members.iter().filter_map(|id| node(&drawn.flow, id));
            let id = group.id.clone();
            body.child(Text::headline(group.label.clone()))
                .child(ui::muted(group.detail.clone(), cx))
                .child(Button::new("live-open-group", "Show each").small().outline().on_click(cx.listener(move |this, _, _, cx| this.enter(&id, cx))))
                .children(members.take(ROWS).enumerate().map(|(i, n)| link(("live-member", i), n, n.why.clone(), cx)))
                .when(group.members.len() > ROWS, |b| b.child(ui::caption(format!("and {} more", group.members.len() - ROWS), cx)))
                .into_any_element()
        }
        None => whole(body, drawn, hub, cx).into_any_element(),
    }
}

/// A thing one can go to, with a line that says what it has to do with this.
fn link(id: impl Into<ElementId>, to: &LiveNode, why: String, cx: &Context<LiveView>) -> Stateful<Div> {
    let t = cx.prism().tokens();
    let target = to.id.clone();
    v_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(format!("{} {}, {}: {why}", kind_name(to.kind).0, to.label, state_name(to.state)))
        .px(px(t.spacing.xs))
        .py(px(t.spacing.xxs))
        .rounded(ui::radius(cx))
        .cursor_pointer()
        .hover(|s| s.bg(ui::hover_fill(cx)))
        .on_click(cx.listener(move |this, _, _, cx| this.select(Some(target.clone()), cx)))
        .child(ui::h_row(cx).child(ui::body(to.label.clone(), cx).flex_1().min_w_0().truncate()).child(ui::status(
            state_name(to.state),
            tone(to.state),
            cx,
        )))
        .child(ui::caption(why, cx))
}

fn thing(body: Div, one: &LiveNode, flow: &LiveFlow, cx: &Context<LiveView>) -> Div {
    let short = |commit: &str| commit.get(..12).unwrap_or(commit).to_string();
    let kind = kind_name(one.kind).0;
    let place = if one.repo.is_empty() { kind.to_string() } else { format!("{kind} · {}", one.repo) };
    let enters = matches!(one.kind, LiveKind::Session | LiveKind::Change);
    let (id, url) = (one.id.clone(), one.url.clone());
    let run = (one.source == "ledger").then(|| one.evidence.clone());
    body.child(v_flex().child(ui::caption(place, cx)).child(Text::headline(one.label.clone())))
        .child(ui::h_row(cx).child(ui::status(state_name(one.state), tone(one.state), cx)).children(certified(one, cx)))
        .child(ui::muted(one.why.clone(), cx))
        .child(
            ui::h_row(cx)
                .flex_wrap()
                .when(enters, |b| {
                    b.child(
                        Button::new("live-follow-one", "Show its work")
                            .small()
                            .primary()
                            .on_click(cx.listener(move |this, _, _, cx| this.enter(&id, cx))),
                    )
                })
                .when(url.starts_with("https://"), |b| {
                    b.child(Button::new("live-source", "Open where it is").small().outline().on_click(move |_, _, cx| cx.open_url(&url)))
                })
                .when_some(run, |b, run| {
                    b.child(Button::new("live-run", "Open the run").small().outline().on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(OpenRun { machine: "local".into(), id: run.clone() }), cx);
                    }))
                }),
        )
        .child(
            v_flex()
                .child(ui::section("Evidence", cx))
                .child(ui::kv("Source", one.source.clone(), cx))
                .when_some(one.at, |b, at| b.child(ui::kv("Last record", lists::ago(at), cx)))
                .when_some(one.started, |b, at| b.child(ui::kv("Began", lists::ago(at), cx)))
                .when(!one.commit.is_empty(), |b| b.child(ui::kv("Commit", short(&one.commit), cx)))
                .children(one.facts.iter().map(|(name, value)| fact(name, value, cx)))
                .child(ui::mono_muted(one.evidence.clone(), cx)),
        )
        .when(!one.commits.is_empty(), |b| {
            let made = one.commits.iter().map(|c| ui::kv(short(&c.commit), format!("{} · {}", c.subject, lists::ago(c.at)), cx));
            b.child(v_flex().child(ui::section(format!("{} commits made here", one.commits.len()), cx)).children(made))
        })
        .child(relations(one, flow, cx))
}

fn fact(name: &str, value: &str, cx: &App) -> Div {
    let said = match name {
        "asked at" => value.parse().map_or_else(|_| value.to_string(), lists::ago),
        "started from" | "merged as" | "rollback of" => value.get(..12).unwrap_or(value).to_string(),
        _ => value.to_string(),
    };
    ui::kv(name.to_string(), said, cx)
}

fn certified(one: &LiveNode, cx: &App) -> Option<prism_ui::prelude::Badge> {
    let (text, tone) = match one.certified? {
        LiveCertified::Exact => ("certified: this exact tree", Tone::Good),
        LiveCertified::Outdated => ("certified before its last changes", Tone::Warn),
        LiveCertified::None => ("no certification here", Tone::Muted),
    };
    Some(ui::pill(text, tone, cx))
}

/// Each relation in words, from this thing's side.
fn says(relation: LiveRelation, outwards: bool) -> &'static str {
    match (relation, outwards) {
        (LiveRelation::Started, true) => "started",
        (LiveRelation::Started, false) => "started by",
        (LiveRelation::WorksIn, true) => "works in",
        (LiveRelation::WorksIn, false) => "worked on by",
        (LiveRelation::Offered, true) => "offered as",
        (LiveRelation::Offered, false) => "offers",
        (LiveRelation::Verified, true) => "verified by",
        (LiveRelation::Verified, false) => "verified",
        (LiveRelation::Integrated, true) => "integrated in",
        (LiveRelation::Integrated, false) => "holds",
        (LiveRelation::Delivered, true) => "delivered to",
        (LiveRelation::Delivered, false) => "delivered from",
    }
}

fn relations(one: &LiveNode, flow: &LiveFlow, cx: &Context<LiveView>) -> Div {
    let of = flow.edges.iter().filter_map(|e| {
        let (outwards, other) = match () {
            () if e.from == one.id => (true, &e.to),
            () if e.to == one.id => (false, &e.from),
            () => return None,
        };
        Some((e, outwards, node(flow, other)?))
    });
    let all: Vec<_> = of.collect();
    let count = all.len();
    let rows = all.into_iter().take(ROWS).enumerate().map(|(i, (edge, outwards, other))| {
        let what = format!("{} {} · {} ({})", says(edge.relation, outwards), kind_name(other.kind).0, edge.basis, edge.source);
        link(("live-relation", i), other, what, cx)
    });
    v_flex()
        .child(ui::section("Relations", cx))
        .when(count == 0, |b| b.child(ui::muted("None: no record here carries an identifier of it.", cx)))
        .children(rows)
        .when(count > ROWS, |b| b.child(ui::caption(format!("and {} more", count - ROWS), cx)))
}

fn whole(body: Div, drawn: &Drawn, hub: &Hub, cx: &Context<LiveView>) -> Div {
    let flow = &drawn.flow;
    let changes = hub.live.changes.iter().take(CHANGES).enumerate().filter_map(|(i, c)| {
        let said = match (c.before, c.commits) {
            (_, n) if n > 0 => fmt::counted(n, "new commit"),
            (None, _) => format!("appeared, {}", state_name(c.now)),
            (Some(before), _) => format!("{} → {}", state_name(before), state_name(c.now)),
        };
        Some(link(("live-change", i), node(flow, &c.id)?, format!("{} · {said} · {}", kind_name(c.kind).0, lists::ago(c.at)), cx))
    });
    let quiet = &drawn.scene.quiet;
    body.child(
        v_flex()
            .child(ui::section("Just changed", cx))
            .when(hub.live.changes.is_empty(), |b| b.child(ui::muted("Nothing since this screen was opened.", cx)))
            .children(changes),
    )
    .when(!quiet.is_empty(), |b| {
        let repos = quiet.iter().enumerate().map(|(i, name)| {
            let to = name.clone();
            Button::new(("live-quiet", i), name.clone()).small().ghost().on_click(cx.listener(move |this, _, _, cx| {
                this.open_level(forjen_desktop_core::live::scene::Level::Repository(to.clone()), cx);
            }))
        });
        b.child(v_flex().child(ui::section(format!("{} with nothing pending", quiet.len()), cx)).child(div().flex().flex_wrap().children(repos)))
    })
    .child(v_flex().gap(px(cx.prism().tokens().spacing.xs)).child(ui::section("Where this comes from", cx)).children(flow.sources.iter().map(|s| {
        let (tone, newest) = match s.state.as_str() {
            "read" => (Tone::Good, s.newest.map_or_else(String::new, |at| format!(" · newest {}", lists::ago(at)))),
            "unreadable" => (Tone::Bad, String::new()),
            _ => (Tone::Muted, String::new()),
        };
        v_flex()
            .child(ui::h_row(cx).child(ui::status(s.name.clone(), tone, cx)).child(ui::caption(format!("{}{newest}", s.state), cx)))
            .child(ui::caption(s.detail.clone(), cx))
    })))
    .children(ui::unknowns(&flow.unknowns, cx))
    .child(v_flex().items_start().child(ui::section("Elsewhere", cx)).child(super::elsewhere()))
}
