//! Coverage-guided fuzzing of the `.hewplugin` reader
//! (`plugin_host::package`): any bytes are either refused or read into a
//! package that keeps the reader's promises. A panic, an abort, a hang or
//! runaway memory is a defect, and so is a broken promise below.
//!
//! Each input is read as it is, then again with every entry's CRC-32
//! rewritten to match its bytes, so that a mutated manifest or file reaches
//! the checks behind the zip reader's own checksum.
//!
//! A name has to agree between an entry's two headers, which mutating zip
//! bytes does not keep true. So each input is also read as a list of
//! entries (names, unix modes, contents) and written out as a well-formed
//! package around a valid manifest, which takes the fuzzer into the rules
//! on paths and entry kinds.
//!
//! The promises are stated here in the target's own words. Checking them
//! with the reader's functions would pass whatever those let through.

#![no_main]

use libfuzzer_sys::fuzz_target;
use plugin_host::package::{self, english_catalogs};
use plugin_host::{
    InstallSource, MANIFEST_FILE, MAX_ENTRY_BYTES, MAX_PACKAGE_BYTES, MAX_PACKAGE_ENTRIES, consent,
    read_package_zip_for_listing, read_package_zip_spans,
};
use std::collections::BTreeSet;
use std::io::Cursor;

const DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"];

/// One segment of a path that means the same file on every platform.
fn safe_segment(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_ascii_uppercase();
    let numbered = stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.ends_with(|c: char| c.is_ascii_digit());
    // Nothing is left of "", "." and ".." once the dots are off their end.
    !segment.is_empty()
        && !segment.ends_with(['.', ' '])
        && !segment.contains(|c: char| c.is_ascii_control() || "\\:<>\"|?*".contains(c))
        && !DEVICES.contains(&stem.as_str())
        && !numbered
}

fn safe_path(path: &str) -> bool {
    path.is_ascii() && path.len() <= 1024 && path.split('/').all(safe_segment)
}

/// The accepted archive's own directory: every entry is a regular file or a
/// folder, as its name says, and none sits inside a file.
fn check_directory(bytes: &[u8], files: &BTreeSet<String>) {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("an accepted zip opens");
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).expect("a listed entry");
        let name = std::str::from_utf8(entry.name_raw()).expect("an accepted name is UTF-8");
        let kind = entry.unix_mode().map_or(0, |m| m & 0o170000);
        let wanted = if name.ends_with('/') {
            0o040000
        } else {
            0o100000
        };
        assert!(
            kind == 0 || kind == wanted,
            "{name:?} has mode kind {kind:o}"
        );
        let path = name.strip_suffix('/').unwrap_or(name);
        assert!(safe_path(path), "an unsafe path: {path:?}");
        let folded = path.to_ascii_lowercase();
        for (at, _) in folded.match_indices('/') {
            assert!(
                !files.contains(&folded[..at]),
                "something inside a file: {path:?}"
            );
        }
    }
}

fn check(bytes: &[u8]) {
    let listed = read_package_zip_for_listing(bytes);
    let Ok((read, spans)) = read_package_zip_spans(bytes) else {
        return;
    };
    // The list build's reader is the looser of the two.
    assert_eq!(listed.as_ref().ok(), Some(&read));

    assert!(read.files.contains_key(MANIFEST_FILE));
    assert!(read.files.len() <= MAX_PACKAGE_ENTRIES);
    assert!(read.files.values().all(|f| f.len() <= MAX_ENTRY_BYTES));
    assert!(read.files.values().map(Vec::len).sum::<usize>() <= MAX_PACKAGE_BYTES);
    assert_eq!(spans.len(), read.files.len());

    let mut folded = BTreeSet::new();
    let mut extents = Vec::new();
    for (path, data) in &read.files {
        assert!(safe_path(path), "an unsafe path: {path:?}");
        assert!(
            folded.insert(path.to_ascii_lowercase()),
            "two files named {path}"
        );
        let span = spans[path];
        let from = span.offset as usize;
        let to = from + span.size as usize;
        assert_eq!(&bytes[from..to], &data[..]);
        extents.push((from, to));
    }
    extents.sort_unstable();
    assert!(
        extents.windows(2).all(|w| w[0].1 <= w[1].0),
        "two files share bytes"
    );
    check_directory(bytes, &folded);

    // A host that keeps the files reads them again under the same rules.
    assert_eq!(
        package::package_from_files(read.files.clone())
            .ok()
            .as_ref(),
        Some(&read)
    );

    // What the consent sheet is built from, all of it from the package.
    let _ = english_catalogs(&read);
    let source = InstallSource::File {
        name: "fuzz.hewplugin".to_string(),
    };
    let _ = consent(&read.manifest, &source, None, None, None);
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let b = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]) as usize)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let b = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Rewrites the CRC-32 of every stored entry the central directory lists,
/// in both of its headers. Anything that does not parse is left as it is.
fn repair_crcs(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let mut at = 0;
    while at + 46 <= bytes.len() {
        if &bytes[at..at + 4] != b"PK\x01\x02" {
            at += 1;
            continue;
        }
        let crc = (|| {
            let size = u32_at(bytes, at + 20)?;
            let local = u32_at(bytes, at + 42)?;
            if bytes.get(local..local + 4)? != b"PK\x03\x04" {
                return None;
            }
            let data = local + 30 + u16_at(bytes, local + 26)? + u16_at(bytes, local + 28)?;
            let crc = crc32fast::hash(bytes.get(data..data.checked_add(size)?)?);
            out.get_mut(local + 14..local + 18)?
                .copy_from_slice(&crc.to_le_bytes());
            Some(crc)
        })();
        if let Some(crc) = crc {
            out[at + 16..at + 20].copy_from_slice(&crc.to_le_bytes());
        }
        at += 46;
    }
    out
}

/// What a built name is made of. Few pieces, so that two names often
/// differ only in case, or one is another's folder.
const PIECES: &[&str] = &[
    "a", "A", "b", "/", ".", "..", "\\", ":", " ", "CON", "com1", ".js", "é", "\u{1}", "*",
    "\u{200b}", "m.js",
];

/// Unix modes a built entry may carry: none, permissions alone, a file, a
/// folder, a symbolic link, a pipe, a device and a socket.
const MODES: &[u32] = &[
    0, 0o644, 0o100644, 0o040755, 0o120777, 0o010644, 0o020644, 0o140755,
];

const MANIFEST: &[u8] = br#"{"manifest":1,"id":"com.example.fuzz","name":"Fuzz","version":"0.1.0","description":"Fuzz.","api":1,"main":"m.js","permissions":[],"activation":[]}"#;

struct Entry {
    name: String,
    mode: u32,
    data: Vec<u8>,
}

/// Up to eight entries from the input: for each a mode, a name of one to
/// eight pieces and up to fifteen bytes of contents.
fn entries(input: &[u8]) -> Vec<Entry> {
    let mut bytes = input.iter().copied();
    let mut out = Vec::new();
    while out.len() < 8 {
        let Some(mode) = bytes.next() else { break };
        let pieces = bytes.next().unwrap_or(0) % 8 + 1;
        let name = (0..pieces)
            .map_while(|_| bytes.next())
            .map(|b| PIECES[b as usize % PIECES.len()])
            .collect();
        let size = bytes.next().unwrap_or(0) % 16;
        out.push(Entry {
            name,
            mode: MODES[mode as usize % MODES.len()],
            data: bytes.by_ref().take(size as usize).collect(),
        });
    }
    out
}

/// A stored zip holding the manifest, its `main` and `more`, with both
/// headers of each entry agreeing. Written by hand: a zip writer chooses
/// the modes and tidies the names.
fn build(more: &[Entry]) -> Vec<u8> {
    let fixed = [("hew-plugin.json", MANIFEST), ("m.js", b"//".as_slice())];
    let all = fixed
        .into_iter()
        .map(|(name, data)| (name, 0o100644, data))
        .chain(
            more.iter()
                .map(|e| (e.name.as_str(), e.mode, e.data.as_slice())),
        );

    let (mut out, mut directory, mut count) = (Vec::new(), Vec::new(), 0u16);
    for (name, mode, data) in all {
        let offset = out.len() as u32;
        // Version needed, flags, method (stored), time, date, CRC, both
        // sizes, name length, extra length: the same in both headers.
        let mut common = Vec::new();
        for half in [20u16, 0, 0, 0, 0x21] {
            common.extend(half.to_le_bytes());
        }
        for word in [crc32fast::hash(data), data.len() as u32, data.len() as u32] {
            common.extend(word.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());

        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(data);

        directory.extend(b"PK\x01\x02");
        // Made by unix, so that the mode is read.
        directory.extend(0x0314u16.to_le_bytes());
        directory.extend(&common);
        // Comment length, disk, internal attributes.
        directory.extend([0; 6]);
        directory.extend((mode << 16).to_le_bytes());
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
        count += 1;
    }

    let start = out.len() as u32;
    let size = directory.len() as u32;
    out.extend(directory);
    out.extend(b"PK\x05\x06");
    out.extend([0; 4]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fuzz_target!(|bytes: &[u8]| {
    // A refused skeleton would leave the built packages testing nothing.
    static SKELETON: std::sync::Once = std::sync::Once::new();
    SKELETON.call_once(|| {
        read_package_zip_spans(&build(&[])).expect("the built package is accepted");
    });

    check(bytes);
    let repaired = repair_crcs(bytes);
    if repaired != bytes {
        check(&repaired);
    }
    check(&build(&entries(bytes)));
});
