//! The previous-release gate (future-proof-files D30).
//!
//! `main` must keep writing files the previous release can read, or stop
//! it from reading them on purpose. The previous release's kernel is the
//! `kernel-prev` crate, extracted from its tag by `scripts/release-gate.sh`
//! and built without `format-probe`; `kernel` is this tree's, with it.
//!
//! The tag file (`previous-release.txt`) names the tag and the highest
//! container it reads. The break list (`container-breaks.txt`) names the
//! containers a release has deliberately closed to it. For each file this
//! tree writes:
//!
//! - container at or below the tag's: the previous kernel loads it with an
//!   equal `state_hash` and saves it; this tree reloads that save and the
//!   data this tree carried is still there. A file with carried data
//!   comes back byte for byte (`app_version` blanked);
//! - container above the tag's: the previous kernel refuses with
//!   `UnsupportedVersion` and the container is on the break list.
//!   Anything else fails the gate.
//!
//! The files are a reduced stream: the future-file kit's baseline
//! documents, its ten fixtures, and probe files in which this tree knows
//! the probe features (so it writes them with its own writer).

#![allow(clippy::unwrap_used)]

mod common;

use common::format_scan as raw;
use common::future_file::{self as ff, Feature, Kit};
use std::collections::BTreeSet;

struct Gate {
    tag: String,
    tag_container: u32,
    breaks: BTreeSet<u32>,
}

fn gate() -> Gate {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    );
    let tag_file = std::fs::read_to_string(dir.join("previous-release.txt")).unwrap();
    let mut it = tag_file.split_whitespace();
    let tag = it.next().expect("tag file names a tag").to_string();
    let tag_container: u32 = it
        .next()
        .expect("tag file names a container")
        .parse()
        .expect("container is a number");
    assert!(
        it.next().is_none(),
        "previous-release.txt is `<tag> <container>`"
    );
    let breaks_file = std::fs::read_to_string(dir.join("container-breaks.txt")).unwrap();
    let breaks: BTreeSet<u32> = breaks_file
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            l.parse()
                .unwrap_or_else(|_| panic!("break list line `{l}`"))
        })
        .collect();
    for b in &breaks {
        assert!(
            *b > tag_container,
            "break {b} is not above the tag's container {tag_container}: it needs no line"
        );
    }
    Gate {
        tag,
        tag_container,
        breaks,
    }
}

/// The manifest's `format_version`, read without either kernel.
fn container_of(bytes: &[u8]) -> u32 {
    let zip = raw::read_zip(bytes).expect("a file this tree wrote is a zip");
    let manifest = &zip
        .iter()
        .find(|(n, _)| n == "manifest.json")
        .expect("manifest")
        .1;
    let manifest = std::str::from_utf8(manifest).unwrap();
    let root = raw::parse_spans(manifest).expect("manifest parses");
    root.get("format_version")
        .and_then(|n| n.text(manifest).parse().ok())
        .expect("format_version")
}

/// Whether the file carries data this tree does not model: a `features`
/// table (`needs_hew` alone is the version stamp, not data), a key, block or entry the baseline does not define (claimed or
/// not), found by the kit's scanner.
fn has_features(bytes: &[u8]) -> bool {
    let scan = raw::scan(bytes).expect("a file this tree wrote scans");
    !scan.features.is_empty()
        || scan.top_post_keys.iter().any(|k| k != "needs_hew")
        || !scan.entries.is_empty()
        || !scan.claimed_entries.is_empty()
        || scan.buffers.iter().any(|b| !b.tags.is_empty())
}

/// The manifest with `app_version` blanked, so two releases' saves compare.
fn blank_app_version(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = raw::read_zip(bytes).unwrap();
    for (name, body) in &mut zip {
        if name == "manifest.json" {
            let text = String::from_utf8(body.clone()).unwrap();
            let root = raw::parse_spans(&text).unwrap();
            let span = root.get("app_version").expect("app_version");
            let raw_value = span.text(&text);
            let s = text.find(raw_value).unwrap();
            let mut out = text.clone();
            out.replace_range(s..s + raw_value.len(), "\"\"");
            *body = out.into_bytes();
        }
    }
    zip
}

// ───────────────────────────────────────────────────────────── the stream

/// One file this tree writes. The stream is reduced and deterministic.
/// (`document_fuzz`'s carry ops are the full oracle, D29; this is the
/// cross-release slice of it.)
#[allow(clippy::type_complexity)]
fn stream() -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut push = |name: String, doc: &kernel::Document| files.push((name, doc.save()));

    // Baseline documents of growing size, saved by this tree's writer.
    for n in 0..4 {
        let mut doc = kernel::Document::new();
        for i in 0..=n {
            ff::board(&mut doc, 2.0 * f64::from(i));
        }
        if n >= 2 {
            ff::free_sketch(&mut doc, -3.0);
        }
        push(format!("baseline-{n}"), &doc);
    }
    push("rich".into(), &ff::rich().doc);
    push("empty".into(), &kernel::Document::new());

    // The ten fixtures (unknown `future-` features), carried through this
    // tree's loader and written back out by its writer. The two this tree
    // refuses (container 35, geometry 13) are not files it writes.
    // Any other fixture that fails to load is a regression in this tree's
    // loader, so it is asserted against here rather than dropped silently.
    let mut refused = Vec::new();
    for fx in ff::all() {
        match kernel::Document::load(&fx.bytes) {
            Ok(doc) => push(format!("fixture-{}", fx.name), &doc),
            Err(_) => refused.push(fx.name),
        }
    }
    assert_eq!(
        refused,
        ["container-35", "geometry-13"],
        "this tree must load every future-feature fixture except the two it refuses"
    );

    // Probe files: this tree knows the probe features, so it writes their
    // data itself (a masked load carries them as a newer build would).
    let probes: Vec<(&str, Vec<Feature>, Vec<(&str, &str)>)> = vec![
        (
            "probe-keep",
            vec![Feature::new("format-probe-keep", "keep", &["objects.probe_keep"]).since("1.5.1")],
            vec![("probe_keep", "{\"n\":[1,2,3]}")],
        ),
        (
            "probe-tied",
            vec![Feature::new("format-probe-tied", "tied", &["objects.probe_tied"]).since("1.5.1")],
            vec![("probe_tied", "{\"t\":true}")],
        ),
    ];
    for (name, features, keys) in probes {
        let mut doc = kernel::Document::new();
        ff::board(&mut doc, 0.0);
        ff::board(&mut doc, 2.0);
        let mut kit = Kit::from_saved(&doc.save());
        for f in features {
            kit = kit.feature(f);
        }
        for (k, v) in keys {
            kit = kit.entry_key("objects", 0, k, v);
        }
        let bytes = kit.finish();
        let loaded = kernel::Document::load(&bytes).expect("this tree loads its own probe file");
        push(name.to_string(), &loaded);
        let masked =
            kernel::Document::load_masked(&bytes, &["format-probe-keep", "format-probe-tied"])
                .expect("masked load");
        push(format!("{name}-masked"), &masked);
    }
    files
}

// ───────────────────────────────────────────────────────────────── the gate

/// What loading a file as the previous release came to. The gate's rules
/// are written against this, not against `kernel_prev` directly, so a
/// self-test can stand this tree's own kernel in for the previous one.
enum Prev {
    Loaded { state_hash: u64, resaved: Vec<u8> },
    Unsupported { found: u32 },
    Malformed(String),
    Other(String),
}

/// The real previous release (built without `format-probe`).
fn load_prev(bytes: &[u8]) -> Prev {
    match kernel_prev::Document::load(bytes) {
        Ok(d) => Prev::Loaded {
            state_hash: d.state_hash(),
            resaved: d.save(),
        },
        Err(kernel_prev::LoadError::UnsupportedVersion { found, .. }) => {
            Prev::Unsupported { found }
        }
        Err(e @ kernel_prev::LoadError::MalformedManifest { .. }) => {
            Prev::Malformed(format!("{e:?}"))
        }
        Err(e) => Prev::Other(format!("{e:?}")),
    }
}

/// The manifest with every opaque guide or annotation entry (a `kind` this
/// tree's own typed reader has no model for, D8) cut out, by the kit's
/// scanner. `None` when there is none.
fn strip_opaque_entries(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut zip = raw::read_zip(bytes).ok()?;
    let slot = zip.iter().position(|(n, _)| n == "manifest.json")?;
    let mut text = String::from_utf8(zip[slot].1.clone()).ok()?;
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    {
        let root = raw::parse_spans(&text).ok()?;
        for (array, known) in [
            ("guides", &["line", "point"][..]),
            ("annotations", &["linear", "radial", "leader"][..]),
        ] {
            let Some(arr) = root.get(array) else { continue };
            let items = arr.items();
            for (i, e) in items.iter().enumerate() {
                let kind = e.get("kind").and_then(|n| raw::unquote(n.text(&text)));
                if !kind.is_some_and(|k| !known.contains(&k)) {
                    continue;
                }
                // Take the comma with it: to the next item when there is
                // one, else from the previous one's end.
                cuts.push(
                    match (i.checked_sub(1).map(|j| &items[j]), items.get(i + 1)) {
                        (_, Some(next)) => (e.start, next.start),
                        (Some(prev), None) => (prev.end, e.end),
                        (None, None) => (e.start, e.end),
                    },
                );
            }
        }
    }
    if cuts.is_empty() {
        return None;
    }
    cuts.sort();
    // Back to front; adjacent cuts of one array overlap, so merge first.
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in cuts {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    for (s, e) in merged.into_iter().rev() {
        text.replace_range(s..e, "");
    }
    zip[slot].1 = text.into_bytes();
    Some(raw::write_zip(&zip))
}

/// Why a refusal with `MalformedManifest` is still a refusal: an opaque
/// guide or annotation has no fields the release's typed manifest parse
/// needs, and that release parses before it looks at the version, so it
/// cannot say "newer" for these (the D6 check that does is in this tree's
/// reader, not in the tag's). Allowed only for that cause: the file has an
/// opaque entry, and without it the release says `UnsupportedVersion` (or
/// loads it).
fn malformed_is_the_opaque_entry(bytes: &[u8], load: fn(&[u8]) -> Prev) -> bool {
    strip_opaque_entries(bytes).is_some_and(|stripped| {
        matches!(
            load(&stripped),
            Prev::Unsupported { .. } | Prev::Loaded { .. }
        )
    })
}

/// What `check_file` did with a file, for the gate's report.
#[derive(Default)]
struct Tally {
    /// Files at or below the tag's container whose carried data was held to
    /// the byte-for-byte rule.
    byte_compared: usize,
}

fn check_file(
    g: &Gate,
    name: &str,
    bytes: &[u8],
    load: fn(&[u8]) -> Prev,
    tally: &mut Tally,
    failures: &mut Vec<String>,
) {
    let container = container_of(bytes);
    let prev = load(bytes);
    if container > g.tag_container {
        // Only a file that carries data may be above
        // the tag's container; a plain file there is a writer that raised
        // the container for nothing, and the previous release would have
        // read it.
        if !has_features(bytes) {
            failures.push(format!(
                "{name}: a plain file (carries nothing) at container {container}, above {} ({}): \
                 only files that carry data may leave the previous release behind",
                g.tag, g.tag_container
            ));
            return;
        }
        match prev {
            Prev::Unsupported { found } if found == container && g.breaks.contains(&container) => {}
            Prev::Unsupported { found } if found == container => {
                failures.push(format!(
                    "{name}: container {container} is above {} ({}) and not on the break list \
                     (crates/release-gate/container-breaks.txt)",
                    g.tag, g.tag_container
                ));
            }
            Prev::Malformed(_)
                if g.breaks.contains(&container) && malformed_is_the_opaque_entry(bytes, load) => {}
            Prev::Malformed(e) | Prev::Other(e) => failures.push(format!(
                "{name}: container {container}: {} must refuse with UnsupportedVersion, got {e}",
                g.tag
            )),
            Prev::Unsupported { found } => failures.push(format!(
                "{name}: container {container}: {} refused container {found}",
                g.tag
            )),
            Prev::Loaded { .. } => failures.push(format!(
                "{name}: container {container} is above the tag's {} yet {} loaded it; \
                 update previous-release.txt",
                g.tag_container, g.tag
            )),
        }
        return;
    }
    let (prev_hash, resaved) = match prev {
        Prev::Loaded {
            state_hash,
            resaved,
        } => (state_hash, resaved),
        Prev::Unsupported { found } => {
            failures.push(format!(
                "{name}: container {container}: {} cannot read what this tree writes: \
                 UnsupportedVersion {{ found: {found} }}",
                g.tag
            ));
            return;
        }
        Prev::Malformed(e) | Prev::Other(e) => {
            failures.push(format!(
                "{name}: container {container}: {} cannot read what this tree writes: {e}",
                g.tag
            ));
            return;
        }
    };
    let main = match kernel::Document::load(bytes) {
        Ok(d) => d,
        Err(e) => {
            failures.push(format!("{name}: this tree cannot read its own file: {e:?}"));
            return;
        }
    };
    if prev_hash != main.state_hash() {
        failures.push(format!(
            "{name}: state_hash differs between {} and this tree",
            g.tag
        ));
    }
    let again = match kernel::Document::load(&resaved) {
        Ok(d) => d,
        Err(e) => {
            failures.push(format!(
                "{name}: this tree cannot reload {}'s save: {e:?}",
                g.tag
            ));
            return;
        }
    };
    if again.state_hash() != main.state_hash() {
        failures.push(format!(
            "{name}: state_hash changed through {}'s save",
            g.tag
        ));
    }
    // D29, untouched round trip: a file with carried data comes back as it
    // was written. (Plain files are not byte-compared: a release may
    // re-encode a model it understands.)
    if has_features(bytes) {
        tally.byte_compared += 1;
        if blank_app_version(&resaved) != blank_app_version(bytes) {
            failures.push(format!(
                "{name}: {}'s save of a file with carried data is not byte-for-byte the original",
                g.tag
            ));
        }
        // And this tree's own reload of it carries the same data forward.
        if blank_app_version(&again.save()) != blank_app_version(&main.save()) {
            failures.push(format!(
                "{name}: carried data lost through {}'s save",
                g.tag
            ));
        }
    }
}

/// The files the carry oracle's reduced `document_fuzz` stream wrote
/// (`HEW_CARRY_GATE_OUT`, set by `scripts/release-gate.sh`), by name.
fn carry_stream() -> Option<Vec<(String, Vec<u8>)>> {
    let dir = std::env::var_os("HEW_CARRY_GATE_OUT")?;
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("HEW_CARRY_GATE_OUT {dir:?}: {e}"))
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "hew"))
        .map(|e| {
            (
                format!("carry-{}", e.file_name().to_string_lossy()),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    Some(files)
}

/// The tag file's container really is the previous kernel's reach: it reads
/// a baseline file at that container and refuses the next one.
#[test]
fn the_tag_file_names_the_previous_kernels_reach() {
    let g = gate();
    let mut doc = kernel::Document::new();
    ff::board(&mut doc, 0.0);
    let saved = doc.save();
    let at = Kit::from_saved(&saved).container(g.tag_container).finish();
    let above = Kit::from_saved(&saved)
        .container(g.tag_container + 1)
        .finish();
    kernel_prev::Document::load(&at)
        .unwrap_or_else(|e| panic!("{} must read container {}: {e:?}", g.tag, g.tag_container));
    match kernel_prev::Document::load(&above) {
        Err(kernel_prev::LoadError::UnsupportedVersion { found, .. })
            if found == g.tag_container + 1 => {}
        other => panic!(
            "{} must refuse container {} with UnsupportedVersion: {:?}",
            g.tag,
            g.tag_container + 1,
            other.map(|_| ())
        ),
    }
}

#[test]
fn the_previous_release_reads_or_is_deliberately_shut_out() {
    let g = gate();
    let files = stream();
    // 4 baselines, rich, empty, 8 loadable fixtures, 4 probe files.
    assert!(
        files.len() >= 18,
        "the stream is missing files: {}",
        files.len()
    );
    let mut failures = Vec::new();
    let mut tally = Tally::default();
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    for (name, bytes) in &files {
        seen.insert(container_of(bytes));
        check_file(&g, name, bytes, load_prev, &mut tally, &mut failures);
    }
    eprintln!(
        "release-gate: {} files, containers {seen:?}, previous {} reads <= {}, breaks {:?}",
        files.len(),
        g.tag,
        g.tag_container,
        g.breaks
    );
    report_byte_compare(&g, &tally);
    assert!(
        failures.is_empty(),
        "the previous-release gate failed:\n  {}",
        failures.join("\n  ")
    );
}

/// D30's reduced `document_fuzz` stream with probe ops: every file the
/// carry oracle saved, under the same rules.
#[test]
fn the_carry_stream_obeys_the_same_rules() {
    let g = gate();
    let Some(files) = carry_stream() else {
        eprintln!(
            "release-gate: carry stream NOT RUN (HEW_CARRY_GATE_OUT is unset; \
             scripts/release-gate.sh sets it)"
        );
        return;
    };
    assert!(
        files.len() >= 8,
        "the carry stream wrote {} files; the fuzz stream did not run",
        files.len()
    );
    let mut failures = Vec::new();
    let mut tally = Tally::default();
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    for (name, bytes) in &files {
        seen.insert(container_of(bytes));
        check_file(&g, name, bytes, load_prev, &mut tally, &mut failures);
    }
    eprintln!(
        "release-gate: carry stream, {} files, containers {seen:?}",
        files.len()
    );
    report_byte_compare(&g, &tally);
    assert!(
        failures.is_empty(),
        "the previous-release gate failed on the carry stream:\n  {}",
        failures.join("\n  ")
    );
}

/// The byte-compare rule only runs on files with carried data at or below
/// the tag's container. While every such file is above it (the tag is at
/// container 33, carried data is written at 34), it checks nothing: say so.
fn report_byte_compare(g: &Gate, tally: &Tally) {
    if tally.byte_compared == 0 {
        eprintln!(
            "release-gate: byte-compare of carried data INACTIVE: no file with carried data \
             at or below the tag container {} (the rule is exercised by the self-test \
             `the_byte_compare_rule_works` until the tag moves)",
            g.tag_container
        );
    } else {
        eprintln!(
            "release-gate: byte-compare of carried data ran on {} files",
            tally.byte_compared
        );
    }
}

// ───────────────────────────────────────────────────────────── self-tests

/// This tree's own kernel standing in as the "previous" one.
fn load_main_as_prev(bytes: &[u8]) -> Prev {
    match kernel::Document::load(bytes) {
        Ok(d) => Prev::Loaded {
            state_hash: d.state_hash(),
            resaved: d.save(),
        },
        Err(kernel::LoadError::UnsupportedVersion { found, .. }) => Prev::Unsupported { found },
        Err(e) => Prev::Other(format!("{e:?}")),
    }
}

/// The same stand-in with a lossy save: the manifest comes back with one
/// extra byte, as a release that re-encoded carried data would.
fn load_lossy_prev(bytes: &[u8]) -> Prev {
    match load_main_as_prev(bytes) {
        Prev::Loaded {
            state_hash,
            resaved,
        } => {
            let mut zip = raw::read_zip(&resaved).unwrap();
            for (n, body) in &mut zip {
                if n == "manifest.json" {
                    body.extend_from_slice(b"\n");
                }
            }
            Prev::Loaded {
                state_hash,
                resaved: raw::write_zip(&zip),
            }
        }
        other => other,
    }
}

/// Files this tree writes that carry data, at container 34.
fn carried_files() -> Vec<(String, Vec<u8>)> {
    let files: Vec<_> = stream()
        .into_iter()
        .filter(|(_, b)| has_features(b))
        .collect();
    assert!(files.len() >= 3, "the stream has files with carried data");
    files
}

/// The branch of the rule that is idle while the tag is at container 33:
/// with the tag container taken to be 34 and this tree's kernel as the
/// previous one, files with carried data are byte-compared, and a lossy
/// previous save is caught.
#[test]
fn the_byte_compare_rule_works() {
    let g = Gate {
        tag: "stand-in".into(),
        tag_container: 34,
        breaks: BTreeSet::new(),
    };
    let files = carried_files();
    assert!(files.iter().all(|(_, b)| container_of(b) == 34));
    let mut failures = Vec::new();
    let mut tally = Tally::default();
    for (n, b) in &files {
        check_file(&g, n, b, load_main_as_prev, &mut tally, &mut failures);
    }
    assert!(failures.is_empty(), "a faithful save passes: {failures:?}");
    assert_eq!(tally.byte_compared, files.len());
    let mut failures = Vec::new();
    let mut tally = Tally::default();
    for (n, b) in &files {
        check_file(&g, n, b, load_lossy_prev, &mut tally, &mut failures);
    }
    assert_eq!(
        failures.len(),
        files.len(),
        "every lossy save is caught: {failures:?}"
    );
    assert!(failures.iter().all(|f| f.contains("not byte-for-byte")));
}

/// D30: a plain file above the tag's container fails the gate.
#[test]
fn a_plain_file_above_the_tag_container_fails() {
    let g = gate();
    let mut doc = kernel::Document::new();
    ff::board(&mut doc, 0.0);
    let plain = Kit::from_saved(&doc.save())
        .container(g.tag_container + 1)
        .finish();
    let mut failures = Vec::new();
    check_file(
        &g,
        "plain",
        &plain,
        load_prev,
        &mut Tally::default(),
        &mut failures,
    );
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("plain file"), "{failures:?}");
}

/// The `MalformedManifest` exemption is for an opaque entry only: a file
/// whose manifest is broken some other way is not excused.
#[test]
fn the_malformed_exemption_is_keyed_on_its_cause() {
    let g = gate();
    let fx = ff::keep();
    // The fixture that earns it passes, and the cut manifest is the proof.
    let mut failures = Vec::new();
    check_file(
        &g,
        "fixture-keep",
        &fx.bytes,
        load_prev,
        &mut Tally::default(),
        &mut failures,
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert!(strip_opaque_entries(&fx.bytes).is_some());
    // The same name with a manifest that is broken another way: no excuse.
    let mut zip = raw::read_zip(&fx.bytes).unwrap();
    for (n, body) in &mut zip {
        if n == "manifest.json" {
            let t = String::from_utf8(body.clone()).unwrap();
            // An object entry with a mistyped baseline field.
            *body = t
                .replacen("\"objects\": [", "\"objects\": [ 7, ", 1)
                .into_bytes();
        }
    }
    let broken = raw::write_zip(&zip);
    let mut failures = Vec::new();
    check_file(
        &g,
        "fixture-keep",
        &broken,
        load_prev,
        &mut Tally::default(),
        &mut failures,
    );
    assert_eq!(failures.len(), 1, "{failures:?}");
    // A file with no opaque entry has nothing to strip.
    let plain_feat = ff::tied();
    assert!(strip_opaque_entries(&plain_feat.bytes).is_none());
}

/// The stream must reach both sides of the rule, or the gate checks nothing.
#[test]
fn the_stream_exercises_the_rule_it_enforces() {
    let g = gate();
    let seen: BTreeSet<u32> = stream().iter().map(|(_, b)| container_of(b)).collect();
    assert!(
        seen.iter().any(|c| *c <= g.tag_container),
        "no file at or below {}'s container {}",
        g.tag,
        g.tag_container
    );
    // After the tag moves to the break's container, probe files fall in the
    // first case and nothing sits above it; before, the probes sit above.
    assert!(
        seen.iter().any(|c| *c > g.tag_container)
            || has_features_among_old(&stream(), g.tag_container),
        "no probe file reaches the previous release's rule"
    );
}

fn has_features_among_old(files: &[(String, Vec<u8>)], tag_container: u32) -> bool {
    files
        .iter()
        .any(|(_, b)| container_of(b) <= tag_container && has_features(b))
}
