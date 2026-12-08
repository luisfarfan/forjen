//! Where a machine's one queue lives.
//!
//! Admission protects a machine only if everything that runs on it asks the same queue. So the place
//! of the queue is not something a process picks from its environment: `FORJEN_HOME`, `HOME` and
//! `XDG_STATE_HOME` differ per runner, per shell and per sandbox, and each would be one more queue
//! that cannot see the others.
//!
//! - A machine several users work on declares its queue in a file only root writes
//!   ([`SYSTEM_FILE`]). Every user of the machine queues there.
//! - Otherwise each user has one queue, in the home the user database gives them.
//! - A process may ask for a queue apart ([`ISOLATED_ENV`]): the tests of FORJEN itself, a sandbox.
//!   It is said aloud on every run, and the machine's file can forbid it.

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::sys::sha256_hex;

/// The file that names the queue of a machine. Followed only when root owns it and nobody else can write it.
pub const SYSTEM_FILE: &str = "/etc/forjen/engine.toml";
/// A directory for a queue apart from the machine's.
pub const ISOLATED_ENV: &str = "FORJEN_ISOLATED_ENGINE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Declared for every user of the machine.
    Machine,
    /// Of one user.
    User,
    /// Apart, because the process asked.
    Isolated,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Machine => "machine",
            Scope::User => "user",
            Scope::Isolated => "isolated",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Authority {
    /// The ledger, the logs and the engine's settings (`config.toml`).
    pub dir: PathBuf,
    pub scope: Scope,
}

impl Authority {
    /// What a supervisor of this queue shows in the process table, for the others to tell it apart.
    pub fn id(&self) -> String {
        queue_id(&self.dir)
    }

    /// Says a queue apart aloud: whoever reads the output of a run knows what did not count it.
    pub fn announce(&self) {
        if self.scope == Scope::Isolated {
            eprintln!(
                "forjen: queue apart at {} ({ISOLATED_ENV}): this machine's other runs are not counted, and do not count this one",
                self.dir.display()
            );
        }
    }
}

/// A name for a queue that carries no path: the same directory gives the same name to every process.
pub fn queue_id(dir: &Path) -> String {
    let real = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    sha256_hex(real.to_string_lossy().as_bytes())[..16].to_string()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SystemFile {
    /// The directory of the machine's queue.
    authority: PathBuf,
    /// `allow` (the default) or `deny`: whether a process may ask for a queue apart.
    #[serde(default)]
    isolation: String,
}

/// What decides where the queue is. Everything but the user's home comes from outside the process's
/// own environment; tests give their own.
pub struct Inputs {
    pub system_file: PathBuf,
    /// Who must own the system file for it to be followed.
    pub trusted_uid: u32,
    pub isolated: Option<OsString>,
    pub user_home: Option<PathBuf>,
}

impl Inputs {
    pub fn real() -> Inputs {
        // The home of the user database, not `$HOME`: a runner or a sandbox that moves `$HOME` is
        // still the same user on the same machine. `$HOME` is all there is for a user without an entry.
        let listed = nix::unistd::User::from_uid(nix::unistd::Uid::current()).ok().flatten().map(|user| user.dir);
        let user_home = listed.or_else(|| std::env::var_os("HOME").map(PathBuf::from)).filter(|home| home.is_absolute());
        Inputs { system_file: SYSTEM_FILE.into(), trusted_uid: 0, isolated: std::env::var_os(ISOLATED_ENV), user_home }
    }
}

fn read_system(inputs: &Inputs) -> Result<Option<SystemFile>, String> {
    let file = &inputs.system_file;
    let meta = match std::fs::metadata(file) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", file.display())),
    };
    if meta.uid() != inputs.trusted_uid || meta.mode() & 0o022 != 0 {
        // Ignoring it would quietly give every user a queue of their own: nothing runs until it is right.
        return Err(format!(
            "{} decides where every user of this machine queues: it must belong to root and be writable by nobody else. Nothing runs until it is",
            file.display()
        ));
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let system: SystemFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if !matches!(system.isolation.as_str(), "" | "allow" | "deny") {
        return Err(format!("{}: isolation is `{}`: it is `allow` or `deny`", file.display(), system.isolation));
    }
    Ok(Some(system))
}

/// True for a directory several users can keep one queue in: its group may write, and what is made
/// inside stays in that group.
pub fn is_shared(dir: &Path) -> bool {
    std::fs::metadata(dir).is_ok_and(|meta| meta.is_dir() && meta.mode() & 0o2070 == 0o2070)
}

fn machine_queue(file: &Path, dir: PathBuf) -> Result<Authority, String> {
    if !dir.is_absolute() {
        return Err(format!("{}: authority is `{}`: it is the full path of a directory", file.display(), dir.display()));
    }
    if !is_shared(&dir) {
        return Err(format!(
            "{} names {} as this machine's queue, and that is not a directory its users can share: whoever administers the machine creates it, \
             for the group that may run work here (`install -d -m 2770 -g GROUP {}`)",
            file.display(),
            dir.display(),
            dir.display()
        ));
    }
    Ok(Authority { dir, scope: Scope::Machine })
}

pub fn resolve_from(inputs: &Inputs) -> Result<Authority, String> {
    let system = read_system(inputs)?;
    if let Some(asked) = inputs.isolated.as_ref().filter(|dir| !dir.is_empty()) {
        if system.as_ref().is_some_and(|system| system.isolation == "deny") {
            return Err(format!(
                "{ISOLATED_ENV} asks for a queue apart, and {} does not allow one on this machine: every run here goes through the machine's queue",
                inputs.system_file.display()
            ));
        }
        let dir = PathBuf::from(asked);
        if !dir.is_absolute() {
            return Err(format!("{ISOLATED_ENV} is `{}`: it is the full path of a directory", dir.display()));
        }
        return Ok(Authority { dir, scope: Scope::Isolated });
    }
    if let Some(system) = system {
        return machine_queue(&inputs.system_file, system.authority);
    }
    match &inputs.user_home {
        Some(home) => Ok(Authority { dir: home.join(".local").join("state").join("forjen"), scope: Scope::User }),
        None => Err(format!(
            "this user has no home directory to keep a queue in: declare the machine's queue in {SYSTEM_FILE}, or ask for one apart with {ISOLATED_ENV}"
        )),
    }
}

/// The queue every run of this process goes through.
pub fn resolve() -> Result<Authority, String> {
    resolve_from(&Inputs::real())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Machine {
        dir: tempfile::TempDir,
    }

    impl Machine {
        fn new() -> Machine {
            Machine { dir: tempfile::tempdir().unwrap() }
        }

        fn inputs(&self, isolated: Option<&str>) -> Inputs {
            Inputs {
                system_file: self.dir.path().join("etc/engine.toml"),
                trusted_uid: nix::unistd::Uid::current().as_raw(),
                isolated: isolated.map(OsString::from),
                user_home: Some(self.dir.path().join("home")),
            }
        }

        fn declare(&self, text: &str, mode: u32) {
            let file = self.dir.path().join("etc/engine.toml");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }

        fn shared(&self, mode: u32) -> PathBuf {
            let dir = self.dir.path().join("queue");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            dir
        }
    }

    #[test]
    fn a_user_has_one_queue_wherever_the_environment_points() {
        let machine = Machine::new();
        let queue = resolve_from(&machine.inputs(None)).unwrap();
        assert_eq!((queue.dir.clone(), queue.scope), (machine.dir.path().join("home/.local/state/forjen"), Scope::User));
        // Nothing in the inputs is `FORJEN_HOME`, `HOME` or `XDG_STATE_HOME`: moving them moves nothing.
        assert_eq!(resolve_from(&machine.inputs(Some(""))).unwrap(), queue);
        let homeless = Inputs { user_home: None, ..machine.inputs(None) };
        assert!(resolve_from(&homeless).unwrap_err().contains("no home directory"));
    }

    #[test]
    fn a_machine_that_declares_its_queue_has_that_one_for_every_user() {
        let machine = Machine::new();
        let dir = machine.shared(0o2770);
        machine.declare(&format!("authority = '{}'\n", dir.display()), 0o644);
        let queue = resolve_from(&machine.inputs(None)).unwrap();
        assert_eq!((queue.dir, queue.scope), (dir.clone(), Scope::Machine));
        // Another user of the machine: another home, the same queue.
        let other = Inputs { user_home: Some("/home/someone-else".into()), ..machine.inputs(None) };
        assert_eq!(resolve_from(&other).unwrap().dir, dir);
    }

    #[test]
    fn a_declaration_anyone_could_have_written_stops_everything() {
        let machine = Machine::new();
        let dir = machine.shared(0o2770);
        let text = format!("authority = '{}'\n", dir.display());
        machine.declare(&text, 0o664);
        assert!(resolve_from(&machine.inputs(None)).unwrap_err().contains("writable by nobody else"));
        machine.declare(&text, 0o644);
        let not_root = Inputs { trusted_uid: nix::unistd::Uid::current().as_raw() + 1, ..machine.inputs(None) };
        assert!(resolve_from(&not_root).unwrap_err().contains("must belong to root"));
        // And one that cannot be followed is an error, never a reason to fall back to a queue per user.
        machine.declare("authority = 'relative/dir'\n", 0o644);
        assert!(resolve_from(&machine.inputs(None)).unwrap_err().contains("full path"));
        machine.declare("authority = '/nonexistent/forjen-queue'\n", 0o644);
        assert!(resolve_from(&machine.inputs(None)).unwrap_err().contains("not a directory its users can share"));
        machine.declare(&format!("authority = '{}'\n", machine.shared(0o755).display()), 0o644);
        assert!(resolve_from(&machine.inputs(None)).unwrap_err().contains("install -d -m 2770"));
        machine.declare("queue = '/var/lib/forjen'\n", 0o644);
        assert!(resolve_from(&machine.inputs(None)).is_err(), "a word it does not know is not skipped");
    }

    #[test]
    fn a_queue_apart_is_asked_for_by_name_and_a_machine_can_forbid_it() {
        let machine = Machine::new();
        let apart = machine.dir.path().join("sandbox");
        let asked = machine.inputs(Some(apart.to_str().unwrap()));
        assert_eq!(resolve_from(&asked).unwrap(), Authority { dir: apart.clone(), scope: Scope::Isolated });
        assert!(resolve_from(&machine.inputs(Some("relative"))).unwrap_err().contains("full path"));
        let dir = machine.shared(0o2770);
        machine.declare(&format!("authority = '{}'\n", dir.display()), 0o644);
        assert_eq!(resolve_from(&asked).unwrap().scope, Scope::Isolated, "allowed unless the machine says otherwise");
        machine.declare(&format!("authority = '{}'\nisolation = 'deny'\n", dir.display()), 0o644);
        assert!(resolve_from(&asked).unwrap_err().contains("does not allow one"));
        assert_eq!(resolve_from(&machine.inputs(None)).unwrap().scope, Scope::Machine);
        machine.declare(&format!("authority = '{}'\nisolation = 'sometimes'\n", dir.display()), 0o644);
        assert!(resolve_from(&machine.inputs(None)).unwrap_err().contains("`allow` or `deny`"));
    }

    #[test]
    fn a_queue_has_the_same_name_from_every_path_that_reaches_it() {
        let machine = Machine::new();
        let dir = machine.shared(0o700);
        let through = machine.dir.path().join("etc").join("..").join("queue");
        std::fs::create_dir_all(machine.dir.path().join("etc")).unwrap();
        assert_eq!(queue_id(&dir), queue_id(&through));
        assert_ne!(queue_id(&dir), queue_id(machine.dir.path()));
        assert_eq!(queue_id(&dir).len(), 16);
    }
}
