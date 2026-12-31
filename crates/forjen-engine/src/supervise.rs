//! The supervisor: one process per run that takes it from the request to its end.
//!
//! It registers the run, waits for its turn, starts the command, keeps its output, measures it, obeys
//! what an operator asks of it, stops it when it must end, says why it ended and cleans up after it.
//! Every step is written to the ledger as it happens, so a supervisor that dies leaves behind exactly
//! how far it got.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forjen_contract::run::{Cleanup, FailureClass, RunKind, RunState, Sample, exit};
use nix::fcntl::{Flock, FlockArg};
use rusqlite::types::ToSql;

use crate::authority::Scope;
use crate::classify::{self, Facts, OomWatch, Stop, Verdict};
use crate::config::{Config, PeerSlots, Profile};
use crate::host;
use crate::logs::Writer;
use crate::payload::{self, Exit, Launch, Meter, Payload};
use crate::redact::Redactor;
use crate::request::Request;
use crate::store::{self, Ending, RunRow, Store};
use crate::sys::{hostname, now};
use crate::{procs, queue, resources, retention};

mod turn;

use turn::Turn;

const POLL: Duration = Duration::from_millis(200);
/// How often a waiting supervisor closes the runs of supervisors that died.
const REAP_EVERY: Duration = Duration::from_secs(5);
/// How long a run that was asked to end has before it is killed.
const GRACE: Duration = Duration::from_secs(5);
const SAMPLE_EVERY: Duration = Duration::from_secs(2);
/// A run keeps at most this many samples: past it, one in two goes and the pace halves.
const MAX_SAMPLES: u32 = 512;

/// Megabytes over its reservation, beyond a quarter of it, before a run is said to hold too much.
const OVER_RESERVATION_SLACK_MB: u64 = 256;
/// One note on the machine's record per minute of critical pressure, at most.
const PRESSURE_NOTE_EVERY: f64 = 60.0;

pub struct Options {
    /// The command line that waits for the gate and then becomes the payload.
    pub shim: Vec<String>,
    /// Set when this process is asked to end.
    pub stop: Arc<AtomicBool>,
    /// Set when whoever asked for the run is no longer there.
    pub client_gone: Arc<AtomicBool>,
    /// The system hands this process the orphans of its descendants (it is a dedicated supervisor on
    /// Linux): whatever it adopted belongs to the run.
    pub adopts: bool,
    /// How the machine is measured.
    pub measure: queue::Sampler,
    /// Whose queue this is: the machine's, the user's, or one apart.
    pub scope: Scope,
}

struct Supervisor {
    store: Store,
    config: Config,
    request: Request,
    profile: Profile,
    options: Options,
    /// Held while a background run of ours is admitted, when another engine shares the machine.
    slot: Option<Flock<File>>,
}

/// A run that is going: its command, its measurements, its log and its clocks.
struct Live {
    payload: Payload,
    meter: Meter,
    log: Writer,
    began: Instant,
    held_since: Option<Instant>,
    held_total: Duration,
    next_sample: Instant,
    sample_every: Duration,
    samples: u32,
    next_orders: Instant,
    next_resources: Instant,
    /// When the run last used CPU, and how much it had used by then.
    progress: (Instant, f64),
    log_loss_reported: bool,
    /// The memory its profile reserved for its processes.
    reserved_mb: u64,
    over_reservation_reported: bool,
    /// Since when the machine has been under critical memory pressure, and up to when that time is
    /// already on the run's record.
    pressure: Option<(Instant, Instant)>,
}

/// A quarter over its reservation and the slack besides: less than that is the noise of measuring.
fn holds_too_much(reserved_mb: u64, rss_mb: u64) -> bool {
    rss_mb > reserved_mb + reserved_mb / 4 + OVER_RESERVATION_SLACK_MB
}

/// The supervised runs whose command is going.
fn going(conn: &rusqlite::Connection) -> Vec<RunRow> {
    let all = store::open_runs(conn).unwrap_or_default();
    all.into_iter().filter(|row| row.view.kind == RunKind::Supervised && matches!(row.view.state, RunState::Running | RunState::Suspended)).collect()
}

fn verdict(state: RunState, class: FailureClass, code: Option<i32>, reason: impl Into<String>) -> Verdict {
    Verdict { state, class: Some(class), exit_code: code, signal: None, reason: reason.into() }
}

fn rejected(reason: impl Into<String>) -> Verdict {
    verdict(RunState::Rejected, FailureClass::Admission, None, reason)
}

fn ledger_failed(error: String) -> Verdict {
    rejected(format!("the ledger could not be used, so the run cannot be accounted for: {error}"))
}

/// Takes one of the lock files another engine uses for its own background work.
fn lock_peer_slot(slots: &PeerSlots) -> Option<Flock<File>> {
    std::fs::create_dir_all(&slots.dir).ok()?;
    (1..=slots.count).find_map(|number| {
        let file = File::options().create(true).append(true).open(slots.dir.join(format!("{}{number}", slots.prefix))).ok()?;
        Flock::lock(file, FlockArg::LockExclusiveNonblock).ok()
    })
}

/// Moves output from the command to the log and, when asked, to the terminal. Waits up to `limit` for
/// the first piece. False when there will be no more output.
fn relay(payload: &Payload, log: &mut Writer, echo: bool, limit: Duration) -> bool {
    let mut wait = limit;
    for _ in 0..64 {
        match payload.output(wait) {
            Ok((stream, bytes)) => {
                log.write(stream, &bytes);
                if echo {
                    // The terminal may be gone; the log is what counts.
                    let _ = if stream == 0 { std::io::stdout().write_all(&bytes) } else { std::io::stderr().write_all(&bytes) };
                }
                wait = Duration::ZERO;
            }
            Err(ended) => return !ended,
        }
    }
    true
}

impl Supervisor {
    fn id(&self) -> &str {
        &self.request.id
    }

    fn home(&self) -> &Path {
        &self.request.home
    }

    fn set(&self, guard: &str, fields: &[(&str, &dyn ToSql)]) -> Result<bool, String> {
        store::update(self.store.conn(), self.id(), guard, fields)
    }

    fn event(&self, kind: &str, data: serde_json::Value) {
        let _ = store::event(self.store.conn(), self.id(), kind, data);
    }

    fn register(&self) -> Result<(), String> {
        let request = &self.request;
        let me = std::process::id() as i32;
        let mut row = RunRow::new(&request.id, &hostname(), &request.label, &request.profile);
        row.view.check = request.check.clone();
        row.view.parent = request.parent.clone();
        row.view.retry_of = request.retry_of.clone();
        row.view.attempt = request.attempt.max(1);
        row.view.priority = request.priority.clamp(-1, 2);
        row.view.exclusive = request.exclusive.clone();
        row.view.cwd = request.cwd.to_string_lossy().into_owned();
        row.view.code = request.code.clone();
        row.view.requester = request.requester.clone();
        row.view.command = request.command_digest();
        row.view.evidence_key = request.key.clone();
        row.order = row.view.requested - f64::from(row.view.priority) * crate::admit::PRIORITY_STEP;
        row.min_workers = request.min_workers;
        row.max_workers = request.max_workers;
        row.dedup_key = request.key.clone();
        row.queue_timeout = request.queue_timeout.unwrap_or(self.config.queue_timeout_secs as f64);
        row.run_timeout = request.run_timeout.or(self.profile.run_timeout_secs.map(|secs| secs as f64));
        row.stall_timeout = request.stall_timeout.or(self.profile.stall_timeout_secs.map(|secs| secs as f64));
        row.supervisor = me;
        row.supervisor_identity = procs::identity(me).unwrap_or_default();
        row.boot = host::boot_id();
        store::insert(self.store.conn(), &row)?;
        store::event(self.store.conn(), self.id(), "requested", serde_json::json!({ "profile": request.profile, "label": request.label }))
    }

    fn payload_env(&self, workers: u32) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = self.request.env.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
        env.extend([
            ("FORJEN".to_string(), "1".to_string()),
            ("FORJEN_RUN_ID".to_string(), self.request.id.clone()),
            ("FORJEN_WORKERS".to_string(), workers.to_string()),
        ]);
        if self.options.scope == Scope::Isolated {
            // What the command starts queues where the command itself does.
            env.push((crate::authority::ISOLATED_ENV.to_string(), self.home().to_string_lossy().into_owned()));
        }
        env.extend(self.profile.worker_env.iter().map(|name| (name.clone(), workers.to_string())));
        env
    }

    fn start(&mut self, workers: u32) -> Result<Live, Verdict> {
        let secrets = std::env::vars().chain(self.request.env.clone());
        let log = Writer::create(self.home(), self.id(), self.config.logs.max_run_mb, Redactor::new(&self.config.logs.redact, secrets));
        let launch = Launch {
            shim: &self.options.shim,
            argv: &self.request.argv,
            cwd: &self.request.cwd,
            env: self.payload_env(workers),
            nice: self.profile.nice,
        };
        let mut payload =
            Payload::spawn(&launch).map_err(|reason| verdict(RunState::NotStarted, FailureClass::Infrastructure, Some(exit::NOT_STARTED), reason))?;
        let adopter = self.options.adopts.then(|| std::process::id() as i32);
        let mut meter = Meter::new(payload.group, adopter);
        let fields: [(&str, &dyn ToSql); 4] =
            [("state", &"running"), ("started", &now()), ("pgid", &payload.group), ("leader_identity", &payload.identity)];
        // The command starts only once the ledger knows which processes are its own.
        if let Err(error) =
            self.set("ended IS NULL", &fields).and_then(|recorded| if recorded { Ok(()) } else { Err("the run was closed by someone else".into()) })
        {
            payload::stop_tree(&mut payload, &mut meter, Duration::ZERO, |_| {});
            return Err(ledger_failed(error));
        }
        self.event("started", serde_json::json!({ "pid": payload.group, "workers": workers }));
        payload.release();
        let at = Instant::now();
        Ok(Live {
            payload,
            meter,
            log,
            began: at,
            held_since: None,
            held_total: Duration::ZERO,
            next_sample: at + Duration::from_millis(300),
            sample_every: SAMPLE_EVERY,
            samples: 0,
            next_orders: at + Duration::from_secs(1),
            next_resources: at + Duration::from_secs(15),
            progress: (at, 0.0),
            log_loss_reported: false,
            reserved_mb: if self.profile.admitted { self.profile.reservation_mb(workers) } else { 0 },
            over_reservation_reported: false,
            pressure: None,
        })
    }

    /// Stops the run in place or lets it go on, as the operator last asked.
    fn hold(&self, live: &mut Live, wanted: bool) {
        match (wanted, live.held_since) {
            (true, None) => {
                payload::hold(&mut live.payload, &mut live.meter, true);
                live.held_since = Some(Instant::now());
                let _ = self.set("ended IS NULL", &[("state", &"suspended")]);
                self.event("suspended", serde_json::Value::Null);
            }
            (false, Some(since)) => {
                payload::hold(&mut live.payload, &mut live.meter, false);
                live.held_total += since.elapsed();
                live.held_since = None;
                live.progress.0 = Instant::now();
                let _ = self.set("ended IS NULL", &[("state", &"running")]);
                self.event("continued", serde_json::Value::Null);
            }
            _ => {}
        }
    }

    /// Why the run must stop now, if it must: an interrupt, its requester gone, an operator, its time.
    fn reason_to_stop(&self, live: &mut Live) -> Option<Stop> {
        if self.options.stop.load(Ordering::Relaxed) {
            return Some(Stop::Cancel("forjen was interrupted".into()));
        }
        if self.options.client_gone.load(Ordering::Relaxed) {
            return Some(Stop::Cancel("whoever asked for the run went away".into()));
        }
        if Instant::now() >= live.next_orders {
            live.next_orders = Instant::now() + Duration::from_secs(1);
            if let Ok(Some(row)) = store::get(self.store.conn(), self.id()) {
                if row.cancel != 0 {
                    return Some(Stop::Cancel("cancelled by an operator".into()));
                }
                self.hold(live, row.suspend);
            }
        }
        let limit = self.request.run_timeout.or(self.profile.run_timeout_secs.map(|secs| secs as f64))?;
        let held = live.held_total + live.held_since.map_or(Duration::ZERO, |since| since.elapsed());
        (live.began.elapsed().saturating_sub(held).as_secs_f64() >= limit).then_some(Stop::Timeout(limit))
    }

    /// Measures the run and the machine. Returns a stop when the run made no progress for too long.
    fn sample(&self, live: &mut Live) -> Option<Stop> {
        let conn = self.store.conn();
        let host = queue::fresh_host(conn, self.home(), &self.options.measure).ok();
        let used = live.meter.measure().map(|(_, used)| used);
        let sample = Sample {
            at: now(),
            rss_mb: used.map(|u| u.rss_mb),
            cpu_seconds: used.map(|u| u.cpu_seconds),
            processes: used.map(|u| u.processes),
            host_available_mb: host.as_ref().and_then(|h| h.available_mb),
            host_swap_mb: host.as_ref().and_then(|h| h.swap_used_mb),
            host_load: host.as_ref().and_then(|h| h.load1),
            pressure: host.as_ref().and_then(|h| h.pressure),
            host_disk_free_mb: host.as_ref().and_then(|h| h.disk_free_mb),
        };
        self.note_pressure(live, host.as_ref());
        let usage = &mut live.meter.usage;
        usage.min_host_available_mb = [usage.min_host_available_mb, sample.host_available_mb].into_iter().flatten().min();
        usage.max_host_swap_mb = [usage.max_host_swap_mb, sample.host_swap_mb].into_iter().flatten().max();
        usage.min_host_disk_free_mb = [usage.min_host_disk_free_mb, sample.host_disk_free_mb].into_iter().flatten().min();
        let _ = store::add_sample(conn, self.id(), &sample);
        let members = serde_json::to_string(&live.meter.known).unwrap_or_default();
        let _ = self.set("ended IS NULL", &[("usage", &serde_json::to_string(&live.meter.usage).unwrap_or_default()), ("members", &members)]);
        live.samples += 1;
        if live.samples >= MAX_SAMPLES {
            let _ = store::thin_samples(conn, self.id());
            live.samples /= 2;
            live.sample_every *= 2;
        }
        live.next_sample = Instant::now() + live.sample_every;
        if Instant::now() >= live.next_resources {
            resources::measure(&self.store, &self.config, self.id());
            live.next_resources = Instant::now() + Duration::from_secs(15);
        }
        self.note_over_reservation(live, used.map(|u| u.rss_mb));
        if let Some(stop) = self.gives_way_to_pressure(live) {
            return Some(stop);
        }
        self.stalled(live, used.map(|u| u.cpu_seconds))
    }

    /// A run that holds well over what its profile reserved was admitted on a wrong figure: said once,
    /// so that the profile gets corrected. Admission is not fooled meanwhile: what the run holds is
    /// already missing from the machine's available memory.
    fn note_over_reservation(&self, live: &mut Live, rss_mb: Option<u64>) {
        let Some(rss_mb) = rss_mb.filter(|_| live.reserved_mb > 0 && !live.over_reservation_reported) else {
            return;
        };
        if holds_too_much(live.reserved_mb, rss_mb) {
            live.over_reservation_reported = true;
            let detail = serde_json::json!({ "profile": self.request.profile, "reserved_mb": live.reserved_mb, "rss_mb": rss_mb });
            let _ = store::incident(self.store.conn(), Some(self.id()), "over-reservation", detail);
        }
    }

    /// Follows critical memory pressure while the run is going: when it begins and ends goes on the
    /// run's record, and once per episode on the machine's.
    fn note_pressure(&self, live: &mut Live, host: Option<&host::HostSample>) {
        let conn = self.store.conn();
        let level = host.and_then(|host| host.pressure).filter(|level| *level >= self.config.pressure_limit);
        let at = Instant::now();
        match (level, live.pressure) {
            (Some(level), None) => {
                live.pressure = Some((at, at));
                let available = host.and_then(|host| host.available_mb);
                self.event("pressure", serde_json::json!({ "level": level, "host_available_mb": available }));
                // One line for the machine, however many runs see the same episode.
                if store::claim_due(conn, "pressure_noted_at", PRESSURE_NOTE_EVERY) {
                    let going: Vec<String> = going(conn).into_iter().map(|row| row.view.id).collect();
                    let detail = serde_json::json!({ "level": level, "host_available_mb": available, "runs": going });
                    let _ = store::incident(conn, None, "pressure-while-running", detail);
                }
            }
            (Some(_), Some((since, counted))) => {
                let usage = &mut live.meter.usage;
                usage.pressure_seconds = Some(usage.pressure_seconds.unwrap_or(0.0) + (at - counted).as_secs_f64());
                live.pressure = Some((since, at));
            }
            (None, Some((since, _))) => {
                live.pressure = None;
                self.event("pressure-over", serde_json::json!({ "seconds": (at - since).as_secs_f64() }));
            }
            (None, None) => {}
        }
    }

    /// Under the `shed` policy, the stop for the run that must give way to pressure that has lasted.
    fn gives_way_to_pressure(&self, live: &Live) -> Option<Stop> {
        let lasted = live.pressure.map(|(since, _)| since.elapsed().as_secs_f64())?;
        let grace = self.config.pressure_grace_secs as f64;
        let sheds = self.config.under_pressure == "shed" && !self.profile.interactive && lasted >= grace && self.gives_way(grace);
        sheds.then_some(Stop::Pressure(lasted))
    }

    /// True when this is the run to stop: the last to start of several background runs, with nothing
    /// shed in the last `grace` seconds. Every supervisor reads the same ledger, so they agree on which
    /// one it is; and the claim makes one give way at a time, so that the pressure can be seen to ease
    /// before another does.
    fn gives_way(&self, grace: f64) -> bool {
        let conn = self.store.conn();
        let background: Vec<RunRow> =
            going(conn).into_iter().filter(|row| !self.config.profile(&row.view.profile).is_some_and(|profile| profile.interactive)).collect();
        let last = background
            .iter()
            .max_by(|a, b| a.view.started.partial_cmp(&b.view.started).unwrap_or(std::cmp::Ordering::Equal).then(a.view.id.cmp(&b.view.id)));
        background.len() > 1 && last.is_some_and(|row| row.view.id == self.id()) && store::claim_due(conn, "shed_at", grace)
    }

    fn stalled(&self, live: &mut Live, cpu: Option<f64>) -> Option<Stop> {
        let limit = self.request.stall_timeout.or(self.profile.stall_timeout_secs.map(|secs| secs as f64))?;
        let cpu = cpu?;
        if live.held_since.is_some() || cpu - live.progress.1 >= (limit * 0.05).min(1.0) {
            live.progress = (Instant::now(), cpu);
            return None;
        }
        (live.progress.0.elapsed().as_secs_f64() >= limit).then_some(Stop::Stalled(limit))
    }

    fn report_log_loss(&self, live: &mut Live) {
        if let (false, Some(error)) = (live.log_loss_reported, live.log.failed()) {
            let _ = store::incident(self.store.conn(), Some(self.id()), "log-lost", serde_json::json!({ "error": error }));
            eprintln!("forjen: the output of this run is no longer being kept: {error}");
            live.log_loss_reported = true;
        }
    }

    /// Follows the run until its leader ends or something says it must stop.
    fn watch(&self, live: &mut Live) -> Option<Stop> {
        loop {
            if !relay(&live.payload, &mut live.log, self.request.echo, POLL / 2) {
                std::thread::sleep(POLL / 2);
            }
            self.report_log_loss(live);
            if live.payload.exited().is_some() {
                return None;
            }
            if let Some(stop) = self.reason_to_stop(live) {
                return Some(stop);
            }
            if Instant::now() >= live.next_sample
                && let Some(stop) = self.sample(live)
            {
                return Some(stop);
            }
        }
    }

    /// Ends whatever is left of the run's tree and collects the rest of its output. Returns how the
    /// leader ended and whether anything survived.
    fn wind_down(&self, live: &mut Live, stopped: bool) -> (Exit, bool) {
        let echo = self.request.echo;
        let leftovers = if stopped { 0 } else { live.meter.measure().map_or(0, |(alive, _)| alive.len()) };
        if stopped || leftovers > 0 {
            let _ = self.set("ended IS NULL", &[("cleanup", &Cleanup::Cleaning.as_str())]);
        }
        if leftovers > 0 {
            // A run that ended leaves no processes behind: what its command left running is stopped.
            self.event("leftovers", serde_json::json!({ "processes": leftovers }));
        }
        let Live { payload, meter, log, .. } = live;
        let grace = if stopped { GRACE } else { Duration::from_secs(2) };
        let survivors = payload::stop_tree(payload, meter, grace, |payload| {
            relay(payload, log, echo, Duration::from_millis(20));
        });
        if !survivors.is_empty() {
            let pids: Vec<i32> = survivors.iter().map(|p| p.pid).collect();
            let _ = store::incident(self.store.conn(), Some(self.id()), "unkillable-processes", serde_json::json!({ "pids": pids }));
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (relay(payload, log, echo, Duration::from_millis(50)) || payload.exited().is_none()) {}
        (payload.exited().unwrap_or(Exit { code: None, signal: None }), !survivors.is_empty())
    }

    /// The machine as the run leaves it, next to how it found it: what changed in between is evidence.
    fn note_machine_at_the_end(&self) {
        let conn = self.store.conn();
        let Ok(host) = queue::measured_now(conn, self.home(), &self.options.measure) else {
            return;
        };
        let others = store::open_runs(conn).map(|rows| rows.iter().filter(|row| row.view.id != self.id() && row.view.memory_mb.is_some()).count());
        self.event("finished", serde_json::json!({ "host": host.reading(others.ok().map(|n| n as u32)) }));
    }

    /// Runs the command to its end and says how it ended.
    fn run(&mut self, workers: u32) -> (Verdict, bool) {
        let kernel = OomWatch::start();
        let mut live = match self.start(workers) {
            Ok(live) => live,
            Err(not_run) => return (not_run, false),
        };
        let stop = self.watch(&mut live);
        if let Some(stop) = &stop {
            self.event("stopping", serde_json::json!({ "why": format!("{stop:?}") }));
        }
        let (exit, survivors) = self.wind_down(&mut live, stop.is_some());
        let look = stop.is_none() && (exit.signal == Some(9) || exit.code == Some(137));
        let evidence = kernel.evidence(&live.meter.ever, look);
        if evidence.group_kills.unwrap_or(0) + evidence.host_kills.unwrap_or(0) > 0 {
            let detail = serde_json::json!({ "in_memory_limit": evidence.group_kills, "on_machine": evidence.host_kills, "process_of_this_run": evidence.named });
            let _ = store::incident(self.store.conn(), Some(self.id()), "oom-kill", detail);
            queue::note_oom_kill(self.store.conn(), &host::boot_id(), now());
        }
        self.note_machine_at_the_end();
        if let Some((_, counted)) = live.pressure.take() {
            // It ended with the machine still under pressure: the time since the last look counts too.
            let usage = &mut live.meter.usage;
            usage.pressure_seconds = Some(usage.pressure_seconds.unwrap_or(0.0) + counted.elapsed().as_secs_f64());
        }
        let test = self.request.test || self.request.profile == "test-suite";
        let outcome = classify::classify(&Facts { exit, stop, test, kernel: evidence });
        let summary = live.log.close();
        let fields: [(&str, &dyn ToSql); 4] = [
            ("usage", &serde_json::to_string(&live.meter.usage).unwrap_or_default()),
            ("log", &summary.state),
            ("log_bytes", &(summary.bytes as i64)),
            ("members", &"{}"),
        ];
        let _ = self.set("", &fields);
        (outcome, survivors)
    }

    /// Writes the ending, releases what the run registered and returns the exit code for the caller.
    fn close(&mut self, outcome: &Verdict, survivors: bool) -> i32 {
        let conn = self.store.conn();
        let ending =
            Ending { state: outcome.state, class: outcome.class, exit_code: outcome.exit_code, signal: outcome.signal, reason: &outcome.reason };
        let closed = store::finish(conn, self.id(), &ending);
        self.slot = None;
        let released = resources::release_for_run(&self.store, &self.config, self.home(), self.id());
        let was_cleaning = store::get(self.store.conn(), self.id()).ok().flatten().is_some_and(|row| row.view.cleanup == Cleanup::Cleaning);
        let cleanup = match (survivors || released.pending > 0, was_cleaning || released.released > 0) {
            (true, _) => Cleanup::Pending,
            (false, true) => Cleanup::Cleaned,
            (false, false) => Cleanup::None,
        };
        let _ = self.set("", &[("cleanup", &cleanup.as_str())]);
        let view = store::get(self.store.conn(), self.id()).ok().flatten().map(|row| row.view);
        if let Err(error) = &closed {
            eprintln!("forjen: the end of this run could not be written to the ledger: {error}");
        }
        let Some(view) = view else {
            return outcome.exit_code.unwrap_or(exit::REJECTED);
        };
        if self.request.echo {
            let why = if view.reason.is_empty() { String::new() } else { format!(" ({})", view.reason) };
            eprintln!(
                "forjen: {} queue={:.1}s run={:.1}s run={}{why}",
                view.state,
                view.queue_seconds,
                view.run_seconds,
                crate::admit::short(&view.id)
            );
        }
        classify::exit_code(&view)
    }

    fn drive(&mut self) -> i32 {
        if let Err(error) = self.register() {
            eprintln!("forjen: the run could not be registered: {error}");
            return exit::REJECTED;
        }
        retention::prune_when_due(&self.store, &self.config, self.home());
        resources::sweep_when_due(&self.store, &self.config, self.home());
        let (outcome, survivors) = match Turn::of(self).wait() {
            Ok(workers) => self.run(workers),
            Err(not_run) => (not_run, false),
        };
        self.close(&outcome, survivors)
    }
}

/// Supervises one run from its request to its end and returns the exit code for whoever asked.
pub fn supervise(request: Request, options: Options) -> i32 {
    let opened = Config::load(&request.home).and_then(|config| Ok((Store::open(&request.home)?, config)));
    let (store, config) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("forjen: {error}");
            return exit::REJECTED;
        }
    };
    if let Err(error) = store::bind_machine(store.conn(), &host::machine_id()) {
        eprintln!("forjen: {error}");
        return exit::REJECTED;
    }
    let known = config.profile(&request.profile);
    let unknown =
        known.is_none().then(|| format!("`{}` is not a profile of this machine: it knows {}", request.profile, config.profile_names().join(", ")));
    let mut supervisor = Supervisor { store, config, profile: known.unwrap_or_default(), request, options, slot: None };
    match unknown {
        Some(reason) => match supervisor.register() {
            Ok(()) => supervisor.close(&rejected(reason), false),
            Err(error) => {
                eprintln!("forjen: {reason} ({error})");
                exit::REJECTED
            }
        },
        None => supervisor.drive(),
    }
}

#[cfg(test)]
mod tests {
    use super::holds_too_much;

    #[test]
    fn a_run_holds_too_much_only_well_past_what_it_reserved() {
        assert!(!holds_too_much(4096, 4096));
        assert!(!holds_too_much(4096, 5376), "a quarter and the slack are allowed for");
        assert!(holds_too_much(4096, 5377));
        assert!(!holds_too_much(64, 300));
        assert!(holds_too_much(64, 400));
    }
}
