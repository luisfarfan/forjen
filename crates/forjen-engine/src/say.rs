//! Printing for a reader who may leave before the end (`forjen runs list | head -1`).
//!
//! The standard macros panic when nobody is there to read, and in the release build a panic aborts the
//! process: a crash report for a pipe that closed. The macros of this module take their names, so every
//! module of the engine and of the command line prints through here (and the lints `print_stdout` and
//! `print_stderr` refuse the standard ones, however they are named). Once the reader is gone what is left
//! to say is dropped and the command goes on: what it was writing is written whole, a run is supervised
//! and recorded to its end, and the exit code is the one it would have had. A command that never ends by
//! itself (`--follow`) writes directly, and ends when that fails.
//!
//! `SIGPIPE` is left as it is, ignored: with the default action the supervisor of a run would be killed
//! in the middle of it. The standard library gives the commands it starts the default action back.

use std::fmt::Arguments;
use std::io::{Error, ErrorKind, Write};

/// Whether somebody still reads, from what became of something written: false is a reader who left,
/// which is not a failure, and any other error is one.
pub fn still_read(written: Result<(), Error>) -> Result<bool, Error> {
    match written {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error),
    }
}

/// The same for whoever goes on either way.
pub fn unless_left(written: Result<(), Error>) -> Result<(), Error> {
    still_read(written).map(|_| ())
}

/// Standard output, for what takes a writer.
pub struct Out;

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, Error> {
        self.write_all(bytes).map(|()| bytes.len())
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Error> {
        unless_left(std::io::stdout().write_all(bytes))
    }

    fn flush(&mut self) -> Result<(), Error> {
        unless_left(std::io::stdout().flush())
    }
}

/// Any other failure to print is as loud as it is in the standard library: a full disk under a
/// redirection must not pass for a whole answer.
fn printed(name: &str, written: Result<(), Error>) {
    if let Err(error) = unless_left(written) {
        panic!("failed printing to {name}: {error}");
    }
}

pub fn out(text: Arguments) {
    printed("stdout", std::io::stdout().lock().write_fmt(text));
}

pub fn err(text: Arguments) {
    printed("stderr", std::io::stderr().lock().write_fmt(text));
}

#[macro_export]
macro_rules! print {
    ($($text:tt)*) => { $crate::say::out(::std::format_args!($($text)*)) };
}

#[macro_export]
macro_rules! println {
    () => { $crate::say::out(::std::format_args!("\n")) };
    ($($text:tt)*) => { $crate::say::out(::std::format_args!("{}\n", ::std::format_args!($($text)*))) };
}

#[macro_export]
macro_rules! eprint {
    ($($text:tt)*) => { $crate::say::err(::std::format_args!($($text)*)) };
}

#[macro_export]
macro_rules! eprintln {
    () => { $crate::say::err(::std::format_args!("\n")) };
    ($($text:tt)*) => { $crate::say::err(::std::format_args!("{}\n", ::std::format_args!($($text)*))) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reader_who_left_is_not_a_failure() {
        assert!(still_read(Ok(())).unwrap() && !still_read(Err(ErrorKind::BrokenPipe.into())).unwrap());
        assert_eq!(unless_left(Err(ErrorKind::StorageFull.into())).unwrap_err().kind(), ErrorKind::StorageFull);
        printed("stdout", Err(ErrorKind::BrokenPipe.into()));
        assert!(std::panic::catch_unwind(|| printed("stdout", Err(ErrorKind::StorageFull.into()))).is_err());
    }
}
