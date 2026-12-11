//! Certification of the repositories in view: the organization's harness repositories when one is chosen,
//! else this machine's projects. One background job asks `forjen certified` of each, in turn; its answer is
//! kept only if the same organization, with the same harness, is still chosen, and the job is stopped
//! when it is not.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::SystemTime;

use forjen_contract::harness::HarnessState;
use forjen_desktop_core::certify::{self, CertificationSet, Certified, RepoCertification};
use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::source::{Problem, Source};
use gpui_kit::Context;

use crate::hub::Hub;
use crate::state::org as reads;

/// The repositories at most asked about in one read: a fleet larger than this is said, not read whole.
pub const MOST: usize = 200;

/// What Assurance → Certification shows, and the read that fills it.
#[derive(Default)]
pub struct Certification {
    pub set: Source<CertificationSet>,
    /// Waiting for the organization's harness status to list its repositories.
    pub want: bool,
    /// Stops the read in flight when what it was asked for is no longer in view.
    cancel: Option<CancelToken>,
}

/// Forgets what was read and stops the read in flight: the organization, or its harness, changed.
pub fn forget(hub: &mut Hub) {
    if let Some(cancel) = hub.certification.cancel.take() {
        cancel.cancel();
    }
    hub.certification = Certification::default();
}

/// Repositories to ask about (name, path), with the organization they were listed for.
type Targets = (Option<String>, Vec<(String, PathBuf)>);

/// The repositories to certify, with the organization they come from. `None` when the organization's
/// harness status is not read yet (it is asked for once, and certification follows when it answers) or
/// could not be read (certification then says why, and is not asked again until the person asks).
fn targets(hub: &mut Hub, cx: &mut Context<Hub>) -> Option<Targets> {
    if let Some(entry) = hub.org.selected.clone() {
        let root = entry.harness.clone()?;
        match &hub.org.docs.status {
            Source::Failed(problem) => {
                hub.certification.set = Source::Failed(problem.clone());
                return None;
            }
            status if status.value().is_none() => {
                if !status.is_loading() {
                    reads::read(hub, forjen_desktop_core::org::OrgDoc::Status, cx);
                }
                hub.certification.want = hub.org.docs.status.is_loading();
                return None;
            }
            _ => {}
        }
        let status = hub.org.docs.status.value()?;
        let list = status
            .repos
            .iter()
            // A repository this machine does not have is not asked: its absence is said by the harness.
            .filter(|r| r.state != HarnessState::Absent)
            .map(|r| {
                let path = certify::under(&root, r.new_path.as_deref().unwrap_or(&r.path));
                // The folder's name reads; the identity (`git:…`) is in the path's repository, not needed here.
                let name = path.file_name().map_or_else(|| r.path.clone(), |n| n.to_string_lossy().into_owned());
                (name, path)
            })
            .collect();
        return Some((Some(entry.name), list));
    }
    let list = hub.projects().into_iter().filter_map(|p| Some((p.name.clone(), p.root()?.clone()))).collect();
    Some((None, list))
}

/// Reads the certification of what is in view: the first time the screen opens, or again (`again`, ⌘R).
pub fn refresh(hub: &mut Hub, again: bool, cx: &mut Context<Hub>) {
    if !again && !matches!(hub.certification.set, Source::Idle) {
        return;
    }
    if again && hub.org.docs.status.value().is_none() && !hub.org.docs.status.is_loading() && hub.org.selected.is_some() {
        // Asked again after the status could not be read: the status is read again first.
        hub.org.docs.status = Source::Idle;
    }
    let Some(caps) = hub.caps.value().cloned() else { return };
    let Some((org, mut list)) = targets(hub, cx) else { return };
    let listed = list.len();
    list.truncate(MOST);
    hub.certification.set.begin();
    // The exact question: the organization in its turn of being chosen, and the repositories asked.
    let ticket = hub.org.ticket();
    let mut h = DefaultHasher::new();
    list.hash(&mut h);
    let key = format!("certification:{ticket:?}:{:x}", h.finish());
    if let Some(before) = hub.certification.cancel.take() {
        before.cancel();
    }
    let cancel = hub.reader.token();
    hub.certification.cancel = Some(cancel.clone());
    hub.reader.fetch_latest(
        "certification",
        key,
        cx,
        move |c, k| {
            let mut repos = Vec::with_capacity(list.len());
            for (name, path) in list {
                if k.is_cancelled() || cancel.is_cancelled() {
                    return Err(Problem::Unreachable("stopped: no longer in view".into()));
                }
                // A repository FORJEN refuses is not judged; a FORJEN without the command stops the read.
                let state = match c.certified(&caps, &path, &cancel) {
                    Ok(state) => state,
                    Err(p @ Problem::Unsupported { .. }) => return Err(p),
                    Err(p) => Certified::NotJudged(p.message()),
                };
                repos.push(RepoCertification { name, path, state });
            }
            Ok(CertificationSet { org, repos, listed })
        },
        move |hub, r| {
            // Another organization, or another harness for it, chosen since: this answer is not its.
            if hub.org.ticket() == ticket {
                hub.certification.cancel = None;
                hub.certification.set.settle(r, SystemTime::now());
            }
        },
    );
}
