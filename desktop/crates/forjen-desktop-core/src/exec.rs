//! Running the `forjen` binary: a fixed argument list, its own process group, a time limit, a cap on what
//! it may print, and cancellation that stops everything it started. Nothing here interprets the output.

use crate::i18n::tr;
use crate::trf;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Shared flag that asks a running command to stop. Cloning shares it; a child is also stopped by its
/// parent (the app's shutdown stops every follow it started).
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
    parent: Option<Arc<AtomicBool>>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// A token cancelled by itself or by this one.
    pub fn child(&self) -> Self {
        CancelToken { flag: Arc::default(), parent: Some(self.flag.clone()) }
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || self.parent.as_ref().is_some_and(|p| p.load(Ordering::SeqCst))
    }
}

/// What to run. `args` is passed as is: no shell ever sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    pub max_output: usize,
}

/// How a command ended, with what it printed.
#[derive(Clone, Debug, PartialEq)]
pub struct Captured {
    /// The exit code; `None` when a signal ended it.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub elapsed: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExecError {
    /// The program could not be started (missing, not executable).
    Spawn(String),
    TimedOut(Duration),
    Cancelled,
    /// It printed more than the cap allows: the answer is refused rather than cut.
    TooLarge(usize),
    Io(String),
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecError::Spawn(e) => f.write_str(&trf!("could not start forjen: {error}", error = e)),
            ExecError::TimedOut(d) => f.write_str(&trf!("no answer within {n} s", n = d.as_secs())),
            ExecError::Cancelled => f.write_str(tr("cancelled")),
            ExecError::TooLarge(cap) => f.write_str(&trf!("answer larger than {n} bytes", n = cap)),
            ExecError::Io(e) => write!(f, "{e}"),
        }
    }
}

const STDERR_CAP: usize = 64 * 1024;
const TICK: Duration = Duration::from_millis(15);
const GRACE: Duration = Duration::from_millis(500);
/// How long the output may stay open after the command ended: something it started and left behind
/// can hold it open for ever, and the desktop does not wait for that.
const DRAIN: Duration = Duration::from_secs(2);

/// The one place where the desktop starts `forjen`, for an answer or to follow it. The spec's own
/// environment comes last: it wins.
fn spawn(spec: &Spec) -> Result<Child, ExecError> {
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.env("PATH", crate::path::for_commands());
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().map_err(|e| ExecError::Spawn(format!("{}: {e}", spec.program.display())))
}

/// Reads a pipe up to `cap` bytes; past it, keeps draining and reports the overflow.
fn read_capped(mut pipe: impl Read, cap: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut over = false;
    while let Ok(n) = pipe.read(&mut chunk) {
        if n == 0 {
            break;
        }
        if kept.len() + n > cap {
            over = true;
            continue;
        }
        kept.extend_from_slice(&chunk[..n]);
    }
    (kept, over)
}

/// Stops the command and everything it started: a polite signal to its group, then a hard one.
pub fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let group = Pid::from_raw(child.id() as i32);
        let _ = killpg(group, Signal::SIGTERM);
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(TICK);
        }
        let _ = killpg(group, Signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits for the child within the spec's limit, honouring cancellation.
fn wait(child: &mut Child, spec: &Spec, cancel: &CancelToken, started: Instant) -> Result<Option<i32>, ExecError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) => {}
            Err(e) => return Err(ExecError::Io(e.to_string())),
        }
        if cancel.is_cancelled() {
            stop(child);
            return Err(ExecError::Cancelled);
        }
        if started.elapsed() > spec.timeout {
            stop(child);
            return Err(ExecError::TimedOut(spec.timeout));
        }
        thread::sleep(TICK);
    }
}

/// Reads a pipe on a thread of its own; the result arrives on the returned channel.
fn reading(read: impl FnOnce() -> (Vec<u8>, bool) + Send + 'static) -> mpsc::Receiver<(Vec<u8>, bool)> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(read());
    });
    receiver
}

/// What a pipe held, if it closed by `deadline`. A reader still blocked is left to end with the pipe.
fn drained(receiver: &mpsc::Receiver<(Vec<u8>, bool)>, deadline: Instant) -> Result<(Vec<u8>, bool), ExecError> {
    receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| ExecError::Io("the command ended but something it started kept its output open".into()))
}

/// Runs to the end and returns what it printed.
pub fn run(spec: &Spec, cancel: &CancelToken) -> Result<Captured, ExecError> {
    let started = Instant::now();
    let mut child = spawn(spec)?;
    let stdout = child.stdout.take().ok_or_else(|| ExecError::Io("no stdout".into()))?;
    let stderr = child.stderr.take().ok_or_else(|| ExecError::Io("no stderr".into()))?;
    let cap = spec.max_output;
    let out = reading(move || read_capped(stdout, cap));
    let err = reading(move || read_capped(stderr, STDERR_CAP));
    let code = wait(&mut child, spec, cancel, started)?;
    let deadline = Instant::now() + DRAIN;
    let (stdout, over) = drained(&out, deadline)?;
    let (stderr, _) = drained(&err, deadline).unwrap_or_default();
    if over {
        return Err(ExecError::TooLarge(cap));
    }
    Ok(Captured { code, stdout, stderr, elapsed: started.elapsed() })
}

/// What a line consumer wants next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

/// Runs a command that keeps printing (`runs logs --follow`) and hands over each line as it comes. Ends
/// when the command ends, when the consumer says stop, or on cancellation; the time limit does not apply.
pub fn stream(spec: &Spec, cancel: &CancelToken, mut on_line: impl FnMut(&str) -> Flow) -> Result<Option<i32>, ExecError> {
    let mut child = spawn(spec)?;
    let stdout = child.stdout.take().ok_or_else(|| ExecError::Io("no stdout".into()))?;
    // Nobody reads a follow's warnings, but they are drained so that a full pipe never stalls it.
    if let Some(mut stderr) = child.stderr.take() {
        thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));
    }
    let (sender, lines) = mpsc::channel::<String>();
    let cap = spec.max_output;
    // Not joined: it ends when the pipe closes, which a process left behind may delay.
    thread::spawn(move || {
        for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            let text = String::from_utf8_lossy(&line[..line.len().min(cap)]).into_owned();
            if sender.send(text).is_err() {
                break;
            }
        }
    });
    let outcome = pump(&mut child, cancel, &lines, &mut on_line);
    drop(lines);
    outcome
}

fn pump(
    child: &mut Child,
    cancel: &CancelToken,
    lines: &mpsc::Receiver<String>,
    on_line: &mut impl FnMut(&str) -> Flow,
) -> Result<Option<i32>, ExecError> {
    loop {
        if cancel.is_cancelled() {
            stop(child);
            return Err(ExecError::Cancelled);
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if on_line(&line) == Flow::Stop {
                    stop(child);
                    return Ok(None);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = child.wait().map_err(|e| ExecError::Io(e.to_string()))?;
                return Ok(status.code());
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, timeout_ms: u64, max_output: usize) -> Spec {
        Spec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![],
            timeout: Duration::from_millis(timeout_ms),
            max_output,
        }
    }

    #[test]
    fn a_child_token_stops_with_its_parent_not_the_other_way() {
        let parent = CancelToken::new();
        let child = parent.child();
        child.cancel();
        assert!(!parent.is_cancelled());
        let other = parent.child();
        parent.cancel();
        assert!(other.is_cancelled());
    }

    #[test]
    fn captures_output_and_code() {
        let out = run(&sh("printf hello; printf oops >&2; exit 3", 5000, 1024), &CancelToken::new()).unwrap();
        assert_eq!(out.code, Some(3));
        assert_eq!(out.stdout, b"hello");
        assert_eq!(out.stderr, b"oops");
    }

    #[test]
    fn a_missing_program_is_a_spawn_error() {
        let mut spec = sh("", 1000, 10);
        spec.program = "/nonexistent/forjen".into();
        assert!(matches!(run(&spec, &CancelToken::new()), Err(ExecError::Spawn(_))));
    }

    #[test]
    fn the_time_limit_stops_the_whole_group() {
        let started = Instant::now();
        let result = run(&sh("sleep 30 & sleep 30; wait", 200, 1024), &CancelToken::new());
        assert_eq!(result, Err(ExecError::TimedOut(Duration::from_millis(200))));
        assert!(started.elapsed() < Duration::from_secs(5), "the grandchild kept the pipe open");
    }

    #[test]
    fn a_process_left_behind_does_not_hold_the_answer() {
        let started = Instant::now();
        let result = run(&sh("sleep 30 & exit 0", 60_000, 1024), &CancelToken::new());
        assert!(matches!(result, Err(ExecError::Io(_))), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(5), "waited for what the command left behind");
    }

    #[test]
    fn an_answer_over_the_cap_is_refused_not_cut() {
        let result = run(&sh("head -c 5000 /dev/zero", 5000, 100), &CancelToken::new());
        assert_eq!(result, Err(ExecError::TooLarge(100)));
    }

    #[test]
    fn cancellation_stops_a_command() {
        let cancel = CancelToken::new();
        let flag = cancel.clone();
        let handle = thread::spawn(move || run(&sh("sleep 30", 60_000, 10), &flag));
        thread::sleep(Duration::from_millis(100));
        cancel.cancel();
        assert_eq!(handle.join().unwrap(), Err(ExecError::Cancelled));
    }

    #[test]
    fn stream_hands_over_lines_and_stops_when_asked() {
        let mut seen = Vec::new();
        let spec = sh("for i in 1 2 3 4 5; do echo line$i; done; sleep 30", 1000, 1024);
        let code = stream(&spec, &CancelToken::new(), |line| {
            seen.push(line.to_owned());
            if seen.len() == 3 { Flow::Stop } else { Flow::Continue }
        })
        .unwrap();
        assert_eq!(code, None);
        assert_eq!(seen, ["line1", "line2", "line3"]);
    }

    #[test]
    fn stream_returns_the_exit_code_at_the_end() {
        let mut count = 0;
        let code = stream(&sh("echo a; echo b; exit 7", 1000, 1024), &CancelToken::new(), |_| {
            count += 1;
            Flow::Continue
        })
        .unwrap();
        assert_eq!((code, count), (Some(7), 2));
    }
}
