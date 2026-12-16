//! Every `.skp` under the given paths, through everything Hew does with a
//! SketchUp file, checked by reading each result back:
//!
//! 1. open (import into a fresh document);
//! 2. save back unchanged, building on the file (its own container);
//! 3. export whole, without the source, to SketchUp 2017 and to the 2026
//!    container, both its current and its compatibility form;
//! 4. edit — a solid moved, one deleted, a placement moved, another
//!    deleted, a box drawn, a material made translucent, a tag hidden;
//!    whatever the document refuses is skipped and named — and save back;
//! 5. open that save and save it again unchanged (a second generation),
//!    and again three more times.
//!
//! Each written file must parse without desyncs (2017 files must pass the
//! whole-file grammar) and import as the document that was written, by the
//! strict comparison of `tests/common/strict.rs`. One line per file, then
//! a summary; nothing is written to disk unless `--keep <dir>` is given,
//! which keeps each file's step-4 save as `<dir>/<stem>-<container>.skp`
//! (and its expectation `.expect.hew`).
//!
//! As each step ends the process prints `STEP <name> <seconds>s
//! peak_kb=<n>` (and `BEGIN <name>` as it starts), so a process that is
//! killed still leaves its rows. The peak is the resident set's high-water
//! mark since the step began (Linux: `VmHWM`, reset through
//! `clear_refs`); without `/proc` the line has no peak. The images each
//! written file embeds are compared with the source's, and a difference
//! prints an `I-IMAGES` line after the file's row without failing it.
//!
//! ```text
//! cargo run --release -p skp-export --example skp_sweep -- [--max-mb N] [--keep dir] [--resaved] <file or dir> …
//! ```
//!
//! `--resaved` sweeps only SketchUp's re-saves (`*-resaved.skp`, which are
//! otherwise skipped): Hew's files after a trip through SketchUp, opened in
//! Hew and edited again.

#[path = "../tests/common/mod.rs"]
mod common;

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::sweep::{Want, check_counting, edit, images_in, open, walk};
use skp_export::{Target, WriteEnv, export, save};

const ENV: WriteEnv = WriteEnv {
    unix_time: 1_800_000_000,
    seed: 5,
};

/// Whether the resident set's high-water mark can be reset between steps.
fn reset_peak() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

/// The resident set's high-water mark in KiB (`VmHWM`), where `/proc` has it.
fn peak_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// One step: its start is printed at once, its time and peak memory as it
/// ends (also when it ends in a panic).
struct Step {
    name: &'static str,
    began: Instant,
    reset: bool,
}

impl Step {
    fn begin(name: &'static str) -> Step {
        println!("BEGIN {name}");
        let reset = reset_peak();
        Step {
            name,
            began: Instant::now(),
            reset,
        }
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        let mut line = format!(
            "STEP {} {:.2}s",
            self.name,
            self.began.elapsed().as_secs_f64()
        );
        if let Some(kb) = peak_kb() {
            line += &format!(" peak_kb={kb}");
            if !self.reset {
                line += " (since the process began)";
            }
        }
        if std::thread::panicking() {
            line += " panicked";
        }
        println!("{line}");
    }
}

fn timed<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    let _step = Step::begin(name);
    f()
}

fn main() {
    let mut max_mb = 130u64;
    let mut keep: Option<PathBuf> = None;
    let mut resaved = false;
    let mut roots = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--max-mb" => max_mb = args.next().unwrap().parse().unwrap(),
            "--keep" => keep = Some(PathBuf::from(args.next().unwrap())),
            "--resaved" => resaved = true,
            _ => roots.push(PathBuf::from(a)),
        }
    }
    if let Some(k) = &keep {
        std::fs::create_dir_all(k).unwrap();
    }
    let mut files = Vec::new();
    for r in &roots {
        walk(r, &mut files, resaved);
    }
    files.sort();
    files.dedup();
    let (mut ok, mut no_import, mut skipped) = (0, 0, 0);
    let mut bad: Vec<String> = Vec::new();
    for f in &files {
        let len = std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
        if len > max_mb << 20 {
            skipped += 1;
            println!("SKIP {} ({} MB)", f.display(), len >> 20);
            continue;
        }
        let bytes = std::fs::read(f).unwrap();
        let t = Instant::now();
        let r = std::panic::catch_unwind(AssertUnwindSafe(|| sweep(&bytes, f, keep.as_deref())));
        let took = t.elapsed().as_secs_f64();
        match r {
            Ok(Ok(Outcome::Clean { note, images })) => {
                ok += 1;
                println!("ok   {} {took:.1}s {note}", f.display());
                for line in images {
                    println!("     {line}");
                }
            }
            Ok(Ok(Outcome::NoImport(e))) => {
                no_import += 1;
                println!("NOIM {} {e}", f.display());
            }
            Ok(Err(Failed {
                note,
                problems,
                images,
            })) => {
                println!("FAIL {} {took:.1}s {note}", f.display());
                for p in &problems {
                    println!("     {p}");
                }
                for line in images {
                    println!("     {line}");
                }
                bad.push(f.display().to_string());
            }
            Err(e) => {
                let msg = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                println!("PANIC {} {msg}", f.display());
                bad.push(f.display().to_string());
            }
        }
    }
    println!(
        "\n{} files: {ok} clean, {} failed, {no_import} do not import, {skipped} skipped",
        files.len(),
        bad.len()
    );
    for b in &bad {
        println!("  {b}");
    }
}

enum Outcome {
    /// `images` are the `I-IMAGES` lines: they do not fail the file.
    Clean {
        note: String,
        images: Vec<String>,
    },
    NoImport(String),
}

struct Failed {
    note: String,
    problems: Vec<String>,
    images: Vec<String>,
}

/// The images each file Hew wrote embeds, against the source's.
struct Images {
    source: Option<usize>,
    written: Vec<(String, usize)>,
}

impl Images {
    fn saw(&mut self, what: &str, count: Option<usize>) {
        if let Some(c) = count {
            self.written.push((what.to_string(), c));
        }
    }

    /// One `I-IMAGES` line when any written file's count is not the
    /// source's, with every count; none otherwise. It does not fail the
    /// file.
    fn lines(&self) -> Vec<String> {
        let Some(s) = self.source else {
            return Vec::new();
        };
        if self.written.iter().all(|(_, c)| *c == s) {
            return Vec::new();
        }
        let each: Vec<String> = self
            .written
            .iter()
            .map(|(w, c)| format!("{w}: {c}"))
            .collect();
        vec![format!("I-IMAGES source: {s}; {}", each.join("; "))]
    }
}

/// Runs one `check` as a step and notes its file's image count.
fn checked(
    step: &'static str,
    what: &str,
    bytes: &[u8],
    target: Target,
    want: &Want,
    problems: &mut Vec<String>,
    images: &mut Images,
) {
    let count = timed(step, || check_counting(what, bytes, target, want, problems));
    images.saw(what, count);
}

fn sweep(bytes: &[u8], path: &Path, keep: Option<&Path>) -> Result<Outcome, Failed> {
    let (doc, src, warnings) = match timed("open", || open(bytes)) {
        Ok(x) => x,
        Err(e) => return Ok(Outcome::NoImport(e)),
    };
    let target = skp_export::target_of(bytes);
    let mut images = Images {
        source: timed("count-images", || images_in(bytes)),
        written: Vec::new(),
    };
    let want = timed("digest-source", || Want::of(&doc));
    let mut problems = Vec::new();
    let mut note = format!("{target:?} warnings={warnings}");
    if let Some(n) = images.source {
        note += &format!(" images={n}");
    }

    // 2. Unchanged save.
    let t = Instant::now();
    match timed("save-unchanged", || save(&doc, target, ENV, Some(&src))) {
        Err(e) => problems.push(format!("unchanged save: {e}")),
        Ok(s) => {
            note += &format!(" save={:.1}s", t.elapsed().as_secs_f64());
            if !s.export.simplified.is_empty() {
                note += &format!(" simplified={:?}", s.export.simplified);
            }
            checked(
                "check-unchanged",
                "unchanged save",
                &s.export.bytes,
                target,
                &want,
                &mut problems,
                &mut images,
            );
        }
    }

    // 3. Whole exports, which the source's digest is done with after.
    for (step, t) in [
        ("export-2017", Target::Stream(skpwright::Release::R2017)),
        ("export-2026", Target::Skp2026),
        ("export-2026-compat", Target::Skp2026Compat),
    ] {
        match timed(step, || export(&doc, t, ENV)) {
            Err(e) => problems.push(format!("export {t:?}: {e}")),
            Ok(x) => checked(
                match t {
                    Target::Stream(_) => "check-export-2017",
                    Target::Skp2026 => "check-export-2026",
                    Target::Skp2026Compat => "check-export-2026-compat",
                },
                &format!("export {t:?}"),
                &x.bytes,
                t,
                &want,
                &mut problems,
                &mut images,
            ),
        }
    }
    drop(want);

    // 4. Edit and save.
    let mut edited = doc;
    let report = timed("edit", || edit(&mut edited));
    note += &report.note();
    // The edit may leave a component placed once whose dimensions or texts the
    // source held unread; the saved file then shows them.
    let want_edited = timed("digest-edited", || Want::of(&edited).with_unread(bytes));
    match timed("save-edited", || save(&edited, target, ENV, Some(&src))) {
        Err(e) => problems.push(format!("edited save: {e}")),
        Ok(s) => {
            checked(
                "check-edited",
                "edited save",
                &s.export.bytes,
                target,
                &want_edited,
                &mut problems,
                &mut images,
            );
            if let Some(dir) = keep {
                let stem: String = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '-'
                        }
                    })
                    .collect();
                let c = match target {
                    Target::Stream(r) => r.number().to_string(),
                    Target::Skp2026 => "26".to_string(),
                    Target::Skp2026Compat => "26c".to_string(),
                };
                std::fs::write(dir.join(format!("{stem}-{c}.skp")), &s.export.bytes).unwrap();
                std::fs::write(
                    dir.join(format!("{stem}-{c}.expect.hew")),
                    edited.save_for_persistence(),
                )
                .unwrap();
            }
            drop(edited);
            drop(src);
            // 5. Second generation: open the edited save, save it unchanged.
            match timed("reopen-edited", || open(&s.export.bytes)) {
                Err(e) => problems.push(format!("edited save does not reopen: {e}")),
                Ok((d2, src2, _)) => {
                    match timed("save-second", || save(&d2, target, ENV, Some(&src2))) {
                        Err(e) => problems.push(format!("second save: {e}")),
                        Ok(s2) => {
                            drop((d2, src2));
                            checked(
                                "check-second",
                                "second save",
                                &s2.export.bytes,
                                target,
                                &want_edited,
                                &mut problems,
                                &mut images,
                            );
                            // Further generations must not drift or grow.
                            let mut sizes = vec![s.export.bytes.len(), s2.export.bytes.len()];
                            let mut last = s2.export.bytes;
                            timed("further-saves", || {
                                for g in 3..=5 {
                                    let (d, src, _) = match open(&last) {
                                        Ok(o) => o,
                                        Err(e) => {
                                            problems.push(format!(
                                                "generation {g} does not reopen: {e}"
                                            ));
                                            break;
                                        }
                                    };
                                    let n = match save(&d, target, ENV, Some(&src)) {
                                        Ok(n) => n,
                                        Err(e) => {
                                            problems.push(format!("generation {g} save: {e}"));
                                            break;
                                        }
                                    };
                                    sizes.push(n.export.bytes.len());
                                    last = n.export.bytes;
                                }
                            });
                            checked(
                                "check-fifth",
                                "fifth save",
                                &last,
                                target,
                                &want_edited,
                                &mut problems,
                                &mut images,
                            );
                            // (A byte or two is the 2026 container's compression.)
                            if sizes.len() > 4 && sizes[4] > sizes[1] + sizes[1] / 1000 + 64 {
                                problems.push(format!("re-saves grow: {sizes:?}"));
                            } else if sizes.windows(2).any(|w| w[1] != w[0]) {
                                note += &format!(" sizes={sizes:?}");
                            }
                        }
                    }
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(Outcome::Clean {
            note,
            images: images.lines(),
        })
    } else {
        Err(Failed {
            note,
            problems,
            images: images.lines(),
        })
    }
}
