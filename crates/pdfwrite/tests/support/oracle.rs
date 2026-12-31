//! External oracles: Chromium (prints PDFs and takes screenshots) and poppler's
//! `pdftoppm`. Tests that need them call [`require`], which returns `None`
//! with a printed notice when the tool is missing, and panics instead when
//! `HEW_REQUIRE_PDF_ORACLE=1` (the web E2E job sets it).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Directory with the four bundled fonts' family folders.
pub fn fonts_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("../../app/src/assets/pdf-fonts")
}

/// Where the running test program is, in this worktree's own build folder.
/// (`env!("CARGO_TARGET_TMPDIR")` would name another worktree's when the
/// build folder was cloned, scripts/clone-builds.py.)
fn scratch_root() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.parent().unwrap().join("scratch")
}

/// A fresh scratch directory.
pub fn scratch(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = scratch_root().join(format!(
        "{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn required() -> bool {
    std::env::var("HEW_REQUIRE_PDF_ORACLE").as_deref() == Ok("1")
}

/// Chromium binary: `$HEW_CHROMIUM`, else Playwright's headless shell, else
/// its full Chromium, from the usual cache directories. The headless shell
/// is preferred because the new headless mode of full Chromium writes blank
/// screenshots on a machine without a display.
pub fn find_chromium() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("HEW_CHROMIUM") {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var("HOME").ok()?;
    let roots = [
        format!("{home}/.cache/ms-playwright"),
        format!("{home}/Library/Caches/ms-playwright"),
    ];
    let mut shells: Vec<PathBuf> = Vec::new();
    let mut full: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let (list, rels): (&mut Vec<PathBuf>, &[&str]) =
                if name.starts_with("chromium_headless_shell-") {
                    (
                        &mut shells,
                        &[
                            "chrome-headless-shell-linux64/chrome-headless-shell",
                            "chrome-headless-shell-mac-arm64/chrome-headless-shell",
                            "chrome-headless-shell-mac-x64/chrome-headless-shell",
                        ],
                    )
                } else if name.starts_with("chromium-") {
                    (
                        &mut full,
                        &[
                            "chrome-linux64/chrome",
                            "chrome-linux/chrome",
                            "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
                            "chrome-mac-arm64/Chromium.app/Contents/MacOS/Chromium",
                        ],
                    )
                } else {
                    continue;
                };
            for rel in rels {
                let p = e.path().join(rel);
                if p.exists() {
                    list.push(p);
                }
            }
        }
    }
    shells.sort();
    full.sort();
    shells.pop().or(full.pop())
}

pub fn have_pdftoppm() -> bool {
    Command::new("pdftoppm").arg("-v").output().is_ok()
}

/// The Chromium path when the PDF oracles can run; otherwise `None` and a
/// printed notice, or a panic when `HEW_REQUIRE_PDF_ORACLE=1`.
pub fn require(test: &str, need_pdftoppm: bool) -> Option<PathBuf> {
    let chromium = find_chromium();
    let ok = chromium.is_some() && (!need_pdftoppm || have_pdftoppm());
    if ok {
        return chromium;
    }
    let msg = format!(
        "{test}: Chromium{} not found; set HEW_CHROMIUM or install Playwright's chromium",
        if need_pdftoppm { " or pdftoppm" } else { "" }
    );
    if required() {
        panic!("HEW_REQUIRE_PDF_ORACLE=1 but {msg}");
    }
    eprintln!("SKIPPED: {msg}");
    None
}

fn run(cmd: &mut Command) {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(
        out.status.success(),
        "{cmd:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn chromium_cmd(chromium: &Path, profile: &Path) -> Command {
    let mut c = Command::new(chromium);
    c.args([
        "--headless",
        "--no-sandbox",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-pdf-header-footer",
        "--run-all-compositor-stages-before-draw",
        "--virtual-time-budget=2000",
    ]);
    c.arg(format!("--user-data-dir={}", profile.display()));
    c
}

/// Print `html` (a file path) to `pdf` with Chromium's own PDF writer.
pub fn print_pdf(chromium: &Path, html: &Path, pdf: &Path) {
    let profile = scratch("profile");
    run(chromium_cmd(chromium, &profile)
        .arg(format!("--print-to-pdf={}", pdf.display()))
        .arg(format!("file://{}", html.display())));
}

/// Screenshot `html` into `png`: a `w` by `h` CSS-pixel window at `dsf`.
pub fn screenshot(chromium: &Path, html: &Path, png: &Path, w: u32, h: u32, dsf: f64) {
    let profile = scratch("profile");
    run(chromium_cmd(chromium, &profile)
        .arg(format!("--screenshot={}", png.display()))
        .arg(format!("--window-size={w},{h}"))
        .arg(format!("--force-device-scale-factor={dsf}"))
        .arg(format!("file://{}", html.display())));
}

/// Rasterize page 1 of `pdf` with `pdftoppm -r dpi` and return the PPM bytes.
pub fn pdftoppm_page1(pdf: &Path, dpi: u32) -> Vec<u8> {
    let out = Command::new("pdftoppm")
        .args(["-r", &dpi.to_string(), "-f", "1", "-l", "1", "-singlefile"])
        .arg(pdf)
        .output()
        .expect("pdftoppm");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

/// Rasterize page 1 of `pdf` as 8-bit gray (`pdftoppm -gray`) and return
/// the PGM bytes.
pub fn pdftoppm_page1_gray(pdf: &Path, dpi: u32) -> Vec<u8> {
    let out = Command::new("pdftoppm")
        .args([
            "-gray",
            "-r",
            &dpi.to_string(),
            "-f",
            "1",
            "-l",
            "1",
            "-singlefile",
        ])
        .arg(pdf)
        .output()
        .expect("pdftoppm");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}
