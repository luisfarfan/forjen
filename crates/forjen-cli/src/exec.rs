//! Running a command of the project: through the shell, in its own process group, with a time limit and
//! with its output kept to a bounded tail.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use forjen_contract::exec::{ExecOutcome, ExecSpec, ExecStatus, Executor};

/// How much of a command's output is kept.
const TAIL_BYTES: u64 = 64 * 1024;

/// Process groups started by this process, so an interrupt stops them instead of orphaning them.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Stops every command this process started. Called when FORJEN itself is interrupted.
pub fn stop_all() {
    let groups: Vec<u32> = RUNNING.lock().map(|g| g.clone()).unwrap_or_default();
    for group in groups {
        signal_group(group, "TERM");
    }
}

/// Signals a process group through `kill`: only groups this process created are ever signalled.
fn signal_group(group: u32, signal: &str) {
    if cfg!(unix) {
        let _ = Command::new("kill")
            .args([&format!("-{signal}"), "--", &format!("-{group}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn shell(run: &str) -> Command {
    if cfg!(windows) {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", run]);
        cmd
    } else {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", run]);
        cmd
    }
}

fn tail(file: &mut File) -> String {
    let len = file.metadata().map_or(0, |m| m.len());
    let _ = file.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)));
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wait(child: &mut Child, timeout: Duration) -> Option<i32> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code().unwrap_or(-1)),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(25)),
            _ => return None,
        }
    }
}

pub struct Local;

impl Executor for Local {
    fn run(&self, spec: &ExecSpec) -> ExecOutcome {
        let start = Instant::now();
        let not_run = |reason: String| ExecOutcome {
            status: ExecStatus::NotRun(reason),
            output: String::new(),
            duration: start.elapsed(),
            waited: Duration::ZERO,
        };
        let mut capture = match tempfile() {
            Ok(file) => file,
            Err(e) => return not_run(format!("cannot capture output: {e}")),
        };
        let mut cmd = shell(&spec.run);
        cmd.current_dir(&spec.cwd)
            .envs(spec.env.iter().cloned())
            .env("FORJEN", "1")
            .stdin(Stdio::null());
        if !spec.passthrough {
            let (Ok(out), Ok(err)) = (capture.try_clone(), capture.try_clone()) else {
                return not_run("cannot capture output".into());
            };
            cmd.stdout(out).stderr(err);
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                return not_run(format!(
                    "cannot start `{}` in {}: {e}",
                    spec.run,
                    spec.cwd.display()
                ));
            }
        };
        let group = child.id();
        if let Ok(mut running) = RUNNING.lock() {
            running.push(group);
        }
        let code = wait(&mut child, spec.timeout);
        if code.is_none() {
            signal_group(group, "TERM");
            if wait(&mut child, Duration::from_secs(3)).is_none() {
                signal_group(group, "KILL");
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(mut running) = RUNNING.lock() {
            running.retain(|g| *g != group);
        }
        let output = if spec.passthrough {
            String::new()
        } else {
            tail(&mut capture)
        };
        let status = match code {
            // The shell could not find or start the program: the environment is missing something.
            Some(127) | Some(126) => ExecStatus::NotRun(format!(
                "the command could not start (exit {}): {}",
                code.unwrap_or(0),
                output.lines().last().unwrap_or("").trim()
            )),
            Some(code) => ExecStatus::Exited(code),
            None => ExecStatus::TimedOut,
        };
        ExecOutcome {
            status,
            output,
            duration: start.elapsed(),
            waited: Duration::ZERO,
        }
    }
}

/// An anonymous file for a command's output.
fn tempfile() -> std::io::Result<File> {
    let dir = std::env::temp_dir();
    let name = format!(
        "forjen-{}-{:?}-{}.out",
        std::process::id(),
        std::thread::current().id(),
        Instant::now().elapsed().as_nanos()
    );
    let path = dir.join(name.replace(['(', ')'], ""));
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    let _ = std::fs::remove_file(&path);
    Ok(file)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use forjen_contract::profile::ExecClass;

    fn spec(run: &str, timeout_ms: u64) -> ExecSpec {
        ExecSpec {
            label: "t".into(),
            run: run.into(),
            cwd: std::env::temp_dir(),
            timeout: Duration::from_millis(timeout_ms),
            class: ExecClass::Light,
            env: vec![("FORJEN_TEST_VALUE".into(), "42".into())],
            repo: String::new(),
            key: String::new(),
            passthrough: false,
        }
    }

    #[test]
    fn captures_output_and_exit_code() {
        let ok = Local.run(&spec(
            "echo out; echo err 1>&2; echo $FORJEN_TEST_VALUE",
            5000,
        ));
        assert_eq!(ok.status, ExecStatus::Exited(0));
        assert_eq!(ok.output, "out\nerr\n42\n");
        assert_eq!(
            Local.run(&spec("exit 3", 5000)).status,
            ExecStatus::Exited(3)
        );
    }

    #[test]
    fn a_missing_program_is_not_a_failure_of_the_code() {
        assert!(matches!(
            Local.run(&spec("forjen-no-such-program-xyz", 5000)).status,
            ExecStatus::NotRun(_)
        ));
    }

    #[test]
    fn a_timeout_stops_the_whole_group() {
        let marker = std::env::temp_dir().join(format!("forjen-timeout-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let run = format!("(sleep 2; touch {}) & sleep 30", marker.display());
        let out = Local.run(&spec(&run, 300));
        assert_eq!(out.status, ExecStatus::TimedOut);
        assert!(out.duration < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(
            !marker.exists(),
            "the background child was stopped with its group"
        );
    }

    #[test]
    fn long_output_keeps_its_end() {
        let out = Local.run(&spec(
            "i=0; while [ $i -lt 20000 ]; do echo line-$i; i=$((i+1)); done",
            20000,
        ));
        assert!(out.output.len() as u64 <= TAIL_BYTES);
        assert!(out.output.ends_with("line-19999\n"));
    }
}
