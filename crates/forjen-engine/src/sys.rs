//! Small pieces every part of the engine needs: time, identifiers, digests and running a system tool
//! with a deadline.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

/// Unix seconds. Compared across processes, so it is the wall clock: a sample from the future is
/// treated as stale, which makes a clock step heal itself at the next measurement.
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A new identifier: 32 hex characters from the system's random source.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes));
    if read.is_err() {
        // No random source: unique on this machine is still enough for a local ledger.
        let seed = format!("{}-{}-{:?}", std::process::id(), now(), Instant::now());
        return sha256_hex(seed.as_bytes())[..32].to_string();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The permissions of what the engine creates in a queue's directory: for its user alone, or for the
/// users of a queue the machine shares.
///
/// In a shared queue its users write one ledger, and each writes the logs of its own runs for the
/// others to read. Nobody writes inside what belongs to a run of another user, and in the areas
/// nobody removes or renames what another user made (they carry the sticky bit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modes {
    /// The ledger: every member writes it.
    pub ledger: u32,
    /// A file of one run: its user writes it, the others read it.
    pub file: u32,
    /// A directory where every member makes things (`logs/`, `tmp/`).
    pub area: u32,
    /// The directory of one run.
    pub run: u32,
}

pub fn modes(queue: &Path) -> Modes {
    if crate::authority::is_shared(queue) {
        Modes { ledger: 0o660, file: 0o640, area: 0o3770, run: 0o2750 }
    } else {
        Modes { ledger: 0o600, file: 0o600, area: 0o700, run: 0o700 }
    }
}

/// A directory held open. What is made, opened or removed through it is in that directory, whatever
/// becomes of the path that led there, and a link is never followed: in a queue several users write,
/// one of them cannot send another's writes or removals anywhere else.
pub struct Dir(std::os::fd::OwnedFd);

fn mode_bits(mode: u32) -> nix::sys::stat::Mode {
    nix::sys::stat::Mode::from_bits_truncate(mode as nix::libc::mode_t)
}

impl Dir {
    /// The queue's own directory: the way to it is the administrator's, or the user's.
    pub fn open(path: &Path) -> std::io::Result<Dir> {
        use nix::fcntl::OFlag;
        Ok(Dir(nix::fcntl::open(path, OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC, mode_bits(0))?))
    }

    /// A directory that is in this one already.
    pub fn enter(&self, name: &str) -> std::io::Result<Dir> {
        use nix::fcntl::OFlag;
        let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        Ok(Dir(nix::fcntl::openat(&self.0, name, flags, mode_bits(0))?))
    }

    /// The directory `name` in this one, made with `mode` (whatever the umask says) when it is not there.
    pub fn make(&self, name: &str, mode: u32) -> std::io::Result<Dir> {
        let made = match nix::sys::stat::mkdirat(&self.0, name, mode_bits(mode)) {
            Ok(()) => true,
            Err(nix::errno::Errno::EEXIST) => false,
            Err(error) => return Err(error.into()),
        };
        let dir = self.enter(name)?;
        if made {
            nix::sys::stat::fchmod(&dir.0, mode_bits(mode))?;
        }
        Ok(dir)
    }

    /// The user the directory belongs to.
    pub fn owner(&self) -> std::io::Result<u32> {
        Ok(nix::sys::stat::fstat(&self.0)?.st_uid)
    }

    /// The directory of one run: made now, or the one this user made before. One that somebody else
    /// put in its place is refused: what a run writes goes where its user decided.
    pub fn own(&self, name: &str, mode: u32) -> std::io::Result<Dir> {
        let dir = self.make(name, mode)?;
        if dir.owner()? != effective_uid() {
            return Err(std::io::Error::other(format!("`{name}` was made by another user: nothing is written through it")));
        }
        Ok(dir)
    }

    pub fn has(&self, name: &str) -> bool {
        nix::sys::stat::fstatat(&self.0, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW).is_ok()
    }

    /// Bytes of the entry `name` itself: of a link, not of what it points to.
    pub fn size(&self, name: &str) -> Option<u64> {
        let stat = nix::sys::stat::fstatat(&self.0, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW).ok()?;
        u64::try_from(stat.st_size).ok()
    }

    /// When the entry `name` itself was last written, in seconds since the epoch. `.` is this directory.
    pub fn modified(&self, name: &str) -> Option<f64> {
        let stat = nix::sys::stat::fstatat(&self.0, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW).ok()?;
        Some(stat.st_mtime as f64 + stat.st_mtime_nsec as f64 / 1e9)
    }

    fn file(&self, name: &str, flags: nix::fcntl::OFlag, mode: u32) -> std::io::Result<File> {
        use nix::fcntl::OFlag;
        use std::os::unix::fs::PermissionsExt;
        let fresh = !self.has(name);
        let file = File::from(nix::fcntl::openat(&self.0, name, flags | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC, mode_bits(mode))?);
        if fresh && flags.contains(OFlag::O_CREAT) {
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        Ok(file)
    }

    /// Opens a file to add to, creating it with `mode` whatever the umask says.
    pub fn append(&self, name: &str, mode: u32) -> std::io::Result<File> {
        use nix::fcntl::OFlag;
        self.file(name, OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_APPEND, mode)
    }

    /// Writes a whole file, creating it with `mode` whatever the umask says.
    pub fn write(&self, name: &str, mode: u32, bytes: &[u8]) -> std::io::Result<()> {
        use nix::fcntl::OFlag;
        use std::io::Write;
        self.file(name, OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_TRUNC, mode)?.write_all(bytes)
    }

    pub fn read(&self, name: &str) -> std::io::Result<File> {
        self.file(name, nix::fcntl::OFlag::O_RDONLY, 0)
    }

    pub fn remove(&self, name: &str) -> std::io::Result<()> {
        Ok(nix::unistd::unlinkat(&self.0, name, nix::unistd::UnlinkatFlags::NoRemoveDir)?)
    }

    /// What is in the directory, by name.
    pub fn names(&self) -> std::io::Result<Vec<String>> {
        let mut listing = nix::dir::Dir::from_fd(self.0.try_clone()?)?;
        let names = listing.iter().filter_map(|entry| entry.ok()?.file_name().to_str().ok().map(str::to_string));
        Ok(names.filter(|name| name != "." && name != "..").collect())
    }

    /// Removes `name` and what is in it, however deep. A link is removed as the entry it is, wherever
    /// it points. What cannot be removed stays and the rest goes: the first failure is what is returned.
    pub fn remove_tree(&self, name: &str) -> std::io::Result<()> {
        let mut failure = None;
        if let Ok(top) = self.enter(name) {
            let mut clearing = Clearing { top: &top, lifted: Vec::new(), lifts: 0, failure: None };
            match top.names() {
                Ok(names) => names.iter().for_each(|entry| top.clear(entry, 1, &mut clearing)),
                Err(error) => clearing.failed(error),
            }
            // What was too deep to reach with the directories above it held open was moved up here.
            while let Some(entry) = clearing.lifted.pop() {
                top.clear(&entry, 1, &mut clearing);
            }
            failure = clearing.failure;
        }
        let gone = match nix::unistd::unlinkat(&self.0, name, unlink_as(self.is_dir(name))) {
            Ok(()) | Err(nix::errno::Errno::ENOENT) => Ok(()),
            Err(error) => Err(error.into()),
        };
        failure.map_or(gone, Err)
    }

    /// True when `name` is a directory itself, not a link to one.
    fn is_dir(&self, name: &str) -> bool {
        use nix::sys::stat::SFlag;
        nix::sys::stat::fstatat(&self.0, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| SFlag::from_bits_truncate(stat.st_mode) & SFlag::S_IFMT == SFlag::S_IFDIR)
    }

    fn clear(&self, name: &str, depth: usize, clearing: &mut Clearing) {
        let dir = self.is_dir(name);
        if dir && depth >= Clearing::HELD {
            // One directory is held open per level. Deeper than that it is moved to the top and
            // removed from there, so no tree is too deep for the files a process may have open.
            clearing.lift(self, name);
            return;
        }
        if dir {
            match self.enter(name).and_then(|inside| inside.names().map(|names| (inside, names))) {
                Ok((inside, names)) => names.iter().for_each(|entry| inside.clear(entry, depth + 1, clearing)),
                Err(error) => clearing.failed(error),
            }
        }
        match nix::unistd::unlinkat(&self.0, name, unlink_as(dir)) {
            Ok(()) | Err(nix::errno::Errno::ENOENT) => {}
            Err(error) => clearing.failed(error.into()),
        }
    }
}

fn unlink_as(dir: bool) -> nix::unistd::UnlinkatFlags {
    if dir { nix::unistd::UnlinkatFlags::RemoveDir } else { nix::unistd::UnlinkatFlags::NoRemoveDir }
}

/// One removal of a tree in progress.
struct Clearing<'a> {
    top: &'a Dir,
    /// Names, at the top, of the directories that were moved there.
    lifted: Vec<String>,
    lifts: usize,
    failure: Option<std::io::Error>,
}

impl Clearing<'_> {
    /// Levels of the tree held open at once.
    const HELD: usize = 64;
    /// Directories moved up in one removal: more is a tree something keeps making while it is removed.
    const LIFTS: usize = 4096;

    fn failed(&mut self, error: std::io::Error) {
        self.failure.get_or_insert(error);
    }

    /// Moves the directory `name` of `from` to the top of the tree, under a name nothing there has.
    fn lift(&mut self, from: &Dir, name: &str) {
        self.lifts += 1;
        if self.lifts > Clearing::LIFTS {
            return self.failed(std::io::Error::other("the directory keeps growing while it is removed"));
        }
        let lifted = format!(".forjen-removing-{}", new_id());
        match nix::fcntl::renameat(&from.0, name, &self.top.0, lifted.as_str()) {
            Ok(()) => self.lifted.push(lifted),
            Err(error) => self.failed(error.into()),
        }
    }
}

/// True for a directory only this user writes in: it is theirs, and neither its group nor anyone else may.
pub fn only_mine(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir() && meta.uid() == effective_uid() && meta.mode() & 0o022 == 0)
}

/// Creates `path` and every directory missing between it and `base`, each with `mode` whatever the
/// umask of the process says. What already exists keeps the permissions it has, and must be a
/// directory itself: a link in its place is not followed.
pub fn make_dirs(base: &Path, path: &Path, mode: u32) -> std::io::Result<Dir> {
    let rest = path.strip_prefix(base).map_err(|_| std::io::Error::other("not inside the queue's directory"))?;
    let mut dir = Dir::open(base)?;
    for part in rest.components() {
        let name = match part {
            std::path::Component::Normal(name) => name.to_str(),
            _ => None,
        };
        dir = dir.make(name.ok_or_else(|| std::io::Error::other("not a plain name inside the queue's directory"))?, mode)?;
    }
    Ok(dir)
}

/// Opens a file to add to, creating it with `mode` whatever the umask says. A link where the file
/// should be is never followed, to an existing file or to a new one.
pub fn append_to(path: &Path, mode: u32) -> std::io::Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let nofollow = nix::fcntl::OFlag::O_NOFOLLOW.bits();
    // What is there is opened as it is: asking to create a file that exists is one more thing a
    // directory's protections can refuse.
    match File::options().append(true).custom_flags(nofollow).open(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        opened => return opened,
    }
    match File::options().create_new(true).append(true).mode(mode).custom_flags(nofollow).open(path) {
        Ok(file) => file.set_permissions(std::fs::Permissions::from_mode(mode)).map(|()| file),
        // Somebody else made it in between.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => File::options().append(true).custom_flags(nofollow).open(path),
        Err(error) => Err(error),
    }
}

/// The user this process acts as.
pub fn effective_uid() -> u32 {
    nix::unistd::Uid::effective().as_raw()
}

pub fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The output of a system tool, or nothing if it fails, prints too much or takes too long. The
/// environment is fixed so that what it prints does not depend on who calls.
pub fn capture(program: &str, args: &[&str], limit: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.by_ref().take(16 * 1024 * 1024).read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    let finished = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let text = reader.join().ok()?;
    finished.then_some(text)
}

/// Runs a command the machine's configuration names (an adapter), with the caller's environment plus
/// `env`, and a deadline. Its exit code and what it printed, or nothing if it could not run in time.
pub fn run_tool(command: &[String], env: &[(String, String)], limit: Duration) -> Option<(i32, String)> {
    let (program, args) = command.split_first()?;
    let mut child =
        Command::new(program).args(args).envs(env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.by_ref().take(1024 * 1024).read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    Some((code?, reader.join().ok()?))
}

/// This machine's name, as the ledger records where a run happened.
pub fn hostname() -> String {
    nix::unistd::gethostname().ok().and_then(|name| name.into_string().ok()).filter(|name| !name.is_empty()).unwrap_or_else(|| "unknown-host".into())
}

/// Megabytes of a byte count, rounded down.
pub fn mb(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_distinct_and_well_formed() {
        let (a, b) = (new_id(), new_id());
        assert!(is_id(&a) && is_id(&b) && a != b);
        assert!(!is_id("xyz") && !is_id(&a.to_uppercase()));
    }

    #[test]
    fn a_tree_is_removed_however_deep_and_what_cannot_go_does_not_keep_the_rest() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let here = Dir::open(base.path()).unwrap();
        // Deeper than the directories one removal holds open, and than any path could spell.
        let mut dir = here.make("deep", 0o700).unwrap();
        for level in 0..(Clearing::HELD * 3 + 7) {
            dir.write("file", 0o600, b"x").unwrap();
            dir = dir.make(&format!("d{level}"), 0o700).unwrap();
        }
        drop(dir);
        here.remove_tree("deep").unwrap();
        assert!(!here.has("deep"));
        // A link is the entry it is: what it points to is somebody else's.
        std::fs::create_dir_all(base.path().join("kept/inside")).unwrap();
        let tree = here.make("tree", 0o700).unwrap();
        std::os::unix::fs::symlink(base.path().join("kept"), base.path().join("tree/link")).unwrap();
        tree.write("file", 0o600, b"x").unwrap();
        // One directory that cannot be emptied does not keep its siblings.
        let locked = tree.make("locked", 0o700).unwrap();
        locked.write("file", 0o600, b"x").unwrap();
        std::fs::set_permissions(base.path().join("tree/locked"), std::fs::Permissions::from_mode(0o500)).unwrap();
        let outcome = here.remove_tree("tree");
        if effective_uid() != 0 {
            assert!(outcome.is_err(), "what stayed is said");
            assert_eq!(tree.names().unwrap(), ["locked"]);
            std::fs::set_permissions(base.path().join("tree/locked"), std::fs::Permissions::from_mode(0o700)).unwrap();
            here.remove_tree("tree").unwrap();
        }
        assert!(!here.has("tree") && base.path().join("kept/inside").is_dir());
        here.remove_tree("absent").unwrap();
    }

    #[test]
    fn a_tool_that_hangs_is_given_up_on() {
        let start = Instant::now();
        assert_eq!(capture("sleep", &["5"], Duration::from_millis(100)), None);
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(capture("printf", &["ok"], Duration::from_secs(3)).as_deref(), Some("ok"));
        assert_eq!(capture("forjen-no-such-tool", &[], Duration::from_secs(1)), None);
    }
}
