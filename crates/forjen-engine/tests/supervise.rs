//! Whole runs, from the request to the ledger, with real processes and a machine whose measurements the
//! test controls: admission is exercised deterministically, without loading the machine the tests run on.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use forjen_contract::run::{Cleanup, FailureClass, RunState, RunView};
use forjen_engine::client::Engine;
use forjen_engine::control::{self, Ask_};
use forjen_engine::host::HostSample;
use forjen_engine::queue::Sampler;
use forjen_engine::request::Request;
use forjen_engine::store::{self, Store};
use forjen_engine::{ledger, logs, procs, sys};

const GIB: u64 = 1024;

/// A machine with 16 cores and 64 GiB whose available memory the test sets.
struct Machine {
    available_mb: AtomicU64,
    /// Memory pressure in thousandths: 1000 is critical.
    pressure: AtomicU64,
}

impl Machine {
    fn new() -> Arc<Machine> {
        Arc::new(Machine { available_mb: AtomicU64::new(40 * GIB), pressure: AtomicU64::new(0) })
    }

    fn sampler(self: &Arc<Machine>) -> Sampler {
        let machine = self.clone();
        Arc::new(move |_: &Path| HostSample {
            at: sys::now(),
            boot: forjen_engine::host::boot_id(),
            cores: 16,
            load1: Some(1.0),
            total_mb: Some(64 * GIB),
            available_mb: Some(machine.available_mb.load(Ordering::Relaxed)),
            swap_used_mb: Some(0),
            disk_free_mb: Some(100 * GIB),
            pressure: Some(machine.pressure.load(Ordering::Relaxed) as f64 / 1000.0),
            ..HostSample::default()
        })
    }
}

struct Bench {
    home: tempfile::TempDir,
    machine: Arc<Machine>,
}

impl Bench {
    fn new(config: &str) -> Bench {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("config.toml"), config).unwrap();
        Bench { home, machine: Machine::new() }
    }

    fn path(&self) -> PathBuf {
        self.home.path().to_path_buf()
    }

    fn request(&self, script: &str) -> Request {
        Request {
            id: sys::new_id(),
            home: self.path(),
            label: "t".into(),
            argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
            cwd: self.path(),
            profile: "heavy".into(),
            attempt: 1,
            ..Request::default()
        }
    }

    fn engine(&self) -> Engine {
        Engine { home: self.path(), scope: forjen_engine::authority::Scope::Isolated, exe: PathBuf::from("/nonexistent/forjen") }
    }

    fn run(&self, request: &Request) -> (i32, RunView) {
        self.run_with(request, Arc::new(AtomicBool::new(false)))
    }

    fn run_with(&self, request: &Request, stop: Arc<AtomicBool>) -> (i32, RunView) {
        let finished = self.engine().run_inline(request, stop, self.machine.sampler());
        (finished.exit_code, finished.run.expect("the run reached the ledger"))
    }

    /// Runs in another thread; the result arrives when the run ends.
    fn start(self: &Arc<Bench>, request: Request) -> std::thread::JoinHandle<(i32, RunView)> {
        let bench = self.clone();
        std::thread::spawn(move || bench.run(&request))
    }

    fn store(&self) -> Store {
        Store::open(self.home.path()).unwrap()
    }

    fn view(&self, id: &str) -> Option<RunView> {
        store::get(self.store().conn(), id).unwrap().map(|row| row.view)
    }

    /// Waits until the run is in `state`.
    fn until(&self, id: &str, state: RunState) -> RunView {
        let began = Instant::now();
        loop {
            if let Some(view) = self.view(id).filter(|view| view.state == state) {
                return view;
            }
            assert!(began.elapsed() < Duration::from_secs(30), "run {id} never became {state}: {:?}", self.view(id).map(|v| (v.state, v.reason)));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn events(&self, id: &str) -> Vec<String> {
        store::events(self.store().conn(), id).unwrap().into_iter().map(|event| event.kind).collect()
    }

    fn operate(&self, action: &str, target: &str, params: serde_json::Value) -> forjen_contract::run::Operation {
        let id = sys::new_id();
        control::operate(&mut self.store(), &Ask_ { id: &id, action, target, params, actor: "test" }).unwrap()
    }
}

const ONE_SLOT: &str = "[engine]\nslots = 1\n";

fn pids_file(dir: &Path) -> PathBuf {
    dir.join("pids")
}

fn recorded_pids(file: &Path) -> Vec<i32> {
    std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(|line| line.trim().parse().ok()).collect()
}

fn none_alive(pids: &[i32]) -> bool {
    let table = procs::table().unwrap();
    pids.iter().all(|pid| table.iter().all(|p| p.pid != *pid || p.state == 'Z'))
}

#[test]
fn a_run_is_recorded_from_request_to_end_with_its_output_and_what_it_used() {
    let bench = Bench::new("");
    let mut request = bench.request("echo to-out; echo to-err 1>&2; echo workers=$FORJEN_WORKERS run=$FORJEN_RUN_ID; sleep 0.6");
    request.check = "lint".into();
    request.requester.kind = "agent".into();
    request.code.commit = "abc123".into();
    let (code, run) = bench.run(&request);
    assert_eq!((code, run.state, run.class, run.exit_code), (0, RunState::Passed, None, Some(0)));
    assert_eq!((run.workers, run.memory_mb, run.profile.as_str(), run.check.as_str()), (Some(4), Some(4096), "heavy", "lint"));
    assert_eq!((run.requester.kind.as_str(), run.code.commit.as_str(), run.cleanup), ("agent", "abc123", Cleanup::None));
    assert!(run.run_seconds >= 0.5 && run.started.is_some() && run.ended.is_some() && run.command.len() == 16);
    assert_eq!(bench.events(&run.id), ["requested", "admitted", "started", "finished", "passed"]);
    let records = logs::read(bench.home.path(), &run.id, 0);
    let lines: Vec<(&str, &str)> = records.iter().map(|r| (r.stream.as_str(), r.text.as_str())).collect();
    assert!(lines.contains(&("out", "to-out")) && lines.contains(&("err", "to-err")), "{lines:?}");
    assert!(lines.contains(&("out", format!("workers=4 run={}", run.id).as_str())));
    assert_eq!((run.log.as_str(), run.log_bytes > 0), ("kept", true));
    assert!(run.usage.peak_processes.unwrap_or(0) >= 1, "measured while it ran: {:?}", run.usage);
    let detail = ledger::show(bench.store().conn(), &run.id).unwrap();
    assert!(!detail.samples.is_empty() && detail.samples[0].host_available_mb == Some(40 * GIB));
}

#[test]
fn a_failure_is_the_codes_or_the_tests_and_a_missing_command_is_neither() {
    let bench = Bench::new("");
    let (code, run) = bench.run(&bench.request("echo broken; exit 3"));
    assert_eq!((code, run.state, run.class), (3, RunState::Failed, Some(FailureClass::Code)));
    let mut tests = bench.request("exit 1");
    tests.profile = "test-suite".into();
    let (code, run) = bench.run(&tests);
    assert_eq!((code, run.class, run.workers), (1, Some(FailureClass::Test), Some(10)));
    let (code, run) = bench.run(&bench.request("forjen-no-such-program-xyz"));
    assert_eq!((code, run.state, run.class), (127, RunState::Failed, Some(FailureClass::Infrastructure)));
    let mut nowhere = bench.request("true");
    nowhere.cwd = PathBuf::from("/nonexistent/dir");
    let (code, run) = bench.run(&nowhere);
    assert_eq!((code, run.state, run.class), (126, RunState::NotStarted, Some(FailureClass::Infrastructure)));
    assert_eq!(bench.events(&run.id), ["requested", "admitted", "not-started"]);
}

#[test]
fn a_time_limit_ends_the_whole_tree_and_is_named_as_such() {
    let bench = Bench::new("");
    let pids = pids_file(bench.home.path());
    let mut request =
        bench.request(&format!("sleep 300 & echo $! >> {0}; (trap '' TERM; sleep 300) & echo $! >> {0}; echo $$ >> {0}; sleep 300", pids.display()));
    request.run_timeout = Some(1.0);
    let began = Instant::now();
    let (code, run) = bench.run(&request);
    assert_eq!((code, run.state, run.class), (124, RunState::Interrupted, Some(FailureClass::Timeout)));
    assert!(run.reason.contains("time limit of 1s"), "{}", run.reason);
    assert!(began.elapsed() < Duration::from_secs(20));
    let recorded = recorded_pids(&pids);
    assert_eq!(recorded.len(), 3);
    assert!(none_alive(&recorded), "every process of the run is gone, including the one that ignored the request");
    assert_eq!(run.cleanup, Cleanup::Cleaned);
}

#[test]
fn an_interrupt_cancels_a_running_run_and_a_waiting_one() {
    let bench = Arc::new(Bench::new(ONE_SLOT));
    let pids = pids_file(bench.home.path());
    let running = bench.request(&format!("echo $$ >> {}; sleep 300", pids.display()));
    let stop = Arc::new(AtomicBool::new(false));
    let handle = {
        let (bench, request, stop) = (bench.clone(), running.clone(), stop.clone());
        std::thread::spawn(move || bench.run_with(&request, stop))
    };
    bench.until(&running.id, RunState::Running);
    let waiting = bench.request("echo never");
    let waiting_stop = Arc::new(AtomicBool::new(false));
    let waiting_handle = {
        let (bench, request, stop) = (bench.clone(), waiting.clone(), waiting_stop.clone());
        std::thread::spawn(move || bench.run_with(&request, stop))
    };
    let queued = bench.until(&waiting.id, RunState::Queued);
    assert_eq!(queued.reason, "heavy slots are reserved");
    waiting_stop.store(true, Ordering::Relaxed);
    let (code, run) = waiting_handle.join().unwrap();
    assert_eq!((code, run.state, run.class, run.started), (143, RunState::Cancelled, Some(FailureClass::Cancellation), None));
    stop.store(true, Ordering::Relaxed);
    let (code, run) = handle.join().unwrap();
    assert_eq!((code, run.state, run.class), (143, RunState::Cancelled, Some(FailureClass::Cancellation)));
    assert!(none_alive(&recorded_pids(&pids)));
}

#[test]
fn runs_take_turns_in_the_order_they_asked() {
    let bench = Arc::new(Bench::new(ONE_SLOT));
    let order = bench.home.path().join("order");
    let first = bench.request(&format!("echo first-start >> {0}; sleep 1; echo first-end >> {0}", order.display()));
    let second = bench.request(&format!("echo second >> {}", order.display()));
    let third = bench.request(&format!("echo third >> {}", order.display()));
    let one = bench.start(first.clone());
    bench.until(&first.id, RunState::Running);
    let two = bench.start(second.clone());
    bench.until(&second.id, RunState::Queued);
    let three = bench.start(third.clone());
    bench.until(&third.id, RunState::Queued);
    for handle in [one, two, three] {
        assert_eq!(handle.join().unwrap().0, 0);
    }
    assert_eq!(std::fs::read_to_string(&order).unwrap(), "first-start\nfirst-end\nsecond\nthird\n");
    let waited = bench.view(&second.id).unwrap();
    assert!(waited.queue_seconds >= 0.5, "{}", waited.queue_seconds);
    assert!(bench.events(&third.id).contains(&"waiting".to_string()));
}

#[test]
fn low_memory_makes_a_run_wait_and_time_alone_never_starts_it() {
    let bench = Arc::new(Bench::new("[engine]\nqueue_timeout_secs = 2\n"));
    bench.machine.available_mb.store(6 * GIB, Ordering::Relaxed);
    // Nothing of ours is running: the memory is held by something outside the queue.
    let began = Instant::now();
    let (code, run) = bench.run(&bench.request("echo should-not-run"));
    assert_eq!((code, run.state, run.class, run.started), (75, RunState::Expired, Some(FailureClass::Admission), None));
    assert!(run.reason.contains("no room within 2s: host memory headroom is below the job reservation"), "{}", run.reason);
    assert!(began.elapsed() >= Duration::from_secs(2));
    assert!(logs::read(bench.home.path(), &run.id, 0).is_empty(), "it never ran");

    // The same request starts as soon as the memory is really there.
    let patient = Bench { home: tempfile::tempdir().unwrap(), machine: bench.machine.clone() };
    let patient = Arc::new(patient);
    let request = patient.request("echo ran");
    let handle = patient.start(request.clone());
    patient.until(&request.id, RunState::Queued);
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(patient.view(&request.id).unwrap().state, RunState::Queued, "still waiting: nothing changed on the machine");
    patient.machine.available_mb.store(20 * GIB, Ordering::Relaxed);
    let (code, run) = handle.join().unwrap();
    assert_eq!((code, run.state), (0, RunState::Passed));
    assert!(run.queue_seconds >= 1.0);
}

#[test]
fn what_cannot_be_decided_or_can_never_fit_is_refused_at_once() {
    let bench = Bench::new("[engine.profiles.huge]\nmemory_mb = 900000\n");
    let mut huge = bench.request("echo no");
    huge.profile = "huge".into();
    let began = Instant::now();
    let (code, run) = bench.run(&huge);
    assert_eq!((code, run.state, run.class), (125, RunState::Rejected, Some(FailureClass::Admission)));
    assert!(run.reason.contains("the profile needs 900000 MiB"), "{}", run.reason);
    assert!(began.elapsed() < Duration::from_secs(2));

    let mut unknown = bench.request("echo no");
    unknown.profile = "nope".into();
    let (code, run) = bench.run(&unknown);
    assert_eq!((code, run.state), (125, RunState::Rejected));
    assert!(run.reason.contains("`nope` is not a profile of this machine"), "{}", run.reason);

    let blind: Sampler = Arc::new(|_: &Path| HostSample {
        at: sys::now(),
        cores: 8,
        load1: Some(1.0),
        total_mb: Some(32 * GIB),
        swap_used_mb: Some(0),
        disk_free_mb: Some(GIB * 50),
        ..HostSample::default()
    });
    // A machine of its own: a measurement is shared by every run of a ledger while it is fresh.
    let bench = Bench::new("");
    let request = bench.request("echo no");
    let finished = bench.engine().run_inline(&request, Arc::new(AtomicBool::new(false)), blind);
    let run = finished.run.unwrap();
    assert_eq!((finished.exit_code, run.state), (125, RunState::Rejected));
    assert!(run.reason.starts_with("available memory could not be measured"), "{}", run.reason);
}

#[test]
fn light_work_never_waits_and_is_still_on_the_record() {
    let bench = Arc::new(Bench::new(ONE_SLOT));
    bench.machine.available_mb.store(100, Ordering::Relaxed);
    let mut light = bench.request("echo quick");
    light.profile = "light".into();
    let (code, run) = bench.run(&light);
    assert_eq!((code, run.state, run.memory_mb, run.workers), (0, RunState::Passed, None, Some(1)));
    assert_eq!(logs::tail(bench.home.path(), &run.id, 100), "quick\n");
}

#[test]
fn an_operator_cancels_holds_and_reorders() {
    let bench = Arc::new(Bench::new(ONE_SLOT));
    let counter = bench.home.path().join("ticks");
    let ticking = bench.request(&format!("while true; do echo x >> {}; sleep 0.05; done", counter.display()));
    let handle = bench.start(ticking.clone());
    bench.until(&ticking.id, RunState::Running);
    let size = || std::fs::metadata(&counter).map_or(0, |meta| meta.len());

    assert_eq!(bench.operate("suspend", &ticking.id[..8], serde_json::Value::Null).state, "applied");
    bench.until(&ticking.id, RunState::Suspended);
    std::thread::sleep(Duration::from_millis(300));
    let held_at = size();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(size(), held_at, "stopped in place: it writes nothing");
    assert_eq!(
        forjen_engine::queue::reservations(bench.store().conn(), &forjen_engine::config::Config::default()).unwrap().workers,
        4,
        "and still holds its room"
    );

    assert_eq!(bench.operate("continue", &ticking.id[..8], serde_json::Value::Null).state, "applied");
    bench.until(&ticking.id, RunState::Running);
    std::thread::sleep(Duration::from_millis(500));
    assert!(size() > held_at);

    let late = bench.request("echo late");
    let urgent = bench.request("echo urgent");
    let late_handle = bench.start(late.clone());
    bench.until(&late.id, RunState::Queued);
    let urgent_handle = bench.start(urgent.clone());
    bench.until(&urgent.id, RunState::Queued);
    assert_eq!(bench.operate("priority", &urgent.id[..8], serde_json::json!({ "level": 2 })).state, "applied");
    assert_eq!(bench.operate("withdraw", &late.id[..8], serde_json::Value::Null).state, "applied");
    let (code, withdrawn) = late_handle.join().unwrap();
    assert_eq!((code, withdrawn.state, withdrawn.started), (143, RunState::Withdrawn, None));

    assert_eq!(bench.operate("cancel", &ticking.id[..8], serde_json::Value::Null).state, "applied");
    let (code, cancelled) = handle.join().unwrap();
    assert_eq!((code, cancelled.state), (143, RunState::Cancelled));
    assert_eq!(cancelled.reason, "cancelled by an operator");
    assert_eq!(urgent_handle.join().unwrap().0, 0);
    let kinds = bench.events(&ticking.id);
    for expected in ["suspend-requested", "suspended", "continued", "cancel-requested", "stopping", "cancelled"] {
        assert!(kinds.contains(&expected.to_string()), "{expected} missing in {kinds:?}");
    }
}

#[test]
fn a_pause_holds_new_runs_and_lets_them_go_when_it_ends() {
    let bench = Arc::new(Bench::new(""));
    assert_eq!(bench.operate("pause", "", serde_json::json!({ "minutes": 1 })).state, "applied");
    let request = bench.request("echo after-the-pause");
    let handle = bench.start(request.clone());
    let held = bench.until(&request.id, RunState::Held);
    assert_eq!(held.reason, "new admissions are paused by the operator");
    assert_eq!(bench.operate("resume", "", serde_json::Value::Null).state, "applied");
    assert_eq!(handle.join().unwrap().1.state, RunState::Passed);
}

#[test]
fn what_a_command_leaves_running_is_stopped_when_it_ends() {
    let bench = Bench::new("");
    let pids = pids_file(bench.home.path());
    let (code, run) = bench.run(&bench.request(&format!("sleep 300 & echo $! >> {}; echo done", pids.display())));
    assert_eq!((code, run.state, run.cleanup), (0, RunState::Passed, Cleanup::Cleaned));
    assert!(none_alive(&recorded_pids(&pids)));
    assert!(bench.events(&run.id).contains(&"leftovers".to_string()));
    assert_eq!(logs::tail(bench.home.path(), &run.id, 100), "done\n");
}

#[test]
fn an_exclusive_group_never_overlaps_even_with_room_to_spare() {
    let bench = Arc::new(Bench::new("[engine]\nslots = 4\n"));
    let trace = bench.home.path().join("trace");
    let member = |name: &str| {
        let mut request = bench.request(&format!("echo {name}-in >> {0}; sleep 0.7; echo {name}-out >> {0}", trace.display()));
        request.exclusive = "full-suite".into();
        request
    };
    let (a, b) = (member("a"), member("b"));
    let free = bench.request("echo free");
    let first = bench.start(a.clone());
    bench.until(&a.id, RunState::Running);
    let second = bench.start(b.clone());
    let waiting = bench.until(&b.id, RunState::Queued);
    assert!(waiting.reason.starts_with("exclusive group full-suite is busy (job "), "{}", waiting.reason);
    assert_eq!(bench.run(&free).0, 0, "a run outside the group does not wait for it");
    first.join().unwrap();
    second.join().unwrap();
    assert_eq!(std::fs::read_to_string(&trace).unwrap(), "a-in\na-out\nb-in\nb-out\n");
}

#[test]
fn a_run_that_makes_no_progress_is_stopped_only_when_asked_to_watch_for_it() {
    let bench = Bench::new("");
    let mut idle = bench.request("sleep 300");
    idle.stall_timeout = Some(1.5);
    let began = Instant::now();
    let (code, run) = bench.run(&idle);
    assert_eq!((code, run.state, run.class), (124, RunState::Interrupted, Some(FailureClass::Stalled)));
    assert!(began.elapsed() < Duration::from_secs(25), "{:?}", began.elapsed());
    let (code, _) = bench.run(&bench.request("sleep 2.5"));
    assert_eq!(code, 0, "idle by design is not stalled");
}

#[test]
fn secrets_in_the_output_never_reach_the_log() {
    let bench = Bench::new("[engine.logs]\nredact = ['ticket-[0-9]+']\n");
    let mut request = bench.request("echo \"using $SERVICE_TOKEN for ticket-4411\"; echo password=hunter22");
    request.env.insert("SERVICE_TOKEN".into(), "value-that-must-not-leak".into());
    let (_, run) = bench.run(&request);
    let text = logs::tail(bench.home.path(), &run.id, 1000);
    assert_eq!(text, "using [redacted] for [redacted]\npassword=[redacted]\n");
    let ledger_bytes = std::fs::read(bench.home.path().join(store::FILE)).unwrap();
    assert!(
        !String::from_utf8_lossy(&ledger_bytes).contains("value-that-must-not-leak"),
        "nor the ledger: the command line and its environment are not stored"
    );
}

#[test]
fn another_engine_holding_the_shared_lock_makes_background_work_wait_for_it() {
    let locks = tempfile::tempdir().unwrap();
    let bench = Arc::new(Bench::new(&format!("[engine.peer_slots]\ndir = '{}'\ncount = 1\n", locks.path().display())));
    let file = std::fs::File::options().create(true).append(true).open(locks.path().join("slot-1")).unwrap();
    let held = nix::fcntl::Flock::lock(file, nix::fcntl::FlockArg::LockExclusiveNonblock).unwrap();
    let request = bench.request("echo mine");
    let handle = bench.start(request.clone());
    let waiting = bench.until(&request.id, RunState::Queued);
    assert_eq!(waiting.reason, "heavy slots are held by another engine on this machine");
    let mut interactive = bench.request("echo quick");
    interactive.profile = "interactive".into();
    assert_eq!(bench.run(&interactive).0, 0, "the short lane does not use the shared lock");
    std::thread::sleep(std::time::Duration::from_millis(900));
    drop(held);
    assert_eq!(handle.join().unwrap().1.state, RunState::Passed);
    let waits = store::events(bench.store().conn(), &request.id).unwrap().into_iter().filter(|e| e.kind == "waiting").count();
    assert_eq!(waits, 1, "one event for the reason it waited, however many times it looked");
}

#[test]
fn a_full_disk_for_logs_is_said_and_does_not_stop_the_run() {
    let bench = Bench::new("");
    std::fs::write(bench.home.path().join("logs"), "not a directory: the log cannot be written").unwrap();
    let (code, run) = bench.run(&bench.request("echo output-with-nowhere-to-go; exit 4"));
    assert_eq!((code, run.state, run.log.as_str()), (4, RunState::Failed, "lost"));
    let incidents = store::incidents(bench.store().conn(), "run = ?1", &[&run.id]).unwrap();
    assert_eq!(incidents.iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["log-lost"]);
    let explained = ledger::explain(bench.store().conn(), &run.id).unwrap();
    assert!(explained.unknown.iter().any(|line| line.contains("the log could not be written")));
}

#[test]
fn a_run_asked_for_from_inside_a_run_uses_the_room_its_parent_holds() {
    let bench = Arc::new(Bench::new(ONE_SLOT));
    let gate = bench.home.path().join("go");
    let outer = bench.request(&format!("while [ ! -f {} ]; do sleep 0.05; done", gate.display()));
    let handle = bench.start(outer.clone());
    bench.until(&outer.id, RunState::Running);
    // This test process is not a process of the outer run: naming it as the parent proves nothing.
    let mut stranger = bench.request("echo stranger");
    stranger.parent = Some(outer.id.clone());
    stranger.queue_timeout = Some(0.5);
    let (code, run) = bench.run(&stranger);
    assert_eq!((code, run.state), (75, RunState::Expired), "the only slot is taken and nothing proves the kinship");
    // The same request with the outer run's group recorded as an ancestor of this process is its child.
    let me = std::process::id() as i32;
    let table = procs::table().unwrap();
    let above = procs::ancestors(&table, me);
    assert!(!above.is_empty() && above.iter().all(|p| p.pid != me));
    let members: std::collections::BTreeMap<i32, String> = [(above[0].pid, above[0].start.clone())].into();
    let members = serde_json::to_string(&members).unwrap();
    // The outer supervisor writes what it sees of its own processes every few seconds: a request is
    // tried again if it wrote between the two steps.
    let asked_inside = |parent: &str, script: &str| {
        let mut child = bench.request(script);
        child.parent = Some(parent.to_string());
        child.queue_timeout = Some(1.0);
        store::update(bench.store().conn(), &outer.id, "", &[("members", &members)]).unwrap();
        child
    };
    let quick = |parent: &str| (0..5).map(|_| bench.run(&asked_inside(parent, "echo child workers=$FORJEN_WORKERS"))).find(|(code, _)| *code == 0);
    let (_, run) = quick(&outer.id).expect("a run asked for from inside the outer one starts");
    assert_eq!((run.state, run.memory_mb, run.workers), (RunState::Passed, None, Some(4)), "{}", run.reason);
    assert!(bench.events(&run.id).contains(&"inherited".to_string()));

    // One that stays takes the workers of the outer run with it: the next one is not given them again.
    let staying = (0..5).find_map(|_| {
        let child = asked_inside(&outer.id, &format!("while [ ! -f {} ]; do sleep 0.05; done", gate.display()));
        let handle = bench.start(child.clone());
        let began = Instant::now();
        loop {
            match bench.view(&child.id).map(|view| view.state) {
                Some(RunState::Running) => return Some((child, handle)),
                Some(state) if state.is_final() => return None,
                _ => assert!(began.elapsed() < Duration::from_secs(20), "the inner run neither started nor ended"),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let (first, first_handle) = staying.expect("an inner run that stays starts");
    assert_eq!(bench.view(&first.id).unwrap().workers, Some(4));
    let (_, sibling) = quick(&outer.id).expect("a second inner run starts: it never waits for the run that waits for it");
    assert_eq!(sibling.workers, Some(1), "the outer run's four workers are already with the first");
    // A run inside the inner run is still inside the room of the outer one, with the inner one's workers.
    let (_, inner) = quick(&first.id).expect("a run inside a run inside a run starts");
    assert_eq!((inner.memory_mb, inner.workers), (None, Some(4)));

    std::fs::write(&gate, "").unwrap();
    assert_eq!(first_handle.join().unwrap().0, 0);
    assert_eq!(handle.join().unwrap().0, 0);
}

#[test]
fn a_run_records_the_machine_it_found_and_left_and_what_it_waited_for() {
    let bench = Arc::new(Bench::new(""));
    bench.machine.available_mb.store(5 * GIB, Ordering::Relaxed);
    let request = bench.request("echo done");
    let waiting = bench.start(request.clone());
    bench.until(&request.id, RunState::Queued);
    std::thread::sleep(Duration::from_millis(1200));
    bench.machine.available_mb.store(40 * GIB, Ordering::Relaxed);
    assert_eq!(waiting.join().unwrap().0, 0);
    let explained = ledger::explain(bench.store().conn(), &request.id).unwrap();
    let [wait] = explained.waits.as_slice() else { panic!("{:?}", explained.waits) };
    assert_eq!(wait.reason, "host memory headroom is below the job reservation");
    assert!(wait.seconds >= 1.0 && wait.seconds < 10.0, "{}", wait.seconds);
    assert!(
        explained
            .evidence
            .iter()
            .any(|line| line.starts_with("waited ") && line.ends_with("because host memory headroom is below the job reservation"))
    );
    let (found, left) = (explained.admitted_with.unwrap(), explained.ended_with.unwrap());
    assert_eq!((found.available_mb, found.other_runs, left.other_runs), (Some(40 * GIB), Some(0), Some(0)));
    assert!(explained.evidence.iter().any(|line| line.contains("MiB available when it was admitted")), "{:?}", explained.evidence);
}

#[test]
fn an_identical_run_waits_for_the_first_and_does_not_repeat_what_it_proved() {
    let bench = Arc::new(Bench::new(""));
    let count = bench.home.path().join("count");
    let proof = |seconds: &str, code: &str| {
        let mut request = bench.request(&format!("echo x >> {}; sleep {seconds}; echo 3 passed; exit {code}", count.display()));
        request.key = "repo:check:abc".into();
        request
    };
    let (first, second) = (proof("1", "0"), proof("0", "0"));
    let one = bench.start(first.clone());
    bench.until(&first.id, RunState::Running);
    let two = bench.start(second.clone());
    let waiting = bench.until(&second.id, RunState::Queued);
    assert_eq!(waiting.reason, format!("the same proof is already running (job {})", &first.id[..8]));
    assert_eq!(one.join().unwrap().0, 0);
    let (code, twin) = two.join().unwrap();
    assert_eq!((code, twin.state, twin.reused_from.as_deref(), twin.started), (0, RunState::Reused, Some(first.id.as_str()), None));
    assert_eq!(std::fs::read_to_string(&count).unwrap(), "x\n", "the work was done once");
    assert_eq!(logs::tail(bench.home.path(), &first.id, 100), "3 passed\n", "and its output is where the proof is read from");

    // A first run that fails proves nothing: the one that waited for it runs.
    let (failing, after) = (proof("1", "1"), proof("0", "0"));
    let one = bench.start(failing.clone());
    bench.until(&failing.id, RunState::Running);
    let two = bench.start(after.clone());
    bench.until(&after.id, RunState::Queued);
    assert_eq!(one.join().unwrap().0, 1);
    let (code, own) = two.join().unwrap();
    assert_eq!((code, own.state, own.reused_from), (0, RunState::Passed, None));
    assert_eq!(std::fs::read_to_string(&count).unwrap().lines().count(), 3);
}

/// Not a test of its own: the body of a client process. The tests below start this same executable
/// with `FORJEN_TEST_CLIENT` set, so that runs compete from separate processes over one ledger, on a
/// machine the test describes.
#[test]
fn client_process() {
    let Ok(text) = std::env::var("FORJEN_TEST_CLIENT") else {
        return;
    };
    let spec: serde_json::Value = serde_json::from_str(&text).unwrap();
    let word = |name: &str| spec[name].as_str().unwrap_or_default().to_string();
    let home = PathBuf::from(word("home"));
    let machine = Machine::new();
    machine.available_mb.store(spec["available_mb"].as_u64().unwrap_or(40 * GIB), Ordering::Relaxed);
    let mut request = Request {
        id: word("id"),
        home: home.clone(),
        label: word("label"),
        argv: vec!["/bin/sh".into(), "-c".into(), word("script")],
        cwd: home.clone(),
        profile: "heavy".into(),
        attempt: 1,
        ..Request::default()
    };
    request.code.repo = word("repo");
    let engine = Engine { home, scope: forjen_engine::authority::Scope::Isolated, exe: PathBuf::from("/nonexistent/forjen") };
    let finished = engine.run_inline(&request, Arc::new(AtomicBool::new(false)), machine.sampler());
    std::process::exit(finished.exit_code);
}

fn client(home: &Path, id: &str, repo: &str, script: &str) -> Child {
    let spec = serde_json::json!({ "home": home, "id": id, "label": repo, "repo": repo, "script": script });
    Command::new(std::env::current_exe().unwrap())
        .args(["client_process", "--exact", "--nocapture", "--test-threads=1"])
        .env("FORJEN_TEST_CLIENT", spec.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn processes_of_several_repositories_share_one_queue_and_never_exceed_its_slots() {
    let bench = Bench::new("[engine]\nslots = 2\n");
    let trace = bench.home.path().join("trace");
    let script = format!("echo in >> {0}; sleep 0.4; echo out >> {0}", trace.display());
    let clients: Vec<(String, Child)> = (0..6)
        .map(|n| {
            let id = sys::new_id();
            let child = client(bench.home.path(), &id, &format!("/repos/project-{}", n % 3), &script);
            (id, child)
        })
        .collect();
    for (_, mut child) in clients {
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }
    let (mut inside, mut most) = (0, 0);
    for line in std::fs::read_to_string(&trace).unwrap().lines() {
        inside += if line == "in" { 1 } else { -1 };
        most = most.max(inside);
    }
    assert_eq!((inside, most), (0, 2), "six runs from three repositories, never more than two at once");
    let runs = ledger::list(bench.store().conn(), &ledger::Filter { limit: 50, ..ledger::Filter::default() }).unwrap();
    assert_eq!(runs.iter().filter(|run| run.state == RunState::Passed).count(), 6);
    assert!(runs.iter().filter(|run| run.queue_seconds > 0.3).count() >= 4, "the others waited their turn");
    let repos: std::collections::BTreeSet<&str> = runs.iter().map(|run| run.code.repo.as_str()).collect();
    assert_eq!(repos.len(), 3);
    let project = ledger::Filter { repo: Some("project-1".into()), limit: 50, ..ledger::Filter::default() };
    assert_eq!(ledger::list(bench.store().conn(), &project).unwrap().len(), 2, "and the history can be read per repository");
}

#[test]
fn a_supervisor_process_that_dies_frees_its_place_for_the_next_run_and_its_processes_are_stopped() {
    let bench = Arc::new(Bench::new(ONE_SLOT));
    let pids = pids_file(bench.home.path());
    let doomed = sys::new_id();
    let mut process = client(bench.home.path(), &doomed, "/repos/a", &format!("echo $$ >> {}; sleep 300", pids.display()));
    bench.until(&doomed, RunState::Running);
    // Long enough for the supervisor to have written down which processes are the run's.
    std::thread::sleep(Duration::from_millis(1500));
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(process.id() as i32), nix::sys::signal::Signal::SIGKILL).unwrap();
    process.wait().unwrap();
    let recorded = recorded_pids(&pids);
    assert_eq!(recorded.len(), 1);
    assert!(!none_alive(&recorded), "the command outlived its supervisor");
    // Nobody runs a repair command: the next run in the queue finds the dead one and closes it.
    let began = Instant::now();
    let (code, next) = bench.run(&bench.request("echo next"));
    assert_eq!((code, next.state), (0, RunState::Passed));
    assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    let dead = bench.view(&doomed).unwrap();
    assert_eq!((dead.state, dead.class, dead.cleanup), (RunState::Abandoned, Some(FailureClass::Infrastructure), Cleanup::Cleaned));
    assert!(dead.reason.contains("its supervisor"), "{}", dead.reason);
    assert!(none_alive(&recorded), "its processes were its own beyond doubt, and were stopped");
    assert!(next.queue_seconds > 0.0);
}

/// Waits until `seen` is true, for as long as a run of these tests may take.
fn eventually(what: &str, seen: impl Fn() -> bool) {
    let began = Instant::now();
    while !seen() {
        assert!(began.elapsed() < Duration::from_secs(30), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn critical_pressure_while_a_run_is_going_is_on_its_record_and_stops_nothing_unless_asked() {
    let bench = Arc::new(Bench::new(""));
    // The run lasts until the test has seen the episode end: a fixed sleep could end first on a busy
    // machine, before the next look saw the pressure go.
    let gate = bench.home.path().join("pressure-over-seen");
    let request = bench.request(&format!("while [ ! -f {} ]; do sleep 0.05; done", gate.display()));
    let id = request.id.clone();
    let run = bench.start(request);
    bench.until(&id, RunState::Running);
    bench.machine.pressure.store(1000, Ordering::Relaxed);
    eventually("the pressure is seen", || bench.events(&id).contains(&"pressure".to_string()));
    eventually("the time under it is counted while it lasts", || bench.view(&id).is_some_and(|view| view.usage.pressure_seconds.is_some()));
    bench.machine.pressure.store(0, Ordering::Relaxed);
    eventually("the end of the episode is seen", || bench.events(&id).contains(&"pressure-over".to_string()));
    std::fs::write(&gate, "").unwrap();
    let (code, view) = run.join().unwrap();
    assert_eq!((code, view.state), (0, RunState::Passed), "{}", view.reason);
    assert!(view.usage.pressure_seconds.is_some_and(|secs| secs > 0.0), "{:?}", view.usage);
    let events = bench.events(&id);
    assert!(events.contains(&"pressure".to_string()) && events.contains(&"pressure-over".to_string()), "{events:?}");
    // The machine's record has the episode once, with the runs that were going.
    let noted = store::incidents(bench.store().conn(), "kind = 'pressure-while-running'", &[]).unwrap();
    assert_eq!(noted.len(), 1, "{noted:?}");
    assert_eq!(noted[0].detail["runs"], serde_json::json!([id]));
}

#[test]
fn asked_to_shed_the_last_run_to_start_gives_way_and_the_others_go_on() {
    let bench = Arc::new(Bench::new("[engine]\nunder_pressure = 'shed'\npressure_grace_secs = 1\n"));
    let (first, second) = (bench.request("sleep 6"), bench.request("sleep 30"));
    let (first_id, second_id) = (first.id.clone(), second.id.clone());
    let older = bench.start(first);
    bench.until(&first_id, RunState::Running);
    let newer = bench.start(second);
    bench.until(&second_id, RunState::Running);
    bench.machine.pressure.store(1000, Ordering::Relaxed);
    let (code, view) = newer.join().unwrap();
    assert_eq!((code, view.state, view.class), (75, RunState::Interrupted, Some(FailureClass::Infrastructure)), "{}", view.reason);
    assert!(view.reason.contains("critical memory pressure") && view.reason.contains("last run to start"), "{}", view.reason);
    // The pressure goes on, and the run that is left is not stopped for it: there is nothing to give way to.
    let (code, view) = older.join().unwrap();
    assert_eq!((code, view.state), (0, RunState::Passed), "{}", view.reason);
    assert!(view.usage.pressure_seconds.is_some_and(|secs| secs > 1.0), "{:?}", view.usage);
}
