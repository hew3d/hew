//! The derived version of a build that is not a tagged release
//! (docs/design/dev-version.md D1 to D11).
//!
//! `derive` is pure: it takes the raw output of two `git describe`
//! commands. `emit` is for build scripts: it runs git, applies the "no
//! derivation, no change" rules (D6) and tells cargo the value and when to
//! look again. No dependencies.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One parsed `git describe --long` output: the tag's version parts, the
/// distance and the abbreviated hash.
struct Described {
    major: String,
    minor: String,
    patch: String,
    /// The label after `-pre.`, when the tag is a pre-release tag.
    pre: Option<String>,
    distance: u64,
    sha: String,
}

/// A version number as `release.yml` and semver want it: no leading zero,
/// and it fits a `u64`.
fn valid_num(s: &str) -> bool {
    all_digits(s) && (s == "0" || !s.starts_with('0')) && s.parse::<u64>().is_ok()
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// A `-pre.` label as `release.yml` accepts it: `0`, a number without a
/// leading zero, or an identifier with a letter or hyphen in it.
fn valid_label(s: &str) -> bool {
    if all_digits(s) {
        return s == "0" || !s.starts_with('0');
    }
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && s.bytes().any(|b| b.is_ascii_alphabetic() || b == b'-')
}

fn valid_sha(s: &str) -> bool {
    s.len() >= 8 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `<tag>-<N>-g<sha>`, parsed from the right because a label may hold
/// hyphens. The tag must match the pattern in `release.yml`.
fn parse_described(text: &str) -> Option<Described> {
    let text = text.trim_matches(['\r', '\n']);
    let (rest, sha) = text.rsplit_once("-g")?;
    if !valid_sha(sha) {
        return None;
    }
    let (tag, n) = rest.rsplit_once('-')?;
    if !all_digits(n) {
        return None;
    }
    let distance = n.parse().ok()?;
    let version = tag.strip_prefix('v')?;
    let (core, pre) = match version.split_once("-pre.") {
        Some((core, label)) => {
            if !valid_label(label) {
                return None;
            }
            (core, Some(label.to_string()))
        }
        None => (version, None),
    };
    let mut parts = core.split('.');
    let (major, minor, patch) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || ![major, minor, patch].into_iter().all(valid_num) {
        return None;
    }
    Some(Described {
        major: major.to_string(),
        minor: minor.to_string(),
        patch: patch.to_string(),
        pre,
        distance,
        sha: sha.to_string(),
    })
}

fn candidate(d: &Described) -> Option<String> {
    Some(match (&d.pre, d.distance) {
        (None, 0) => format!("{}.{}.{}", d.major, d.minor, d.patch),
        (None, n) => {
            let minor: u64 = d.minor.parse().ok()?;
            format!("{}.{}.0-dev.{n}.g{}", d.major, minor.checked_add(1)?, d.sha)
        }
        (Some(label), 0) => format!("{}.{}.{}-pre.{label}", d.major, d.minor, d.patch),
        (Some(label), n) => format!(
            "{}.{}.{}-pre.{label}.dev.{n}.g{}",
            d.major, d.minor, d.patch, d.sha
        ),
    })
}

/// A semver precedence key of a candidate: the three numbers and the
/// pre-release identifiers. Only needs to order this module's own output.
fn precedence(v: &str) -> Option<((u64, u64, u64), Vec<String>)> {
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (v, None),
    };
    let mut nums = core.split('.').map(|p| p.parse::<u64>().ok());
    let key = (nums.next()??, nums.next()??, nums.next()??);
    let ids = pre
        .map(|p| p.split('.').map(str::to_string).collect())
        .unwrap_or_default();
    Some((key, ids))
}

fn cmp_ids(a: &[String], b: &[String]) -> Ordering {
    // A version with no pre-release part outranks one with.
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    for (x, y) in a.iter().zip(b) {
        let ord = match (all_digits(x), all_digits(y)) {
            (true, true) => x
                .parse::<u64>()
                .unwrap_or(u64::MAX)
                .cmp(&y.parse::<u64>().unwrap_or(u64::MAX)),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn higher(a: String, b: String) -> String {
    match (precedence(&a), precedence(&b)) {
        (Some(pa), Some(pb)) => {
            let ord = pa.0.cmp(&pb.0).then_with(|| cmp_ids(&pa.1, &pb.1));
            if ord == Ordering::Less { b } else { a }
        }
        _ => a,
    }
}

/// The version for a build, from the raw outputs of the two `git describe`
/// commands (`pre`: nearest pre-release tag; `release`: nearest release
/// tag). `None` when nothing can be derived.
///
/// A non-preview build uses the release candidate only. A preview build
/// takes the higher of the two candidates by semver precedence.
pub fn derive(preview: bool, pre: Option<&str>, release: Option<&str>) -> Option<String> {
    let release = release
        .and_then(parse_described)
        .filter(|d| d.pre.is_none())
        .and_then(|d| candidate(&d));
    if !preview {
        return release;
    }
    let pre = pre
        .and_then(parse_described)
        .filter(|d| d.pre.is_some())
        .and_then(|d| candidate(&d));
    match (pre, release) {
        (Some(p), Some(r)) => Some(higher(p, r)),
        (p, r) => p.or(r),
    }
}

/// Whether `v` has one of the four derived forms (D5): `X.Y.Z`,
/// `X.Y.0-dev.N.g<sha>`, `X.Y.Z-pre.LABEL` or `X.Y.Z-pre.LABEL.dev.N.g<sha>`.
pub fn is_valid_derived(v: &str) -> bool {
    // Rebuild the describe form that would give `v` and run it through the
    // same grammar; the candidate must come back unchanged.
    let describe = |tag: &str, n: &str, sha: &str| format!("v{tag}-{n}-g{sha}");
    let split_tail = |tail: &str| -> Option<(String, String)> {
        let (n, sha) = tail.split_once(".g")?;
        (all_digits(n) && n != "0" && !n.starts_with('0')).then(|| (n.to_string(), sha.to_string()))
    };
    let described = if v.contains("-pre.") {
        match v.rsplit_once(".dev.") {
            Some((head, tail)) => split_tail(tail).map(|(n, sha)| describe(head, &n, &sha)),
            None => Some(describe(v, "0", "00000000")),
        }
    } else {
        match v.split_once("-dev.") {
            Some((head, tail)) => {
                let mut parts = head.split('.');
                match (parts.next(), parts.next(), parts.next(), parts.next()) {
                    (Some(a), Some(b), Some("0"), None) => {
                        let minor = b.parse::<u64>().ok().filter(|m| *m > 0);
                        split_tail(tail)
                            .zip(minor)
                            .map(|((n, sha), m)| describe(&format!("{a}.{}.0", m - 1), &n, &sha))
                    }
                    _ => None,
                }
            }
            None => Some(describe(v, "0", "00000000")),
        }
    };
    described
        .as_deref()
        .and_then(parse_described)
        .is_some_and(|d| candidate(&d).as_deref() == Some(v))
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    Some(text.trim_matches(['\r', '\n']).to_string())
}

/// An environment value with surrounding whitespace trimmed, or `None` when it
/// is unset or whitespace-only (the rule tauri-policy.mjs and the web build
/// apply too).
fn nonempty_env(name: &str) -> Option<String> {
    trimmed_nonempty(std::env::var(name).ok())
}

fn trimmed_nonempty(raw: Option<String>) -> Option<String> {
    raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Whether the repository whose root is `top` is Hew's: it holds this crate.
/// Asked of the folder, not compared with the path this crate was compiled
/// at, which is another worktree's when a build folder was cloned
/// (scripts/clone-builds.py).
fn is_hew(top: &Path) -> bool {
    top.join("crates/build-version/Cargo.toml").is_file()
}

/// The derived version of the checkout `dir` is in, or `None` by D6.
fn read_derived(dir: &Path, preview: bool) -> Option<String> {
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    if !is_hew(Path::new(&top)) {
        return None;
    }
    if git(dir, &["rev-parse", "--is-shallow-repository"])? == "true" {
        return None;
    }
    let pre = git(
        dir,
        &[
            "describe",
            "--tags",
            "--long",
            "--abbrev=8",
            "--match",
            "v[0-9]*-pre.*",
        ],
    );
    let release = git(
        dir,
        &[
            "describe",
            "--tags",
            "--long",
            "--abbrev=8",
            "--match",
            "v[0-9]*",
            "--exclude",
            "*-*",
        ],
    );
    derive(preview, pre.as_deref(), release.as_deref())
}

/// The files whose change can move the derived version (D11). Only paths
/// that exist: cargo treats a missing path as always changed.
fn rerun_paths(dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let dirs = [
        ("--git-dir", ["HEAD", "logs/HEAD"].as_slice()),
        ("--git-common-dir", ["packed-refs", "refs/tags"].as_slice()),
    ];
    for (flag, names) in dirs {
        let Some(base) = git(dir, &["rev-parse", "--path-format=absolute", flag]) else {
            continue;
        };
        for name in names {
            let path = Path::new(&base).join(name);
            if path.exists() {
                paths.push(path);
            }
        }
    }
    paths
}

/// Whether a build of cargo's `PROFILE` with no exported version asks git for
/// one. A debug build, which the tests are, does not: it would watch git, and
/// every commit would recompile `api` with everything above it. The builds
/// people are given export the version (the desktop wrapper and the pipeline).
fn reads_git(profile: Option<&str>) -> bool {
    profile != Some("debug")
}

/// For build scripts: exports `HEW_RELEASE_VERSION` and `HEW_DERIVED_VERSION`
/// to the crate's compile as `cargo:rustc-env` lines, and prints the lines
/// that make cargo rerun the build script when a version could change.
///
/// The crates read these with `option_env!`, which sees the raw value, so the
/// exported value is the trimmed one: a whitespace-only variable is exported
/// empty, which every reader treats as unset, the same rule `nonempty_env`
/// and the web build apply. A derived version is computed from git only when
/// neither variable is set and non-empty, and never in a debug build, which
/// carries the crate's own version.
///
/// # Panics
///
/// When an exported `HEW_DERIVED_VERSION` is not a derived-version form.
pub fn emit(preview: bool) {
    for name in ["HEW_PREVIEW", "HEW_RELEASE_VERSION", "HEW_DERIVED_VERSION"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let release = nonempty_env("HEW_RELEASE_VERSION");
    println!(
        "cargo:rustc-env=HEW_RELEASE_VERSION={}",
        release.as_deref().unwrap_or("")
    );
    if release.is_some() {
        return;
    }
    if let Some(v) = nonempty_env("HEW_DERIVED_VERSION") {
        assert!(
            is_valid_derived(&v),
            "HEW_DERIVED_VERSION={v} is not a derived version \
             (docs/design/dev-version.md D5)"
        );
        println!("cargo:rustc-env=HEW_DERIVED_VERSION={v}");
        return;
    }
    if !reads_git(std::env::var("PROFILE").ok().as_deref()) {
        println!("cargo:rustc-env=HEW_DERIVED_VERSION=");
        return;
    }
    let derived = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(dir) => {
            let dir = Path::new(&dir);
            for path in rerun_paths(dir) {
                println!("cargo:rerun-if-changed={}", path.display());
            }
            read_derived(dir, preview)
        }
        Err(_) => None,
    };
    println!(
        "cargo:rustc-env=HEW_DERIVED_VERSION={}",
        derived.as_deref().unwrap_or("")
    );
}

#[cfg(test)]
mod tests {
    use super::{is_valid_derived, reads_git, trimmed_nonempty};

    #[test]
    fn a_debug_build_does_not_follow_git() {
        assert!(!reads_git(Some("debug")));
        assert!(reads_git(Some("release")));
        assert!(reads_git(None));
    }

    #[test]
    fn whitespace_only_env_is_unset() {
        assert_eq!(trimmed_nonempty(None), None);
        for v in ["", " ", "  ", "\t\n", " \r\n "] {
            assert_eq!(trimmed_nonempty(Some(v.to_string())), None, "{v:?}");
        }
        assert_eq!(
            trimmed_nonempty(Some("  1.6.0-dev.1.gf21768dd\n".to_string())).as_deref(),
            Some("1.6.0-dev.1.gf21768dd")
        );
    }

    #[test]
    fn valid_forms() {
        for v in [
            "1.6.0",
            "1.6.0-pre.4",
            "1.6.0-pre.4.dev.1.gf21768dd",
            "1.6.0-dev.29.gf21768dd",
            "1.5.0-pre.plugin-m2.dev.7.gaaaaaaaa",
            "1.6.0-pre.4.dev.1.g01234567",
        ] {
            assert!(is_valid_derived(v), "{v}");
        }
    }

    #[test]
    fn invalid_forms() {
        for v in [
            "",
            "1.6",
            "1.6.0-dev.0.gf21768dd",
            "1.6.1-dev.3.gf21768dd",
            "1.6.0-dev.3.gXYZ",
            "1.6.0-dev.3",
            "1.6.0.dev.3.gf21768dd",
            "1.6.0-pre.4-dev.1.gf21768dd",
            "1.6.0-beta.1",
            "01.6.0",
            "1.06.0",
            "1.6.00",
            "99999999999999999999.1.0",
            "1.6.0-pre.rc.1",
            "1.6.0-pre.4.1.dev.1.gf21768dd",
        ] {
            assert!(!is_valid_derived(v), "{v}");
        }
    }
}
