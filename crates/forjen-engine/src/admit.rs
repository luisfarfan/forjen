//! Admission: whether a run may start now, given what the machine has, what is already promised and who
//! is ahead in the queue.
//!
//! The decision is a pure function of its inputs, so every rule is tested without a machine. Three
//! answers exist and no other: start with this many workers, wait for this reason, or refuse for this
//! reason. Time never turns a wait into a start, and a measurement that could not be taken is a refusal,
//! never room.

use crate::config::{Config, Profile};
use crate::host::HostSample;

/// A queued background run that could not start for this long makes later ones wait for it.
pub const DRAIN_AFTER: f64 = 120.0;
/// Interactive work sorts as if it had asked this many seconds earlier.
pub const INTERACTIVE_HEAD_START: f64 = 30.0;
/// One priority level outranks any waiting time.
pub const PRIORITY_STEP: f64 = 86_400.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Start(u32),
    Wait(String),
    Reject(String),
}

/// A run that holds a reservation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    pub run: String,
    pub interactive: bool,
    pub workers: u32,
    pub memory_mb: u64,
    /// What its processes already occupy: that part is no longer in the machine's available memory.
    pub occupied_mb: u64,
    /// Disk and tmpfs its profile reserves. Nobody measures what a run writes, so they are held whole.
    pub disk_mb: u64,
    pub tmpfs_mb: u64,
    pub exclusive: String,
    /// Its supervisor is gone: it will not end by itself in an orderly way.
    pub orphaned: bool,
}

/// Memory, storage and workers promised outside the runs of this queue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outside {
    /// Registered resources (containers, temporary databases), less what they already occupy: the
    /// memory of their processes, and apart their disk and their tmpfs. The three are never added up
    /// here: each is counted against what the machine has of it.
    pub resources_mb: u64,
    pub resources_disk_mb: u64,
    pub resources_tmpfs_mb: u64,
    /// The supervisor of a run that another FORJEN queue has going on this machine, when there is one.
    pub foreign_pid: i32,
    pub peers_mb: u64,
    pub peer_workers: u32,
    /// Another engine of this machine that did not say what it holds. Its share is unknown, and an
    /// unknown share is not a free one.
    pub silent_peer: bool,
}

pub struct Ask<'a> {
    pub profile: &'a Profile,
    pub min_workers: Option<u32>,
    pub max_workers: Option<u32>,
}

const HEADROOM: &str = "host memory headroom is below the job reservation";

/// The readings admission cannot do without. A missing one is named, so the refusal says what to fix.
fn measured(host: &HostSample, config: &Config) -> Result<(u64, u64, u64), String> {
    let refuse = |what: &str| format!("{what} could not be measured on this machine: admission cannot be decided");
    let total = host.total_mb.ok_or_else(|| refuse("total memory"))?;
    let available = host.available_mb.ok_or_else(|| refuse("available memory"))?;
    let swap = host.swap_used_mb.ok_or_else(|| refuse("swap in use"))?;
    if host.cpu_busy.is_none() && host.load1.is_none() {
        return Err(refuse("CPU use and load"));
    }
    if config.min_disk_free_mb > 0 && host.disk_free_mb.is_none() {
        return Err(refuse("free disk space"));
    }
    Ok((total, available, swap))
}

/// Interactive runs at once: a quarter of the cores up to four, two when the machine is already busy.
fn interactive_limit(host: &HostSample, occupied: f64, swap: u64, total: u64) -> u32 {
    let limit = (host.cores / 4).clamp(1, 4);
    let busy = occupied >= f64::from(host.cores) * 0.65 || swap as f64 >= total as f64 * 0.4;
    if busy { limit.min(2) } else { limit }
}

/// Memory so short that nothing may start, whoever is waiting for it: the kernel just killed for
/// memory, or the system says its pressure is critical.
fn critical(host: &HostSample, config: &Config) -> Option<String> {
    let since_kill = host.oom_seen_at.map(|seen| host.at - seen).filter(|age| (0.0..config.oom_cooldown_secs as f64).contains(age));
    if let Some(age) = since_kill {
        let left = config.oom_cooldown_secs as f64 - age;
        return Some(format!("critical memory pressure: the kernel killed a process for memory; waiting {left:.0}s more"));
    }
    let pressure = host.pressure.filter(|pressure| *pressure >= config.pressure_limit)?;
    Some(match (pressure >= 1.0, cfg!(target_os = "macos")) {
        (true, true) => "critical memory pressure reported by macOS".into(),
        (true, false) => "critical memory pressure: tasks are stalled waiting for memory".into(),
        (false, _) => "memory pressure is above the admission limit".into(),
    })
}

/// Storage already promised, by where it lives.
#[derive(Clone, Copy, Default)]
struct Storage {
    disk_mb: u64,
    tmpfs_mb: u64,
}

fn storage_promised(running: &[Held], outside: &Outside) -> Storage {
    Storage {
        disk_mb: running.iter().map(|held| held.disk_mb).sum::<u64>() + outside.resources_disk_mb,
        tmpfs_mb: running.iter().map(|held| held.tmpfs_mb).sum::<u64>() + outside.resources_tmpfs_mb,
    }
}

/// The conditions of the machine as a whole, before counting who holds what in memory.
fn machine_allows(host: &HostSample, config: &Config, profile: &Profile, swap: u64, total: u64, disk_promised: u64) -> Result<(), Decision> {
    let wait = |reason: &str| Err(Decision::Wait(reason.to_string()));
    if let Some(reason) = critical(host, config) {
        return Err(Decision::Wait(reason));
    }
    let ceiling = f64::from((host.cores * 2).max(2));
    if host.load1.is_some_and(|load| load > ceiling) {
        return wait("host load is above the admission limit");
    }
    // Free disk, less what is promised and not yet written, must hold the floor and what this run writes.
    if host.disk_free_mb.is_some_and(|free| free.saturating_sub(disk_promised) < config.min_disk_free_mb + profile.disk_mb) {
        return wait("disk space is below the admission limit");
    }
    if profile.interactive {
        return Ok(());
    }
    if swap as f64 > total as f64 * config.swap_limit {
        return wait("swap pressure is above the admission limit");
    }
    if host.cpu_ticks.is_some() && host.cpu_busy.is_none() {
        return wait("waiting for a fresh CPU utilization sample");
    }
    Ok(())
}

/// What is left of the machine for one more run, after what is already promised.
struct Room {
    cores: u32,
    /// Memory that must stay free for everything else.
    floor: u64,
    /// Available memory less what admitted runs, resources and other engines still claim.
    free: u64,
    /// Workers already promised, here and by other engines.
    reserving: u32,
    /// Cores in use, measured or estimated from the load.
    occupied: f64,
}

impl Room {
    fn fits(&self, profile: &Profile) -> bool {
        self.free >= self.floor + profile.memory_mb + profile.tmpfs_mb
    }

    /// Workers the CPU still has for background work: what the reservations leave, and what the
    /// measured use leaves.
    fn cpu_workers(&self) -> i64 {
        let by_reservation = i64::from(self.cores.saturating_sub((self.cores / 4).max(2)).max(1)) - i64::from(self.reserving);
        let idle_small_machine = self.cores <= 2 && self.reserving == 0 && self.occupied <= f64::from(self.cores) / 4.0;
        let by_use = if idle_small_machine { 1 } else { ((f64::from(self.cores) - self.occupied.max(f64::from(self.reserving))) as i64 - 1).max(0) };
        by_reservation.min(by_use)
    }

    /// Workers whose own memory fits, for a profile that reserves memory per worker.
    fn memory_workers(&self, profile: &Profile) -> Option<u32> {
        let budget = self.free.saturating_sub(self.floor).saturating_sub(profile.tmpfs_mb);
        let fitting = budget.saturating_sub(profile.memory_mb).checked_div(profile.worker_memory_mb)?;
        // One worker keeps a lower threshold, so a small selection still runs on a busy machine.
        Some(fitting.max(u64::from(budget >= profile.worker_memory_mb)) as u32)
    }
}

/// The short lane: how many of its places are free, or the wait when none is. On a CI machine the
/// answer is final, because nobody is there for background reservations to protect.
fn interactive_lane(
    host: &HostSample,
    config: &Config,
    running: &[Held],
    room: &Room,
    ask: &Ask<'_>,
    swap_total: (u64, u64),
) -> Result<u32, Decision> {
    let lane = interactive_limit(host, room.occupied, swap_total.0, swap_total.1);
    let taken: u32 = running.iter().filter(|held| held.interactive).map(|held| held.workers).sum();
    if taken >= lane {
        return Err(Decision::Wait("interactive slots are reserved".into()));
    }
    let places = ask.profile.max_workers.min(lane - taken);
    if !config.is_ci() {
        return Ok(places);
    }
    Err(if room.fits(ask.profile) { Decision::Start(places.min(ask.max_workers.unwrap_or(places))) } else { Decision::Wait(HEADROOM.into()) })
}

/// The width a run may take given the memory and the CPU that are left.
fn width(room: &Room, ask: &Ask<'_>, mut maximum: u32) -> Decision {
    let profile = ask.profile;
    let mut minimum = profile.min_workers;
    if let Some(wanted) = ask.min_workers.filter(|_| !profile.interactive) {
        minimum = minimum.max(wanted.min(profile.max_workers));
    }
    if let Some(fitting) = room.memory_workers(profile) {
        maximum = maximum.min(fitting);
        if maximum < minimum.min(ask.max_workers.unwrap_or(minimum)) {
            return Decision::Wait(HEADROOM.into());
        }
    }
    if let Some(cap) = ask.max_workers {
        maximum = maximum.min(cap);
        minimum = minimum.min(cap);
    }
    if !room.fits(profile) {
        return Decision::Wait(HEADROOM.into());
    }
    let workers = i64::from(maximum).min(room.cpu_workers());
    if workers < i64::from(minimum.min(room.cores.saturating_sub(2).max(1))) {
        return Decision::Wait("CPU reservations are full".into());
    }
    Decision::Start(workers as u32)
}

/// How many workers a run of this profile may start with now.
pub fn capacity(host: &HostSample, config: &Config, running: &[Held], outside: Outside, ask: &Ask<'_>) -> Decision {
    let profile = ask.profile;
    let (total, available, swap) = match measured(host, config) {
        Ok(readings) => readings,
        Err(reason) => return Decision::Reject(reason),
    };
    let cores = host.cores.max(1);
    let floor = (if profile.interactive { config.interactive_floor_mb } else { config.memory_floor_mb }).min(total / 8);
    let least = profile.ram_mb(u32::from(profile.worker_memory_mb > 0));
    if floor + least > total {
        return Decision::Reject(format!("this machine has {total} MiB of memory: the profile needs {least} MiB and {floor} MiB must stay free"));
    }
    let storage = storage_promised(running, &outside);
    if let Err(decision) = machine_allows(host, config, profile, swap, total, storage.disk_mb) {
        return decision;
    }
    if outside.silent_peer {
        return Decision::Wait("another engine on this machine did not report its reservations".into());
    }
    if outside.foreign_pid != 0 {
        // What it holds is on another queue's books: nothing here can count it, so nothing starts beside it.
        return Decision::Wait(format!(
            "another FORJEN queue has a run going on this machine (supervisor {}): two queues cannot count each other; `forjen doctor` says how to make them one",
            outside.foreign_pid
        ));
    }
    // What is in tmpfs and shared segments, what is promised to go there and what this run would add.
    let shared_full =
        host.shared_mb.is_some_and(|shared| (shared + storage.tmpfs_mb + profile.tmpfs_mb) as f64 > total as f64 * config.shared_memory_limit);
    if shared_full && !running.is_empty() {
        // Waiting with nothing running would wait for ever: what fills it may not be ours to remove.
        return Decision::Wait("tmpfs and shared memory are above the admission limit: one job at a time until it is freed".into());
    }
    // tmpfs lives in memory: what is promised to it is promised memory, counted once, here.
    let promised = running.iter().map(|held| held.memory_mb.saturating_sub(held.occupied_mb)).sum::<u64>()
        + storage.tmpfs_mb
        + outside.resources_mb
        + outside.peers_mb;
    let room = Room {
        cores,
        floor,
        free: available.saturating_sub(promised),
        reserving: running.iter().map(|held| held.workers).sum::<u32>() + outside.peer_workers,
        occupied: host.cpu_busy.map(|busy| busy * f64::from(cores)).or(host.load1).unwrap_or(0.0),
    };
    let maximum = if profile.interactive { interactive_lane(host, config, running, &room, ask, (swap, total)) } else { Ok(profile.max_workers) };
    match maximum {
        Ok(maximum) => width(&room, ask, maximum),
        Err(decision) => decision,
    }
}

/// A run waiting for its turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub run: String,
    pub profile: Profile,
    /// When it asked, moved earlier by its priority.
    pub order: f64,
    pub min_workers: Option<u32>,
    pub max_workers: Option<u32>,
    pub exclusive: String,
    /// An operator paused new admissions.
    pub held: bool,
}

impl Waiting {
    fn sort_key(&self) -> f64 {
        self.order - if self.profile.interactive { INTERACTIVE_HEAD_START } else { 0.0 }
    }

    fn ask(&self) -> Ask<'_> {
        Ask { profile: &self.profile, min_workers: self.min_workers, max_workers: self.max_workers }
    }
}

/// Everything one admission decision looks at.
pub struct Turn<'a> {
    pub host: &'a HostSample,
    pub config: &'a Config,
    pub running: Vec<Held>,
    pub queue: Vec<Waiting>,
    pub outside: Outside,
    pub slots: u32,
    pub now: f64,
}

impl Turn<'_> {
    fn slots_used(&self) -> u32 {
        self.running.iter().filter(|held| !held.interactive).count() as u32
    }

    /// Would this run fit once the background work that is running ends? Then newer background runs
    /// wait for it instead of taking, one after another, the room it needs.
    fn fits_after_drain(&self, job: &Waiting) -> bool {
        let leaving: Vec<&Held> = self.running.iter().filter(|held| !held.interactive && !held.orphaned).collect();
        if leaving.is_empty() {
            return false;
        }
        let staying: Vec<Held> = self.running.iter().filter(|held| held.interactive || held.orphaned).cloned().collect();
        let mut host = self.host.clone();
        host.available_mb = host.available_mb.map(|free| free + leaving.iter().map(|held| held.occupied_mb).sum::<u64>());
        matches!(capacity(&host, self.config, &staying, self.outside, &job.ask()), Decision::Start(_))
    }

    /// The answer for `me`. Runs ahead that cannot start are skipped; one ahead that can start goes first.
    pub fn decide(&self, me: &str) -> Decision {
        let mut queue: Vec<&Waiting> = self.queue.iter().collect();
        queue.sort_by(|a, b| a.sort_key().total_cmp(&b.sort_key()).then_with(|| a.run.cmp(&b.run)));
        let mut draining = false;
        for job in queue {
            let ours = job.run == me;
            if let Some(answer) = self.consider(job, ours, &mut draining) {
                return answer;
            }
        }
        Decision::Wait("waiting for a job with higher priority".into())
    }

    /// The answer one queued run produces for the run that asks, or nothing when it is skipped.
    fn consider(&self, job: &Waiting, ours: bool, draining: &mut bool) -> Option<Decision> {
        let wait = |reason: String| ours.then_some(Decision::Wait(reason));
        if job.held {
            return wait("new admissions are paused by the operator".into());
        }
        if let Some(holder) = self.running.iter().find(|held| !job.exclusive.is_empty() && held.exclusive == job.exclusive) {
            return wait(format!("exclusive group {} is busy (job {})", job.exclusive, short(&holder.run)));
        }
        match capacity(self.host, self.config, &self.running, self.outside, &job.ask()) {
            Decision::Start(_) if *draining && !job.profile.interactive => wait("waiting for running jobs to release capacity for older work".into()),
            Decision::Start(_) if !job.profile.interactive && self.slots_used() >= self.slots => wait("heavy slots are reserved".into()),
            Decision::Start(workers) if ours => Some(Decision::Start(workers)),
            Decision::Start(_) => Some(Decision::Wait(format!("waiting for job {}, which is ahead in the queue", short(&job.run)))),
            answer if ours => Some(answer),
            _ => {
                if !job.profile.interactive && self.now - job.order >= DRAIN_AFTER && self.fits_after_drain(job) {
                    *draining = true;
                }
                None
            }
        }
    }
}

pub fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::builtin_profiles;
    use crate::host::CpuTicks;

    const GIB: u64 = 1024;

    /// An idle 18-core machine with 48 GiB, measured twice.
    fn host() -> HostSample {
        HostSample {
            cores: 18,
            load1: Some(4.0),
            total_mb: Some(48 * GIB),
            available_mb: Some(35 * GIB),
            swap_used_mb: Some(0),
            disk_free_mb: Some(100 * GIB),
            cpu_ticks: Some(CpuTicks { total: 2, idle: 1, source: "proc".into() }),
            cpu_busy: Some(0.2),
            ..HostSample::default()
        }
    }

    fn profile(name: &str) -> Profile {
        builtin_profiles().remove(name).unwrap()
    }

    fn ask(profile: &Profile) -> Ask<'_> {
        Ask { profile, min_workers: None, max_workers: None }
    }

    fn held(run: &str, name: &str, workers: u32) -> Held {
        let p = profile(name);
        Held { run: run.into(), interactive: p.interactive, workers, memory_mb: p.reservation_mb(workers), ..Held::default() }
    }

    fn decide(host: &HostSample, config: &Config, running: &[Held], name: &str) -> Decision {
        capacity(host, config, running, Outside::default(), &ask(&profile(name)))
    }

    fn wait(reason: &str) -> Decision {
        Decision::Wait(reason.into())
    }

    #[test]
    fn an_idle_machine_admits_every_profile_at_its_width() {
        let config = Config::default();
        assert_eq!(decide(&host(), &config, &[], "heavy"), Decision::Start(4));
        assert_eq!(decide(&host(), &config, &[], "interactive"), Decision::Start(1));
        assert_eq!(decide(&host(), &config, &[], "test-suite"), Decision::Start(10));
    }

    #[test]
    fn a_measurement_that_could_not_be_taken_is_a_refusal_never_room() {
        let config = Config::default();
        for (name, broken) in [
            ("available memory", HostSample { available_mb: None, ..host() }),
            ("total memory", HostSample { total_mb: None, ..host() }),
            ("swap in use", HostSample { swap_used_mb: None, ..host() }),
            ("CPU use and load", HostSample { cpu_busy: None, load1: None, cpu_ticks: None, ..host() }),
            ("free disk space", HostSample { disk_free_mb: None, ..host() }),
        ] {
            for kind in ["heavy", "interactive", "test-suite"] {
                let Decision::Reject(reason) = decide(&broken, &config, &[], kind) else {
                    panic!("{name}: {kind} was not refused");
                };
                assert!(reason.starts_with(name), "{reason}");
            }
        }
        let unmeasured_disk_is_fine_when_not_required = Config { min_disk_free_mb: 0, ..Config::default() };
        assert_eq!(
            decide(&HostSample { disk_free_mb: None, ..host() }, &unmeasured_disk_is_fine_when_not_required, &[], "heavy"),
            Decision::Start(4)
        );
    }

    #[test]
    fn low_memory_makes_work_wait_however_long_it_has_waited_and_whoever_uses_the_memory() {
        let config = Config::default();
        // 7 GiB available: the floor (4) plus a heavy reservation (4) do not fit. Nothing of ours runs.
        let tight = HostSample { available_mb: Some(7 * GIB), ..host() };
        assert_eq!(decide(&tight, &config, &[], "heavy"), wait(HEADROOM));
        let job = Waiting {
            run: "aaaaaaaa1".into(),
            profile: profile("heavy"),
            order: 0.0,
            min_workers: None,
            max_workers: None,
            exclusive: String::new(),
            held: false,
        };
        for waited in [0.0, 61.0, 3600.0, 86_400.0] {
            let turn = Turn {
                host: &tight,
                config: &config,
                running: Vec::new(),
                queue: vec![job.clone()],
                outside: Outside::default(),
                slots: 2,
                now: waited,
            };
            assert_eq!(turn.decide("aaaaaaaa1"), wait(HEADROOM), "after {waited}s");
        }
        // One interactive job may use a gigabyte of that floor; one megabyte less and it waits too.
        let floor = HostSample { available_mb: Some(4 * GIB), ..host() };
        assert_eq!(decide(&floor, &config, &[], "interactive"), Decision::Start(1));
        assert_eq!(decide(&HostSample { available_mb: Some(4 * GIB - 1), ..host() }, &config, &[], "interactive"), wait(HEADROOM));
    }

    #[test]
    fn a_job_that_can_never_fit_this_machine_is_refused_at_once() {
        let small = HostSample { total_mb: Some(4 * GIB), available_mb: Some(3 * GIB), cores: 4, ..host() };
        let Decision::Reject(reason) = decide(&small, &Config::default(), &[], "heavy") else { panic!("not refused") };
        assert!(reason.contains("4096 MiB of memory"), "{reason}");
        assert_eq!(decide(&small, &Config::default(), &[], "interactive"), Decision::Start(1));
    }

    #[test]
    fn load_swap_pressure_and_disk_each_hold_background_work() {
        let config = Config::default();
        assert_eq!(decide(&HostSample { load1: Some(37.0), ..host() }, &config, &[], "interactive"), wait("host load is above the admission limit"));
        let swapping = HostSample { swap_used_mb: Some(25 * GIB), ..host() };
        assert_eq!(decide(&swapping, &config, &[], "heavy"), wait("swap pressure is above the admission limit"));
        assert_eq!(decide(&swapping, &config, &[], "interactive"), Decision::Start(1), "a person is waiting on it");
        let warned = HostSample { pressure: Some(0.5), ..host() };
        assert_eq!(decide(&warned, &config, &[], "heavy"), Decision::Start(4), "a warning is not critical: the reservations decide");
        let stricter = Config { pressure_limit: 0.5, ..Config::default() };
        assert_eq!(decide(&warned, &stricter, &[], "heavy"), wait("memory pressure is above the admission limit"));
        let full = HostSample { disk_free_mb: Some(100), ..host() };
        assert_eq!(decide(&full, &config, &[], "heavy"), wait("disk space is below the admission limit"));
        assert_eq!(decide(&full, &config, &[], "interactive"), wait("disk space is below the admission limit"));
    }

    #[test]
    fn critical_memory_pressure_holds_every_profile_until_it_passes() {
        let config = Config::default();
        let critical = HostSample { pressure: Some(1.0), ..host() };
        for name in ["heavy", "interactive", "test-suite"] {
            let Decision::Wait(reason) = decide(&critical, &config, &[], name) else { panic!("{name} started under critical pressure") };
            assert!(reason.starts_with("critical memory pressure"), "{reason}");
        }
        // A kill by the kernel holds everything for the cooldown, counted from when it was seen.
        let killed = |ago: f64| HostSample { at: 1000.0, oom_kills: Some(3), oom_seen_at: Some(1000.0 - ago), ..host() };
        for name in ["heavy", "interactive"] {
            assert_eq!(
                decide(&killed(20.0), &config, &[], name),
                wait("critical memory pressure: the kernel killed a process for memory; waiting 100s more")
            );
        }
        assert_eq!(decide(&killed(120.0), &config, &[], "heavy"), Decision::Start(4), "the cooldown is over");
        assert_eq!(
            decide(&HostSample { oom_kills: Some(3), ..host() }, &config, &[], "heavy"),
            Decision::Start(4),
            "a count nobody saw rise says nothing about now"
        );
    }

    #[test]
    fn memory_that_cannot_be_reclaimed_makes_runs_go_one_at_a_time() {
        let config = Config::default();
        let full = HostSample { shared_mb: Some(20 * GIB), ..host() };
        assert_eq!(decide(&full, &config, &[], "heavy"), Decision::Start(4), "with nothing running one may start, or the queue would never move");
        let one = Held { run: "a".into(), workers: 1, memory_mb: 1024, ..Held::default() };
        let Decision::Wait(reason) = decide(&full, &config, std::slice::from_ref(&one), "heavy") else { panic!("two at a time") };
        assert!(reason.starts_with("tmpfs and shared memory are above the admission limit"), "{reason}");
        let below = HostSample { shared_mb: Some(16 * GIB), ..host() };
        assert!(matches!(decide(&below, &config, &[one], "heavy"), Decision::Start(_)));
    }

    #[test]
    fn nothing_starts_beside_a_run_of_a_queue_this_one_cannot_count() {
        let config = Config::default();
        let other = Outside { foreign_pid: 4242, ..Outside::default() };
        for name in ["heavy", "interactive", "test-suite"] {
            let Decision::Wait(reason) = capacity(&host(), &config, &[], other, &ask(&profile(name))) else { panic!("{name} started beside it") };
            assert!(reason.starts_with("another FORJEN queue has a run going on this machine (supervisor 4242)"), "{reason}");
        }
        assert_eq!(decide(&host(), &config, &[], "heavy"), Decision::Start(4));
    }

    #[test]
    fn memory_disk_and_tmpfs_are_each_counted_against_their_own_measurement() {
        let config = Config::default();
        let one = Held { run: "a".into(), workers: 1, memory_mb: 1024, occupied_mb: 1024, ..Held::default() };
        let running = std::slice::from_ref(&one);
        let heavy = profile("heavy");
        let answer = |host: &HostSample, outside: Outside, profile: &Profile| capacity(host, &config, running, outside, &ask(profile));
        // A database of 30 GiB on disk takes no memory: memory is as free as it was.
        let on_disk = Outside { resources_disk_mb: 30 * GIB, ..Outside::default() };
        assert_eq!(answer(&host(), on_disk, &heavy), Decision::Start(4));
        // It takes disk: with it promised, what is left is under the floor.
        let small_disk = HostSample { disk_free_mb: Some(31 * GIB), ..host() };
        assert_eq!(answer(&small_disk, Outside::default(), &heavy), Decision::Start(4));
        assert_eq!(answer(&small_disk, on_disk, &heavy), wait("disk space is below the admission limit"));
        // A profile that writes to disk needs its own room there, beyond the floor.
        let writer = Profile { disk_mb: 40 * GIB, ..heavy.clone() };
        assert_eq!(answer(&small_disk, Outside::default(), &writer), wait("disk space is below the admission limit"));
        assert_eq!(answer(&HostSample { disk_free_mb: Some(64 * GIB), ..host() }, Outside::default(), &writer), Decision::Start(4));
        // The same megabytes promised to tmpfs are memory: they leave no room, and nothing on disk changes.
        let tight = HostSample { available_mb: Some(12 * GIB), ..host() };
        assert_eq!(answer(&tight, Outside::default(), &heavy), Decision::Start(4));
        assert_eq!(answer(&tight, Outside { resources_tmpfs_mb: 6 * GIB, ..Outside::default() }, &heavy), wait(HEADROOM));
        assert_eq!(answer(&tight, Outside { resources_disk_mb: 6 * GIB, ..Outside::default() }, &heavy), Decision::Start(4));
        // tmpfs that is promised counts toward the share of memory that cannot be reclaimed, as what is
        // already there does, and so does what the asking profile would add.
        let half_full = HostSample { shared_mb: Some(14 * GIB), ..host() };
        assert_eq!(answer(&half_full, Outside::default(), &heavy), Decision::Start(4));
        let promised = Outside { resources_tmpfs_mb: 4 * GIB, ..Outside::default() };
        let Decision::Wait(reason) = answer(&half_full, promised, &heavy) else { panic!("promised tmpfs was not counted") };
        assert!(reason.starts_with("tmpfs and shared memory"), "{reason}");
        let Decision::Wait(reason) = answer(&half_full, Outside::default(), &Profile { tmpfs_mb: 4 * GIB, ..heavy.clone() }) else {
            panic!("the profile's own tmpfs was not counted")
        };
        assert!(reason.starts_with("tmpfs and shared memory"), "{reason}");
        // What a running profile reserves in tmpfs is held whole, in memory and in the share.
        let writing = Held { tmpfs_mb: 6 * GIB, ..one.clone() };
        assert_eq!(capacity(&tight, &config, &[writing], Outside::default(), &ask(&heavy)), wait(HEADROOM));
        // A profile whose memory and tmpfs can never fit is refused, not queued for ever.
        let impossible = Profile { tmpfs_mb: 45 * GIB, ..heavy };
        assert!(matches!(capacity(&host(), &config, &[], Outside::default(), &ask(&impossible)), Decision::Reject(_)));
    }

    #[test]
    fn measured_cpu_decides_when_the_load_average_lags() {
        let config = Config::default();
        let unsampled = HostSample { cpu_busy: None, ..host() };
        assert_eq!(decide(&unsampled, &config, &[], "heavy"), wait("waiting for a fresh CPU utilization sample"));
        let idle_despite_load = HostSample { load1: Some(20.0), cpu_busy: Some(0.05), ..host() };
        assert_eq!(decide(&idle_despite_load, &config, &[], "heavy"), Decision::Start(4));
        let saturated = HostSample { cpu_busy: Some(1.0), ..host() };
        assert_eq!(decide(&saturated, &config, &[], "heavy"), wait("CPU reservations are full"));
        assert_eq!(decide(&saturated, &config, &[], "interactive"), wait("CPU reservations are full"));
        let no_counter = HostSample { cpu_ticks: None, cpu_busy: None, ..host() };
        assert_eq!(decide(&no_counter, &config, &[], "heavy"), Decision::Start(4), "the load average stands in, and it is said so");
    }

    #[test]
    fn reservations_count_only_what_a_run_has_not_occupied_yet() {
        let config = Config::default();
        let tight = HostSample { available_mb: Some(12 * GIB), ..host() };
        let fresh = held("r1", "heavy", 4);
        assert_eq!(decide(&tight, &config, std::slice::from_ref(&fresh), "heavy"), Decision::Start(4), "12 - 4 promised leaves the 8 needed");
        let tighter = HostSample { available_mb: Some(11 * GIB), ..host() };
        assert_eq!(decide(&tighter, &config, std::slice::from_ref(&fresh), "heavy"), wait(HEADROOM));
        let settled = Held { occupied_mb: 3 * GIB, ..fresh };
        assert_eq!(decide(&tighter, &config, &[settled], "heavy"), Decision::Start(4), "3 of its 4 GiB are already out of the available memory");
    }

    #[test]
    fn resources_and_other_engines_count_as_promised_memory() {
        let config = Config::default();
        let tight = HostSample { available_mb: Some(15 * GIB), ..host() };
        let p = profile("heavy");
        let with = |outside| capacity(&tight, &config, &[], outside, &ask(&p));
        assert_eq!(with(Outside::default()), Decision::Start(4));
        assert_eq!(with(Outside { resources_mb: 8 * GIB, ..Outside::default() }), wait(HEADROOM), "a registered 8 GiB database");
        assert_eq!(with(Outside { peers_mb: 8 * GIB, ..Outside::default() }), wait(HEADROOM), "another engine's reservations");
        assert_eq!(with(Outside { peer_workers: 12, ..Outside::default() }), Decision::Start(2), "another engine's workers");
        let silent = with(Outside { silent_peer: true, ..Outside::default() });
        assert_eq!(
            silent,
            wait("another engine on this machine did not report its reservations"),
            "an engine that does not answer holds an unknown share"
        );
    }

    #[test]
    fn test_workers_fit_the_memory_they_use() {
        let config = Config::default();
        let p = profile("test-suite");
        let at = |available_gib: f64| HostSample { available_mb: Some((available_gib * 1024.0) as u64), ..host() };
        assert_eq!(decide(&at(15.0), &config, &[], "test-suite"), Decision::Start(6));
        assert_eq!(decide(&at(11.3), &config, &[], "test-suite"), Decision::Start(3));
        assert_eq!(
            capacity(&at(11.3), &config, &[], Outside::default(), &Ask { profile: &p, min_workers: Some(4), max_workers: None }),
            wait(HEADROOM)
        );
        assert_eq!(decide(&at(5.6), &config, &[], "test-suite"), Decision::Start(1), "a small selection still runs");
        assert_eq!(
            capacity(&host(), &config, &[], Outside::default(), &Ask { profile: &p, min_workers: None, max_workers: Some(4) }),
            Decision::Start(4)
        );
    }

    #[test]
    fn a_minimum_width_gates_and_never_exceeds_the_profile() {
        let config = Config::default();
        let p = profile("heavy");
        let wide = Ask { profile: &p, min_workers: Some(8), max_workers: None };
        assert_eq!(capacity(&host(), &config, &[], Outside::default(), &wide), Decision::Start(4));
        // Twelve of the fourteen workers this machine gives to background work are taken.
        let busy = [Held { workers: 12, ..Held::default() }];
        assert_eq!(
            capacity(&host(), &config, &busy, Outside::default(), &Ask { profile: &p, min_workers: Some(4), max_workers: None }),
            wait("CPU reservations are full")
        );
        assert_eq!(capacity(&host(), &config, &busy, Outside::default(), &ask(&p)), Decision::Start(2));
    }

    #[test]
    fn the_interactive_lane_is_shared_and_a_ci_machine_keeps_it_under_background_load() {
        let config = Config::default();
        let ci = Config { role: "ci".into(), ..Config::default() };
        let lane_full: Vec<Held> = (0..4).map(|n| held(&format!("i{n}"), "interactive", 1)).collect();
        assert_eq!(decide(&host(), &config, &lane_full, "interactive"), wait("interactive slots are reserved"));
        assert_eq!(decide(&host(), &ci, &lane_full, "interactive"), wait("interactive slots are reserved"));
        let saturated = HostSample { cpu_busy: Some(1.0), ..host() };
        assert_eq!(decide(&saturated, &config, &[], "interactive"), wait("CPU reservations are full"));
        assert_eq!(decide(&saturated, &ci, &[], "interactive"), Decision::Start(1));
        assert_eq!(decide(&HostSample { available_mb: Some(GIB), ..saturated.clone() }, &ci, &[], "interactive"), wait(HEADROOM));
        assert_eq!(decide(&HostSample { load1: Some(40.0), ..saturated }, &ci, &[], "interactive"), wait("host load is above the admission limit"));
    }

    fn waiting(run: &str, name: &str, order: f64) -> Waiting {
        Waiting { run: run.into(), profile: profile(name), order, min_workers: None, max_workers: None, exclusive: String::new(), held: false }
    }

    fn turn<'a>(host: &'a HostSample, config: &'a Config, running: Vec<Held>, queue: Vec<Waiting>) -> Turn<'a> {
        Turn { host, config, running, queue, outside: Outside::default(), slots: 1, now: 1000.0 }
    }

    #[test]
    fn the_queue_is_first_come_among_those_that_can_start() {
        let (host, config) = (host(), Config::default());
        let queue = vec![waiting("bbbbbbbbb", "heavy", 900.0), waiting("aaaaaaaaa", "heavy", 950.0)];
        let t = turn(&host, &config, Vec::new(), queue);
        assert_eq!(t.decide("bbbbbbbbb"), Decision::Start(4));
        assert_eq!(t.decide("aaaaaaaaa"), wait("waiting for job bbbbbbbb, which is ahead in the queue"));
        assert_eq!(turn(&host, &config, Vec::new(), Vec::new()).decide("unknown"), wait("waiting for a job with higher priority"));
    }

    #[test]
    fn a_full_slot_holds_background_work_and_not_the_interactive_lane() {
        let (host, config) = (host(), Config::default());
        let queue = vec![waiting("heavy0001", "heavy", 900.0), waiting("inter0001", "interactive", 950.0)];
        let t = turn(&host, &config, vec![held("run000001", "heavy", 4)], queue);
        assert_eq!(t.decide("heavy0001"), wait("heavy slots are reserved"));
        assert_eq!(t.decide("inter0001"), Decision::Start(1), "an older job blocked on a slot does not block it");
    }

    #[test]
    fn priority_outranks_waiting_and_interactive_work_gets_a_head_start() {
        let (host, config) = (host(), Config::default());
        let urgent = Waiting { order: 990.0 - PRIORITY_STEP, ..waiting("urgent001", "heavy", 0.0) };
        let t = turn(&host, &config, Vec::new(), vec![waiting("older0001", "heavy", 900.0), urgent]);
        assert_eq!(t.decide("urgent001"), Decision::Start(4));
        let t = turn(&host, &config, Vec::new(), vec![waiting("heavy0001", "heavy", 980.0), waiting("inter0001", "interactive", 1000.0)]);
        assert_eq!(t.decide("inter0001"), Decision::Start(1), "asked 20 s later, sorts 10 s earlier");
        let t = turn(&host, &config, Vec::new(), vec![waiting("heavy0001", "heavy", 960.0), waiting("inter0001", "interactive", 1000.0)]);
        assert_eq!(t.decide("inter0001"), wait("waiting for job heavy000, which is ahead in the queue"), "work that waited longer goes first");
    }

    #[test]
    fn an_exclusive_group_admits_one_and_does_not_block_the_others() {
        let (host, config) = (host(), Config { slots: Some(4), ..Config::default() });
        let member = |run: &str, order| Waiting { exclusive: "api-suite".into(), ..waiting(run, "test-suite", order) };
        let running = vec![Held { exclusive: "api-suite".into(), orphaned: true, ..held("holder001", "test-suite", 2) }];
        let mut t = turn(&host, &config, running, vec![member("member001", 900.0), waiting("other0001", "heavy", 950.0)]);
        t.slots = 4;
        assert_eq!(t.decide("member001"), wait("exclusive group api-suite is busy (job holder00)"), "an orphan still holds its group");
        assert_eq!(t.decide("other0001"), Decision::Start(4));
        t.running.clear();
        assert_eq!(t.decide("member001"), Decision::Start(10));
    }

    #[test]
    fn a_pause_holds_new_admissions() {
        let (host, config) = (host(), Config::default());
        let paused = Waiting { held: true, ..waiting("paused001", "heavy", 900.0) };
        let t = turn(&host, &config, Vec::new(), vec![paused, waiting("later0001", "heavy", 950.0)]);
        assert_eq!(t.decide("paused001"), wait("new admissions are paused by the operator"));
        assert_eq!(t.decide("later0001"), Decision::Start(4), "a run that is not held is not blocked by one that is");
    }

    #[test]
    fn an_old_blocked_run_makes_newer_background_work_wait_for_the_room_it_needs() {
        let config = Config { slots: Some(4), ..Config::default() };
        // 9 GiB available, a suite running that occupies 6 of the 12 it reserved.
        let host = HostSample { available_mb: Some(15 * GIB), ..host() };
        let suite = Held { occupied_mb: 6 * GIB, ..held("suite0001", "test-suite", 7) };
        let big = Waiting { min_workers: Some(8), ..waiting("old000001", "test-suite", 800.0) };
        let small = waiting("new000001", "test-suite", 990.0);
        let mut t = turn(&host, &config, vec![suite.clone()], vec![big.clone(), small.clone()]);
        t.slots = 4;
        assert_eq!(t.decide("old000001"), wait(HEADROOM));
        assert_eq!(t.decide("new000001"), wait("waiting for running jobs to release capacity for older work"));
        let mut t = turn(&host, &config, vec![suite.clone()], vec![big.clone(), waiting("inter0001", "interactive", 995.0)]);
        t.slots = 4;
        assert_eq!(t.decide("inter0001"), Decision::Start(1), "the short lane does not wait for the drain");
        let young = Waiting { order: 950.0, ..big.clone() };
        let mut t = turn(&host, &config, vec![suite.clone()], vec![young, small.clone()]);
        t.slots = 4;
        assert_eq!(t.decide("new000001"), Decision::Start(2), "a run that waited under two minutes holds nobody");
        let mut t = turn(&host, &config, vec![Held { orphaned: true, ..suite }], vec![big, small]);
        t.slots = 4;
        assert_eq!(t.decide("new000001"), Decision::Start(2), "an orphan will not drain: waiting for it would starve the queue");
    }
}
