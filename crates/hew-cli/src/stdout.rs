//! Writes to stdout for every printer in this crate.
//!
//! A reader that has gone away (`hew-cli run script | head -1`) is not an
//! error to report, and it cuts no work short: a one-shot command stops
//! writing and carries on. It runs every frame, performs every save, and
//! exits with the status it would have had; a failure its reply would have
//! carried goes to stderr instead ([`print_failure`]). A stream command,
//! whose output is its whole purpose (`mcp`, `events`, the `plugin dev`
//! watch), writes with [`stream_to`], which ends the process with status 0.
//! Any other write failure is reported on stderr and exits 1. Rust ignores
//! SIGPIPE, so the closed pipe shows up here as an error instead of killing
//! the process.

use std::fmt::Display;
use std::io::{self, ErrorKind, Write};
use std::sync::atomic::{AtomicU8, Ordering};

/// Where [`print`] and [`print_failure`] send their text.
static REPLIES: AtomicU8 = AtomicU8::new(TO_STDOUT);
const TO_STDOUT: u8 = 0;
const TO_STDERR: u8 = 1;
const NOWHERE: u8 = 2;

/// Records that `file` now holds an export. Where it is also the file behind
/// stdout, no reply is added to it: replies go to stderr, or nowhere when
/// stderr is that file too (`> out 2>&1`).
#[cfg(unix)]
pub(crate) fn holds_a_file(file: &std::fs::File) {
    use std::os::fd::AsFd;
    use std::os::unix::fs::MetadataExt;

    let identity = |meta: io::Result<std::fs::Metadata>| meta.ok().map(|m| (m.dev(), m.ino()));
    let behind = |fd: std::os::fd::BorrowedFd<'_>| {
        identity(
            fd.try_clone_to_owned()
                .and_then(|fd| std::fs::File::from(fd).metadata()),
        )
    };
    let Some(exported) = identity(file.metadata()) else {
        return;
    };
    if behind(io::stdout().as_fd()) != Some(exported) {
        return;
    }
    let to = if behind(io::stderr().as_fd()) == Some(exported) {
        NOWHERE
    } else {
        TO_STDERR
    };
    REPLIES.store(to, Ordering::Relaxed);
}

/// Writes `text` verbatim to stdout and flushes it. Callers add their own
/// newline, so a help page that already ends in one prints unchanged.
/// Returns false when the reader has gone away and nothing was delivered.
pub fn print(text: impl Display) -> bool {
    match REPLIES.load(Ordering::Relaxed) {
        TO_STDOUT => print_to(&mut io::stdout().lock(), text),
        TO_STDERR => {
            eprint!("{text}");
            true
        }
        NOWHERE => true,
        _ => unreachable!("REPLIES holds one of its three values"),
    }
}

/// [`print`] for a line that reports a failure: with no reader on stdout it
/// goes to stderr, so the failure is never silent.
pub fn print_failure(line: impl Display) {
    match REPLIES.load(Ordering::Relaxed) {
        TO_STDOUT => print_failure_to(&mut io::stdout().lock(), line),
        TO_STDERR => eprintln!("{line}"),
        NOWHERE => {}
        _ => unreachable!("REPLIES holds one of its three values"),
    }
}

/// [`print_failure`] for a command that takes its output stream as a
/// parameter. Adds the newline.
pub fn print_failure_to(out: &mut dyn Write, line: impl Display) {
    if !print_to(out, format_args!("{line}\n")) {
        eprintln!("{line}");
    }
}

/// [`print`] for any writer bound for stdout: a command that takes its
/// output stream as a parameter.
pub fn print_to(out: &mut dyn Write, text: impl Display) -> bool {
    let written = write!(out, "{text}").and_then(|()| out.flush());
    match written {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::BrokenPipe => false,
        Err(e) => {
            eprintln!("hew-cli: cannot write to stdout: {e}");
            std::process::exit(1);
        }
    }
}

/// [`print_to`] for a stream command: with the reader gone there is nothing
/// left to do, so the process exits with status 0 at once, saying nothing.
pub fn stream_to(out: &mut dyn Write, text: impl Display) {
    if !print_to(out, text) {
        std::process::exit(0);
    }
}
