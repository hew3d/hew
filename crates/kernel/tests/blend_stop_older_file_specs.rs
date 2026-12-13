//! A stopped uneven chamfer on one edge, saved by a release from before
//! stops had a direction: its record has no `blend_sides` entry and no
//! `blend-sides` feature, and its one segment runs the way
//! `Object::edge_endpoints` ran the edge, which is whichever way the
//! object happened to store it. Such a record is walked the way side A's
//! face runs the edge, so a resize leaves the stop at the end it was made
//! at, however the edges and faces are numbered.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. The edge is
//! the front top one, along x. Where the stop is, is read off the solid:
//! the box corner at the stopped end is still a vertex, and the corner at
//! the cut end is gone.

use crate::blend_history_intact_specs::{self as intact, chamfer, mm};
use crate::common;

use common::curves::*;
use common::format_scan::{self as raw};
use kernel::{BlendId, BlendSpec, BlendStops, CornerStyle, Document, ObjectId, Point3, Vec3};
use serde_json::{Value, json};

const STOP: f64 = 20.0 * intact::MM;

/// Which of the corners at x = 0 and x = 100 of the front top edge are
/// still vertices.
fn sharp_corners(doc: &Document, o: ObjectId) -> [bool; 2] {
    let obj = doc.object(o).unwrap();
    [0.0, 100.0].map(|x| {
        obj.vertices()
            .values()
            .any(|v| v.position.approx_eq(mm(x, 0.0, 40.0), 1e-9))
    })
}

/// The box numbered by `seed` (0 keeps the numbering it was drawn with),
/// with an uneven chamfer stopped at x = 0 on its front top edge, side A on
/// the face facing `primary`. Also the segment an older build wrote for
/// the edge.
fn made(seed: u64, primary: Vec3) -> (Document, ObjectId, BlendId, [Point3; 2]) {
    let (mut doc, o) = intact::drawn_box();
    if seed != 0 {
        doc.renumber_object_for_test(o, seed);
    }
    let obj = doc.object(o).unwrap();
    let e = intact::edge_through(obj, mm(50.0, 0.0, 40.0));
    let (p, q) = obj.edge_endpoints(e).unwrap();
    let (f, g) = obj.edge_faces_for_test(e).unwrap();
    let face = [f, g]
        .into_iter()
        .find(|&f| obj.faces()[f].plane.normal().approx_eq(primary, 1e-9))
        .expect("a face beside the edge facing that way");
    let spec = BlendSpec {
        pick: None,
        edges: vec![e],
        profile: chamfer(2.0, 6.0),
        primary: Some(face),
        corners: CornerStyle::Default,
        stops: Some(BlendStops {
            start: STOP,
            end: 0.0,
        }),
        handles: Vec::new(),
    };
    let id = doc
        .blend_edges(o, &spec)
        .expect("the blend builds")
        .0
        .blends[0];
    (doc, o, id, [p, q])
}

/// `bytes` as the build before stops had a direction wrote them: no
/// `blend_sides`, no feature for it, the one segment as `segment`.
fn in_the_older_form(bytes: &[u8], segment: [Point3; 2]) -> Vec<u8> {
    let mut zip = raw::read_zip(bytes).unwrap();
    let entry = zip.iter_mut().find(|(n, _)| n == "manifest.json").unwrap();
    let mut m: Value = serde_json::from_slice(&entry.1).unwrap();
    let point = |p: Point3| json!([p.x, p.y, p.z]);
    let obj = m["objects"][0].as_object_mut().unwrap();
    assert!(obj.remove("blend_sides").is_some(), "the record has sides");
    obj["blends"][0]["spec"]["edges"] = json!([[point(segment[0]), point(segment[1])]]);
    let top = m.as_object_mut().unwrap();
    top.remove("features");
    top.remove("needs_hew");
    top["format_version"] = json!(33);
    entry.1 = serde_json::to_vec_pretty(&m).unwrap();
    raw::write_zip(&zip)
}

fn loaded_resized(seed: u64, primary: Vec3) -> Result<([bool; 2], [bool; 2]), String> {
    let (doc, o, id, segment) = made(seed, primary);
    let as_made = sharp_corners(&doc, o);
    let old = in_the_older_form(&doc.save(), segment);
    let mut doc = Document::load(&old).map_err(|e| format!("loading: {e:?}"))?;
    let o = doc.visible_object_ids()[0];
    if sharp_corners(&doc, o) != as_made {
        return Err("the stop moved on loading".into());
    }
    doc.resize_blend(o, id, &chamfer(3.0, 9.0))
        .map_err(|e| format!("resizing: {e:?}"))?;
    assert_valid_solid(doc.object(o).unwrap());
    Ok((as_made, sharp_corners(&doc, o)))
}

/// The stop is at the end where side A's face runs the edge from: with
/// side A on the top that is the x = 0 end, on the front the x = 100 end,
/// under every numbering.
fn stop_end(primary: Vec3) -> [bool; 2] {
    if primary.z > 0.5 {
        [true, false]
    } else {
        [false, true]
    }
}

#[test]
fn reference_the_stop_is_where_side_a_runs_the_edge_from_under_every_numbering() {
    for primary in [intact::top(), Vec3::new(0.0, -1.0, 0.0)] {
        for seed in 0..=6 {
            let (doc, o, _, _) = made(seed, primary);
            assert_eq!(
                sharp_corners(&doc, o),
                stop_end(primary),
                "seed {seed}, {primary:?}"
            );
        }
    }
}

/// The older form, under the numbering it was drawn with and six others,
/// with side A on each of the edge's two faces.
#[test]
fn a_stopped_uneven_chamfer_from_an_older_file_keeps_its_stop_end_on_a_resize() {
    let mut failures = Vec::new();
    for primary in [intact::top(), Vec3::new(0.0, -1.0, 0.0)] {
        for seed in 0..=6 {
            match loaded_resized(seed, primary) {
                Ok((made, resized)) if made == stop_end(primary) && resized == made => {}
                Ok((made, resized)) => failures.push(format!(
                    "seed {seed}, side A facing {primary:?}: sharp at the ends {made:?} as made, {resized:?} after the resize"
                )),
                Err(e) => failures.push(format!("seed {seed}, side A facing {primary:?}: {e}")),
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
