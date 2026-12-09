//! The run open in the detail panel: its detail, why it ended so, and its log, followed while it runs.

use std::time::SystemTime;

use forjen_desktop_core::exec::{CancelToken, Flow};
use forjen_desktop_core::model::run::{Explanation, LogRecord, RunDetail};
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::source::Source;
use gpui_kit::{AsyncApp, Context, WeakEntity};

use super::reader::Reader;
use crate::hub::Hub;

/// The most log lines kept for one run; older ones are dropped as new ones arrive.
const LOG_KEPT: usize = 50_000;

pub struct Focus {
    pub machine: Machine,
    pub id: String,
    pub detail: Source<RunDetail>,
    pub explanation: Source<Explanation>,
    pub log: Vec<LogRecord>,
    pub log_state: Source<usize>,
    pub following: Option<CancelToken>,
}

/// The hub's focus, if it is still the run `machine`/`id`: answers for a run no longer open are dropped.
fn focused<'a>(hub: &'a mut Hub, machine: &Machine, id: &str) -> Option<&'a mut Focus> {
    hub.focus.as_mut().filter(|f| f.is(machine, id))
}

impl Focus {
    pub fn new(machine: Machine, id: String) -> Self {
        Focus { machine, id, detail: Source::Loading, explanation: Source::Loading, log: Vec::new(), log_state: Source::Loading, following: None }
    }

    pub fn is(&self, machine: &Machine, id: &str) -> bool {
        self.machine == *machine && self.id == id
    }

    /// Whether the run is still queued or running, as last read.
    pub fn is_live(&self) -> bool {
        self.detail.value().is_some_and(|d| d.run.is_open())
    }

    pub fn load(&self, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.load_meta(reader, cx);
        self.load_log(reader, cx);
    }

    /// The detail and the explanation.
    pub fn load_meta(&self, reader: &mut Reader, cx: &mut Context<Hub>) {
        let (m, i, m2, i2) = (self.machine.clone(), self.id.clone(), self.machine.clone(), self.id.clone());
        reader.fetch(
            format!("show:{}", self.id),
            cx,
            move |c, k| c.run_detail(&m, &i, k),
            move |hub, r| {
                let token = hub.reader.token();
                if let Some(f) = focused(hub, &m2, &i2) {
                    let open = r.as_ref().is_ok_and(|d| d.run.is_open());
                    f.detail.settle(r, SystemTime::now());
                    if open {
                        f.mark_live(token);
                    }
                }
            },
        );
        let (m, i, m2, i2) = (self.machine.clone(), self.id.clone(), self.machine.clone(), self.id.clone());
        reader.fetch(
            format!("explain:{}", self.id),
            cx,
            move |c, k| c.explain(&m, &i, k),
            move |hub, r| {
                if let Some(f) = focused(hub, &m2, &i2) {
                    f.explanation.settle(r, SystemTime::now());
                }
            },
        );
    }

    /// The end of the log. While the run is open, `follow` appends what comes next.
    fn load_log(&self, reader: &mut Reader, cx: &mut Context<Hub>) {
        let (m, i, m2, i2) = (self.machine.clone(), self.id.clone(), self.machine.clone(), self.id.clone());
        reader.fetch(
            format!("log:{}", self.id),
            cx,
            move |c, k| c.log_tail(&m, &i, 256 * 1024, k),
            move |hub, r| {
                let Some(f) = focused(hub, &m2, &i2) else { return };
                let at = SystemTime::now();
                match r {
                    Ok(records) => {
                        f.log_state.settle(Ok(records.len()), at);
                        f.log = records;
                    }
                    Err(p) => f.log_state.settle(Err(p), at),
                }
            },
        );
    }

    /// An open run's log should be followed; the shell starts it (it needs the entity handle).
    /// Once a follow ended (the run closed, FORJEN refused it), it is not started again for this focus.
    fn mark_live(&mut self, token: CancelToken) {
        if self.following.is_none() {
            self.following = Some(token);
        }
    }

    pub fn stop(&self) {
        if let Some(cancel) = &self.following {
            cancel.cancel();
        }
    }

    fn follow_key(&self) -> String {
        format!("follow:{}", self.id)
    }

    /// It starts once the tail was read (or could not be), so that what it appends comes after the tail.
    pub fn wants_follow(&self, reader: &Reader) -> bool {
        self.following.as_ref().is_some_and(|c| !c.is_cancelled())
            && !matches!(self.log_state, Source::Idle | Source::Loading)
            && !reader.busy(&self.follow_key())
    }

    fn append(&mut self, batch: Vec<LogRecord>) {
        self.log.extend(batch);
        let excess = self.log.len().saturating_sub(LOG_KEPT);
        self.log.drain(..excess);
    }

    /// Follows the log while the run is open: a thread reads `runs logs --follow`, the main thread
    /// appends what arrives, in batches. Nothing polls.
    pub fn follow(&self, reader: &mut Reader, cx: &mut Context<Hub>) {
        let (Some(client), Some(cancel)) = (reader.client(), self.following.clone()) else { return };
        let key = self.follow_key();
        if !reader.claim(&key) {
            return;
        }
        let (sender, receiver) = async_channel::bounded::<LogRecord>(4096);
        let (m, i, stop) = (self.machine.clone(), self.id.clone(), cancel.clone());
        std::thread::spawn(move || {
            let _ = client.follow_log(&m, &i, &stop, &mut |record| if sender.send_blocking(record).is_ok() { Flow::Continue } else { Flow::Stop });
        });
        let (machine, id) = (self.machine.clone(), self.id.clone());
        cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
            while let Ok(first) = receiver.recv().await {
                let batch: Vec<LogRecord> = std::iter::once(first).chain(std::iter::from_fn(|| receiver.try_recv().ok())).collect();
                let kept = this.update(cx, |hub, cx| {
                    cx.notify();
                    focused(hub, &machine, &id).map(|f| f.append(batch)).is_some()
                });
                if !matches!(kept, Ok(true)) {
                    break;
                }
            }
            // However it ended, it is not restarted: the token says so.
            cancel.cancel();
            this.update(cx, |hub, cx| {
                hub.reader.release(&key);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
