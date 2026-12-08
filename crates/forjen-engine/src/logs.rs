//! The output of every run, on disk: written as it is produced, so what a run printed before it died is
//! still there; bounded per run and per machine; private to the user; and never inside the database.
//!
//! A run's log is a directory of numbered segments. Each line is `<ms since start> <o|e> <text>`, with
//! `o` for standard output and `e` for standard error, in the order the engine received them. When a
//! run outgrows its cap, the middle goes and the beginning and the end stay. Finished segments are
//! compressed.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};

use crate::redact::Redactor;
use crate::sys::{Modes, append_to, make_dirs};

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
    pub ms: u64,
    /// `out`, `err`, or `gap` for the place where the middle of a long log was dropped.
    pub stream: String,
    pub text: String,
}

/// Where a run's log lives. Only for an identifier that is nothing but hexadecimal digits: what names
/// a run may come from another machine's export, and must not be able to name anything else on disk.
pub fn run_dir(root: &Path, run: &str) -> Option<PathBuf> {
    let plain = run.len() >= 2 && run.bytes().all(|b| b.is_ascii_hexdigit());
    plain.then(|| root.join("logs").join(&run[..2]).join(run))
}

pub struct Writer {
    dir: PathBuf,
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
            // A name that is not a run's gets a directory that cannot be created: its log is reported lost.
            dir: run_dir(root, run).unwrap_or_else(|| root.join("logs").join("\0")),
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
        if let Err(error) = make_dirs(root, &writer.dir, writer.modes.dir) {
            writer.fail(&error);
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

    fn segment_path(&self, number: u32) -> PathBuf {
        self.dir.join(format!("{number:06}.log"))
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
            std::fs::remove_file(self.segment_path(number))?;
            self.summary.dropped_bytes += bytes;
            self.summary.state = "truncated".into();
        }
        self.segment += 1;
        self.segment_bytes = 0;
        self.current = Some(append_to(&self.segment_path(self.segment), self.modes.file)?);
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
        for (number, _) in &self.kept {
            let _ = compress(&self.segment_path(*number));
        }
        if let Ok(text) = serde_json::to_string(&self.summary) {
            let _ = std::fs::write(self.dir.join("summary.json"), text);
        }
        self.summary.clone()
    }
}

/// Replaces a segment by its compressed form. A failure leaves the plain segment, which reads the same.
fn compress(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let target = path.with_extension("log.gz");
    // Whoever could read the segment can read its compressed form, and nobody else.
    let mode = std::fs::metadata(path)?.permissions().mode() & 0o660;
    let mut encoder = GzEncoder::new(append_to(&target, mode)?, Compression::fast());
    std::io::copy(&mut File::open(path)?, &mut encoder)?;
    encoder.finish()?;
    std::fs::remove_file(path)
}

/// The segments of a run in order, each with its number.
fn segments(dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let number = name.strip_suffix(".log.gz").or_else(|| name.strip_suffix(".log"))?.parse().ok()?;
            Some((number, entry.path()))
        })
        .collect();
    found.sort();
    found
}

fn open(path: &Path) -> std::io::Result<Box<dyn Read>> {
    let file = File::open(path)?;
    Ok(if path.extension().is_some_and(|ext| ext == "gz") { Box::new(GzDecoder::new(file)) } else { Box::new(file) })
}

fn parse(line: &str) -> Option<Record> {
    let (ms, rest) = line.split_once(' ')?;
    let (stream, text) = rest.split_once(' ').unwrap_or((rest, ""));
    let stream = match stream {
        "o" => "out",
        "e" => "err",
        _ => return None,
    };
    Some(Record { ms: ms.parse().ok()?, stream: stream.into(), text: text.into() })
}

/// Every record of a run from `skip` on. A run that is still going yields what it has written so far.
pub fn read(root: &Path, run: &str, skip: usize) -> Vec<Record> {
    let mut records = Vec::new();
    let mut expected = 1;
    for (number, path) in run_dir(root, run).map(|dir| segments(&dir)).unwrap_or_default() {
        if number != expected {
            records.push(Record {
                ms: 0,
                stream: "gap".into(),
                text: format!("{} segment(s) dropped: the run outgrew its log cap", number - expected),
            });
        }
        expected = number + 1;
        if let Ok(reader) = open(&path) {
            records.extend(BufReader::new(reader).lines().map_while(Result::ok).filter_map(|line| parse(&line)));
        }
    }
    records.into_iter().skip(skip).collect()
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
    serde_json::from_str(&std::fs::read_to_string(run_dir(root, run)?.join("summary.json")).ok()?).ok()
}

/// Bytes a run's log takes on disk.
pub fn disk_bytes(root: &Path, run: &str) -> u64 {
    let Some(Ok(entries)) = run_dir(root, run).map(std::fs::read_dir) else {
        return 0;
    };
    entries.flatten().filter_map(|entry| entry.metadata().ok()).map(|meta| meta.len()).sum()
}

/// Removes a run's log. Its record in the ledger stays.
pub fn remove(root: &Path, run: &str) -> bool {
    run_dir(root, run).is_some_and(|dir| std::fs::remove_dir_all(dir).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writer(root: &Path, run: &str, cap_mb: u64) -> Writer {
        Writer::create(root, run, cap_mb, Redactor::new(&[], std::iter::empty()))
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
        assert!(!remove(root.path(), "ab06"));
    }
}
