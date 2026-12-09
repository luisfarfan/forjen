//! Each machine's run history: read once, then kept current by the snapshots.

use std::collections::BTreeMap;
use std::ops::Deref;
use std::time::SystemTime;

use forjen_desktop_core::history::History;
use forjen_desktop_core::model::snapshot::Snapshot;
use forjen_desktop_core::request::{Machine, RunFilter};
use forjen_desktop_core::source::Source;
use gpui_kit::Context;

use super::reader::Reader;
use crate::hub::Hub;

/// The most runs one machine's history is ever asked for.
const MOST: u32 = 200_000;

/// A history and how it was last loaded.
#[derive(Default)]
pub struct Hist {
    pub load: Source<usize>,
    pub history: History,
    pub limit: u32,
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
    /// Loads a machine's history once (or again when `force`), up to `limit` runs the first time.
    pub fn ensure(&mut self, machine: &Machine, force: bool, limit: u32, reader: &mut Reader, cx: &mut Context<Hub>) {
        let hist = self.0.entry(machine.clone()).or_insert_with(|| Hist { limit: limit.max(100), ..Default::default() });
        if hist.load.value().is_some() && !force {
            return;
        }
        hist.load.begin();
        let filter = RunFilter { limit: hist.limit, ..Default::default() };
        let (m, m2, asked) = (machine.clone(), machine.clone(), hist.limit);
        // Keyed by the limit too: asking for more while a smaller read is going is not lost.
        reader.fetch(
            format!("history:{}:{asked}", machine.name()),
            cx,
            move |c, k| c.runs(&m, &filter, k),
            move |hub, r| {
                let hist = hub.histories.0.entry(m2).or_default();
                if asked < hist.limit {
                    return; // a larger read was asked since: it is the one that counts
                }
                let at = SystemTime::now();
                match r {
                    Ok(list) => {
                        hist.load.settle(Ok(list.runs.len()), at);
                        hist.history.replace(list.runs);
                    }
                    Err(p) => hist.load.settle(Err(p), at),
                }
            },
        );
    }

    /// Asks for twice as much history. There is no cursor in the run-list contract yet, so the list is
    /// asked again with a larger limit (see docs/contract-extensions.md).
    pub fn load_more(&mut self, machine: &Machine, reader: &mut Reader, cx: &mut Context<Hub>) {
        if let Some(hist) = self.0.get_mut(machine) {
            hist.limit = (hist.limit * 2).min(MOST);
            let limit = hist.limit;
            self.ensure(machine, true, limit, reader, cx);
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
