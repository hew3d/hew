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

/// Stdout and stderr as they were before [`holds_a_file`] pointed them
/// elsewhere.
#[cfg(unix)]
static ORIGINAL: [std::sync::OnceLock<std::fs::File>; 2] =
    [std::sync::OnceLock::new(), std::sync::OnceLock::new()];

/// What stdout (1) or stderr (2) was, where [`holds_a_file`] has since
/// pointed it elsewhere: a later export to `/dev/stdout` still means that.
#[cfg(unix)]
pub(crate) fn original(number: u32) -> Option<io::Result<std::fs::File>> {
    let held = ORIGINAL.get(number.checked_sub(1)? as usize)?.get()?;
    Some(held.try_clone())
}

/// Records that `file`, this process's stdout or stderr, is about to hold an
/// export: nothing printed from here on may be added to it. A stream that is
/// that file is pointed elsewhere for the rest of the process. Stdout goes to
/// stderr, so a reply or protocol frame is not lost; a stream with nowhere
/// else to go (`> out 2>&1`, or stderr itself) goes nowhere.
#[cfg(unix)]
pub(crate) fn holds_a_file(file: &std::fs::File) -> io::Result<()> {
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    use std::os::unix::fs::MetadataExt;

    let identity = |meta: io::Result<std::fs::Metadata>| meta.ok().map(|m| (m.dev(), m.ino()));
    let behind = |fd: BorrowedFd<'_>| {
        identity(
            fd.try_clone_to_owned()
                .and_then(|fd| std::fs::File::from(fd).metadata()),
        )
    };
    let Some(exported) = identity(file.metadata()) else {
        return Ok(());
    };
    let out = behind(io::stdout().as_fd()) == Some(exported);
    let err = behind(io::stderr().as_fd()) == Some(exported);
    let point = |from: i32, to: i32| {
        let slot = &ORIGINAL[from as usize - 1];
        if slot.get().is_none() {
            let held = match from {
                1 => io::stdout().as_fd().try_clone_to_owned()?,
                _ => io::stderr().as_fd().try_clone_to_owned()?,
            };
            let _ = slot.set(std::fs::File::from(held));
        }
        // SAFETY: both are open descriptors; dup2 only changes what `from`
        // refers to.
        if unsafe { libc::dup2(to, from) } < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    if err {
        let null = std::fs::OpenOptions::new().write(true).open("/dev/null")?;
        point(2, null.as_raw_fd())?;
    }
    if out {
        // Stderr is elsewhere, or already points nowhere.
        point(1, 2)?;
    }
    Ok(())
}

/// Writes `text` verbatim to stdout and flushes it. Callers add their own
/// newline, so a help page that already ends in one prints unchanged.
/// Returns false when the reader has gone away and nothing was delivered.
pub fn print(text: impl Display) -> bool {
    print_to(&mut io::stdout().lock(), text)
}

/// [`print`] for a line that reports a failure: with no reader on stdout it
/// goes to stderr, so the failure is never silent.
pub fn print_failure(line: impl Display) {
    print_failure_to(&mut io::stdout().lock(), line);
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
