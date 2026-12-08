//! `forjen engine schedule`: asks the machine's own scheduler to call `forjen engine maintain`.
//!
//! FORJEN has no daemon, so nothing of its own wakes up when no run asks for room. The scheduler the
//! machine already has does: launchd on macOS, a systemd timer on Linux. This writes the smallest unit
//! that calls maintenance, and records in the queue that it was asked for, so that `forjen doctor`
//! can tell a machine nobody scheduled from one whose schedule stopped arriving.

use std::path::{Path, PathBuf};
use std::process::Command;

use forjen_contract::exit;
use forjen_engine::maintain;
use forjen_engine::store::Store;

use crate::context;

const LABEL: &str = "dev.forjen.maintain";
const UNIT: &str = "forjen-maintain";

pub struct Install {
    pub every: u64,
    /// The binary the scheduler calls. A path that survives an upgrade, when the installer has one.
    pub binary: Option<PathBuf>,
    /// On Linux, as root: the user maintenance runs as (one that may write the machine's queue).
    pub user: Option<String>,
}

pub fn launchd_plist(binary: &Path, every: u64) -> String {
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{}</string><string>engine</string><string>maintain</string><string>--quiet</string><string>--every</string><string>{every}</string></array>
  <key>StartInterval</key><integer>{every}</integer>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>/dev/null</string>
  <key>StandardErrorPath</key><string>/dev/null</string>
</dict>
</plist>
"#,
        escape(&binary.to_string_lossy())
    )
}

/// The service and the timer. `user` is set for a unit of the whole system.
pub fn systemd_units(binary: &Path, every: u64, user: Option<&str>) -> (String, String) {
    let run_as = user.map_or(String::new(), |user| format!("User={user}\n"));
    let service = format!(
        "[Unit]\nDescription=FORJEN queue maintenance\n\n[Service]\nType=oneshot\n{run_as}Nice=10\nExecStart=\"{}\" engine maintain --quiet --every {every}\n",
        binary.display()
    );
    let timer = format!(
        "[Unit]\nDescription=FORJEN queue maintenance, every {every}s\n\n[Timer]\nOnBootSec=60\nOnUnitActiveSec={every}\nAccuracySec=30\n\n[Install]\nWantedBy=timers.target\n"
    );
    (service, timer)
}

fn is_root() -> bool {
    forjen_engine::sys::effective_uid() == 0
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .ok_or_else(|| "HOME is not set: there is nowhere to put this user's schedule".to_string())
}

fn launchd_file() -> Result<PathBuf, String> {
    Ok(home()?.join("Library").join("LaunchAgents").join(format!("{LABEL}.plist")))
}

fn systemd_dir() -> Result<PathBuf, String> {
    if is_root() { Ok("/etc/systemd/system".into()) } else { Ok(home()?.join(".config").join("systemd").join("user")) }
}

fn tool(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!("{program} {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim()))
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let mut all: Vec<&str> = if is_root() { Vec::new() } else { vec!["--user"] };
    all.extend(args);
    tool("systemctl", &all)
}

fn write(file: &Path, text: &str) -> Result<(), String> {
    let dir = file.parent().ok_or("a unit file has a directory")?;
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(file, text)).map_err(|e| format!("{}: {e}", file.display()))
}

fn launchd_domains() -> [String; 2] {
    let uid = forjen_engine::sys::effective_uid();
    // A session at the screen has the first; one that arrived over the network only the second.
    [format!("gui/{uid}"), format!("user/{uid}")]
}

fn install_launchd(binary: &Path, every: u64) -> Result<PathBuf, String> {
    let file = launchd_file()?;
    write(&file, &launchd_plist(binary, every))?;
    let path = file.to_string_lossy().into_owned();
    let mut last = String::new();
    for domain in launchd_domains() {
        let _ = tool("launchctl", &["bootout", &format!("{domain}/{LABEL}")]);
        match tool("launchctl", &["bootstrap", &domain, &path]) {
            Ok(()) => return Ok(file),
            Err(error) => last = error,
        }
    }
    Err(format!("the schedule was written to {path} and launchd did not take it: {last}"))
}

fn install_systemd(binary: &Path, every: u64, user: Option<&str>) -> Result<PathBuf, String> {
    if is_root() && user.is_none() {
        return Err("as root, say whose work it is with --user: a user that may write this machine's queue. Maintenance does not run as root".into());
    }
    let dir = systemd_dir()?;
    let (service, timer) = systemd_units(binary, every, user.filter(|_| is_root()));
    write(&dir.join(format!("{UNIT}.service")), &service)?;
    write(&dir.join(format!("{UNIT}.timer")), &timer)?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &format!("{UNIT}.timer")])?;
    Ok(dir.join(format!("{UNIT}.timer")))
}

pub fn install(ask: &Install) -> Result<i32, String> {
    if !(60..=86_400).contains(&ask.every) {
        return Err("maintenance runs every 60 seconds to every day (--every, in seconds)".into());
    }
    let binary = match &ask.binary {
        Some(binary) => binary.clone(),
        None => std::env::current_exe().map_err(|e| format!("cannot find the forjen binary to schedule: {e}"))?,
    };
    let unit =
        if cfg!(target_os = "macos") { install_launchd(&binary, ask.every)? } else { install_systemd(&binary, ask.every, ask.user.as_deref())? };
    // As root the queue is not root's to open: whoever maintenance runs as records the schedule on
    // its first pass (`maintain --every`), which the timer makes at once.
    if !is_root() {
        maintain::expect_every(Store::open(&context::queue()?.dir)?.conn(), Some(ask.every))?;
    }
    println!("{}: `{} engine maintain` every {}s", unit.display(), binary.display(), ask.every);
    Ok(exit::PASS)
}

pub fn remove() -> Result<i32, String> {
    if cfg!(target_os = "macos") {
        for domain in launchd_domains() {
            let _ = tool("launchctl", &["bootout", &format!("{domain}/{LABEL}")]);
        }
        let _ = std::fs::remove_file(launchd_file()?);
    } else {
        let _ = systemctl(&["disable", "--now", &format!("{UNIT}.timer")]);
        let dir = systemd_dir()?;
        for kind in ["service", "timer"] {
            let _ = std::fs::remove_file(dir.join(format!("{UNIT}.{kind}")));
        }
        let _ = systemctl(&["daemon-reload"]);
    }
    if let Ok(store) = Store::open(&context::queue()?.dir) {
        maintain::expect_every(store.conn(), None)?;
    }
    println!("periodic maintenance is no longer scheduled for this queue");
    Ok(exit::PASS)
}

/// What `doctor` and `schedule status` say about maintenance. The flag is false when it is a problem.
pub fn standing(queue: &Path) -> (bool, String) {
    let standing = match Store::read_only(queue) {
        Ok(Some(store)) => maintain::standing_of(store.conn()),
        _ => maintain::Standing::Unscheduled,
    };
    match standing {
        maintain::Standing::Unscheduled => (
            true,
            "no periodic maintenance is scheduled: what a dead run leaves is closed when the next run asks for room (`forjen engine schedule install` does it on a timer)".into(),
        ),
        maintain::Standing::Current(age) => (true, format!("queue maintenance ran {age:.0}s ago")),
        maintain::Standing::Late { every, age } => {
            let last = age.map_or("has never run".to_string(), |age| format!("last ran {age:.0}s ago"));
            (false, format!("queue maintenance is scheduled every {every:.0}s and {last}: the timer that calls `forjen engine maintain` is not arriving"))
        }
    }
}

pub fn status() -> Result<i32, String> {
    let file = if cfg!(target_os = "macos") { launchd_file()? } else { systemd_dir()?.join(format!("{UNIT}.timer")) };
    println!("{}: {}", file.display(), if file.is_file() { "present" } else { "absent" });
    let (fine, text) = standing(&context::queue()?.dir);
    println!("{text}");
    Ok(if fine { exit::PASS } else { exit::FAIL })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_units_call_maintenance_with_the_binary_and_the_period_given() {
        let plist = launchd_plist(Path::new("/opt/tools & more/forjen"), 300);
        assert!(plist.contains("<string>/opt/tools &amp; more/forjen</string><string>engine</string><string>maintain</string>"), "{plist}");
        assert!(plist.contains("<string>--every</string><string>300</string>"), "{plist}");
        assert!(plist.contains("<key>StartInterval</key><integer>300</integer>") && plist.contains(LABEL));
        let (service, timer) = systemd_units(Path::new("/usr/local/bin/forjen"), 600, Some("builder"));
        assert!(
            service.contains("ExecStart=\"/usr/local/bin/forjen\" engine maintain --quiet --every 600\n") && service.contains("User=builder\n"),
            "{service}"
        );
        assert!(timer.contains("OnUnitActiveSec=600\n") && timer.contains("WantedBy=timers.target"), "{timer}");
        assert!(!systemd_units(Path::new("/f"), 600, None).0.contains("User="), "a user's own unit names nobody");
    }
}
