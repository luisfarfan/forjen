//! Finding the organizations of this machine without asking the person to type them. FORJEN has no
//! command that lists them (docs/engine-gaps.md #1), but each harness root names its own:
//! `forjen harness status` there answers with its organization. The folders asked are the repositories
//! the run history names; a folder the person picks is asked the same way.

use forjen_desktop_core::i18n::tr;
use std::path::PathBuf;
use std::time::SystemTime;

use forjen_desktop_core::org::{Found, harness_candidates, main_checkout, with_found};
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::source::Source;
use gpui_kit::Context;

use crate::hub::Hub;

/// Looks once, when no organization was ever named and the history is read: the first one found is
/// chosen. A list the person emptied stays empty.
pub fn ensure(hub: &mut Hub, cx: &mut Context<Hub>) {
    if hub.settings.organizations_named || !matches!(hub.org.finding, Source::Idle) || !history_read(hub) {
        return;
    }
    let roots = harness_candidates(hub.projects().into_iter().filter_map(|p| p.root().cloned()));
    find(hub, roots, cx);
}

fn history_read(hub: &Hub) -> bool {
    hub.histories.get(&Machine::Local).is_some_and(|h| h.load.value().is_some())
}

/// Whether the sidebar may say it is looking: a search runs, or one will start when the history is read.
/// A history that failed, or a list the person emptied, starts none.
pub fn looking(hub: &Hub) -> bool {
    let history_pending = hub.histories.get(&Machine::Local).is_none_or(|h| h.load.is_loading() || matches!(h.load, Source::Idle));
    hub.org.finding.is_loading() || (matches!(hub.org.finding, Source::Idle) && !hub.settings.organizations_named && history_pending)
}

/// Asks whether each of `roots` is a harness root, one at a time, and adds what FORJEN names.
pub fn find(hub: &mut Hub, roots: Vec<PathBuf>, cx: &mut Context<Hub>) {
    let Some(caps) = hub.caps.value().cloned() else { return };
    hub.org.finding.begin();
    hub.reader.fetch(
        format!("find-orgs:{roots:?}"),
        cx,
        move |c, k| {
            let mut found = Vec::new();
            for root in roots {
                if k.is_cancelled() {
                    break;
                }
                if let Ok(Some(org)) = c.harness_org(&caps, &root, k) {
                    // A worktree of the harness: the organization's harness is its main checkout.
                    let dot_git = std::fs::read_to_string(root.join(".git")).ok();
                    let root = main_checkout(&root, dot_git.as_deref());
                    let experiments = Some(root.join("experiments")).filter(|d| d.is_dir());
                    found.push(Found { org, harness: root, experiments });
                }
            }
            Ok(found)
        },
        |hub, r| {
            let n = r.as_ref().map_or(0, Vec::len);
            if let Ok(found) = &r
                && !found.is_empty()
            {
                adopt(hub, found);
            }
            hub.org.finding.settle(r.map(|_| n), SystemTime::now());
        },
    );
}

/// The person picks the harness folder; FORJEN says whose it is.
pub fn pick(cx: &mut Context<Hub>) {
    crate::state::org::pick_folder(tr("This is my organization's harness"), cx, |hub, dir, cx| find(hub, vec![dir], cx));
}

/// Keeps the organizations found in the desktop's settings and shows the first.
fn adopt(hub: &mut Hub, found: &[Found]) {
    let list = with_found(&hub.settings.organizations, found);
    if list == hub.settings.organizations {
        return;
    }
    hub.settings.organizations = list;
    hub.settings.organizations_named = true;
    hub.settings_problem = hub.settings.save(&hub.dir).err();
    let orgs = hub.settings.organizations.clone();
    if hub.org.reconcile(&orgs) {
        crate::state::certify::forget(hub);
        hub.lab.forget_org_reads();
        hub.selected_project = None;
    }
    crate::state::lab::follow_manifest(hub);
    hub.stale_org = true;
}
