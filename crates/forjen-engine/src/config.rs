//! The engine's settings on one machine: its role, its limits, the execution profiles it knows and the
//! adapters for what lives outside its processes. They come from the machine's `config.toml`, which a
//! person or the machine's provisioning owns; a repository cannot change them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// How a kind of work is admitted. Profiles are data: the engine knows no tool by name.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    /// False: the command is supervised and recorded but never waits (a formatter, a quick script).
    pub admitted: bool,
    /// The short lane, for work a person is waiting on: no slot, a smaller memory floor, normal priority.
    pub interactive: bool,
    pub min_workers: u32,
    pub max_workers: u32,
    /// Memory the run is expected to need whatever its width, and what each worker adds to it.
    pub memory_mb: u64,
    pub worker_memory_mb: u64,
    /// Storage the run is expected to write: on disk, and in tmpfs (which lives in memory, so it is
    /// counted against memory too). Both are held in full while the run goes: the engine measures a
    /// run's processes, not what they write.
    pub disk_mb: u64,
    pub tmpfs_mb: u64,
    /// How much its processes yield the CPU to everything else (0 to 19).
    pub nice: u8,
    /// Stop the run when its processes use no CPU for this long. Off unless set: a command that waits
    /// on a remote service is idle by design.
    pub stall_timeout_secs: Option<u64>,
    pub run_timeout_secs: Option<u64>,
    /// Environment variables that receive the number of workers the run was admitted with.
    pub worker_env: Vec<String>,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            admitted: true,
            interactive: false,
            min_workers: 1,
            max_workers: 1,
            memory_mb: 1024,
            worker_memory_mb: 0,
            disk_mb: 0,
            tmpfs_mb: 0,
            nice: 10,
            stall_timeout_secs: None,
            run_timeout_secs: None,
            worker_env: Vec::new(),
        }
    }
}

impl Profile {
    /// The memory the processes of a run of this profile reserve once admitted with `workers`.
    pub fn reservation_mb(&self, workers: u32) -> u64 {
        self.memory_mb + self.worker_memory_mb * u64::from(workers)
    }

    /// Everything of the machine's memory such a run takes: its processes and what it writes to tmpfs.
    pub fn ram_mb(&self, workers: u32) -> u64 {
        self.reservation_mb(workers) + self.tmpfs_mb
    }
}

/// The profiles every installation has. A machine may change their numbers or add its own.
pub fn builtin_profiles() -> BTreeMap<String, Profile> {
    let base = Profile::default();
    let profile = |min, max, memory_mb, worker_memory_mb| Profile { min_workers: min, max_workers: max, memory_mb, worker_memory_mb, ..base.clone() };
    BTreeMap::from([
        ("light".to_string(), Profile { admitted: false, nice: 0, memory_mb: 0, ..base.clone() }),
        ("interactive".to_string(), Profile { interactive: true, nice: 0, ..profile(1, 1, 1024, 0) }),
        ("heavy".to_string(), profile(2, 4, 4096, 0)),
        ("test-suite".to_string(), profile(1, 10, 1536, 1536)),
        ("build".to_string(), profile(1, 4, 3072, 0)),
        ("compile".to_string(), profile(1, 8, 1024, 768)),
        ("container".to_string(), profile(1, 2, 2048, 0)),
    ])
}

/// Another engine that admits work on this same machine. Its command prints the `reservations`
/// document; what it holds is counted so the two never promise the same memory twice.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub name: String,
    pub reservations: Vec<String>,
}

/// Lock files another engine also takes for its heavy work. Holding one while a heavy run of ours is
/// admitted makes the two exclude each other, whichever started first.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PeerSlots {
    pub dir: PathBuf,
    pub count: u32,
    #[serde(default = "default_slot_prefix")]
    pub prefix: String,
}

fn default_slot_prefix() -> String {
    "slot-".into()
}

/// How to handle one kind of thing a run creates outside its processes. Each command receives the
/// resource as environment (`FORJEN_RESOURCE_KIND`, `_NAME`, `_TOKEN`, `_RUN`) and runs with a deadline.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Adapter {
    /// Exits 0 only if the resource exists *and* carries the token it was registered with; exits 3 if
    /// it no longer exists. Without a probe, ownership cannot be proven and nothing is ever removed.
    pub probe: Vec<String>,
    pub release: Vec<String>,
    /// Prints what the resource occupies now, each figure with its dimension: `memory N`, `disk N`,
    /// `tmpfs N` (megabytes). A dimension the adapter cannot measure is left out.
    pub usage: Vec<String>,
    /// Prints everything of this kind that exists on the machine, one per line: its name and, after a
    /// tab, its sizes in the same form (`disk=12 tmpfs=3`). What nobody registered is reported as
    /// unowned and never removed.
    pub list: Vec<String>,
    pub timeout_secs: Option<u64>,
}

/// Another machine's FORJEN, reached through a command this machine already has.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Remote {
    /// What runs one shell command line on that machine: `["ssh", "-o", "BatchMode=yes", "builder"]`,
    /// `["orb", "-m", "ci", "sh", "-c"]`. FORJEN adds the line as one last argument, already quoted.
    pub command: Vec<String>,
    /// FORJEN on that machine.
    pub binary: String,
    /// The name that machine gives itself in its runs (their `origin`): a run brought from it is then
    /// known to have its log there.
    pub origin: String,
    /// How long an answer may take when its runs are brought here. Looking at it has no limit.
    pub timeout_secs: Option<u64>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Logs {
    /// The most one run may keep. Past it the middle is dropped: the beginning and the end stay.
    pub max_run_mb: u64,
    /// The most all logs of this machine may take. Past it the oldest finished runs lose theirs.
    pub max_total_mb: u64,
    pub keep_days: u32,
    /// Extra patterns whose matches are masked before anything is written.
    pub redact: Vec<String>,
}

impl Default for Logs {
    fn default() -> Logs {
        Logs { max_run_mb: 64, max_total_mb: 4096, keep_days: 30, redact: Vec::new() }
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// False: commands are still supervised and recorded, but nothing waits for room.
    pub enabled: bool,
    /// `workstation` or `ci`. On a dedicated CI machine there is no person to protect the CPU for, so
    /// interactive work is not held back by background reservations.
    pub role: String,
    /// Non-interactive runs at once. Sized from the machine when absent.
    pub slots: Option<u32>,
    /// Memory that stays free for the rest of the machine, for background and for interactive work.
    pub memory_floor_mb: u64,
    pub interactive_floor_mb: u64,
    /// No background run starts with more than this share of memory in swap.
    pub swap_limit: f64,
    /// Nothing starts at this much memory pressure or more, on a scale where 1 is critical. Lower it
    /// to also wait at the warning level of macOS (0.5).
    pub pressure_limit: f64,
    /// Nothing starts for this long after the kernel was seen to kill a process for memory.
    pub oom_cooldown_secs: u64,
    /// What happens when memory pressure turns critical while runs are going. `report`: it is written
    /// on their record and nothing is stopped. `shed`: when it has lasted `pressure_grace_secs` and
    /// several background runs are going, the one that started last is stopped (exit 75, a failure of
    /// the machine): the least work is lost, and what the kernel would kill instead is anyone's guess.
    pub under_pressure: String,
    pub pressure_grace_secs: u64,
    /// With more than this share of memory in tmpfs and shared segments, runs go one at a time: that
    /// memory cannot be reclaimed, and whatever fills it may not be this engine's to remove.
    pub shared_memory_limit: f64,
    pub min_disk_free_mb: u64,
    pub queue_timeout_secs: u64,
    /// `terminate`: processes of a run whose supervisor died are stopped once their ownership is
    /// proven. `report`: they are only listed.
    pub orphans: String,
    /// Days a finished run stays in the ledger. 0 keeps everything.
    pub history_days: u32,
    pub profiles: BTreeMap<String, Profile>,
    pub peers: Vec<Peer>,
    pub peer_slots: Option<PeerSlots>,
    pub resources: BTreeMap<String, Adapter>,
    /// The other machines whose history, logs and queue can be read from this one, by name.
    pub remotes: BTreeMap<String, Remote>,
    pub logs: Logs,
    /// Labels to record on every run, each read from the named environment variable when it is set.
    pub correlation: BTreeMap<String, String>,
}

/// The file the settings of the queue in `home` are read from.
pub fn settings_file(home: &Path) -> PathBuf {
    if crate::authority::is_shared(home) { crate::authority::machine_settings() } else { home.join("config.toml") }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            enabled: true,
            role: "workstation".into(),
            slots: None,
            memory_floor_mb: 4096,
            interactive_floor_mb: 3072,
            swap_limit: 0.5,
            pressure_limit: 1.0,
            oom_cooldown_secs: 120,
            under_pressure: "report".into(),
            pressure_grace_secs: 20,
            shared_memory_limit: 0.35,
            min_disk_free_mb: 2048,
            queue_timeout_secs: 1800,
            orphans: "terminate".into(),
            history_days: 365,
            profiles: BTreeMap::new(),
            peers: Vec::new(),
            peer_slots: None,
            resources: BTreeMap::new(),
            remotes: BTreeMap::new(),
            logs: Logs::default(),
            correlation: BTreeMap::new(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MachineFile {
    engine: Option<Config>,
    /// The settings of the first version, still read: `enabled`, `heavy_slots`, `min_free_mb`, `max_wait_secs`.
    admission: Option<Legacy>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Legacy {
    enabled: Option<bool>,
    heavy_slots: Option<u32>,
    min_free_mb: Option<u64>,
    max_wait_secs: Option<u64>,
}

impl Config {
    /// The settings of the queue in `home`. A missing file is the defaults; a file that does not parse
    /// is an error, because guessing the limits of a machine is how it gets saturated.
    ///
    /// Settings name commands that whoever uses the queue runs, so they are read only from a file
    /// nobody else can have written. A queue of one user keeps them in `<home>/config.toml`, which
    /// must be that user's, in a directory only they write. A queue several users share is laid out
    /// by the machine's administrator, and its settings are the administrator's too, beside the
    /// declaration: nothing inside the queue is read, however the process came to it.
    pub fn load(home: &Path) -> Result<Config, String> {
        if crate::authority::is_shared(home) {
            return Config::of_machine(&crate::authority::machine_settings(), 0);
        }
        let file = home.join("config.toml");
        Config::parse(&file, crate::authority::trusted_text(&file, crate::sys::effective_uid())?, true)
    }

    /// The settings of a queue its users share: a file that `owner` alone can have written.
    pub fn of_machine(file: &Path, owner: u32) -> Result<Config, String> {
        Config::parse(file, crate::authority::trusted_text(file, owner)?, false)
    }

    /// `environment`: whether the process may say what kind of machine this is. Not on a queue it shares.
    fn parse(file: &Path, text: Option<String>, environment: bool) -> Result<Config, String> {
        let Some(text) = text else {
            return Config::default().finish(environment);
        };
        let machine: MachineFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut config = machine.engine.unwrap_or_default();
        if let Some(old) = machine.admission {
            config.enabled = old.enabled.unwrap_or(config.enabled);
            config.slots = old.heavy_slots.or(config.slots);
            config.memory_floor_mb = old.min_free_mb.unwrap_or(config.memory_floor_mb);
            config.queue_timeout_secs = old.max_wait_secs.unwrap_or(config.queue_timeout_secs);
        }
        config.finish(environment).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Applies the environment and checks the values.
    fn finish(mut self, environment: bool) -> Result<Config, String> {
        if let Some(role) = std::env::var("FORJEN_ENGINE_ROLE").ok().filter(|_| environment) {
            self.role = role;
        }
        self.check_choices()?;
        self.check_profiles()?;
        self.check_remotes()?;
        self.check_redactions()?;
        Ok(self)
    }

    /// The settings that take one of a few words, and the grace that must be at least a second.
    fn check_choices(&self) -> Result<(), String> {
        // With none, the first figure that says "critical" would already stop a run: it takes a second look.
        if self.pressure_grace_secs == 0 {
            return Err("engine.pressure_grace_secs is 0: it is at least 1".into());
        }
        if !matches!(self.role.as_str(), "workstation" | "ci") {
            return Err(format!("engine.role is `{}`: it is `workstation` or `ci`", self.role));
        }
        if !matches!(self.under_pressure.as_str(), "report" | "shed") {
            return Err(format!("engine.under_pressure is `{}`: it is `report` or `shed`", self.under_pressure));
        }
        if !matches!(self.orphans.as_str(), "terminate" | "report") {
            return Err(format!("engine.orphans is `{}`: it is `terminate` or `report`", self.orphans));
        }
        Ok(())
    }

    fn check_profiles(&self) -> Result<(), String> {
        for (name, profile) in &self.profiles {
            if profile.min_workers == 0 || profile.max_workers < profile.min_workers || profile.nice > 19 {
                return Err(format!("engine.profiles.{name}: workers go from at least 1 up to max_workers, and nice from 0 to 19"));
            }
        }
        Ok(())
    }

    /// Each remote needs a plain name and a command; one that names no binary runs `forjen`.
    fn check_remotes(&mut self) -> Result<(), String> {
        for (name, remote) in &mut self.remotes {
            let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !plain || remote.command.is_empty() {
                return Err(format!(
                    "engine.remotes.{name}: a machine has a name of lowercase letters, digits and dashes, and the command that reaches it"
                ));
            }
            if remote.binary.is_empty() {
                remote.binary = "forjen".into();
            }
        }
        Ok(())
    }

    fn check_redactions(&self) -> Result<(), String> {
        for pattern in &self.logs.redact {
            regex::Regex::new(pattern).map_err(|e| format!("engine.logs.redact `{pattern}`: {e}"))?;
        }
        Ok(())
    }

    pub fn is_ci(&self) -> bool {
        self.role == "ci"
    }

    pub fn profile(&self, name: &str) -> Option<Profile> {
        self.profiles.get(name).cloned().or_else(|| builtin_profiles().remove(name))
    }

    pub fn profile_names(&self) -> Vec<String> {
        let mut names: Vec<String> = builtin_profiles().into_keys().chain(self.profiles.keys().cloned()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Non-interactive runs at once: a slot per four cores and per eight gigabytes unless set.
    pub fn slots_for(&self, cores: u32, total_mb: Option<u64>) -> u32 {
        let by_memory = total_mb.map_or(u32::MAX, |mb| (mb / 8192) as u32);
        self.slots.unwrap_or_else(|| (cores / 4).min(by_memory)).clamp(1, 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> Result<Config, String> {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("config.toml"), text).unwrap();
        Config::load(home.path())
    }

    #[test]
    fn settings_are_read_only_from_a_file_nobody_else_can_have_written() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("config.toml");
        let allow = |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        std::fs::write(&file, "[engine]\nslots = 7\n").unwrap();
        allow(&file, 0o644);
        assert_eq!(Config::load(home.path()).unwrap().slots, Some(7));
        // A directory, or a file, somebody else may write: the settings could be theirs.
        allow(home.path(), 0o770);
        assert!(Config::load(home.path()).unwrap_err().contains("the directory it is in"));
        allow(home.path(), 0o700);
        allow(&file, 0o664);
        assert!(Config::load(home.path()).unwrap_err().contains("writable by nobody else"));
        // A link is not followed to a file that would pass.
        let real = home.path().join("real.toml");
        std::fs::rename(&file, &real).unwrap();
        allow(&real, 0o644);
        std::os::unix::fs::symlink(&real, &file).unwrap();
        assert!(Config::load(home.path()).unwrap_err().contains("a link is not followed"));
        // And in the directory of a queue several users share nothing is read at all: its settings
        // are the administrator's, however the process came to the queue.
        crate::authority::lay_out(home.path());
        assert_eq!(settings_file(home.path()), crate::authority::machine_settings());
    }

    #[test]
    fn the_settings_of_a_shared_queue_are_the_administrators_alone() {
        use std::os::unix::fs::PermissionsExt;
        let etc = tempfile::tempdir().unwrap();
        let (file, me) = (etc.path().join("config.toml"), nix::unistd::Uid::effective().as_raw());
        std::fs::set_permissions(etc.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Config::of_machine(&file, me).unwrap().enabled, "no file is the defaults");
        std::fs::write(&file, "[engine]\nslots = 3\n[engine.remotes.ci]\ncommand = ['ssh', 'ci']\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let config = Config::of_machine(&file, me).unwrap();
        assert_eq!((config.slots, config.remotes.len()), (Some(3), 1));
        // Settings name commands every user of the queue runs: nobody but the administrator writes them.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o664)).unwrap();
        assert!(Config::of_machine(&file, me).unwrap_err().contains("writable by nobody else"));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Config::of_machine(&file, me + 1).unwrap_err().contains("must belong to the user it is for"));
        assert!(load("[engine]\npressure_grace_secs = 0\n").unwrap_err().contains("at least 1"));
    }

    #[test]
    fn a_machine_without_a_file_gets_the_defaults() {
        let config = Config::load(Path::new("/nonexistent/forjen")).unwrap();
        assert!(config.enabled && !config.is_ci());
        assert_eq!(config.profile("heavy").unwrap().reservation_mb(3), 4096);
        assert_eq!(config.profile("test-suite").unwrap().reservation_mb(3), 1536 * 4);
        assert!(!config.profile("light").unwrap().admitted && config.profile("nope").is_none());
        assert_eq!((config.slots_for(16, Some(32_768)), config.slots_for(2, Some(4096)), config.slots_for(64, None)), (4, 1, 8));
    }

    #[test]
    fn a_machine_can_change_and_add_profiles() {
        let config = load(
            "[engine]\nrole = \"ci\"\nslots = 2\n[engine.profiles.heavy]\nmin_workers = 1\nmax_workers = 2\nmemory_mb = 2048\n[engine.profiles.e2e]\nmemory_mb = 6000\nworker_env = [\"E2E_WORKERS\"]\n[engine.resources.pg]\nprobe = [\"sh\", \"probe.sh\"]\n",
        )
        .unwrap();
        assert!(config.is_ci());
        assert_eq!((config.profile("heavy").unwrap().max_workers, config.profile("e2e").unwrap().memory_mb), (2, 6000));
        assert!(config.profile_names().contains(&"e2e".to_string()) && config.profile_names().contains(&"build".to_string()));
        assert_eq!(config.resources["pg"].probe, ["sh", "probe.sh"]);
    }

    #[test]
    fn the_settings_of_the_first_version_still_apply() {
        let config = load("[admission]\nenabled = false\nheavy_slots = 3\nmin_free_mb = 900\nmax_wait_secs = 60\n").unwrap();
        assert_eq!((config.enabled, config.slots, config.memory_floor_mb, config.queue_timeout_secs), (false, Some(3), 900, 60));
    }

    #[test]
    fn a_file_that_cannot_be_trusted_is_refused() {
        assert!(load("[engine]\nrole = \"laptop\"\n").unwrap_err().contains("workstation"));
        assert!(load("[engine]\npressure_grace = 60\n").unwrap_err().contains("unknown field"));
        assert!(load("[engine.profiles.x]\nmin_workers = 4\nmax_workers = 2\n").unwrap_err().contains("workers"));
        assert!(load("[engine.logs]\nredact = [\"(\"]\n").is_err());
    }
}
