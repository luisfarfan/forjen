//! The side of whoever asks for a run: it starts a supervisor process, stays connected to it and
//! reports how the run ended.
//!
//! The supervisor is a separate process in a session of its own, so that an interrupt at the terminal
//! reaches it as a request (the client closes their pipe) and never as a signal that would kill it
//! before it cleaned up. If the client itself is killed, the pipe closes all the same.

use std::io::{BufRead, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forjen_contract::run::{RunView, exit};

use crate::authority::{self, Scope, queue_id};
use crate::config::Config;
use crate::request::Request;
use crate::store::{self, Store};
use crate::supervise::{Options, supervise};
use crate::{classify, logs, payload, queue, reconcile};

/// How long a client waits for its supervisor to finish cleaning up after asking it to stop.
const STOP_PATIENCE: Duration = Duration::from_secs(20);

pub struct Engine {
    /// The directory of the queue: see [`crate::authority`].
    pub home: PathBuf,
    pub scope: Scope,
    /// The FORJEN binary, which is also the supervisor and the payload shim.
    pub exe: PathBuf,
}

pub struct Finished {
    /// The run as the ledger holds it, when it got as far as the ledger.
    pub run: Option<RunView>,
    pub exit_code: i32,
}

impl Engine {
    fn finished(&self, id: &str, fallback: i32) -> Finished {
        let run = Store::read_only(&self.home).ok().flatten().and_then(|store| store::get(store.conn(), id).ok().flatten()).map(|row| row.view);
        let exit_code = run.as_ref().filter(|run| run.state.is_final()).map_or(fallback, classify::exit_code);
        Finished { run, exit_code }
    }

    /// A supervisor that ended without closing its run died: the run is closed as what it is.
    fn close_abandoned(&self, id: &str) {
        let opened = Config::load(&self.home).and_then(|config| Ok((Store::open(&self.home)?, config)));
        if let Ok((store, config)) = opened {
            let _ = reconcile::dead_runs(&store, &config, &self.home, Some(id), 0);
        }
    }

    /// Runs a request under a supervisor process and waits for it. `stop` asks for the run to be cancelled.
    pub fn run(&self, request: &Request, stop: &AtomicBool) -> Finished {
        let mut command = Command::new(&self.exe);
        // Its queue is on its command line: the supervisors of another queue tell it apart by it.
        command.args(["__supervise", "--queue", &queue_id(&self.home)]).stdin(Stdio::piped()).stderr(Stdio::inherit());
        if self.scope == Scope::Isolated {
            command.arg("--isolated");
        }
        command.stdout(if request.echo { Stdio::inherit() } else { Stdio::null() });
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                eprintln!("forjen: cannot start the supervisor {}: {error}", self.exe.display());
                return Finished { run: None, exit_code: exit::REJECTED };
            }
        };
        let mut pipe = child.stdin.take();
        let sent = serde_json::to_string(request).ok().zip(pipe.as_mut()).is_some_and(|(text, pipe)| writeln!(pipe, "{text}").is_ok());
        if !sent {
            pipe = None;
        }
        let mut asked_at: Option<Instant> = None;
        // Whether the supervisor is known to have ended, and with what code (none if a signal ended it).
        let (ended, code) = loop {
            match child.try_wait() {
                Ok(Some(status)) => break (true, status.code()),
                Ok(None) => {}
                Err(_) => break (false, None),
            }
            if stop.load(Ordering::Relaxed) && asked_at.is_none() {
                // Closing the pipe is the request to cancel.
                pipe = None;
                asked_at = Some(Instant::now());
            }
            if asked_at.is_some_and(|at| at.elapsed() >= STOP_PATIENCE) {
                break (false, None);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        drop(pipe);
        let mut finished = self.finished(&request.id, code.unwrap_or(exit::REJECTED));
        if ended && finished.run.as_ref().is_some_and(|run| !run.state.is_final()) {
            self.close_abandoned(&request.id);
            finished = self.finished(&request.id, exit::REJECTED);
        }
        finished
    }

    /// Runs a request with the supervisor inside this process. For a caller that is itself a
    /// dedicated process and has no FORJEN binary to start.
    pub fn run_inline(&self, request: &Request, stop: Arc<AtomicBool>, measure: queue::Sampler) -> Finished {
        let options =
            Options { shim: payload::shell_shim(), stop, client_gone: Arc::new(AtomicBool::new(false)), adopts: false, measure, scope: self.scope };
        let code = supervise(request.clone(), options);
        self.finished(&request.id, code)
    }

    /// The end of a run's output, at most `limit` bytes.
    pub fn tail(&self, run: &str, limit: usize) -> String {
        logs::tail(&self.home, run, limit)
    }
}

/// The body of the hidden `__supervise` command: reads one request from standard input, stays tied
/// to whoever sent it through that same pipe, and supervises the run.
pub fn supervisor_main(stop: Arc<AtomicBool>) -> i32 {
    // A session of its own: signals meant for the terminal's foreground job do not reach it.
    let _ = nix::unistd::setsid();
    let mut input = std::io::BufReader::new(std::io::stdin());
    let mut line = String::new();
    let request: Request = match input.read_line(&mut line).ok().and_then(|_| serde_json::from_str(&line).ok()) {
        Some(request) => request,
        None => {
            eprintln!("forjen: __supervise expects one request on standard input; it is started by `forjen run`");
            return exit::REJECTED;
        }
    };
    // The supervisor finds the machine's queue itself: a request cannot name another one.
    let queue = match authority::resolve() {
        Ok(queue) if queue.dir == request.home => queue,
        Ok(queue) => {
            eprintln!("forjen: the request names {} and this machine's queue is {}: nothing was run", request.home.display(), queue.dir.display());
            return exit::REJECTED;
        }
        Err(error) => {
            eprintln!("forjen: {error}");
            return exit::REJECTED;
        }
    };
    let client_gone = Arc::new(AtomicBool::new(false));
    let gone = client_gone.clone();
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = input.read_to_end(&mut rest);
        gone.store(true, Ordering::Relaxed);
    });
    let orphans_die = Config::load(&request.home).is_ok_and(|config| config.orphans == "terminate");
    let exe = std::env::current_exe().map(|path| path.to_string_lossy().into_owned()).unwrap_or_else(|_| "forjen".into());
    let mut shim = vec![exe, "__payload".to_string()];
    if orphans_die {
        shim.push("--die-with-supervisor".into());
    }
    shim.push("--".into());
    supervise(request, Options { shim, stop, client_gone, adopts: adopt_orphans(), measure: queue::real_machine(), scope: queue.scope })
}

/// Asks the system to hand this process the orphans of its descendants. Only Linux can.
fn adopt_orphans() -> bool {
    #[cfg(target_os = "linux")]
    {
        nix::sys::prctl::set_child_subreaper(true).is_ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// The body of the hidden `__payload` command: waits for one line, then becomes the command.
pub fn payload_main(args: &[String]) -> i32 {
    let (flags, command) = match args.iter().position(|arg| arg == "--") {
        Some(at) => (&args[..at], &args[at + 1..]),
        None => (&args[..0], args),
    };
    if flags.iter().any(|flag| flag == "--die-with-supervisor") {
        die_with_parent();
    }
    let mut gate = [0u8; 1];
    if std::io::stdin().read(&mut gate).unwrap_or(0) == 0 {
        // The supervisor went away before it could account for this run: nothing runs.
        return exit::REJECTED;
    }
    let Some((program, rest)) = command.split_first() else {
        eprintln!("forjen: there is no command to run");
        return exit::NOT_STARTED;
    };
    let error = Command::new(program).args(rest).exec();
    eprintln!("forjen: cannot start `{program}`: {error}");
    if error.kind() == std::io::ErrorKind::NotFound { 127 } else { exit::NOT_STARTED }
}

fn die_with_parent() {
    #[cfg(target_os = "linux")]
    {
        let _ = nix::sys::prctl::set_pdeathsig(nix::sys::signal::Signal::SIGTERM);
    }
}
