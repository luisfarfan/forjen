//! The history, the logs and the queue of another machine.
//!
//! Each machine keeps its own ledger and its own logs: a log is written, capped, compressed and
//! expired where the run happened, with its secrets masked before it touched the disk. Nothing is
//! copied to look at it. A machine names the others it can reach in its queue's settings, each with
//! the command that runs a shell line there (ssh, a VM's shell), and FORJEN asks the FORJEN of that
//! machine. Who may ask is whoever that command already lets in: FORJEN adds no door of its own.
//!
//! `forjen runs sync NAME` brings the finished runs of a machine into this ledger, so that one of
//! them can hold the history of all. Their logs stay where they were written and are read from there.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use forjen_contract::exit;
use forjen_engine::config::{Config, Remote};
use forjen_engine::ledger;
use forjen_engine::store::{self, Store};

use crate::context;

/// One argument as a POSIX shell reads it back unchanged.
pub fn quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

/// The line that runs FORJEN on the other machine. It travels as one argument: what ssh would
/// otherwise join with spaces and hand to a shell is quoted here, once, for that shell.
pub fn command_line(remote: &Remote, args: &[String]) -> String {
    std::iter::once(remote.binary.as_str()).chain(args.iter().map(String::as_str)).map(quote).collect::<Vec<_>>().join(" ")
}

fn settings(name: &str) -> Result<Remote, String> {
    let queue = context::queue()?.dir;
    let config = Config::load(&queue)?;
    let known = || config.remotes.keys().cloned().collect::<Vec<_>>().join(", ");
    config.remotes.get(name).cloned().ok_or_else(|| {
        if config.remotes.is_empty() {
            let file = forjen_engine::config::settings_file(&queue);
            format!("no machine named `{name}`: {} declares none (`[engine.remotes.{name}]`)", file.display())
        } else {
            format!("no machine named `{name}`: this queue knows {}", known())
        }
    })
}

fn reach(remote: &Remote, args: &[String]) -> Command {
    let mut command = Command::new(&remote.command[0]);
    command.args(&remote.command[1..]).arg(command_line(remote, args));
    command
}

/// Runs a FORJEN command on the other machine with this terminal: its output, its errors and its
/// exit code are that machine's.
pub fn forward(name: &str, args: &[String]) -> Result<i32, String> {
    let remote = settings(name)?;
    let status = reach(&remote, args).status().map_err(|e| format!("machine `{name}`: cannot start {}: {e}", remote.command[0]))?;
    Ok(status.code().unwrap_or(exit::UNABLE))
}

/// Sends the command to another machine's FORJEN. Only what reads its history and its queue, or asks
/// its queue for something: everything else is about the machine and the code it is typed on.
pub fn ask(command: &crate::Command, machine: &str) -> Result<i32, String> {
    use crate::EngineCommand as Queue;
    use crate::RunsCommand as Runs;
    let travels = match command {
        crate::Command::Runs { command } => {
            matches!(
                command,
                Runs::List { .. } | Runs::Show { .. } | Runs::Logs { .. } | Runs::Explain { .. } | Runs::Export { .. } | Runs::Cancel { .. }
            )
        }
        crate::Command::Engine { command } => {
            matches!(command, Queue::Status | Queue::Snapshot { .. } | Queue::Profiles | Queue::Operate { .. } | Queue::Pause { .. } | Queue::Resume)
        }
        _ => false,
    };
    if !travels {
        return Err("--remote reads another machine's history and logs and speaks to its queue (runs list, show, logs, explain, export, cancel; \
                    engine status, snapshot, profiles, operate, pause, resume): this command only works where it is typed"
            .into());
    }
    let typed: Vec<String> = std::env::args().skip(1).collect();
    forward(machine, &without_remote(&typed))
}

/// What a command line holds besides the machine it is for: `--remote NAME` and `--remote=NAME` gone.
pub fn without_remote(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
        } else if arg == "--remote" {
            skip = true;
        } else if !arg.starts_with("--remote=") {
            out.push(arg.clone());
        }
    }
    out
}

/// The most another machine's answer may take in memory here.
const ANSWER_MAX: u64 = 256 * 1024 * 1024;

/// The output of a FORJEN command on the other machine, within its time limit and that size.
fn capture(name: &str, remote: &Remote, args: &[String]) -> Result<Vec<u8>, String> {
    let mut child = reach(remote, args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("machine `{name}`: cannot start {}: {e}", remote.command[0]))?;
    let (mut stdout, mut stderr) = (child.stdout.take().ok_or("no output pipe")?, child.stderr.take().ok_or("no error pipe")?);
    let reader = std::thread::spawn(move || {
        // One byte past the most that is taken: enough to know there was more.
        let mut bytes = Vec::new();
        let _ = stdout.by_ref().take(ANSWER_MAX + 1).read_to_end(&mut bytes);
        // The rest is read and dropped, so that the other side is not left writing into a full pipe.
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        bytes
    });
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.by_ref().take(64 * 1024).read_to_string(&mut text);
        text
    });
    let limit = Duration::from_secs(remote.timeout_secs.unwrap_or(120));
    let began = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if began.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("machine `{name}` did not answer within {}s", limit.as_secs()));
            }
        }
    };
    let (bytes, errors) = (reader.join().unwrap_or_default(), errors.join().unwrap_or_default());
    if bytes.len() as u64 > ANSWER_MAX {
        return Err(format!("machine `{name}` answered with more than {} MiB: ask for less with --since", ANSWER_MAX / 1024 / 1024));
    }
    if !status.success() {
        let said = errors.lines().last().unwrap_or("it said nothing");
        return Err(format!(
            "machine `{name}` answered with {}: {said}",
            status.code().map_or("a signal".to_string(), |code| format!("exit {code}"))
        ));
    }
    Ok(bytes)
}

/// The finished runs of one machine, merged into this ledger. Asked from a little before the last
/// time, because a run that was still going then is only exported once it has ended, and merging the
/// same run twice adds nothing.
fn sync_one(store: &mut Store, name: &str, remote: &Remote, since_hours: Option<f64>) -> Result<ledger::Imported, String> {
    let key = format!("synced_at:{name}");
    let last = store::meta(store.conn(), &key).and_then(|text| text.parse::<f64>().ok());
    let began = forjen_engine::sys::now();
    let hours = since_hours.or_else(|| last.map(|at| (began - at) / 3600.0 + SYNC_OVERLAP_HOURS));
    let mut args = vec!["runs".to_string(), "export".to_string()];
    if let Some(hours) = hours {
        args.extend(["--since".to_string(), format!("{hours:.3}")]);
    }
    let bytes = capture(name, remote, &args)?;
    let origin = Some(remote.origin.as_str()).filter(|origin| !origin.is_empty());
    let done = ledger::import(store, &mut std::io::BufReader::new(bytes.as_slice()), origin).map_err(|why| format!("machine `{name}`: {why}"))?;
    store::set_meta(store.conn(), &key, &began.to_string())?;
    Ok(done)
}

/// How far back of the last sync the next one asks again: long enough for any run to have ended.
const SYNC_OVERLAP_HOURS: f64 = 24.0;

pub fn sync(names: &[String], since_hours: Option<f64>) -> Result<i32, String> {
    let queue = context::queue()?.dir;
    let config = Config::load(&queue)?;
    let chosen: Vec<String> = if names.is_empty() { config.remotes.keys().cloned().collect() } else { names.to_vec() };
    if chosen.is_empty() {
        let file = forjen_engine::config::settings_file(&queue);
        return Err(format!("there is no machine to bring runs from: {} declares none (`[engine.remotes.NAME]`)", file.display()));
    }
    let mut store = Store::open(&queue)?;
    let mut failed = 0;
    for name in &chosen {
        let outcome = settings(name).and_then(|remote| sync_one(&mut store, name, &remote, since_hours));
        match outcome {
            Ok(done) => println!("{name}: {} run(s) added, {} already here or not finished there", done.added, done.skipped),
            Err(why) => {
                // One machine that is off does not keep the others from arriving.
                eprintln!("forjen: {why}");
                failed += 1;
            }
        }
    }
    Ok(if failed == 0 { exit::PASS } else { exit::FAIL })
}

/// The machine a run's log is on, when this queue knows how to reach it: the one that declares the
/// run's origin as its own.
pub fn of_origin(origin: &str) -> Option<String> {
    let config = Config::load(&context::queue().ok()?.dir).ok()?;
    let mut matching = config.remotes.iter().filter(|(_, remote)| !remote.origin.is_empty() && remote.origin == origin);
    let (name, _) = matching.next()?;
    matching.next().is_none().then(|| name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_travels_to_another_machine_is_read_there_exactly_as_it_was_typed() {
        let remote = Remote { command: vec!["ssh".into(), "builder".into()], binary: "/opt/forjen/bin/forjen".into(), ..Remote::default() };
        let args: Vec<String> = ["runs", "list", "--label", "it's; rm -rf ~ $(id) `id`", "--json"].iter().map(|arg| (*arg).to_string()).collect();
        let line = command_line(&remote, &args);
        assert_eq!(line, r#"'/opt/forjen/bin/forjen' 'runs' 'list' '--label' 'it'\''s; rm -rf ~ $(id) `id`' '--json'"#);
        // A real shell gives back the very arguments: nothing in them was run.
        let echoed = Command::new("/bin/sh").arg("-c").arg(format!("printf '%s\\n' {line}")).output().unwrap();
        let read: Vec<&str> = std::str::from_utf8(&echoed.stdout).unwrap().lines().collect();
        assert_eq!(read, ["/opt/forjen/bin/forjen", "runs", "list", "--label", "it's; rm -rf ~ $(id) `id`", "--json"]);
    }

    #[test]
    fn the_name_of_the_machine_is_not_part_of_what_is_asked_of_it() {
        let typed = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(without_remote(&typed("runs list --remote legion --limit 5")), typed("runs list --limit 5"));
        assert_eq!(without_remote(&typed("--remote=legion engine status")), typed("engine status"));
        assert_eq!(without_remote(&typed("runs show abc")), typed("runs show abc"));
    }
}
