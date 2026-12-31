//! The run open in the detail panel: its detail, why it ended so, and its log, followed while it runs.
//!
//! The log is followed without a line lost or repeated. With FORJEN 0.4.1 each record has a position
//! (`seq`): the follow starts after the last record of the tail, a record at or before the last one held
//! is dropped, and a follow that ends while the run is still open (a remote connection that dropped) is
//! started again after the last position, with a growing pause. With an older FORJEN there are no
//! positions: the follow reads the log from its beginning instead of after a tail, and a reconnection skips
//! as many records as were already received.

use std::time::{Duration, SystemTime};

use forjen_desktop_core::exec::{CancelToken, Flow};
use forjen_desktop_core::failure::{self, Break};
use forjen_desktop_core::model::run::{Explanation, LogRecord, RunDetail};
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::source::Source;
use gpui_kit::{App, AsyncApp, Context, WeakEntity};

use super::reader::Reader;
use crate::hub::Hub;

/// The most log lines kept for one run; older ones are dropped as new ones arrive.
pub const LOG_KEPT: usize = 50_000;
/// How many times a dropped follow is started again before the panel says it stopped.
pub const RECONNECTS: u32 = 6;

/// Where the follow of an open run's log stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Not needed (the run is closed), or not known yet.
    Idle,
    /// The run is open: a follow should start (once the tail is in).
    Wanted,
    Running,
    /// Ended while the run was open: started again after a pause.
    Waiting {
        attempt: u32,
    },
    /// Ended for good: the run closed, or it could not be followed after every attempt.
    Ended,
    GaveUp,
}

pub struct Focus {
    pub machine: Machine,
    pub id: String,
    pub detail: Source<RunDetail>,
    pub explanation: Source<Explanation>,
    pub log: Vec<LogRecord>,
    pub log_state: Source<usize>,
    /// Where it broke, by the lines of its log; read once those are in.
    pub breaks: Vec<Break>,
    pub follow: Follow,
    /// Whether this FORJEN gives positions (`runs-logs-after`).
    pub offsets: bool,
    /// The position of the last record held, when positions are given.
    pub last_seq: Option<u64>,
    /// Records received from the follow since the beginning of the log (without positions).
    received: usize,
    /// Records dropped because they were already held (a resend after a reconnection).
    pub duplicates_dropped: usize,
    following: Option<CancelToken>,
}

/// One reading of `runs logs --follow`: from `after` (a position) or skipping the first `skip` records,
/// each sent on until nobody receives any more or `stop` is cancelled.
struct FollowJob {
    client: std::sync::Arc<forjen_desktop_core::gateway::Shared>,
    machine: Machine,
    id: String,
    after: Option<u64>,
    skip: usize,
    stop: CancelToken,
    sender: async_channel::Sender<LogRecord>,
}

impl FollowJob {
    fn read(self) {
        let FollowJob { client, machine, id, after, mut skip, stop, sender } = self;
        let _ = client.follow_log(&machine, &id, after, &stop, &mut |record| {
            if skip > 0 {
                skip -= 1;
                return Flow::Continue;
            }
            if sender.send_blocking(record).is_ok() { Flow::Continue } else { Flow::Stop }
        });
    }

    /// A follow blocks for as long as the run goes on: a thread of its own, not one of the app's pool. The
    /// headless tests answer at once from a recording, and run it on their scheduler so that it stays
    /// deterministic.
    fn start(self, cx: &App) {
        if cfg!(test) {
            cx.background_executor().spawn(async move { self.read() }).detach();
        } else {
            std::thread::spawn(move || self.read());
        }
    }
}

/// Appends what the thread sends to the open run, in batches; returns how many records were kept.
async fn deliver(this: &WeakEntity<Hub>, receiver: async_channel::Receiver<LogRecord>, machine: &Machine, id: &str, cx: &mut AsyncApp) -> usize {
    let mut got = 0usize;
    while let Ok(first) = receiver.recv().await {
        let batch: Vec<LogRecord> = std::iter::once(first).chain(std::iter::from_fn(|| receiver.try_recv().ok())).collect();
        let kept = this.update(cx, |hub, cx| {
            cx.notify();
            focused(hub, machine, id).map(|f| f.append(batch))
        });
        match kept {
            Ok(Some(n)) => got += n,
            _ => break,
        }
    }
    got
}

fn focused<'a>(hub: &'a mut Hub, machine: &Machine, id: &str) -> Option<&'a mut Focus> {
    hub.focus.as_mut().filter(|f| f.is(machine, id))
}

impl Focus {
    pub fn new(machine: Machine, id: String, offsets: bool) -> Self {
        Focus {
            machine,
            id,
            detail: Source::Loading,
            explanation: Source::Loading,
            log: Vec::new(),
            log_state: Source::Loading,
            breaks: Vec::new(),
            follow: Follow::Idle,
            offsets,
            last_seq: None,
            received: 0,
            duplicates_dropped: 0,
            following: None,
        }
    }

    pub fn is(&self, machine: &Machine, id: &str) -> bool {
        self.machine == *machine && self.id == id
    }

    /// Whether the run is still queued or running, as last read.
    /// Read again on each tick: an open run, or a follow waiting to know whether its run is still open.
    pub fn is_live(&self) -> bool {
        self.detail.value().is_some_and(|d| d.run.is_open()) || matches!(self.follow, Follow::Waiting { .. })
    }

    pub fn load(&self, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.load_meta(reader, cx);
        self.load_log(reader, cx);
    }

    /// The detail and the explanation.
    pub fn load_meta(&self, reader: &mut Reader, cx: &mut Context<Hub>) {
        let (m, i, m2, i2) = (self.machine.clone(), self.id.clone(), self.machine.clone(), self.id.clone());
        reader.fetch_latest(
            &format!("show:{}", self.id),
            format!("show:{}", self.id),
            cx,
            move |c, k| c.run_detail(&m, &i, k),
            move |hub, r| {
                if let Some(f) = focused(hub, &m2, &i2) {
                    // A failed read says nothing about the run: not known, rather than closed.
                    let open = r.as_ref().ok().map(|d| d.run.is_open());
                    f.detail.settle(r, SystemTime::now());
                    f.on_state(open);
                }
            },
        );
        let (m, i, m2, i2) = (self.machine.clone(), self.id.clone(), self.machine.clone(), self.id.clone());
        reader.fetch_latest(
            &format!("explain:{}", self.id),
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

    /// What the run's state means for its follow. `None`: the state could not be read (the machine did not
    /// answer); a follow waiting to reconnect counts it as one more attempt and is asked again next tick.
    fn on_state(&mut self, open: Option<bool>) {
        self.follow = match (self.follow, open) {
            (Follow::Idle | Follow::Waiting { .. }, Some(true)) => Follow::Wanted,
            (Follow::Waiting { .. } | Follow::Wanted, Some(false)) => Follow::Ended,
            (Follow::Waiting { attempt }, None) if attempt >= RECONNECTS => Follow::GaveUp,
            (Follow::Waiting { attempt }, None) => Follow::Waiting { attempt: attempt + 1 },
            (state, _) => state,
        };
    }

    /// The end of the log, as records with their positions when FORJEN gives them.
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
                        // Another machine's FORJEN may give positions where this one's index cannot say so
                        // (it is asked through `--remote`): records that all carry one say it does.
                        if !records.is_empty() && records.iter().all(|r| r.seq.is_some()) && f.received == 0 {
                            f.offsets = true;
                        }
                        f.log_state.settle(Ok(records.len()), at);
                        f.last_seq = records.iter().filter_map(|r| r.seq).max();
                        f.breaks = failure::read(&records);
                        f.log = records;
                    }
                    Err(p) => f.log_state.settle(Err(p), at),
                }
            },
        );
    }

    pub fn stop(&mut self) {
        if let Some(cancel) = self.following.take() {
            cancel.cancel();
        }
    }

    fn follow_key(&self) -> String {
        format!("follow:{}", self.id)
    }

    /// A follow starts once the tail was read (or could not be), so that it continues after the tail.
    pub fn wants_follow(&self, reader: &Reader) -> bool {
        self.follow == Follow::Wanted && !matches!(self.log_state, Source::Idle | Source::Loading) && !reader.busy(&self.follow_key())
    }

    /// Keeps the records not already held, in order. Returns how many were kept.
    pub fn append(&mut self, batch: Vec<LogRecord>) -> usize {
        let before = self.log.len();
        for record in batch {
            match (self.offsets, record.seq) {
                (true, Some(seq)) if self.last_seq.is_some_and(|last| seq <= last) => self.duplicates_dropped += 1,
                (true, Some(seq)) => {
                    self.last_seq = Some(seq);
                    self.log.push(record);
                }
                _ => {
                    self.received += 1;
                    self.log.push(record);
                }
            }
        }
        let kept = self.log.len() - before;
        let excess = self.log.len().saturating_sub(LOG_KEPT);
        self.log.drain(..excess);
        kept
    }

    /// Follows the log while the run is open: a thread reads `runs logs --follow`, the main thread
    /// appends what arrives, in batches. Nothing polls.
    pub fn start_follow(&mut self, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(client) = reader.client() else { return };
        let key = self.follow_key();
        if !reader.claim(&key) {
            return;
        }
        let cancel = reader.token();
        self.following = Some(cancel.clone());
        let (after, skip) = self.resume_point();
        self.follow = Follow::Running;
        let (sender, receiver) = async_channel::bounded::<LogRecord>(4096);
        FollowJob { client, machine: self.machine.clone(), id: self.id.clone(), after, skip, stop: cancel.clone(), sender }.start(cx);
        let (machine, id) = (self.machine.clone(), self.id.clone());
        cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
            let got = deliver(&this, receiver, &machine, &id, cx).await;
            let cancelled = cancel.is_cancelled();
            let pause = this
                .update(cx, |hub, cx| {
                    hub.reader.release(&key);
                    cx.notify();
                    let f = focused(hub, &machine, &id)?;
                    f.following = None;
                    f.ended(cancelled, got)
                })
                .ok()
                .flatten();
            // Dropped while the run may still be open: read its state, then start again if it still is.
            let Some(pause) = pause else { return };
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |hub, cx| {
                if let Some(f) = hub.focus.as_ref().filter(|f| f.is(&machine, &id)) {
                    f.load_meta(&mut hub.reader, cx);
                }
            });
        })
        .detach();
    }

    /// Where a follow starts: after the last position held, or, without positions, from the beginning
    /// skipping what was received. The first follow without positions reads again what the tail showed,
    /// in order, so the tail is replaced.
    fn resume_point(&mut self) -> (Option<u64>, usize) {
        if self.offsets {
            return (self.last_seq, 0);
        }
        if self.received == 0 {
            self.log.clear();
        }
        (None, self.received)
    }

    /// A follow ended. Returns the pause before reading the run's state again, when it should be followed
    /// again; `None` when it ended for good.
    fn ended(&mut self, cancelled: bool, got: usize) -> Option<Duration> {
        self.breaks = failure::read(&self.log);
        if cancelled {
            self.follow = Follow::Ended;
            return None;
        }
        let attempt = match self.follow {
            Follow::Waiting { attempt } => attempt,
            _ => 0,
        };
        // Records arrived: the connection worked, the count starts again.
        let attempt = if got > 0 { 1 } else { attempt + 1 };
        if attempt > RECONNECTS {
            self.follow = Follow::GaveUp;
            return None;
        }
        // Wanted again only if the next reading of its state says it is still open (`on_state`).
        self.follow = Follow::Waiting { attempt };
        Some(Duration::from_millis(500 * (1u64 << attempt.min(5))))
    }
}

/// A run closed (another opened, the detail closed, the app quit) stops following its log.
impl Drop for Focus {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(seq: Option<u64>, text: &str) -> LogRecord {
        LogRecord { seq, ms: 0, stream: "out".into(), text: text.into() }
    }

    #[test]
    fn with_positions_a_record_already_held_is_dropped() {
        let mut f = Focus::new(Machine::Local, "abcd".into(), true);
        f.last_seq = Some(4);
        f.log = vec![record(Some(4), "four")];
        let kept = f.append(vec![record(Some(3), "three"), record(Some(4), "four"), record(Some(5), "five"), record(Some(6), "six")]);
        assert_eq!(kept, 2);
        assert_eq!(f.log.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["four", "five", "six"]);
        assert_eq!((f.last_seq, f.duplicates_dropped), (Some(6), 2));
    }

    #[test]
    fn a_follow_that_drops_is_retried_with_a_growing_pause_then_given_up() {
        let mut f = Focus::new(Machine::Local, "abcd".into(), true);
        f.follow = Follow::Running;
        let first = f.ended(false, 0).unwrap();
        let second = f.ended(false, 0).unwrap();
        assert!(second > first);
        for _ in 2..RECONNECTS {
            assert!(f.ended(false, 0).is_some());
        }
        assert_eq!(f.ended(false, 0), None);
        assert_eq!(f.follow, Follow::GaveUp);
    }

    #[test]
    fn records_arriving_reset_the_attempts_and_a_cancel_ends_it() {
        let mut f = Focus::new(Machine::Local, "abcd".into(), true);
        f.follow = Follow::Waiting { attempt: 5 };
        assert!(f.ended(false, 10).is_some());
        assert_eq!(f.follow, Follow::Waiting { attempt: 1 });
        assert_eq!(f.ended(true, 0), None);
        assert_eq!(f.follow, Follow::Ended);
    }

    #[test]
    fn a_state_that_could_not_be_read_is_another_attempt_not_the_end() {
        let mut f = Focus::new(Machine::Remote("legion".into()), "abcd".into(), false);
        f.follow = Follow::Waiting { attempt: 1 };
        f.on_state(None);
        assert_eq!(f.follow, Follow::Waiting { attempt: 2 }, "the machine did not answer: asked again");
        assert!(f.is_live(), "and read again on the next tick");
        f.on_state(Some(true));
        assert_eq!(f.follow, Follow::Wanted);
        f.follow = Follow::Waiting { attempt: RECONNECTS };
        f.on_state(None);
        assert_eq!(f.follow, Follow::GaveUp, "bounded");
        f.follow = Follow::Wanted;
        f.on_state(None);
        assert_eq!(f.follow, Follow::Wanted, "an unknown state does not end a follow");
    }

    #[test]
    fn a_closed_run_is_not_followed_and_an_open_one_is_wanted_once() {
        let mut f = Focus::new(Machine::Local, "abcd".into(), false);
        f.on_state(Some(false));
        assert_eq!(f.follow, Follow::Idle);
        f.on_state(Some(true));
        assert_eq!(f.follow, Follow::Wanted);
        f.follow = Follow::Ended;
        f.on_state(Some(true));
        assert_eq!(f.follow, Follow::Ended, "a follow that ended for good is not started again");
    }
}
