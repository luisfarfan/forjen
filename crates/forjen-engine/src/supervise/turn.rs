//! The wait of a run for its turn: from its request until it may start, or until it ends without
//! having run.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use forjen_contract::run::{FailureClass, RunState};

use super::{POLL, REAP_EVERY, Supervisor, ledger_failed, lock_peer_slot, rejected, verdict};
use crate::admit::{Decision, Outside};
use crate::authority::Authority;
use crate::classify::Verdict;
use crate::host::{self, HostSample};
use crate::store::{self, RunRow};
use crate::sys::now;
use crate::{procs, queue, reconcile};

/// How many runs deep a run may be inside the one that holds the room it uses.
const NESTING: usize = 8;

/// What one look at the queue says.
enum Step {
    Go(u32),
    Wait(String),
}

pub struct Turn<'a> {
    run: &'a mut Supervisor,
    /// The identical run this one has been waiting for.
    twin: Option<String>,
}

impl<'a> Turn<'a> {
    pub fn of(run: &'a mut Supervisor) -> Turn<'a> {
        Turn { run, twin: None }
    }

    /// A reason to stop waiting that has nothing to do with room.
    fn told_to_leave(&self) -> Result<Option<Verdict>, String> {
        let cancelled = |reason: &str| Some(verdict(RunState::Cancelled, FailureClass::Cancellation, None, reason));
        if self.run.options.stop.load(Ordering::Relaxed) {
            return Ok(cancelled("forjen was interrupted while the run waited"));
        }
        if self.run.options.client_gone.load(Ordering::Relaxed) {
            return Ok(cancelled("whoever asked for the run went away while it waited"));
        }
        Ok(match store::get(self.run.store.conn(), self.run.id())?.map(|row| row.cancel) {
            Some(1) => cancelled("cancelled by an operator while it waited"),
            Some(2) => Some(verdict(RunState::Withdrawn, FailureClass::Cancellation, None, "withdrawn from the queue by an operator")),
            _ => None,
        })
    }

    /// Records why the run waits, once per reason and not once per look: `?2` is the reason being set.
    fn note_wait(&self, reason: &str) -> Result<(), String> {
        if self
            .run
            .set("ended IS NULL AND state IN ('requested', 'queued', 'held') AND reason != ?2", &[("state", &"queued"), ("reason", &reason)])?
        {
            self.run.event("waiting", serde_json::json!({ "reason": reason }));
        }
        Ok(())
    }

    /// One attempt. With another engine on the machine, a background run also takes one of its locks
    /// first, so that the two engines never both run background work in the same room.
    fn try_admit(&mut self, host: &HostSample, outside: Outside) -> Result<Decision, String> {
        let shared = self.run.config.peer_slots.clone().filter(|_| !self.run.profile.interactive);
        if let (Some(slots), None) = (&shared, &self.run.slot) {
            let glance = queue::turn(self.run.store.conn(), &self.run.config, host, outside)?.decide(self.run.id());
            if matches!(glance, Decision::Start(_)) {
                self.run.slot = lock_peer_slot(slots);
                if self.run.slot.is_none() {
                    let reason = "heavy slots are held by another engine on this machine";
                    self.note_wait(reason)?;
                    return Ok(Decision::Wait(reason.into()));
                }
            }
        }
        let id = self.run.request.id.clone();
        let decision = queue::attempt(&mut self.run.store, &self.run.config, host, outside, &id)?;
        if !matches!(decision, Decision::Start(_)) {
            self.run.slot = None;
        }
        Ok(decision)
    }

    /// The run that asked for this one, when this process descends from one of its processes and it
    /// holds a reservation: what it asks for runs inside the room it already has. Waiting for room of
    /// its own would wait for the very run that is waiting for it.
    fn holding_parent(&self) -> Option<RunRow> {
        let conn = self.run.store.conn();
        let live = |row: &RunRow| matches!(row.view.state, RunState::Running | RunState::Admitted);
        let parent = store::get(conn, self.run.request.parent.as_deref()?).ok()??;
        // The room is held by the nearest run above that was given some: a run inside a run inside a run.
        let mut holder = parent.clone();
        for _ in 0..NESTING {
            if !live(&holder) || holder.view.memory_mb.is_some() {
                break;
            }
            holder = store::get(conn, holder.view.parent.as_deref()?).ok()??;
        }
        let holds = live(&parent) && live(&holder) && holder.view.memory_mb.is_some();
        if !holds || holder.boot != host::boot_id() {
            return None;
        }
        let table = procs::table()?;
        let above = procs::ancestors(&table, std::process::id() as i32);
        let theirs = |p: &&procs::Proc| p.group == holder.group || holder.members.get(&p.pid).is_some_and(|start| *start == p.start);
        above.iter().any(theirs).then_some(parent)
    }

    /// Starts inside the room of the run that asked for it, with the workers that run has left: what
    /// its other runs took is not given twice. A run that finds none left gets one, so that it never
    /// waits for the run that is waiting for it.
    fn inherit(&mut self, parent: &RunRow, widest: u32) -> Result<u32, Verdict> {
        let (id, total) = (self.run.request.id.clone(), parent.view.workers.unwrap_or(1));
        let taken = "SELECT COALESCE(SUM(workers), 0) FROM runs WHERE parent = ?1 AND id != ?2 AND ended IS NULL AND memory_mb IS NULL AND state IN ('admitted', 'running')";
        let admitted = self.run.store.atomically(|conn| {
            let taken: u32 = conn.query_row(taken, rusqlite::params![parent.view.id, id], |row| row.get(0)).map_err(|e| e.to_string())?;
            let workers = widest.min(total.saturating_sub(taken)).max(1);
            store::update(conn, &id, "ended IS NULL", &[("state", &"admitted"), ("admitted", &now()), ("workers", &workers)])?;
            store::event(conn, &id, "inherited", serde_json::json!({ "parent": parent.view.id, "workers": workers, "of": total }))?;
            Ok(workers)
        });
        admitted.map_err(ledger_failed)
    }

    fn admit_without_waiting(&self, workers: u32) -> Result<u32, Verdict> {
        self.run.set("ended IS NULL", &[("state", &"admitted"), ("admitted", &now()), ("workers", &workers)]).map_err(ledger_failed)?;
        Ok(workers)
    }

    /// Another open run that is proving the same thing and asked first. This one waits for it instead
    /// of doing the same work at the same time.
    fn earlier_twin(&self) -> Result<Option<String>, String> {
        if self.run.request.key.is_empty() {
            return Ok(None);
        }
        let conn = self.run.store.conn();
        let Some(mine) = store::get(conn, self.run.id())? else {
            return Ok(None);
        };
        let first = "ended IS NULL AND dedup_key = ?1 AND id != ?2 AND (requested < ?3 OR (requested = ?3 AND id < ?2))";
        let twins = store::select(conn, first, &[&self.run.request.key, &self.run.request.id, &mine.view.requested])?;
        Ok(twins
            .into_iter()
            .filter(|row| same_content(&mine.view.code, &row.view.code))
            .map(|row| row.view.id)
            .find(|id| Some(id) != self.run.request.parent.as_ref()))
    }

    /// The end of a run that never had to run: the twin it waited for passed, on the same content.
    fn proved_by(&self, twin: &str) -> Option<Verdict> {
        let conn = self.run.store.conn();
        let (twin_row, mine) = (store::get(conn, twin).ok()??, store::get(conn, self.run.id()).ok()??);
        if twin_row.view.state != RunState::Passed || !same_content(&mine.view.code, &twin_row.view.code) {
            return None;
        }
        let _ = self.run.set("ended IS NULL", &[("reused_from", &twin)]);
        let reason = format!("run {} proved the same while this one waited", crate::admit::short(twin));
        Some(Verdict { state: RunState::Reused, class: None, exit_code: Some(0), signal: None, reason })
    }

    /// One look at whether the run may start.
    fn step(&mut self) -> Result<Step, Verdict> {
        if let Some(other) = self.earlier_twin().map_err(ledger_failed)? {
            let reason = format!("the same proof is already running (job {})", crate::admit::short(&other));
            self.note_wait(&reason).map_err(ledger_failed)?;
            self.twin = Some(other);
            return Ok(Step::Wait(reason));
        }
        if let Some(verdict) = self.twin.take().and_then(|other| self.proved_by(&other)) {
            return Err(verdict);
        }
        let widest = self.run.request.max_workers.unwrap_or(self.run.profile.max_workers).clamp(1, self.run.profile.max_workers.max(1));
        if !self.run.config.enabled || !self.run.profile.admitted {
            return self.admit_without_waiting(widest).map(Step::Go);
        }
        if let Some(parent) = self.holding_parent() {
            return self.inherit(&parent, widest).map(Step::Go);
        }
        let host = queue::fresh_host(self.run.store.conn(), self.run.home(), &self.run.options.measure).map_err(ledger_failed)?;
        let mut outside = queue::peers(self.run.store.conn(), &self.run.config);
        let queue = Authority { dir: self.run.home().to_path_buf(), scope: self.run.options.scope };
        outside.foreign_pid = queue::foreign(self.run.store.conn(), &self.run.config, &queue).first().map_or(0, |run| run.pid);
        match self.try_admit(&host, outside).map_err(ledger_failed)? {
            Decision::Start(workers) => Ok(Step::Go(workers)),
            Decision::Reject(reason) => Err(rejected(reason)),
            Decision::Wait(reason) => Ok(Step::Wait(reason)),
        }
    }

    /// Waits for room. Returns the number of workers the run may use, or how it ended without running.
    pub fn wait(mut self) -> Result<u32, Verdict> {
        let began = Instant::now();
        let limit = Duration::from_secs_f64(self.run.request.queue_timeout.unwrap_or(self.run.config.queue_timeout_secs as f64).max(0.0));
        let mut reaped: Option<Instant> = None;
        let mut said = String::new();
        loop {
            if let Some(leave) = self.told_to_leave().map_err(ledger_failed)? {
                return Err(leave);
            }
            let waiting_for = match self.step()? {
                Step::Go(workers) => return Ok(workers),
                Step::Wait(reason) => reason,
            };
            // Whoever asked sees why nothing is happening yet, instead of a silent terminal: once per reason.
            if waiting_for != said && !waiting_for.is_empty() {
                eprintln!("forjen: {} is waiting for room: {waiting_for} (run {})", self.run.request.label, crate::admit::short(self.run.id()));
                said.clone_from(&waiting_for);
            }
            if reaped.is_none_or(|at| at.elapsed() >= REAP_EVERY) {
                let _ = reconcile::dead_runs(&self.run.store, &self.run.config, self.run.home(), None, std::process::id() as i32);
                crate::resources::sweep_when_due(&self.run.store, &self.run.config, self.run.home());
                reaped = Some(Instant::now());
            }
            if began.elapsed() >= limit {
                let reason = format!("no room within {:.0}s: {waiting_for}", limit.as_secs_f64());
                return Err(verdict(RunState::Expired, FailureClass::Admission, None, reason));
            }
            std::thread::sleep(POLL);
        }
    }
}

/// Whether two runs proved the same content: one commit, and the same uncommitted changes (both clean, or
/// both with one known snapshot). A key alone is a person's word for "the same work"; it never makes one
/// tree's pass another tree's. Two runs outside any repository have no content to compare: their key is
/// all there is.
pub(crate) fn same_content(a: &forjen_contract::run::CodeState, b: &forjen_contract::run::CodeState) -> bool {
    if a.commit.is_empty() && b.commit.is_empty() {
        return true;
    }
    a.commit == b.commit && a.dirty == b.dirty && (!a.dirty || (!a.snapshot.is_empty() && a.snapshot == b.snapshot))
}

#[cfg(test)]
mod content_tests {
    use super::same_content;
    use forjen_contract::run::CodeState;

    #[test]
    fn a_pass_is_another_runs_only_on_the_same_content() {
        let at = |commit: &str, dirty: bool, snapshot: &str| CodeState {
            commit: commit.into(),
            dirty,
            snapshot: snapshot.into(),
            worktree: "/w/a".into(),
            ..Default::default()
        };
        let other_tree = CodeState { worktree: "/w/b".into(), ..at("c1", false, "") };
        assert!(same_content(&at("c1", false, ""), &other_tree), "one commit, clean, in another worktree: the same content");
        assert!(!same_content(&at("c1", false, ""), &at("c2", false, "")), "another commit");
        assert!(!same_content(&at("c1", true, "s1"), &at("c1", false, "")), "uncommitted changes against none");
        assert!(!same_content(&at("c1", true, "s1"), &at("c1", true, "s2")), "other uncommitted changes");
        assert!(same_content(&at("c1", true, "s1"), &at("c1", true, "s1")));
        assert!(!same_content(&at("c1", true, ""), &at("c1", true, "")), "changes nobody read cannot be compared");
        assert!(same_content(&at("", false, ""), &at("", false, "")), "no repository on either side: the key decides");
        assert!(!same_content(&at("c1", false, ""), &at("", false, "")));
    }
}
