//! Each machine's run history: a first page, older pages on demand, kept current by the snapshots.
//!
//! With FORJEN 0.4.1 pages follow each other by cursor (`runs list --cursor`): no run lost or repeated,
//! and a deep page costs what the first one does. With an older FORJEN (or a remote machine running one)
//! there is no cursor: "older" asks again with twice the limit. Either way at most `HELD` runs are kept per
//! machine; past that the newest are kept and the screen says so.

use std::collections::BTreeMap;
use std::ops::Deref;
use std::time::SystemTime;

use forjen_desktop_core::history::History;
use forjen_desktop_core::model::run::RunList;
use forjen_desktop_core::model::snapshot::Snapshot;
use forjen_desktop_core::request::{Machine, RunFilter};
use forjen_desktop_core::source::{Problem, Source};
use gpui_kit::Context;

use super::reader::Reader;
use crate::hub::Hub;

/// The most runs one machine's history is ever asked for without cursors.
const MOST: u32 = 200_000;
/// The most runs held in memory for one machine.
pub const HELD: usize = 250_000;

/// A history and how it was loaded.
#[derive(Default)]
pub struct Hist {
    pub load: Source<usize>,
    pub history: History,
    /// The size of a page (with cursors), or of the whole read (without).
    pub limit: u32,
    /// The cursor of the next older page; `None` when the last page was read or there are no cursors.
    pub next: Option<String>,
    /// Whether pages are read by cursor on this machine (its FORJEN gave a `next`, or the local one
    /// offers `runs-list-cursor`).
    pub cursors: bool,
    /// Every run of the machine is held (a short page came back).
    pub complete: bool,
    /// Runs let go to stay within `HELD`.
    pub let_go: usize,
    /// An older page is being read.
    pub paging: bool,
    /// A snapshot shared no run with the history: runs may have been missed between them, read it again.
    gap: bool,
}

#[derive(Default)]
pub struct Histories(BTreeMap<Machine, Hist>);

impl Deref for Histories {
    type Target = BTreeMap<Machine, Hist>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Histories {
    /// Loads a machine's first page once (or again when `force`). `cursors` says whether the FORJEN asked
    /// offers them (for a remote, it is learnt from its first answer).
    pub fn ensure(&mut self, machine: &Machine, force: bool, limit: u32, cursors: bool, reader: &mut Reader, cx: &mut Context<Hub>) {
        let hist = self.0.entry(machine.clone()).or_insert_with(|| Hist { limit: limit.max(100), cursors, ..Default::default() });
        if hist.load.value().is_some() && !force {
            return;
        }
        hist.load.begin();
        hist.paging = false;
        let filter = RunFilter { limit: hist.limit, ..Default::default() };
        let (m, m2) = (machine.clone(), machine.clone());
        reader.fetch_latest(
            &format!("history:{}", machine.name()),
            format!("history:{}:{}", machine.name(), hist.limit),
            cx,
            move |c, k| c.runs(&m, &filter, k),
            move |hub, r| hub.histories.first_page(&m2, r),
        );
    }

    fn first_page(&mut self, machine: &Machine, result: Result<RunList, Problem>) {
        let hist = self.0.entry(machine.clone()).or_default();
        let at = SystemTime::now();
        match result {
            Ok(list) => {
                // A page that names a next one is not the last, however short.
                hist.complete = list.next.is_none() && list.runs.len() < hist.limit as usize;
                hist.cursors |= list.next.is_some();
                hist.next = list.next;
                hist.let_go = 0;
                hist.history.replace(list.runs);
                hist.load.settle(Ok(hist.history.len()), at);
            }
            Err(p) => hist.load.settle(Err(p), at),
        }
    }

    /// Reads the next older page (by cursor), or, without cursors, everything again with twice the limit.
    pub fn load_more(&mut self, machine: &Machine, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(hist) = self.0.get_mut(machine) else { return };
        if hist.complete || hist.paging || hist.history.len() >= HELD {
            return;
        }
        let Some(cursor) = hist.next.clone().filter(|_| hist.cursors) else {
            hist.limit = (hist.limit * 2).min(MOST);
            let (limit, cursors) = (hist.limit, hist.cursors);
            return self.ensure(machine, true, limit, cursors, reader, cx);
        };
        hist.paging = true;
        let filter = RunFilter { limit: hist.limit, cursor: Some(cursor.clone()), ..Default::default() };
        let (m, m2) = (machine.clone(), machine.clone());
        reader.fetch_latest(
            &format!("page:{}", machine.name()),
            format!("page:{}:{cursor}", machine.name()),
            cx,
            move |c, k| c.runs(&m, &filter, k),
            move |hub, r| hub.histories.older_page(&m2, &cursor, r),
        );
    }

    fn older_page(&mut self, machine: &Machine, cursor: &str, result: Result<RunList, Problem>) {
        let Some(hist) = self.0.get_mut(machine) else { return };
        // A page asked for before the history was read again does not belong to it.
        if hist.next.as_deref() != Some(cursor) {
            return;
        }
        hist.paging = false;
        match result {
            Ok(list) => {
                hist.next = list.next;
                hist.history.append_page(list.runs);
                let dropped = hist.history.truncate(HELD);
                hist.let_go += dropped;
                // Complete only if nothing older was let go: the oldest runs read are no longer held.
                hist.complete = hist.next.is_none() && dropped == 0;
                hist.load.settle(Ok(hist.history.len()), SystemTime::now());
            }
            Err(p) => hist.load.settle(Err(p), SystemTime::now()),
        }
    }

    /// Adds a snapshot's active and recent runs to a loaded history. When they overlap it, the history
    /// is as current as the snapshot; when not, runs may be missing between them and it is read again.
    pub fn merge(&mut self, machine: &Machine, snapshot: &Snapshot) {
        let Some(hist) = self.0.get_mut(machine).filter(|h| h.load.value().is_some()) else { return };
        let runs: Vec<_> = snapshot.active.iter().chain(&snapshot.recent).cloned().collect();
        let overlaps = hist.history.is_empty() || runs.is_empty() || runs.iter().any(|r| hist.history.get(&r.id).is_some());
        hist.history.merge(&runs);
        if overlaps {
            let n = hist.history.len();
            hist.load.settle(Ok(n), SystemTime::now());
        } else {
            hist.gap = true;
        }
    }

    /// The machines whose history has a gap, now cleared: the caller reads them again.
    pub fn take_gaps(&mut self) -> Vec<Machine> {
        self.0
            .iter_mut()
            .filter(|(_, h)| h.gap)
            .map(|(m, h)| {
                h.gap = false;
                m.clone()
            })
            .collect()
    }

    /// Each history's revision, to know when what is derived from them is out of date.
    pub fn revisions(&self) -> Vec<u64> {
        self.0.values().map(|h| h.history.revision()).collect()
    }
}
