//! The operations the person confirmed: recorded before they are sent, then what FORJEN answered. Every
//! change goes through here: queue operations, quality gates and mutation runs, adoptions, pack rollbacks,
//! fleet updates and the lab's drafts, evaluations and publications.

use forjen_desktop_core::i18n::tr;
use forjen_desktop_core::trf;
use std::sync::Arc;

use forjen_desktop_core::audit::{Audit, Entry, epoch_now};
use forjen_desktop_core::gateway::{Executed, OperationAnswer};
use forjen_desktop_core::model::snapshot::Snapshot;
use forjen_desktop_core::ops::Plan;
use forjen_desktop_core::request::{Machine, Request};
use forjen_desktop_core::source::Problem;
use gpui_kit::Context;

use super::reader::Reader;
use crate::hub::Hub;

/// An operation the person confirmed, as it went.
#[derive(Clone, Debug)]
pub struct Activity {
    pub title: String,
    pub command: String,
    pub at: f64,
    pub state: ActivityState,
}

#[derive(Clone, Debug)]
pub enum ActivityState {
    Sending,
    Answered(OperationAnswer),
    Failed(String),
}

pub struct Operations {
    pub audit: Arc<Audit>,
    /// This session's operations, oldest first.
    pub activity: Vec<Activity>,
    /// Confirmed operations never answered, as of the last change to the record.
    unanswered: Vec<Entry>,
    /// Plans sent in this session still waiting for their answer: not lost, so never offered again.
    sending: std::collections::HashSet<String>,
    /// What the last start found: changes interrupted by a stop, now said, and entries compacted away.
    pub recovered: Recovery,
}

#[derive(Clone, Debug, Default)]
pub struct Recovery {
    pub interrupted: Vec<Entry>,
    pub reconciled: Vec<Entry>,
    pub compacted: usize,
}

impl Operations {
    /// Opens the record. A change in a repository or the lab that has no answer was interrupted when the
    /// desktop stopped: it is said once and never sent again by itself. Queue operations wait for the
    /// queue's own record (`reconcile`) or for the person.
    pub fn new(audit: Audit) -> Self {
        let mut recovered = Recovery { compacted: audit.compact().unwrap_or(0), ..Recovery::default() };
        for entry in audit.unanswered() {
            if !entry.is_queue_operation() && audit.abandoned(&entry).is_ok() {
                recovered.interrupted.push(entry);
            }
        }
        let unanswered = audit.unanswered();
        Operations { audit: Arc::new(audit), activity: Vec::new(), unanswered, sending: Default::default(), recovered }
    }

    /// Carries out a plan the person confirmed (`acknowledged`: they ticked that it cannot be undone).
    /// The record is written first: if it cannot be, nothing is sent. Without a `forjen` to send it to,
    /// nothing is recorded either: nothing was sent.
    pub fn execute(&mut self, plan: Plan, acknowledged: bool, reader: &mut Reader, cx: &mut Context<Hub>) {
        let mut entry = Activity { title: plan.title.clone(), command: plan.command_line(), at: epoch_now(), state: ActivityState::Sending };
        let refused = if reader.client().is_none() {
            Some(tr("not sent: the forjen binary was not found").to_owned())
        } else {
            self.audit.confirmed(&plan, acknowledged).err().map(|e| trf!("not sent: {why}", why = e))
        };
        if let Some(why) = refused {
            entry.state = ActivityState::Failed(why);
            self.activity.push(entry);
            cx.notify();
            return;
        }
        let index = self.activity.len();
        self.activity.push(entry);
        self.sending.insert(plan.id.as_str().to_owned());
        let audit = self.audit.clone();
        let job_plan = plan.clone();
        reader.fetch(format!("op:{}", plan.id.as_str()), cx, move |c, k| c.execute(&job_plan, k), move |hub, r| settle(hub, &audit, &plan, index, r));
        self.unanswered = self.audit.unanswered();
    }

    /// Operations recorded as confirmed with no answer: sent, perhaps, when the desktop stopped. Each is
    /// sent again only through a new confirmation (`ops::plan_resend`). One still on its way is not lost.
    pub fn unanswered(&self) -> Vec<&Entry> {
        self.unanswered.iter().filter(|e| !self.sending.contains(&e.id)).collect()
    }

    /// The queue of `machine` records the operations it received, by identifier: an unanswered one found
    /// there is answered from that record, and needs nothing more from the person.
    pub fn reconcile(&mut self, machine: &Machine, snapshot: &Snapshot) {
        let mut changed = false;
        for entry in self.unanswered.iter().filter(|e| e.machine == machine.name()) {
            if let Some(op) = snapshot.operations.iter().find(|op| op.id == entry.id)
                && self.audit.reconciled(entry, &op.state, "found in the queue's own record of operations").is_ok()
            {
                self.recovered.reconciled.push(entry.clone());
                changed = true;
            }
        }
        if changed {
            self.unanswered = self.audit.unanswered();
        }
    }
}

/// Records what came back and hands any report to the repository it is about.
fn settle(hub: &mut Hub, audit: &Audit, plan: &Plan, index: usize, result: Result<Executed, Problem>) {
    let state = match result {
        Ok(executed) => {
            let _ = audit.answered(plan, &executed.answer.state, &executed.answer.message);
            let request = plan.request();
            if let Request::Verify { repo } | Request::Mutate { repo } = &request {
                hub.repos.reported(repo, executed.verdict, executed.mutation);
            }
            ActivityState::Answered(executed.answer)
        }
        // FORJEN answered "no": an answer, not a lost one.
        Err(p) => {
            if let Request::Verify { repo } | Request::Mutate { repo } = &plan.request() {
                hub.repos.failed(repo, matches!(plan.request(), Request::Mutate { .. }), p.clone());
            }
            // FORJEN answered "no": an answer, not a lost one.
            let _ =
                if matches!(p, Problem::Refused { .. }) { audit.answered(plan, "refused", &p.message()) } else { audit.failed(plan, &p.message()) };
            ActivityState::Failed(p.message())
        }
    };
    if let Some(a) = hub.ops.activity.get_mut(index) {
        a.state = state;
    }
    hub.ops.sending.remove(plan.id.as_str());
    hub.ops.unanswered = audit.unanswered();
    let target = match plan.request() {
        Request::Operate { machine, .. } => Some(machine),
        _ => None,
    };
    hub.after_change(target, &plan.request());
}
