//! What "Where time goes" reads and how the person left it: its first view reads the bottlenecks, the
//! experiments and the flow; the detail of this machine is read when its fold is opened.

use forjen_desktop_core::perf::Rank;
use forjen_desktop_core::request::Machine;
use gpui_kit::Context;

use super::lab::LabDoc;
use crate::hub::Hub;

/// A part of the screen's detail, closed until asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Again,
    Changes,
    Machine,
    Days,
    Measures,
    Unknown,
}

impl Fold {
    pub const ALL: [Fold; 6] = [Fold::Again, Fold::Changes, Fold::Machine, Fold::Days, Fold::Measures, Fold::Unknown];
}

/// How the person left the screen.
pub struct TimeScreen {
    /// Every check is listed, not only the first ones.
    pub every_check: bool,
    pub open: Vec<Fold>,
    /// How the groups of this machine's runs are ranked, and which grouping is shown.
    pub rank: Rank,
    pub by: Option<String>,
}

impl Default for TimeScreen {
    fn default() -> Self {
        TimeScreen { every_check: false, open: Vec::new(), rank: Rank::RunP95, by: None }
    }
}

/// The lab's documents the screen shows as it is now.
fn docs(hub: &Hub) -> Vec<LabDoc> {
    let machine = if hub.time.open.contains(&Fold::Machine) { vec![LabDoc::Perf, LabDoc::Report] } else { vec![] };
    [vec![LabDoc::Flow], machine].concat()
}

/// Reads what the screen shows: what was not read yet, or everything `again`.
pub fn refresh(hub: &mut Hub, again: bool, cx: &mut Context<Hub>) {
    super::org::refresh(hub, again, cx);
    for doc in docs(hub) {
        if again || !hub.lab.has(doc) {
            hub.refresh_lab(doc, cx);
        }
    }
    if hub.time.open.contains(&Fold::Days) {
        hub.ensure_history(&Machine::Local, false, cx);
    }
}

pub fn toggle(hub: &mut Hub, fold: Fold, cx: &mut Context<Hub>) {
    match hub.time.open.iter().position(|f| *f == fold) {
        Some(at) => {
            hub.time.open.remove(at);
        }
        None => {
            hub.time.open.push(fold);
            refresh(hub, false, cx);
        }
    }
    cx.notify();
}
