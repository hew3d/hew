//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

mod fuzz_support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use fuzz_support::archive;
use kernel::Document;
use skp_import::skpwright;

/// Counts live bytes and their high-water mark.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let now = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(p, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// `model` with the first record on the `tags` path written `times` times,
/// every enclosing length updated. Records are `u16` tag, `u32` length, body.
fn repeated(model: &[u8], tags: &[u16], times: usize) -> Vec<u8> {
    let mut o = 0;
    while o + 6 <= model.len() {
        let tag = u16::from_le_bytes([model[o], model[o + 1]]);
        let len = u32::from_le_bytes(model[o + 2..o + 6].try_into().unwrap()) as usize;
        if tag == tags[0] {
            let end = o + 6 + len;
            let new = if tags.len() == 1 {
                model[o..end].repeat(times)
            } else {
                let body = repeated(&model[o + 6..end], &tags[1..], times);
                let mut record = tag.to_le_bytes().to_vec();
                record.extend_from_slice(&(body.len() as u32).to_le_bytes());
                record.extend_from_slice(&body);
                record
            };
            return [&model[..o], &new, &model[end..]].concat();
        }
        o += 6 + len;
    }
    panic!("no record {:#x}", tags[0]);
}

#[test]
#[ignore = "audit2-import FZ12"]
fn records_naming_one_entry_many_times_do_not_copy_it_each_time() {
    let (head, mut entries) = archive::take_apart(include_bytes!("fixtures/2026/box.skp"));
    for (name, body) in &mut entries {
        if name.ends_with(b".skc") {
            *body = vec![0; 8 << 20];
        } else if name == b"model.dat" {
            // The classification record that names that entry, 64 times.
            *body = repeated(body, &[0x01f4, 0x0205, 0x6784], 64);
        }
    }
    let bytes = archive::put_together(&head, &entries, true);
    assert!(bytes.len() < 1 << 20, "{} byte file", bytes.len());
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let out = skp_import::import(&bytes);
    let grew = PEAK.load(Ordering::Relaxed) - before;
    assert!(out.is_ok(), "{:?}", out.err());
    assert!(
        grew < 128 << 20,
        "a {} byte file took {} MB to import",
        bytes.len(),
        grew >> 20
    );
}

/// Segment endpoints (x, y, z, x, y, z) as f64 bits, shrunk from the sketch a
/// damaged SketchUp 2017 file yields: part of a small outline, and segments
/// from its corners to one point about 5e157 away.
#[rustfmt::skip]
const FAN: &[[u64; 6]] = &[
    [0x3fd943c87245eda8, 0x400418d3cf4342d6, 0x0, 0x3fd174a66ae12fcd, 0x3fedbe5832bfb4d6, 0x0],
    [0x3fd68234e8225f54, 0x40040a20bc628536, 0x0, 0x3fd43639f504be22, 0x3feda0f20cfe3994, 0x0],
    [0x3fd43639f504be21, 0x4003d6adfa4fed7f, 0x0, 0x3fd68234e8225f55, 0x3fecb5c0def25f7c, 0x0],
    [0x3fd43639f504be21, 0x40037e7b890b7bb7, 0x0, 0x3fd73299caab42dc, 0x3feb54f719e09858, 0x0],
    [0x3fd647689c9f68d3, 0x4003179604e64c4b, 0x0, 0x3fd60c9c511c7251, 0x3fe6bd0133a555e0, 0x0],
    [0x3fd60c9c511c7251, 0x4002bf6393a1da82, 0x0, 0x3fd59703ba16854a, 0x3fe471064087b4a2, 0x0],
    [0x3fd9b961094bdaad, 0x400165f35800722e, 0x0, 0x3fe4abd28c0aab26, 0x3fecd32704b3dabe, 0x0],
    [0x3fdc055bfc697be2, 0x40022c64d6da7232, 0x0, 0x3fe5799d945509fb, 0x3feb8fc365638edc, 0x0],
    [0x3fdc402847ec7265, 0x40028497481ee3fc, 0x0, 0x3fe69f9b0de3da96, 0x3fe8eb9601017bd9, 0x0],
    [0x3fdb8fc365638edd, 0x4002fa2fdf24d109, 0x0, 0x3fe68234e8225f54, 0x3fe43639f504be17, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe60c9c511c7250, 0x3fe1ea3f01e71cdb, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd43639f504be21, 0x4003d6adfa4fed7f, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd60c9c511c7251, 0x4002bf6393a1da82, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd471064087b4a3, 0x400249cafc9bed75, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd089753cd555c3, 0x4001920c90a2ab13, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fccf08d2a7555ec, 0x40014133a8ce981c, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fcb8fc365638edc, 0x400106675d4ba196, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fccf08d2a7555ec, 0x4000d2f49b3909df, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fce5156ef871d31, 0x4000bce7fee7ed6d, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd0ff0dd3db42c7, 0x4000bce7fee7ed6d, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd4abd28c0aab26, 0x4000da4e24a968b0, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd73299caab42dc, 0x400106675d4ba196, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fd9b961094bdaad, 0x400165f35800722e, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdc055bfc697be2, 0x40022c64d6da7232, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdc402847ec7265, 0x40028497481ee3fc, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdb8fc365638edd, 0x4002fa2fdf24d109, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe2250b4d6a1362, 0x4002ce16a6829824, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe1ccd8dc25a19e, 0x4002587e0f7cab18, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe15740451fb48b, 0x4002004b9e38394e, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdfeced001bdadf, 0x4001a8192cf3c784, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdddbbe58813012, 0x40015e99ce90135e, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdc7af4936f6903, 0x4000f05ac0fa8521, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdc7af4936f6903, 0x4000d2f49b3909df, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fdddbbe58813010, 0x4000ae34ec072fcc, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe0c44188584c37, 0x4000ae34ec072fcc, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe2250b4d6a1361, 0x4000c44188584c3e, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe3c0a15dfed10e, 0x400106675d4ba196, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe4abd28c0aab26, 0x40014fe6bbaf55bd, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe76d66162e396b, 0x4002b0b080c11ce0, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe943c87245ed9a, 0x4002d5702ff2f6f3, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3ff2f2d655b47238, 0x4000bce7fee7ed6d, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3ff2a956f750be0e, 0x40006c0f1713da75, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3ff1da2d797c0c87, 0x3ffffffffffffffe, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3ff03f5f7ee0f3bb, 0x3ffffffffffffffe, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3ff0045e20698ec5, 0x3ffffffffffffffe, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fef3c881d92f73b, 0x4000389c550142bf, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fee8c233b0a13a8, 0x4000a6db6296d0fa, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fee8c233b0a13a8, 0x4000c44188584c3e, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3feda0f20cfe398e, 0x4000da4e24a968b0, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3febca8fb0e6855e, 0x4000da4e24a968b0, 0x0],
    [0xa7f, 0x60aee2ebec775a65, 0x0, 0x3fe55c376e938eb9, 0x400089753cd555b7, 0x0],
];

/// A SketchUp file whose model holds `lines` as loose edges.
fn file_of_lines(lines: &[[[f64; 3]; 2]]) -> Vec<u8> {
    let mut run = skpwright::GeometryRun::default();
    for (i, line) in lines.iter().enumerate() {
        run.mesh.vertices.extend(line);
        run.mesh.edges.push(skpwright::MeshEdge {
            v0: 2 * i as u32,
            v1: 2 * i as u32 + 1,
            ..Default::default()
        });
    }
    let m = skpwright::Model {
        geometry: vec![run],
        ..Default::default()
    };
    let env = skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 7,
    };
    m.to_release_with(skpwright::Release::R2017, env)
        .expect("writes")
        .0
}

#[test]
fn a_sketch_with_a_point_very_far_away_ingests_quickly() {
    let lines: Vec<[[f64; 3]; 2]> = FAN
        .iter()
        .map(|r| {
            let v = r.map(f64::from_bits);
            [[v[0], v[1], v[2]], [v[3], v[4], v[5]]]
        })
        .collect();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let out = skp_import::import(&file_of_lines(&lines)).expect("imports");
        let mut doc = Document::new();
        let _ = doc.ingest(out.scene, Vec::new());
        let _ = done.send((out.warnings, doc.sketch_ids().len()));
    });
    let (warnings, sketches) = finished
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|_| panic!("{} segments took more than two seconds", FAN.len()));
    assert_eq!(sketches, 1, "the lines near the origin are drawn");
    assert!(
        warnings
            .iter()
            .any(|w| w == "41 lines more than 10,000 km from the origin were left out"),
        "{warnings:?}"
    );
}

#[test]
fn a_line_is_left_out_only_past_ten_thousand_kilometers() {
    let out = skp_import::import(&file_of_lines(&[
        [[9.99e6, 0.0, 0.0], [9.99e6, 1.0, 0.0]],
        [[0.0, 0.0, 0.0], [1.001e7, 0.0, 0.0]],
    ]))
    .expect("imports");
    let kept: usize = out
        .scene
        .extra
        .sketches
        .iter()
        .map(|s| s.segments.len())
        .sum();
    assert_eq!(kept, 1);
    assert!(
        out.warnings
            .iter()
            .any(|w| w == "1 line more than 10,000 km from the origin was left out"),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_huge_nested_placement_scale_opens_to_a_document_that_reloads() {
    let mut m = skpwright::Model::parse(include_bytes!("fixtures/nested-3-deep.skp"))
        .expect("the fixture reads");
    for placed in &mut m.geometry[2].placed {
        for k in [0, 4, 8] {
            placed.transform[k] *= 1e303;
        }
    }
    let env = skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 7,
    };
    let (bytes, _) = m
        .to_release_with(skpwright::Release::R2017, env)
        .expect("writes");
    let Ok(out) = skp_import::import(&bytes) else {
        return; // a typed refusal is a correct answer
    };
    let mut doc = Document::new();
    if doc.ingest(out.scene, out.textures_missing).is_err() {
        return;
    }
    let loaded = Document::load(&doc.save());
    assert!(loaded.is_ok(), "{:?}", loaded.err());
}

#[test]
fn a_placement_left_out_for_its_scale_is_reported_and_the_rest_imports() {
    let mut m = skpwright::Model::parse(include_bytes!("fixtures/nested-3-deep.skp"))
        .expect("the fixture reads");
    let whole = skp_import::import(&written(&m)).expect("imports");
    assert!(!whole.scene.roots.is_empty());
    for placed in &mut m.geometry[2].placed {
        for k in [0, 4, 8] {
            placed.transform[k] *= 1e303;
        }
    }
    let out = skp_import::import(&written(&m)).expect("the file still imports");
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("placement") && w.contains("left out")),
        "{:?}",
        out.warnings
    );
}

fn written(m: &skpwright::Model) -> Vec<u8> {
    let env = skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 7,
    };
    m.to_release_with(skpwright::Release::R2017, env)
        .expect("writes")
        .0
}

#[test]
fn a_hole_running_along_its_faces_edge_opens_to_a_document_that_reloads() {
    let mut m = skpwright::Model::parse(include_bytes!("fixtures/face-with-hole.skp"))
        .expect("the fixture reads");
    // The loose square: the fixture's other holed face is in a component
    // placed nowhere.
    let mesh = m
        .geometry
        .iter_mut()
        .map(|g| &mut g.mesh)
        .find(|m| matches!(&m.faces[..], [f] if !f.holes.is_empty()))
        .expect("a face with a hole");
    let mut face = mesh
        .faces
        .iter()
        .find(|f| !f.holes.is_empty())
        .expect("a face with a hole")
        .clone();
    // Only that face, its hole's first edge the outer ring's first turned
    // round.
    let (a, b, c) = (face.outer[0], face.outer[1], face.holes[0][0]);
    face.holes = vec![vec![b, a, c]];
    mesh.faces = vec![face];
    for (v0, v1) in [(a, c), (c, b)] {
        mesh.edges.push(skpwright::MeshEdge {
            v0,
            v1,
            ..Default::default()
        });
    }
    let out = skp_import::import(&written(&m)).expect("imports");
    let holed = |n: &kernel::ImportNode| matches!(n, kernel::ImportNode::Mesh(r) if r.face_holes.iter().any(|h| !h.is_empty()));
    assert!(
        out.scene.roots.iter().any(holed)
            || out.scene.defs.iter().any(|d| d.children.iter().any(holed)),
        "the hole did not reach the scene"
    );
    let joined = "1 hole along another edge of the same face was joined to it";
    assert_eq!(
        out.warnings.iter().filter(|w| w.contains(joined)).count(),
        1,
        "{:?}",
        out.warnings
    );
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing)
        .expect("ingests");
    let loaded = Document::load(&doc.save());
    assert!(loaded.is_ok(), "{:?}", loaded.err());
}

#[test]
fn a_face_covered_by_its_own_holes_is_left_out_with_a_note() {
    let mut m = skpwright::Model::parse(include_bytes!("fixtures/face-with-hole.skp"))
        .expect("the fixture reads");
    // The loose square: the fixture's other holed face is in a component
    // placed nowhere.
    let mesh = m
        .geometry
        .iter_mut()
        .map(|g| &mut g.mesh)
        .find(|m| matches!(&m.faces[..], [f] if !f.holes.is_empty()))
        .expect("a face with a hole");
    let holed = mesh
        .faces
        .iter_mut()
        .find(|f| !f.holes.is_empty())
        .expect("a face with a hole");
    // Two holes that split the outer ring between them.
    let ring = holed.outer.clone();
    let (a, c) = (ring[0], ring[2]);
    let mut far: Vec<_> = ring[2..].to_vec();
    far.push(a);
    far.reverse();
    holed.holes = vec![vec![c, ring[1], a], far];
    // A triangle apart from it, so the mesh is not empty without the face.
    let mut other = holed.clone();
    let first = mesh.vertices.len() as u32;
    other.outer = vec![first, first + 1, first + 2];
    other.holes.clear();
    mesh.faces.push(other);
    for (k, &v) in ring[..3].iter().enumerate() {
        let [x, y, z] = mesh.vertices[v as usize];
        mesh.vertices.push([x, y, z + 1.0]);
        mesh.edges.push(skpwright::MeshEdge {
            v0: first + k as u32,
            v1: first + (k as u32 + 1) % 3,
            ..Default::default()
        });
    }
    mesh.edges.push(skpwright::MeshEdge {
        v0: a,
        v1: c,
        ..Default::default()
    });
    let out = skp_import::import(&written(&m)).expect("imports");
    assert_eq!(
        out.warnings
            .iter()
            .filter(|w| w.contains("covered by its own holes"))
            .count(),
        1,
        "{:?}",
        out.warnings
    );
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing)
        .expect("ingests");
    assert!(Document::load(&doc.save()).is_ok());
}
