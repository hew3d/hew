//! A tagged sketch whose every edge another sketch also draws keeps its
//! tag through a whole export. The writer writes a shared edge once, with
//! the first owner's layer, and the reader tags a sketch only from its
//! unshared edges, so a sketch with none (a lone line lying on another
//! sketch's line) comes back untagged. Found on a real file, where 125
//! tagged sketches in component definitions lost their tag this way.

use kernel::{Document, ImportSketch, ImportTag, Plane, Point3, Vec3};
use skp_export::{Target, WriteEnv, export};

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

fn doc(tagged_first: bool) -> Document {
    let site = vec!["Site".to_string()];
    // A: untagged, two lines. B: tagged, one line lying on A's first.
    let a = lines(
        Vec::new(),
        &[((0.0, 0.0), (2.0, 0.0)), ((2.0, 0.0), (2.0, 1.0))],
    );
    let b = lines(vec![site.clone()], &[((0.0, 0.0), (2.0, 0.0))]);
    let sketches = if tagged_first { vec![b, a] } else { vec![a, b] };
    let scene = kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: vec![ImportTag {
            path: site,
            hidden: false,
        }],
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

#[test]
fn a_tagged_sketch_drawn_wholly_on_another_sketchs_lines_keeps_its_tag() {
    let env = WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    };
    for tagged_first in [true, false] {
        for target in [
            Target::Release(skpwright::Release::R2017),
            Target::ByContent,
            Target::Release(skpwright::Release::R2021),
        ] {
            let d = doc(tagged_first);
            let bytes = export(&d, target, env).unwrap().bytes;
            let out = skp_import::import(&bytes).unwrap();
            let mut back = Document::new();
            back.ingest(out.scene, out.textures_missing).unwrap();
            let tagged = back
                .sketch_ids()
                .into_iter()
                .filter(|&s| !back.sketch_tags(s).is_empty())
                .count();
            assert_eq!(
                tagged, 1,
                "tagged first {tagged_first}, {target:?}: the one tagged sketch lost its tag"
            );
        }
    }
}
