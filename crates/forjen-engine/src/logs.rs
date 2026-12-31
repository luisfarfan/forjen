//! The output of every run, on disk: written as it is produced, so what a run printed before it died is
//! still there; bounded per run and per machine; private to the user; and never inside the database.
//!
//! A run's log is a directory of numbered segments. Each line is `<ms since start> <o|e> <text>`, with
//! `o` for standard output and `e` for standard error, in the order the engine received them. When a
//! run outgrows its cap, the middle goes and the beginning and the end stay. Finished segments are
//! compressed.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::Instant;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};

use crate::redact::Redactor;
use crate::sys::{Dir, Modes, make_dirs};

const SEGMENT_BYTES: u64 = 1024 * 1024;
/// A line longer than this is stored as several records.
const LINE_BYTES: usize = 16 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Summary {
    /// `kept`, `truncated`, `lost` or `none`.
    pub state: String,
    pub bytes: u64,
    pub dropped_bytes: u64,
    /// Why writing stopped, when it did.
    pub error: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    /// Where the record is in the run's log, stable for as long as the log is kept: the segment in the
    /// high 32 bits, the line within it in the low ones. Increasing; a reader resumes after the last it
    /// saw (`runs logs --after`), and a segment dropped later does not move the others.
    pub seq: u64,
    pub ms: u64,
    /// `out`, `err`, or `gap` for the place where the middle of a long log was dropped.
    pub stream: String,
    pub text: String,
}

/// Where the logs of a queue are, in its directory.
const LOGS: &str = "logs";

/// True for an identifier that is nothing but hexadecimal digits, and longer than the name of an area
/// (see [`home_of`]): what names a run may come from another machine's export, and must not be able to
/// name anything else on disk.
fn names_a_run(run: &str) -> bool {
    run.len() > 2 && run.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Makes the directory of a run's log. In a user's own queue it is `logs/<2 hex>/<run>`. In a queue
/// several users share it is `logs/<run>`: whoever owns a directory renames what the others keep in it,
/// sticky or not, and an area belongs to the user who happened to need it first, while `logs/` is the
/// administrator's.
fn home_of(root: &Path, run: &str, modes: &Modes) -> std::io::Result<Dir> {
    if !names_a_run(run) {
        // Its log is reported lost.
        return Err(std::io::Error::other("not the name of a run"));
    }
    let logs = root.join(LOGS);
    let holder = if crate::authority::is_shared(root) { logs } else { logs.join(&run[..2]) };
    make_dirs(root, &holder, modes.area)?.own(run, modes.run)
}

pub struct Writer {
    /// The run's own directory, held open: `None` once the log is lost.
    dir: Option<Dir>,
    /// For the user alone, or for the group of a queue the machine shares: see [`crate::sys::modes`].
    modes: Modes,
    began: Instant,
    redactor: Redactor,
    cap: u64,
    current: Option<File>,
    segment: u32,
    segment_bytes: u64,
    /// Sizes of the segments on disk, oldest first.
    kept: Vec<(u32, u64)>,
    partial: [Vec<u8>; 2],
    summary: Summary,
}

impl Writer {
    pub fn create(root: &Path, run: &str, cap_mb: u64, redactor: Redactor) -> Writer {
        let mut writer = Writer {
            dir: None,
            modes: crate::sys::modes(root),
            began: Instant::now(),
            redactor,
            cap: cap_mb.max(2) * 1024 * 1024,
            current: None,
            segment: 0,
            segment_bytes: 0,
            kept: Vec::new(),
            partial: [Vec::new(), Vec::new()],
            summary: Summary { state: "none".into(), ..Summary::default() },
        };
        match home_of(root, run, &writer.modes) {
            Ok(dir) => writer.dir = Some(dir),
            Err(error) => writer.fail(&error),
        }
        writer
    }

    /// Writing stopped for good: the run goes on, and its record says the log was lost and why.
    fn fail(&mut self, error: &std::io::Error) {
        if self.summary.error.is_empty() {
            self.summary.error = error.to_string();
            self.summary.state = "lost".into();
        }
        self.current = None;
    }

    pub fn failed(&self) -> Option<&str> {
        (!self.summary.error.is_empty()).then_some(self.summary.error.as_str())
    }

    pub fn bytes(&self) -> u64 {
        self.summary.bytes
    }

    fn place(&self) -> std::io::Result<&Dir> {
        self.dir.as_ref().ok_or_else(|| std::io::Error::other("the run has no log directory"))
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        if self.current.take().is_some() {
            self.kept.push((self.segment, self.segment_bytes));
        }
        // The beginning (a quarter of the cap) and the end stay; the oldest segment after the
        // beginning goes.
        let head = (self.cap / 4 / SEGMENT_BYTES).max(1) as usize;
        while self.kept.iter().map(|(_, bytes)| bytes).sum::<u64>() + SEGMENT_BYTES > self.cap && self.kept.len() > head {
            let (number, bytes) = self.kept.remove(head);
            self.place()?.remove(&segment_name(number))?;
            self.summary.dropped_bytes += bytes;
            self.summary.state = "truncated".into();
        }
        self.segment += 1;
        self.segment_bytes = 0;
        self.current = Some(self.place()?.append(&segment_name(self.segment), self.modes.file)?);
        Ok(())
    }

    fn append(&mut self, entry: &str) -> std::io::Result<()> {
        if self.current.is_none() || self.segment_bytes >= SEGMENT_BYTES {
            self.rotate()?;
        }
        let file = self.current.as_mut().ok_or_else(|| std::io::Error::other("no log segment"))?;
        file.write_all(entry.as_bytes())
    }

    fn record(&mut self, stream: usize, line: &[u8]) {
        if self.failed().is_some() {
            return;
        }
        let text = self.redactor.line(stream, &String::from_utf8_lossy(line));
        let entry = format!("{} {} {}\n", self.began.elapsed().as_millis(), if stream == 0 { 'o' } else { 'e' }, text.trim_end_matches('\r'));
        match self.append(&entry) {
            Ok(()) => {
                self.segment_bytes += entry.len() as u64;
                self.summary.bytes += entry.len() as u64;
                if self.summary.state == "none" {
                    self.summary.state = "kept".into();
                }
            }
            Err(error) => self.fail(&error),
        }
    }

    /// Takes output as it arrives: whole lines are written, the rest waits for its end.
    pub fn write(&mut self, stream: usize, bytes: &[u8]) {
        let mut pending = std::mem::take(&mut self.partial[stream]);
        pending.extend_from_slice(bytes);
        let mut start = 0;
        while let Some(end) = pending[start..].iter().position(|byte| *byte == b'\n') {
            self.record(stream, &pending[start..start + end]);
            start += end + 1;
        }
        let mut rest = pending.split_off(start);
        while rest.len() > LINE_BYTES {
            let tail = rest.split_off(LINE_BYTES);
            self.record(stream, &rest);
            rest = tail;
        }
        self.partial[stream] = rest;
    }

    /// Writes what is left, compresses the segments and says what was kept.
    pub fn close(&mut self) -> Summary {
        for stream in 0..2 {
            let rest = std::mem::take(&mut self.partial[stream]);
            if !rest.is_empty() {
                self.record(stream, &rest);
            }
        }
        if self.current.take().is_some() {
            self.kept.push((self.segment, self.segment_bytes));
        }
        if let Some(dir) = &self.dir {
            for (number, _) in &self.kept {
                let _ = compress(dir, &segment_name(*number));
            }
            if let Ok(text) = serde_json::to_string(&self.summary) {
                let _ = dir.write("summary.json", self.modes.file, text.as_bytes());
            }
        }
        self.summary.clone()
    }
}

fn segment_name(number: u32) -> String {
    format!("{number:06}.log")
}

/// Replaces a segment by its compressed form. A failure leaves the plain segment, which reads the same.
fn compress(dir: &Dir, name: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut plain = dir.read(name)?;
    // Whoever could read the segment can read its compressed form, and nobody else.
    let mode = plain.metadata()?.permissions().mode() & 0o660;
    let mut encoder = GzEncoder::new(dir.append(&format!("{name}.gz"), mode)?, Compression::fast());
    std::io::copy(&mut plain, &mut encoder)?;
    encoder.finish()?;
    dir.remove(name)
}

/// The directory of a run's log, reached from the queue's one name at a time: where a link was left
/// in the place of a directory there is no log, wherever the link points. Any queue may hold both forms
/// of [`home_of`]: up to 0.14.0 a shared one had areas too. The one directly in `logs/` is read first:
/// once a run has its log there, nobody but its user can take it away.
fn place(root: &Path, run: &str) -> Option<Dir> {
    if !names_a_run(run) {
        return None;
    }
    let logs = Dir::open(root).and_then(|queue| queue.enter(LOGS)).ok()?;
    logs.enter(run).or_else(|_| logs.enter(&run[..2])?.enter(run)).ok()
}

fn segments(dir: &Dir) -> Vec<(u32, String)> {
    let mut found: Vec<(u32, String)> = dir
        .names()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| {
            let number = name.strip_suffix(".log.gz").or_else(|| name.strip_suffix(".log"))?.parse().ok()?;
            Some((number, name))
        })
        .collect();
    found.sort();
    // While a segment is being compressed both of its forms are there: the plain one is whole, read it
    // once (it sorts first).
    found.dedup_by_key(|(number, _)| *number);
    found
}

fn open(dir: &Dir, name: &str) -> std::io::Result<Box<dyn Read>> {
    let file = dir.read(name)?;
    // A segment is a file: anything else left under its name is not read (it could never end).
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    Ok(if name.ends_with(".gz") { Box::new(GzDecoder::new(file)) } else { Box::new(file) })
}

fn parse(line: &str) -> Option<Record> {
    let (ms, rest) = line.split_once(' ')?;
    let (stream, text) = rest.split_once(' ').unwrap_or((rest, ""));
    let stream = match stream {
        "o" => "out",
        "e" => "err",
        _ => return None,
    };
    Some(Record { seq: 0, ms: ms.parse().ok()?, stream: stream.into(), text: text.into() })
}

/// The position of line `line` of segment `segment`.
fn position(segment: u32, line: u64) -> u64 {
    (u64::from(segment) << 32) | line.min(u64::from(u32::MAX))
}

/// Every record of a run from `skip` on. A run that is still going yields what it has written so far.
pub fn read(root: &Path, run: &str, skip: usize) -> Vec<Record> {
    records(root, run, None).into_iter().skip(skip).collect()
}

/// Every record of a run after position `after` (all of them without one), each with its position.
pub fn read_after(root: &Path, run: &str, after: Option<u64>) -> Vec<Record> {
    records(root, run, after)
}

fn records(root: &Path, run: &str, after: Option<u64>) -> Vec<Record> {
    let mut records = Vec::new();
    let mut expected = 1;
    let dir = place(root, run);
    let wanted = |seq: u64| after.is_none_or(|after| seq > after);
    for (number, name) in dir.as_ref().map(segments).unwrap_or_default() {
        if number > expected {
            // Placed just before the first line of the segment that follows what was dropped.
            let seq = position(number, 0).saturating_sub(1);
            if wanted(seq) {
                records.push(Record {
                    seq,
                    ms: 0,
                    stream: "gap".into(),
                    text: format!("{} segment(s) dropped: the run outgrew its log cap", number - expected),
                });
            }
        }
        expected = number + 1;
        if after.is_some_and(|after| position(number + 1, 0) <= after) {
            continue; // everything in it was read already
        }
        let Some(dir) = dir.as_ref() else { continue };
        // A plain segment compressed between the listing and now is read in its compressed form.
        let reader = open(dir, &name).or_else(|_| open(dir, &format!("{name}.gz")));
        let Ok(reader) = reader else { continue };
        for (line, mut record) in finished_lines(reader).filter_map(|line| parse(&line)).enumerate() {
            record.seq = position(number, line as u64);
            if wanted(record.seq) {
                records.push(record);
            }
        }
    }
    records
}

/// The lines of a segment the writer finished. Each entry is written with its `\n`: a last line without
/// one is still being written, and is read whole (at the same position) once it is.
fn finished_lines(reader: impl Read) -> impl Iterator<Item = String> {
    let mut reader = BufReader::new(reader);
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        match reader.read_until(b'\n', &mut line) {
            Ok(_) if line.last() == Some(&b'\n') => {
                line.pop();
                Some(String::from_utf8_lossy(&line).into_owned())
            }
            _ => None,
        }
    })
}

/// The end of a run's output as the command printed it, at most `limit` bytes.
pub fn tail(root: &Path, run: &str, limit: usize) -> String {
    let records = read(root, run, 0);
    let mut lines: Vec<&str> = Vec::new();
    let mut size = 0;
    for record in records.iter().rev() {
        size += record.text.len() + 1;
        if size > limit && !lines.is_empty() {
            break;
        }
        lines.push(&record.text);
    }
    lines.reverse();
    lines.iter().map(|line| format!("{line}\n")).collect()
}

pub fn summary(root: &Path, run: &str) -> Option<Summary> {
    let mut text = String::new();
    open(&place(root, run)?, "summary.json").ok()?.take(1 << 20).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// The runs with a log directly in `logs/` that is this user's, whatever the ledger says of them. A link
/// is nobody's log, and another user's is theirs to look after.
pub fn mine(root: &Path) -> Vec<String> {
    let Ok(logs) = Dir::open(root).and_then(|queue| queue.enter(LOGS)) else {
        return Vec::new();
    };
    let me = crate::sys::effective_uid();
    let is_mine = |run: &String| crate::sys::is_id(run) && logs.enter(run).and_then(|dir| dir.owner()).is_ok_and(|owner| owner == me);
    logs.names().unwrap_or_default().into_iter().filter(is_mine).collect()
}

/// True when some output of the run is on disk, and not only the note of how its log ended.
pub fn has_output(root: &Path, run: &str) -> bool {
    place(root, run).is_some_and(|dir| !segments(&dir).is_empty())
}

/// The last time anything of a run's log was written: the newest of its directory and its files. Nothing
/// when that cannot be told.
pub fn last_written(root: &Path, run: &str) -> Option<f64> {
    let dir = place(root, run)?;
    let mut newest = dir.modified(".")?;
    for name in dir.names().ok()? {
        newest = newest.max(dir.modified(&name)?);
    }
    Some(newest)
}

/// Bytes a run's log takes on disk.
pub fn disk_bytes(root: &Path, run: &str) -> u64 {
    let Some(dir) = place(root, run) else {
        return 0;
    };
    dir.names().unwrap_or_default().iter().filter_map(|name| dir.size(name)).sum()
}

/// Removes a run's log; its record in the ledger stays. True when nothing of it is left on disk. In a
/// queue its users share, the log of another user's run is not this user's to remove.
pub fn remove(root: &Path, run: &str) -> bool {
    if !names_a_run(run) {
        return true;
    }
    let gone_from = |holder: std::io::Result<Dir>| match holder {
        Ok(holder) => {
            let _ = holder.remove_tree(run);
            !holder.has(run)
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    // Down from the queue's directory one name at a time: a link left where an area should be leads nowhere.
    let logs = || Dir::open(root).and_then(|queue| queue.enter(LOGS));
    let area_clear = gone_from(logs().and_then(|logs| logs.enter(&run[..2])));
    gone_from(logs()) && area_clear
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log of a run in a user's own queue.
    fn run_dir(root: &Path, run: &str) -> Option<std::path::PathBuf> {
        names_a_run(run).then(|| root.join(LOGS).join(&run[..2]).join(run))
    }

    /// Whoever owns a directory renames what others keep in it, sticky or not. Two users are needed to see
    /// it done (`scripts/evidence/shared-queue.sh`); that no such directory is used can be seen by one.
    #[test]
    fn in_a_shared_queue_a_log_is_kept_directly_where_only_the_administrator_is_the_owner() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        crate::authority::lay_out(root.path());
        let logs = root.path().join(LOGS);
        // What 0.14.0 left: an area somebody made, with a log of this user's in it.
        let area = logs.join("ab");
        std::fs::create_dir_all(area.join("abc1")).unwrap();
        std::fs::set_permissions(&area, std::fs::Permissions::from_mode(0o3770)).unwrap();
        std::fs::write(area.join("abc1").join("000001.log"), "3 o from before\n").unwrap();
        let mut w = writer(root.path(), "abc2", 4);
        w.write(0, b"from now\n");
        w.close();
        assert_eq!(std::fs::metadata(logs.join("abc2")).unwrap().mode() & 0o7777, 0o2750);
        assert!(!area.join("abc2").exists() && w.failed().is_none(), "the area is there, and is not used");
        assert_eq!((tail(root.path(), "abc1", 100).as_str(), tail(root.path(), "abc2", 100).as_str()), ("from before\n", "from now\n"));
        assert_eq!(disk_bytes(root.path(), "abc1"), 16);
        // Another log left in the area under the name of a run is not taken for the run's.
        std::fs::create_dir(area.join("abc2")).unwrap();
        std::fs::write(area.join("abc2").join("000001.log"), "3 o forged\n").unwrap();
        assert_eq!(tail(root.path(), "abc2", 100), "from now\n");
        assert!(remove(root.path(), "abc1") && remove(root.path(), "abc2"));
        assert!(read(root.path(), "abc1", 0).is_empty() && read(root.path(), "abc2", 0).is_empty());
        // The name of an area is not the name of a run.
        assert!(remove(root.path(), "ab") && area.is_dir() && writer(root.path(), "ab", 4).failed().is_some());
    }

    fn writer(root: &Path, run: &str, cap_mb: u64) -> Writer {
        Writer::create(root, run, cap_mb, Redactor::new(&[], std::iter::empty()))
    }

    #[test]
    fn a_reader_resumes_after_its_last_record_without_losing_or_repeating_one() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab06", 4);
        for n in 0..5 {
            w.write(0, format!("line {n}\n").as_bytes());
        }
        let first = read_after(root.path(), "ab06", None);
        assert_eq!(first.len(), 5);
        assert!(first.windows(2).all(|p| p[0].seq < p[1].seq), "positions increase");
        for n in 5..8 {
            w.write(1, format!("line {n}\n").as_bytes());
        }
        // Compressing at the end changes no position.
        w.close();
        let rest = read_after(root.path(), "ab06", first.last().map(|r| r.seq));
        let texts: Vec<&str> = rest.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["line 5", "line 6", "line 7"]);
        let all = read_after(root.path(), "ab06", None);
        assert_eq!(all.iter().map(|r| r.seq).collect::<Vec<_>>()[..5], first.iter().map(|r| r.seq).collect::<Vec<_>>()[..]);
    }

    #[test]
    fn a_line_still_being_written_is_read_once_it_is_whole() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab08", 4);
        w.write(0, b"first\n");
        let run = run_dir(root.path(), "ab08").unwrap();
        let segment = run.join("000001.log");
        let whole = std::fs::read_to_string(&segment).unwrap();
        // The writer stopped halfway through its next entry, as a reader may find it.
        let mut file = std::fs::OpenOptions::new().append(true).open(&segment).unwrap();
        let next = whole.replace("first", "second");
        let (head, end) = next.as_bytes().split_at(whole.len() - 4);
        file.write_all(head).unwrap();
        let seen = read_after(root.path(), "ab08", None);
        assert_eq!(seen.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["first"], "the half line is not delivered");
        file.write_all(end).unwrap();
        let rest = read_after(root.path(), "ab08", seen.last().map(|r| r.seq));
        assert_eq!(rest.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["second"], "and arrives whole");
    }

    #[test]
    fn a_segment_being_compressed_is_read_once() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab07", 4);
        w.write(0, b"only\n");
        w.close();
        // Both forms present, as while `compress` runs.
        let run = run_dir(root.path(), "ab07").unwrap();
        let gz = run.join("000001.log.gz");
        let mut plain = String::new();
        std::io::Read::read_to_string(&mut GzDecoder::new(std::fs::File::open(&gz).unwrap()), &mut plain).unwrap();
        std::fs::write(run.join("000001.log"), plain).unwrap();
        let texts: Vec<String> = read(root.path(), "ab07", 0).into_iter().map(|r| r.text).collect();
        assert_eq!(texts, ["only"]);
    }

    #[test]
    fn a_log_is_read_from_the_runs_own_directory_and_never_through_a_link() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab05", 4);
        w.write(0, b"mine\n");
        w.close();
        assert_eq!((read(root.path(), "ab05", 0).len(), summary(root.path(), "ab05").is_some()), (1, true));
        assert!(disk_bytes(root.path(), "ab05") > 0);
        // The same files, reached through a link somebody left where the area was: not this run's log.
        let (area, elsewhere) = (root.path().join("logs").join("ab"), root.path().join("elsewhere"));
        std::fs::rename(&area, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &area).unwrap();
        assert!(read(root.path(), "ab05", 0).is_empty() && summary(root.path(), "ab05").is_none());
        assert_eq!(disk_bytes(root.path(), "ab05"), 0);
        // Nor is a segment that is a link to a file, or something that is not a file at all.
        std::fs::remove_file(&area).unwrap();
        std::fs::rename(&elsewhere, &area).unwrap();
        let run = run_dir(root.path(), "ab05").unwrap();
        std::fs::write(root.path().join("other"), "0 o theirs\n").unwrap();
        std::os::unix::fs::symlink(root.path().join("other"), run.join("000002.log")).unwrap();
        std::fs::create_dir(run.join("000003.log")).unwrap();
        let texts: Vec<String> = read(root.path(), "ab05", 0).into_iter().map(|record| record.text).collect();
        assert_eq!(texts, ["mine"]);
    }

    #[test]
    fn output_is_kept_in_order_with_its_stream_and_readable_before_the_run_ends() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab01", 4);
        w.write(0, b"first\nsec");
        w.write(1, b"warning: x\n");
        let live = read(root.path(), "ab01", 0);
        assert_eq!(live.iter().map(|r| (r.stream.as_str(), r.text.as_str())).collect::<Vec<_>>(), [("out", "first"), ("err", "warning: x")]);
        w.write(0, b"ond\r\nno newline at the end");
        let done = w.close();
        assert_eq!((done.state.as_str(), done.dropped_bytes), ("kept", 0));
        let all = read(root.path(), "ab01", 0);
        assert_eq!(all.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["first", "warning: x", "second", "no newline at the end"]);
        assert_eq!(read(root.path(), "ab01", 3).len(), 1, "a follower reads only what is new");
        assert_eq!(tail(root.path(), "ab01", 30), "second\nno newline at the end\n");
        assert_eq!(summary(root.path(), "ab01"), Some(done));
        assert!(run_dir(root.path(), "ab01").unwrap().join("000001.log.gz").is_file(), "finished segments are compressed");
        assert!(disk_bytes(root.path(), "ab01") > 0);
    }

    #[test]
    fn a_log_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab02", 4);
        w.write(0, b"x\n");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&run_dir(root.path(), "ab02").unwrap()), 0o700);
        assert_eq!(mode(&run_dir(root.path(), "ab02").unwrap().join("000001.log")), 0o600);
        w.close();
        assert_eq!(mode(&run_dir(root.path(), "ab02").unwrap().join("000001.log.gz")), 0o600);
    }

    #[test]
    fn a_run_that_outgrows_its_cap_keeps_its_beginning_and_its_end() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab03", 4);
        let line = format!("{}\n", "x".repeat(1000));
        for n in 0..12_000 {
            w.write(0, format!("{n:06} {line}").as_bytes());
        }
        let done = w.close();
        assert_eq!(done.state, "truncated");
        assert!(done.dropped_bytes > 6 * 1024 * 1024, "{done:?}");
        let records = read(root.path(), "ab03", 0);
        assert!(records.first().unwrap().text.starts_with("000000 "));
        assert!(records.last().unwrap().text.starts_with("011999 "));
        assert_eq!(records.iter().filter(|r| r.stream == "gap").count(), 1, "the gap is marked where it is");
        assert!(disk_bytes(root.path(), "ab03") < 1024 * 1024, "compressed");
    }

    #[test]
    fn a_very_long_line_is_split_and_secrets_never_reach_the_disk() {
        let root = tempfile::tempdir().unwrap();
        let env = vec![("DEPLOY_TOKEN".to_string(), "tok-12345678".to_string())];
        let mut w = Writer::create(root.path(), "ab04", 4, Redactor::new(&[], env.into_iter()));
        w.write(0, "y".repeat(40_000).as_bytes());
        w.write(1, b"using tok-12345678 now\n");
        w.close();
        let records = read(root.path(), "ab04", 0);
        assert_eq!(records.iter().filter(|r| r.stream == "out").map(|r| r.text.len()).collect::<Vec<_>>(), [16_384, 16_384, 7232]);
        assert_eq!(records.iter().find(|r| r.stream == "err").unwrap().text, "using [redacted] now");
    }

    #[test]
    fn a_log_that_cannot_be_written_is_reported_as_lost_not_as_empty() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("logs"), "a file where the directory should be").unwrap();
        let mut w = writer(root.path(), "ab05", 4);
        w.write(0, b"output nobody can keep\n");
        assert!(w.failed().is_some());
        let done = w.close();
        assert_eq!(done.state, "lost");
        assert!(!done.error.is_empty());
    }

    #[test]
    fn removing_a_log_touches_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let mut w = writer(root.path(), "ab06", 4);
        w.write(0, b"x\n");
        w.close();
        assert!(remove(root.path(), "ab06"));
        assert!(read(root.path(), "ab06", 0).is_empty() && root.path().join("logs").is_dir());
        assert!(remove(root.path(), "ab06"), "nothing of it is left, however often it is asked");
        // What cannot be removed is said: its record is what still knows there is a log.
        let mut w = writer(root.path(), "ab07", 4);
        w.write(0, b"x\n");
        w.close();
        let area = root.path().join("logs").join("ab");
        std::fs::set_permissions(&area, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
        let gone = remove(root.path(), "ab07");
        std::fs::set_permissions(&area, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        // Root removes whatever the permissions say.
        assert!(!gone || crate::sys::effective_uid() == 0);
    }
}
