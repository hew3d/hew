//! Fuzz (DEVELOPMENT.md rule 3): corrupted `.skp` files must never panic or
//! hang the importer or `Document::ingest` — malformed input fails typed (or
//! heals into a reportable scene), never crashes. Besides plain byte damage,
//! the ZIP container is taken apart and rebuilt with correct checksums, so
//! damage reaches the model and material readers.

mod fuzz_support;

use fuzz_support::archive;

use fuzz_support::{ingest_and_reopen, run_bounded};
use proptest::prelude::*;

const FIXTURES: &[&[u8]] = &[
    include_bytes!("fixtures/box-group.skp"),
    include_bytes!("fixtures/box-component.skp"),
    include_bytes!("fixtures/box-two-materials.skp"),
    include_bytes!("fixtures/box-v2013.skp"),
    include_bytes!("fixtures/curve.skp"),
    include_bytes!("fixtures/nested-3-deep.skp"),
    include_bytes!("fixtures/instance-scaled.skp"),
];

/// Files whose outer archive is rebuilt.
const ARCHIVES: &[&[u8]] = &[
    include_bytes!("fixtures/2026/box-two-materials.skp"),
    include_bytes!("fixtures/2026/box-component-two-instances.skp"),
    include_bytes!("fixtures/2026/nested-3-deep.skp"),
    include_bytes!("fixtures/2026/curve.skp"),
    include_bytes!("fixtures/2026/lines-group.skp"),
    include_bytes!("fixtures/2027/f-layer-folder.skp"),
    include_bytes!("fixtures/2027/f-material-pbr.skp"),
    include_bytes!("fixtures/2027/g-pbr-full.skp"),
    include_bytes!("fixtures/2027/k-page-times.skp"),
];

/// One piece of damage.
#[derive(Debug, Clone)]
enum Damage {
    Byte(usize, u8),
    Word(usize, u16),
    Long(usize, u32),
    Double(usize, f64),
    Cut(usize, usize),
    Copy(usize, usize, usize),
    Repeat(usize, usize, usize),
    Truncate(usize),
}

fn hostile_long() -> impl Strategy<Value = u32> {
    prop_oneof![
        4 => prop::sample::select(vec![
            0u32, 1, 2, 0x7fff, 0xffff, 0x1_0000, 0x00ff_ffff, 0x7fff_ffff, 0x8000_0000,
            0xffff_fffe, 0xffff_ffff,
        ]),
        2 => 0u32..64,
        1 => any::<u32>(),
    ]
}

fn damage() -> impl Strategy<Value = Damage> {
    let at = any::<usize>;
    prop_oneof![
        5 => (at(), any::<u8>()).prop_map(|(a, v)| Damage::Byte(a, v)),
        3 => (at(), hostile_long()).prop_map(|(a, v)| Damage::Word(a, v as u16)),
        5 => (at(), hostile_long()).prop_map(|(a, v)| Damage::Long(a, v)),
        2 => (at(), prop::sample::select(vec![
            0.0, -0.0, -1.0, 1e-300, 1e7, 1e38, 1e300, f64::MAX, f64::INFINITY, f64::NAN,
        ])).prop_map(|(a, v)| Damage::Double(a, v)),
        1 => (at(), 1usize..200).prop_map(|(a, n)| Damage::Cut(a, n)),
        2 => (at(), at(), 1usize..200).prop_map(|(a, b, n)| Damage::Copy(a, b, n)),
        1 => (at(), 1usize..80, 2usize..400).prop_map(|(a, n, k)| Damage::Repeat(a, n, k)),
        1 => at().prop_map(Damage::Truncate),
    ]
}

fn apply(bytes: &mut Vec<u8>, damage: &[Damage]) {
    fn write(bytes: &mut [u8], at: usize, v: &[u8]) {
        if bytes.len() >= v.len() {
            let i = at % (bytes.len() - v.len() + 1);
            bytes[i..i + v.len()].copy_from_slice(v);
        }
    }
    for d in damage {
        if bytes.is_empty() {
            return;
        }
        let len = bytes.len();
        match *d {
            Damage::Byte(a, v) => bytes[a % len] = v,
            Damage::Word(a, v) => write(bytes, a, &v.to_le_bytes()),
            Damage::Long(a, v) => write(bytes, a, &v.to_le_bytes()),
            Damage::Double(a, v) => write(bytes, a, &v.to_le_bytes()),
            Damage::Cut(a, n) => {
                let i = a % len;
                bytes.drain(i..(i + n).min(len));
            }
            Damage::Copy(a, b, n) => {
                let i = a % len;
                let piece = bytes[i..(i + n).min(len)].to_vec();
                write(bytes, b, &piece);
            }
            Damage::Repeat(a, n, k) => {
                let i = a % len;
                let piece = bytes[i..(i + n).min(len)].repeat(k);
                bytes.splice(i..i, piece);
            }
            Damage::Truncate(a) => bytes.truncate(a % (len + 1)),
        }
    }
}

/// Every entry point that takes a file's bytes. A panic the importer catches
/// counts too (it aborts the wasm build).
fn drive(label: &str, bytes: Vec<u8>) {
    let input = bytes.clone();
    let ((), panics) = run_bounded(label, &input, move || {
        let _ = skp_import::version_name(&bytes);
        let _ = skp_import::probe_topology(&bytes);
        if let Ok(out) = skp_import::import(&bytes) {
            ingest_and_reopen(out.scene, out.textures_missing);
        }
    });
    assert!(panics.is_empty(), "{label}: {panics:?}");
}

/// The entries of an archive that the readers open.
fn read_by_hew(name: &[u8]) -> bool {
    name.ends_with(b".dat") || name.ends_with(b".xml") || name.ends_with(b".skc")
}

fn rebuilt(seed: usize, pick: usize, damage: &[Damage]) -> Vec<u8> {
    let (head, mut entries) = archive::take_apart(ARCHIVES[seed]);
    // Pictures are only carried: drop their bulk.
    for (name, body) in &mut entries {
        if name.ends_with(b".png") {
            body.truncate(64);
        }
    }
    let model = entries
        .iter()
        .position(|(n, _)| n == b"model.dat")
        .expect("a model");
    // Mostly the model, else any other entry that is read.
    let others: Vec<usize> = (0..entries.len())
        .filter(|&i| i != model && read_by_hew(&entries[i].0))
        .collect();
    let target = if !pick.is_multiple_of(4) || others.is_empty() {
        model
    } else {
        others[pick / 4 % others.len()]
    };
    apply(&mut entries[target].1, damage);
    archive::put_together(&head, &entries, false)
}

proptest! {
    #[test]
    fn mutated_skp_never_panics(
        seed in 0..FIXTURES.len(),
        damage in prop::collection::vec(damage(), 1..8),
    ) {
        let mut bytes = FIXTURES[seed].to_vec();
        apply(&mut bytes, &damage);
        drive("skp-mutated", bytes);
    }

    #[test]
    fn rebuilt_archive_never_panics(
        seed in 0..ARCHIVES.len(),
        pick in any::<usize>(),
        damage in prop::collection::vec(damage(), 1..6),
    ) {
        drive("skp-rebuilt", rebuilt(seed, pick, &damage));
    }
}

/// The rebuilt container has to be one the reader takes, or the test above
/// exercises nothing.
#[test]
fn an_untouched_rebuilt_archive_still_imports() {
    for seed in 0..ARCHIVES.len() {
        let out = skp_import::import(&rebuilt(seed, 1, &[]));
        assert!(out.is_ok(), "{seed}: {:?}", out.err());
    }
}
