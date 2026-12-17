//! The `shared_sketch_tags` key of the `hew` dictionary: a tagged sketch
//! with no edge of its own (every edge shared with another sketch) records
//! its tags there, since a shared edge carries one layer for all its
//! owners. Written only for such a sketch; read only for such a sketch in
//! a run Hew built; an entry that does not hold up is ignored.

use kernel::{Document, ImportSketch, ImportTag, Plane, Point3, Vec3};
use skp_export::{Target, WriteEnv, export};
use skpwright::{Owner, Value};

const KEY: &str = "shared_sketch_tags";

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn p(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 0.0)
}

type Seg = ((f64, f64), (f64, f64));

fn lines(tags: Vec<Vec<String>>, segs: &[Seg]) -> ImportSketch {
    ImportSketch {
        plane: Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        def: None,
        group: None,
        segments: segs
            .iter()
            .map(|&((a, b), (c, d))| [p(a, b), p(c, d)])
            .collect(),
        curves: Vec::new(),
        filled: Vec::new(),
        tags,
        imported: false,
    }
}

fn site() -> Vec<String> {
    vec!["Site".to_string()]
}

fn doc_of(sketches: Vec<ImportSketch>) -> Document {
    let scene = kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: ["Site", "Other"]
            .iter()
            .map(|n| ImportTag {
                path: vec![n.to_string()],
                hidden: false,
            })
            .collect(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra {
            sketches,
            ..Default::default()
        },
    };
    let mut d = Document::new();
    d.ingest(scene, Vec::new()).unwrap();
    d
}

/// Untagged A (two lines), tagged B wholly on A's first line.
fn wholly_shared() -> Document {
    let a = lines(
        Vec::new(),
        &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))],
    );
    let b = lines(vec![site()], &[((0.0, 0.0), (2.0, 0.0))]);
    doc_of(vec![a, b])
}

/// As above, but B also has a line of its own.
fn with_own_edge() -> Document {
    let a = lines(
        Vec::new(),
        &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))],
    );
    let b = lines(
        vec![site()],
        &[((0.0, 0.0), (2.0, 0.0)), ((0.0, 0.0), (0.0, 3.0))],
    );
    doc_of(vec![a, b])
}

fn reopen(bytes: &[u8]) -> (Vec<Vec<Vec<String>>>, Vec<String>) {
    let out = skp_import::import(bytes).unwrap();
    let warnings = out.warnings.clone();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    let mut tags: Vec<_> = back
        .sketch_ids()
        .into_iter()
        .map(|s| back.sketch_tags(s).to_vec())
        .collect();
    tags.sort();
    (tags, warnings)
}

fn model_hew(model: &mut skpwright::Model) -> &mut skpwright::Dictionary {
    model
        .dictionaries
        .iter_mut()
        .filter(|a| a.owner == Owner::Model)
        .flat_map(|a| a.dictionaries.iter_mut())
        .find(|d| d.name == "hew")
        .unwrap()
}

fn write_both(model: &skpwright::Model) -> [(&'static str, Vec<u8>); 2] {
    [
        (
            "2026",
            skpwright::Document::from_model_with(model, env())
                .unwrap()
                .write()
                .unwrap(),
        ),
        (
            "2017",
            skpwright::StreamDocument::from_model_with(model, skpwright::Release::R2017, env())
                .unwrap()
                .write(),
        ),
    ]
}

fn path(segs: &[&str]) -> Value {
    Value::Array(segs.iter().map(|s| Value::Text(s.to_string())).collect())
}

fn entry(idx: i32, paths: Vec<Value>) -> Value {
    Value::Array(vec![Value::Int(idx), Value::Array(paths)])
}

/// The one sketch whose tags are `site()` and the one that is untagged.
fn one_tagged(tags: &[Vec<Vec<String>>]) -> usize {
    tags.iter().filter(|t| !t.is_empty()).count()
}

#[test]
fn the_key_is_written_only_for_a_tagged_sketch_with_no_edge_of_its_own() {
    let has_key = |d: &Document| {
        let mut authored = skp_export::author(d);
        model_hew(&mut authored.model)
            .entries
            .iter()
            .any(|(k, _)| k == KEY)
    };
    assert!(has_key(&wholly_shared()));
    assert!(!has_key(&with_own_edge()));
    // No tag at all, however the lines are shared.
    let a = lines(
        Vec::new(),
        &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))],
    );
    let b = lines(Vec::new(), &[((0.0, 0.0), (2.0, 0.0))]);
    assert!(!has_key(&doc_of(vec![a, b])));
    // A lone sketch shares nothing.
    let c = lines(vec![site()], &[((0.0, 0.0), (2.0, 0.0))]);
    assert!(!has_key(&doc_of(vec![c])));
}

#[test]
fn the_written_entry_names_the_sketch_and_its_tag_paths() {
    let mut authored = skp_export::author(&wholly_shared());
    let v = model_hew(&mut authored.model)
        .entries
        .iter()
        .find(|(k, _)| k == KEY)
        .map(|(_, v)| v.clone())
        .unwrap();
    let Value::Array(items) = v else {
        panic!("not an array")
    };
    assert_eq!(items.len(), 1);
    let Value::Array(item) = &items[0] else {
        panic!("entry not an array")
    };
    assert_eq!(item[1], Value::Array(vec![path(&["Site"])]));
}

#[test]
fn the_tag_survives_a_whole_export_to_every_container_in_both_orders() {
    for flip in [false, true] {
        let d = wholly_shared();
        let d = if flip {
            let a = lines(
                Vec::new(),
                &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))],
            );
            let b = lines(vec![site()], &[((0.0, 0.0), (2.0, 0.0))]);
            doc_of(vec![b, a])
        } else {
            d
        };
        for target in [
            Target::Release(skpwright::Release::R2017),
            Target::ByContent,
            Target::Release(skpwright::Release::R2021),
        ] {
            let bytes = export(&d, target, env()).unwrap().bytes;
            let (tags, _) = reopen(&bytes);
            assert_eq!(
                tags,
                vec![Vec::<Vec<String>>::new(), vec![site()]],
                "{target:?}"
            );
        }
    }
}

#[test]
fn a_file_without_the_key_reads_the_sketch_untagged_with_no_new_warning() {
    let mut authored = skp_export::author(&wholly_shared());
    let with = write_both(&authored.model);
    let (kept, kept_warnings) = reopen(&with[0].1);
    assert_eq!(one_tagged(&kept), 1);
    model_hew(&mut authored.model)
        .entries
        .retain(|(k, _)| k != KEY);
    for (label, bytes) in write_both(&authored.model) {
        let (tags, warnings) = reopen(&bytes);
        assert_eq!(one_tagged(&tags), 0, "{label}");
        assert_eq!(warnings, kept_warnings, "{label}");
    }
}

#[test]
fn an_entry_that_does_not_hold_up_is_ignored() {
    let bad: Vec<(&str, Value)> = vec![
        // wrong count
        (
            "count",
            Value::Array(vec![Value::Array(vec![Value::Int(1)])]),
        ),
        (
            "count3",
            Value::Array(vec![Value::Array(vec![
                Value::Int(1),
                Value::Array(vec![path(&["Site"])]),
                Value::Int(0),
            ])]),
        ),
        // index out of range
        ("range", Value::Array(vec![entry(7, vec![path(&["Site"])])])),
        (
            "negative",
            Value::Array(vec![entry(-1, vec![path(&["Site"])])]),
        ),
        // a tag the file does not declare
        (
            "unknown",
            Value::Array(vec![entry(1, vec![path(&["Nowhere"])])]),
        ),
        (
            "one unknown of two",
            Value::Array(vec![entry(1, vec![path(&["Site"]), path(&["Nowhere"])])]),
        ),
        // malformed
        ("not an array", Value::Text("Site".into())),
        (
            "bad path",
            Value::Array(vec![entry(1, vec![Value::Int(3)])]),
        ),
    ];
    for (what, value) in bad {
        let mut authored = skp_export::author(&wholly_shared());
        for (k, v) in &mut model_hew(&mut authored.model).entries {
            if k == KEY {
                *v = value.clone();
            }
        }
        for (label, bytes) in write_both(&authored.model) {
            let (tags, _) = reopen(&bytes);
            assert_eq!(one_tagged(&tags), 0, "{what}, {label}: read as {tags:?}");
        }
    }
}

#[test]
fn a_sketch_with_an_edge_of_its_own_ignores_an_entry() {
    let mut authored = skp_export::author(&with_own_edge());
    let md = model_hew(&mut authored.model);
    assert!(!md.entries.iter().any(|(k, _)| k == KEY));
    md.entries.push((
        KEY.to_string(),
        Value::Array(vec![
            entry(0, vec![path(&["Other"])]),
            entry(1, vec![path(&["Other"])]),
        ]),
    ));
    for (label, bytes) in write_both(&authored.model) {
        let (tags, _) = reopen(&bytes);
        assert_eq!(
            tags,
            vec![Vec::<Vec<String>>::new(), vec![site()]],
            "{label}"
        );
    }
}
