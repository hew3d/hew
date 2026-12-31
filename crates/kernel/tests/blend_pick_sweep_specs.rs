//! The invariant of picked edges (D6 of the picked-edges design): a command
//! that returns `Ok` without a pick in the record returns `Ok` after picks
//! are remembered, and every blend it left intact is still intact. Geometry
//! may differ.
//!
//! The baseline is a table of outcomes recorded from a build in which the
//! pick is ignored, with no pick in any spec. It is checked in beside this
//! file (`golden/blend_pick_sweep/`). To record it again, which is only
//! right on a tree whose behavior is the unmodified one:
//!
//! ```text
//! HEW_RECORD_BLEND_PICK_SWEEP=1 cargo test -p kernel --test all blend_pick_sweep_specs::
//! ```
//!
//! A normal run only compares. The same table is the baseline for specs
//! with no pick, with follow picks and with exact picks. The table and the
//! exact and no-pick runs send the clicked edge alone; the follow run sends
//! its tangent run, as the app does, so that comparison covers the longer
//! edge list as well as the pick wherever the two differ.
//!
//! The grid, on the 100 x 60 x 40 mm box, for each of the three chamfers on
//! the back top edge (1 x 2 facing top, 1 x 2 facing back, even 2):
//!
//! - a round of 3, 2.5, 2, 1.5, 1 or 0.5 mm on the top-right edge, then a
//!   2 mm round on the back-left upright;
//! - from the 1 mm case, a resize of the round to 0.5, 1.5, 2, 2.5, 3 and
//!   5 mm;
//! - the D19 history (the chamfer, 3 mm and 2 mm rounds): the 3 mm round
//!   resized to 2.5, 1.5 and 1 mm, and each of the three blends removed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::blend_history_intact_specs::{self as intact, Cmd, MM, mm, one, round};
use crate::blend_pick_specs::{Picked, apply, facings};
use kernel::{BlendId, Document, DocumentError, ObjectId};

const RECORD_VAR: &str = "HEW_RECORD_BLEND_PICK_SWEEP";

fn recording() -> bool {
    std::env::var_os(RECORD_VAR).is_some_and(|v| !v.is_empty())
}

fn data(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("tests/golden/blend_pick_sweep")
        .join(name)
}

/// The error's variant, without the numbers inside it.
fn variant(e: &DocumentError) -> String {
    let s = format!("{e:?}");
    s.split(" {").next().unwrap_or_default().to_string()
}

/// The intact blends as sorted `kind:size-in-nm`.
fn intact_blends(doc: &Document, o: ObjectId) -> Vec<String> {
    let mut out: Vec<String> = intact::rows(doc, o)
        .iter()
        .filter(|r| r.intact)
        .map(|r| format!("{:?}:{}", r.kind, r.size.unwrap_or(-1)))
        .collect();
    out.sort();
    out
}

fn outcome(doc: &Document, o: ObjectId, result: Result<(), DocumentError>) -> String {
    match result {
        Ok(()) => format!("ok {}", intact_blends(doc, o).join(",")),
        Err(e) => format!("err {}", variant(&e)),
    }
}

/// The blend of `kind` round with this radius.
fn round_of(doc: &Document, o: ObjectId, radius: f64) -> Option<BlendId> {
    intact::rows(doc, o)
        .iter()
        .find(|r| {
            r.kind == kernel::BlendKind::Fillet && r.size == Some((radius * 1e6).round() as i64)
        })
        .map(|r| r.id)
}

fn grid(picked: Picked) -> BTreeMap<String, String> {
    let mut table = BTreeMap::new();
    for (name, profile, primary) in facings() {
        let chamfer_cmd = Cmd {
            primary,
            ..one(mm(50.0, 60.0, 40.0), profile)
        };
        let (mut base, o) = intact::drawn_box();
        apply(&mut base, o, &chamfer_cmd, picked).expect("the chamfer alone builds");
        let upright = one(mm(0.0, 60.0, 20.0), round(2.0));

        for r in [3.0, 2.5, 2.0, 1.5, 1.0, 0.5] {
            let mut d = base.clone();
            let made = apply(&mut d, o, &one(mm(100.0, 30.0, 40.0), round(r)), picked).map(|_| ());
            let ok = made.is_ok();
            table.insert(format!("{name} | round {r}"), outcome(&d, o, made));
            let then = if ok {
                let res = apply(&mut d, o, &upright, picked).map(|_| ());
                outcome(&d, o, res)
            } else {
                "skipped".to_string()
            };
            table.insert(format!("{name} | round {r}, upright"), then);
        }

        let mut small = base.clone();
        let built = apply(
            &mut small,
            o,
            &one(mm(100.0, 30.0, 40.0), round(1.0)),
            picked,
        )
        .and_then(|_| apply(&mut small, o, &upright, picked));
        for size in [0.5, 1.5, 2.0, 2.5, 3.0, 5.0] {
            let key = format!("{name} | round 1, upright, resize to {size}");
            let value = match (&built, round_of(&small, o, 1.0)) {
                (Ok(_), Some(id)) => {
                    let mut d = small.clone();
                    let res = d.resize_blend(o, id, &round(size)).map(|_| ());
                    outcome(&d, o, res)
                }
                _ => "skipped".to_string(),
            };
            table.insert(key, value);
        }

        let mut d19 = base.clone();
        let built = apply(&mut d19, o, &one(mm(100.0, 30.0, 40.0), round(3.0)), picked)
            .and_then(|_| apply(&mut d19, o, &upright, picked));
        for size in [2.5, 1.5, 1.0] {
            let value = match (&built, round_of(&d19, o, 3.0)) {
                (Ok(_), Some(id)) => {
                    let mut d = d19.clone();
                    let res = d.resize_blend(o, id, &round(size)).map(|_| ());
                    outcome(&d, o, res)
                }
                _ => "skipped".to_string(),
            };
            table.insert(format!("{name} | d19, resize 3 to {size}"), value);
        }
        for i in 0..3 {
            let value = if built.is_ok() {
                let id = intact::ids(&d19, o)[i];
                let mut d = d19.clone();
                let res = d.remove_blend(o, id).map(|_| ());
                outcome(&d, o, res)
            } else {
                "skipped".to_string()
            };
            table.insert(format!("{name} | d19, remove row {i}"), value);
        }
    }
    table
}

fn write(name: &str, table: &BTreeMap<String, String>) {
    let path = data(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = table.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect();
    std::fs::write(&path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn read(name: &str) -> BTreeMap<String, String> {
    let path = data(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (record it with {RECORD_VAR}=1)", path.display()))
        .lines()
        .map(|l| {
            let (k, v) = l.split_once('\t').expect("a tab-separated row");
            (k.to_string(), v.to_string())
        })
        .collect()
}

/// The intact blends of an `ok` value.
fn listed(value: &str) -> Vec<&str> {
    value
        .strip_prefix("ok ")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .collect()
}

/// No `Ok` of the table became anything else, and no intact blend of it is
/// gone.
fn compare(picked: Picked, what: &str) {
    let want = read("outcomes.tsv");
    let got = grid(picked);
    assert_eq!(
        got.keys().collect::<Vec<_>>(),
        want.keys().collect::<Vec<_>>(),
        "the grid and the recorded table name the same cases"
    );
    let mut failures = Vec::new();
    for (key, was) in &want {
        if !was.starts_with("ok") {
            continue;
        }
        let now = &got[key];
        if !now.starts_with("ok") {
            failures.push(format!("{key}: was {was}, is {now}"));
            continue;
        }
        let mut left = listed(now);
        for blend in listed(was) {
            match left.iter().position(|b| *b == blend) {
                Some(i) => {
                    left.swap_remove(i);
                }
                None => {
                    failures.push(format!("{key}: {blend} was intact: was {was}, is {now}"));
                    break;
                }
            }
        }
    }
    assert!(failures.is_empty(), "{what}:\n{}", failures.join("\n"));
}

#[test]
fn d6_no_command_that_succeeds_without_a_pick_stops_succeeding_without_one() {
    if recording() {
        write("outcomes.tsv", &grid(Picked::None));
        return;
    }
    compare(Picked::None, "no pick");
}

#[test]
fn d6_no_command_that_succeeds_without_a_pick_stops_succeeding_with_follow_picks() {
    if recording() {
        return;
    }
    compare(Picked::Follow, "follow picks");
}

#[test]
fn d6_no_command_that_succeeds_without_a_pick_stops_succeeding_with_exact_picks() {
    if recording() {
        return;
    }
    compare(Picked::Exact, "exact picks");
}

/// Everything about a result that "exactly what it gave before" covers: the
/// rows, the volume and every vertex position to a nanometer.
fn fingerprint(doc: &Document, o: ObjectId) -> String {
    let mut verts: Vec<[i64; 3]> = doc
        .object(o)
        .unwrap()
        .vertices()
        .values()
        .map(|v| {
            let p = v.position;
            [p.x, p.y, p.z].map(|c| (c / MM * 1e6).round() as i64)
        })
        .collect();
    verts.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in verts.iter().flatten().flat_map(|c| c.to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let rows: Vec<String> = intact::rows(doc, o)
        .iter()
        .map(|r| format!("{}:{:?}:{:?}:{}", r.id.0, r.kind, r.size, r.intact))
        .collect();
    format!(
        "rows [{}] volume {:.3} vertices {} hash {hash:016x}",
        rows.join(" "),
        intact::volume(doc, o),
        verts.len()
    )
}

/// A file saved before picks existed: resizing its 3 mm round gives exactly
/// what it gave before.
#[test]
fn d6_a_file_without_picks_resizes_exactly_as_before() {
    let path =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("tests/golden/blend_records_sides/chamfer_and_two_rounds.hew");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let doc = Document::load(&bytes).expect("the fixture opens");
    let o = doc.visible_object_ids()[0];
    let id = round_of(&doc, o, 3.0).expect("the 3 mm round");
    let mut table = BTreeMap::new();
    for size in [1.0, 2.5] {
        let mut d = doc.clone();
        let value = match d.resize_blend(o, id, &round(size)) {
            Ok((report, _)) => format!(
                "ok removed {:?} converted {:?} {}",
                report.removed,
                report.converted,
                fingerprint(&d, o)
            ),
            Err(e) => format!("err {}", variant(&e)),
        };
        table.insert(format!("resize 3 to {size}"), value);
    }
    if recording() {
        write("legacy.tsv", &table);
        return;
    }
    assert_eq!(table, read("legacy.tsv"));
}
