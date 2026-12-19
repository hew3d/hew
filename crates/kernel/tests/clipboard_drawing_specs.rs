//! Executable specs for **copy and paste of drawing** (v1.5 decisions D3,
//! KB-46): a clipboard item carries the copied drawing as its world
//! sketches ([`Document::extract_clipboard_item_with_drawing`]), and a paste
//! of drawing is a draw at the destination
//! ([`InsertOptions::drawing`] = [`DrawingInsert::Draw`]): it goes through
//! the drafting engine on the plane it lands on, so a shape pasted onto a
//! solid's face imprints it, a shape pasted over other drawing arranges
//! with it, and a shape pasted in space is a free sketch. The test of the
//! rule is that paste gives what Move with the copy modifier gives for the
//! same selection and the same displacement.
//!
//! Coordinates below are dyadic (exact in binary), so the item's re-origin
//! and the paste's pose cancel exactly and geometry keys compare bit for
//! bit with a Move+copy of the same displacement.

use kernel::trig;
use std::collections::BTreeSet;

use kernel::{
    CurveGeom, Document, DocumentError, DrawingInsert, DrawnSource, InsertOptions, KernelOp,
    NodeId, ObjectId, Plane, Point3, SketchCurveKind, SketchId, Transform, Vec3,
};
use proptest::prelude::*;

// ----------------------------------------------------------------- helpers

const ORIGIN: &str = "window-a#0";

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn plane_z(z: f64) -> Plane {
    Plane::from_point_normal(p(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).expect("plane")
}

fn ground() -> Plane {
    plane_z(0.0)
}

fn shift(x: f64, y: f64, z: f64) -> Transform {
    Transform::translation(Vec3::new(x, y, z))
}

fn rect(
    w: &mut kernel::Sketch,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z: f64,
) -> Result<(), kernel::SketchError> {
    let c = [p(x0, y0, z), p(x1, y0, z), p(x1, y1, z), p(x0, y1, z)];
    for i in 0..4 {
        w.add_segment(c[i], c[(i + 1) % 4])?;
    }
    Ok(())
}

/// Draws a free rectangle on `plane_z(z)` through the drafting engine;
/// returns the sketch it lowered into. Drawing a rectangle that already
/// exists records nothing, so the answer is `None` then.
fn try_draw_rect(
    doc: &mut Document,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z: f64,
) -> Option<SketchId> {
    let plane = plane_z(z);
    let parts = doc.draft_participants(plane, None);
    let (report, _) = doc
        .draft(plane, None, &parts, "Rectangle", |w| {
            rect(w, x0, y0, x1, y1, z)
        })
        .expect("draw a rectangle");
    report.sketches.last().copied()
}

/// [`try_draw_rect`] for a rectangle that is new on its plane.
fn draw_rect(doc: &mut Document, x0: f64, y0: f64, x1: f64, y1: f64, z: f64) -> SketchId {
    try_draw_rect(doc, x0, y0, x1, y1, z).expect("a sketch was written")
}

/// An axis-aligned box `[x0,x1] x [y0,y1] x [0,h]`.
fn build_box(doc: &mut Document, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let sk = doc.sketch_mut(s).expect("sketch is live");
    rect(sk, x0, y0, x1, y1, 0.0).expect("rectangle");
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, h).expect("extrude").0
}

/// A plane's drawing as compared across documents: every unit's edge keys
/// and curve-run keys and kinds, and every region's key and hole count.
type Listing = (Vec<Vec<u64>>, Vec<(u64, String)>, Vec<(u64, usize)>);

fn listing(doc: &Document, plane: Plane) -> Listing {
    let objects = doc.draft_participants(plane, None);
    let units = doc.plane_units(plane, None, &objects).expect("listing");
    let mut edges: Vec<Vec<u64>> = units
        .units
        .iter()
        .map(|u| {
            let mut k: Vec<u64> = u.edges.iter().map(|e| e.key).collect();
            k.sort_unstable();
            k
        })
        .collect();
    edges.sort();
    let mut curves: Vec<(u64, String)> = units
        .units
        .iter()
        .flat_map(|u| u.curves.iter())
        .map(|c| (c.key, format!("{:?}", c.kind)))
        .collect();
    curves.sort();
    let mut regions: Vec<(u64, usize)> = units
        .regions
        .iter()
        .map(|r| (r.key, r.holes.len()))
        .collect();
    regions.sort();
    (edges, curves, regions)
}

/// The listing keys of every drawing edge on `plane` (all units).
fn all_keys(doc: &Document, plane: Plane) -> Vec<u64> {
    let objects = doc.draft_participants(plane, None);
    doc.plane_units(plane, None, &objects)
        .expect("listing")
        .units
        .iter()
        .flat_map(|u| u.edges.iter().map(|e| e.key))
        .collect()
}

/// Copy the drawing `drawing` (and the nodes `roots`) to the clipboard and
/// paste it back displaced by `d` from where it was copied.
fn copy_paste(
    doc: &mut Document,
    roots: &[NodeId],
    drawing: &[DrawnSource],
    d: Vec3,
) -> Result<(kernel::InsertReport, kernel::DocChange), DocumentError> {
    let item = doc.extract_clipboard_item_with_drawing(roots, drawing, ORIGIN)?;
    let placement = doc
        .extract_placement_with_drawing(roots, drawing)
        .expect("a placement");
    doc.insert_document(
        &item,
        &InsertOptions {
            pose: placement.then(&Transform::translation(d)),
            provenance: None,
            origin: Some(ORIGIN.to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: BTreeSet::new(),
        },
    )
}

/// The plane-keys source naming every drawing edge on `plane`.
fn whole_plane(doc: &Document, plane: Plane) -> DrawnSource {
    DrawnSource::PlaneKeys {
        plane,
        frame: None,
        objects: doc.draft_participants(plane, None),
        keys: all_keys(doc, plane),
    }
}

/// Move+copy of every drawing edge on `plane` by `t` (the app's
/// `draft_copy_edges`): one draft, the working sketch's drawing edges
/// copied through `t`.
fn move_copy(doc: &mut Document, plane: Plane, t: Transform) {
    let objects = doc.draft_participants(plane, None);
    let keys = all_keys(doc, plane);
    doc.begin_draft(plane, None, &objects, "Copy")
        .expect("open");
    let edges = doc.draft_edges_by_key(&keys);
    doc.draft_sketch_mut()
        .expect("open draft")
        .copy_edges_transformed(&edges, &t)
        .expect("copy edges");
    doc.end_draft().expect("lower");
}

/// The live free sketches lying on the horizontal plane `plane`.
fn free_sketches_on(doc: &Document, plane: Plane) -> Vec<SketchId> {
    let d = plane.signed_distance(Point3::ORIGIN);
    doc.sketch_ids()
        .into_iter()
        .filter(|&s| {
            doc.sketch_owner_object(s).is_none()
                && doc.sketch(s).is_some_and(|sk| {
                    (sk.plane().signed_distance(Point3::ORIGIN) - d).abs() < 1e-9
                        && sk.plane().normal().z > 0.5
                })
        })
        .collect()
}

// --------------------------------------------------------------- spec 1

/// Copy a free rectangle and paste it translated in its plane: the
/// document's drawing equals the one `draft_copy_edges` makes for the same
/// displacement (same edges, regions, curve identity).
#[test]
fn a_pasted_rectangle_equals_move_copy_in_plane() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.5, 0.5, 1.5, 1.25, 0.0);
    let mut expected = doc.clone();
    move_copy(&mut expected, ground(), shift(3.0, 0.5, 0.0));

    let src = whole_plane(&doc, ground());
    let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(3.0, 0.5, 0.0)).expect("paste");

    assert_eq!(listing(&doc, ground()), listing(&expected, ground()));
    assert_eq!(report.drawn.len(), 1, "one pasted plane");
    assert_eq!(report.drawn[0].detached, None);
    assert!(report.roots.is_empty());
}

// --------------------------------------------------------------- spec 2

/// Paste a rectangle onto a box's top face (coplanar): the face is split,
/// and the new sub-face push/pulls.
#[test]
fn a_rectangle_pasted_on_a_face_imprints_it() {
    let mut doc = Document::new();
    let b = build_box(&mut doc, 0.0, 0.0, 4.0, 4.0, 1.0);
    // A free rectangle at the box's top height, off the box.
    draw_rect(&mut doc, 8.0, 0.0, 9.0, 1.0, 1.0);
    let faces_before = doc.object(b).unwrap().faces().len();
    let src = DrawnSource::PlaneKeys {
        plane: plane_z(1.0),
        frame: None,
        objects: Vec::new(),
        keys: all_keys(&doc, plane_z(1.0)),
    };
    // Onto the top face, at x 1..2.
    copy_paste(&mut doc, &[], &[src], Vec3::new(-7.0, 1.0, 0.0)).expect("paste");

    let obj = doc.object(b).unwrap();
    assert_eq!(obj.faces().len(), faces_before + 1, "the face is split");
    let sub = obj
        .faces()
        .iter()
        .find(|(f, face)| {
            face.plane.normal().z > 0.5 && {
                let ring: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
                let _ = f;
                ring.len() == 4 && ring.iter().all(|q| q.x >= 1.0 - 1e-9 && q.x <= 2.0 + 1e-9)
            }
        })
        .map(|(f, _)| f)
        .expect("the pasted sub-face");
    doc.apply_object_op(
        b,
        KernelOp::PushPull {
            face: sub,
            distance: 0.5,
        },
    )
    .expect("the sub-face push/pulls");
}

// --------------------------------------------------------------- spec 3

/// Paste off any face: one new free sketch on the translated plane, with
/// one region.
#[test]
fn a_rectangle_pasted_in_space_is_a_new_free_sketch() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    let src = whole_plane(&doc, ground());
    let before: BTreeSet<SketchId> = doc.sketch_ids().into_iter().collect();
    let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(0.0, 0.0, 3.0)).expect("paste");
    let new: Vec<SketchId> = doc
        .sketch_ids()
        .into_iter()
        .filter(|s| !before.contains(s))
        .collect();
    assert_eq!(new.len(), 1, "one new sketch");
    let sk = doc.sketch(new[0]).unwrap();
    assert!((sk.plane().signed_distance(Point3::ORIGIN) + 3.0).abs() < 1e-9);
    assert_eq!(sk.regions().len(), 1);
    assert!(!sk.detached());
    assert_eq!(doc.sketch_owner_object(new[0]), None);
    assert!(
        (report.drawn[0].plane.signed_distance(Point3::ORIGIN) + 3.0).abs() < 1e-9,
        "the report names the posed plane"
    );
    assert_eq!(report.drawn[0].anchors.len(), 4);
}

// --------------------------------------------------------------- spec 4

/// A circle and a polygon keep their analytic identity through copy and
/// paste.
#[test]
fn circles_and_polygons_keep_their_identity() {
    let mut doc = Document::new();
    let n = 24usize;
    let ring = |cx: f64, cy: f64, r: f64, n: usize| -> Vec<Point3> {
        (0..=n)
            .map(|i| {
                let a = 2.0 * std::f64::consts::PI * (i as f64) / (n as f64);
                p(cx + r * trig::cos(a), cy + r * trig::sin(a), 0.0)
            })
            .collect()
    };
    let parts = doc.draft_participants(ground(), None);
    doc.draft(ground(), None, &parts, "Shapes", |w| {
        w.begin_curve_with_kind(
            CurveGeom {
                center: p(1.0, 1.0, 0.0),
                radius: 0.5,
            },
            SketchCurveKind::Circle,
        )?;
        for s in ring(1.0, 1.0, 0.5, n).windows(2) {
            w.add_segment(s[0], s[1])?;
        }
        w.end_curve();
        w.begin_curve_with_kind(
            CurveGeom {
                center: p(4.0, 1.0, 0.0),
                radius: 0.5,
            },
            SketchCurveKind::Polygon,
        )?;
        for s in ring(4.0, 1.0, 0.5, 6).windows(2) {
            w.add_segment(s[0], s[1])?;
        }
        w.end_curve();
        Ok(())
    })
    .expect("draw");
    let src = whole_plane(&doc, ground());
    copy_paste(&mut doc, &[], &[src], Vec3::new(0.0, 0.0, 2.0)).expect("paste");

    let sketches = free_sketches_on(&doc, plane_z(2.0));
    assert_eq!(sketches.len(), 1);
    let sk = doc.sketch(sketches[0]).unwrap();
    let mut found: Vec<(SketchCurveKind, Point3, f64)> = sk
        .edges()
        .values()
        .filter_map(|e| e.curve)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|c| sk.curve_analytic(c))
        .map(|a| (a.kind, a.geom.center, a.geom.radius))
        .collect();
    found.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    assert_eq!(found.len(), 2, "two analytic chains");
    assert_eq!(found[0].0, SketchCurveKind::Circle);
    assert!(found[0].1.approx_eq(p(1.0, 1.0, 2.0), 1e-9));
    assert!((found[0].2 - 0.5).abs() < 1e-12);
    assert_eq!(found[1].0, SketchCurveKind::Polygon);
    assert!(found[1].1.approx_eq(p(4.0, 1.0, 2.0), 1e-9));
}

// --------------------------------------------------------------- spec 5

/// A ring (a region with a hole) pastes as a ring, whether the copy names
/// the whole sketch or its plane's keys.
#[test]
fn a_ring_pastes_as_a_ring() {
    for whole in [true, false] {
        let mut doc = Document::new();
        let parts = doc.draft_participants(ground(), None);
        let (report, _) = doc
            .draft(ground(), None, &parts, "Ring", |w| {
                rect(w, 0.0, 0.0, 4.0, 4.0, 0.0)?;
                rect(w, 1.0, 1.0, 3.0, 3.0, 0.0)
            })
            .expect("draw");
        let s = report.sketches[0];
        let src = if whole {
            DrawnSource::Sketch(s)
        } else {
            whole_plane(&doc, ground())
        };
        copy_paste(&mut doc, &[], &[src], Vec3::new(0.0, 0.0, 2.0)).expect("paste");
        let (_, _, regions) = listing(&doc, plane_z(2.0));
        assert!(
            regions.iter().any(|&(_, holes)| holes == 1),
            "whole={whole}: a ring: {regions:?}"
        );
    }
}

// --------------------------------------------------------------- spec 6

/// A detached shape pastes as one new detached sketch and does not arrange
/// with a line it crosses.
#[test]
fn a_detached_shape_pastes_detached() {
    let mut doc = Document::new();
    let (report, _) = doc
        .draft_detached_new(ground(), None, "Detached", |w| {
            rect(w, 0.0, 0.0, 1.0, 1.0, 0.0)
        })
        .expect("draw detached");
    let detached = report.sketches[0];
    // A free line the pasted copy (at x 4..5) will cross.
    let parts = doc.draft_participants(ground(), None);
    doc.draft(ground(), None, &parts, "Line", |w| {
        w.add_segment(p(3.0, 0.5, 0.0), p(6.0, 0.5, 0.0))
            .map(|_| ())
    })
    .expect("line");
    let line_before = listing(&doc, ground());
    let islands: Vec<_> = doc.sketch(detached).unwrap().islands().keys().collect();
    let (report, _) = copy_paste(
        &mut doc,
        &[],
        &[DrawnSource::Islands(detached, islands)],
        Vec3::new(4.0, 0.0, 0.0),
    )
    .expect("paste");
    let copy = report.drawn[0].detached.expect("a new detached sketch");
    assert_ne!(copy, detached);
    let sk = doc.sketch(copy).unwrap();
    assert!(sk.detached());
    assert_eq!(sk.edges().len(), 4, "not split by the line");
    assert_eq!(sk.regions().len(), 1);
    assert_eq!(
        listing(&doc, ground()),
        line_before,
        "the line is not split"
    );
}

// --------------------------------------------------------------- spec 7

/// A mixed copy (a box and a rectangle beside it) pastes as ONE undo step:
/// undo restores the document, redo restores the paste.
#[test]
fn a_mixed_paste_is_one_undo_step() {
    let mut doc = Document::new();
    let b = build_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    draw_rect(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0);
    let src = DrawnSource::PlaneKeys {
        plane: ground(),
        frame: None,
        objects: doc.draft_participants(ground(), None),
        keys: all_keys(&doc, ground()),
    };
    let before = doc.state_hash();
    let (report, _) = copy_paste(
        &mut doc,
        &[NodeId::Object(b)],
        &[src],
        Vec3::new(0.0, 4.0, 0.0),
    )
    .expect("paste");
    assert_eq!(report.roots.len(), 1);
    assert_eq!(report.drawn.len(), 1);
    let after = doc.state_hash();
    let entries = doc.history_entries();
    assert_eq!(entries.undo.last().expect("an entry").label, "Paste");
    doc.undo().expect("undo");
    assert_eq!(doc.state_hash(), before, "one undo restores the document");
    doc.redo().expect("redo");
    assert_eq!(doc.state_hash(), after, "redo restores the paste");
}

// --------------------------------------------------------------- spec 8

/// A refusal in the drawing part (a pose that collapses a short line under
/// tolerance while the box survives it) leaves the document exactly as it
/// was, the pasted box included.
#[test]
fn a_refused_drawing_part_refuses_the_whole_paste() {
    let mut doc = Document::new();
    let b = build_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    let parts = doc.draft_participants(ground(), None);
    doc.draft(ground(), None, &parts, "Short line", |w| {
        w.add_segment(p(2.0, 0.0, 0.0), p(2.0 + 3e-9, 0.0, 0.0))
            .map(|_| ())
    })
    .expect("a short line");
    let src = whole_plane(&doc, ground());
    let item = doc
        .extract_clipboard_item_with_drawing(&[NodeId::Object(b)], &[src], ORIGIN)
        .expect("copy");
    let before = doc.state_hash();
    let undo_depth = doc.history_entries().undo.len();
    let squash = Transform::from_affine(&[
        0.25, 0.0, 0.0, 0.0, //
        0.0, 0.25, 0.0, 0.0, //
        0.0, 0.0, 0.25, 0.0,
    ]);
    let refused = doc.insert_document(
        &item,
        &InsertOptions {
            pose: squash,
            provenance: None,
            origin: Some(ORIGIN.to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: BTreeSet::new(),
        },
    );
    assert!(
        matches!(refused, Err(DocumentError::Sketch(_))),
        "refused by the drawing part: {refused:?}"
    );
    assert_eq!(doc.state_hash(), before, "untouched, nodes included");
    assert_eq!(doc.history_entries().undo.len(), undo_depth);
}

// --------------------------------------------------------------- spec 9

/// A Library insert of an item holding world sketches still skips them and
/// counts them.
#[test]
fn a_library_insert_still_skips_world_sketches() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 2.0);
    let item = doc
        .extract_clipboard_item_with_drawing(
            &[],
            &[whole_plane(&doc, ground()), whole_plane(&doc, plane_z(2.0))],
            ORIGIN,
        )
        .expect("copy");
    let sketches_before = doc.sketch_ids().len();
    let (report, _) = doc
        .insert_document(
            &item,
            &InsertOptions {
                pose: Transform::IDENTITY,
                provenance: None,
                origin: None,
                drawing: DrawingInsert::Skip,
                hidden_objects: BTreeSet::new(),
            },
        )
        .expect("insert");
    assert_eq!(report.world_sketches_skipped, 2);
    assert!(report.drawn.is_empty());
    assert_eq!(doc.sketch_ids().len(), sketches_before);
}

// -------------------------------------------------------------- spec 10

/// Paste inside a group session: the pasted drawing is the group's after
/// the close. Inside a component session, copy and paste refuse.
#[test]
fn paste_in_a_group_session_folds_in_and_a_component_session_refuses() {
    // Group session.
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    let s = draw_rect(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0);
    let item = doc
        .extract_clipboard_item_with_drawing(&[], &[DrawnSource::Sketch(s)], ORIGIN)
        .expect("copy");
    let placement = doc
        .extract_placement_with_drawing(&[], &[DrawnSource::Sketch(s)])
        .expect("placement");
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).expect("group");
    doc.open_group_session(g).expect("open");
    let (report, _) = doc
        .insert_document(
            &item,
            &InsertOptions {
                pose: placement.then(&shift(0.0, 0.0, 3.0)),
                provenance: None,
                origin: Some(ORIGIN.to_string()),
                drawing: DrawingInsert::Draw,
                hidden_objects: BTreeSet::new(),
            },
        )
        .expect("paste mid-session");
    assert_eq!(report.drawn.len(), 1);
    let pasted = free_sketches_on(&doc, plane_z(3.0));
    assert_eq!(pasted.len(), 1);
    doc.close_innermost_session().expect("close");
    assert_eq!(
        doc.sketch_owner_group(pasted[0]),
        Some(g),
        "the pasted drawing is the group's"
    );

    // Component session.
    let mut doc = Document::new();
    let a = build_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    let s = draw_rect(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0);
    let item = doc
        .extract_clipboard_item_with_drawing(&[], &[DrawnSource::Sketch(s)], ORIGIN)
        .expect("copy");
    let (_, placed, _) = doc.make_component(&[NodeId::Object(a)]).expect("component");
    doc.open_explode_session(placed).expect("open");
    assert_eq!(
        doc.extract_clipboard_item_with_drawing(&[], &[DrawnSource::Sketch(s)], ORIGIN)
            .err(),
        Some(DocumentError::ExplodeSessionScope)
    );
    let before = doc.state_hash();
    let refused = doc.insert_document(
        &item,
        &InsertOptions {
            pose: Transform::IDENTITY,
            provenance: None,
            origin: Some(ORIGIN.to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: BTreeSet::new(),
        },
    );
    assert_eq!(refused.err(), Some(DocumentError::ExplodeSessionScope));
    assert_eq!(doc.state_hash(), before);
}

// ------------------------------------------- Paste In Place, a duplicate

/// The live detached sketches of `doc`.
fn detached_sketches(doc: &Document) -> Vec<SketchId> {
    doc.sketch_ids()
        .into_iter()
        .filter(|&s| doc.sketch(s).is_some_and(|sk| sk.detached()))
        .collect()
}

/// A circle drawn through the drafting engine: one analytic curve chain of
/// `n` facets around `(cx, cy)` on the ground.
fn draw_circle(doc: &mut Document, cx: f64, cy: f64, r: f64, n: usize) {
    let parts = doc.draft_participants(ground(), None);
    doc.draft(ground(), None, &parts, "Circle", |w| {
        w.begin_curve_with_kind(
            CurveGeom {
                center: p(cx, cy, 0.0),
                radius: r,
            },
            SketchCurveKind::Circle,
        )?;
        for i in 0..n {
            let (a0, a1) = (
                std::f64::consts::TAU * (i as f64) / (n as f64),
                std::f64::consts::TAU * ((i + 1) as f64) / (n as f64),
            );
            w.add_segment(
                p(cx + r * trig::cos(a0), cy + r * trig::sin(a0), 0.0),
                p(cx + r * trig::cos(a1), cy + r * trig::sin(a1), 0.0),
            )?;
        }
        w.end_curve();
        Ok(())
    })
    .expect("draw a circle");
}

/// Paste In Place right after a copy lands exactly on the original. The
/// draw adds nothing, so it becomes a twin (duplicate-draw-twin D10): one
/// new detached sketch, ONE undo step, and undo restores the exact bytes.
#[test]
fn paste_in_place_over_the_original_adds_one_detached_sketch() {
    let mut doc = Document::new();
    let original = draw_rect(&mut doc, 0.5, 0.5, 1.5, 1.5, 0.0);
    let src = whole_plane(&doc, ground());
    let before = doc.save();
    let hash = doc.state_hash();
    let depth = doc.history_entries().undo.len();
    let keys = all_keys(&doc, ground());
    let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(0.0, 0.0, 0.0)).expect("paste");
    assert_eq!(
        doc.history_entries().undo.len(),
        depth + 1,
        "one undo step for the twin"
    );
    assert_eq!(report.drawn.len(), 1);
    let twin = report.drawn[0].detached.expect("the twin's sketch id");
    assert_ne!(twin, original);
    let sk = doc.sketch(twin).expect("twin is live");
    assert!(sk.detached(), "the twin is a separate shape");
    assert_eq!(sk.edges().len(), 4);
    assert_eq!(sk.regions().len(), 1);
    assert_eq!(detached_sketches(&doc), vec![twin]);
    assert_eq!(
        doc.sketch(original).unwrap().edges().len(),
        4,
        "the original is untouched"
    );
    // The ordinary plane's own drawing is not changed by the twin.
    let mut own: Vec<u64> = all_keys(&doc, ground());
    own.sort_unstable();
    let mut was = keys;
    was.sort_unstable();
    assert_eq!(own, was, "the plane's drawing keeps its edges");
    doc.undo().expect("undo");
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.save(), before, "undo restores the exact bytes");
    assert!(detached_sketches(&doc).is_empty());
    doc.redo().expect("redo");
    assert_eq!(detached_sketches(&doc).len(), 1, "redo reproduces the twin");
}

/// A twin is made per carried sketch: two planes of drawing pasted in place
/// over themselves make two twins, in ONE history step.
#[test]
fn a_paste_in_place_makes_one_twin_per_carried_sketch() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    draw_rect(&mut doc, 2.0, 2.0, 3.0, 3.0, 2.0);
    let srcs = [whole_plane(&doc, ground()), whole_plane(&doc, plane_z(2.0))];
    let depth = doc.history_entries().undo.len();
    let before = doc.save();
    let (report, _) = copy_paste(&mut doc, &[], &srcs, Vec3::new(0.0, 0.0, 0.0)).expect("paste");
    assert_eq!(report.drawn.len(), 2);
    let twins: Vec<SketchId> = report.drawn.iter().filter_map(|d| d.detached).collect();
    assert_eq!(twins.len(), 2, "each carried sketch has a twin");
    assert_ne!(twins[0], twins[1]);
    assert_eq!(detached_sketches(&doc).len(), 2);
    assert_eq!(
        doc.history_entries().undo.len(),
        depth + 1,
        "both twins are one step"
    );
    doc.undo().expect("undo");
    assert_eq!(doc.save(), before);
}

/// Nodes and drawing in one paste are ONE history step, twin included:
/// the box is copied as it is today and the duplicate rectangle beside it
/// becomes a twin; one undo removes both, restoring the exact bytes.
#[test]
fn a_twin_and_pasted_nodes_are_one_history_step() {
    let mut doc = Document::new();
    let b = build_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    draw_rect(&mut doc, 4.0, 0.0, 5.0, 1.0, 3.0);
    let src = whole_plane(&doc, plane_z(3.0));
    let before = doc.save();
    let depth = doc.history_entries().undo.len();
    let objects = doc.visible_object_ids().len();
    let (report, _) = copy_paste(
        &mut doc,
        &[NodeId::Object(b)],
        &[src],
        Vec3::new(0.0, 0.0, 0.0),
    )
    .expect("paste");
    assert_eq!(report.roots.len(), 1, "the box is copied as before");
    assert_eq!(doc.visible_object_ids().len(), objects + 1);
    assert!(
        report.drawn[0].detached.is_some(),
        "the duplicate rectangle is a twin"
    );
    let entries = doc.history_entries();
    assert_eq!(entries.undo.len(), depth + 1, "one step for both");
    assert_eq!(entries.undo.last().expect("an entry").label, "Paste");
    let after = doc.save();
    doc.undo().expect("undo");
    assert_eq!(doc.save(), before, "undo restores the exact bytes");
    doc.redo().expect("redo");
    assert_eq!(doc.save(), after, "redo reproduces the paste");
}

/// A circle pasted over itself keeps its analytic record on the twin: the
/// same center and radius, a Circle chain.
#[test]
fn a_twin_of_a_circle_keeps_its_analytic_record() {
    let mut doc = Document::new();
    draw_circle(&mut doc, 1.0, 1.0, 0.5, 24);
    let src = whole_plane(&doc, ground());
    let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(0.0, 0.0, 0.0)).expect("paste");
    let twin = report.drawn[0].detached.expect("a twin of the circle");
    let sk = doc.sketch(twin).unwrap();
    assert!(sk.detached());
    assert_eq!(sk.edges().len(), 24);
    let chains: Vec<_> = sk
        .edges()
        .values()
        .filter_map(|e| e.curve)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|c| sk.curve_analytic(c))
        .collect();
    assert_eq!(chains.len(), 1, "one analytic chain");
    assert_eq!(chains[0].kind, SketchCurveKind::Circle);
    assert!(chains[0].geom.center.approx_eq(p(1.0, 1.0, 0.0), 1e-9));
    assert!((chains[0].geom.radius - 0.5).abs() < 1e-12);
}

/// A carried sketch that is only partly a duplicate makes no twin: the
/// identical part merges as an ordinary draw does. Copy two rectangles A
/// (x 0..1) and B (x 3..4), paste 3 m along x: A lands exactly on B, B
/// lands on empty ground.
#[test]
fn a_partly_new_carried_sketch_makes_no_twin() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    draw_rect(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0);
    let src = whole_plane(&doc, ground());
    let depth = doc.history_entries().undo.len();
    let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(3.0, 0.0, 0.0)).expect("paste");
    assert_eq!(report.drawn.len(), 1);
    assert_eq!(report.drawn[0].detached, None, "no twin");
    assert!(detached_sketches(&doc).is_empty());
    assert_eq!(doc.history_entries().undo.len(), depth + 1);
    // Three rectangles' worth of edges: the pasted A merged into B.
    assert_eq!(all_keys(&doc, ground()).len(), 12);
}

/// A copy that names nothing is refused as an empty selection, and a stale
/// key is refused rather than dropped.
#[test]
fn empty_and_stale_copies_refuse() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    assert_eq!(
        doc.extract_clipboard_item_with_drawing(&[], &[], ORIGIN)
            .err(),
        Some(DocumentError::EmptyComponent)
    );
    let stale = DrawnSource::PlaneKeys {
        plane: ground(),
        frame: None,
        objects: Vec::new(),
        keys: vec![0xdead_beef],
    };
    assert!(
        doc.extract_clipboard_item_with_drawing(&[], &[stale], ORIGIN)
            .is_err()
    );
}

/// Paste In Place's placement covers drawing: a drawing-only copy pasted
/// at its placement lands exactly over the original.
#[test]
fn the_placement_of_a_drawing_copy_is_its_bottom_center() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 2.0, 4.0, 4.0, 6.0, 1.0);
    let src = whole_plane(&doc, plane_z(1.0));
    let placement = doc
        .extract_placement_with_drawing(&[], std::slice::from_ref(&src))
        .expect("placement");
    let a = placement.to_affine();
    assert_eq!((a[3], a[7], a[11]), (3.0, 5.0, 1.0));
    let item = doc
        .extract_clipboard_item_with_drawing(&[], &[src], ORIGIN)
        .expect("copy");
    let ids = item.sketch_ids();
    assert_eq!(ids.len(), 1);
    let sk = item.sketch(ids[0]).unwrap();
    assert!(
        sk.plane().signed_distance(Point3::ORIGIN).abs() < 1e-12,
        "re-origined to the bottom center"
    );
}

// -------------------------------------------------------------- spec 11

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// For a random free drawing and a random in-plane translation, copy
    /// then paste equals Move+copy.
    #[test]
    fn copy_paste_equals_move_copy(
        rects in prop::collection::vec((0i32..32, 0i32..32, 1i32..16, 1i32..16), 1..4),
        dx in -32i32..32,
        dy in -32i32..32,
    ) {
        let g = |v: i32| f64::from(v) / 8.0;
        let mut doc = Document::new();
        for &(x, y, w, h) in &rects {
            // A repeated rectangle currently records nothing (what a
            // duplicate draw should do is undecided, so it is not pinned
            // here); the property is about whatever did get drawn.
            try_draw_rect(&mut doc, g(x), g(y), g(x + w), g(y + h), 0.0);
        }
        let mut expected = doc.clone();
        let moved = move_copy_ok(&mut expected, ground(), shift(g(dx), g(dy), 0.0));
        let src = whole_plane(&doc, ground());
        let pasted = copy_paste(&mut doc, &[], &[src], Vec3::new(g(dx), g(dy), 0.0));
        prop_assert_eq!(moved, pasted.is_ok());
        if moved {
            prop_assert_eq!(listing(&doc, ground()), listing(&expected, ground()));
        }
    }
}

/// [`move_copy`], answering whether the copy landed.
fn move_copy_ok(doc: &mut Document, plane: Plane, t: Transform) -> bool {
    let objects = doc.draft_participants(plane, None);
    let keys = all_keys(doc, plane);
    if doc.begin_draft(plane, None, &objects, "Copy").is_err() {
        return false;
    }
    let edges = doc.draft_edges_by_key(&keys);
    let copied = doc
        .draft_sketch_mut()
        .expect("open draft")
        .copy_edges_transformed(&edges, &t);
    if copied.is_err() {
        doc.cancel_draft();
        return false;
    }
    if doc.end_draft().is_err() {
        doc.cancel_draft();
        return false;
    }
    true
}

/// Playtest pt-19: a rectangle centered on the origin, pasted with the
/// anchor snapped at its own center (zero displacement), makes a twin.
#[test]
fn a_centered_rectangle_pasted_over_itself_makes_a_twin() {
    for (x0, y0, x1, y1) in [(-1.0, -1.0, 1.0, 1.0), (-0.75, -0.5, 0.75, 0.5)] {
        let mut doc = Document::new();
        let s = draw_rect(&mut doc, x0, y0, x1, y1, 0.0);
        let edges0 = doc.sketch(s).unwrap().edges().len();
        let src = whole_plane(&doc, ground());
        let depth = doc.history_entries().undo.len();
        let (report, _) =
            copy_paste(&mut doc, &[], &[src], Vec3::new(0.0, 0.0, 0.0)).expect("paste");
        assert!(report.drawn[0].detached.is_some(), "a twin");
        assert_eq!(
            doc.sketch(s).unwrap().edges().len(),
            edges0,
            "original untouched"
        );
        assert_eq!(doc.history_entries().undo.len(), depth + 1);
    }
}

/// Playtest pt-19 root cause: a paste landing over its original by LESS than
/// `tol::MAKING` (0.01 mm) but more than the sketch's point merge
/// (`tol::POINT_MERGE`, 1 nm) is not "unchanged": the ordinary draft records
/// near-duplicate edges (sliver vertices) into the original's sketch, so no
/// twin is made. A difference under MAKING must count as the same place.
#[test]
fn a_paste_off_by_under_making_still_makes_a_twin() {
    for e in [1e-8, 1e-7, 1e-6, 5e-6] {
        let mut doc = Document::new();
        let s = draw_rect(&mut doc, -1.0, -1.0, 1.0, 1.0, 0.0);
        let src = whole_plane(&doc, ground());
        let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(e, -e, 0.0)).expect("paste");
        let sk = doc.sketch(s).unwrap();
        assert!(
            report.drawn[0].detached.is_some() && sk.edges().len() == 4,
            "offset {e:e}: twin={} original edges={} vertices={}",
            report.drawn[0].detached.is_some(),
            sk.edges().len(),
            sk.vertices().len()
        );
    }
}

// ------------------------------------------- D10a: the paste near-miss nudge

/// The vertex positions of a sketch as bit patterns, sorted.
fn vertex_bits(doc: &Document, s: SketchId) -> Vec<[u64; 3]> {
    let mut v: Vec<[u64; 3]> = doc
        .sketch(s)
        .expect("live sketch")
        .vertices()
        .values()
        .map(|v| {
            [
                v.position.x.to_bits(),
                v.position.y.to_bits(),
                v.position.z.to_bits(),
            ]
        })
        .collect();
    v.sort_unstable();
    v
}

fn bits(pt: Point3) -> [u64; 3] {
    [pt.x.to_bits(), pt.y.to_bits(), pt.z.to_bits()]
}

/// Above `tol::MAKING` (2e-5) the paste is a different place: today's
/// result stays (no nudge, no twin, the ordinary draft stacks edges).
#[test]
fn a_paste_off_by_above_making_is_not_nudged() {
    let mut doc = Document::new();
    let s = draw_rect(&mut doc, -1.0, -1.0, 1.0, 1.0, 0.0);
    let src = whole_plane(&doc, ground());
    let depth = doc.history_entries().undo.len();
    let (report, _) =
        copy_paste(&mut doc, &[], &[src], Vec3::new(2e-5, -2e-5, 0.0)).expect("paste");
    assert_eq!(report.drawn[0].detached, None, "no twin above MAKING");
    assert!(detached_sketches(&doc).is_empty());
    assert_eq!(doc.history_entries().undo.len(), depth + 1);
    assert!(
        doc.sketch(s).unwrap().edges().len() > 4,
        "the ordinary draft arranged the offset copy with the original"
    );
}

/// The nudged twin is the original's own coordinates, bit for bit, not
/// the offset ones.
#[test]
fn a_nudged_twin_is_bit_equal_to_the_original() {
    for e in [1e-8, 1e-6, 5e-6] {
        let mut doc = Document::new();
        let s = draw_rect(&mut doc, -1.0, -1.0, 1.0, 1.0, 0.0);
        let want = vertex_bits(&doc, s);
        let src = whole_plane(&doc, ground());
        let (report, _) = copy_paste(&mut doc, &[], &[src], Vec3::new(e, -e, 0.0)).expect("paste");
        let twin = report.drawn[0]
            .detached
            .unwrap_or_else(|| panic!("offset {e:e}: no twin"));
        assert_eq!(vertex_bits(&doc, twin), want, "offset {e:e}");
        assert_eq!(vertex_bits(&doc, s), want, "the original is untouched");
    }
}

/// A circle pasted 1e-6 off twins and keeps its analytic record, at the
/// original's center.
#[test]
fn a_circle_pasted_off_by_under_making_twins_with_its_analytic_record() {
    let mut doc = Document::new();
    draw_circle(&mut doc, 1.0, 1.0, 0.5, 24);
    let src = whole_plane(&doc, ground());
    let (report, _) =
        copy_paste(&mut doc, &[], &[src], Vec3::new(1e-6, -1e-6, 0.0)).expect("paste");
    let twin = report.drawn[0].detached.expect("a twin of the circle");
    let sk = doc.sketch(twin).unwrap();
    assert!(sk.detached());
    assert_eq!(sk.edges().len(), 24);
    let chains: Vec<_> = sk
        .edges()
        .values()
        .filter_map(|e| e.curve)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|c| sk.curve_analytic(c))
        .collect();
    assert_eq!(chains.len(), 1, "one analytic chain");
    assert_eq!(chains[0].kind, SketchCurveKind::Circle);
    assert!(chains[0].geom.center.approx_eq(p(1.0, 1.0, 0.0), 1e-9));
    assert!((chains[0].geom.radius - 0.5).abs() < 1e-12);
}

/// A carried sketch whose first vertex is within MAKING of an existing one
/// but whose other vertices are not (a partly new paste) is not nudged: it
/// merges as D10 says, and lands where the pose put it. Copy A (x 0..1) and
/// B (x 3..4), paste 3 + 1e-6 along x: A lands 1e-6 off B, B on empty ground.
#[test]
fn a_partly_new_paste_with_a_near_first_vertex_is_not_nudged() {
    let mut doc = Document::new();
    draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    draw_rect(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0);
    let src = whole_plane(&doc, ground());
    let (report, _) =
        copy_paste(&mut doc, &[], &[src], Vec3::new(3.0 + 1e-6, 0.0, 0.0)).expect("paste");
    assert_eq!(report.drawn[0].detached, None, "no twin");
    assert!(detached_sketches(&doc).is_empty());
    // B's copy kept the pose's x (7 + 1e-6), not shifted by -1e-6.
    let landed = doc.sketch_ids().into_iter().any(|s| {
        doc.sketch(s).is_some_and(|sk| {
            sk.vertices()
                .values()
                .any(|v| (v.position.x - (7.0 + 1e-6)).abs() < 1e-12)
        })
    });
    assert!(landed, "the new part landed where the pose put it");
}

/// One undo restores the exact bytes of a nudged paste, and redo
/// reproduces it.
#[test]
fn undo_of_a_nudged_paste_restores_the_exact_bytes() {
    let mut doc = Document::new();
    draw_rect(&mut doc, -1.0, -1.0, 1.0, 1.0, 0.0);
    let src = whole_plane(&doc, ground());
    let before = doc.save();
    let hash = doc.state_hash();
    let depth = doc.history_entries().undo.len();
    let (report, _) =
        copy_paste(&mut doc, &[], &[src], Vec3::new(1e-6, -1e-6, 0.0)).expect("paste");
    assert!(report.drawn[0].detached.is_some(), "a twin");
    assert_eq!(doc.history_entries().undo.len(), depth + 1);
    let after = doc.save();
    doc.undo().expect("undo");
    assert_eq!(doc.state_hash(), hash);
    assert_eq!(doc.save(), before, "undo restores the exact bytes");
    doc.redo().expect("redo");
    assert_eq!(doc.save(), after, "redo reproduces the paste");
}

/// A nudged twin and a pasted Object are still ONE history step.
#[test]
fn a_nudged_twin_and_a_pasted_object_are_one_history_step() {
    let mut doc = Document::new();
    let b = build_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    draw_rect(&mut doc, 4.0, 0.0, 5.0, 1.0, 3.0);
    let src = whole_plane(&doc, plane_z(3.0));
    let before = doc.save();
    let depth = doc.history_entries().undo.len();
    let objects = doc.visible_object_ids().len();
    let (report, _) = copy_paste(
        &mut doc,
        &[NodeId::Object(b)],
        &[src],
        Vec3::new(1e-6, 1e-6, 0.0),
    )
    .expect("paste");
    assert_eq!(doc.visible_object_ids().len(), objects + 1);
    assert!(report.drawn[0].detached.is_some(), "the rectangle twins");
    let entries = doc.history_entries();
    assert_eq!(entries.undo.len(), depth + 1, "one step for both");
    doc.undo().expect("undo");
    assert_eq!(doc.save(), before, "undo restores the exact bytes");
}

/// [`copy_paste`] with `extra` applied after the copy's own placement (a
/// rotation, say), then displaced by `d`.
fn copy_paste_posed(
    doc: &mut Document,
    drawing: &[DrawnSource],
    extra: &Transform,
    d: Vec3,
) -> Result<(kernel::InsertReport, kernel::DocChange), DocumentError> {
    let item = doc.extract_clipboard_item_with_drawing(&[], drawing, ORIGIN)?;
    let placement = doc
        .extract_placement_with_drawing(&[], drawing)
        .expect("a placement");
    doc.insert_document(
        &item,
        &InsertOptions {
            pose: placement.then(extra).then(&Transform::translation(d)),
            provenance: None,
            origin: Some(ORIGIN.to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: BTreeSet::new(),
        },
    )
}

/// The three frame checks below: a twin made, its vertices bit-equal to
/// the original's, the original untouched, one undo restoring the bytes.
fn assert_nudged_twin(
    doc: &mut Document,
    orig: SketchId,
    paste: impl FnOnce(&mut Document) -> kernel::InsertReport,
) {
    let want = vertex_bits(doc, orig);
    let before = doc.save();
    let depth = doc.history_entries().undo.len();
    let report = paste(doc);
    let twin = report.drawn[0].detached.expect("a twin");
    assert_eq!(vertex_bits(doc, twin), want, "bit-equal to the original");
    assert_eq!(vertex_bits(doc, orig), want, "the original is untouched");
    assert_eq!(doc.history_entries().undo.len(), depth + 1, "one step");
    doc.undo().expect("undo");
    assert_eq!(doc.save(), before, "undo restores the exact bytes");
}

/// A rotated pose: a square centered on the origin, pasted turned a
/// quarter and half turn about the vertical axis and 1e-6 off, lands on
/// its original's own vertices (the comparison is in the posed frame).
#[test]
fn a_rotated_paste_off_by_under_making_twins_bit_equal() {
    for turns in [1.0, 2.0] {
        let mut doc = Document::new();
        let s = draw_rect(&mut doc, -1.0, -1.0, 1.0, 1.0, 0.0);
        let src = whole_plane(&doc, ground());
        let rot = Transform::rotation(
            Vec3::new(0.0, 0.0, 1.0),
            turns * std::f64::consts::FRAC_PI_2,
        )
        .expect("rotation");
        assert_nudged_twin(&mut doc, s, |d| {
            copy_paste_posed(d, &[src], &rot, Vec3::new(1e-6, -1e-6, 0.0))
                .expect("paste")
                .0
        });
    }
}

/// A plane that is not the ground: a rectangle on the vertical plane
/// y = 2, pasted 1e-6 off along its own axes, twins bit-equal.
#[test]
fn a_paste_on_a_vertical_plane_twins_bit_equal() {
    let plane =
        Plane::from_point_normal(p(0.0, 2.0, 0.0), Vec3::new(0.0, 1.0, 0.0)).expect("plane");
    let mut doc = Document::new();
    let parts = doc.draft_participants(plane, None);
    let (report, _) = doc
        .draft(plane, None, &parts, "Rectangle", |w| {
            let c = [
                p(-1.0, 2.0, 1.0),
                p(1.0, 2.0, 1.0),
                p(1.0, 2.0, 3.0),
                p(-1.0, 2.0, 3.0),
            ];
            for i in 0..4 {
                w.add_segment(c[i], c[(i + 1) % 4])?;
            }
            Ok(())
        })
        .expect("draw on the wall plane");
    let s = *report.sketches.last().expect("a sketch");
    let src = whole_plane(&doc, plane);
    assert_nudged_twin(&mut doc, s, |d| {
        copy_paste(d, &[], &[src], Vec3::new(1e-6, 0.0, -1e-6))
            .expect("paste")
            .0
    });
}

/// A paste over an Object face's own outline: a rectangle imprinted on a
/// box top (drawn there, so it is the face's own edges), copied and pasted
/// 1e-6 off, twins onto the imprint's own vertices. (The solid's boundary
/// edges are not drawing edges and list no keys, so the imprint is the
/// outline a person can copy.)
#[test]
fn a_paste_over_an_object_faces_outline_twins_bit_equal() {
    let mut doc = Document::new();
    let b = build_box(&mut doc, 0.0, 0.0, 4.0, 4.0, 1.0);
    let top = plane_z(1.0);
    let parts = doc.draft_participants(top, None);
    doc.draft(top, None, &parts, "Rectangle", |w| {
        rect(w, 1.0, 1.0, 2.0, 2.0, 1.0)
    })
    .expect("imprint a rectangle on the top");
    let faces = doc.object(b).unwrap().faces().len();
    assert!(faces > 6, "the rectangle imprinted the top face");
    let src = whole_plane(&doc, top);
    let before = doc.save();
    let depth = doc.history_entries().undo.len();
    let (report, _) =
        copy_paste(&mut doc, &[], &[src], Vec3::new(1e-6, -1e-6, 0.0)).expect("paste");
    let twin = report.drawn[0].detached.expect("a twin");
    let got = vertex_bits(&doc, twin);
    let mut want: Vec<[u64; 3]> = [(1.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 2.0)]
        .iter()
        .map(|&(x, y)| bits(p(x, y, 1.0)))
        .collect();
    want.sort_unstable();
    assert_eq!(got, want, "the imprint's own corners, bit for bit");
    assert_eq!(
        doc.object(b).unwrap().faces().len(),
        faces,
        "face untouched"
    );
    assert_eq!(doc.history_entries().undo.len(), depth + 1, "one step");
    doc.undo().expect("undo");
    assert_eq!(doc.save(), before, "undo restores the exact bytes");
}

/// A detached source is never nudged: its copy lands where the pose puts
/// it, 1e-6 off an ordinary rectangle, and does not move onto it.
#[test]
fn a_detached_source_is_never_nudged() {
    // 2^-20 (about 9.5e-7): exact in binary, so the pose round trip is bit-exact.
    const DYADIC: f64 = 1.0 / 1048576.0;
    let mut doc = Document::new();
    let ordinary = draw_rect(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0);
    let (report, _) = doc
        .draft_detached_new(ground(), None, "Detached", |w| {
            rect(w, DYADIC, 0.0, 1.0 + DYADIC, 1.0, 0.0)
        })
        .expect("draw detached");
    let detached = report.sketches[0];
    let want = vertex_bits(&doc, detached);
    let islands: Vec<_> = doc.sketch(detached).unwrap().islands().keys().collect();
    let (report, _) = copy_paste(
        &mut doc,
        &[],
        &[DrawnSource::Islands(detached, islands)],
        Vec3::new(0.0, 0.0, 0.0),
    )
    .expect("paste");
    let copy = report.drawn[0].detached.expect("a new detached sketch");
    assert_ne!(copy, detached);
    assert_eq!(
        vertex_bits(&doc, copy),
        want,
        "not moved onto the ordinary one"
    );
    assert_eq!(doc.sketch(ordinary).unwrap().edges().len(), 4);
}

/// The twin's id and anchors stay usable: `drawn[0].detached` is the twin,
/// and the anchors are the original's own segments (the shifted pose), so
/// the app's `pastedDrawingRefs` finds the twin.
#[test]
fn a_nudged_twin_keeps_its_id_and_anchors_on_the_original() {
    let mut doc = Document::new();
    let s = draw_rect(&mut doc, -1.0, -1.0, 1.0, 1.0, 0.0);
    let orig = doc.sketch(s).unwrap();
    let mut want: Vec<([u64; 3], [u64; 3])> = orig
        .edges()
        .values()
        .map(|e| {
            let a = bits(orig.vertices()[e.from].position);
            let b = bits(orig.vertices()[e.to].position);
            (a.min(b), a.max(b))
        })
        .collect();
    want.sort_unstable();
    let src = whole_plane(&doc, ground());
    let (report, _) =
        copy_paste(&mut doc, &[], &[src], Vec3::new(1e-6, -1e-6, 0.0)).expect("paste");
    let d = &report.drawn[0];
    let twin = d.detached.expect("a twin");
    assert!(doc.sketch(twin).is_some_and(|sk| sk.detached()));
    let mut got: Vec<([u64; 3], [u64; 3])> = d
        .anchors
        .iter()
        .map(|&(a, b)| (bits(a).min(bits(b)), bits(a).max(bits(b))))
        .collect();
    got.sort_unstable();
    assert_eq!(got, want, "anchors are the original's segments");
}

/// The offsets measured in the running app (Paste, snapped to the Origin,
/// over a rectangle drawn by two unsnapped clicks): the original's center
/// is (+7.64e-8, -8.00e-8) from the paste point. It must twin.
#[test]
fn the_app_measured_paste_offset_still_makes_a_twin() {
    let mut doc = Document::new();
    let s = draw_rect(
        &mut doc,
        -0.9999999236040629,
        -1.000000080034246,
        1.0000000763959371,
        0.9999999199657541,
        0.0,
    );
    let want = vertex_bits(&doc, s);
    let src = whole_plane(&doc, ground());
    let (report, _) = copy_paste(
        &mut doc,
        &[],
        &[src],
        Vec3::new(-7.639593713193449e-8, 8.003424589730912e-8, 0.0),
    )
    .expect("paste");
    let twin = report.drawn[0].detached.expect("a twin");
    assert_eq!(doc.sketch(s).unwrap().edges().len(), 4);
    assert_eq!(vertex_bits(&doc, twin), want);
}
