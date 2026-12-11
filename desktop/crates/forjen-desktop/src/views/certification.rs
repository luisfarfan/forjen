//! Certification (Assurance): for each repository in view, whether the exact tree at its HEAD has a full
//! passing verification on record (`forjen certified`). PASS carries the record (commit, tree, checks);
//! "not on record" is the absence of one, never a failure; BLOCKED is what FORJEN could not judge.

use forjen_contract::evidence::CheckStatus;
use forjen_desktop_core::certify::{CertificationSet, Certified, RepoCertification};
use forjen_desktop_core::fmt;
use forjen_desktop_core::source::Source;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, IconName};

use crate::actions::OpenProject;
use crate::hub::Hub;
use crate::state::certify::{self, MOST};
use crate::ui::{self, Tone};

pub fn render(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let scope = match hub.org.name() {
        Some(org) => format!("The repositories of {org}'s harness."),
        None => "The projects of this machine (no organization is chosen).".to_owned(),
    };
    let h = entity.clone();
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .items_start()
                .child(ui::header("Certification", format!("Is the current code of each repository proven? PASS means FORJEN ran its full verification on exactly that code and it passed. {scope}"), cx))
                .child(
                    Button::new("certify-read", "Read again")
                        .small()
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .loading(hub.certification.set.is_loading() || hub.certification.want)
                        .on_click(move |_, _, cx| h.update(cx, |hub, cx| certify::refresh(hub, true, cx))),
                ),
        )
        .child(legend(cx))
        .child(match (&hub.certification.set, hub.certification.want) {
            (Source::Idle, true) => ui::reading(cx).child(ui::muted("listing the harness's repositories first", cx)).into_any_element(),
            (source, _) => ui::source(source, cx, |set| {
                // An answer for another organization is never shown for this one.
                if set.org != hub.org.name() { ui::reading(cx).into_any_element() } else { body(set, cx).into_any_element() }
            }),
        })
}

fn legend(cx: &App) -> Div {
    h_flex()
        .gap_3()
        .flex_wrap()
        .child(h_flex().gap_1().child(ui::pill("PASS", Tone::Good, cx)).child(ui::caption("a full verification passed on this tree", cx)))
        .child(
            h_flex()
                .gap_1()
                .child(ui::pill("not on record", Tone::Muted, cx))
                .child(ui::caption("none recorded on this machine: not a failure; `forjen verify` there records one", cx)),
        )
        .child(h_flex().gap_1().child(ui::pill("BLOCKED", Tone::Bad, cx)).child(ui::caption("FORJEN could not judge it, with its reason", cx)))
}

fn body(set: &CertificationSet, cx: &App) -> Div {
    let t = set.tally();
    let total = set.repos.len();
    ui::stack(cx)
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat(
                    "PASS",
                    t.proven.to_string(),
                    format!("of {total} repositories, on HEAD's tree"),
                    if t.proven > 0 { Tone::Good } else { Tone::Muted },
                    cx,
                ))
                .child(ui::stat("Not on record", t.not_on_record.to_string(), "no full pass of this tree recorded here", Tone::Muted, cx))
                .child(ui::stat(
                    "BLOCKED",
                    t.not_judged.to_string(),
                    "could not be judged",
                    if t.not_judged > 0 { Tone::Bad } else { Tone::Muted },
                    cx,
                )),
        )
        .when(set.listed > total, |this| this.child(ui::muted(format!("Only the first {MOST} of {} repositories were asked.", set.listed), cx)))
        .when(total == 0, |this| this.child(ui::muted("No repository to ask about.", cx)))
        .when(total > 0 && t.proven == 0 && t.not_judged == 0, |this| {
            this.child(ui::pending(
                "No repository has a PASS of its current code recorded here",
                "This is not a failure: it says no full `forjen verify` (every check, no --only or --static) was run on exactly the code each repository has checked out now. Run one in a repository and it shows PASS here, with its commit and checks.",
                cx,
            ))
        })
        .child(ui::card("certification-list", cx).gap_0().p_0().children(set.ordered().into_iter().enumerate().map(|(i, r)| row(i, r, cx))))
}

fn row(i: usize, r: &RepoCertification, cx: &App) -> impl IntoElement {
    let (tone, detail) = match &r.state {
        Certified::Proven(c) => {
            let passed = c.checks.iter().filter(|k| k.status == CheckStatus::Passed).count();
            let reused = c.checks.iter().filter(|k| k.reused).count();
            (
                Tone::Good,
                format!(
                    "commit {} · tree {} · {passed}/{} checks passed ({reused} reused) · {} · FORJEN {}",
                    fmt::short_id(&c.commit),
                    fmt::short_id(&c.tree),
                    c.checks.len(),
                    c.certified_at,
                    c.forjen
                ),
            )
        }
        Certified::NotOnRecord => (Tone::Muted, String::new()),
        Certified::NotJudged(why) => (Tone::Bad, why.clone()),
    };
    let path = r.path.display().to_string();
    let open = path.clone();
    h_flex()
        .id(("certification-row", i))
        .gap_3()
        .px_4()
        .py_2()
        .items_center()
        .when(i > 0, |this| this.border_t_1().border_color(ui::separator_color(cx)))
        .cursor_pointer()
        .hover(|s| s.bg(ui::hover_fill(cx)))
        .on_click(move |_, window, cx| window.dispatch_action(Box::new(OpenProject(open.clone())), cx))
        .child(div().w(px(96.)).flex_shrink_0().child(ui::pill(r.state.word(), tone, cx)))
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .child(ui::strong_child(cx).child(r.name.clone()))
                .when(!detail.is_empty(), |this| this.child(ui::caption(detail, cx).truncate())),
        )
        .child(ui::mono_muted(path, cx).truncate())
}
