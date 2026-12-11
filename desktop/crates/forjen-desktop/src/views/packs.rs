//! Foundation › Packs & fleet: the packs on this machine, which version of each the organization's
//! repositories have, what applying the fleet's manifest would change (confirmed), and the approvals and
//! policy of a repository.

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::lab::FleetReport;
use forjen_desktop_core::source::Source;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::Button;

use crate::hub::{Hub, LabDoc, Repo};
use crate::ui::{self, Tone};
use crate::views::lab::refresh_button;

pub fn governance(entity: &Entity<Hub>, hub: &Hub, cx: &App) -> impl IntoElement {
    let repo_path = crate::state::lab::policy_repo(hub);
    ui::screen(cx)
        .child(
            h_flex()
                .justify_between()
                .child(ui::header(
                    "Packs & fleet",
                    "Which version of each pack (skills, rules, commands) does every repository have, and which ones lag behind?",
                    cx,
                ))
                .child(refresh_button("gov-read", entity, hub.lab.fleet.is_loading(), LabDoc::Fleet)),
        )
        .child(ui::section("Packs installed on this machine", cx))
        .child(ui::caption("Named as the chosen organization names them. The fleet, below, says which version each repository has.", cx))
        .child(packs(entity, hub, cx))
        .child(h_flex().justify_between().items_center().child(ui::section("Fleet", cx)).children(fleet_actions(entity, hub)))
        .children(hub.lab.fleet.value().map(|f| fleet_summary(f, cx)))
        .children(fleet_plan(entity, hub, cx))
        .child(fleet_state(hub, cx))
        .children(pack_lint(hub, cx))
        .child(ui::section(
            match &repo_path {
                Some(p) => {
                    format!("Approvals and policy of {}", p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()))
                }
                None => "Approvals and policy of the repository".to_owned(),
            },
            cx,
        ))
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
                    "The repositories of the organization's harness (its fleet.toml). `forjen harness update`, run in the harness, brings any that lag behind up to date; Foundation › Harness says what it would change.",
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
    // The organization the catalogue was read as (a valid name only), never another.
    let org = hub.org.org();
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
                            // A change is never made as an organization from here: with one chosen, its pack is
                            // in its namespace, so the rollback is the person's, at a terminal.
                            .when(can && org.is_some(), |this| {
                                this.child(ui::terminal_command(
                                    format!(
                                        "FORJEN_ORG={} forjen pack rollback {} --to {}",
                                        org.as_ref().map(|o| o.as_str()).unwrap_or_default(),
                                        fmt::shell_word(&pack.name),
                                        fmt::shell_word(&e.version)
                                    ),
                                    cx,
                                ))
                            })
                            .when(can && org.is_none(), |this| {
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

/// Who has which version: one line per pack and version, with its repositories; then each repository that
/// drifted or could not be judged, on its own.
fn fleet(f: &FleetReport, cx: &App) -> impl IntoElement {
    let groups = forjen_desktop_core::governance::by_version(f);
    let apart: Vec<_> = f.repos.iter().filter(|r| !forjen_desktop_core::governance::grouped(r)).collect();
    v_flex()
        .gap_2()
        .children(groups.iter().map(|g| {
            let lock = if g.installed == g.locked { "matches its lock".to_owned() } else { format!("locked at {}", or_unknown(&g.locked)) };
            ui::card(SharedString::from(format!("fleet-version-{}-{}-{}", g.pack, g.installed, g.owner)), cx)
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(ui::strong_child(cx).child(format!("{} repositories have {} {}", g.repos.len(), g.pack, or_unknown(&g.installed))))
                        .child(ui::pill(lock, if g.installed == g.locked { Tone::Good } else { Tone::Warn }, cx))
                        .child(div().flex_1())
                        .child(ui::caption(format!("from {}", or_unknown(&g.owner)), cx)),
                )
                // Names, not a wall of chips: they are what a person reads to find one.
                .child(ui::caption(g.repos.join(" · "), cx))
        }))
        .when(!apart.is_empty(), |this| {
            this.child(ui::section(
                format!("Repositories shown on their own ({}): they differ, could not be judged or have no pack", apart.len()),
                cx,
            ))
        })
        .child(fleet_repos(&apart, cx))
}

fn fleet_repos(list: &[&forjen_desktop_core::model::lab::FleetRepo], cx: &App) -> impl IntoElement {
    v_flex().gap_2().children(list.iter().map(|r| {
        let tone = match r.state.as_str() {
            "current" | "ok" => Tone::Good,
            "missing" | "error" => Tone::Bad,
            _ => Tone::Warn,
        };
        ui::card(SharedString::from(format!("fleet-repo-{}", r.path)), cx)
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

pub(crate) fn or_unknown(s: &str) -> &str {
    if s.is_empty() { fmt::UNKNOWN } else { s }
}
