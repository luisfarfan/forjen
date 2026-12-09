//! The operations the person confirmed: recorded before they are sent, then what FORJEN answered.

use std::sync::Arc;

use forjen_desktop_core::audit::{Audit, Entry, epoch_now};
use forjen_desktop_core::gateway::OperationAnswer;
use forjen_desktop_core::ops::Plan;
use forjen_desktop_core::request::Request;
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
}

impl Operations {
    pub fn new(audit: Audit) -> Self {
        let unanswered = audit.unanswered();
        Operations { audit: Arc::new(audit), activity: Vec::new(), unanswered }
    }

    /// Carries out a plan the person confirmed. The record is written first: if it cannot be, nothing
    /// is sent. Without a `forjen` to send it to, nothing is recorded either: nothing was sent.
    pub fn execute(&mut self, plan: Plan, reader: &mut Reader, cx: &mut Context<Hub>) {
        let mut entry = Activity { title: plan.title.clone(), command: plan.command_line(), at: epoch_now(), state: ActivityState::Sending };
        let refused = if reader.client().is_none() {
            Some("not sent: the forjen binary was not found".to_owned())
        } else {
            self.audit.confirmed(&plan).err().map(|e| format!("not sent: the record could not be written ({e})"))
        };
        if let Some(why) = refused {
            entry.state = ActivityState::Failed(why);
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
                    // FORJEN answered "no": an answer, not a lost one.
                    Err(p @ Problem::Refused { .. }) => {
                        let _ = audit.answered(&plan, "refused", &p.message());
                        ActivityState::Failed(p.message())
                    }
                    Err(p) => {
                        let _ = audit.failed(&plan, &p.message());
                        ActivityState::Failed(p.message())
                    }
                };
                if let Some(a) = hub.ops.activity.get_mut(index) {
                    a.state = state;
                }
                hub.ops.unanswered = audit.unanswered();
                hub.after_change(target);
            },
        );
        self.unanswered = self.audit.unanswered();
    }

    /// Operations recorded as confirmed with no answer: sent, perhaps, when the desktop stopped. Each is
    /// sent again only through a new confirmation (`ops::plan_resend`).
    pub fn unanswered(&self) -> &[Entry] {
        &self.unanswered
    }
}
