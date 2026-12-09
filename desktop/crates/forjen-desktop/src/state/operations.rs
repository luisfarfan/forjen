//! The operations the person confirmed: recorded before they are sent, then what FORJEN answered.

use std::sync::Arc;

use forjen_desktop_core::audit::{Audit, Entry, epoch_now};
use forjen_desktop_core::gateway::OperationAnswer;
use forjen_desktop_core::ops::Plan;
use forjen_desktop_core::request::Request;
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
    Note(String),
}

pub struct Operations {
    pub audit: Arc<Audit>,
    /// This session's operations, oldest first.
    pub activity: Vec<Activity>,
}

impl Operations {
    pub fn new(audit: Audit) -> Self {
        Operations { audit: Arc::new(audit), activity: Vec::new() }
    }

    /// Carries out a plan the person confirmed. The record is written first: if it cannot be, nothing
    /// is sent.
    pub fn execute(&mut self, plan: Plan, reader: &mut Reader, cx: &mut Context<Hub>) {
        let mut entry = Activity { title: plan.title.clone(), command: plan.command_line(), at: epoch_now(), state: ActivityState::Sending };
        if let Err(e) = self.audit.confirmed(&plan) {
            entry.state = ActivityState::Failed(format!("not sent: the record could not be written ({e})"));
            self.activity.push(entry);
            cx.notify();
            return;
        }
        let index = self.activity.len();
        self.activity.push(entry);
        let audit = self.audit.clone();
        let target = match plan.request() {
            Request::Operate { machine, .. } => Some(machine),
            _ => None,
        };
        let job_plan = plan.clone();
        reader.fetch(
            format!("op:{}", plan.id.as_str()),
            cx,
            move |c, k| c.execute(&job_plan, k),
            move |hub, r| {
                let state = match r {
                    Ok(answer) => {
                        let _ = audit.answered(&plan, &answer.state, &answer.message);
                        ActivityState::Answered(answer)
                    }
                    Err(p) => {
                        let _ = audit.failed(&plan, &p.message());
                        ActivityState::Failed(p.message())
                    }
                };
                if let Some(a) = hub.ops.activity.get_mut(index) {
                    a.state = state;
                }
                hub.after_change(target);
            },
        );
    }

    /// Operations recorded as confirmed with no answer: sent, perhaps, when the desktop stopped.
    pub fn unanswered(&self) -> Vec<Entry> {
        self.audit.unanswered()
    }

    /// Sends an unanswered operation again, with its own id: FORJEN recognises the echo.
    pub fn resend(&mut self, entry: &Entry, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(request) = entry.resend() else { return };
        let audit = self.audit.clone();
        let id = entry.id.clone();
        reader.fetch(
            format!("op:{id}"),
            cx,
            move |c, k| c.operate(&request, k),
            move |hub, r| {
                let note = match &r {
                    Ok(a) => format!("sent again: {}", a.state),
                    Err(p) => format!("sent again, no answer: {}", p.message()),
                };
                if let Some(mut answered) = audit.entries().into_iter().find(|e| e.id == id && e.phase == "confirmed") {
                    answered.phase = if r.is_ok() { "answered".into() } else { "failed".into() };
                    answered.message = note.clone();
                    answered.at = epoch_now();
                    let _ = audit.record(&answered);
                }
                hub.ops.activity.push(Activity {
                    title: format!("Resend {id}"),
                    command: String::new(),
                    at: epoch_now(),
                    state: ActivityState::Note(note),
                });
            },
        );
    }
}
