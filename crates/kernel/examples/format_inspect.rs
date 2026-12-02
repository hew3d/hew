//! `format-inspect`: print the raw structure of a `.hew` file.
//!
//! ```text
//! cargo run -p kernel --example format_inspect -- <file.hew>
//! ```
//!
//! Prints the container number, `needs_hew`, the `features` table, the
//! post-baseline keys per `sid`, the block tags of each geometry buffer and
//! the claimed zip entries. It reads the zip and the manifest text itself
//! (the scanner in `tests/common/format_scan.rs`) and never goes through the
//! kernel's reader, so it can describe a file the reader refuses. It is an
//! example target and is not part of any production build.

#[path = "../tests/common/format_scan.rs"]
mod format_scan;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: format_inspect <file.hew>");
        std::process::exit(2);
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    match format_scan::scan(&bytes) {
        Ok(scan) => print!("{}", scan.render()),
        Err(e) => {
            eprintln!("{path}: not a readable container: {e}");
            std::process::exit(1);
        }
    }
}
