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
/// group of a queue the machine's users share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modes {
    pub file: u32,
    pub dir: u32,
}

pub fn modes(queue: &Path) -> Modes {
    if crate::authority::is_shared(queue) { Modes { file: 0o660, dir: 0o2770 } } else { Modes { file: 0o600, dir: 0o700 } }
}

/// Creates `path` and every directory missing between it and `base`, each with `mode` whatever the
/// umask of the process says. What already exists keeps the permissions it has.
pub fn make_dirs(base: &Path, path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let rest = path.strip_prefix(base).map_err(|_| std::io::Error::other("not inside the queue's directory"))?;
    let mut dir = base.to_path_buf();
    for part in rest.components() {
        dir.push(part);
        match std::fs::DirBuilder::new().mode(mode).create(&dir) {
            Ok(()) => std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode))?,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Opens a file to add to, creating it with `mode` whatever the umask says.
pub fn append_to(path: &Path, mode: u32) -> std::io::Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let fresh = !path.exists();
    let file = File::options().create(true).append(true).mode(mode).open(path)?;
    if fresh {
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    Ok(file)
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
    fn a_tool_that_hangs_is_given_up_on() {
        let start = Instant::now();
        assert_eq!(capture("sleep", &["5"], Duration::from_millis(100)), None);
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(capture("printf", &["ok"], Duration::from_secs(3)).as_deref(), Some("ok"));
        assert_eq!(capture("forjen-no-such-tool", &[], Duration::from_secs(1)), None);
    }
}
