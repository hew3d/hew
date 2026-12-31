// Test-only: the sets below are order-independent equality assertions on node /
// object id collections, not kernel output, so HashSet is fine here. Suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_types)]

//! Executable specs for [`kernel::Document`] — the document model backbone.
//!
//! These pin the behaviour the wasm-api shim depends on: many first-class
//! sketches and objects coexist; extrusion consumes exactly its region; the
//! document undo log is an identity on visible state and keeps `ObjectId`s
//! stable across undo/redo.

use kernel::trig;
use kernel::{
    Anchor, Annotation, AxesFrame, AxesFrameError, BooleanError, BooleanOp, CapturedCurve,
    Document, DocumentError, FaceId, GroupId, Guide, ImageFormat, ImportNode, ImportScene,
    KernelOp, KernelOpReport, Material, MaterialId, MaterialScope, MeshRecipe, NodeId, Object,
    ObjectId, Operand, Plane, Point3, RadialKind, Rgba8, SketchEdgeId, SketchId, SketchRegionId,
    SketchVertexId, Texture, Transform, TransformError, UvFrame, Vec3, WatertightState,
};
use proptest::prelude::*;
use std::collections::HashSet;
use std::num::NonZeroU32;

fn manifest_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
}

// ----------------------------------------------------------------- helpers

/// The ground (z = 0) plane.
fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane is well-defined")
}

/// Draw an axis-aligned rectangle into `doc`'s sketch `s`.
fn draw_rect(doc: &mut Document, s: kernel::SketchId, x0: f64, y0: f64, x1: f64, y1: f64) {
    let sk = doc.sketch_mut(s).expect("sketch is live");
    let corners = [
        (Point3::new(x0, y0, 0.0), Point3::new(x1, y0, 0.0)),
        (Point3::new(x1, y0, 0.0), Point3::new(x1, y1, 0.0)),
        (Point3::new(x1, y1, 0.0), Point3::new(x0, y1, 0.0)),
        (Point3::new(x0, y1, 0.0), Point3::new(x0, y0, 0.0)),
    ];
    for (a, b) in corners {
        sk.add_segment(a, b).expect("rectangle segment");
    }
}

/// The single region of a sketch (panics if there isn't exactly one).
fn only_region(doc: &Document, s: kernel::SketchId) -> kernel::SketchRegionId {
    let regions = doc.extrudable_regions(s).expect("sketch is live");
    assert_eq!(regions.len(), 1, "expected exactly one extrudable region");
    regions[0]
}

/// Extrude an axis-aligned box whose base rectangle sits on the plane `z =
/// z_base`, swept up by `height`. Lets tests place two boxes in *general
/// position* (no coplanar faces) for booleans.
fn extrude_box(
    doc: &mut Document,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z_base: f64,
    height: f64,
) -> kernel::ObjectId {
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z_base),
        Point3::new(1.0, 0.0, z_base),
        Point3::new(0.0, 1.0, z_base),
    ])
    .expect("offset plane is well-defined");
    let s = doc.add_sketch(plane);
    let corners = [
        (Point3::new(x0, y0, z_base), Point3::new(x1, y0, z_base)),
        (Point3::new(x1, y0, z_base), Point3::new(x1, y1, z_base)),
        (Point3::new(x1, y1, z_base), Point3::new(x0, y1, z_base)),
        (Point3::new(x0, y1, z_base), Point3::new(x0, y0, z_base)),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for (a, b) in corners {
        sk.add_segment(a, b).expect("rectangle segment");
    }
    let r = only_region(doc, s);
    doc.extrude_region(s, r, height).expect("extrude box").0
}

/// Multiset-equal polygon soup, up to vertex re-indexing and cyclic rotation —
/// the same notion of "geometrically identical" the History tests use.
fn objects_equivalent(x: &Object, y: &Object) -> bool {
    fn polygons_of(obj: &Object) -> Vec<Vec<Point3>> {
        let (points, faces) = obj.to_polygons();
        faces
            .into_iter()
            .map(|poly| poly.into_iter().map(|i| points[i]).collect())
            .collect()
    }
    fn cyclic_match(a: &[Point3], b: &[Point3]) -> bool {
        a.len() == b.len()
            && (0..a.len()).any(|shift| {
                a.iter()
                    .enumerate()
                    .all(|(i, p)| p.approx_eq(b[(i + shift) % b.len()], 1e-9))
            })
    }
    let xs = polygons_of(x);
    let mut ys = polygons_of(y);
    if xs.len() != ys.len() {
        return false;
    }
    for poly in xs {
        match ys.iter().position(|cand| cyclic_match(&poly, cand)) {
            Some(i) => {
                ys.swap_remove(i);
            }
            None => return false,
        }
    }
    true
}

// ------------------------------------------- the multi-sketch capability

/// Two independent sketches on the *same* plane each extrude into their own
/// Object — the capability the single ephemeral global sketch could not express.
#[test]
fn two_independent_coplanar_sketches_extrude_into_separate_objects() {
    let mut doc = Document::new();
    let s1 = doc.add_sketch(ground());
    let s2 = doc.add_sketch(ground());
    assert_eq!(doc.sketch_ids().len(), 2, "both sketches persist");

    draw_rect(&mut doc, s1, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s2, 5.0, 5.0, 6.0, 6.0);

    let r1 = only_region(&doc, s1);
    let r2 = only_region(&doc, s2);

    let (o1, _) = doc.extrude_region(s1, r1, 1.0).expect("extrude s1");
    let (o2, _) = doc.extrude_region(s2, r2, 2.0).expect("extrude s2");

    assert_ne!(o1, o2, "distinct objects");
    let visible = doc.visible_object_ids();
    assert_eq!(visible.len(), 2, "two independent solids coexist");
    assert_eq!(
        doc.object(o1).unwrap().watertight(),
        WatertightState::Watertight
    );
    assert_eq!(
        doc.object(o2).unwrap().watertight(),
        WatertightState::Watertight
    );
}

// ----------------------------------------------- region consumption semantics

/// Extruding a region consumes exactly that region — its scaffolding is
/// DELETED from the sketch (Model D: the outline became the solid's base
/// face) — while a sibling region of the same sketch keeps its edges and
/// stays extrudable.
#[test]
fn extrude_consumes_exactly_its_region() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    // Two side-by-side rectangles sharing no edge → two regions in one sketch.
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s, 2.0, 0.0, 3.0, 1.0);

    let regions = doc.extrudable_regions(s).expect("live");
    assert_eq!(regions.len(), 2, "two independent regions in one sketch");
    let (first, second) = (regions[0], regions[1]);

    doc.extrude_region(s, first, 1.0).expect("extrude first");

    let sk = doc.sketch(s).expect("the sketch still has live content");
    assert!(
        !sk.regions().contains_key(first),
        "the extruded region's scaffolding is gone — the region with it"
    );
    assert!(
        sk.regions().contains_key(second),
        "the sibling is untouched"
    );
    assert_eq!(sk.edges().len(), 4, "exactly the sibling's edges remain");
    assert_eq!(
        doc.extrudable_regions(s).expect("live"),
        vec![second],
        "only the sibling remains extrudable"
    );
}

// ------------------------------------------------------------- undo / redo

/// Undoing a creation hides the Object AND restores the deleted sketch
/// scaffolding in one step; redo reverses both. The `ObjectId` and
/// `SketchId` are stable across the cycle; the restored scaffolding
/// carries fresh edge/region handles (re-insertion, not a snapshot — so
/// interleaved edits survive), and callers re-query as after any
/// reshaping mutation.
#[test]
fn undo_creation_hides_object_and_restores_region() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let r = only_region(&doc, s);

    let (id, _) = doc.extrude_region(s, r, 1.0).expect("extrude");
    assert_eq!(doc.visible_object_ids(), vec![id]);
    // The whole sketch became the solid: it ceased to exist.
    assert!(doc.sketch(s).is_none(), "emptied sketch is gone");

    doc.undo().expect("undo creation");
    assert!(doc.visible_object_ids().is_empty(), "creation hidden");
    let sk = doc.sketch(s).expect("sketch restored");
    assert_eq!(sk.edges().len(), 4, "the outline is back");
    let restored = only_region(&doc, s);
    assert_eq!(
        doc.sketch(s).expect("live").region_area(restored).unwrap(),
        1.0,
        "the restored region has the outline's exact geometry"
    );

    doc.redo().expect("redo creation");
    assert_eq!(
        doc.visible_object_ids(),
        vec![id],
        "same ObjectId after redo"
    );
    assert!(doc.sketch(s).is_none(), "sketch consumed again after redo");
}

/// A full document session (two creations + a per-Object op) round-trips
/// through undo/redo: visible ids are stable and geometry is identical.
#[test]
fn undo_redo_is_identity_on_visible_state() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s, 2.0, 0.0, 3.0, 1.0);
    let regions = doc.extrudable_regions(s).expect("live");
    let (ra, rb) = (regions[0], regions[1]);

    let (a, _) = doc.extrude_region(s, ra, 1.0).expect("extrude a");
    let (b, _) = doc.extrude_region(s, rb, 1.0).expect("extrude b");

    // A per-object op on `a`: push its top face up.
    let top = top_face(doc.object(a).unwrap());
    doc.apply_object_op(
        a,
        KernelOp::PushPull {
            face: top,
            distance: 0.5,
        },
    )
    .expect("push/pull a");

    let final_a = doc.object(a).unwrap().clone();
    let final_b = doc.object(b).unwrap().clone();
    let final_ids = doc.visible_object_ids();

    // Undo everything (op, creation b, creation a), then redo everything.
    doc.undo().expect("undo op");
    doc.undo().expect("undo b");
    doc.undo().expect("undo a");
    assert!(doc.visible_object_ids().is_empty());

    doc.redo().expect("redo a");
    doc.redo().expect("redo b");
    doc.redo().expect("redo op");

    assert_eq!(doc.visible_object_ids(), final_ids, "ObjectIds stable");
    assert!(objects_equivalent(doc.object(a).unwrap(), &final_a));
    assert!(objects_equivalent(doc.object(b).unwrap(), &final_b));
}

// ------------------------------------------------------------------ booleans

/// A union consumes both operands into one visible watertight result; undo
/// restores exactly the two operands (stable ids), redo re-combines.
#[test]
fn boolean_union_consumes_operands_and_round_trips() {
    let mut doc = Document::new();
    // Two boxes overlapping in general position (offset in x/y and z so no
    // faces are coplanar — a ground-coplanar pair would be DegenerateContact).
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 0.5, 0.5, 1.5, 1.5, 0.5, 1.0);
    assert_eq!(doc.visible_object_ids().len(), 2);

    let (result, _) = doc.boolean(BooleanOp::Union, a, b).expect("union");
    assert_eq!(
        doc.visible_object_ids(),
        vec![result],
        "only the result is visible"
    );
    assert_eq!(
        doc.object(result).unwrap().watertight(),
        WatertightState::Watertight
    );
    assert!(
        doc.object(a).is_none() && doc.object(b).is_none(),
        "operands hidden"
    );

    doc.undo().expect("undo combine");
    let after = doc.visible_object_ids();
    assert_eq!(after.len(), 2, "operands restored");
    assert!(after.contains(&a) && after.contains(&b), "same ObjectIds");
    assert!(doc.object(result).is_none(), "result hidden");

    doc.redo().expect("redo combine");
    assert_eq!(doc.visible_object_ids(), vec![result]);
}

#[test]
fn boolean_with_self_is_refused() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert_eq!(
        doc.boolean(BooleanOp::Union, a, a),
        Err(DocumentError::Boolean(BooleanError::DegenerateContact))
    );
}

/// A Subtract whose cutter does not reach the target refuses as
/// `NothingRemoved`, and the refusal is a true no-op on the document: both
/// operands stay visible, no result object appears, and nothing was
/// recorded for undo. This is the "cutter drawn beside the bin"
/// case, through the node-level entry point the app calls.
#[test]
fn subtract_that_removes_nothing_leaves_the_document_untouched() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    // Disjoint: a whole unit away along x.
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    // Touching: shares the x=1 wall of `a` with no volume in common.
    let c = extrude_box(&mut doc, 1.0, 0.0, 2.0, 1.0, 0.0, 1.0);
    let before = doc.state_hash();
    let visible = doc.visible_object_ids();
    assert_eq!(visible.len(), 3);
    let undo_depth = doc.undo_depth();

    for cutter in [b, c] {
        assert_eq!(
            doc.boolean_nodes(
                BooleanOp::Subtract,
                NodeId::Object(a),
                NodeId::Object(cutter)
            )
            .map(|_| ()),
            Err(DocumentError::Boolean(BooleanError::NothingRemoved))
        );
        assert_eq!(
            doc.boolean(BooleanOp::Subtract, a, cutter).map(|_| ()),
            Err(DocumentError::Boolean(BooleanError::NothingRemoved))
        );
    }
    assert_eq!(
        doc.visible_object_ids(),
        visible,
        "both operands still visible"
    );
    assert_eq!(doc.state_hash(), before, "document untouched");
    assert_eq!(
        doc.undo_depth(),
        undo_depth,
        "a refusal records no undo entry"
    );

    // The same cutter moved INTO the target cuts, so the refusal is about
    // this placement, not about the operands.
    doc.transform_object(b, &Transform::translation(Vec3::new(-1.5, 0.0, 0.0)))
        .expect("move the cutter into the target");
    doc.boolean_nodes(BooleanOp::Subtract, NodeId::Object(a), NodeId::Object(b))
        .expect("overlapping subtract succeeds");
}

#[test]
fn boolean_with_hidden_operand_errors() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 0.5, 0.5, 1.5, 1.5, 0.5, 1.0);
    doc.undo().expect("undo b's creation → b hidden");
    assert_eq!(
        doc.boolean(BooleanOp::Union, a, b).map(|_| ()),
        Err(DocumentError::UnknownObject)
    );
}

// ------------------------------------------------------- move / rotate / scale

/// Average of an object's unique vertex positions.
fn centroid(obj: &Object) -> Point3 {
    let (pts, _) = obj.to_polygons();
    let mut acc = Vec3::ZERO;
    for p in &pts {
        acc = acc + p.to_vec();
    }
    Point3::ORIGIN + acc * (1.0 / pts.len() as f64)
}

/// Signed volume via a tetrahedron fan from the origin (hole-free objects).
fn signed_volume(obj: &Object) -> f64 {
    let (pts, faces) = obj.to_polygons();
    let mut six_v = 0.0;
    for face in faces {
        for i in 1..face.len() - 1 {
            let (a, b, c) = (pts[face[0]], pts[face[i]], pts[face[i + 1]]);
            six_v += a.to_vec().dot(b.to_vec().cross(c.to_vec()));
        }
    }
    six_v / 6.0
}

fn approx_pt(a: Point3, b: Point3) -> bool {
    a.approx_eq(b, 1e-9)
}

/// A move translates every point by the offset and round-trips through
/// undo/redo, keeping the object's handle.
#[test]
fn translate_moves_centroid_and_round_trips() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let original = doc.object(id).unwrap().clone();
    let c0 = centroid(&original);
    let offset = Vec3::new(5.0, 3.0, 2.0);

    doc.transform_object(id, &Transform::translation(offset))
        .expect("translate");
    assert!(
        approx_pt(centroid(doc.object(id).unwrap()), c0 + offset),
        "centroid moved by the offset"
    );

    doc.undo().expect("undo move");
    assert_eq!(doc.visible_object_ids(), vec![id], "same ObjectId");
    assert!(
        objects_equivalent(doc.object(id).unwrap(), &original),
        "undo restores the original geometry"
    );

    doc.redo().expect("redo move");
    assert!(approx_pt(centroid(doc.object(id).unwrap()), c0 + offset));
}

/// Rotation preserves volume and watertightness.
#[test]
fn rotate_preserves_volume() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 2.0, 1.0, 0.0, 1.0);
    let v0 = signed_volume(doc.object(id).unwrap());

    let rot = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_4).unwrap();
    doc.transform_object(id, &rot).expect("rotate");

    assert!((signed_volume(doc.object(id).unwrap()) - v0).abs() < 1e-6);
    assert_eq!(
        doc.object(id).unwrap().watertight(),
        WatertightState::Watertight
    );
}

/// Uniform scale multiplies volume by factor³.
#[test]
fn uniform_scale_scales_volume() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let v0 = signed_volume(doc.object(id).unwrap());

    doc.transform_object(id, &Transform::uniform_scale(2.0))
        .expect("scale");
    assert!((signed_volume(doc.object(id).unwrap()) - v0 * 8.0).abs() < 1e-6);
}

/// A wedge with one oblique (non-axis-aligned) face: extrude a unit box then
/// slice it by the plane `x + z = 1`, keeping the piece `x + z <= 1` (mirrors
/// `sliced_wedge` in `op_specs.rs`, built through the Document API instead of
/// bare `Object` construction). The non-uniform-scale specs below need an
/// oblique face to exercise the plane-refit inverse-transpose trap
/// (DEVELOPMENT.md §4) — an axis-aligned box's faces stay axis-aligned under
/// any diagonal scale whether or not the refit math is right, so it can't
/// catch this class of bug.
fn extrude_wedge(doc: &mut Document) -> ObjectId {
    let id = extrude_box(doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let plane = Plane::from_point_normal(Point3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0))
        .expect("slice plane is well-defined");
    let ((_above, below), _change) = doc.slice_node(id, &plane).expect("slice the cube");
    below
}

/// The trap DESIGN §4 warns about, exercised
/// through the actual API surface the UI calls: a NON-UNIFORM, anisotropic,
/// non-reflecting scale on an object with a genuinely oblique face must still
/// yield a watertight object whose plane was correctly refit. `op_specs.rs`
/// (`transform_non_uniform_scale_refits_oblique_plane_via_newell`) pins the
/// exact Newell-refit equality at the `Object` layer that
/// `transform_object`/`transform_group`/`transform_selection` all delegate
/// to (see their doc comments in `document.rs`); this spec pins the same
/// contract at the Document layer, plus the undo/redo round trip.
#[test]
fn non_uniform_scale_refits_oblique_face_through_transform_object() {
    let mut doc = Document::new();
    let id = extrude_wedge(&mut doc);
    let original = doc.object(id).unwrap().clone();

    doc.transform_object(id, &Transform::scale(Vec3::new(2.0, 0.5, 3.0)))
        .expect("non-uniform anisotropic scale");
    let scaled = doc.object(id).unwrap();
    assert_eq!(scaled.watertight(), WatertightState::Watertight);
    scaled
        .validate()
        .expect("oblique face plane stays valid under anisotropic scale");

    doc.undo().expect("undo the scale");
    assert!(
        objects_equivalent(doc.object(id).unwrap(), &original),
        "undo restores the wedge exactly"
    );
    doc.redo().expect("redo the scale");
    assert_eq!(
        doc.object(id).unwrap().watertight(),
        WatertightState::Watertight
    );
}

/// Singular transforms are refused without mutating the object; an
/// orientation-flipping (negative scale) transform is baked: the mirrored
/// solid stays valid, watertight, and outward-facing.
#[test]
fn reflection_is_baked_and_singular_transforms_are_refused() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let c0 = centroid(doc.object(id).unwrap());

    assert_eq!(
        doc.transform_object(id, &Transform::uniform_scale(0.0)),
        Err(DocumentError::Transform(TransformError::Singular))
    );
    assert!(
        approx_pt(centroid(doc.object(id).unwrap()), c0),
        "object untouched after the refused singular transform"
    );

    let vol0 = doc.object(id).unwrap().signed_volume();
    let mirror = Transform::uniform_scale(-1.0);
    doc.transform_object(id, &mirror)
        .expect("a reflection is baked, not refused");
    let obj = doc.object(id).unwrap();
    assert!(obj.validate().is_ok(), "mirrored object validates");
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    assert!(obj.signed_volume() > 0.0, "faces turned over: outward");
    assert!(
        (obj.signed_volume() - vol0).abs() < 1e-9,
        "mirroring preserves volume"
    );
    assert!(
        approx_pt(centroid(obj), mirror.apply_point(c0)),
        "positions are the mirror image"
    );
}

#[test]
fn transform_unknown_object_errors() {
    let mut doc = Document::new();
    let bogus = kernel::ObjectId::default();
    assert_eq!(
        doc.transform_object(bogus, &Transform::translation(Vec3::new(1.0, 0.0, 0.0))),
        Err(DocumentError::UnknownObject)
    );
}

// ------------------------------------------------- transform a whole sketch

/// Centroid of a sketch's vertex positions (insertion-order independent).
fn sketch_centroid(doc: &Document, s: SketchId) -> Point3 {
    let verts = doc.sketch(s).expect("sketch is live").vertices();
    let mut acc = Vec3::ZERO;
    let mut n = 0usize;
    for (_, v) in verts {
        acc = acc + v.position.to_vec();
        n += 1;
    }
    Point3::ORIGIN + acc * (1.0 / n as f64)
}

/// Transforming a free-standing sketch moves every vertex by the affine and
/// round-trips exactly through undo/redo, keeping the `SketchId` and the
/// sketch's drawn topology (region count) intact.
#[test]
fn transform_sketch_translates_and_round_trips() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 2.0, 1.0);
    let c0 = sketch_centroid(&doc, s);
    let regions0 = doc.extrudable_regions(s).unwrap().len();
    let offset = Vec3::new(5.0, 3.0, 0.0);

    let change = doc
        .transform_sketch(s, &Transform::translation(offset))
        .expect("translate sketch");
    assert_eq!(
        change.sketches_touched,
        vec![s],
        "reports the touched sketch"
    );
    assert!(
        approx_pt(sketch_centroid(&doc, s), c0 + offset),
        "every vertex moved by the offset"
    );
    assert_eq!(
        doc.extrudable_regions(s).unwrap().len(),
        regions0,
        "topology preserved — still extrudable"
    );

    doc.undo().expect("undo sketch transform");
    assert!(
        approx_pt(sketch_centroid(&doc, s), c0),
        "undo restores the original vertex positions"
    );
    assert!(
        doc.sketch_ids().contains(&s),
        "the SketchId stays valid and visible across undo"
    );

    doc.redo().expect("redo sketch transform");
    assert!(approx_pt(sketch_centroid(&doc, s), c0 + offset));
}

/// A sketch translated off the z=0 plane keeps its vertices and plane in sync,
/// so it remains a valid, extrudable sketch on its new plane.
#[test]
fn transform_sketch_remaps_plane_to_stay_coplanar() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);

    // Lift straight up: vertices move to z=4, and the plane must follow.
    doc.transform_sketch(s, &Transform::translation(Vec3::new(0.0, 0.0, 4.0)))
        .expect("lift sketch");

    let sk = doc.sketch(s).expect("sketch is live");
    let plane = sk.plane();
    for (_, v) in sk.vertices() {
        assert!(
            plane.signed_distance(v.position).abs() < 1e-9,
            "vertices stay on the remapped plane"
        );
    }
    // Still a single closed region the user can push/pull.
    assert_eq!(doc.extrudable_regions(s).unwrap().len(), 1);
}

/// Uniform scale about the origin scales the sketch's extent by the factor.
#[test]
fn transform_sketch_scales_extent() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 1.0, 1.0, 3.0, 2.0);
    let c0 = sketch_centroid(&doc, s);

    doc.transform_sketch(s, &Transform::uniform_scale(2.0))
        .expect("scale sketch");

    // Each vertex's offset from the (scaled) centroid doubled; equivalently the
    // centroid itself scaled about the origin by 2.
    assert!(approx_pt(
        sketch_centroid(&doc, s),
        Point3::ORIGIN + c0.to_vec() * 2.0
    ));
}

/// A singular transform is refused without mutating the sketch (the same
/// transactional guarantee as objects); a reflection is baked.
#[test]
fn transform_sketch_reflection_baked_and_singular_refused() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let c0 = sketch_centroid(&doc, s);

    assert_eq!(
        doc.transform_sketch(s, &Transform::uniform_scale(0.0)),
        Err(DocumentError::Transform(TransformError::Singular))
    );
    assert!(
        approx_pt(sketch_centroid(&doc, s), c0),
        "sketch untouched after the refused singular transform"
    );

    let mirror = Transform::uniform_scale(-1.0);
    doc.transform_sketch(s, &mirror)
        .expect("a reflection is baked, not refused");
    assert!(
        approx_pt(sketch_centroid(&doc, s), mirror.apply_point(c0)),
        "sketch vertices are the mirror image"
    );
    assert_eq!(
        doc.sketch(s).unwrap().regions().len(),
        1,
        "the mirrored rectangle still bounds exactly one region"
    );
}

#[test]
fn transform_unknown_sketch_errors() {
    let mut doc = Document::new();
    let bogus = SketchId::default();
    assert_eq!(
        doc.transform_sketch(bogus, &Transform::translation(Vec3::new(1.0, 0.0, 0.0))),
        Err(DocumentError::UnknownSketch)
    );
}

/// A hidden (deleted) sketch is not a transform target.
#[test]
fn transform_hidden_sketch_errors() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.delete_sketch(s).expect("delete sketch");
    assert_eq!(
        doc.transform_sketch(s, &Transform::translation(Vec3::new(1.0, 0.0, 0.0))),
        Err(DocumentError::UnknownSketch)
    );
}

// ----------------------------------------- move_sketch_vertex (Phase D slice 3)

/// The id of the vertex of sketch `s` sitting at `p` (panics if none).
fn sketch_vertex_at(doc: &Document, s: SketchId, p: Point3) -> SketchVertexId {
    let sk = doc.sketch(s).expect("sketch is live");
    sk.vertices()
        .iter()
        .find(|(_, v)| approx_pt(v.position, p))
        .map(|(id, _)| id)
        .expect("a vertex at the given position")
}

/// Dragging one sketch corner repositions just that vertex, keeps the drawn
/// topology, and round-trips exactly through undo/redo with a stable `SketchId`.
#[test]
fn move_sketch_vertex_moves_and_round_trips() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 2.0, 2.0);
    let v = sketch_vertex_at(&doc, s, Point3::new(2.0, 2.0, 0.0));
    let regions0 = doc.extrudable_regions(s).unwrap().len();

    let change = doc
        .move_sketch_vertex(s, v, Point3::new(2.5, 1.7, 0.0))
        .expect("move corner");
    assert_eq!(
        change.sketches_touched,
        vec![s],
        "reports the touched sketch"
    );
    assert!(approx_pt(
        doc.sketch(s).unwrap().vertices()[v].position,
        Point3::new(2.5, 1.7, 0.0)
    ));
    assert_eq!(
        doc.extrudable_regions(s).unwrap().len(),
        regions0,
        "topology preserved"
    );

    doc.undo().expect("undo vertex move");
    assert!(
        approx_pt(
            doc.sketch(s).unwrap().vertices()[v].position,
            Point3::new(2.0, 2.0, 0.0)
        ),
        "undo restores the original corner"
    );
    assert!(doc.sketch_ids().contains(&s), "SketchId stable across undo");

    doc.redo().expect("redo vertex move");
    assert!(approx_pt(
        doc.sketch(s).unwrap().vertices()[v].position,
        Point3::new(2.5, 1.7, 0.0)
    ));
}

/// A drag that re-topologizes the sketch (corner swept across the far side)
/// lands exactly as the same lines DRAWN there would (unified-drafting
/// decision 4): the swept edge splits the side it crosses, regions
/// re-derive, and one undo step restores the square byte-exactly.
#[test]
fn move_sketch_vertex_arranges_a_retopologizing_drag_like_a_draw() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 2.0, 2.0);
    let v = sketch_vertex_at(&doc, s, Point3::new(0.0, 0.0, 0.0));
    let before = doc.save();

    doc.move_sketch_vertex(s, v, Point3::new(3.0, 1.0, 0.0))
        .expect("a retopologizing drag arranges");

    // The same four lines drawn fresh.
    let mut drawn = Document::new();
    let d = drawn.add_sketch(ground());
    {
        let sk = drawn.sketch_mut(d).unwrap();
        for (a, b) in [
            ((3.0, 1.0), (2.0, 0.0)),
            ((2.0, 0.0), (2.0, 2.0)),
            ((2.0, 2.0), (0.0, 2.0)),
            ((0.0, 2.0), (3.0, 1.0)),
        ] {
            sk.add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    let got = doc.sketch(s).unwrap();
    let want = drawn.sketch(d).unwrap();
    assert_eq!(got.edges().len(), want.edges().len(), "drag == draw: edges");
    assert_eq!(
        got.regions().len(),
        want.regions().len(),
        "drag == draw: regions"
    );
    assert!(
        got.vertices()
            .values()
            .any(|vx| approx_pt(vx.position, Point3::new(2.0, 4.0 / 3.0, 0.0))),
        "the swept edge split the side it crossed"
    );

    let after = doc.save();
    doc.undo().expect("undo the arranging drag");
    assert_eq!(doc.save(), before, "undo restores byte-exactly");
    doc.redo().expect("redo the arranging drag");
    assert_eq!(doc.save(), after, "redo restores byte-exactly");
}

/// A vertex drag stays reversible after an extrusion of its sketch is undone
/// in between. Consuming the region deletes the doomed vertices, and undoing
/// the extrusion re-inserts them into their original slots under fresh keys,
/// so the `SketchVertexId` the drag recorded is stale by the time the drag
/// itself is undone. Undo and redo must still reverse the drag.
#[test]
fn move_sketch_vertex_undo_survives_an_undone_extrusion() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 2.0, 2.0);
    let corner = Point3::new(2.0, 2.0, 0.0);
    let dragged = Point3::new(2.5, 1.7, 0.0);
    let v = sketch_vertex_at(&doc, s, corner);
    doc.move_sketch_vertex(s, v, dragged).expect("move corner");
    let region = only_region(&doc, s);
    doc.extrude_region(s, region, 1.0).expect("extrude");

    for round in 0..2 {
        doc.undo().expect("undo extrusion");
        doc.undo()
            .expect("undo vertex move after an undone extrusion");
        sketch_vertex_at(&doc, s, corner);
        assert!(
            !doc.sketch(s)
                .unwrap()
                .vertices()
                .iter()
                .any(|(_, v)| approx_pt(v.position, dragged)),
            "round {round}: undo moved the corner back"
        );

        doc.redo().expect("redo vertex move");
        sketch_vertex_at(&doc, s, dragged);
        doc.redo().expect("redo extrusion");
    }
}

/// When the sketch no longer matches what a vertex drag recorded — nothing
/// sits where the step expects the vertex — undo refuses typed instead of
/// guessing, leaves the document untouched, and keeps the step on the stack
/// so it applies once the sketch matches again. Redo holds the same contract.
#[test]
fn move_sketch_vertex_history_refuses_typed_when_the_sketch_diverged() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 2.0, 2.0);
    let corner = Point3::new(2.0, 2.0, 0.0);
    let dragged = Point3::new(2.5, 1.7, 0.0);
    let elsewhere = Point3::new(2.2, 2.3, 0.0);
    let v = sketch_vertex_at(&doc, s, corner);
    doc.move_sketch_vertex(s, v, dragged).expect("move corner");

    // Diverge the sketch outside the undo history.
    let sk = doc.sketch_mut(s).unwrap();
    sk.move_vertex(v, elsewhere).expect("out-of-history move");
    let depth = doc.undo_depth();
    assert_eq!(doc.undo(), Err(DocumentError::InverseDiverged));
    assert_eq!(doc.undo_depth(), depth, "the refused step stays undoable");
    sketch_vertex_at(&doc, s, elsewhere);

    let sk = doc.sketch_mut(s).unwrap();
    sk.move_vertex(v, dragged)
        .expect("realign with the history");
    doc.undo().expect("undo once the sketch matches again");
    sketch_vertex_at(&doc, s, corner);

    let sk = doc.sketch_mut(s).unwrap();
    sk.move_vertex(v, elsewhere).expect("diverge again");
    assert_eq!(doc.redo(), Err(DocumentError::InverseDiverged));
    sketch_vertex_at(&doc, s, elsewhere);

    let sk = doc.sketch_mut(s).unwrap();
    sk.move_vertex(v, corner).expect("realign with the history");
    doc.redo().expect("redo once the sketch matches again");
    sketch_vertex_at(&doc, s, dragged);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// However a corner drag and an extrusion of the same sketch interleave
    /// with undo and redo, neither step ever fails, and the corner always
    /// lands exactly where each step left it.
    #[test]
    fn prop_corner_drag_round_trips_around_an_extrusion(
        w in 0.5f64..5.0,
        h in 0.5f64..5.0,
        corner in 0usize..4,
        fx in -0.3f64..0.3,
        fy in -0.3f64..0.3,
        extrude in any::<bool>(),
        rounds in 1usize..4,
    ) {
        let mut doc = Document::new();
        let s = doc.add_sketch(ground());
        draw_rect(&mut doc, s, 0.0, 0.0, w, h);
        let (cx, cy) = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)][corner];
        let side = w.min(h);
        let from = Point3::new(cx, cy, 0.0);
        let to = Point3::new(cx + fx * side, cy + fy * side, 0.0);
        prop_assume!(!approx_pt(from, to));
        let v = sketch_vertex_at(&doc, s, from);
        prop_assume!(doc.move_sketch_vertex(s, v, to).is_ok());
        if extrude {
            let region = only_region(&doc, s);
            doc.extrude_region(s, region, 1.0).expect("extrude the dragged outline");
        }

        for _ in 0..rounds {
            if extrude {
                prop_assert!(doc.undo().is_ok(), "undo extrusion");
            }
            prop_assert!(doc.undo().is_ok(), "undo corner drag");
            sketch_vertex_at(&doc, s, from);
            prop_assert!(doc.redo().is_ok(), "redo corner drag");
            sketch_vertex_at(&doc, s, to);
            if extrude {
                prop_assert!(doc.redo().is_ok(), "redo extrusion");
            }
        }
    }
}

#[test]
fn move_unknown_sketch_vertex_errors() {
    let mut doc = Document::new();
    let bogus = SketchId::default();
    assert_eq!(
        doc.move_sketch_vertex(bogus, SketchVertexId::default(), Point3::ORIGIN),
        Err(DocumentError::UnknownSketch)
    );
}

/// A hidden (deleted) sketch is not a vertex-move target.
#[test]
fn move_vertex_in_hidden_sketch_errors() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let v = sketch_vertex_at(&doc, s, Point3::new(0.0, 0.0, 0.0));
    doc.delete_sketch(s).expect("delete sketch");
    assert_eq!(
        doc.move_sketch_vertex(s, v, Point3::new(0.5, 0.5, 0.0)),
        Err(DocumentError::UnknownSketch)
    );
}

// --------------------------------------------------------------- error paths

#[test]
fn extrude_with_stale_sketch_errors() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let r = only_region(&doc, s);

    // The null handle is never returned by `add_sketch`, so it is always stale.
    let bogus = kernel::SketchId::default();
    assert_eq!(
        doc.extrude_region(bogus, r, 1.0),
        Err(kernel::DocumentError::UnknownSketch)
    );
}

#[test]
fn apply_op_on_hidden_object_errors() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let r = only_region(&doc, s);
    let (id, _) = doc.extrude_region(s, r, 1.0).expect("extrude");
    let top = top_face(doc.object(id).unwrap());

    doc.undo().expect("hide via undo");
    assert_eq!(
        doc.apply_object_op(
            id,
            KernelOp::PushPull {
                face: top,
                distance: 0.5
            }
        )
        .map(|_| ()),
        Err(kernel::DocumentError::UnknownObject)
    );
}

// ------------------------------------------------------------ merge groups

/// The set of visible top-level nodes, order-insensitive.
fn top_set(doc: &Document) -> HashSet<NodeId> {
    doc.top_level_nodes().into_iter().collect()
}

/// Grouping is non-destructive: both members stay visible, watertight, and
/// keep their handles; the group replaces them at the top level.
#[test]
fn group_is_non_destructive_and_contains_its_members() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);

    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group two objects");

    // Geometry untouched: both objects still visible and solid (unlike union).
    let visible: HashSet<_> = doc.visible_object_ids().into_iter().collect();
    assert_eq!(visible, HashSet::from([a, b]), "both members stay visible");
    assert_eq!(
        doc.object(a).unwrap().watertight(),
        WatertightState::Watertight
    );
    assert_eq!(
        doc.object(b).unwrap().watertight(),
        WatertightState::Watertight
    );

    // The group is the only top-level node and lists exactly its members.
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(g)]));
    assert_eq!(
        doc.group_members(g)
            .unwrap()
            .into_iter()
            .collect::<HashSet<_>>(),
        HashSet::from([NodeId::Object(a), NodeId::Object(b)])
    );
    assert_eq!(doc.node_parent(NodeId::Object(a)), Some(g));
    assert_eq!(doc.node_parent(NodeId::Object(b)), Some(g));
}

/// Groups nest: a group may contain another group plus an object, and
/// `leaf_objects_under` flattens the whole subtree.
#[test]
fn groups_nest_and_flatten_to_leaves() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);

    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("inner group");
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .expect("outer group nests a group and an object");

    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(outer)]));
    assert_eq!(doc.node_parent(NodeId::Group(inner)), Some(outer));
    assert_eq!(
        doc.leaf_objects_under(NodeId::Group(outer))
            .into_iter()
            .collect::<HashSet<_>>(),
        HashSet::from([a, b, c]),
        "leaves flatten the whole subtree"
    );
}

/// Transforming a group bakes into every leaf beneath it (recursively) and
/// round-trips through undo/redo with stable handles.
#[test]
fn transform_group_moves_all_leaves_and_round_trips() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let orig_a = doc.object(a).unwrap().clone();
    let orig_b = doc.object(b).unwrap().clone();
    let orig_c = doc.object(c).unwrap().clone();
    let (ca, cb, cc) = (centroid(&orig_a), centroid(&orig_b), centroid(&orig_c));

    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .unwrap();

    let offset = Vec3::new(5.0, 3.0, 2.0);
    doc.transform_group(outer, &Transform::translation(offset))
        .expect("transform the outer group");

    assert!(approx_pt(centroid(doc.object(a).unwrap()), ca + offset));
    assert!(approx_pt(centroid(doc.object(b).unwrap()), cb + offset));
    assert!(approx_pt(centroid(doc.object(c).unwrap()), cc + offset));

    doc.undo().expect("undo group transform");
    assert!(objects_equivalent(doc.object(a).unwrap(), &orig_a));
    assert!(objects_equivalent(doc.object(b).unwrap(), &orig_b));
    assert!(objects_equivalent(doc.object(c).unwrap(), &orig_c));

    doc.redo().expect("redo group transform");
    assert!(approx_pt(centroid(doc.object(a).unwrap()), ca + offset));
    assert!(approx_pt(centroid(doc.object(c).unwrap()), cc + offset));
}

/// `transform_group` bakes into every leaf exactly like `transform_object`
/// (see its doc comment: the group itself holds no pose) — an oblique-faced
/// leaf inside a group proves the group path takes the same
/// correctly-refit-plane route, not a shortcut that only happens to work for
/// axis-aligned geometry.
#[test]
fn transform_group_non_uniform_scale_refits_oblique_leaf() {
    let mut doc = Document::new();
    let wedge = extrude_wedge(&mut doc);
    let block = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(wedge), NodeId::Object(block)])
        .unwrap();

    doc.transform_group(group, &Transform::scale(Vec3::new(1.5, 2.0, 0.25)))
        .expect("non-uniform scale on a group with an oblique-faced leaf");

    let scaled_wedge = doc.object(wedge).unwrap();
    assert_eq!(scaled_wedge.watertight(), WatertightState::Watertight);
    scaled_wedge
        .validate()
        .expect("oblique leaf's plane stays valid under the group's anisotropic scale");
    assert_eq!(
        doc.object(block).unwrap().watertight(),
        WatertightState::Watertight
    );
}

// ------------------------------------------- transform a whole mixed selection

/// `transform_selection` moves a mixed selection — a bare object, a group, a
/// component instance, and a free-standing sketch — and the entire act is
/// **one** undo step: a single undo restores every target exactly, a single
/// redo re-applies.
#[test]
fn transform_selection_moves_mixed_selection_in_one_undo_step() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let d = extrude_box(&mut doc, 6.0, 0.0, 7.0, 1.0, 0.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b), NodeId::Object(c)])
        .unwrap();
    let (_comp, inst, _) = doc.make_component(&[NodeId::Object(d)]).unwrap();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 10.0, 10.0, 11.0, 11.0);

    let orig_a = doc.object(a).unwrap().clone();
    let (ca, cb, cc) = (
        centroid(doc.object(a).unwrap()),
        centroid(doc.object(b).unwrap()),
        centroid(doc.object(c).unwrap()),
    );
    let sc = sketch_centroid(&doc, s);
    let probe = Point3::new(0.3, 0.7, 0.2);

    let offset = Vec3::new(5.0, -2.0, 3.0);
    let t = Transform::translation(offset);
    let change = doc
        .transform_selection(
            &[NodeId::Object(a), NodeId::Group(g), NodeId::Instance(inst)],
            &[s],
            &t,
        )
        .expect("transform the mixed selection");

    // Every target moved: baked objects, group leaves, sketch, instance pose.
    assert!(approx_pt(centroid(doc.object(a).unwrap()), ca + offset));
    assert!(approx_pt(centroid(doc.object(b).unwrap()), cb + offset));
    assert!(approx_pt(centroid(doc.object(c).unwrap()), cc + offset));
    assert!(approx_pt(sketch_centroid(&doc, s), sc + offset));
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(t.apply_point(probe), 1e-9),
        "instance pose composed with t"
    );

    // The change reports everything it touched.
    assert_eq!(
        HashSet::from_iter(change.objects_touched.iter().copied()),
        HashSet::from([a, b, c])
    );
    assert_eq!(change.sketches_touched, vec![s]);
    assert_eq!(change.groups_touched, vec![g]);
    assert_eq!(change.instances_touched, vec![inst]);

    // ONE undo restores the whole selection.
    doc.undo().expect("undo the selection transform");
    assert!(objects_equivalent(doc.object(a).unwrap(), &orig_a));
    assert!(approx_pt(centroid(doc.object(b).unwrap()), cb));
    assert!(approx_pt(centroid(doc.object(c).unwrap()), cc));
    assert!(approx_pt(sketch_centroid(&doc, s), sc));
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(probe, 1e-9),
        "undo restores the exact prior (identity) pose"
    );
    // ONE redo re-applies it all.
    doc.redo().expect("redo the selection transform");
    assert!(approx_pt(centroid(doc.object(a).unwrap()), ca + offset));
    assert!(approx_pt(centroid(doc.object(c).unwrap()), cc + offset));
    assert!(approx_pt(sketch_centroid(&doc, s), sc + offset));
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(t.apply_point(probe), 1e-9)
    );
}

/// A node listed alongside its ancestor group transforms once, not twice.
#[test]
fn transform_selection_dedups_a_node_listed_with_its_ancestor_group() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let ca = centroid(doc.object(a).unwrap());

    let offset = Vec3::new(1.0, 2.0, 3.0);
    doc.transform_selection(
        &[NodeId::Group(g), NodeId::Object(a)],
        &[],
        &Transform::translation(offset),
    )
    .expect("group and member listed together");

    assert!(
        approx_pt(centroid(doc.object(a).unwrap()), ca + offset),
        "the doubly-listed leaf moved exactly once"
    );
}

proptest! {
    /// Property (DEVELOPMENT.md rule 3): for an arbitrary orientation-
    /// preserving similarity (scale → rotate → translate), transforming a
    /// mixed selection (bare object + group + free sketch) moves every
    /// baked centroid by exactly the map, one undo restores every target
    /// exactly, and re-listing a group member alongside its ancestor group
    /// is the identity on the outcome (dedup: one bake per leaf).
    #[test]
    fn transform_selection_round_trips_and_dedups_under_random_maps(
        dx in -10.0..10.0f64,
        dy in -10.0..10.0f64,
        dz in -10.0..10.0f64,
        angle in -3.0..3.0f64,
        scale in 0.25..4.0f64,
    ) {
        fn build(doc: &mut Document) -> (ObjectId, ObjectId, ObjectId, GroupId, SketchId) {
            let a = extrude_box(doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
            let b = extrude_box(doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
            let c = extrude_box(doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
            let (g, _) = doc
                .group_nodes(&[NodeId::Object(b), NodeId::Object(c)])
                .unwrap();
            let s = doc.add_sketch(ground());
            draw_rect(doc, s, 8.0, 8.0, 9.0, 9.0);
            (a, b, c, g, s)
        }
        let t = Transform::uniform_scale(scale)
            .then(&Transform::rotation(Vec3::new(0.0, 0.0, 1.0), angle).unwrap())
            .then(&Transform::translation(Vec3::new(dx, dy, dz)));

        let mut doc = Document::new();
        let (a, b, c, g, s) = build(&mut doc);
        let originals = [
            doc.object(a).unwrap().clone(),
            doc.object(b).unwrap().clone(),
            doc.object(c).unwrap().clone(),
        ];
        let centroids = [
            centroid(doc.object(a).unwrap()),
            centroid(doc.object(b).unwrap()),
            centroid(doc.object(c).unwrap()),
        ];
        let sc = sketch_centroid(&doc, s);

        doc.transform_selection(&[NodeId::Object(a), NodeId::Group(g)], &[s], &t)
            .expect("transform the mixed selection");

        // An affine map commutes with centroids, so each baked centroid
        // lands exactly on the mapped original.
        for (&obj, &c0) in [a, b, c].iter().zip(&centroids) {
            prop_assert!(approx_pt(centroid(doc.object(obj).unwrap()), t.apply_point(c0)));
        }
        prop_assert!(approx_pt(sketch_centroid(&doc, s), t.apply_point(sc)));

        // One undo restores every target exactly.
        doc.undo().expect("undo the selection transform");
        for (&obj, orig) in [a, b, c].iter().zip(&originals) {
            prop_assert!(objects_equivalent(doc.object(obj).unwrap(), orig));
        }
        prop_assert!(approx_pt(sketch_centroid(&doc, s), sc));

        // Dedup: listing a member with its ancestor group changes nothing.
        let mut doc2 = Document::new();
        let (a2, b2, c2, g2, s2) = build(&mut doc2);
        doc2.transform_selection(
            &[NodeId::Object(a2), NodeId::Group(g2), NodeId::Object(b2)],
            &[s2],
            &t,
        )
        .expect("transform with a doubly-listed member");
        for (&obj, &c0) in [a2, b2, c2].iter().zip(&centroids) {
            prop_assert!(approx_pt(centroid(doc2.object(obj).unwrap()), t.apply_point(c0)));
        }
    }
}

/// Empty, stale, and degenerate inputs are refused loudly, leaving the
/// document untouched (the strong guarantee).
#[test]
fn transform_selection_refuses_empty_stale_and_degenerate() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let ca = centroid(doc.object(a).unwrap());
    let t = Transform::translation(Vec3::new(1.0, 0.0, 0.0));

    assert_eq!(
        doc.transform_selection(&[], &[], &t),
        Err(DocumentError::EmptySelection)
    );
    assert_eq!(
        doc.transform_selection(&[NodeId::Object(kernel::ObjectId::default())], &[], &t),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.transform_selection(&[], &[SketchId::default()], &t),
        Err(DocumentError::UnknownSketch)
    );
    // A singular transform is refused; the object is untouched afterwards.
    assert_eq!(
        doc.transform_selection(&[NodeId::Object(a)], &[], &Transform::uniform_scale(0.0)),
        Err(DocumentError::Transform(TransformError::Singular))
    );
    assert!(
        approx_pt(centroid(doc.object(a).unwrap()), ca),
        "object untouched after the refused transform"
    );
    // A reflection of a baked selection is applied.
    let mirror = Transform::uniform_scale(-1.0);
    doc.transform_selection(&[NodeId::Object(a)], &[], &mirror)
        .expect("a reflection is baked, not refused");
    let obj = doc.object(a).unwrap();
    assert!(obj.validate().is_ok());
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    assert!(obj.signed_volume() > 0.0);
    assert!(approx_pt(centroid(obj), mirror.apply_point(ca)));
}

// ------------------------------------------------------- rescale_document

/// A point scaled by `factor` about the world origin — the test-side mirror
/// of what `rescale_document` bakes into every coordinate it touches.
fn scaled(p: Point3, factor: f64) -> Point3 {
    Point3::ORIGIN + p.to_vec() * factor
}

/// `rescale_document` scales every world Object, every free-standing sketch,
/// and every construction guide about the world origin, and composes into
/// every component instance's pose — while leaving the instance's shared
/// DEFINITION geometry untouched (SketchUp parity: an external rescale never
/// mutates a symbol's internal geometry, only the placements of it). One
/// undo step covers the whole document, and the `DocChange` names everything
/// touched.
#[test]
fn rescale_document_scales_world_geometry_sketches_and_guides_and_composes_instance_poses() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 1.0, 1.0, 2.0, 2.0, 0.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    let (inst2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();

    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 3.0, 3.0, 4.0, 4.0);
    let sc0 = sketch_centroid(&doc, s);

    let line_origin = Point3::new(2.0, 3.0, 0.0);
    let line_dir = Vec3::new(0.0, 1.0, 0.0);
    let gl = doc.add_guide_line(line_origin, line_dir).unwrap();
    let point_pos = Point3::new(1.0, 2.0, 3.0);
    let gp = doc.add_guide_point(point_pos).unwrap();

    let def_before: Vec<Object> = doc
        .def_members(comp)
        .unwrap()
        .iter()
        .map(|&o| doc.object(o).unwrap().clone())
        .collect();
    let pose1_before = doc.instance_pose(inst).unwrap();
    let pose2_before = doc.instance_pose(inst2).unwrap();
    let probe = Point3::new(0.3, 0.7, 0.2);

    let factor = 2.5;
    let change = doc.rescale_document(factor).expect("rescale");

    // Free-standing sketch geometry scaled about the origin.
    assert!(approx_pt(sketch_centroid(&doc, s), scaled(sc0, factor)));

    // Guides scaled about the origin; a positive scale never rotates or
    // flips a guide's direction.
    match doc.guide(gl).unwrap() {
        Guide::Line {
            origin, direction, ..
        } => {
            assert!(approx_pt(*origin, scaled(line_origin, factor)));
            assert!(direction.approx_eq(line_dir, 1e-12));
        }
        Guide::Point { .. } => panic!("expected a line guide"),
    }
    match doc.guide(gp).unwrap() {
        Guide::Point { position } => {
            assert!(approx_pt(*position, scaled(point_pos, factor)));
        }
        Guide::Line { .. } => panic!("expected a point guide"),
    }

    // The component DEFINITION's own geometry never changes.
    let def_after: Vec<Object> = doc
        .def_members(comp)
        .unwrap()
        .iter()
        .map(|&o| doc.object(o).unwrap().clone())
        .collect();
    assert_eq!(def_before.len(), def_after.len());
    for (before, after) in def_before.iter().zip(def_after.iter()) {
        assert!(
            objects_equivalent(before, after),
            "a rescale must never touch a component definition's geometry"
        );
    }

    // Only each instance's PLACING POSE composes with the scale.
    let world_scale = Transform::uniform_scale(factor);
    let expected1 = pose1_before.then(&world_scale);
    let expected2 = pose2_before.then(&world_scale);
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(expected1.apply_point(probe), 1e-9)
    );
    assert!(
        doc.instance_pose(inst2)
            .unwrap()
            .apply_point(probe)
            .approx_eq(expected2.apply_point(probe), 1e-9)
    );

    // The DocChange names every touched entity...
    assert!(change.sketches_touched.contains(&s));
    assert!(change.guides_touched.contains(&gl));
    assert!(change.guides_touched.contains(&gp));
    assert!(change.instances_touched.contains(&inst));
    assert!(change.instances_touched.contains(&inst2));
    // ...but never a definition member: those are not world objects.
    for &member in &doc.def_members(comp).unwrap() {
        assert!(
            !change.objects_touched.contains(&member),
            "a component definition member is not a world object"
        );
    }
}

/// Undo restores the exact pre-scale coordinates — bit for bit, not a
/// recomputed `1/factor` inverse (rule 9 posture: floating-point division is
/// not multiplication's exact inverse in general, `(p·f)/f ≠ p`). Redo then
/// reproduces the exact original post-scale coordinates, and the pair keeps
/// doing so across several undo/redo cycles without drifting.
#[test]
fn rescale_document_undo_redo_is_bit_exact_never_drifts() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let gp = doc.add_guide_point(Point3::new(0.1, 0.2, 0.3)).unwrap();

    let before_obj = doc.object(a).unwrap().to_polygons();
    let before_guide = *doc.guide(gp).unwrap();

    doc.rescale_document(0.1).expect("rescale");
    let after_obj = doc.object(a).unwrap().to_polygons();
    let after_guide = *doc.guide(gp).unwrap();

    for cycle in 0..4 {
        doc.undo().expect("undo the rescale");
        assert_eq!(
            doc.object(a).unwrap().to_polygons(),
            before_obj,
            "cycle {cycle}: undo restores the exact pre-scale vertex positions"
        );
        assert_eq!(
            *doc.guide(gp).unwrap(),
            before_guide,
            "cycle {cycle}: undo restores the exact pre-scale guide"
        );

        doc.redo().expect("redo the rescale");
        assert_eq!(
            doc.object(a).unwrap().to_polygons(),
            after_obj,
            "cycle {cycle}: redo reproduces the exact original post-scale positions"
        );
        assert_eq!(
            *doc.guide(gp).unwrap(),
            after_guide,
            "cycle {cycle}: redo reproduces the exact original post-scale guide"
        );
    }
}

/// A rescale simply skips a currently-hidden (tombstoned-undo) object — it
/// can never resurface while the rescale stays applied (reaching it again
/// means undoing back past the rescale itself first, which restores it in
/// lockstep, or redoing a creation that committing the rescale already made
/// unreachable — see the doc comment on `Document::rescale_document`). This
/// confirms the skip is benign: visible state is unaffected either way, and
/// undoing the rescale leaves the hidden object exactly as it was.
#[test]
fn rescale_document_leaves_a_hidden_object_alone() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let _b = extrude_box(&mut doc, 4.0, 4.0, 5.0, 5.0, 0.0, 1.0);
    doc.undo().expect("undo b's creation");
    assert_eq!(
        doc.visible_object_ids(),
        vec![a],
        "b is hidden (tombstoned)"
    );

    let ca0 = centroid(doc.object(a).unwrap());
    doc.rescale_document(3.0)
        .expect("rescale while b is hidden");
    assert!(approx_pt(
        centroid(doc.object(a).unwrap()),
        scaled(ca0, 3.0)
    ));
    assert_eq!(doc.visible_object_ids(), vec![a], "b stays hidden");

    doc.undo().expect("undo the rescale");
    assert!(approx_pt(centroid(doc.object(a).unwrap()), ca0));
    assert_eq!(
        doc.visible_object_ids(),
        vec![a],
        "b is still hidden after undoing the rescale"
    );
}

/// A rescale must carry the movable drawing axes' origin along with the rest
/// of the model (delta-review Finding 2): after moving the axes off the
/// world origin, everything frame-relative (the axes gizmo, frame-relative
/// drawing/inference) reads through [`Document::axes`], so a rescale that
/// scales the geometry but leaves the frame's origin fixed detaches the two.
/// Directions (`x`/`y`) are unit vectors and stay untouched. Undo restores
/// the RECORDED pre-scale origin verbatim (rule 9 posture, same as every
/// other entity this op touches), and the whole document hash — which
/// already covers `axes` via `save()` — round-trips exactly.
#[test]
fn rescale_document_scales_the_movable_axes_frame_origin_and_undo_restores_it_verbatim() {
    let mut doc = Document::new();
    let _a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_axes(
        Point3::new(10.0, 5.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    )
    .expect("valid frame");
    let axes_before = doc.axes();
    let hash_before = doc.state_hash();

    doc.rescale_document(2.0).expect("rescale");

    let axes_after = doc.axes();
    assert!(
        approx_pt(axes_after.origin, Point3::new(20.0, 10.0, 0.0)),
        "the axes frame's origin must scale in lockstep with the geometry it anchors, \
         got {:?}",
        axes_after.origin
    );
    assert_eq!(
        axes_after.x, axes_before.x,
        "x is a unit direction, untouched by a rescale"
    );
    assert_eq!(
        axes_after.y, axes_before.y,
        "y is a unit direction, untouched by a rescale"
    );

    doc.undo().expect("undo the rescale");
    assert_eq!(
        doc.axes(),
        axes_before,
        "undo restores the exact pre-scale axes frame verbatim"
    );
    assert_eq!(
        doc.state_hash(),
        hash_before,
        "undo round-trips the whole document hash (which already covers axes via save())"
    );
}

/// Non-finite, zero, and negative factors are refused typed; the document is
/// untouched by every refusal (DEVELOPMENT.md rule 4 — nothing is silently
/// clamped or repaired).
#[test]
fn rescale_document_refuses_non_finite_zero_and_negative_factors() {
    let mut doc = Document::new();
    let _a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let hash0 = doc.state_hash();

    for bad in [
        0.0,
        -1.0,
        -0.0001,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert_eq!(
            doc.rescale_document(bad),
            Err(DocumentError::InvalidRescaleFactor),
            "factor {bad} must be refused"
        );
    }
    assert_eq!(
        doc.state_hash(),
        hash0,
        "the document is untouched by every refused factor"
    );
}

// ------------------------------------------------------- movable drawing axes

/// A fresh document's axes are world identity; `set_axes` moves the frame,
/// updates the derived blue axis, and reports nothing touched (no geometry
/// moves — only the frame itself changes).
#[test]
fn set_axes_moves_the_frame_and_touches_no_geometry() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert_eq!(doc.axes(), AxesFrame::IDENTITY);

    let before = centroid(doc.object(a).unwrap());
    let origin = Point3::new(1.0, 2.0, 3.0);
    let x = Vec3::new(0.0, 1.0, 0.0);
    let y = Vec3::new(-1.0, 0.0, 0.0);
    let change = doc.set_axes(origin, x, y).expect("valid orthonormal frame");

    let frame = doc.axes();
    assert_eq!(frame.origin, origin);
    assert_eq!(frame.x, x);
    assert_eq!(frame.y, y);
    assert!((frame.z() - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12);

    assert!(change.objects_touched.is_empty());
    assert!(change.sketches_touched.is_empty());
    assert!(change.instances_touched.is_empty());
    assert!(change.guides_touched.is_empty());
    assert!(
        approx_pt(centroid(doc.object(a).unwrap()), before),
        "set_axes must not move any geometry"
    );
}

/// Non-finite, non-unit, and non-perpendicular candidates are refused typed;
/// the document (both its axes and every other bit of state) is untouched by
/// every refusal (DEVELOPMENT.md rule 4 — nothing is silently renormalized).
#[test]
fn set_axes_refuses_non_finite_and_non_orthonormal_frames() {
    let mut doc = Document::new();
    let hash0 = doc.state_hash();

    // Non-finite origin.
    assert_eq!(
        doc.set_axes(
            Point3::new(f64::NAN, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ),
        Err(DocumentError::InvalidAxesFrame(AxesFrameError::NonFinite))
    );
    // Non-finite direction.
    assert_eq!(
        doc.set_axes(
            Point3::ORIGIN,
            Vec3::new(f64::INFINITY, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ),
        Err(DocumentError::InvalidAxesFrame(AxesFrameError::NonFinite))
    );
    // Non-unit length.
    assert_eq!(
        doc.set_axes(
            Point3::ORIGIN,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ),
        Err(DocumentError::InvalidAxesFrame(
            AxesFrameError::NonOrthonormal
        ))
    );
    // Not perpendicular.
    assert_eq!(
        doc.set_axes(
            Point3::ORIGIN,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.6, 0.8, 0.0),
        ),
        Err(DocumentError::InvalidAxesFrame(
            AxesFrameError::NonOrthonormal
        ))
    );

    assert_eq!(doc.axes(), AxesFrame::IDENTITY, "axes stay at identity");
    assert_eq!(
        doc.state_hash(),
        hash0,
        "the document is untouched by every refused frame"
    );
}

/// Undo restores the exact RECORDED prior frame — bit for bit, never a
/// recomputed inverse (rule 9 posture: an `AxesFrame` is a stored value
/// swapped in and out, not a transform baked into geometry). Redo then
/// reproduces the exact committed frame, and the pair keeps doing so across
/// several undo/redo cycles without drifting.
#[test]
fn set_axes_undo_redo_is_bit_exact_never_drifts() {
    let mut doc = Document::new();
    let before = doc.axes();
    assert_eq!(before, AxesFrame::IDENTITY);

    let origin = Point3::new(3.0, -1.0, 2.0);
    let x = Vec3::new(0.0, 0.0, 1.0);
    let y = Vec3::new(0.0, 1.0, 0.0);
    doc.set_axes(origin, x, y).expect("valid frame");
    let after = doc.axes();

    for cycle in 0..4 {
        doc.undo().expect("undo the axes move");
        assert_eq!(
            doc.axes(),
            before,
            "cycle {cycle}: undo restores the exact prior frame"
        );

        doc.redo().expect("redo the axes move");
        assert_eq!(
            doc.axes(),
            after,
            "cycle {cycle}: redo reproduces the exact committed frame"
        );
    }
}

/// A second `set_axes` (e.g. the Axes tool run twice, or a "Reset Axes" back
/// to identity) is its own undo step layered on the first — undoing twice
/// walks back through both frames in reverse.
#[test]
fn set_axes_stacks_as_independent_undo_steps() {
    let mut doc = Document::new();
    let identity = doc.axes();

    doc.set_axes(
        Point3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    )
    .expect("first move");
    let first = doc.axes();

    doc.set_axes(
        Point3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
    )
    .expect("second move");
    let second = doc.axes();
    assert_ne!(first, second);

    doc.undo().expect("undo the second move");
    assert_eq!(doc.axes(), first);
    doc.undo().expect("undo the first move");
    assert_eq!(doc.axes(), identity);
}

proptest! {
    /// Property (DEVELOPMENT.md rule 3): for an arbitrary positive factor,
    /// rescaling a mixed document (object + sketch + guide + component
    /// instance) scales every baked centroid and guide position by exactly
    /// the factor, scales enclosed volume by the factor cubed, never touches
    /// the component definition, and one undo restores the exact pre-scale
    /// object bit for bit.
    #[test]
    fn rescale_document_scales_by_exactly_the_factor_and_round_trips(
        factor in 0.1..8.0f64,
    ) {
        let mut doc = Document::new();
        let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
        let (comp, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
        let s = doc.add_sketch(ground());
        draw_rect(&mut doc, s, 2.0, 2.0, 3.0, 3.0);
        let gp = doc.add_guide_point(Point3::new(1.5, 0.5, 0.0)).unwrap();

        let def_before = doc.object(*doc.def_members(comp).unwrap().first().unwrap()).unwrap().clone();
        let before_polys = doc.object(*doc.def_members(comp).unwrap().first().unwrap()).unwrap().to_polygons();
        let v0 = def_before.to_polygons().1.len(); // sanity: a real solid has faces
        prop_assert!(v0 > 0);
        let sc0 = sketch_centroid(&doc, s);
        let pose0 = doc.instance_pose(inst).unwrap();
        let probe = Point3::new(0.2, 0.4, 0.1);

        doc.rescale_document(factor).expect("rescale");

        let member = *doc.def_members(comp).unwrap().first().unwrap();
        // The definition member's OWN geometry is untouched by the rescale
        // (only the instance pose composes with it).
        prop_assert!(objects_equivalent(doc.object(member).unwrap(), &def_before));
        prop_assert!(approx_pt(sketch_centroid(&doc, s), scaled(sc0, factor)));
        match doc.guide(gp).unwrap() {
            Guide::Point { position } => {
                prop_assert!(approx_pt(*position, scaled(Point3::new(1.5, 0.5, 0.0), factor)));
            }
            Guide::Line { .. } => prop_assert!(false, "expected a point guide"),
        }
        let expected_pose = pose0.then(&Transform::uniform_scale(factor));
        prop_assert!(
            doc.instance_pose(inst).unwrap().apply_point(probe)
                .approx_eq(expected_pose.apply_point(probe), 1e-6)
        );

        doc.undo().expect("undo the rescale");
        prop_assert_eq!(doc.object(member).unwrap().to_polygons(), before_polys);
    }
}

/// Group then ungroup restores the original top-level shape; the members keep
/// their handles and geometry. Undo/redo of each step is an identity.
#[test]
fn group_then_ungroup_round_trips() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let before = top_set(&doc);
    assert_eq!(
        before,
        HashSet::from([NodeId::Object(a), NodeId::Object(b)])
    );

    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.ungroup(g).expect("ungroup");

    assert_eq!(top_set(&doc), before, "top-level shape restored");
    assert!(doc.group_ids().is_empty(), "the group is gone (hidden)");
    assert_eq!(doc.node_parent(NodeId::Object(a)), None);

    // Undo the ungroup → group is back; undo the group → flat again.
    doc.undo().expect("undo ungroup");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(g)]));
    doc.undo().expect("undo group");
    assert_eq!(top_set(&doc), before);

    // Redo both → grouped then ungrouped again.
    doc.redo().expect("redo group");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(g)]));
    doc.redo().expect("redo ungroup");
    assert_eq!(top_set(&doc), before);
}

/// Ungroup returns members to the *group's own parent*, not the top level,
/// when the group is nested.
#[test]
fn ungroup_returns_members_to_the_groups_parent() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .unwrap();

    doc.ungroup(inner).expect("ungroup the inner group");

    // a and b now sit directly under `outer`, alongside c.
    assert_eq!(doc.node_parent(NodeId::Object(a)), Some(outer));
    assert_eq!(doc.node_parent(NodeId::Object(b)), Some(outer));
    assert_eq!(
        doc.group_members(outer)
            .unwrap()
            .into_iter()
            .collect::<HashSet<_>>(),
        HashSet::from([NodeId::Object(a), NodeId::Object(b), NodeId::Object(c)])
    );
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(outer)]));
}

/// Grouping refuses degenerate selections without mutating the document.
#[test]
fn group_refuses_bad_selections() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);

    assert_eq!(
        doc.group_nodes(&[]).map(|_| ()),
        Err(DocumentError::EmptyGroup)
    );
    assert_eq!(
        doc.group_nodes(&[NodeId::Object(a), NodeId::Object(a)])
            .map(|_| ()),
        Err(DocumentError::DuplicateMember)
    );

    // Group a and b; now they are siblings under a group, so grouping a with
    // the still-top-level c mixes parents.
    let (_, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    assert_eq!(
        doc.group_nodes(&[NodeId::Object(a), NodeId::Object(c)])
            .map(|_| ()),
        Err(DocumentError::MixedParents)
    );

    // A stale object handle is refused as unknown.
    let bogus = kernel::ObjectId::default();
    assert_eq!(
        doc.group_nodes(&[NodeId::Object(bogus)]).map(|_| ()),
        Err(DocumentError::UnknownObject)
    );
}

/// A single-member group is allowed (a degenerate but valid container).
#[test]
fn single_member_group_is_allowed() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).expect("group of one");
    assert_eq!(doc.group_members(g).unwrap(), vec![NodeId::Object(a)]);
}

/// Ungrouping an unknown/hidden group is refused.
#[test]
fn ungroup_unknown_group_errors() {
    let mut doc = Document::new();
    assert_eq!(
        doc.ungroup(GroupId::default()),
        Err(DocumentError::UnknownGroup)
    );
}

/// Transforming an unknown group is refused without mutation.
#[test]
fn transform_unknown_group_errors() {
    let mut doc = Document::new();
    assert_eq!(
        doc.transform_group(
            GroupId::default(),
            &Transform::translation(Vec3::new(1.0, 0.0, 0.0))
        ),
        Err(DocumentError::UnknownGroup)
    );
}

// --------------------------------------------------------- whole-node delete

/// Deleting an object hides it (it disappears from `top_level_nodes`); undo
/// restores the identical top-level tree (same ids, same order); redo removes
/// it again.
#[test]
fn delete_object_removes_then_undo_restores_top_level_order() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let before = doc.top_level_nodes();
    assert_eq!(before, vec![NodeId::Object(a), NodeId::Object(b)]);

    let change = doc.delete_node(NodeId::Object(a)).expect("delete a");
    assert_eq!(doc.top_level_nodes(), vec![NodeId::Object(b)]);
    assert!(change.objects_touched.contains(&a));

    doc.undo().expect("undo delete");
    assert_eq!(
        doc.top_level_nodes(),
        before,
        "undo restores the identical top-level tree"
    );

    doc.redo().expect("redo delete");
    assert_eq!(doc.top_level_nodes(), vec![NodeId::Object(b)]);
}

/// Deleting a group hides the group and every leaf object beneath it in one
/// undoable step; undo restores the whole subtree (group + members, same
/// parent/child relationships).
#[test]
fn delete_group_hides_whole_subtree_and_undo_restores_it() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let before = top_set(&doc);
    assert_eq!(before, HashSet::from([NodeId::Group(g), NodeId::Object(c)]));

    let change = doc.delete_node(NodeId::Group(g)).expect("delete group");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Object(c)]));
    assert!(doc.group_ids().is_empty(), "the group is hidden");
    assert!(
        change.objects_touched.contains(&a) && change.objects_touched.contains(&b),
        "deleting a group touches its leaf objects too"
    );
    assert!(change.groups_touched.contains(&g));

    doc.undo().expect("undo delete group");
    assert_eq!(top_set(&doc), before, "the whole subtree reappears");
    assert_eq!(doc.node_parent(NodeId::Object(a)), Some(g));
    assert_eq!(doc.node_parent(NodeId::Object(b)), Some(g));
    assert_eq!(
        doc.group_members(g)
            .unwrap()
            .into_iter()
            .collect::<HashSet<_>>(),
        HashSet::from([NodeId::Object(a), NodeId::Object(b)]),
        "member order/membership is restored exactly"
    );

    doc.redo().expect("redo delete group");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Object(c)]));
    assert!(doc.group_ids().is_empty());
}

/// Deleting a component instance hides only that instance; its definition and
/// sibling instances are completely untouched. Undo restores it.
#[test]
fn delete_instance_leaves_definition_and_siblings_untouched() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, i1, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();

    let change = doc.delete_node(NodeId::Instance(i1)).expect("delete i1");
    assert_eq!(
        doc.instance_ids().into_iter().collect::<HashSet<_>>(),
        HashSet::from([i2]),
        "only i1 is hidden"
    );
    assert!(
        doc.component_ids().contains(&comp),
        "the shared definition survives"
    );
    assert_eq!(
        doc.instance_def(i2),
        Some(comp),
        "the sibling instance is untouched"
    );
    assert!(change.instances_touched.contains(&i1));
    assert!(
        !change.components_touched.contains(&comp),
        "deleting an instance must not touch the shared ComponentDef"
    );

    doc.undo().expect("undo delete instance");
    assert_eq!(
        doc.instance_ids().into_iter().collect::<HashSet<_>>(),
        HashSet::from([i1, i2]),
        "both instances are back"
    );
    assert_eq!(doc.instance_def(i1), Some(comp));
}

/// delete → undo round-trips to a byte-identical document (undo history is not
/// persisted, so `save()` before the delete must equal `save()` after
/// delete-then-undo).
#[test]
fn delete_then_undo_round_trips_to_byte_identical_save() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let before = doc.save();

    doc.delete_node(NodeId::Object(a)).expect("delete a");
    doc.undo().expect("undo delete");

    assert_eq!(
        doc.save(),
        before,
        "delete-then-undo must be byte-identical to the pre-delete document"
    );
}

/// Deleting an unknown/stale/hidden node is refused without mutating the
/// document (the strong guarantee); a deleted node cannot be deleted again.
#[test]
fn delete_unknown_or_already_deleted_node_errors() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);

    assert_eq!(
        doc.delete_node(NodeId::Object(ObjectId::default())),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.delete_node(NodeId::Group(GroupId::default())),
        Err(DocumentError::UnknownGroup)
    );

    doc.delete_node(NodeId::Object(a)).expect("delete a");
    assert_eq!(
        doc.delete_node(NodeId::Object(a)),
        Err(DocumentError::UnknownObject),
        "deleting an already-hidden node is refused, not a no-op success"
    );
}

/// `delete_selection` batches N `delete_node`s into ONE undo step (the Cut/
/// Delete-key fix): a single `undo()` restores every one of the deleted
/// nodes, not just the last, and the compound is labeled with the count.
#[test]
fn delete_selection_batches_multiple_nodes_into_one_undo_step() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let before = top_set(&doc);

    let change = doc
        .delete_selection(&[NodeId::Object(a), NodeId::Object(b)], &[], &[])
        .expect("delete a and b");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Object(c)]));
    assert!(change.objects_touched.contains(&a) && change.objects_touched.contains(&b));
    assert_eq!(
        doc.peek_undo_meta().map(|m| m.label.as_str()),
        Some("Delete 2 items"),
        "the compound is labeled with the count for a multi-node batch"
    );

    // ONE undo step restores BOTH nodes.
    doc.undo().expect("undo delete_selection");
    assert_eq!(
        top_set(&doc),
        before,
        "one undo restores every deleted node"
    );

    doc.redo().expect("redo delete_selection");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Object(c)]));
}

/// A single-node `delete_selection` labels the compound with the node's own
/// name (falling back to a generic label when it has none) — the same
/// batching path Cut/Delete now always use, singular selection included.
#[test]
fn delete_selection_labels_a_single_node_by_name_or_falls_back() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(a), Some("Roof".to_string()))
        .expect("name the object");

    doc.delete_selection(&[NodeId::Object(a)], &[], &[])
        .expect("delete the named object");
    assert_eq!(
        doc.peek_undo_meta().map(|m| m.label.as_str()),
        Some("Delete 'Roof'"),
        "a single named node names the compound after it"
    );
    doc.undo().expect("undo");

    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    doc.delete_selection(&[NodeId::Object(b)], &[], &[])
        .expect("delete the unnamed object");
    assert_eq!(
        doc.peek_undo_meta().map(|m| m.label.as_str()),
        Some("Delete 1 item"),
        "an unnamed single node falls back to the generic singular label"
    );
}

/// A stale handle anywhere in the batch aborts the WHOLE `delete_selection`
/// call — the same all-or-nothing posture as `tag_many` — leaving the
/// document byte-identical to before the call, not partially deleted.
/// A selection may list a group AND one of its members (an additive
/// Outliner click, a marquee across both): once the group is deleted its
/// member is tombstoned with it, so the batch skips it instead of refusing
/// the whole delete — one entry, and one undo restores everything.
#[test]
fn delete_selection_skips_a_member_its_own_batch_already_removed() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let depth = doc.undo_depth();
    doc.delete_selection(&[NodeId::Group(g), NodeId::Object(a)], &[], &[])
        .expect("group first, then its already-gone member");
    assert_eq!(doc.undo_depth(), depth + 1, "one entry");
    assert!(top_set(&doc).is_empty());
    doc.undo().expect("undo");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(g)]));
    assert!(doc.visible_object_ids().contains(&a));
    // Member listed FIRST: it is deleted on its own, then the group.
    doc.delete_selection(&[NodeId::Object(a), NodeId::Group(g)], &[], &[])
        .expect("member first, then the group");
    assert!(top_set(&doc).is_empty());
    doc.undo().expect("undo again");
    assert!(doc.visible_object_ids().contains(&a));
}

#[test]
fn delete_selection_aborts_the_whole_batch_on_a_stale_node() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let before = doc.save();

    let stale = NodeId::Object(ObjectId::default());
    assert_eq!(
        doc.delete_selection(&[NodeId::Object(a), stale], &[], &[]),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.save(),
        before,
        "a refused batch leaves the document byte-identical to before the call"
    );
}

/// A selection mixing nodes, guides, and annotations deletes as ONE undo
/// step: one undo brings every item back, an annotation anchored to a
/// deleted node comes back attached, and one redo deletes them all again.
#[test]
fn delete_selection_takes_guides_and_annotations_in_the_same_step() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let line = doc
        .add_guide_line(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let point = doc.add_guide_point(Point3::new(0.0, 5.0, 0.0)).unwrap();
    let kept_guide = doc.add_guide_point(Point3::new(9.0, 9.0, 0.0)).unwrap();
    let on_a = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(a)), Point3::ORIGIN),
            Vec3::ZERO,
            "on a".to_string(),
        )
        .unwrap();
    let on_b = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(b)), Point3::new(2.0, 0.0, 0.0)),
            Vec3::ZERO,
            "on b".to_string(),
        )
        .unwrap();
    let depth = doc.undo_depth();
    let before = doc.state_hash();

    let change = doc
        .delete_selection(&[NodeId::Object(a)], &[line, point], &[on_a])
        .expect("mixed delete");
    let after = doc.state_hash();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert_eq!(
        doc.peek_undo_meta().map(|m| m.label.as_str()),
        Some("Delete 4 items"),
        "the count takes in guides and annotations"
    );
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Object(b)]));
    assert_eq!(doc.guide_ids(), vec![kept_guide]);
    assert_eq!(doc.annotation_ids(), vec![on_b]);
    assert!(change.objects_touched.contains(&a));
    assert!(change.guides_touched.contains(&line) && change.guides_touched.contains(&point));

    doc.undo().expect("undo");
    assert_eq!(doc.state_hash(), before, "one undo restores everything");
    assert_eq!(
        top_set(&doc),
        HashSet::from([NodeId::Object(a), NodeId::Object(b)])
    );
    assert_eq!(
        doc.guide_ids().into_iter().collect::<HashSet<_>>(),
        HashSet::from([line, point, kept_guide])
    );
    assert_eq!(
        doc.annotation_ids().into_iter().collect::<HashSet<_>>(),
        HashSet::from([on_a, on_b])
    );
    assert_eq!(
        doc.annotation_detached(on_a),
        Some(false),
        "the annotation comes back attached to its restored node"
    );

    doc.redo().expect("redo");
    assert_eq!(doc.state_hash(), after, "one redo deletes everything again");
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Object(b)]));
    assert_eq!(doc.guide_ids(), vec![kept_guide]);
    assert_eq!(doc.annotation_ids(), vec![on_b]);
}

/// Deleting an annotation's anchor node without the annotation leaves it
/// detached, and one undo reattaches it: the step carries the detach.
#[test]
fn delete_selection_detaches_an_annotation_it_leaves_behind() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let guide = doc.add_guide_point(Point3::new(0.0, 5.0, 0.0)).unwrap();
    let on_a = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(a)), Point3::ORIGIN),
            Vec3::ZERO,
            "on a".to_string(),
        )
        .unwrap();

    doc.delete_selection(&[NodeId::Object(a)], &[guide], &[])
        .expect("delete");
    assert_eq!(doc.annotation_detached(on_a), Some(true));
    assert!(doc.guide_ids().is_empty());
    doc.undo().expect("undo");
    assert_eq!(doc.annotation_detached(on_a), Some(false));
    assert_eq!(doc.guide_ids(), vec![guide]);
}

/// A lone guide or annotation names the step by its kind, as its own
/// delete does; several items of any kinds are labeled by their count.
#[test]
fn delete_selection_labels_guide_and_annotation_selections() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let g1 = doc.add_guide_point(Point3::ORIGIN).unwrap();
    let g2 = doc.add_guide_point(Point3::new(1.0, 0.0, 0.0)).unwrap();
    let g3 = doc.add_guide_point(Point3::new(2.0, 0.0, 0.0)).unwrap();
    let note = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "n".to_string(),
        )
        .unwrap();
    let dim = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), Point3::new(0.0, 0.0, 0.0)),
            point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.0, 0.0)),
            Vec3::new(0.0, -0.5, 0.0),
            xy_plane(),
            None,
        )
        .unwrap();
    let label = |doc: &Document| doc.peek_undo_meta().map(|m| m.label.clone());

    doc.delete_selection(&[], &[g1], &[]).expect("one guide");
    assert_eq!(label(&doc).as_deref(), Some("Delete guide"));
    doc.delete_selection(&[], &[g2, g3], &[])
        .expect("two guides");
    assert_eq!(label(&doc).as_deref(), Some("Delete 2 items"));
    assert!(doc.guide_ids().is_empty());
    doc.delete_selection(&[], &[], &[note]).expect("one text");
    assert_eq!(label(&doc).as_deref(), Some("Delete text"));
    doc.delete_selection(&[], &[], &[dim])
        .expect("one dimension");
    assert_eq!(label(&doc).as_deref(), Some("Delete dimension"));
    assert!(doc.annotation_ids().is_empty());

    doc.undo().expect("undo the dimension");
    doc.undo().expect("undo the text");
    doc.undo().expect("undo the two guides");
    doc.delete_selection(&[NodeId::Object(obj)], &[g2], &[note])
        .expect("a node, a guide and an annotation");
    assert_eq!(label(&doc).as_deref(), Some("Delete 3 items"));
}

/// A guide or annotation listed twice is deleted once, as a node listed
/// twice is: the second listing was live when the batch began, so it is
/// skipped rather than refused.
#[test]
fn delete_selection_skips_a_guide_or_annotation_listed_twice() {
    let mut doc = Document::new();
    let g = doc.add_guide_point(Point3::ORIGIN).unwrap();
    let note = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "n".to_string(),
        )
        .unwrap();
    let depth = doc.undo_depth();

    doc.delete_selection(&[], &[g, g], &[note, note])
        .expect("duplicates are skipped");
    assert_eq!(doc.undo_depth(), depth + 1);
    // Two distinct items, however often each is listed.
    assert_eq!(
        doc.peek_undo_meta().map(|m| m.label.clone()).as_deref(),
        Some("Delete 2 items")
    );
    assert!(doc.guide_ids().is_empty());
    assert!(doc.annotation_ids().is_empty());
    doc.undo().expect("undo");
    assert_eq!(doc.guide_ids(), vec![g]);
    assert_eq!(doc.annotation_ids(), vec![note]);
}

/// A guide or annotation that is stale or already deleted refuses the
/// whole batch typed, wherever it sits in its list and whatever else the
/// batch holds: the document is byte-identical afterwards and no undo
/// entry is added.
#[test]
fn delete_selection_aborts_the_whole_batch_on_a_stale_guide_or_annotation() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let live_guide = doc.add_guide_point(Point3::ORIGIN).unwrap();
    let gone_guide = doc.add_guide_point(Point3::new(1.0, 0.0, 0.0)).unwrap();
    doc.delete_guide(gone_guide).unwrap();
    let note = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "n".to_string(),
        )
        .unwrap();
    let gone_note = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "x".to_string(),
        )
        .unwrap();
    doc.delete_annotation(gone_note).unwrap();
    let before = doc.save();
    let depth = doc.undo_depth();
    let stale_guide: kernel::GuideId = Default::default();
    let stale_note: kernel::AnnotationId = Default::default();

    let refusals = [
        (
            doc.delete_selection(&[NodeId::Object(a)], &[live_guide, gone_guide], &[note]),
            DocumentError::UnknownGuide,
        ),
        (
            doc.delete_selection(&[NodeId::Object(a)], &[stale_guide, live_guide], &[]),
            DocumentError::UnknownGuide,
        ),
        (
            doc.delete_selection(&[NodeId::Object(a)], &[live_guide], &[note, gone_note]),
            DocumentError::UnknownAnnotation,
        ),
        (
            doc.delete_selection(&[], &[], &[stale_note]),
            DocumentError::UnknownAnnotation,
        ),
        (
            doc.delete_selection(
                &[NodeId::Object(a), NodeId::Object(ObjectId::default())],
                &[live_guide],
                &[note],
            ),
            DocumentError::UnknownObject,
        ),
    ];
    for (i, (got, want)) in refusals.into_iter().enumerate() {
        assert_eq!(got, Err(want), "refusal {i}");
    }
    assert_eq!(
        doc.save(),
        before,
        "a refused batch leaves the document byte-identical to before the call"
    );
    assert_eq!(doc.undo_depth(), depth, "no undo entry for a refused batch");
    assert_eq!(doc.guide_ids(), vec![live_guide]);
    assert_eq!(doc.annotation_ids(), vec![note]);
}

/// Nothing listed is a no-op: no undo entry, nothing changed.
#[test]
fn delete_selection_of_nothing_adds_no_undo_entry() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.add_guide_point(Point3::ORIGIN).unwrap();
    let depth = doc.undo_depth();
    let before = doc.state_hash();
    let change = doc.delete_selection(&[], &[], &[]).expect("empty");
    assert_eq!(change, kernel::DocChange::default());
    assert_eq!(doc.undo_depth(), depth);
    assert_eq!(doc.state_hash(), before);
}

/// A random mixed selection, picked from what is live (and maybe salted
/// with one handle the document no longer holds).
#[derive(Debug, Clone)]
struct MixedPick {
    nodes: Vec<usize>,
    guides: Vec<usize>,
    annotations: Vec<usize>,
    /// 0: no stale handle; 1: a deleted node; 2: a deleted guide; 3: a
    /// deleted annotation.
    stale: u8,
    /// Where in its list the stale handle goes.
    stale_at: usize,
}

fn arb_mixed_pick() -> impl Strategy<Value = MixedPick> {
    (
        proptest::collection::vec(0usize..6, 0..5),
        proptest::collection::vec(0usize..6, 0..5),
        proptest::collection::vec(0usize..6, 0..5),
        prop_oneof![3 => Just(0u8), 1 => 1u8..4],
        any::<usize>(),
    )
        .prop_map(|(nodes, guides, annotations, stale, stale_at)| MixedPick {
            nodes,
            guides,
            annotations,
            stale,
            stale_at,
        })
}

fn insert_at<T>(v: &mut Vec<T>, at: usize, item: T) {
    let i = at % (v.len() + 1);
    v.insert(i, item);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Over random mixes of boxes (some grouped), guides, and annotations
    /// (some anchored to the boxes, some free), `delete_selection` either
    /// deletes exactly what it was given as ONE undo step, which undo then
    /// redo reproduce bit for bit, or — when the batch holds a stale
    /// handle — refuses typed with the document and its history untouched.
    #[test]
    fn delete_selection_of_a_mixed_selection_is_one_exact_step(pick in arb_mixed_pick()) {
        let mut doc = Document::new();
        let boxes: Vec<ObjectId> = (0..4)
            .map(|i| {
                let x = 2.0 * i as f64;
                extrude_box(&mut doc, x, 0.0, x + 1.0, 1.0, 0.0, 1.0)
            })
            .collect();
        let (group, _) = doc
            .group_nodes(&[NodeId::Object(boxes[2]), NodeId::Object(boxes[3])])
            .expect("group");
        let mut guides = Vec::new();
        for i in 0..4 {
            let y = 3.0 + i as f64;
            guides.push(if i % 2 == 0 {
                doc.add_guide_point(Point3::new(0.0, y, 0.0)).unwrap()
            } else {
                doc.add_guide_line(Point3::new(0.0, y, 0.0), Vec3::new(1.0, 0.0, 0.0))
                    .unwrap()
            });
        }
        let mut annotations = Vec::new();
        for (i, anchor) in [Some(0usize), Some(2), None, Some(1)].into_iter().enumerate() {
            let node = anchor.map(|k| NodeId::Object(boxes[k]));
            let at = anchor.map_or(Point3::new(0.0, -2.0, 0.0), |k| {
                Point3::new(2.0 * k as f64, 0.0, 0.0)
            });
            annotations.push(
                doc.add_leader_text(point_anchor(node, at), Vec3::ZERO, format!("n{i}"))
                    .unwrap(),
            );
        }
        // One of each kind, deleted: stale handles to salt a batch with.
        let gone_box = extrude_box(&mut doc, 20.0, 0.0, 21.0, 1.0, 0.0, 1.0);
        doc.delete_node(NodeId::Object(gone_box)).unwrap();
        let gone_guide = doc.add_guide_point(Point3::new(9.0, 9.0, 9.0)).unwrap();
        doc.delete_guide(gone_guide).unwrap();
        let gone_note = doc
            .add_leader_text(point_anchor(None, Point3::ORIGIN), Vec3::ZERO, "x".into())
            .unwrap();
        doc.delete_annotation(gone_note).unwrap();

        let all_nodes = [
            NodeId::Object(boxes[0]),
            NodeId::Object(boxes[1]),
            NodeId::Group(group),
            NodeId::Object(boxes[2]),
            NodeId::Object(boxes[3]),
            NodeId::Object(boxes[0]),
        ];
        let mut nodes: Vec<NodeId> = pick.nodes.iter().map(|&i| all_nodes[i]).collect();
        let mut sel_guides: Vec<_> = pick.guides.iter().map(|&i| guides[i % 4]).collect();
        let mut sel_notes: Vec<_> =
            pick.annotations.iter().map(|&i| annotations[i % 4]).collect();
        let want_err = match pick.stale {
            1 => {
                insert_at(&mut nodes, pick.stale_at, NodeId::Object(gone_box));
                Some(DocumentError::UnknownObject)
            }
            2 => {
                insert_at(&mut sel_guides, pick.stale_at, gone_guide);
                Some(DocumentError::UnknownGuide)
            }
            3 => {
                insert_at(&mut sel_notes, pick.stale_at, gone_note);
                Some(DocumentError::UnknownAnnotation)
            }
            _ => None,
        };

        let before = doc.state_hash();
        let saved = doc.save();
        let depth = doc.undo_depth();
        let result = doc.delete_selection(&nodes, &sel_guides, &sel_notes);

        if let Some(want) = want_err {
            prop_assert_eq!(result, Err(want));
            prop_assert_eq!(doc.save(), saved, "a refused batch changes nothing");
            prop_assert_eq!(doc.undo_depth(), depth, "a refused batch records nothing");
            return Ok(());
        }
        result.expect("a batch of live handles deletes");
        let empty = nodes.is_empty() && sel_guides.is_empty() && sel_notes.is_empty();
        prop_assert_eq!(doc.undo_depth(), depth + usize::from(!empty));
        for &n in &nodes {
            prop_assert!(!doc.node_is_live(n), "{:?} is still live", n);
        }
        for &g in &sel_guides {
            prop_assert!(doc.guide(g).is_none());
        }
        for &a in &sel_notes {
            prop_assert!(doc.annotation(a).is_none());
        }
        for &g in guides.iter().filter(|g| !sel_guides.contains(g)) {
            prop_assert!(doc.guide(g).is_some(), "an unlisted guide was deleted");
        }
        for &a in annotations.iter().filter(|a| !sel_notes.contains(a)) {
            prop_assert!(doc.annotation(a).is_some(), "an unlisted annotation was deleted");
        }
        if empty {
            prop_assert_eq!(doc.state_hash(), before);
            return Ok(());
        }
        let after = doc.state_hash();
        doc.undo().expect("undo");
        prop_assert_eq!(doc.state_hash(), before, "one undo restores the document");
        doc.redo().expect("redo");
        prop_assert_eq!(doc.state_hash(), after, "one redo reproduces the delete");
    }
}

// ----------------------------------------------------------------- helper

/// The +Z (top) face of an extruded box.
fn top_face(obj: &Object) -> kernel::FaceId {
    obj.faces()
        .iter()
        .find(|(_, f)| f.plane.normal().approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-9))
        .map(|(id, _)| id)
        .expect("a top face exists")
}

// ------------------------------------------------- components
//
// Acceptance specs for the Components slice. Each is `#[ignore]`d because its
// op is a `todo!()` stub ( stub-first); un-ignore it in the PR that
// implements the op. The assertions are the contract — never weaken them.

/// Make Component folds a selection into a flat definition plus one
/// identity-posed instance, **without moving geometry** (def-local frame =
/// world-at-creation): the folded object keeps its handle and shape, drops
/// out of the world-object set, and a stand-in instance takes its place.
#[test]
fn make_component_folds_selection_into_a_definition_at_identity() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let before = doc.object(o).expect("object live").clone();

    let (comp, inst, _change) = doc
        .make_component(&[NodeId::Object(o)])
        .expect("make component");

    // The object is now a definition member: same handle, unchanged geometry,
    // no longer a world object.
    assert!(
        !doc.visible_object_ids().contains(&o),
        "a definition member is not a world object"
    );
    assert_eq!(doc.def_members(comp), Some(vec![o]));
    assert!(
        objects_equivalent(&before, doc.object(o).expect("member still live")),
        "make_component moves no geometry"
    );

    // One identity-posed instance stands in its place at the top level.
    assert_eq!(doc.instance_def(inst), Some(comp));
    assert_eq!(doc.instance_pose(inst), Some(Transform::IDENTITY));
    assert!(doc.top_level_nodes().contains(&NodeId::Instance(inst)));
    assert_eq!(doc.instances_of(comp), vec![inst]);
}

/// The defining property of components: instances share one definition, so an
/// `apply_def_op` edit to the shared geometry is seen by every instance — and
/// the change names the component and all its instances for the shim to refresh.
#[test]
fn editing_a_definition_changes_every_instance() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, i1, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();

    assert_eq!(doc.instance_def(i1), doc.instance_def(i2));
    let member = doc.def_members(comp).unwrap()[0];
    let vol_before = signed_volume(doc.object(member).unwrap());

    // Edit the shared geometry: push the member's top face up.
    let face = top_face(doc.object(member).unwrap());
    let (_report, change) = doc
        .apply_def_op(
            comp,
            member,
            KernelOp::PushPull {
                face,
                distance: 1.0,
            },
        )
        .unwrap();

    assert!(
        signed_volume(doc.object(member).unwrap()) > vol_before,
        "the shared geometry grew"
    );
    assert!(change.components_touched.contains(&comp));
    assert!(
        change.instances_touched.contains(&i1) && change.instances_touched.contains(&i2),
        "a shared-geometry edit touches every instance"
    );
}

/// A move composes into the pose (never baked), accepts mirror and non-uniform
/// scale, refuses a singular transform, and undoes to the exact prior pose.
#[test]
fn transform_instance_composes_pose_and_undo_is_exact() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (_comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let probe = Point3::new(0.3, 0.7, 0.2);

    let t1 = Transform::translation(Vec3::new(2.0, 0.0, 0.0));
    doc.transform_instance(inst, &t1).unwrap();
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(t1.apply_point(probe), 1e-9),
        "identity then t1 == t1"
    );

    let t2 = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.5).unwrap();
    doc.transform_instance(inst, &t2).unwrap();
    let composed = t1.then(&t2);
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(composed.apply_point(probe), 1e-9),
        "poses compose: pose' = pose.then(t)"
    );

    doc.undo().unwrap();
    assert!(
        doc.instance_pose(inst)
            .unwrap()
            .apply_point(probe)
            .approx_eq(t1.apply_point(probe), 1e-9),
        "undo restores the exact prior pose"
    );

    // Mirror and non-uniform scale are allowed; only singular is refused.
    assert!(
        doc.transform_instance(inst, &Transform::scale(Vec3::new(-1.0, 1.0, 1.0)))
            .is_ok(),
        "mirroring an instance is allowed"
    );
    assert!(
        doc.transform_instance(inst, &Transform::scale(Vec3::new(2.0, 3.0, 0.5)))
            .is_ok(),
        "non-uniform scale on an instance is allowed"
    );
    assert_eq!(
        doc.transform_instance(inst, &Transform::uniform_scale(0.0)),
        Err(DocumentError::Transform(TransformError::Singular))
    );
}

/// Explode bakes an orientation-preserving pose into independent world objects
/// (equal to the posed instance), leaving the definition intact; a mirrored
/// instance explodes too (the reflection is baked and the faces turned over,
/// so the result stays watertight and outward-facing).
#[test]
fn explode_bakes_pose_into_world_objects_including_mirrors() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let pose = Transform::translation(Vec3::new(4.0, 0.0, 0.0));
    doc.transform_instance(inst, &pose).unwrap();

    // Expected geometry: the shared member baked by the instance pose.
    let member = doc.def_members(comp).unwrap()[0];
    let mut expected = doc.object(member).unwrap().clone();
    expected.apply_transform(&pose).unwrap();

    let (created, _change) = doc.explode_instance(inst).unwrap();
    assert_eq!(created.len(), 1);
    assert!(
        objects_equivalent(
            &expected,
            doc.object(created[0]).expect("exploded object live")
        ),
        "exploded geometry equals the posed instance"
    );
    assert!(
        doc.visible_object_ids().contains(&created[0]),
        "the exploded result is an independent world object"
    );
    assert!(doc.instance_pose(inst).is_none(), "the instance is gone");
    assert!(
        doc.object(member).is_some(),
        "the definition (and its member) is untouched by explode"
    );

    // A mirrored instance explodes too: the pose (reflection included) is
    // baked into a watertight, outward-facing world object.
    let m = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (_c2, inst2, _) = doc.make_component(&[NodeId::Object(m)]).unwrap();
    let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0));
    doc.transform_instance(inst2, &mirror).unwrap();
    let (created2, _) = doc
        .explode_instance(inst2)
        .expect("a mirrored pose explodes");
    assert_eq!(created2.len(), 1);
    let mo = doc.object(created2[0]).expect("exploded mirror live");
    assert!(mo.validate().is_ok());
    assert_eq!(mo.watertight(), WatertightState::Watertight);
    assert!(mo.signed_volume() > 0.0, "mirrored explode is outward");
    for v in mo.vertices().values() {
        assert!(
            v.position.x <= 1e-9 && v.position.x >= -1.0 - 1e-9,
            "box [0,1] mirrored in x lands in [-1,0], got x={}",
            v.position.x
        );
    }
    assert!(doc.instance_pose(inst2).is_none(), "the instance is gone");
}

/// Non-uniformly scaling ONE component instance leaves its siblings and the
/// shared definition untouched — the product claim the Scale gizmo's
/// per-instance behavior rests on (DESIGN §3 / the learn doc). A scale is
/// composed into that instance's POSE (never baked into the shared geometry),
/// so a second instance of the same definition keeps both its pose and its
/// geometry exactly. Complements `transform_instance_composes_pose_and_undo_is_exact`
/// (which uses a single instance) by proving the ISOLATION across siblings.
#[test]
fn non_uniform_scale_of_one_instance_leaves_siblings_and_definition_untouched() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, i1, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();

    let member = doc.def_members(comp).unwrap()[0];
    let def_before = doc.object(member).unwrap().clone();
    let i1_pose_before = doc.instance_pose(i1).unwrap();

    // A NON-UNIFORM scale on i2 — the exact anisotropic case the gizmo emits.
    doc.transform_instance(i2, &Transform::scale(Vec3::new(2.0, 3.0, 0.5)))
        .unwrap();

    // The scaled instance's pose picked up the scale...
    let probe = Point3::new(0.4, 0.6, 0.2);
    assert!(
        doc.instance_pose(i2).unwrap().apply_point(probe).approx_eq(
            Transform::translation(Vec3::new(5.0, 0.0, 0.0))
                .then(&Transform::scale(Vec3::new(2.0, 3.0, 0.5)))
                .apply_point(probe),
            1e-9,
        ),
        "the scaled instance's pose composed the non-uniform scale"
    );
    // ...while the sibling's pose is byte-identical...
    assert_eq!(
        doc.instance_pose(i1).unwrap(),
        i1_pose_before,
        "the sibling instance's pose is untouched"
    );
    // ...and the shared definition geometry never moved (no baking).
    assert!(
        objects_equivalent(doc.object(member).unwrap(), &def_before),
        "the shared definition is untouched — the scale lives only in i2's pose"
    );
}

/// Make Unique gives one instance its own private copy of the definition, so a
/// later edit to it no longer affects its former siblings.
#[test]
fn make_unique_detaches_an_instance_from_its_siblings() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, i1, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();

    let (new_comp, _change) = doc.make_unique(i2).unwrap();
    assert_ne!(new_comp, comp);
    assert_eq!(doc.instance_def(i1), Some(comp));
    assert_eq!(doc.instance_def(i2), Some(new_comp));

    let m1 = doc.def_members(comp).unwrap()[0];
    let v1_before = signed_volume(doc.object(m1).unwrap());
    let m2 = doc.def_members(new_comp).unwrap()[0];
    let face = top_face(doc.object(m2).unwrap());
    doc.apply_def_op(
        new_comp,
        m2,
        KernelOp::PushPull {
            face,
            distance: 1.0,
        },
    )
    .unwrap();

    assert_eq!(
        signed_volume(doc.object(m1).unwrap()),
        v1_before,
        "the former sibling's definition is untouched"
    );
    assert!(
        signed_volume(doc.object(m2).unwrap()) > v1_before,
        "the unique copy grew"
    );
}

/// Make Component inherits its display identity from a single-node
/// selection: the source's name becomes the definition name (the shared
/// label of every instance) and its tags copy onto the new instance (tags
/// attach to placements, never definitions). The source keeps both, so undo
/// restores it exactly.
#[test]
fn make_component_inherits_name_and_tags_from_a_single_source() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(o), Some("The Box".to_string()))
        .unwrap();
    let tag = vec!["Objects".to_string(), "Boxes".to_string()];
    doc.add_node_tag(NodeId::Object(o), tag.clone()).unwrap();

    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    assert_eq!(doc.component_name(comp), Some("The Box"));
    assert_eq!(
        doc.instance_name(inst),
        None,
        "the inherited name is the definition's, not a per-instance override"
    );
    assert_eq!(
        doc.node_tags(NodeId::Instance(inst)),
        std::slice::from_ref(&tag)
    );

    // A second instance shares the same definition name automatically.
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    assert_eq!(doc.instance_name(i2), None);
    assert_eq!(doc.instance_def(i2), Some(comp));

    // Undo the whole act: the source object is a world solid again with its
    // name and tags exactly as they were.
    doc.undo().unwrap(); // undo place_instance
    doc.undo().unwrap(); // undo make_component
    assert_eq!(doc.object_name(o), Some("The Box"));
    assert_eq!(doc.node_tags(NodeId::Object(o)), std::slice::from_ref(&tag));

    // Redo re-forms the component with the same identity (stable handles).
    doc.redo().unwrap();
    assert_eq!(doc.component_name(comp), Some("The Box"));
    assert_eq!(
        doc.node_tags(NodeId::Instance(inst)),
        std::slice::from_ref(&tag)
    );
}

/// A selection with no name to inherit — an unnamed node, or several
/// siblings — gets a generated definition name (`"Component N"`, lowest free
/// number over live definitions), so a definition always has a name and all
/// of its instances read identically.
#[test]
fn make_component_generates_a_definition_name_when_nothing_to_inherit() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (c1, _i1, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    assert_eq!(doc.component_name(c1), Some("Component 1"));

    // A multi-node selection has no single source: generated name, no tags.
    let b = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 5.0, 0.0, 6.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(b), Some("B".to_string()))
        .unwrap();
    doc.add_node_tag(NodeId::Object(b), vec!["T".to_string()])
        .unwrap();
    let (c2, i2, _) = doc
        .make_component(&[NodeId::Object(b), NodeId::Object(c)])
        .unwrap();
    assert_eq!(doc.component_name(c2), Some("Component 2"));
    assert_eq!(doc.node_tags(NodeId::Instance(i2)), &[] as &[Vec<String>]);
}

/// Explode keeps each member's own name and tags on the baked world object —
/// the identity that rode into the definition at make_component rides back
/// out, instead of degrading to an anonymous positional label.
#[test]
fn explode_carries_the_member_name_and_tags_onto_the_world_object() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(o), Some("The Box".to_string()))
        .unwrap();
    let tag = vec!["Objects".to_string(), "Boxes".to_string()];
    doc.add_node_tag(NodeId::Object(o), tag.clone()).unwrap();
    let (_comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();

    let (created, _) = doc.explode_instance(inst).unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(doc.object_name(created[0]), Some("The Box"));
    assert_eq!(
        doc.node_tags(NodeId::Object(created[0])),
        std::slice::from_ref(&tag)
    );
}

/// Explode prefers the instance's own name for a single-member definition —
/// the identity the user set on the placement survives the bake — while a
/// multi-member definition keeps each member's own name (stamping one
/// instance name onto several objects would mint duplicates). Undo restores
/// the instance with its name intact.
#[test]
fn explode_prefers_the_instance_name_on_a_single_member_definition() {
    let mut doc = Document::new();

    // Single member: the instance's set name wins over the member name.
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(o), Some("The Box".to_string()))
        .unwrap();
    let (_comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_node_name(NodeId::Instance(inst), Some("Special".to_string()))
        .unwrap();
    let (created, _) = doc.explode_instance(inst).unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(doc.object_name(created[0]), Some("Special"));

    // Undo restores the instance, name intact.
    doc.undo().unwrap();
    assert_eq!(doc.instance_name(inst), Some("Special"));

    // Multi-member: each member keeps its own name; the instance name is
    // not stamped onto any of them.
    let a = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 5.0, 0.0, 6.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(a), Some("A".to_string()))
        .unwrap();
    doc.set_node_name(NodeId::Object(b), Some("B".to_string()))
        .unwrap();
    let (_c2, i2, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.set_node_name(NodeId::Instance(i2), Some("Combo".to_string()))
        .unwrap();
    let (created2, _) = doc.explode_instance(i2).unwrap();
    let names: Vec<Option<&str>> = created2.iter().map(|&c| doc.object_name(c)).collect();
    assert!(
        names.contains(&Some("A")) && names.contains(&Some("B")),
        "{names:?}"
    );
    assert!(!names.contains(&Some("Combo")), "{names:?}");
}

/// A single-member explode bakes the name the UI displays for the instance —
/// instance name, else the LIVE definition name, else the member's pre-fold
/// name. In particular a definition renamed after creation (set_component_name
/// touches only the definition, never the member record) must bake its
/// current name, not the member's stale one.
#[test]
fn explode_bakes_the_displayed_name_after_a_definition_rename() {
    let mut doc = Document::new();

    // Definition renamed after creation: the live definition name wins over
    // the member's pre-fold name.
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(o), Some("The Box".to_string()))
        .unwrap();
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_component_name(comp, Some("Cabinet".to_string()))
        .unwrap();
    let (created, _) = doc.explode_instance(inst).unwrap();
    assert_eq!(doc.object_name(created[0]), Some("Cabinet"));

    // An unnamed member under a generated definition name bakes that name
    // (what every row displays), not a bare positional label.
    let u = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    let (c2, i2, _) = doc.make_component(&[NodeId::Object(u)]).unwrap();
    let generated = doc.component_name(c2).expect("generated name").to_string();
    let (created2, _) = doc.explode_instance(i2).unwrap();
    assert_eq!(doc.object_name(created2[0]), Some(generated.as_str()));

    // The instance's own name still outranks the definition name.
    let p = extrude_box(&mut doc, 6.0, 0.0, 7.0, 1.0, 0.0, 1.0);
    let (c3, i3, _) = doc.make_component(&[NodeId::Object(p)]).unwrap();
    doc.set_component_name(c3, Some("Cupboard".to_string()))
        .unwrap();
    doc.set_node_name(NodeId::Instance(i3), Some("Special".to_string()))
        .unwrap();
    let (created3, _) = doc.explode_instance(i3).unwrap();
    assert_eq!(doc.object_name(created3[0]), Some("Special"));
}

/// Make Unique names the new definition: a set instance name is promoted to
/// the definition name (and cleared off the instance); an unnamed instance
/// keeps the old definition's name (a copy is the same part until the user
/// renames it). Undo restores the promoted instance name exactly.
#[test]
fn make_unique_names_the_new_definition() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(o), Some("The Box".to_string()))
        .unwrap();
    let (comp, _i1, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    let (i3, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(6.0, 0.0, 0.0)))
        .unwrap();

    // Unnamed instance → the definition's own name.
    let (u2, _) = doc.make_unique(i2).unwrap();
    assert_eq!(doc.component_name(u2), Some("The Box"));

    // And again for the next unnamed unique of the same def.
    let (u3, _) = doc.make_unique(i3).unwrap();
    assert_eq!(doc.component_name(u3), Some("The Box"));

    // A named instance promotes its name to the new definition and clears
    // its own — the row now reads as the new component, not "Name (Name)".
    let (i4, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(9.0, 0.0, 0.0)))
        .unwrap();
    doc.set_node_name(NodeId::Instance(i4), Some("Special".to_string()))
        .unwrap();
    let (u4, _) = doc.make_unique(i4).unwrap();
    assert_eq!(doc.component_name(u4), Some("Special"));
    assert_eq!(doc.instance_name(i4), None);

    // Undo restores the shared def AND the instance's own name; redo
    // re-promotes.
    doc.undo().unwrap();
    assert_eq!(doc.instance_def(i4), Some(comp));
    assert_eq!(doc.instance_name(i4), Some("Special"));
    doc.redo().unwrap();
    assert_eq!(doc.instance_def(i4), Some(u4));
    assert_eq!(doc.instance_name(i4), None);
    assert_eq!(doc.component_name(u4), Some("Special"));
}

/// `set_component_name` renames the shared definition label (undoable), is a
/// no-op on the current name (no undo entry), and touches every instance in
/// its change so the UI refreshes each row.
#[test]
fn set_component_name_is_undoable_and_touches_every_instance() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, i1, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();

    let change = doc
        .set_component_name(comp, Some("Widget".to_string()))
        .unwrap();
    assert_eq!(doc.component_name(comp), Some("Widget"));
    assert!(change.components_touched.contains(&comp));
    assert!(
        change.instances_touched.contains(&i1) && change.instances_touched.contains(&i2),
        "a definition rename touches every instance"
    );

    // Renaming to the current name pushes no undo entry: the next undo steps
    // over it straight back to the real rename.
    doc.set_component_name(comp, Some("Widget".to_string()))
        .unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.component_name(comp), Some("Component 1"));
    doc.redo().unwrap();
    assert_eq!(doc.component_name(comp), Some("Widget"));

    // A stale handle fails typed.
    doc.undo().unwrap(); // undo rename
    doc.undo().unwrap(); // undo place_instance
    doc.undo().unwrap(); // undo make_component — the def is now hidden
    assert_eq!(
        doc.set_component_name(comp, Some("X".to_string())),
        Err(DocumentError::UnknownComponent)
    );
}

/// Component display identity — the definition name and the instance's tags
/// and own name — survives a save/load round trip.
#[test]
fn component_identity_round_trips_through_save_load() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(o), Some("The Box".to_string()))
        .unwrap();
    let tag = vec!["Objects".to_string(), "Boxes".to_string()];
    doc.add_node_tag(NodeId::Object(o), tag.clone()).unwrap();
    let (_comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_node_name(NodeId::Instance(inst), Some("First".to_string()))
        .unwrap();

    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("round trip loads");
    let comps = loaded.component_ids();
    assert_eq!(comps.len(), 1);
    assert_eq!(loaded.component_name(comps[0]), Some("The Box"));
    let insts = loaded.instance_ids();
    assert_eq!(insts.len(), 1);
    assert_eq!(loaded.instance_name(insts[0]), Some("First"));
    assert_eq!(
        loaded.node_tags(NodeId::Instance(insts[0])),
        std::slice::from_ref(&tag)
    );
}

/// make_component then place_instance round-trips through document undo/redo,
/// restoring the original world object on undo and the *same* node handles on
/// redo (hide-not-delete).
#[test]
fn component_actions_round_trip_through_undo_redo() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let (i2, _) = doc
        .place_instance(comp, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    let top_before = top_set(&doc);

    doc.undo().unwrap(); // undo place_instance
    assert!(doc.instance_pose(i2).is_none());
    doc.undo().unwrap(); // undo make_component
    assert!(
        doc.visible_object_ids().contains(&o),
        "the folded object is a world solid again"
    );
    assert!(doc.instance_pose(inst).is_none());
    assert!(doc.component_ids().is_empty());

    doc.redo().unwrap(); // redo make_component
    doc.redo().unwrap(); // redo place_instance
    assert_eq!(
        top_set(&doc),
        top_before,
        "redo restores the same top-level node set (stable handles)"
    );
    assert_eq!(doc.instance_def(inst), Some(comp));
    assert_eq!(doc.instance_def(i2), Some(comp));
}

// ------------------------------------------------------- materials

/// The face of `obj` whose plane normal matches `n` (within a tight tolerance).
fn face_with_normal(doc: &Document, obj: ObjectId, n: Vec3) -> FaceId {
    let object = doc.object(obj).expect("live object");
    object
        .faces()
        .iter()
        .find(|(_, f)| {
            let fn_ = f.plane.normal();
            (fn_.x - n.x).abs() < 1e-9 && (fn_.y - n.y).abs() < 1e-9 && (fn_.z - n.z).abs() < 1e-9
        })
        .map(|(id, _)| id)
        .expect("a face with that normal exists")
}

/// How many of `obj`'s faces currently carry `mat`.
fn faces_painted(doc: &Document, obj: ObjectId, mat: MaterialId) -> usize {
    doc.object(obj)
        .expect("live object")
        .faces()
        .values()
        .filter(|f| f.material == Some(mat))
        .count()
}

#[test]
fn paint_face_sets_and_clears_material() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));

    assert_eq!(doc.face_material(o, top), None, "unpainted = default");
    doc.paint_face(o, top, Some(red)).expect("paint");
    assert_eq!(doc.face_material(o, top), Some(red));

    // Painting None resets to the default material.
    doc.paint_face(o, top, None).expect("unpaint");
    assert_eq!(doc.face_material(o, top), None);
}

#[test]
fn paint_face_rejects_unknown_inputs() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));

    // Unknown material handle (from a different, empty document) is refused.
    let mut other = Document::new();
    let stray = other.add_material(Material::solid("X", Rgba8::rgb(0, 0, 0)));
    assert_eq!(
        doc.paint_face(o, top, Some(stray)),
        Err(DocumentError::UnknownMaterial)
    );

    // Unknown face handle is refused.
    let stray_face = FaceId::default();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    assert_eq!(
        doc.paint_face(o, stray_face, Some(red)),
        Err(DocumentError::UnknownFace)
    );
}

#[test]
fn paint_face_undo_redo_is_exact() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));

    doc.paint_face(o, top, Some(red)).unwrap();
    doc.paint_face(o, top, Some(blue)).unwrap();
    assert_eq!(doc.face_material(o, top), Some(blue));

    doc.undo().unwrap();
    assert_eq!(doc.face_material(o, top), Some(red), "undo restores prev");
    doc.undo().unwrap();
    assert_eq!(doc.face_material(o, top), None, "undo restores default");

    doc.redo().unwrap();
    assert_eq!(doc.face_material(o, top), Some(red), "redo re-applies");
    doc.redo().unwrap();
    assert_eq!(doc.face_material(o, top), Some(blue));
}

/// Splitting a painted top face of an *extruded* box propagates the material to
/// both halves and produces valid topology. This previously exposed a
/// seed-dependent `split_face` crash (dangling `vertex.outgoing` on extruded-box
/// faces — DESIGN risk #1, fixed); it is restored here as a
/// Document-level guard alongside the in-crate
/// `ops::tests::split_face_propagates_material_to_both_halves` (on `unit_cube`).
#[test]
fn split_painted_extruded_box_face_propagates_material() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));

    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(o, top, Some(red)).expect("paint top");

    let (report, _) = doc
        .apply_object_op(
            o,
            KernelOp::SplitFace {
                face: top,
                path: vec![Point3::new(0.5, 0.0, 1.0), Point3::new(0.5, 1.0, 1.0)],
                restore: None,
                curves: Vec::new(),
            },
        )
        .expect("split the painted extruded top");

    let new_faces = match report {
        KernelOpReport::FaceSplit(r) => r.new_faces,
        other => panic!("expected a FaceSplit report, got {other:?}"),
    };
    for fid in new_faces {
        assert_eq!(
            doc.face_material(o, fid),
            Some(red),
            "both halves of the split inherit the painted material"
        );
    }
}

#[test]
fn boolean_preserves_operand_face_materials() {
    let mut doc = Document::new();
    // Two overlapping boxes in general position (offset in z so faces aren't
    // coplanar), so union merges them into one solid.
    let a = extrude_box(&mut doc, 0.0, 0.0, 2.0, 2.0, 0.0, 2.0);
    let b = extrude_box(&mut doc, 1.0, 1.0, 3.0, 3.0, 1.0, 3.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));

    // Paint a face on each operand that survives onto the union boundary.
    let a_bottom = face_with_normal(&doc, a, Vec3::new(0.0, 0.0, -1.0));
    let b_top = face_with_normal(&doc, b, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(a, a_bottom, Some(red)).unwrap();
    doc.paint_face(b, b_top, Some(blue)).unwrap();

    let (result, _) = doc.boolean(BooleanOp::Union, a, b).expect("union");

    assert!(
        faces_painted(&doc, result, red) >= 1,
        "operand A's material survives the boolean onto its source faces"
    );
    assert!(
        faces_painted(&doc, result, blue) >= 1,
        "operand B's material survives the boolean onto its source faces"
    );
}

// ----------------------------------------- object base material ( follow-up)

#[test]
fn set_object_material_sets_clears_and_undo_redo() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));

    assert_eq!(doc.object(o).unwrap().default_material(), None);
    doc.set_object_material(o, Some(red)).expect("set base");
    assert_eq!(doc.object(o).unwrap().default_material(), Some(red));

    doc.undo().unwrap();
    assert_eq!(
        doc.object(o).unwrap().default_material(),
        None,
        "undo clears base"
    );
    doc.redo().unwrap();
    assert_eq!(
        doc.object(o).unwrap().default_material(),
        Some(red),
        "redo restores"
    );

    doc.set_object_material(o, None).expect("clear base");
    assert_eq!(doc.object(o).unwrap().default_material(), None);
}

#[test]
fn set_object_material_rejects_unknown_material() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let mut other = Document::new();
    let stray = other.add_material(Material::solid("X", Rgba8::rgb(0, 0, 0)));
    assert_eq!(
        doc.set_object_material(o, Some(stray)),
        Err(DocumentError::UnknownMaterial)
    );
}

// --------------------------------------------------- material palette opacity

#[test]
fn set_material_alpha_sets_and_undo_redo() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    assert_eq!(doc.material(red).unwrap().color.a, 255);

    doc.set_material_alpha(red, 128).expect("set alpha");
    assert_eq!(doc.material(red).unwrap().color.a, 128);

    doc.undo().unwrap();
    assert_eq!(
        doc.material(red).unwrap().color.a,
        255,
        "undo restores prev alpha"
    );
    doc.redo().unwrap();
    assert_eq!(doc.material(red).unwrap().color.a, 128, "redo re-applies");
}

#[test]
fn set_material_alpha_rejects_unknown_material() {
    let mut doc = Document::new();
    let mut other = Document::new();
    let stray = other.add_material(Material::solid("X", Rgba8::rgb(0, 0, 0)));
    assert_eq!(
        doc.set_material_alpha(stray, 100),
        Err(DocumentError::UnknownMaterial)
    );
}

#[test]
fn set_material_alpha_noop_does_not_record_undo() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    doc.set_material_alpha(red, 255)
        .expect("setting to the already-current value is a no-op, not an error");
    assert_eq!(doc.material(red).unwrap().color.a, 255);
    assert_eq!(doc.undo(), Err(DocumentError::NothingToUndo));
}

#[test]
fn set_material_alpha_applies_uniformly_to_a_textured_material() {
    // `color`'s alpha modulates a texture too, so opacity must not be
    // restricted to flat-color materials.
    let mut doc = Document::new();
    let tex = Texture {
        image: vec![0u8; 4],
        format: ImageFormat::Png,
        world_size: [1.0, 1.0],
    };
    let glass = doc.add_material(Material::textured("Glass", Rgba8::rgb(200, 220, 255), tex));

    doc.set_material_alpha(glass, 96).expect("set alpha");
    assert_eq!(doc.material(glass).unwrap().color.a, 96);
    assert!(doc.material(glass).unwrap().has_texture());
}

// --------------------------------------------------- texture positioning (UvFrame)

#[test]
fn set_face_uv_frame_sets_and_clears_frame() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    let frame = UvFrame::new(
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        0.25,
        0.5,
    );

    assert_eq!(
        doc.face_uv_frame(o, top),
        Some(None),
        "unset = planar default"
    );
    doc.set_face_uv_frame(o, top, Some(frame))
        .expect("set frame");
    assert_eq!(doc.face_uv_frame(o, top), Some(Some(frame)));

    // Setting None resets to the planar default.
    doc.set_face_uv_frame(o, top, None).expect("clear frame");
    assert_eq!(doc.face_uv_frame(o, top), Some(None));
}

#[test]
fn set_face_uv_frame_rejects_unknown_inputs() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let frame = UvFrame::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.0, 0.0);

    // Unknown object handle.
    assert_eq!(
        doc.set_face_uv_frame(ObjectId::default(), FaceId::default(), Some(frame)),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.face_uv_frame(ObjectId::default(), FaceId::default()),
        None,
        "unknown object reads back as the outer None"
    );

    // Unknown face handle on a real object.
    let stray_face = FaceId::default();
    assert_eq!(
        doc.set_face_uv_frame(o, stray_face, Some(frame)),
        Err(DocumentError::UnknownFace)
    );
}

#[test]
fn set_face_uv_frame_rejects_degenerate_frame() {
    // No silent repair (DEVELOPMENT.md rule 4): a non-finite, zero-gradient,
    // or singular (parallel s/t) frame is refused typed, not clamped or
    // guessed, and the document is left exactly as it was.
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));

    let non_finite = UvFrame::new(
        Vec3::new(f64::NAN, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        0.0,
        0.0,
    );
    assert_eq!(
        doc.set_face_uv_frame(o, top, Some(non_finite)),
        Err(DocumentError::DegenerateUvFrame),
        "non-finite component"
    );

    let zero_gradient = UvFrame::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.0, 0.0);
    assert_eq!(
        doc.set_face_uv_frame(o, top, Some(zero_gradient)),
        Err(DocumentError::DegenerateUvFrame),
        "zero-length s gradient"
    );

    let parallel = UvFrame::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), 0.0, 0.0);
    assert_eq!(
        doc.set_face_uv_frame(o, top, Some(parallel)),
        Err(DocumentError::DegenerateUvFrame),
        "s and t are parallel — no genuine 2D gradient"
    );

    assert_eq!(
        doc.face_uv_frame(o, top),
        Some(None),
        "every refusal above left the face at its unset planar default, untouched"
    );
}

#[test]
fn set_face_uv_frame_undo_redo_is_exact() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    let a = UvFrame::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.0, 0.0);
    let b = UvFrame::new(
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(-2.0, 0.0, 0.0),
        0.1,
        -0.2,
    );

    // None -> Some(a) -> Some(b), then unwind and replay both directions.
    doc.set_face_uv_frame(o, top, Some(a)).unwrap();
    doc.set_face_uv_frame(o, top, Some(b)).unwrap();
    assert_eq!(doc.face_uv_frame(o, top), Some(Some(b)));

    doc.undo().unwrap();
    assert_eq!(
        doc.face_uv_frame(o, top),
        Some(Some(a)),
        "undo restores the prior frame"
    );
    doc.undo().unwrap();
    assert_eq!(
        doc.face_uv_frame(o, top),
        Some(None),
        "undo all the way back restores the planar default (Some -> None)"
    );

    doc.redo().unwrap();
    assert_eq!(
        doc.face_uv_frame(o, top),
        Some(Some(a)),
        "redo re-applies (None -> Some)"
    );
    doc.redo().unwrap();
    assert_eq!(doc.face_uv_frame(o, top), Some(Some(b)));
}

#[test]
fn set_face_uv_frame_covers_component_definition_members() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    let frame = UvFrame::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.0, 0.0);

    let (comp, _inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let member = doc.def_members(comp).unwrap()[0];

    doc.set_face_uv_frame(member, top, Some(frame))
        .expect("positioning reaches a definition member, same reach as paint_face");
    assert_eq!(doc.face_uv_frame(member, top), Some(Some(frame)));
}

#[test]
fn set_face_uv_frame_is_independent_of_material() {
    // Positioning is per-face UV state independent of which material is
    // currently applied: a frame is settable on a wholly unpainted face —
    // the UI only offers the gesture on textured faces, but the kernel op
    // itself carries no such restriction (paint-tool design §3).
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    let frame = UvFrame::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.0, 0.0);

    assert_eq!(doc.face_material(o, top), None, "face starts unpainted");
    doc.set_face_uv_frame(o, top, Some(frame))
        .expect("frame is settable on an unpainted face");
    assert_eq!(doc.face_uv_frame(o, top), Some(Some(frame)));
    assert_eq!(
        doc.face_material(o, top),
        None,
        "setting a frame does not paint the face"
    );
}

#[test]
fn explicit_face_paint_overrides_object_base() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));

    doc.set_object_material(o, Some(red)).unwrap();
    doc.paint_face(o, top, Some(blue)).unwrap();

    // The painted face keeps its own material; the base stays red for the rest
    // (non-destructive — face overrides win, base covers the unpainted faces).
    assert_eq!(doc.face_material(o, top), Some(blue));
    assert_eq!(doc.object(o).unwrap().default_material(), Some(red));
}

#[test]
fn boolean_result_inherits_operand_a_base_material() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 2.0, 2.0, 0.0, 2.0);
    let b = extrude_box(&mut doc, 1.0, 1.0, 3.0, 3.0, 1.0, 3.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    doc.set_object_material(a, Some(red)).unwrap();

    let (result, _) = doc.boolean(BooleanOp::Subtract, a, b).expect("subtract");
    assert_eq!(
        doc.object(result).unwrap().default_material(),
        Some(red),
        "the subtract result inherits operand A's base material, so carved \
         walls from an unpainted cutter resolve to A's color"
    );
}

// --------------------------------------------- replace_material (paint §2)

#[test]
fn replace_material_document_scope_swaps_mixed_face_and_default_assignments_atomically() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));

    // A: an explicit face override of red, base left default.
    let a_top = face_with_normal(&doc, a, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(a, a_top, Some(red)).unwrap();
    // B: the whole object painted red (base material), no face overrides.
    doc.set_object_material(b, Some(red)).unwrap();
    // C: untouched control — must not be disturbed by the replace.
    let c_top = face_with_normal(&doc, c, Vec3::new(0.0, 0.0, 1.0));

    let change = doc
        .replace_material(MaterialScope::Document, Some(red), Some(blue))
        .expect("document-wide replace");
    assert!(
        change.objects_touched.contains(&a) && change.objects_touched.contains(&b),
        "both touched objects are reported"
    );
    assert!(
        !change.objects_touched.contains(&c),
        "untouched object not reported"
    );

    assert_eq!(
        doc.face_material(a, a_top),
        Some(blue),
        "explicit override swapped"
    );
    assert_eq!(
        doc.object(b).unwrap().default_material(),
        Some(blue),
        "base swapped"
    );
    assert_eq!(
        doc.face_material(c, c_top),
        None,
        "an object never touching `from` is left alone"
    );
    assert_eq!(doc.object(c).unwrap().default_material(), None);

    // One undo reverses BOTH the face override and the base swap.
    doc.undo().unwrap();
    assert_eq!(
        doc.face_material(a, a_top),
        Some(red),
        "undo restores the face override"
    );
    assert_eq!(
        doc.object(b).unwrap().default_material(),
        Some(red),
        "undo restores the base"
    );

    doc.redo().unwrap();
    assert_eq!(doc.face_material(a, a_top), Some(blue));
    assert_eq!(doc.object(b).unwrap().default_material(), Some(blue));
}

#[test]
fn replace_material_sentinel_from_fills_only_truly_unpainted_faces() {
    let mut doc = Document::new();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));

    // A: whole-object painted red via the base — its unset faces render red
    // through inheritance, so they are NOT "unpainted" in the visual sense.
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_object_material(a, Some(red)).unwrap();
    let a_top = face_with_normal(&doc, a, Vec3::new(0.0, 0.0, 1.0));
    // B: genuinely never painted — base is `None`, faces are `None`.
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let b_top = face_with_normal(&doc, b, Vec3::new(0.0, 0.0, 1.0));

    doc.replace_material(MaterialScope::Document, None, Some(blue))
        .expect("fill unpainted");

    assert_eq!(
        doc.object(a).unwrap().default_material(),
        Some(red),
        "A's painted base is untouched — its faces were never `unpainted`"
    );
    assert_eq!(
        doc.face_material(a, a_top),
        None,
        "A's face override is untouched (still None, inheriting red)"
    );
    assert_eq!(
        doc.object(b).unwrap().default_material(),
        Some(blue),
        "B's genuinely-unpainted base is filled"
    );
    assert_eq!(
        doc.face_material(b, b_top),
        None,
        "B's face stays an implicit inherit — now of blue"
    );
}

#[test]
fn replace_material_object_scope_does_not_leak() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    let a_top = face_with_normal(&doc, a, Vec3::new(0.0, 0.0, 1.0));
    let b_top = face_with_normal(&doc, b, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(a, a_top, Some(red)).unwrap();
    doc.paint_face(b, b_top, Some(red)).unwrap();

    doc.replace_material(MaterialScope::Object(a), Some(red), Some(blue))
        .expect("object-scoped replace");

    assert_eq!(
        doc.face_material(a, a_top),
        Some(blue),
        "the scoped object changes"
    );
    assert_eq!(
        doc.face_material(b, b_top),
        Some(red),
        "an identically-painted face on a DIFFERENT object is untouched"
    );
}

#[test]
fn replace_material_covers_component_definition_members() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(o, top, Some(red)).unwrap();

    let (comp, _inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let member = doc.def_members(comp).unwrap()[0];

    doc.replace_material(MaterialScope::Document, Some(red), Some(blue))
        .expect("document-wide replace reaches definition members");
    assert_eq!(
        doc.face_material(member, top),
        Some(blue),
        "a definition member (shared geometry) is covered, same reach as paint_face"
    );
}

#[test]
fn replace_material_rejects_unknown_object_and_material() {
    // `doc`'s own materials palette is left EMPTY for the two checks below —
    // seeding it with a real material first would risk `stray` structurally
    // colliding with that material's handle (two freshly-created documents
    // assign identical keys to their Nth insert), which would make the
    // "unknown material" checks pass for the wrong reason. An empty palette
    // sidesteps the collision entirely: no key is contained, full stop (the
    // same trap `set_object_material_rejects_unknown_material` sidesteps).
    let mut other = Document::new();
    let stray = other.add_material(Material::solid("X", Rgba8::rgb(0, 0, 0)));
    let mut doc = Document::new();

    assert_eq!(
        doc.replace_material(MaterialScope::Document, Some(stray), None),
        Err(DocumentError::UnknownMaterial),
        "unknown `from`"
    );
    assert_eq!(
        doc.replace_material(MaterialScope::Document, None, Some(stray)),
        Err(DocumentError::UnknownMaterial),
        "unknown `to`"
    );
    assert_eq!(
        doc.replace_material(MaterialScope::Object(ObjectId::default()), None, None),
        Err(DocumentError::UnknownObject)
    );
}

#[test]
fn replace_material_noop_does_not_record_undo() {
    let mut doc = Document::new();
    // `extrude_box` itself pushes an undoable `CreatedObject`, so a bare
    // `doc.undo() == Err(NothingToUndo)` check would actually be exercising
    // THAT entry rather than proving `replace_material` pushed nothing;
    // `history_generation` (monotonic push count) is the precise instrument.
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let green = doc.add_material(Material::solid("Green", Rgba8::rgb(30, 220, 30)));

    // `from == to`: trivially a no-op.
    let gen_before = doc.history_generation();
    doc.replace_material(MaterialScope::Document, Some(red), Some(red))
        .expect("from == to is a harmless no-op");
    assert_eq!(
        doc.history_generation(),
        gen_before,
        "from == to pushes nothing to the undo stack"
    );

    // `from` matches nothing anywhere in the document.
    doc.replace_material(MaterialScope::Object(o), Some(green), Some(red))
        .expect("no matching assignment is a harmless no-op");
    assert_eq!(
        doc.history_generation(),
        gen_before,
        "a non-matching `from` pushes nothing to the undo stack"
    );
}

/// The faces of `obj` facing +Z, by centroid x — the pieces of a box top
/// split along x = 0.5 come out left half first.
fn top_faces(doc: &Document, obj: ObjectId) -> Vec<FaceId> {
    let object = doc.object(obj).expect("live object");
    let mut tops: Vec<(f64, FaceId)> = object
        .faces()
        .iter()
        .filter(|(_, f)| f.plane.normal().z > 1.0 - 1e-9)
        .map(|(id, f)| {
            let ring: Vec<Point3> = object.loop_positions(f.outer_loop).collect();
            let cx = ring.iter().map(|p| p.x).sum::<f64>() / ring.len() as f64;
            (cx, id)
        })
        .collect();
    tops.sort_by(|a, b| a.0.total_cmp(&b.0));
    tops.into_iter().map(|(_, id)| id).collect()
}

/// Splits the unit box top of `obj` along x = 0.5.
fn split_box_top(doc: &mut Document, obj: ObjectId) {
    let top = face_with_normal(doc, obj, Vec3::new(0.0, 0.0, 1.0));
    doc.apply_object_op(
        obj,
        KernelOp::SplitFace {
            face: top,
            path: vec![Point3::new(0.5, 0.0, 1.0), Point3::new(0.5, 1.0, 1.0)],
            restore: None,
            curves: Vec::new(),
        },
    )
    .expect("split applies");
}

/// Undoing a split keeps neither original face id, so a paint recorded
/// before the split must find the rebuilt face by its geometry: paint the
/// top, split it, undo both, and the top comes back unpainted. Redo puts
/// the paint back, then the split, whose halves inherit it.
#[test]
fn undoing_a_paint_after_a_split_and_its_undo_unpaints_the_face() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(o, top, Some(red)).unwrap();
    split_box_top(&mut doc, o);
    doc.undo().expect("undo the split");
    assert!(
        !top_faces(&doc, o).contains(&top),
        "the merge rebuilt the top under a fresh id"
    );

    doc.undo().expect("undo the paint");
    let tops = top_faces(&doc, o);
    assert_eq!(tops.len(), 1);
    assert_eq!(doc.face_material(o, tops[0]), None, "the paint is undone");

    doc.redo().expect("redo the paint");
    assert_eq!(doc.face_material(o, top_faces(&doc, o)[0]), Some(red));
    doc.redo().expect("redo the split");
    for half in top_faces(&doc, o) {
        assert_eq!(doc.face_material(o, half), Some(red), "both halves inherit");
    }
}

/// Redoing a split mints fresh halves, so a paint on one half must find its
/// half again by geometry: split, paint the left half, undo both, redo
/// both, and the left half (only) is painted. Run twice, so the second
/// round replays against ids the first round re-minted.
#[test]
fn redoing_a_paint_on_half_a_split_paints_the_same_half() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    split_box_top(&mut doc, o);
    let left = top_faces(&doc, o)[0];
    doc.paint_face(o, left, Some(red)).unwrap();

    for round in 0..2 {
        doc.undo().expect("undo the paint");
        doc.undo().expect("undo the split");
        let tops = top_faces(&doc, o);
        assert_eq!(tops.len(), 1);
        assert_eq!(doc.face_material(o, tops[0]), None, "round {round}");

        doc.redo().expect("redo the split");
        doc.redo().expect("redo the paint");
        let halves = top_faces(&doc, o);
        assert_eq!(halves.len(), 2);
        assert_eq!(
            doc.face_material(o, halves[0]),
            Some(red),
            "round {round}: left"
        );
        assert_eq!(
            doc.face_material(o, halves[1]),
            None,
            "round {round}: right"
        );
    }
}

/// Position Texture records its face the same way as paint: set a frame on
/// the top, split it, undo both, and the top has no frame; redo restores it.
#[test]
fn undoing_a_texture_frame_after_a_split_and_its_undo_clears_it() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    let frame = UvFrame::new(
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
        0.25,
        0.5,
    );
    doc.set_face_uv_frame(o, top, Some(frame)).unwrap();
    split_box_top(&mut doc, o);
    doc.undo().expect("undo the split");

    doc.undo().expect("undo the frame");
    let rebuilt = top_faces(&doc, o)[0];
    assert_eq!(
        doc.face_uv_frame(o, rebuilt),
        Some(None),
        "the frame is undone"
    );

    doc.redo().expect("redo the frame");
    assert_eq!(
        doc.face_uv_frame(o, top_faces(&doc, o)[0]),
        Some(Some(frame))
    );
}

/// The half-split case for Position Texture: split, set a frame on the left
/// half, undo both, redo both, and the left half (only) has the frame.
#[test]
fn redoing_a_texture_frame_on_half_a_split_sets_the_same_half() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    split_box_top(&mut doc, o);
    let left = top_faces(&doc, o)[0];
    let frame = UvFrame::new(
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
        0.25,
        0.5,
    );
    doc.set_face_uv_frame(o, left, Some(frame)).unwrap();

    for round in 0..2 {
        doc.undo().expect("undo the frame");
        doc.undo().expect("undo the split");
        doc.redo().expect("redo the split");
        doc.redo().expect("redo the frame");
        let halves = top_faces(&doc, o);
        assert_eq!(halves.len(), 2);
        assert_eq!(
            doc.face_uv_frame(o, halves[0]),
            Some(Some(frame)),
            "round {round}: left"
        );
        assert_eq!(
            doc.face_uv_frame(o, halves[1]),
            Some(None),
            "round {round}: right"
        );
    }
}

/// Deleting a material clears the faces that used it; undoing the delete
/// after a split and its undo re-minted one of those faces finds the face by
/// geometry and restores its paint, and redo clears it again.
#[test]
fn undoing_a_material_delete_restores_a_face_a_split_undo_re_minted() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let top = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(o, top, Some(red)).unwrap();
    doc.delete_material(red).unwrap();
    split_box_top(&mut doc, o);
    doc.undo().expect("undo the split");
    assert!(!top_faces(&doc, o).contains(&top));

    doc.undo().expect("undo the delete");
    assert!(doc.material(red).is_some(), "the material is back");
    assert_eq!(doc.face_material(o, top_faces(&doc, o)[0]), Some(red));

    doc.redo().expect("redo the delete");
    assert!(doc.material(red).is_none());
    assert_eq!(doc.face_material(o, top_faces(&doc, o)[0]), None);
}

/// A batched `replace_material` undo/redo finds each recorded face again by
/// geometry when a structural undo in between re-minted it, and still
/// restores and reproduces the whole batch exactly. Also pins the ordinary,
/// immediate undo/redo, where every recorded id is still live.
#[test]
fn replace_material_undo_finds_a_face_a_split_undo_re_minted() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let f0 = face_with_normal(&doc, o, Vec3::new(0.0, 0.0, 1.0));
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    doc.paint_face(o, f0, Some(red)).unwrap();

    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let fb0 = face_with_normal(&doc, b, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(b, fb0, Some(red)).unwrap();

    doc.replace_material(MaterialScope::Document, Some(red), Some(blue))
        .expect("replace across both objects");
    assert_eq!(doc.face_material(o, f0), Some(blue));
    assert_eq!(doc.face_material(b, fb0), Some(blue));

    doc.undo().expect("immediate undo restores exactly");
    assert_eq!(doc.face_material(o, f0), Some(red));
    assert_eq!(doc.face_material(b, fb0), Some(red));
    doc.redo().expect("immediate redo reproduces exactly");
    assert_eq!(doc.face_material(o, f0), Some(blue));
    assert_eq!(doc.face_material(b, fb0), Some(blue));

    // A later split of `f0`, undone: the merge drops `f0` and mints a fresh
    // survivor with the same geometry.
    split_box_top(&mut doc, o);
    doc.undo().expect("undo the split (merge)");
    assert!(
        !top_faces(&doc, o).contains(&f0),
        "f0 must be gone — the merge minted a fresh survivor, not f0"
    );

    doc.undo()
        .expect("the replace undoes onto the rebuilt face");
    let rebuilt = top_faces(&doc, o)[0];
    assert_eq!(doc.face_material(o, rebuilt), Some(red));
    assert_eq!(doc.face_material(b, fb0), Some(red));

    doc.redo().expect("and redoes onto it");
    assert_eq!(doc.face_material(o, rebuilt), Some(blue));
    assert_eq!(doc.face_material(b, fb0), Some(blue));
}

// -------------------------------- extrusion deletes the scaffolding

/// After extruding the sole rectangle on a ground sketch, its 4 boundary
/// edges are DELETED (Model D: the outline became the solid's base face)
/// and the emptied sketch itself ceases to exist. Undo restores sketch and
/// outline while hiding the solid; redo reverses; the emptied sketch never
/// reaches a saved file.
#[test]
fn extrusion_deletes_the_scaffolding_and_the_emptied_sketch() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let r = only_region(&doc, s);

    assert_eq!(doc.sketch(s).expect("live").edges().len(), 4);
    assert!(doc.sketch_ids().contains(&s));

    doc.extrude_region(s, r, 1.0).expect("extrude");

    // Nothing hidden survives: the geometry is gone and so is the sketch.
    assert!(
        doc.sketch(s).is_none(),
        "the emptied sketch ceased to exist"
    );
    assert!(!doc.sketch_ids().contains(&s));

    // Undo: outline and sketch return; the solid hides.
    doc.undo().expect("undo");
    assert_eq!(doc.sketch(s).expect("restored").edges().len(), 4);
    assert!(doc.sketch_ids().contains(&s));
    assert!(doc.visible_object_ids().is_empty());

    // Redo: consumed again.
    doc.redo().expect("redo");
    assert!(doc.sketch(s).is_none());

    // Save → load: only the solid exists; no sketch and no stored claims.
    let bytes = doc.save();
    let doc2 = Document::load(&bytes).expect("round-trip");
    assert!(doc2.sketch_ids().is_empty(), "nothing hidden persists");
    assert_eq!(doc2.visible_object_ids().len(), 1);
}

/// Two regions sharing an edge (two rectangles sharing a wall): the shared
/// edge survives the FIRST extrude — it still bounds the live neighbor
/// region, which must stay closed — and dies with the SECOND, so no orphan
/// sketch line outlives the regions it bounded. Undo walks back one step,
/// and the fully-consumed sketch stays gone across save → load.
#[test]
fn shared_edge_deleted_with_last_region_not_first() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s, 1.0, 0.0, 2.0, 1.0); // shares the x=1 wall

    let regions: Vec<SketchRegionId> = doc.sketch(s).expect("live").regions().keys().collect();
    assert_eq!(regions.len(), 2);
    assert_eq!(doc.sketch(s).expect("live").edges().len(), 7);

    // First extrude: only the left region's exclusive 3 edges go; the shared
    // wall stays because the right region still needs it.
    doc.extrude_region(s, regions[0], 1.0)
        .expect("extrude left");
    {
        let sk = doc.sketch(s).expect("live");
        assert_eq!(
            sk.edges().len(),
            4,
            "the shared wall and the live neighbor's edges must survive"
        );
        assert!(
            sk.regions().contains_key(regions[1]),
            "the neighbor region stays closed, same handle"
        );
    }

    // Second extrude: the shared wall no longer bounds anything live — the
    // sketch empties and ceases to exist.
    doc.extrude_region(s, regions[1], 1.0)
        .expect("extrude right");
    assert!(doc.sketch(s).is_none(), "the emptied sketch is gone");

    // Undo the second extrude: exactly its increment comes back.
    doc.undo().expect("undo");
    assert_eq!(
        doc.sketch(s).expect("restored").edges().len(),
        4,
        "undoing the second extrude restores the shared wall and neighbors"
    );

    // Redo, then round-trip.
    doc.redo().expect("redo");
    let bytes = doc.save();
    let doc2 = Document::load(&bytes).expect("round-trip");
    assert!(
        doc2.sketch_ids().is_empty(),
        "the consumed sketch must not reappear after save/load"
    );
    assert_eq!(
        doc2.visible_object_ids().len(),
        2,
        "both extruded solids survive the round-trip"
    );
}

/// A region with a leftover interior whisker extrudes: the spur is not
/// boundary, so the profile is clean, and after the extrude the spur —
/// an open chain — survives the scaffolding deletion and stays deletable
/// like any other line.
#[test]
fn region_with_interior_spur_extrudes_and_spur_survives() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    // Leftover interior line off the (1,1) corner — the stray-facet case.
    {
        let sk = doc.sketch_mut(s).expect("live");
        sk.add_segment(Point3::new(1.0, 1.0, 0.0), Point3::new(0.5, 0.5, 0.0))
            .expect("whisker");
    }

    let r = only_region(&doc, s);
    doc.extrude_region(s, r, 1.0)
        .expect("spur must not block the extrude");

    // The whisker is all that remains, still an ordinary deletable line.
    let sk = doc.sketch(s).expect("the sketch keeps its open chain");
    assert_eq!(sk.edges().len(), 1, "exactly the whisker remains");
    let whisker = sk.edges().keys().next().expect("whisker edge");
    doc.sketch_mut(s)
        .expect("live")
        .remove_edge(whisker)
        .expect("the leftover line deletes like any other");
}

/// Moving one island of a two-shape sketch is undoable and leaves the other
/// island untouched; landing on the neighbor arranges with it, as drawing
/// the same shape there would, in one undo step.
#[test]
fn island_transform_is_undoable_and_scoped() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s, 3.0, 0.0, 4.0, 1.0);

    let sk = doc.sketch(s).expect("live");
    assert_eq!(sk.islands().len(), 2);
    let left = sk
        .islands()
        .iter()
        .find(|(_, isl)| {
            let e = sk.edges()[isl.edges[0]];
            sk.vertices()[e.from].position.x < 2.0
        })
        .map(|(id, _)| id)
        .expect("left island");

    let up = Transform::translation(Vec3::new(0.0, 5.0, 0.0));
    doc.transform_sketch_island(s, left, &up).expect("move");
    let max_y = |doc: &Document, island| {
        let sk = doc.sketch(s).unwrap();
        sk.islands()[island]
            .edges
            .iter()
            .map(|&e| sk.vertices()[sk.edges()[e].from].position.y)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    assert!(max_y(&doc, left) >= 5.0);

    doc.undo().expect("undo");
    assert!(max_y(&doc, left) <= 1.0 + 1e-9, "undo moved it back");
    doc.redo().expect("redo");
    assert!(max_y(&doc, left) >= 5.0, "redo re-applied");

    // Landing exactly on the neighbor: the two coincide, as a rectangle
    // drawn over an identical one does — one shape, one region.
    let before = doc.save();
    let onto = Transform::translation(Vec3::new(3.0, -5.0, 0.0));
    doc.transform_sketch_island(s, left, &onto)
        .expect("the landing arranges");
    let sk = doc.sketch(s).expect("live");
    assert_eq!(sk.islands().len(), 1, "merged with the neighbor");
    assert_eq!(sk.edges().len(), 4, "coincident edges merged");
    assert_eq!(sk.regions().len(), 1);
    doc.undo().expect("one undo step restores both shapes");
    assert_eq!(doc.save(), before, "undo is byte-exact");
}

/// A rotation about `axis` through `pivot` (Rodrigues, as the Rotate tool
/// commits it).
fn rotation_about(pivot: Point3, axis: Vec3, angle: f64) -> Transform {
    let to_origin = Transform::translation(Vec3::new(-pivot.x, -pivot.y, -pivot.z));
    let back = Transform::translation(Vec3::new(pivot.x, pivot.y, pivot.z));
    to_origin
        .then(&Transform::rotation(axis, angle).expect("unit axis"))
        .then(&back)
}

/// Rotating a sketch's ONLY island out of its plane commits as a whole-
/// sketch bake: the `SketchId` stays stable, the plane remaps with the
/// geometry, no new sketch appears, and undo/redo round-trip exactly.
/// (The Rotate-tool repro: draw one closed shape on the ground, lock an
/// in-plane axis, rotate 90 degrees.)
#[test]
fn sole_island_rotates_out_of_plane_as_whole_sketch_bake() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let island = doc
        .sketch(s)
        .expect("live")
        .islands()
        .keys()
        .next()
        .expect("one island");

    let t = rotation_about(
        Point3::ORIGIN,
        Vec3::new(1.0, 0.0, 0.0),
        std::f64::consts::FRAC_PI_2,
    );
    let change = doc
        .transform_sketch_island(s, island, &t)
        .expect("an out-of-plane rotation of a sole island bakes whole-sketch");
    assert_eq!(change.sketches_touched, vec![s]);
    assert_eq!(doc.sketch_ids().len(), 1, "no detach for a sole island");

    let sk = doc.sketch(s).expect("sketch id is stable");
    assert!(
        sk.plane().normal().y.abs() > 0.99,
        "ground plane tipped upright"
    );
    for v in sk.vertices().values() {
        assert!(
            v.position.y.abs() < 1e-9,
            "rect now stands in the y=0 plane"
        );
    }
    assert_eq!(sk.regions().len(), 1, "the closed region survives the bake");

    doc.undo().expect("undo");
    let sk = doc.sketch(s).expect("live");
    assert!(sk.plane().normal().z > 0.99, "back on the ground");
    for v in sk.vertices().values() {
        assert!(v.position.z.abs() < 1e-9);
    }
    doc.redo().expect("redo");
    assert!(doc.sketch(s).expect("live").plane().normal().y.abs() > 0.99);
}

/// Rotating one island of a SHARED sketch out of the plane cannot stay in
/// that sketch (a sketch is planar), so it DETACHES: the island's geometry
/// moves into a new sketch on the rotated plane, the other islands are
/// untouched, and undo re-inserts the outline into the source sketch and
/// hides the detached one.
#[test]
fn subset_island_out_of_plane_detaches_into_its_own_sketch() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s, 3.0, 0.0, 4.0, 1.0);
    let sk = doc.sketch(s).expect("live");
    let left = sk
        .islands()
        .iter()
        .find(|(_, isl)| {
            let e = sk.edges()[isl.edges[0]];
            sk.vertices()[e.from].position.x < 2.0
        })
        .map(|(id, _)| id)
        .expect("left island");

    let t = rotation_about(
        Point3::ORIGIN,
        Vec3::new(1.0, 0.0, 0.0),
        std::f64::consts::FRAC_PI_2,
    );
    let change = doc
        .transform_sketch_island(s, left, &t)
        .expect("out-of-plane island rotation detaches");

    let ids = doc.sketch_ids();
    assert_eq!(ids.len(), 2, "the island now lives in its own sketch");
    let detached = *ids.iter().find(|&&id| id != s).expect("new sketch id");
    assert_eq!(change.sketches_touched, vec![s, detached]);

    let src = doc.sketch(s).expect("source lives");
    assert_eq!(src.edges().len(), 4, "only the right rect remains");
    assert_eq!(src.islands().len(), 1);
    assert_eq!(src.regions().len(), 1);
    assert!(src.plane().normal().z > 0.99, "source plane untouched");

    let det = doc.sketch(detached).expect("detached lives");
    assert_eq!(det.edges().len(), 4);
    assert_eq!(det.islands().len(), 1);
    assert_eq!(det.regions().len(), 1, "the closed rect re-forms a region");
    assert!(
        det.plane().normal().y.abs() > 0.99,
        "detached plane upright"
    );
    for v in det.vertices().values() {
        assert!(v.position.y.abs() < 1e-9);
    }

    // Undo: outline back in the source, detached sketch hidden.
    doc.undo().expect("undo the detach");
    assert_eq!(doc.sketch_ids(), vec![s]);
    let src = doc.sketch(s).expect("live");
    assert_eq!(src.edges().len(), 8);
    assert_eq!(src.islands().len(), 2);
    assert_eq!(src.regions().len(), 2);
    for v in src.vertices().values() {
        assert!(v.position.z.abs() < 1e-9, "outline restored on the ground");
    }

    // Redo: detached again, same handles.
    doc.redo().expect("redo the detach");
    assert_eq!(doc.sketch_ids().len(), 2);
    assert!(doc.sketch_ids().contains(&detached));
    assert_eq!(doc.sketch(s).expect("live").edges().len(), 4);
}

/// The validate/commit contract is SUCCESS-equivalence, not MECHANISM-
/// equivalence: [`Document::validate_transform_sketch_island`] promises the
/// same Ok/Err the commit would produce against the state it observed,
/// while the commit routes between its arms (in-plane bake / whole-sketch
/// bake / detach) against COMMIT-TIME state. A batch that validates every
/// island of one sketch and then commits them sequentially can therefore
/// see a later commit take a different arm than validation observed: island
/// A's detach leaves island B the sketch's sole one, so B's out-of-plane
/// commit reroutes from "detach" to a whole-sketch bake. Both commits still
/// succeed, the document stays sound, and undo restores the original state
/// exactly. (Unreachable through the app's callers — full island coverage
/// folds into one whole-sketch transform first — pinned here so the
/// kernel-level behavior is deliberate, not accidental.)
#[test]
fn batch_commit_over_all_islands_may_reroute_after_earlier_detach() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    draw_rect(&mut doc, s, 3.0, 0.0, 4.0, 1.0);
    let sk = doc.sketch(s).expect("live");
    let left = sk
        .islands()
        .iter()
        .find(|(_, isl)| {
            let e = sk.edges()[isl.edges[0]];
            sk.vertices()[e.from].position.x < 2.0
        })
        .map(|(id, _)| id)
        .expect("left island");
    let right = sk
        .islands()
        .iter()
        .find(|(_, isl)| {
            let e = sk.edges()[isl.edges[0]];
            sk.vertices()[e.from].position.x > 2.0
        })
        .map(|(id, _)| id)
        .expect("right island");

    let t = rotation_about(
        Point3::ORIGIN,
        Vec3::new(1.0, 0.0, 0.0),
        std::f64::consts::FRAC_PI_2,
    );

    // The batch pattern: validate EVERY island first — both accept. Both
    // observe a two-island sketch, i.e. the detach arm.
    doc.validate_transform_sketch_island(s, left, &t)
        .expect("left validates");
    doc.validate_transform_sketch_island(s, right, &t)
        .expect("right validates");

    // Commit A: two islands share the sketch, so LEFT detaches.
    let change = doc
        .transform_sketch_island(s, left, &t)
        .expect("left commits");
    assert_eq!(change.sketches_touched.len(), 2, "left took the detach arm");

    // Commit B: the source is now sole-island, so the SAME transform
    // reroutes to a whole-sketch bake — mechanism differs from what
    // validation observed; success does not.
    let change = doc
        .transform_sketch_island(s, right, &t)
        .expect("right commits despite the rerouted mechanism");
    assert_eq!(
        change.sketches_touched,
        vec![s],
        "right took the whole-sketch bake, no second detach"
    );
    assert_eq!(doc.sketch_ids().len(), 2);

    // Sound end state: both rectangles stand upright in the y = 0 plane.
    let src = doc.sketch(s).expect("live");
    assert!(src.plane().normal().y.abs() > 0.99, "source tipped upright");
    assert_eq!(src.islands().len(), 1);
    assert_eq!(src.regions().len(), 1);
    for v in src.vertices().values() {
        assert!(v.position.y.abs() < 1e-9);
    }

    // Undo restores exactly: first the bake, then the detach.
    doc.undo().expect("undo the whole-sketch bake");
    doc.undo().expect("undo the detach");
    assert_eq!(doc.sketch_ids(), vec![s], "detached sketch hidden again");
    let src = doc.sketch(s).expect("live");
    assert!(src.plane().normal().z > 0.99, "plane back on the ground");
    assert_eq!(src.islands().len(), 2);
    assert_eq!(src.edges().len(), 8);
    assert_eq!(src.regions().len(), 2);
    for v in src.vertices().values() {
        assert!(v.position.z.abs() < 1e-9, "outlines back on the ground");
    }
}

/// Points on `s`' ground circle of `radius` around `center` (closed ring of
/// `n` chords), drawn as ONE curve chain carrying its analytic definition.
fn draw_circle_curve(
    doc: &mut Document,
    s: kernel::SketchId,
    center: Point3,
    radius: f64,
    n: usize,
) {
    let sk = doc.sketch_mut(s).expect("live");
    sk.begin_curve_with(kernel::CurveGeom { center, radius })
        .expect("analytic circle");
    let pt = |i: usize| {
        let a = (i % n) as f64 / n as f64 * std::f64::consts::TAU;
        Point3::new(
            center.x + radius * trig::cos(a),
            center.y + radius * trig::sin(a),
            0.0,
        )
    };
    for i in 0..n {
        sk.add_segment(pt(i), pt(i + 1)).expect("chord");
    }
    sk.end_curve();
}

/// A drawn circle keeps its analytic identity through an out-of-plane
/// rotation — in the detach arm the new sketch's chain carries the
/// transformed [`kernel::CurveGeom`] — and a Follow Me along a straight
/// path afterwards stamps the smooth tube the analytic profile promises.
#[test]
fn out_of_plane_rotation_keeps_curve_identity_and_follow_me_sweeps() {
    let n = 12;
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let center = Point3::new(0.0, 0.0, 0.0);
    draw_circle_curve(&mut doc, s, center, 0.5, n);
    // A second island shares the sketch, forcing the detach arm.
    draw_rect(&mut doc, s, 3.0, 3.0, 4.0, 4.0);

    let sk = doc.sketch(s).expect("live");
    let circle_island = sk
        .islands()
        .iter()
        .find(|(_, isl)| isl.edges.len() == n)
        .map(|(id, _)| id)
        .expect("circle island");

    // Tip the circle upright: 90 degrees about the X axis through its center.
    let t = rotation_about(
        center,
        Vec3::new(1.0, 0.0, 0.0),
        std::f64::consts::FRAC_PI_2,
    );
    doc.transform_sketch_island(s, circle_island, &t)
        .expect("detach the circle upright");
    let detached = *doc
        .sketch_ids()
        .iter()
        .find(|&&id| id != s)
        .expect("detached sketch");

    // The chain survived as ONE curve with its analytic definition mapped:
    // same radius, center fixed (the axis passes through it).
    let det = doc.sketch(detached).expect("live");
    let curve_ids: Vec<kernel::SketchCurveId> = det
        .edges()
        .keys()
        .filter_map(|e| det.edge_curve(e))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(curve_ids.len(), 1, "one chain in the detached sketch");
    let geom = det
        .curve_geom(curve_ids[0])
        .expect("analytic identity kept");
    assert!((geom.radius - 0.5).abs() < 1e-9);
    assert!(geom.center.approx_eq(center, 1e-9));

    // Follow Me along a straight ground path out of the circle's center:
    // the upright profile sweeps into a smooth closed tube.
    let region = only_region(&doc, detached);
    let path = doc.add_sketch(ground());
    doc.sketch_mut(path)
        .expect("live")
        .add_segment(center, Point3::new(0.0, 2.0, 0.0))
        .expect("path segment");
    let edges: Vec<SketchEdgeId> = doc.sketch(path).expect("live").edges().keys().collect();
    let (id, _) = doc
        .follow_me(
            detached,
            region,
            &kernel::FollowMePath::SketchEdges {
                sketch: path,
                edges,
            },
        )
        .expect("sweep the rotated circle");
    let solid = doc.object(id).expect("live");
    assert_eq!(solid.watertight(), WatertightState::Watertight);
    assert_eq!(
        solid.faces().len(),
        n + 2,
        "n walls + 2 caps: a stamped cylinder"
    );
}

/// Copying ONE island of a sketch OFF its plane (Move+Alt up the Z axis)
/// lands the copy on a NEW sketch on the translated plane while leaving the
/// SOURCE exactly as it was — the detach's twin without the source removal.
/// Undo hides the copy and restores nothing (the source was never touched);
/// redo unhides the copy with its handle stable.
#[test]
fn copy_island_out_of_plane_lands_on_new_sketch_and_leaves_source() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let island = doc
        .sketch(s)
        .expect("live")
        .islands()
        .keys()
        .next()
        .unwrap();

    // Copy straight up the Z axis by 0.1 m — the maintainer's exact gesture.
    let up = Transform::translation(Vec3::new(0.0, 0.0, 0.1));
    let (copy, change) = doc
        .copy_sketch_islands(s, &[island], &up)
        .expect("out-of-plane copy builds a new sketch");
    assert_eq!(change.sketches_touched, vec![copy]);
    assert_ne!(copy, s, "the copy is its own sketch");

    // Source untouched: same plane, same geometry, still on the ground.
    let src = doc.sketch(s).expect("source lives");
    assert_eq!(src.edges().len(), 4, "source keeps its rectangle");
    assert_eq!(src.islands().len(), 1);
    assert_eq!(src.regions().len(), 1);
    assert!(src.plane().normal().z > 0.99, "source plane untouched");
    for v in src.vertices().values() {
        assert!(v.position.z.abs() < 1e-9, "source stays on the ground");
    }

    // Copy: same rectangle, lifted +0.1 in Z, on a parallel plane at z=0.1.
    let cp = doc.sketch(copy).expect("copy lives");
    assert_eq!(cp.edges().len(), 4);
    assert_eq!(cp.islands().len(), 1);
    assert_eq!(cp.regions().len(), 1, "the closed rect re-forms a region");
    assert!(cp.plane().normal().z.abs() > 0.99, "copy plane still level");
    for v in cp.vertices().values() {
        assert!((v.position.z - 0.1).abs() < 1e-9, "copy lifted to z=0.1");
    }

    // Undo: the copy vanishes, the source is still exactly as drawn.
    doc.undo().expect("undo the copy");
    assert_eq!(
        doc.sketch_ids(),
        vec![s],
        "copy hidden, only source visible"
    );
    let src = doc.sketch(s).expect("live");
    assert_eq!(src.edges().len(), 4, "source unchanged by undo");
    assert_eq!(src.regions().len(), 1);

    // Redo: the copy is back with the same handle.
    doc.redo().expect("redo the copy");
    assert_eq!(doc.sketch_ids().len(), 2);
    assert!(doc.sketch_ids().contains(&copy), "same copy handle");
    assert_eq!(doc.sketch(copy).expect("live").edges().len(), 4);
}

/// A drawn circle copied off its plane keeps its analytic identity: the new
/// sketch's chain carries the translated [`kernel::CurveGeom`] (center
/// shifted by the delta, radius unchanged), so the copy is a true circle
/// with a snappable center — not just facets.
#[test]
fn copy_island_out_of_plane_keeps_curve_identity() {
    let n = 16;
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let center = Point3::new(0.0, 0.0, 0.0);
    draw_circle_curve(&mut doc, s, center, 0.5, n);
    let island = doc
        .sketch(s)
        .expect("live")
        .islands()
        .keys()
        .next()
        .unwrap();

    let up = Transform::translation(Vec3::new(0.0, 0.0, 0.1));
    let (copy, _) = doc
        .copy_sketch_islands(s, &[island], &up)
        .expect("copy the circle upward");

    let cp = doc.sketch(copy).expect("live");
    let curve_ids: Vec<kernel::SketchCurveId> = cp
        .edges()
        .keys()
        .filter_map(|e| cp.edge_curve(e))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(curve_ids.len(), 1, "one chain in the copy");
    let geom = cp.curve_geom(curve_ids[0]).expect("analytic identity kept");
    assert!((geom.radius - 0.5).abs() < 1e-9, "radius preserved");
    assert!(
        geom.center.approx_eq(Point3::new(0.0, 0.0, 0.1), 1e-9),
        "center shifted by the delta"
    );

    // The source circle is still a true circle, unmoved.
    let src = doc.sketch(s).expect("live");
    let src_curve = src
        .edges()
        .keys()
        .find_map(|e| src.edge_curve(e))
        .expect("source chain intact");
    let sg = src.curve_geom(src_curve).expect("source analytic kept");
    assert!(sg.center.approx_eq(center, 1e-9), "source center unmoved");
}

/// [`Document::copy_sketch_islands`] keeps the strong exception guarantee: a
/// stale island id is refused typed with nothing created and the source
/// untouched (a reflection is baked into the copy, not refused).
#[test]
fn copy_island_refusal_leaves_document_untouched() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let island = doc
        .sketch(s)
        .expect("live")
        .islands()
        .keys()
        .next()
        .unwrap();

    // A reflection is baked into the copy: a mirrored sketch is minted.
    let reflect = Transform::from_affine(&[
        -1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.2, //
    ]);
    doc.copy_sketch_islands(s, &[island], &reflect)
        .expect("a mirrored island copy is legal");
    assert_eq!(doc.sketch_ids().len(), 2, "the mirrored copy sketch exists");
    doc.undo().expect("undo the mirrored copy");
    assert_eq!(doc.sketch_ids(), vec![s], "undo removes the copy sketch");

    // A stale island id anywhere in the set is refused typed, touching nothing.
    let bogus = kernel::SketchIslandId::default();
    let up = Transform::translation(Vec3::new(0.0, 0.0, 0.1));
    assert!(doc.copy_sketch_islands(s, &[island, bogus], &up).is_err());
    assert_eq!(doc.sketch_ids(), vec![s], "a stale member mints nothing");
    assert_eq!(doc.sketch(s).expect("live").edges().len(), 4);
}

/// A WHOLE-sketch out-of-plane copy of a region-WITH-HOLE keeps the hole:
/// the ring's outer boundary and the hole boundary are separate islands, so
/// they must land on ONE copy sketch (regression — copying island-by-island
/// split them onto two sketches and the ring silently became a plain solid).
/// One call, one undo step, source untouched.
#[test]
fn whole_sketch_copy_out_of_plane_preserves_a_region_hole() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    // A donut: 4x4 outer boundary and a 2x2 inner boundary. This yields a
    // ring region (outer with one hole) plus the inner square region, across
    // two separate islands.
    draw_rect(&mut doc, s, 0.0, 0.0, 4.0, 4.0);
    draw_rect(&mut doc, s, 1.0, 1.0, 3.0, 3.0);
    let src = doc.sketch(s).expect("live");
    assert_eq!(src.islands().len(), 2, "outer + inner are separate islands");
    let source_has_hole = src.regions().values().any(|r| !r.holes.is_empty());
    assert!(source_has_hole, "source ring carries the hole");
    let all_islands: Vec<kernel::SketchIslandId> = src.islands().keys().collect();

    // Copy the WHOLE sketch (every island) up the Z axis in ONE call.
    let up = Transform::translation(Vec3::new(0.0, 0.0, 0.5));
    let (copy, change) = doc
        .copy_sketch_islands(s, &all_islands, &up)
        .expect("whole-sketch out-of-plane copy");
    assert_eq!(change.sketches_touched, vec![copy]);

    // ONE copy sketch, and the ring's hole survived on it.
    assert_eq!(
        doc.sketch_ids().len(),
        2,
        "one copy sketch, not one-per-island"
    );
    let cp = doc.sketch(copy).expect("copy lives");
    assert_eq!(cp.islands().len(), 2, "both boundaries on the copy");
    assert!(
        cp.regions().values().any(|r| !r.holes.is_empty()),
        "the copied ring keeps its hole"
    );
    for v in cp.vertices().values() {
        assert!((v.position.z - 0.5).abs() < 1e-9, "copy lifted to z=0.5");
    }

    // ONE undo removes the whole copy; the source is exactly as drawn.
    doc.undo().expect("undo the copy");
    assert_eq!(doc.sketch_ids(), vec![s]);
    let src = doc.sketch(s).expect("live");
    assert_eq!(src.islands().len(), 2);
    assert!(src.regions().values().any(|r| !r.holes.is_empty()));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Any pivot rotation of one island of a two-island sketch either
    /// commits in-plane, detaches out-of-plane, or refuses typed — and on
    /// success, undo restores the source sketch exactly (edge/island/region
    /// counts and every vertex back on the ground plane) with no extra
    /// sketches left visible.
    #[test]
    fn island_rotation_commits_or_refuses_and_undo_restores(
        axis_pick in 0usize..3,
        angle_deg in prop::sample::select(vec![30.0f64, 45.0, 90.0, -90.0, 137.0, 180.0]),
        px in -1.0f64..1.0,
        py in -1.0f64..1.0,
    ) {
        let axis = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ][axis_pick];
        let mut doc = Document::new();
        let s = doc.add_sketch(ground());
        draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
        draw_rect(&mut doc, s, 3.0, 0.0, 4.0, 1.0);
        let sk = doc.sketch(s).expect("live");
        let left = sk
            .islands()
            .iter()
            .find(|(_, isl)| {
                let e = sk.edges()[isl.edges[0]];
                sk.vertices()[e.from].position.x < 2.0
            })
            .map(|(id, _)| id)
            .expect("left island");

        let t = rotation_about(
            Point3::new(px, py, 0.0),
            axis,
            angle_deg.to_radians(),
        );
        match doc.transform_sketch_island(s, left, &t) {
            Ok(_) => {
                // However it landed (in-plane bake or detach), the total
                // visible geometry is conserved...
                let total_edges: usize = doc
                    .sketch_ids()
                    .iter()
                    .map(|&id| doc.sketch(id).expect("live").edges().len())
                    .sum();
                prop_assert_eq!(total_edges, 8);
                // ...and undo is an identity on the source sketch.
                doc.undo().expect("undo a committed rotation");
                prop_assert_eq!(doc.sketch_ids(), vec![s]);
                let sk = doc.sketch(s).expect("live");
                prop_assert_eq!(sk.edges().len(), 8);
                prop_assert_eq!(sk.islands().len(), 2);
                prop_assert_eq!(sk.regions().len(), 2);
                for v in sk.vertices().values() {
                    prop_assert!(v.position.z.abs() < 1e-9);
                }
            }
            Err(_) => {
                // Typed refusal: the document is untouched.
                prop_assert_eq!(doc.sketch_ids(), vec![s]);
                prop_assert_eq!(doc.sketch(s).expect("live").edges().len(), 8);
            }
        }
    }
}

/// A curve bracket never outlives its gesture: ending (or cancelling) the
/// gesture force-closes it, so a tool that aborted mid-commit cannot leave
/// the sketch silently tagging later, unrelated edges into a dead curve.
#[test]
fn gesture_end_force_closes_an_open_curve_bracket() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());

    doc.begin_sketch_gesture(s).expect("gesture");
    let curve = doc.sketch_mut(s).unwrap().begin_curve();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
        .unwrap();
    // Tool dies here — no end_curve. The gesture close must clean up.
    doc.end_sketch_gesture(s).expect("end");

    doc.begin_sketch_gesture(s).expect("gesture 2");
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(0.0, 2.0, 0.0), Point3::new(1.0, 2.0, 0.0))
        .unwrap();
    doc.end_sketch_gesture(s).expect("end 2");

    let sk = doc.sketch(s).unwrap();
    assert_eq!(
        sk.curve_edges(curve).len(),
        1,
        "only the bracketed edge is in the curve; the later line is plain"
    );
}

/// Re-extruding a consumed region is impossible by construction: the
/// region ceased to exist with its scaffolding (a stale handle, a typed
/// error — here the emptied sketch itself is gone). Undoing the extrude
/// re-inserts the scaffolding; the re-formed region extrudes again (a
/// fresh handle — re-insertion, not a snapshot).
#[test]
fn re_extruding_a_consumed_region_is_refused() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    let r = only_region(&doc, s);
    doc.extrude_region(s, r, 1.0).expect("first extrude");
    assert!(matches!(
        doc.extrude_region(s, r, 2.0).unwrap_err(),
        DocumentError::UnknownSketch
    ));
    // Undoing the extrude restores sketch and outline; re-query the
    // re-formed region and it extrudes again.
    doc.undo().expect("undo");
    let restored = only_region(&doc, s);
    doc.extrude_region(s, restored, 2.0)
        .expect("extrudable after undo");
}

/// The interior of an extruded hole stays live: extruding a holed region
/// deletes only the outer scaffolding — the hole's boundary still bounds
/// the surviving inner region, which remains extrudable (it lies in the
/// solid's hole, not under its material) and deletable like any geometry.
#[test]
fn hole_interior_survives_and_stays_editable() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 4.0, 4.0);
    draw_rect(&mut doc, s, 1.0, 1.0, 2.0, 2.0); // the "circle"

    let (outer, inner_region) = {
        let sk = doc.sketch(s).expect("live");
        let outer = sk
            .regions()
            .iter()
            .find(|(_, r)| !r.holes.is_empty())
            .map(|(id, _)| id)
            .expect("holed outer region");
        let inner = sk
            .regions()
            .keys()
            .find(|&id| id != outer)
            .expect("inner region");
        (outer, inner)
    };
    doc.extrude_region(s, outer, 1.0).expect("extrude");

    // The inner shape survives whole — its region included — and is still
    // extrudable: it sits in the solid's hole, not under its material.
    {
        let sk = doc.sketch(s).expect("live");
        assert_eq!(sk.edges().len(), 4, "only the inner shape remains");
        assert!(sk.regions().contains_key(inner_region));
    }
    assert_eq!(
        doc.extrudable_regions(s).expect("live"),
        vec![inner_region],
        "the hole interior is free ground"
    );

    // And its edges delete like any other line (one gesture, no refusal).
    let inner_edges: Vec<SketchEdgeId> = doc.sketch(s).expect("live").edges().keys().collect();
    doc.begin_sketch_gesture(s).expect("gesture");
    for &e in &inner_edges {
        doc.sketch_mut(s)
            .unwrap()
            .remove_edge(e)
            .expect("hole scaffolding deletes like any line");
    }
    doc.end_sketch_gesture(s).expect("end");
    assert!(doc.sketch(s).expect("live").edges().is_empty());

    // Undo restores the inner shape.
    doc.undo().expect("undo");
    assert_eq!(doc.sketch(s).expect("live").edges().len(), 4);
}

/// Sketch edits that bypass the gesture bracket entirely (direct
/// `sketch_mut` mutation — a scripting path) produce ordinary extrudable
/// regions: redrawing a standing solid's base extrudes into a coincident
/// second solid, like every other overlap (the standing-solid gate was
/// dropped — the sketch-solid-model design).
#[test]
fn unbracketed_redraw_over_a_solid_extrudes() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 2.0, 2.0);
    let left = only_region(&doc, s);
    let (_obj, _) = doc.extrude_region(s, left, 1.0).expect("extrude left");

    // No gesture bracket: redraw the standing solid's base directly.
    let s2 = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s2).expect("live");
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0)),
            (Point3::new(2.0, 0.0, 0.0), Point3::new(2.0, 2.0, 0.0)),
            (Point3::new(2.0, 2.0, 0.0), Point3::new(0.0, 2.0, 0.0)),
            (Point3::new(0.0, 2.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let redrawn = doc
        .sketch(s2)
        .expect("live")
        .regions()
        .keys()
        .next()
        .expect("the redrawn base closes a region");
    doc.extrude_region(s2, redrawn, 1.0)
        .expect("a coincident redraw extrudes — interpenetration is allowed");
}

// ──────────────────────────────── boolean coplanar-seam cleanup ─────────────

/// A document-level union of two flush boxes dissolves the coplanar seams:
/// the result reads as one canonical box (6 faces), and undo still restores
/// both operands untouched (the cleanup runs before the result is inserted,
/// so the undo record is the ordinary boolean one).
#[test]
fn boolean_union_dissolves_seams_and_undoes_cleanly() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 1.0, 0.0, 2.0, 1.0, 0.0, 1.0);

    let (result, _) = doc.boolean(BooleanOp::Union, a, b).expect("union");
    assert_eq!(
        doc.object(result).expect("result live").faces().len(),
        6,
        "flush-union seams must dissolve to the canonical box"
    );

    doc.undo().expect("undo");
    assert_eq!(doc.visible_object_ids().len(), 2, "operands restored");
    assert_eq!(doc.object(a).expect("a live").faces().len(), 6);
    assert_eq!(doc.object(b).expect("b live").faces().len(), 6);
}

/// Differing face materials are a hard stop for the seam cleanup: painting
/// one operand's top face keeps the top seam (a painted face never bleeds
/// into its neighbor), while the unpainted faces still merge.
#[test]
fn boolean_union_keeps_seams_between_differently_painted_faces() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 1.0, 0.0, 2.0, 1.0, 0.0, 1.0);

    // Paint a's top face red.
    let red = doc.add_material(Material {
        name: "red".to_string(),
        color: Rgba8::rgb(200, 30, 30),
        texture: None,
        pbr: None,
    });
    let a_top = {
        let obj = doc.object(a).expect("a live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("a has a top face")
    };
    doc.paint_face(a, a_top, Some(red)).expect("paint");

    let (result, _) = doc.boolean(BooleanOp::Union, a, b).expect("union");
    let obj = doc.object(result).expect("result live");
    // Top stays split (painted vs unpainted); the other four seam pairs
    // merged: 2 top + 1 bottom + 1 north + 1 south + 1 east + 1 west = 7.
    assert_eq!(obj.faces().len(), 7);
    let top_materials: Vec<_> = obj
        .faces()
        .values()
        .filter(|f| f.plane.normal().z > 0.9)
        .map(|f| f.material)
        .collect();
    assert_eq!(top_materials.len(), 2);
    assert!(top_materials.contains(&Some(red)));
    assert!(top_materials.contains(&None));
}

// ──────────────────────────────────── node metadata ops (WS3) ───────────────

/// `set_node_name` undo/redo: after rename+undo, redo re-applies the name.
#[test]
fn set_node_name_undo_restores_prior_name() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let node = NodeId::Object(id);

    // Rename then undo — verifiable via another rename/tag after undo.
    doc.set_node_name(node, Some("Widget".to_string())).unwrap();
    // Undo the rename; the node's tags should still be empty (cross-check via
    // node_tags which we can observe — name is internal, but tag state is
    // independent and also reset by undo).
    doc.add_node_tag(node, vec!["T".to_string()]).unwrap();
    doc.undo().expect("undo add_node_tag");
    doc.undo().expect("undo rename");
    // Now redo the rename → name should be Widget again.
    doc.redo().expect("redo rename");
    // Redo the tag add → tag back.
    doc.redo().expect("redo add_node_tag");
    assert_eq!(
        doc.node_tags(node),
        &[vec!["T".to_string()]],
        "redo restored the tag"
    );
}

/// `add_node_tag` / `remove_node_tag` are inverse operations (identity on tags).
#[test]
fn add_then_remove_tag_is_identity() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let node = NodeId::Object(id);
    let tag = vec!["Structure".to_string(), "Roof".to_string()];

    assert_eq!(doc.node_tags(node), &[] as &[Vec<String>]);

    doc.add_node_tag(node, tag.clone()).unwrap();
    assert_eq!(doc.node_tags(node), std::slice::from_ref(&tag));

    doc.remove_node_tag(node, &tag).unwrap();
    assert_eq!(doc.node_tags(node), &[] as &[Vec<String>]);
}

/// After `add_node_tag`, undo removes the tag; redo re-adds it.
#[test]
fn add_node_tag_undo_redo_roundtrip() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let node = NodeId::Object(id);
    let tag = vec!["Mechanical".to_string()];

    doc.add_node_tag(node, tag.clone()).unwrap();
    assert_eq!(doc.node_tags(node), std::slice::from_ref(&tag));

    doc.undo().expect("undo add_node_tag");
    assert_eq!(
        doc.node_tags(node),
        &[] as &[Vec<String>],
        "undo should remove the tag"
    );

    doc.redo().expect("redo add_node_tag");
    assert_eq!(
        doc.node_tags(node),
        std::slice::from_ref(&tag),
        "redo should re-add the tag"
    );
}

/// `add_node_tag` is idempotent: adding a duplicate does NOT push an undo entry.
#[test]
fn add_duplicate_tag_is_no_op_no_undo_entry() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let node = NodeId::Object(id);
    let tag = vec!["Structural".to_string()];

    doc.add_node_tag(node, tag.clone()).unwrap();
    let undo_depth_before = doc.can_undo(); // true
    // Adding the exact same tag again should be a no-op.
    doc.add_node_tag(node, tag.clone()).unwrap();
    // Tags are still just one entry.
    assert_eq!(doc.node_tags(node).len(), 1);
    // Only one undo entry (the first add). Undo the first add, then there
    // should be nothing left on the undo stack (beyond the extrude).
    doc.undo().unwrap(); // undo first add_node_tag
    // The duplicate add did NOT push an undo entry, so we're now at extrude.
    // The undo/redo stacks's depth can be probed by trying to undo the extrude.
    assert!(doc.can_undo(), "extrude is still on the undo stack");
    // But the tag is gone now.
    assert_eq!(doc.node_tags(node), &[] as &[Vec<String>]);
    let _ = undo_depth_before;
}

/// `set_node_name` to the current name is a no-op: it pushes no undo entry, so a
/// UI focus-blur that re-commits the same name never pollutes the undo stack.
#[test]
fn rename_to_same_name_is_no_op_no_undo_entry() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let node = NodeId::Object(id);

    doc.set_node_name(node, Some("Widget".to_string())).unwrap();
    // Re-commit the identical name — must not push another undo entry.
    doc.set_node_name(node, Some("Widget".to_string())).unwrap();
    // Undo once → back to the pre-rename (unnamed) state; only the first rename
    // and the extrude were ever recorded.
    doc.undo().expect("undo the single rename");
    assert!(doc.can_undo(), "only the extrude remains on the undo stack");
    // Re-commit None when already None is likewise a no-op (no panic, no entry).
    doc.set_node_name(node, None).unwrap();
    assert!(doc.can_undo(), "no-op clear pushed nothing");
}

/// `remove_node_tag` of an absent path is a no-op (no undo entry pushed).
#[test]
fn remove_absent_tag_is_no_op() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let node = NodeId::Object(id);

    // No tags yet — remove should be a no-op.
    doc.remove_node_tag(node, &["Ghost".to_string()]).unwrap();
    // Only the extrude is on the undo stack (remove pushed nothing).
    doc.undo().unwrap(); // undo extrude
    assert!(!doc.can_undo(), "only the extrude was on the undo stack");
}

/// `object_solid` returns `true` for a watertight box, `false` for stale ids.
#[test]
fn object_solid_reflects_watertight_state() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert!(doc.object_solid(id), "extruded box is solid (watertight)");

    // Undo the creation → object is hidden (stale from the caller's POV).
    doc.undo().unwrap();
    assert!(
        !doc.object_solid(id),
        "hidden/undone object is not solid (hidden)"
    );
}

/// Tags and name survive on group and instance nodes as well.
#[test]
fn tag_and_name_ops_work_on_group_and_instance_nodes() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    doc.group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let gid = *doc.group_ids().first().unwrap();

    // Tag the group.
    let tag = vec!["Ground Floor".to_string()];
    doc.add_node_tag(NodeId::Group(gid), tag.clone()).unwrap();
    assert_eq!(
        doc.node_tags(NodeId::Group(gid)),
        std::slice::from_ref(&tag)
    );

    // Rename the group.
    doc.set_node_name(NodeId::Group(gid), Some("Floor1".to_string()))
        .unwrap();

    // Make a component instance and tag it.
    let c = extrude_box(&mut doc, 5.0, 0.0, 6.0, 1.0, 0.0, 1.0);
    let (comp, iid, _) = doc.make_component(&[NodeId::Object(c)]).unwrap();
    let inst_tag = vec!["Furniture".to_string()];
    doc.add_node_tag(NodeId::Instance(iid), inst_tag.clone())
        .unwrap();
    assert_eq!(
        doc.node_tags(NodeId::Instance(iid)),
        std::slice::from_ref(&inst_tag)
    );
    let _ = comp;

    // Undo the instance tag add → tag should be gone.
    doc.undo().unwrap();
    assert_eq!(doc.node_tags(NodeId::Instance(iid)), &[] as &[Vec<String>]);
}

/// `delete_tag` unassigns the tag from every node kind (object, group,
/// instance) and never touches geometry.
#[test]
fn delete_tag_unassigns_from_all_nodes_and_keeps_geometry() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let d = extrude_box(&mut doc, 6.0, 0.0, 7.0, 1.0, 0.0, 1.0);
    doc.group_nodes(&[NodeId::Object(b), NodeId::Object(c)])
        .unwrap();
    let gid = *doc.group_ids().first().unwrap();
    let (_, iid, _) = doc.make_component(&[NodeId::Object(d)]).unwrap();

    let tag = vec!["Walls".to_string()];
    doc.add_node_tag(NodeId::Object(a), tag.clone()).unwrap();
    doc.add_node_tag(NodeId::Group(gid), tag.clone()).unwrap();
    doc.add_node_tag(NodeId::Instance(iid), tag.clone())
        .unwrap();

    let change = doc.delete_tag(&tag).unwrap();
    // Every carrier is reported touched; nothing else changes.
    assert_eq!(change.objects_touched, vec![a]);
    assert_eq!(change.groups_touched, vec![gid]);
    assert_eq!(change.instances_touched, vec![iid]);
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[] as &[Vec<String>]);
    assert_eq!(doc.node_tags(NodeId::Group(gid)), &[] as &[Vec<String>]);
    assert_eq!(doc.node_tags(NodeId::Instance(iid)), &[] as &[Vec<String>]);
    // Geometry is never deleted — every carrier is still live.
    assert!(doc.object(a).is_some(), "tagged object survives");
    assert!(doc.group_ids().contains(&gid), "tagged group survives");
    assert!(
        doc.instance_ids().contains(&iid),
        "tagged instance survives"
    );
}

/// `delete_tag` removes the registry entry (and its hidden flag) plus every
/// registered descendant tag, while unrelated tags survive.
#[test]
fn delete_tag_unregisters_path_and_descendants() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let arch = vec!["Architecture".to_string()];
    let walls = vec!["Architecture".to_string(), "Walls".to_string()];
    let level = vec!["Level".to_string()];
    doc.set_tag_hidden(arch.clone(), true);
    doc.set_tag_hidden(walls.clone(), false);
    doc.set_tag_hidden(level.clone(), true);
    doc.add_node_tag(NodeId::Object(a), walls.clone()).unwrap();

    doc.delete_tag(&arch).unwrap();

    // The path and its descendant are gone from registry and nodes …
    assert!(!doc.tag_meta().any(|(p, _)| p == arch.as_slice()));
    assert!(!doc.tag_meta().any(|(p, _)| p == walls.as_slice()));
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[] as &[Vec<String>]);
    // … while the unrelated tag keeps its hidden flag.
    assert!(doc.tag_hidden(&level));
}

/// Undoing `delete_tag` restores the registry entries — including the
/// hidden-by-default flag — and every node's tag list; redo strips them again.
#[test]
fn delete_tag_undo_redo_roundtrip() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let tag = vec!["Scaffolding".to_string()];
    doc.add_node_tag(NodeId::Object(a), tag.clone()).unwrap();
    doc.set_tag_hidden(tag.clone(), true);

    doc.delete_tag(&tag).unwrap();
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[] as &[Vec<String>]);
    assert!(!doc.tag_hidden(&tag));
    assert!(!doc.tag_meta().any(|(p, _)| p == tag.as_slice()));

    doc.undo().expect("undo delete_tag");
    assert_eq!(doc.node_tags(NodeId::Object(a)), std::slice::from_ref(&tag));
    assert!(
        doc.tag_hidden(&tag),
        "undo restores the hidden-by-default flag"
    );

    doc.redo().expect("redo delete_tag");
    assert_eq!(doc.node_tags(NodeId::Object(a)), &[] as &[Vec<String>]);
    assert!(!doc.tag_meta().any(|(p, _)| p == tag.as_slice()));
}

/// `delete_tag` of an unknown or empty path is a no-op (no undo entry pushed).
#[test]
fn delete_unknown_tag_is_no_op_no_undo_entry() {
    let mut doc = Document::new();
    let _ = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);

    doc.delete_tag(&["Ghost".to_string()]).unwrap();
    doc.delete_tag(&[]).unwrap();
    // Only the extrude is on the undo stack.
    doc.undo().unwrap(); // undo extrude
    assert!(!doc.can_undo(), "delete_tag no-ops pushed nothing");
}

/// Undoing `delete_tag` must NOT clobber a registry entry the user
/// re-registered after the delete. `set_tag_hidden` is deliberately
/// non-undoable view state, so a fresh post-delete registration wins over
/// the captured pre-delete flag: undo only restores entries whose path is
/// not currently registered.
#[test]
fn delete_tag_undo_keeps_fresh_reregistration() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let tag = vec!["A".to_string()];
    doc.add_node_tag(NodeId::Object(a), tag.clone()).unwrap();
    doc.set_tag_hidden(tag.clone(), false); // registered, visible

    doc.delete_tag(&tag).unwrap(); // captures (A, hidden=false)

    // The user re-creates the same tag and hides it — non-undoable view state.
    doc.set_tag_hidden(tag.clone(), true);

    doc.undo().expect("undo delete_tag");
    // The node's assignment is restored…
    assert_eq!(doc.node_tags(NodeId::Object(a)), std::slice::from_ref(&tag));
    // …but the fresh hidden flag survives: undo must not revert it to the
    // captured pre-delete value.
    assert!(
        doc.tag_hidden(&tag),
        "undo reverted a post-delete set_tag_hidden — non-undoable view state was clobbered"
    );
}

/// A contentless registered tag (imported empty layer) deletes cleanly.
#[test]
fn delete_contentless_registered_tag() {
    let mut doc = Document::new();
    let tag = vec!["Empty Layer".to_string()];
    doc.set_tag_hidden(tag.clone(), false);
    assert!(doc.tag_meta().any(|(p, _)| p == tag.as_slice()));

    doc.delete_tag(&tag).unwrap();
    assert!(!doc.tag_meta().any(|(p, _)| p == tag.as_slice()));

    doc.undo().expect("undo delete_tag");
    assert!(doc.tag_meta().any(|(p, _)| p == tag.as_slice()));
}

// ------------------------------------------------------------------- guides

#[test]
fn add_guide_line_normalizes_direction_and_is_queryable() {
    let mut doc = Document::new();
    let id = doc
        .add_guide_line(Point3::new(1.0, 2.0, 3.0), Vec3::new(2.0, 0.0, 0.0))
        .expect("add guide line");

    assert_eq!(doc.guide_ids(), vec![id]);
    match doc.guide(id).expect("guide is live") {
        Guide::Line {
            origin, direction, ..
        } => {
            assert!(origin.approx_eq(Point3::new(1.0, 2.0, 3.0), 1e-12));
            // Stored direction is normalized, not the raw (2,0,0) input.
            assert!(direction.approx_eq(Vec3::new(1.0, 0.0, 0.0), 1e-12));
            assert!((direction.length() - 1.0).abs() < 1e-12);
        }
        Guide::Point { .. } => panic!("expected a Line guide"),
    }
}

#[test]
fn add_guide_point_is_queryable() {
    let mut doc = Document::new();
    let id = doc
        .add_guide_point(Point3::new(4.0, 5.0, 6.0))
        .expect("add guide point");

    assert_eq!(doc.guide_ids(), vec![id]);
    match doc.guide(id).expect("guide is live") {
        Guide::Point { position } => {
            assert!(position.approx_eq(Point3::new(4.0, 5.0, 6.0), 1e-12));
        }
        Guide::Line { .. } => panic!("expected a Point guide"),
    }
}

#[test]
fn add_guide_line_rejects_degenerate_direction() {
    let mut doc = Document::new();
    assert_eq!(
        doc.add_guide_line(Point3::ORIGIN, Vec3::ZERO),
        Err(DocumentError::DegenerateGuide)
    );
    assert!(doc.guide_ids().is_empty(), "document untouched on Err");
    assert!(!doc.can_undo(), "no undo entry pushed on Err");
}

#[test]
fn add_guide_line_rejects_non_finite_coordinates() {
    let mut doc = Document::new();
    let nan = f64::NAN;
    let inf = f64::INFINITY;

    // Non-finite origin, otherwise-valid direction.
    assert_eq!(
        doc.add_guide_line(Point3::new(nan, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
        Err(DocumentError::DegenerateGuide)
    );
    // Non-finite direction.
    assert_eq!(
        doc.add_guide_line(Point3::ORIGIN, Vec3::new(inf, 0.0, 0.0)),
        Err(DocumentError::DegenerateGuide)
    );
    assert!(doc.guide_ids().is_empty());
}

#[test]
fn add_guide_point_rejects_non_finite_coordinates() {
    let mut doc = Document::new();
    assert_eq!(
        doc.add_guide_point(Point3::new(0.0, f64::NAN, 0.0)),
        Err(DocumentError::DegenerateGuide)
    );
    assert_eq!(
        doc.add_guide_point(Point3::new(0.0, 0.0, f64::INFINITY)),
        Err(DocumentError::DegenerateGuide)
    );
    assert!(doc.guide_ids().is_empty());
}

#[test]
fn add_guide_undo_redo_preserves_id() {
    let mut doc = Document::new();
    let id = doc
        .add_guide_line(Point3::ORIGIN, Vec3::new(0.0, 1.0, 0.0))
        .unwrap();
    assert_eq!(doc.guide_ids(), vec![id]);

    doc.undo().unwrap();
    assert!(doc.guide_ids().is_empty(), "undo hides the created guide");
    assert!(doc.guide(id).is_none(), "hidden guide is not queryable");

    doc.redo().unwrap();
    assert_eq!(
        doc.guide_ids(),
        vec![id],
        "redo unhides with the SAME GuideId"
    );
    assert!(doc.guide(id).is_some());
}

#[test]
fn delete_guide_undo_redo_round_trips() {
    let mut doc = Document::new();
    let id = doc.add_guide_point(Point3::new(1.0, 1.0, 1.0)).unwrap();

    let change = doc.delete_guide(id).expect("delete");
    assert_eq!(change.guides_touched, vec![id]);
    assert!(doc.guide_ids().is_empty(), "deleted guide is hidden");

    doc.undo().unwrap();
    assert_eq!(doc.guide_ids(), vec![id], "undo unhides it");

    doc.redo().unwrap();
    assert!(doc.guide_ids().is_empty(), "redo re-hides it");
}

#[test]
fn delete_guide_rejects_unknown_or_already_hidden() {
    let mut doc = Document::new();
    let id = doc.add_guide_point(Point3::ORIGIN).unwrap();
    doc.delete_guide(id).unwrap();
    // Already hidden — deleting again is refused.
    assert_eq!(doc.delete_guide(id), Err(DocumentError::UnknownGuide));

    // Stale handle from another document.
    let mut other = Document::new();
    let stray = other.add_guide_point(Point3::ORIGIN).unwrap();
    assert_eq!(doc.delete_guide(stray), Err(DocumentError::UnknownGuide));
}

#[test]
fn delete_sketch_undo_redo_round_trips() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    assert_eq!(doc.sketch_ids(), vec![s]);

    let change = doc.delete_sketch(s).expect("delete");
    assert_eq!(change.sketches_touched, vec![s]);
    assert!(doc.sketch_ids().is_empty(), "deleted sketch is hidden");
    assert!(doc.sketch(s).is_none(), "hidden sketch is not queryable");

    doc.undo().unwrap();
    assert_eq!(doc.sketch_ids(), vec![s], "undo unhides it, same SketchId");
    assert!(doc.sketch(s).is_some());

    doc.redo().unwrap();
    assert!(doc.sketch_ids().is_empty(), "redo re-hides it");
}

#[test]
fn delete_sketch_rejects_unknown_or_already_hidden() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.delete_sketch(s).unwrap();
    // Already hidden — deleting again is refused.
    assert_eq!(doc.delete_sketch(s), Err(DocumentError::UnknownSketch));

    // Stale handle from another document.
    let mut other = Document::new();
    let stray = other.add_sketch(ground());
    assert_eq!(doc.delete_sketch(stray), Err(DocumentError::UnknownSketch));
}

#[test]
fn delete_all_guides_is_one_undo_step_and_restores_all() {
    let mut doc = Document::new();
    let l = doc
        .add_guide_line(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let p = doc.add_guide_point(Point3::new(1.0, 1.0, 1.0)).unwrap();
    assert_eq!(doc.guide_ids().len(), 2);

    let change = doc.delete_all_guides().expect("delete all");
    let mut touched = change.guides_touched.clone();
    touched.sort_by_key(|g| format!("{g:?}"));
    let mut expected = vec![l, p];
    expected.sort_by_key(|g| format!("{g:?}"));
    assert_eq!(touched, expected);
    assert!(doc.guide_ids().is_empty());

    // One undo step restores both.
    doc.undo().unwrap();
    let mut restored = doc.guide_ids();
    restored.sort_by_key(|g| format!("{g:?}"));
    assert_eq!(restored, expected, "undo restores exactly these guides");

    doc.redo().unwrap();
    assert!(doc.guide_ids().is_empty(), "redo re-hides them");
}

#[test]
fn delete_all_guides_on_empty_document_is_a_no_op() {
    let mut doc = Document::new();
    let change = doc.delete_all_guides().expect("no-op delete");
    assert_eq!(change, kernel::DocChange::default());
    assert!(!doc.can_undo(), "an empty delete-all pushes NO undo entry");
}

/// A document holding one guide line over the stretch `[-1, 2]` m along X
/// through (0, 1, 0), tagged "Rig" — the shape a `.skp` import brings in,
/// the only way to get a tagged, finite guide.
fn doc_with_tagged_segment_guide() -> (Document, kernel::GuideId) {
    use kernel::{GuideSpan, ImportGuide, ImportScene, ImportTag};
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: vec![ImportGuide::Line {
            dash: kernel::GuideDash::default(),
            origin: Point3::new(0.0, 1.0, 0.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
            span: GuideSpan {
                from: Some(-1.0),
                to: Some(2.0),
            },
            tags: vec![vec!["Rig".to_string()]],
        }],
        tags: vec![ImportTag {
            path: vec!["Rig".to_string()],
            hidden: false,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, Vec::new()).unwrap();
    let id = doc.guide_ids()[0];
    (doc, id)
}

#[test]
fn transform_guide_translates_a_line_keeping_direction_and_span_exact() {
    let mut doc = Document::new();
    let id = doc
        .add_guide_line(Point3::new(1.0, 2.0, 3.0), Vec3::new(0.3, 0.4, 0.0))
        .unwrap();
    let Guide::Line {
        direction: dir0,
        span: span0,
        ..
    } = *doc.guide(id).unwrap()
    else {
        panic!("expected a Line guide")
    };

    let change = doc
        .transform_guide(id, &Transform::translation(Vec3::new(0.5, -1.0, 2.0)))
        .expect("move");
    assert_eq!(change.guides_touched, vec![id]);
    assert_eq!(doc.guide_ids(), vec![id], "the guide keeps its id");
    match *doc.guide(id).unwrap() {
        Guide::Line {
            origin,
            direction,
            span,
        } => {
            assert!(origin.approx_eq(Point3::new(1.5, 1.0, 5.0), 1e-12));
            // A translation leaves the direction bit-for-bit as it was:
            // repeated moves never drift it.
            assert_eq!(direction, dir0);
            assert_eq!(span, span0);
        }
        Guide::Point { .. } => panic!("expected a Line guide"),
    }
}

#[test]
fn transform_guide_moves_a_point() {
    let mut doc = Document::new();
    let id = doc.add_guide_point(Point3::new(1.0, 1.0, 1.0)).unwrap();
    doc.transform_guide(id, &Transform::translation(Vec3::new(0.0, 0.0, -3.0)))
        .expect("move");
    match *doc.guide(id).unwrap() {
        Guide::Point { position } => {
            assert!(position.approx_eq(Point3::new(1.0, 1.0, -2.0), 1e-12));
        }
        Guide::Line { .. } => panic!("expected a Point guide"),
    }
}

#[test]
fn transform_guide_rotates_a_line_and_its_stretch_with_it() {
    let (mut doc, id) = doc_with_tagged_segment_guide();
    // A quarter turn about Z: X turns to Y, (0, 1, 0) to (-1, 0, 0).
    let quarter =
        Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap();
    doc.transform_guide(id, &quarter).expect("rotate");
    match *doc.guide(id).unwrap() {
        Guide::Line {
            origin,
            direction,
            span,
        } => {
            assert!(origin.approx_eq(Point3::new(-1.0, 0.0, 0.0), 1e-12));
            assert!(direction.approx_eq(Vec3::new(0.0, 1.0, 0.0), 1e-12));
            let (from, to) = (span.from.unwrap(), span.to.unwrap());
            assert!((from + 1.0).abs() < 1e-12 && (to - 2.0).abs() < 1e-12);
        }
        Guide::Point { .. } => panic!("expected a Line guide"),
    }
    assert_eq!(doc.guide_tags(id), &[vec!["Rig".to_string()]], "tags stay");
}

#[test]
fn transform_guide_undo_redo_restores_exact_geometry() {
    let mut doc = Document::new();
    let id = doc
        .add_guide_line(Point3::new(0.1, 0.2, 0.3), Vec3::new(1.0, 1.0, 0.0))
        .unwrap();
    let before = *doc.guide(id).unwrap();
    let pose = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.7)
        .unwrap()
        .then(&Transform::translation(Vec3::new(0.3, 0.0, 1.1)));
    doc.transform_guide(id, &pose).unwrap();
    let after = *doc.guide(id).unwrap();
    assert_ne!(before, after);

    doc.undo().unwrap();
    assert_eq!(*doc.guide(id).unwrap(), before, "undo is bit-exact");
    doc.redo().unwrap();
    assert_eq!(*doc.guide(id).unwrap(), after, "redo is bit-exact");
}

#[test]
fn transform_guide_refusals_leave_the_document_untouched() {
    let mut doc = Document::new();
    let id = doc.add_guide_point(Point3::new(1.0e308, 0.0, 0.0)).unwrap();
    let gone = doc.add_guide_point(Point3::ORIGIN).unwrap();
    doc.delete_guide(gone).unwrap();
    // A handle from another document, past every slot `doc` has (a
    // slotmap key carries no document identity: a low one would alias).
    let mut other = Document::new();
    for _ in 0..2 {
        other.add_guide_point(Point3::ORIGIN).unwrap();
    }
    let stray = other.add_guide_point(Point3::ORIGIN).unwrap();
    let hash = doc.state_hash();
    let move_x = Transform::translation(Vec3::new(1.0, 0.0, 0.0));

    assert_eq!(
        doc.transform_guide(gone, &move_x),
        Err(DocumentError::UnknownGuide)
    );
    assert_eq!(
        doc.transform_guide(stray, &move_x),
        Err(DocumentError::UnknownGuide)
    );
    assert!(matches!(
        doc.transform_guide(id, &Transform::uniform_scale(0.0)),
        Err(DocumentError::Transform(_))
    ));
    // Overflows the position: refused, never clamped (rule 4).
    assert_eq!(
        doc.transform_guide(id, &Transform::translation(Vec3::new(1.0e308, 0.0, 0.0))),
        Err(DocumentError::DegenerateGuide)
    );
    assert_eq!(doc.state_hash(), hash, "document untouched on Err");
    doc.undo().unwrap();
    assert_eq!(
        doc.guide_ids(),
        vec![id, gone],
        "no undo entry pushed on Err"
    );
}

#[test]
fn duplicate_guide_array_places_copies_along_the_step_with_the_tags() {
    let (mut doc, src) = doc_with_tagged_segment_guide();
    let source = *doc.guide(src).unwrap();
    let step = Transform::translation(Vec3::new(0.0, 0.5, 0.0));
    let (copies, change) = doc
        .duplicate_guide_array(src, &step, NonZeroU32::new(3).unwrap())
        .expect("copy");
    assert_eq!(copies.len(), 3);
    assert_eq!(change.guides_touched, copies);
    assert_eq!(*doc.guide(src).unwrap(), source, "the source stays put");
    for (k, &c) in copies.iter().enumerate() {
        match *doc.guide(c).unwrap() {
            Guide::Line {
                origin,
                direction,
                span,
            } => {
                let y = 1.0 + 0.5 * (k as f64 + 1.0);
                assert!(origin.approx_eq(Point3::new(0.0, y, 0.0), 1e-12));
                assert_eq!(direction, Vec3::new(1.0, 0.0, 0.0));
                assert_eq!(span, source_span(&source));
            }
            Guide::Point { .. } => panic!("expected a Line guide"),
        }
        assert_eq!(doc.guide_tags(c), &[vec!["Rig".to_string()]]);
    }
}

fn source_span(g: &Guide) -> kernel::GuideSpan {
    match *g {
        Guide::Line { span, .. } => span,
        Guide::Point { .. } => panic!("expected a Line guide"),
    }
}

#[test]
fn duplicate_guide_array_is_one_undo_step_keeping_ids() {
    let mut doc = Document::new();
    let src = doc.add_guide_point(Point3::ORIGIN).unwrap();
    let (copies, _) = doc
        .duplicate_guide_array(
            src,
            &Transform::translation(Vec3::new(1.0, 0.0, 0.0)),
            NonZeroU32::new(4).unwrap(),
        )
        .unwrap();
    assert_eq!(doc.guide_ids().len(), 5);

    doc.undo().unwrap();
    assert_eq!(doc.guide_ids(), vec![src], "one undo hides every copy");
    doc.redo().unwrap();
    let mut expected = copies.clone();
    expected.insert(0, src);
    assert_eq!(doc.guide_ids(), expected, "redo restores the same ids");
}

#[test]
fn duplicate_guide_array_refusals_insert_nothing() {
    let mut doc = Document::new();
    let id = doc.add_guide_point(Point3::new(1.0e308, 0.0, 0.0)).unwrap();
    let hash = doc.state_hash();
    let one = NonZeroU32::new(1).unwrap();
    assert!(matches!(
        doc.duplicate_guide_array(id, &Transform::uniform_scale(0.0), one),
        Err(DocumentError::Transform(_))
    ));
    // Copy 1 fits, copy 2 overflows: the whole array refuses.
    assert_eq!(
        doc.duplicate_guide_array(
            id,
            &Transform::translation(Vec3::new(0.6e308, 0.0, 0.0)),
            NonZeroU32::new(2).unwrap(),
        ),
        Err(DocumentError::DegenerateGuide)
    );
    doc.delete_guide(id).unwrap();
    assert_eq!(
        doc.duplicate_guide_array(id, &Transform::translation(Vec3::ZERO), one),
        Err(DocumentError::UnknownGuide)
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), hash, "document untouched on Err");
    assert_eq!(doc.guide_ids(), vec![id]);
}

proptest! {
    /// A rigid pose carries a guide line as a rigid body: a point `t`
    /// along the line lands on the moved line at the same `t`, the
    /// direction stays unit-length, and undo restores the exact geometry.
    #[test]
    fn transform_guide_is_rigid_and_undoes_exactly(
        o in prop::array::uniform3(-10.0f64..10.0),
        d in prop::array::uniform3(-1.0f64..1.0),
        axis in prop::array::uniform3(-1.0f64..1.0),
        angle in -6.3f64..6.3,
        shift in prop::array::uniform3(-10.0f64..10.0),
        t in -5.0f64..5.0,
    ) {
        let dir = Vec3::new(d[0], d[1], d[2]);
        let axis = Vec3::new(axis[0], axis[1], axis[2]);
        prop_assume!(dir.length() > 1e-3 && axis.length() > 1e-3);
        let mut doc = Document::new();
        let origin = Point3::new(o[0], o[1], o[2]);
        let id = doc.add_guide_line(origin, dir).unwrap();
        let before = *doc.guide(id).unwrap();
        let Guide::Line { direction: d0, .. } = before else { unreachable!() };
        let pose = Transform::rotation(axis, angle)
            .unwrap()
            .then(&Transform::translation(Vec3::new(shift[0], shift[1], shift[2])));

        doc.transform_guide(id, &pose).unwrap();
        let Guide::Line { origin: o1, direction: d1, .. } = *doc.guide(id).unwrap() else {
            unreachable!()
        };
        prop_assert!((d1.length() - 1.0).abs() < 1e-12);
        let on_line = pose.apply_point(origin + d0 * t);
        prop_assert!(on_line.approx_eq(o1 + d1 * t, 1e-9));

        doc.undo().unwrap();
        prop_assert_eq!(*doc.guide(id).unwrap(), before);
    }

    /// Copy `k` of an array sits `k` steps from the source.
    #[test]
    fn duplicate_guide_array_spaces_copies_evenly(
        p in prop::array::uniform3(-10.0f64..10.0),
        s in prop::array::uniform3(-2.0f64..2.0),
        count in 1u32..8,
    ) {
        let mut doc = Document::new();
        let src = doc.add_guide_point(Point3::new(p[0], p[1], p[2])).unwrap();
        let step = Vec3::new(s[0], s[1], s[2]);
        let (copies, _) = doc
            .duplicate_guide_array(src, &Transform::translation(step), NonZeroU32::new(count).unwrap())
            .unwrap();
        prop_assert_eq!(copies.len(), count as usize);
        for (k, &c) in copies.iter().enumerate() {
            let Guide::Point { position } = *doc.guide(c).unwrap() else { unreachable!() };
            let expected = Point3::new(p[0], p[1], p[2]) + step * (k as f64 + 1.0);
            prop_assert!(position.approx_eq(expected, 1e-9));
        }
    }
}

// ------------------------------------------------------------------ slice

#[test]
fn slice_node_splits_solid_and_round_trips() {
    let mut doc = Document::new();
    let src = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert_eq!(doc.visible_object_ids(), vec![src]);

    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.5), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let ((a, b), _) = doc.slice_node(src, &plane).expect("slice");

    let visible = doc.visible_object_ids();
    assert_eq!(visible.len(), 2, "two pieces visible");
    assert!(visible.contains(&a) && visible.contains(&b));
    assert!(doc.object(src).is_none(), "source hidden");
    for id in [a, b] {
        assert_eq!(
            doc.object(id).unwrap().watertight(),
            WatertightState::Watertight
        );
    }

    doc.undo().expect("undo slice");
    assert_eq!(doc.visible_object_ids(), vec![src], "source restored");
    assert!(
        doc.object(a).is_none() && doc.object(b).is_none(),
        "pieces hidden"
    );

    doc.redo().expect("redo slice");
    let v = doc.visible_object_ids();
    assert_eq!(v.len(), 2);
    assert!(v.contains(&a) && v.contains(&b), "stable piece ids");
}

#[test]
fn slice_node_missing_plane_refused_and_untouched() {
    use kernel::SliceError;
    let mut doc = Document::new();
    let src = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let outside =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    assert!(matches!(
        doc.slice_node(src, &outside),
        Err(DocumentError::Slice(SliceError::PlaneMissesSolid))
    ));
    assert_eq!(
        doc.visible_object_ids(),
        vec![src],
        "refused slice leaves the document untouched"
    );
}

/// Replacing world-context ops (boolean / slice / push-through) consume their
/// operand(s) and emit fresh top-level solids. Applied to a **grouped** leaf
/// they would hide the operand but leave the parent group still listing the
/// consumed id — a tree-consistency violation (`debug_validate_tree`) found by
/// the determinism guard. They must be refused loudly (rule 4) and leave
/// the document untouched, so the group is never left pointing at a stale id.
#[test]
fn replacing_ops_refuse_a_grouped_leaf_and_leave_the_document_untouched() {
    let mut doc = Document::new();
    // A 4×4×1 slab with a centred 1×1 sub-face imprinted (so push-through has a
    // real sub-face to drive), plus a second box to combine / group with.
    let a = extrude_box(&mut doc, 0.0, 0.0, 4.0, 4.0, 0.0, 1.0);
    let top = top_face(doc.object(a).unwrap());
    let sub = match doc
        .apply_object_op(
            a,
            KernelOp::SplitFaceInner {
                face: top,
                loop_path: vec![
                    Point3::new(1.5, 1.5, 1.0),
                    Point3::new(2.5, 1.5, 1.0),
                    Point3::new(2.5, 2.5, 1.0),
                    Point3::new(1.5, 2.5, 1.0),
                ],
                restore: None,
                curves: Vec::new(),
                edge_attrs: Vec::new(),
            },
        )
        .expect("imprint sub-face")
        .0
    {
        KernelOpReport::FaceSplitInner(r) => r.sub_face,
        other => panic!("unexpected report {other:?}"),
    };
    let b = extrude_box(&mut doc, 6.0, 6.0, 7.0, 7.0, 0.0, 1.0);

    // Group both leaves: now `a` and `b` are members of `g`, not top-level.
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group the two boxes");
    assert_eq!(doc.node_parent(NodeId::Object(a)), Some(g));

    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.5), Vec3::new(0.0, 0.0, 1.0)).unwrap();

    // All three replacing ops refuse a grouped operand with GroupedOperand…
    assert_eq!(
        doc.boolean(BooleanOp::Union, a, b).map(|_| ()),
        Err(DocumentError::GroupedOperand),
        "boolean refuses a grouped operand"
    );
    assert_eq!(
        doc.slice_node(a, &plane).map(|_| ()),
        Err(DocumentError::GroupedOperand),
        "slice refuses a grouped source"
    );
    assert_eq!(
        doc.push_pull_through(a, sub, -2.0).map(|_| ()),
        Err(DocumentError::GroupedOperand),
        "push-through refuses a grouped source"
    );

    // …and each leaves the document untouched: both leaves still visible, the
    // group still lists exactly them (an invariant the debug validator that runs
    // after every mutation would have caught had any op partially applied).
    let visible = doc.visible_object_ids();
    assert_eq!(visible.len(), 2, "both leaves still visible");
    assert!(visible.contains(&a) && visible.contains(&b));
    assert_eq!(
        doc.group_members(g),
        Some(vec![NodeId::Object(a), NodeId::Object(b)]),
        "group membership intact — no stale/consumed id"
    );

    // The guard is precise: once ungrouped, the same slice succeeds.
    doc.ungroup(g).expect("ungroup");
    assert!(
        doc.slice_node(a, &plane).is_ok(),
        "slice works on the now-top-level object"
    );
}

// -------------------------------------------------- push-through subtract

#[test]
fn push_through_sub_face_punches_hole_and_round_trips() {
    let mut doc = Document::new();
    // 4×4×1 slab.
    let src = extrude_box(&mut doc, 0.0, 0.0, 4.0, 4.0, 0.0, 1.0);
    let top = top_face(doc.object(src).unwrap());

    // Imprint a centred 1×1 sub-face on top.
    let report = match doc
        .apply_object_op(
            src,
            KernelOp::SplitFaceInner {
                face: top,
                loop_path: vec![
                    Point3::new(1.5, 1.5, 1.0),
                    Point3::new(2.5, 1.5, 1.0),
                    Point3::new(2.5, 2.5, 1.0),
                    Point3::new(1.5, 2.5, 1.0),
                ],
                restore: None,
                curves: Vec::new(),
                edge_attrs: Vec::new(),
            },
        )
        .expect("imprint sub-face")
        .0
    {
        KernelOpReport::FaceSplitInner(r) => r,
        other => panic!("unexpected report {other:?}"),
    };
    let sub = report.sub_face;
    assert!(doc.object(src).unwrap().push_pull_overshoots(sub, -2.0));

    let (results, _) = doc.push_pull_through(src, sub, -2.0).expect("through");
    assert_eq!(results.len(), 1, "a centred hole leaves one solid");
    let holed = results[0];
    assert!(doc.object(src).is_none(), "source consumed");
    assert_eq!(doc.visible_object_ids(), vec![holed]);
    assert_eq!(
        doc.object(holed).unwrap().watertight(),
        WatertightState::Watertight
    );

    // Undo restores exactly the imprinted source (still a valid solid); redo
    // re-punches.
    doc.undo().expect("undo through");
    assert_eq!(doc.visible_object_ids(), vec![src], "source restored");
    assert!(doc.object(holed).is_none());

    doc.redo().expect("redo through");
    assert_eq!(doc.visible_object_ids(), vec![holed]);
}

// -----------------------------------------------  duplicate_node (Move+copy)

/// Duplicating an Object deep-clones its geometry at the placement offset: the
/// copy is a distinct, independent world object; the source is untouched; and
/// the action is one handle-stable undo step.
#[test]
fn duplicate_object_clones_geometry_at_offset_and_round_trips() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let original = doc.object(a).unwrap().clone();
    let c0 = centroid(&original);
    let offset = Vec3::new(3.0, 0.0, 0.0);

    let (root, change) = doc
        .duplicate_node(
            NodeId::Object(a),
            &Transform::translation(offset),
            kernel::LinkPolicy::Independent,
        )
        .expect("duplicate object");
    let b = match root {
        NodeId::Object(id) => id,
        _ => panic!("duplicating an object yields an object"),
    };

    assert_ne!(a, b, "the copy is a distinct handle");
    assert!(change.objects_touched.contains(&b));
    let visible = doc.visible_object_ids();
    assert!(visible.contains(&a) && visible.contains(&b), "both visible");
    assert!(
        doc.is_world_object(b),
        "the copy is an independent world object"
    );
    assert!(
        objects_equivalent(doc.object(a).unwrap(), &original),
        "the source is untouched"
    );
    assert!(
        approx_pt(centroid(doc.object(b).unwrap()), c0 + offset),
        "the copy is the source translated by the placement"
    );

    // Independence: editing the copy leaves the source put.
    doc.transform_object(b, &Transform::translation(Vec3::new(0.0, 0.0, 9.0)))
        .unwrap();
    assert!(
        approx_pt(centroid(doc.object(a).unwrap()), c0),
        "the source has its own geometry"
    );
    doc.undo().unwrap(); // undo the independence-probe transform

    // Undo the duplication: only the copy disappears; redo restores it.
    doc.undo().expect("undo duplicate");
    assert_eq!(
        doc.visible_object_ids(),
        vec![a],
        "undo removes the copy, keeps the source"
    );
    doc.redo().expect("redo duplicate");
    let visible = doc.visible_object_ids();
    assert!(visible.contains(&a) && visible.contains(&b));
    assert!(approx_pt(centroid(doc.object(b).unwrap()), c0 + offset));
}

/// Duplicating a Group clones the whole subtree into a new top-level group with
/// its own fresh leaves (none shared with the source); undo removes it wholesale.
#[test]
fn duplicate_group_clones_the_whole_subtree() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let orig_leaves: HashSet<ObjectId> = doc
        .leaf_objects_under(NodeId::Group(g))
        .into_iter()
        .collect();

    let (root, _) = doc
        .duplicate_node(
            NodeId::Group(g),
            &Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            kernel::LinkPolicy::Independent,
        )
        .unwrap();
    let g2 = match root {
        NodeId::Group(id) => id,
        _ => panic!("a group copy is a group"),
    };
    assert_ne!(g, g2);
    assert!(doc.top_level_nodes().contains(&NodeId::Group(g2)));

    let new_leaves = doc.leaf_objects_under(NodeId::Group(g2));
    assert_eq!(new_leaves.len(), orig_leaves.len(), "same leaf count");
    assert!(
        new_leaves.iter().all(|o| !orig_leaves.contains(o)),
        "the copy has its own distinct leaves"
    );

    doc.undo().unwrap();
    assert!(!doc.top_level_nodes().contains(&NodeId::Group(g2)));
    for o in &new_leaves {
        assert!(
            !doc.visible_object_ids().contains(o),
            "copied leaves are hidden on undo"
        );
    }
}

/// Duplicating an Instance places another instance of the **same definition**
/// (geometry stays shared — unlike make_unique) at `pose.then(placement)`.
#[test]
fn duplicate_instance_shares_the_definition_at_offset_pose() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let offset = Vec3::new(4.0, 0.0, 0.0);

    let (root, _) = doc
        .duplicate_node(
            NodeId::Instance(inst),
            &Transform::translation(offset),
            kernel::LinkPolicy::Independent,
        )
        .unwrap();
    let inst2 = match root {
        NodeId::Instance(id) => id,
        _ => panic!("an instance copy is an instance"),
    };
    assert_ne!(inst, inst2);
    assert_eq!(
        doc.instance_def(inst2),
        Some(comp),
        "the copy shares the source's definition (not a fresh make_unique def)"
    );
    assert!(doc.instances_of(comp).contains(&inst) && doc.instances_of(comp).contains(&inst2));

    let probe = Point3::new(0.3, 0.7, 0.2);
    let expected = Transform::IDENTITY.then(&Transform::translation(offset));
    assert!(
        doc.instance_pose(inst2)
            .unwrap()
            .apply_point(probe)
            .approx_eq(expected.apply_point(probe), 1e-9),
        "the copy's pose is the source pose composed with the placement"
    );

    doc.undo().unwrap();
    assert!(
        !doc.top_level_nodes().contains(&NodeId::Instance(inst2)),
        "undo removes the copied instance"
    );
}

/// A singular placement and a stale source are refused — the document is
/// left exactly as it was (a partial clone is rolled back). A reflecting
/// placement is accepted and baked as a mirrored copy.
#[test]
fn duplicate_refuses_bad_placement_and_stale_node() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);

    assert_eq!(
        doc.duplicate_node(
            NodeId::Object(a),
            &Transform::uniform_scale(0.0),
            kernel::LinkPolicy::Independent
        )
        .map(|_| ()),
        Err(DocumentError::Transform(TransformError::Singular))
    );
    assert_eq!(
        doc.visible_object_ids(),
        vec![a],
        "a refused duplicate leaves the document untouched"
    );
    // A mirrored duplicate is a legal placement: it bakes a mirrored copy.
    let (copy, _) = doc
        .duplicate_node(
            NodeId::Object(a),
            &Transform::uniform_scale(-1.0),
            kernel::LinkPolicy::Independent,
        )
        .expect("a reflecting duplicate bakes");
    let copy_id = match copy {
        NodeId::Object(o) => o,
        other => panic!("expected an object copy, got {other:?}"),
    };
    let co = doc.object(copy_id).unwrap();
    assert!(co.validate().is_ok());
    assert_eq!(co.watertight(), WatertightState::Watertight);
    assert!(co.signed_volume() > 0.0);
    doc.undo().expect("undo the mirrored duplicate");
    let bogus = ObjectId::default();
    assert_eq!(
        doc.duplicate_node(
            NodeId::Object(bogus),
            &Transform::IDENTITY,
            kernel::LinkPolicy::Independent
        )
        .map(|_| ()),
        Err(DocumentError::UnknownObject)
    );

    // No refused call left a stray action behind: the only thing on the undo
    // stack is the original extrude, so one undo empties the document.
    doc.undo().expect("undo the extrude");
    assert!(
        doc.visible_object_ids().is_empty(),
        "refused duplicates pushed no undo entry"
    );
    assert!(!doc.can_undo());
}

// -------------------------------------------  duplicate_nodes_array (×N / /N)

/// An external array (`×N`): N copies of the source at step, 2·step, …,
/// N·step — the source untouched — and the WHOLE array is one undo step:
/// a single undo removes every copy, a single redo restores them all.
#[test]
fn array_copy_places_evenly_spaced_copies_as_one_undo_step() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let original = doc.object(a).unwrap().clone();
    let c0 = centroid(&original);
    let step = Vec3::new(3.0, 0.0, 0.0);

    let (roots, change) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(a)],
            &Transform::translation(step),
            NonZeroU32::new(3).unwrap(),
            kernel::LinkPolicy::Independent,
        )
        .expect("array duplicate");
    assert_eq!(roots.len(), 3, "three copies for count = 3");

    let copies: Vec<ObjectId> = roots
        .iter()
        .map(|&r| match r {
            NodeId::Object(id) => id,
            _ => panic!("an object copy is an object"),
        })
        .collect();
    for (k, &b) in copies.iter().enumerate() {
        assert_ne!(a, b, "each copy is a distinct handle");
        assert!(change.objects_touched.contains(&b));
        let expected = c0 + step * ((k + 1) as f64);
        assert!(
            approx_pt(centroid(doc.object(b).unwrap()), expected),
            "copy {} sits at {}·step",
            k + 1,
            k + 1
        );
    }
    assert!(
        objects_equivalent(doc.object(a).unwrap(), &original),
        "the source is untouched"
    );
    assert_eq!(doc.visible_object_ids().len(), 4, "source + three copies");

    // ONE undo removes the whole array; ONE redo restores it.
    doc.undo().expect("undo the array");
    assert_eq!(
        doc.visible_object_ids(),
        vec![a],
        "a single undo removes every copy"
    );
    doc.redo().expect("redo the array");
    let visible = doc.visible_object_ids();
    assert_eq!(visible.len(), 4);
    for (k, &b) in copies.iter().enumerate() {
        assert!(visible.contains(&b), "redo restores every copy");
        assert!(approx_pt(
            centroid(doc.object(b).unwrap()),
            c0 + step * ((k + 1) as f64)
        ));
    }
}

/// `count = 1` degenerates to exactly `duplicate_node`: one copy at the step
/// offset, one undo step.
#[test]
fn array_copy_count_one_matches_single_duplicate() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let c0 = centroid(doc.object(a).unwrap());
    let step = Vec3::new(0.0, 2.0, 0.0);

    let (roots, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Object(a)],
            &Transform::translation(step),
            NonZeroU32::new(1).unwrap(),
            kernel::LinkPolicy::Independent,
        )
        .expect("array duplicate of one");
    assert_eq!(roots.len(), 1);
    let b = match roots[0] {
        NodeId::Object(id) => id,
        _ => panic!("an object copy is an object"),
    };
    assert!(approx_pt(centroid(doc.object(b).unwrap()), c0 + step));

    doc.undo().expect("undo the copy");
    assert_eq!(doc.visible_object_ids(), vec![a]);
}

/// Array-copying an instance stamps N more instances of the SAME definition
/// (geometry shared — never a fresh make_unique def), each at the composed
/// pose; an object in the same call gets independent baked copies.
#[test]
fn array_copy_of_instances_shares_the_definition() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let free = extrude_box(&mut doc, 5.0, 5.0, 6.0, 6.0, 0.0, 1.0);
    let step = Vec3::new(4.0, 0.0, 0.0);

    let (roots, _) = doc
        .duplicate_nodes_array(
            &[NodeId::Instance(inst), NodeId::Object(free)],
            &Transform::translation(step),
            NonZeroU32::new(2).unwrap(),
            kernel::LinkPolicy::Independent,
        )
        .expect("mixed array duplicate");
    assert_eq!(roots.len(), 4, "two copies of each of two sources");

    let mut new_instances = Vec::new();
    let mut new_objects = Vec::new();
    for r in roots {
        match r {
            NodeId::Instance(id) => new_instances.push(id),
            NodeId::Object(id) => new_objects.push(id),
            NodeId::Group(_) => panic!("no group sources were listed"),
        }
    }
    assert_eq!(new_instances.len(), 2);
    assert_eq!(new_objects.len(), 2);

    for (k, &i2) in new_instances.iter().enumerate() {
        assert_eq!(
            doc.instance_def(i2),
            Some(comp),
            "each instance copy shares the source's definition"
        );
        let probe = Point3::new(0.3, 0.7, 0.2);
        let expected = Transform::IDENTITY.then(&Transform::translation(step * ((k + 1) as f64)));
        assert!(
            doc.instance_pose(i2)
                .unwrap()
                .apply_point(probe)
                .approx_eq(expected.apply_point(probe), 1e-9),
            "copy {}'s pose composes the step {} times",
            k + 1,
            k + 1
        );
    }
    assert_eq!(
        doc.instances_of(comp).len(),
        3,
        "source + two shared-definition copies"
    );
    for &b in &new_objects {
        assert!(doc.is_world_object(b), "object copies are independent");
    }

    // One undo drops all four copies at once.
    doc.undo().expect("undo the array");
    assert_eq!(doc.instances_of(comp), vec![inst]);
    assert_eq!(doc.visible_object_ids(), vec![free]);
}

/// Empty selections, repeated nodes, stale handles, and singular/reflecting
/// steps are refused — the document untouched, nothing pushed onto undo.
#[test]
fn array_copy_rejects_bad_input_without_touching_the_document() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let one = NonZeroU32::new(1).unwrap();
    let t = Transform::translation(Vec3::new(1.0, 0.0, 0.0));

    assert_eq!(
        doc.duplicate_nodes_array(&[], &t, one, kernel::LinkPolicy::Independent)
            .map(|_| ()),
        Err(DocumentError::EmptySelection)
    );
    assert_eq!(
        doc.duplicate_nodes_array(
            &[NodeId::Object(a), NodeId::Object(a)],
            &t,
            one,
            kernel::LinkPolicy::Independent
        )
        .map(|_| ()),
        Err(DocumentError::DuplicateMember)
    );
    let bogus = ObjectId::default();
    assert_eq!(
        doc.duplicate_nodes_array(
            &[NodeId::Object(bogus)],
            &t,
            one,
            kernel::LinkPolicy::Independent
        )
        .map(|_| ()),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.duplicate_nodes_array(
            &[NodeId::Object(a)],
            &Transform::uniform_scale(0.0),
            one,
            kernel::LinkPolicy::Independent
        )
        .map(|_| ()),
        Err(DocumentError::Transform(TransformError::Singular))
    );
    assert_eq!(
        doc.visible_object_ids(),
        vec![a],
        "refused arrays leave the document untouched"
    );
    // A reflecting array step bakes mirrored copies.
    let made = doc
        .duplicate_nodes_array(
            &[NodeId::Object(a)],
            &Transform::uniform_scale(-1.0),
            one,
            kernel::LinkPolicy::Independent,
        )
        .expect("a reflecting array bakes");
    assert!(!made.0.is_empty());
    doc.undo().expect("undo the mirrored array");

    // No refused call left a stray action behind.
    doc.undo().expect("undo the extrude");
    assert!(doc.visible_object_ids().is_empty());
    assert!(!doc.can_undo(), "refused arrays pushed no undo entry");
}

proptest! {
    /// Placement math across random translations and counts: copy k of a box
    /// sits at exactly k·step from the source (within tolerance), and one
    /// undo/redo round-trip is an identity on the visible set.
    #[test]
    fn array_copy_spacing_is_k_times_step(
        dx in -5.0f64..5.0,
        dy in -5.0f64..5.0,
        dz in -5.0f64..5.0,
        count in 1u32..5,
    ) {
        // A ~zero step is a legal placement for duplication (copies stack in
        // place), so no rejection band is needed.
        let mut doc = Document::new();
        let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
        let c0 = centroid(doc.object(a).unwrap());
        let step = Vec3::new(dx, dy, dz);

        let (roots, _) = doc
            .duplicate_nodes_array(
                &[NodeId::Object(a)],
                &Transform::translation(step),
                NonZeroU32::new(count).unwrap(), kernel::LinkPolicy::Independent,
            )
            .expect("array duplicate");
        prop_assert_eq!(roots.len(), count as usize);
        for (k, &r) in roots.iter().enumerate() {
            let b = match r {
                NodeId::Object(id) => id,
                _ => panic!("an object copy is an object"),
            };
            let expected = c0 + step * ((k + 1) as f64);
            prop_assert!(
                approx_pt(centroid(doc.object(b).unwrap()), expected),
                "copy {} of {} must sit at k·step", k + 1, count
            );
        }

        let before: HashSet<ObjectId> = doc.visible_object_ids().into_iter().collect();
        doc.undo().expect("undo the array");
        prop_assert_eq!(doc.visible_object_ids(), vec![a]);
        doc.redo().expect("redo the array");
        let after: HashSet<ObjectId> = doc.visible_object_ids().into_iter().collect();
        prop_assert_eq!(before, after, "undo/redo is an identity on the visible set");
    }
}

// ------------------------------------------------------ history generation

/// The history generation bumps on every recorded action, on undo, and on
/// redo — and on NOTHING else: the non-undoable view-state setters
/// (tag visibility, user-hide) leave it untouched even though they change
/// what renders.
#[test]
fn history_generation_tracks_pushes_undo_and_redo_only() {
    let mut doc = Document::new();
    let g0 = doc.history_generation();

    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let g1 = doc.history_generation();
    assert!(g1 > g0, "a recorded action bumps the generation");

    doc.undo().expect("undo the extrude");
    let g2 = doc.history_generation();
    assert!(g2 > g1, "undo bumps the generation");

    doc.redo().expect("redo the extrude");
    let g3 = doc.history_generation();
    assert!(g3 > g2, "redo bumps the generation");

    // View-state edits are deliberately not undoable and must not move the
    // token — hiding things to declutter must not end an armed refinement.
    doc.set_node_user_hidden(NodeId::Object(a), true);
    doc.set_node_user_hidden(NodeId::Object(a), false);
    doc.set_tag_hidden(vec!["walls".to_string()], true);
    doc.set_tag_hidden(vec!["walls".to_string()], false);
    assert_eq!(
        doc.history_generation(),
        g3,
        "view-state toggles leave the generation untouched"
    );
}

/// The guard failure the adversarial review reproduced: a net-zero pair of
/// undoable edits (a tag added, then removed) restores `state_hash` exactly
/// — content identity — while pushing two real actions, so the top of the
/// undo stack is no longer the array commit and an undo would silently eat
/// the tag edit instead. `history_generation` is the discriminator.
#[test]
fn net_zero_tag_pair_restores_the_hash_but_not_the_generation() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.duplicate_nodes_array(
        &[NodeId::Object(a)],
        &Transform::translation(Vec3::new(2.0, 0.0, 0.0)),
        NonZeroU32::new(1).unwrap(),
        kernel::LinkPolicy::Independent,
    )
    .expect("copy commit");
    let hash = doc.state_hash();
    let generation = doc.history_generation();
    let visible = doc.visible_object_ids();

    let tag = vec!["walls".to_string()];
    doc.add_node_tag(NodeId::Object(a), tag.clone())
        .expect("add tag");
    doc.remove_node_tag(NodeId::Object(a), &tag)
        .expect("remove tag");

    assert_eq!(doc.state_hash(), hash, "the content hash is restored");
    assert_ne!(
        doc.history_generation(),
        generation,
        "the history generation is not — two actions were pushed"
    );

    // Undoing now retracts the tag REMOVAL, not the array commit: the
    // visible set is untouched, which is exactly why a hash-guarded caller
    // must not fire this undo expecting to retract its copies.
    doc.undo().expect("undo the tag removal");
    assert_eq!(
        doc.visible_object_ids(),
        visible,
        "the copies survive — the undo consumed the tag edit"
    );
}

// ----------------------------------------------------------- torture mode

#[test]
fn torture_mode_toggles_and_passes_a_real_op_sequence() {
    let mut doc = Document::new();
    assert!(!doc.torture_mode(), "torture mode is off by default");
    doc.set_torture_mode(true);
    assert!(doc.torture_mode());

    // Under torture mode the always-on topology validator runs after *every*
    // op (release included). A representative build → boolean → transform →
    // duplicate → delete → slice sequence must complete cleanly: each op's
    // result passes the validator, so none of these `expect`s — nor the post-op
    // torture validation — panics. (Slice goes last because it consumes `u`.)
    let a = extrude_box(&mut doc, 0.0, 0.0, 2.0, 2.0, 0.0, 2.0);
    // A second box moved into overlap with `a` (interpenetration is allowed
    // everywhere in Hew), giving the union a real coplanar-seam job.
    let b = extrude_box(&mut doc, 4.0, 1.0, 6.0, 3.0, 0.0, 3.0);
    doc.transform_object(b, &Transform::translation(Vec3::new(-3.0, 0.0, 0.0)))
        .expect("move b into overlap");
    let (u, _) = doc
        .boolean(BooleanOp::Union, a, b)
        .expect("union under torture");
    doc.transform_object(u, &Transform::translation(Vec3::new(1.0, 0.0, 0.0)))
        .expect("translate under torture");
    let dup = doc
        .duplicate_node(
            NodeId::Object(u),
            &Transform::translation(Vec3::new(6.0, 0.0, 0.0)),
            kernel::LinkPolicy::Independent,
        )
        .expect("duplicate under torture")
        .0;
    doc.delete_node(dup).expect("delete under torture");
    let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("slice plane");
    let _ = doc.slice_node(u, &plane); // exercises the slice path; tolerate refusal

    doc.set_torture_mode(false);
    assert!(!doc.torture_mode());
}

// ------------------------------------------------- sketch drawing gestures
//
// One drawing gesture (a whole rectangle/circle, or one committed Line
// segment) = one undo step. The first gesture on a freshly-added sketch folds
// the sketch's creation into that step, so undoing it removes the sketch from
// view entirely — no empty ghost in the sketch list.

#[test]
fn sketch_gesture_groups_a_rectangle_into_one_undo_step() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());

    doc.begin_sketch_gesture(s).expect("begin gesture");
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.end_sketch_gesture(s).expect("end gesture");

    assert!(doc.can_undo(), "the gesture is one undoable step");
    let region = only_region(&doc, s);

    // ONE undo removes the whole rectangle — and, because this gesture drew
    // the first geometry into a fresh sketch, the sketch itself vanishes.
    doc.undo().expect("undo the gesture");
    assert!(
        doc.sketch(s).is_none(),
        "created-by-gesture sketch is hidden"
    );
    assert!(doc.sketch_ids().is_empty(), "no empty ghost in the list");
    assert!(!doc.can_undo(), "nothing left to undo");

    // Redo brings back the sketch, its rectangle, and the same region handle.
    doc.redo().expect("redo the gesture");
    let sk = doc.sketch(s).expect("sketch is visible again");
    assert_eq!(sk.edges().len(), 4);
    assert_eq!(only_region(&doc, s), region, "region handle is stable");
}

#[test]
fn second_gesture_on_same_sketch_undoes_independently() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());

    doc.begin_sketch_gesture(s).expect("begin first");
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.end_sketch_gesture(s).expect("end first");

    doc.begin_sketch_gesture(s).expect("begin second");
    draw_rect(&mut doc, s, 2.0, 0.0, 3.0, 1.0);
    doc.end_sketch_gesture(s).expect("end second");
    assert_eq!(doc.sketch(s).expect("live").edges().len(), 8);

    // Undo #1 removes only the second rectangle; the sketch stays visible.
    doc.undo().expect("undo second gesture");
    let sk = doc.sketch(s).expect("sketch still visible");
    assert_eq!(sk.edges().len(), 4, "first rectangle survives");

    // Undo #2 removes the first rectangle AND the sketch (creation folded in).
    doc.undo().expect("undo first gesture");
    assert!(doc.sketch(s).is_none());

    // Redo both restores everything.
    doc.redo().expect("redo first");
    doc.redo().expect("redo second");
    assert_eq!(doc.sketch(s).expect("live").edges().len(), 8);
}

#[test]
fn unchanged_gesture_records_nothing() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).expect("begin");
    doc.end_sketch_gesture(s).expect("end");
    assert!(!doc.can_undo(), "an empty gesture is undo-invisible");

    // ... and the NEXT gesture still counts as the creating one.
    doc.begin_sketch_gesture(s).expect("begin again");
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.end_sketch_gesture(s).expect("end again");
    doc.undo().expect("undo");
    assert!(
        doc.sketch(s).is_none(),
        "creation folded into the real gesture"
    );
}

/// The gesture bracket is NOT a transaction, and the difference is what a UI
/// caller replaying geometry into a sketch has to be written against.
///
/// [`Sketch::add_segment`] mutates the live sketch the moment it is called;
/// the bracket only decides what the UNDO LOG gets when it closes. So the two
/// ways to leave a bracket are not variations on a theme:
///
/// - [`Document::cancel_sketch_gesture`] is a cancel-BEFORE-mutate primitive.
///   It drops the pending snapshot and LEAVES everything the bracket already
///   added, with no undo entry — geometry stranded where undo cannot reach.
/// - [`Document::end_sketch_gesture`] is the recovery: it diffs against the
///   snapshot and records whatever actually landed as ONE undo step.
///
/// Pinned as executable spec because the prose contract alone was enough for
/// a caller to cancel a half-applied replay and strand its geometry. The
/// generation assertions are the premise of the UI's retraction guard (only
/// retract a step you can prove is yours and on top).
#[test]
fn cancel_after_a_mutation_strands_it_while_end_records_it() {
    let seg = |doc: &mut Document, s: kernel::SketchId| {
        doc.sketch_mut(s)
            .expect("sketch is live")
            .add_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
            .expect("segment lands");
    };

    // CANCEL after an add: the segment stays live, and nothing can undo it.
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let gen0 = doc.history_generation();
    doc.begin_sketch_gesture(s).expect("begin");
    seg(&mut doc, s);
    assert!(doc.cancel_sketch_gesture(), "a gesture was open");
    assert_eq!(
        doc.sketch(s).expect("sketch is live").edges().len(),
        1,
        "cancel does NOT restore the snapshot — the add stays"
    );
    assert!(
        !doc.can_undo(),
        "and it is outside the undo log entirely: stranded geometry"
    );
    assert_eq!(
        doc.history_generation(),
        gen0,
        "a cancelled gesture records nothing, so the generation cannot move"
    );

    // END after the same add: it becomes exactly one undo step, and one undo
    // takes it back out.
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let gen0 = doc.history_generation();
    doc.begin_sketch_gesture(s).expect("begin");
    seg(&mut doc, s);
    doc.end_sketch_gesture(s).expect("end");
    assert_eq!(
        doc.history_generation(),
        gen0 + 1,
        "a recording gesture moves the generation by exactly one"
    );
    assert!(doc.can_undo(), "the partial is reachable from the undo log");
    doc.undo().expect("undo the partial");
    assert!(
        doc.sketch(s).is_none(),
        "one undo removes the whole partial (creation folded in)"
    );

    // A NO-OP gesture records nothing and must not move the generation — a
    // caller guarding on it would otherwise retract an unrelated action.
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).expect("begin");
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.end_sketch_gesture(s).expect("end");
    let gen1 = doc.history_generation();
    doc.begin_sketch_gesture(s).expect("begin no-op");
    doc.end_sketch_gesture(s).expect("end no-op");
    assert_eq!(
        doc.history_generation(),
        gen1,
        "an unchanged gesture is undo-invisible AND history-invisible"
    );
}

#[test]
fn gesture_undo_interleaved_with_extrude_keeps_entity_handles_stable() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).expect("begin");
    draw_rect(&mut doc, s, 0.0, 0.0, 1.0, 1.0);
    doc.end_sketch_gesture(s).expect("end");

    let r = only_region(&doc, s);
    let (obj, _) = doc.extrude_region(s, r, 1.0).expect("extrude");
    assert!(doc.visible_object_ids().contains(&obj));

    // LIFO: undo the extrude first, then the drawing gesture. The object
    // and sketch handles stay stable; the restored outline's edge/region
    // handles are fresh (re-insertion), so re-query.
    doc.undo().expect("undo extrude");
    assert!(!doc.visible_object_ids().contains(&obj));
    assert_eq!(
        doc.sketch(s).expect("live").edges().len(),
        4,
        "outline restored, extrudable again"
    );
    assert_eq!(doc.extrudable_regions(s).expect("live").len(), 1);

    doc.undo().expect("undo gesture");
    assert!(doc.sketch(s).is_none());

    // Redo the full history: sketch, then solid.
    doc.redo().expect("redo gesture");
    doc.redo().expect("redo extrude");
    assert!(doc.visible_object_ids().contains(&obj));
    assert!(
        doc.sketch(s).is_none(),
        "redone extrude re-consumed the sketch (emptied, ceased to exist)"
    );
}

#[test]
fn gesture_bracket_misuse_errors_loudly() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());

    // end without begin
    assert!(matches!(
        doc.end_sketch_gesture(s),
        Err(DocumentError::SketchGestureNotOpen)
    ));

    // begin while open
    doc.begin_sketch_gesture(s).expect("begin");
    assert!(matches!(
        doc.begin_sketch_gesture(s),
        Err(DocumentError::SketchGestureAlreadyOpen)
    ));

    // end for a different sketch than the open one
    let other = doc.add_sketch(ground());
    assert!(matches!(
        doc.end_sketch_gesture(other),
        Err(DocumentError::SketchGestureNotOpen)
    ));

    // cancel drops the bracket without recording
    assert!(doc.cancel_sketch_gesture());
    assert!(!doc.cancel_sketch_gesture(), "nothing left to cancel");
    assert!(matches!(
        doc.end_sketch_gesture(s),
        Err(DocumentError::SketchGestureNotOpen)
    ));
    assert!(!doc.can_undo());

    // begin on a deleted (hidden) sketch
    doc.delete_sketch(s).expect("delete");
    assert!(matches!(
        doc.begin_sketch_gesture(s),
        Err(DocumentError::UnknownSketch)
    ));
}

// ══════════════════════════════════ group ops (the group-ops design) ═════

// -------------------------------------------- group duplication hardening

/// Duplicating a nested group deep-clones the whole subtree: nested groups
/// become new groups, instances become new instances of the SAME definition,
/// and names / tags / base materials / painted faces all carry over.
#[test]
fn duplicate_nested_group_clones_structure_instances_and_attributes() {
    let mut doc = Document::new();
    // Inner content: a painted, named, tagged object plus a component instance.
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    doc.set_object_material(a, Some(red)).unwrap();
    let a_top = face_with_normal(&doc, a, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(a, a_top, Some(blue)).unwrap();
    doc.set_node_name(NodeId::Object(a), Some("Leg".into()))
        .unwrap();
    doc.add_node_tag(NodeId::Object(a), vec!["Furniture".into()])
        .unwrap();

    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(b)]).unwrap();
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);

    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Instance(inst)])
        .unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
        .unwrap();
    doc.set_node_name(NodeId::Group(outer), Some("Assembly".into()))
        .unwrap();

    let offset = Vec3::new(0.0, 10.0, 0.0);
    let hash_before = doc.state_hash();
    let (root, _) = doc
        .duplicate_node(
            NodeId::Group(outer),
            &Transform::translation(offset),
            kernel::LinkPolicy::Independent,
        )
        .expect("duplicate nested group");
    let hash_after = doc.state_hash();
    let outer2 = match root {
        NodeId::Group(id) => id,
        _ => panic!("a group copy is a group"),
    };
    assert_ne!(outer, outer2);

    // Structure mirrored: [Group(inner2), Object(c2)] / [Object(a2), Instance(inst2)].
    let outer2_members = doc.group_members(outer2).unwrap();
    assert_eq!(outer2_members.len(), 2);
    let inner2 = match outer2_members[0] {
        NodeId::Group(id) => id,
        _ => panic!("first member of the copy mirrors the source (a group)"),
    };
    assert!(matches!(outer2_members[1], NodeId::Object(_)));
    let inner2_members = doc.group_members(inner2).unwrap();
    assert_eq!(inner2_members.len(), 2);
    let a2 = match inner2_members[0] {
        NodeId::Object(id) => id,
        _ => panic!("nested object clone"),
    };
    let inst2 = match inner2_members[1] {
        NodeId::Instance(id) => id,
        _ => panic!("nested instance clone"),
    };

    // The cloned instance shares the SAME definition (never an implicit
    // make-unique) at the composed pose.
    assert_eq!(doc.instance_def(inst2), Some(comp));
    assert_eq!(doc.component_ids().len(), 1, "no new definition was minted");
    let probe = Point3::new(0.2, 0.4, 0.6);
    assert!(
        doc.instance_pose(inst2)
            .unwrap()
            .apply_point(probe)
            .approx_eq(probe + offset, 1e-9),
        "instance pose composed with the placement"
    );

    // Attributes carried over; geometry offset; leaves distinct.
    assert_ne!(a2, a);
    assert_eq!(doc.object_name(a2), Some("Leg"));
    assert_eq!(
        doc.node_tags(NodeId::Object(a2)),
        &[vec![String::from("Furniture")]]
    );
    assert_eq!(doc.object(a2).unwrap().default_material(), Some(red));
    assert_eq!(faces_painted(&doc, a2, blue), 1, "painted face survives");
    assert_eq!(doc.group_name(outer2), Some("Assembly"));
    assert!(approx_pt(
        centroid(doc.object(a2).unwrap()),
        centroid(doc.object(a).unwrap()) + offset
    ));

    // Independence: moving the copy's leaf leaves the source put.
    let a_centroid = centroid(doc.object(a).unwrap());
    doc.transform_object(a2, &Transform::translation(Vec3::new(0.0, 0.0, 5.0)))
        .unwrap();
    assert!(approx_pt(centroid(doc.object(a).unwrap()), a_centroid));
    doc.undo().unwrap(); // drop the probe transform

    // One undo step removes the WHOLE copy, exactly; redo restores it exactly.
    doc.undo().expect("undo duplicate");
    assert_eq!(doc.state_hash(), hash_before, "undo is exact");
    assert!(!doc.top_level_nodes().contains(&NodeId::Group(outer2)));
    doc.redo().expect("redo duplicate");
    assert_eq!(doc.state_hash(), hash_after, "redo is exact");
}

proptest! {
    /// Property (the group-ops design §1): duplicating a group undoes to
    /// the exact prior document, and redoes to the exact copied document,
    /// under arbitrary translations.
    #[test]
    fn duplicate_group_round_trips_exactly(
        dx in -10.0..10.0f64,
        dy in -10.0..10.0f64,
        dz in -10.0..10.0f64,
    ) {
        let mut doc = Document::new();
        let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
        let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
        let (inner, _) = doc
            .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
            .unwrap();
        let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
        let (outer, _) = doc
            .group_nodes(&[NodeId::Group(inner), NodeId::Object(c)])
            .unwrap();

        let hash_before = doc.state_hash();
        doc.duplicate_node(
            NodeId::Group(outer),
            &Transform::translation(Vec3::new(dx, dy, dz)), kernel::LinkPolicy::Independent,
        )
        .expect("duplicate nested group");
        let hash_after = doc.state_hash();

        doc.undo().expect("undo duplicate");
        prop_assert_eq!(doc.state_hash(), hash_before, "undo is exact");
        doc.redo().expect("redo duplicate");
        prop_assert_eq!(doc.state_hash(), hash_after, "redo is exact");
    }
}

/// Divergence-theorem signed volume, fan-triangulating every loop of every
/// face — hole loops wind opposite the outer, so their fans subtract
/// correctly. Boolean results can carry annulus faces (a seam strictly inside
/// a face), which the hole-free `signed_volume` above overcounts.
fn enclosed_volume(obj: &Object) -> f64 {
    let mut six_v = 0.0;
    for f in obj.faces().values() {
        for lid in std::iter::once(f.outer_loop).chain(f.inner_loops.iter().copied()) {
            let p: Vec<Vec3> = obj.loop_positions(lid).map(|pt| pt.to_vec()).collect();
            for i in 1..p.len().saturating_sub(1) {
                six_v += p[0].dot(p[i].cross(p[i + 1]));
            }
        }
    }
    six_v / 6.0
}

// ------------------------------------------------ boolean_nodes (group booleans)

/// Union of two overlapping groups fuses every solid under both into ONE
/// watertight top-level Object; both operand subtrees are consumed; undo and
/// redo restore the exact document states.
#[test]
fn boolean_nodes_union_of_two_groups_yields_one_solid_and_round_trips() {
    let mut doc = Document::new();
    // Group A: two overlapping boxes; group B: two overlapping boxes, with
    // B's first box overlapping A's second. No coplanar faces anywhere.
    let a1 = extrude_box(&mut doc, 0.0, 0.0, 2.0, 2.0, 0.0, 2.0);
    let a2 = extrude_box(&mut doc, 1.0, 1.0, 3.0, 3.0, 0.5, 2.0);
    let b1 = extrude_box(&mut doc, 2.5, 1.5, 4.5, 2.75, 1.0, 1.0);
    let b2 = extrude_box(&mut doc, 4.0, 1.6, 5.0, 2.6, 1.2, 1.0);
    let (ga, _) = doc
        .group_nodes(&[NodeId::Object(a1), NodeId::Object(a2)])
        .unwrap();
    let (gb, _) = doc
        .group_nodes(&[NodeId::Object(b1), NodeId::Object(b2)])
        .unwrap();

    let hash_before = doc.state_hash();
    let (root, change) = doc
        .boolean_nodes(BooleanOp::Union, NodeId::Group(ga), NodeId::Group(gb))
        .expect("group union");
    let hash_after = doc.state_hash();

    let result = match root {
        NodeId::Object(id) => id,
        _ => panic!("a connected union is a single plain Object"),
    };
    assert!(change.objects_touched.contains(&result));
    assert_eq!(
        doc.visible_object_ids(),
        vec![result],
        "every operand leaf was consumed"
    );
    assert_eq!(
        doc.top_level_nodes(),
        vec![NodeId::Object(result)],
        "both operand groups were consumed"
    );
    assert_eq!(
        doc.object(result).unwrap().watertight(),
        WatertightState::Watertight
    );
    let expected_volume = {
        // Inclusion-exclusion over the four boxes (pairwise overlaps only:
        // a1∩a2, a2∩b1, b1∩b2 — no triple overlaps by construction).
        let v = |x0: f64, y0: f64, x1: f64, y1: f64, z0: f64, z1: f64| {
            (x1 - x0) * (y1 - y0) * (z1 - z0)
        };
        v(0.0, 0.0, 2.0, 2.0, 0.0, 2.0) + v(1.0, 1.0, 3.0, 3.0, 0.5, 2.5)
            + v(2.5, 1.5, 4.5, 2.75, 1.0, 2.0)
            + v(4.0, 1.6, 5.0, 2.6, 1.2, 2.2)
            - v(1.0, 1.0, 2.0, 2.0, 0.5, 2.0)   // a1∩a2
            - v(2.5, 1.5, 3.0, 2.75, 1.0, 2.0)  // a2∩b1
            - v(4.0, 1.6, 4.5, 2.6, 1.2, 2.0) // b1∩b2
    };
    assert!(
        (enclosed_volume(doc.object(result).unwrap()) - expected_volume).abs() < 1e-9,
        "union volume matches set algebra: got {}, expected {}",
        enclosed_volume(doc.object(result).unwrap()),
        expected_volume
    );

    doc.undo().expect("undo group union");
    assert_eq!(doc.state_hash(), hash_before, "undo is exact");
    let visible = doc.visible_object_ids();
    assert!(
        [a1, a2, b1, b2].iter().all(|o| visible.contains(o)),
        "operand leaves restored with stable handles"
    );
    assert!(
        doc.top_level_nodes().contains(&NodeId::Group(ga))
            && doc.top_level_nodes().contains(&NodeId::Group(gb)),
        "operand groups restored"
    );

    doc.redo().expect("redo group union");
    assert_eq!(doc.state_hash(), hash_after, "redo is exact");
}

/// Mixed operands: subtracting a GROUP of cutters from a plain solid removes
/// each cutter's volume (the group is composed first, then subtracted).
#[test]
fn boolean_nodes_subtracts_a_group_from_a_plain_object() {
    let mut doc = Document::new();
    let target = extrude_box(&mut doc, 0.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    // Two disjoint cutters, each biting a corner-through notch out of the
    // target (they poke out of it on y and z — no coplanar faces).
    let c1 = extrude_box(&mut doc, 0.5, -0.25, 1.0, 1.25, 0.5, 1.0);
    let c2 = extrude_box(&mut doc, 2.5, -0.25, 3.0, 1.25, 0.5, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(c1), NodeId::Object(c2)])
        .unwrap();

    let (root, _) = doc
        .boolean_nodes(
            BooleanOp::Subtract,
            NodeId::Object(target),
            NodeId::Group(g),
        )
        .expect("subtract group from object");
    let result = match root {
        NodeId::Object(id) => id,
        _ => panic!("a connected subtract result is a single Object"),
    };
    assert_eq!(
        doc.object(result).unwrap().watertight(),
        WatertightState::Watertight
    );
    let expected = 4.0 - 2.0 * (0.5 * 1.0 * 0.5);
    assert!(
        (enclosed_volume(doc.object(result).unwrap()) - expected).abs() < 1e-9,
        "both cutters' overlap removed"
    );
}

/// A subtract that severs the target yields one Object per piece, housed in a
/// result group named from the operands; every piece is watertight.
#[test]
fn boolean_nodes_severing_subtract_yields_named_group_of_solids() {
    let mut doc = Document::new();
    let bar = extrude_box(&mut doc, 0.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    doc.set_node_name(NodeId::Object(bar), Some("Bar".into()))
        .unwrap();
    let cutter = extrude_box(&mut doc, 1.2, -0.3, 1.8, 1.3, -0.4, 1.8);
    let (g, _) = doc.group_nodes(&[NodeId::Object(cutter)]).unwrap();
    doc.set_node_name(NodeId::Group(g), Some("Cutter".into()))
        .unwrap();

    let hash_before = doc.state_hash();
    let (root, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Object(bar), NodeId::Group(g))
        .expect("severing subtract");
    let result_group = match root {
        NodeId::Group(id) => id,
        _ => panic!("a multi-solid result arrives in a result group"),
    };
    assert_eq!(
        doc.group_name(result_group),
        Some("Bar \u{2212} Cutter"),
        "the result group is named from the operands"
    );
    let members = doc.group_members(result_group).unwrap();
    assert_eq!(members.len(), 2, "the cut severed the bar into two");
    let mut volumes = Vec::new();
    for m in &members {
        let NodeId::Object(o) = *m else {
            panic!("result group members are plain Objects");
        };
        assert_eq!(
            doc.object(o).unwrap().watertight(),
            WatertightState::Watertight,
            "every piece is watertight"
        );
        let v = enclosed_volume(doc.object(o).unwrap());
        assert!(v > 0.0, "every piece is a genuine solid");
        volumes.push(v);
    }
    let total: f64 = volumes.iter().sum();
    assert!(
        (total - (3.0 - 0.6)).abs() < 1e-9,
        "pieces sum to bar minus the cut slab"
    );
    assert_eq!(
        doc.top_level_nodes(),
        vec![NodeId::Group(result_group)],
        "operands consumed; the result group is the only root"
    );

    doc.undo().expect("undo severing subtract");
    assert_eq!(doc.state_hash(), hash_before, "undo is exact");
    doc.redo().expect("redo severing subtract");
    assert_eq!(doc.group_members(result_group).unwrap().len(), 2);
}

/// A subtract that hollows the target (the cutter is strictly inside) keeps
/// the cavity with its solid — ONE multi-shell Object, never an inside-out
/// "solid" split out on its own.
#[test]
fn boolean_nodes_hollowing_subtract_stays_one_object() {
    let mut doc = Document::new();
    let block = extrude_box(&mut doc, 0.0, 0.0, 3.0, 3.0, 0.0, 3.0);
    let void = extrude_box(&mut doc, 1.0, 1.0, 2.0, 2.0, 1.0, 1.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(void)]).unwrap();

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Object(block), NodeId::Group(g))
        .expect("hollowing subtract");
    let result = match root {
        NodeId::Object(id) => id,
        _ => panic!("a hollowed solid stays one Object, cavity and all"),
    };
    assert_eq!(
        doc.object(result).unwrap().watertight(),
        WatertightState::Watertight
    );
    assert!(
        (enclosed_volume(doc.object(result).unwrap()) - (27.0 - 1.0)).abs() < 1e-9,
        "the cavity subtracts from the enclosed volume"
    );
}

/// A hollowing subtract must not fuse UNRELATED solids into the hollow: a
/// cavity attaches to the host that contains it, and every other solid stays
/// its own discrete Object (adversarial review, major — the first guard
/// collapsed everything whenever any shell was a cavity).
#[test]
fn boolean_nodes_hollowing_subtract_keeps_unrelated_solids_discrete() {
    let mut doc = Document::new();
    let block1 = extrude_box(&mut doc, 0.0, 0.0, 3.0, 3.0, 0.0, 3.0);
    let block2 = extrude_box(&mut doc, 10.0, 0.0, 11.0, 1.0, 0.0, 1.0);
    let void = extrude_box(&mut doc, 1.0, 1.0, 2.0, 2.0, 1.0, 1.0);
    let (ga, _) = doc
        .group_nodes(&[NodeId::Object(block1), NodeId::Object(block2)])
        .unwrap();
    let (gb, _) = doc.group_nodes(&[NodeId::Object(void)]).unwrap();

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Group(ga), NodeId::Group(gb))
        .expect("hollowing subtract with a bystander");
    let NodeId::Group(rg) = root else {
        panic!("two discrete solids arrive in a result group, never one multi-shell blob");
    };
    let members = doc.group_members(rg).unwrap();
    assert_eq!(members.len(), 2, "hollow block1 and untouched block2");
    let mut volumes: Vec<f64> = members
        .iter()
        .map(|m| {
            let NodeId::Object(o) = *m else {
                panic!("result group members are Objects");
            };
            assert_eq!(
                doc.object(o).unwrap().watertight(),
                WatertightState::Watertight
            );
            enclosed_volume(doc.object(o).unwrap())
        })
        .collect();
    volumes.sort_by(f64::total_cmp);
    assert!(
        (volumes[0] - 1.0).abs() < 1e-9,
        "the bystander block is untouched (got {})",
        volumes[0]
    );
    assert!(
        (volumes[1] - 26.0).abs() < 1e-9,
        "the hollowed block keeps its cavity (got {})",
        volumes[1]
    );
}

/// Two hosts, each hollowed by its own cutter, split into two discrete
/// hollow solids — each cavity assigned to the host that contains it.
#[test]
fn boolean_nodes_two_hollowed_hosts_split_apart() {
    let mut doc = Document::new();
    let block_a = extrude_box(&mut doc, 0.0, 0.0, 3.0, 3.0, 0.0, 3.0);
    let block_b = extrude_box(&mut doc, 10.0, 0.0, 13.0, 3.0, 0.0, 3.0);
    let void_a = extrude_box(&mut doc, 1.0, 1.0, 2.0, 2.0, 1.0, 1.0);
    let void_b = extrude_box(&mut doc, 11.0, 1.0, 12.0, 2.0, 1.0, 1.0);
    let (ga, _) = doc
        .group_nodes(&[NodeId::Object(block_a), NodeId::Object(block_b)])
        .unwrap();
    let (gb, _) = doc
        .group_nodes(&[NodeId::Object(void_a), NodeId::Object(void_b)])
        .unwrap();

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Group(ga), NodeId::Group(gb))
        .expect("hollow both hosts");
    let NodeId::Group(rg) = root else {
        panic!("two hollow hosts arrive as two discrete Objects in a result group");
    };
    let members = doc.group_members(rg).unwrap();
    assert_eq!(members.len(), 2);
    for m in &members {
        let NodeId::Object(o) = *m else {
            panic!("result group members are Objects");
        };
        assert_eq!(
            doc.object(o).unwrap().watertight(),
            WatertightState::Watertight
        );
        assert!(
            (enclosed_volume(doc.object(o).unwrap()) - 26.0).abs() < 1e-9,
            "each host keeps exactly its own cavity"
        );
    }
}

/// MULTIPLE candidate hosts: a cavity whose sample point lies inside more
/// than one positive shell must attach to the SMALLEST containing one (the
/// immediate host). A pre-hollowed frame fully surrounds the host with
/// clearance, so the host's new cavity is geometrically inside both the host
/// and the frame — this pins the min-by-volume discrimination against
/// min/max swaps and index mixups (delta review).
#[test]
fn boolean_nodes_cavity_with_two_candidate_hosts_picks_the_smallest() {
    let mut doc = Document::new();
    // A hollow frame: 5-cube outer, 4-cube void — built through the same
    // document ops a user would take.
    let frame_outer = extrude_box(&mut doc, -1.0, -1.0, 4.0, 4.0, -1.0, 5.0);
    let frame_void = extrude_box(&mut doc, -0.5, -0.5, 3.5, 3.5, -0.5, 4.0);
    let (gfv, _) = doc.group_nodes(&[NodeId::Object(frame_void)]).unwrap();
    let (frame_root, _) = doc
        .boolean_nodes(
            BooleanOp::Subtract,
            NodeId::Object(frame_outer),
            NodeId::Group(gfv),
        )
        .expect("hollow the frame");
    let NodeId::Object(frame) = frame_root else {
        panic!("a hollowed frame is one Object");
    };

    // The host cube floats inside the frame's void with clearance; both go
    // in one operand group. Subtracting the cutter hollows the host — and
    // the new cavity's sample point is inside BOTH the host and the frame.
    let host = extrude_box(&mut doc, 0.0, 0.0, 3.0, 3.0, 0.0, 3.0);
    let (ga, _) = doc
        .group_nodes(&[NodeId::Object(host), NodeId::Object(frame)])
        .unwrap();
    let cutter = extrude_box(&mut doc, 1.0, 1.0, 2.0, 2.0, 1.0, 1.0);
    let (gb, _) = doc.group_nodes(&[NodeId::Object(cutter)]).unwrap();

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Group(ga), NodeId::Group(gb))
        .expect("hollow the host inside the frame");
    let NodeId::Group(rg) = root else {
        panic!("host and frame are two discrete solids in a result group");
    };
    let members = doc.group_members(rg).unwrap();
    assert_eq!(
        members.len(),
        2,
        "the hollowed host and the untouched frame"
    );
    let mut volumes: Vec<f64> = members
        .iter()
        .map(|m| {
            let NodeId::Object(o) = *m else {
                panic!("result group members are Objects");
            };
            assert_eq!(
                doc.object(o).unwrap().watertight(),
                WatertightState::Watertight
            );
            enclosed_volume(doc.object(o).unwrap())
        })
        .collect();
    volumes.sort_by(f64::total_cmp);
    assert!(
        (volumes[0] - 26.0).abs() < 1e-9,
        "the cavity landed in the SMALLEST containing host (got {})",
        volumes[0]
    );
    assert!(
        (volumes[1] - 61.0).abs() < 1e-9,
        "the surrounding frame is untouched (got {})",
        volumes[1]
    );
}

/// Nested shells: subtracting a HOLLOW cutter leaves a floating island where
/// the cutter's cavity was. The island is a discrete solid; the big cavity
/// stays with the host that contains it (smallest-containing-host rule).
#[test]
fn boolean_nodes_island_inside_cavity_assigns_shells_correctly() {
    let mut doc = Document::new();
    // Build the hollow cutter first: 3-cube shell minus 1-cube core, one
    // Object carrying its cavity.
    let cutter_outer = extrude_box(&mut doc, 1.0, 1.0, 4.0, 4.0, 1.0, 3.0);
    let cutter_void = extrude_box(&mut doc, 2.0, 2.0, 3.0, 3.0, 2.0, 1.0);
    let (gv, _) = doc.group_nodes(&[NodeId::Object(cutter_void)]).unwrap();
    let (hollow_root, _) = doc
        .boolean_nodes(
            BooleanOp::Subtract,
            NodeId::Object(cutter_outer),
            NodeId::Group(gv),
        )
        .expect("make the hollow cutter");
    let NodeId::Object(hollow_cutter) = hollow_root else {
        panic!("a hollowed solid is one Object, cavity and all");
    };

    // 5-cube block minus the hollow cutter: the cutter's material (26)
    // leaves; the cutter's core survives as a floating 1-cube island inside
    // the cavity.
    let block = extrude_box(&mut doc, 0.0, 0.0, 5.0, 5.0, 0.0, 5.0);
    let (root, _) = doc
        .boolean_nodes(
            BooleanOp::Subtract,
            NodeId::Object(block),
            NodeId::Object(hollow_cutter),
        )
        .expect("subtract the hollow cutter");
    let NodeId::Group(rg) = root else {
        panic!("host + island are two discrete solids in a result group");
    };
    let members = doc.group_members(rg).unwrap();
    assert_eq!(members.len(), 2, "the hollowed host and the island");
    let mut volumes: Vec<f64> = members
        .iter()
        .map(|m| {
            let NodeId::Object(o) = *m else {
                panic!("result group members are Objects");
            };
            assert_eq!(
                doc.object(o).unwrap().watertight(),
                WatertightState::Watertight
            );
            enclosed_volume(doc.object(o).unwrap())
        })
        .collect();
    volumes.sort_by(f64::total_cmp);
    assert!(
        (volumes[0] - 1.0).abs() < 1e-9,
        "the island (got {})",
        volumes[0]
    );
    assert!(
        (volumes[1] - 98.0).abs() < 1e-9,
        "the host keeps the 3-cube cavity (got {})",
        volumes[1]
    );
}

/// Instance operands are refused typed — as the operand itself and nested
/// anywhere under a group operand — never implicitly made unique. The
/// document is untouched by every refusal.
#[test]
fn boolean_nodes_refuses_instance_operands() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    let b = extrude_box(&mut doc, 0.5, 0.5, 1.5, 1.5, 0.5, 1.0);
    let c = extrude_box(&mut doc, 0.25, 0.25, 1.75, 0.75, 0.75, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Instance(inst), NodeId::Object(b)])
        .unwrap();
    let hash = doc.state_hash();

    assert_eq!(
        doc.boolean_nodes(BooleanOp::Union, NodeId::Instance(inst), NodeId::Object(c))
            .map(|_| ()),
        Err(DocumentError::BooleanOperandHasInstance),
        "an instance operand is refused"
    );
    assert_eq!(
        doc.boolean_nodes(BooleanOp::Union, NodeId::Group(g), NodeId::Object(c))
            .map(|_| ()),
        Err(DocumentError::BooleanOperandHasInstance),
        "an instance nested under a group operand is refused"
    );
    assert_eq!(
        doc.state_hash(),
        hash,
        "refusals leave the document untouched"
    );
}

/// A leaky (non-watertight) leaf anywhere under an operand refuses the whole
/// op, naming the offending side; the document is untouched.
#[test]
fn boolean_nodes_refuses_leaky_leaves_naming_the_side() {
    let mut doc = Document::new();
    // Ingest an open shell (a box missing its top) — the one honest way a
    // leaky object exists in a document.
    let open = MeshRecipe {
        name: "open".into(),
        positions: vec![
            Point3::new(10.0, 10.0, 10.0),
            Point3::new(11.0, 10.0, 10.0),
            Point3::new(11.0, 11.0, 10.0),
            Point3::new(10.0, 11.0, 10.0),
            Point3::new(10.0, 10.0, 11.0),
            Point3::new(11.0, 10.0, 11.0),
            Point3::new(11.0, 11.0, 11.0),
            Point3::new(10.0, 11.0, 11.0),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![kernel::NO_MATERIAL; 5],
        face_uv_frames: vec![None; 5],
        face_holes: vec![Vec::new(); 5],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(open)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, change) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.leaky, 1);
    let leaky = change.objects_touched[0];
    assert!(!doc.object_solid(leaky));

    let solid = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let other = extrude_box(&mut doc, 0.5, 0.5, 1.5, 1.5, 0.5, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(leaky), NodeId::Object(solid)])
        .unwrap();
    let hash = doc.state_hash();

    assert_eq!(
        doc.boolean_nodes(BooleanOp::Union, NodeId::Group(g), NodeId::Object(other))
            .map(|_| ()),
        Err(DocumentError::BooleanOperandNotSolid { which: Operand::A })
    );
    assert_eq!(
        doc.boolean_nodes(BooleanOp::Union, NodeId::Object(other), NodeId::Group(g))
            .map(|_| ()),
        Err(DocumentError::BooleanOperandNotSolid { which: Operand::B })
    );
    assert_eq!(
        doc.state_hash(),
        hash,
        "refusals leave the document untouched"
    );
}

/// Structural refusals: an operand nested inside another group, self-combine,
/// and stale handles — all typed, all leaving the document untouched.
#[test]
fn boolean_nodes_refuses_nested_self_and_stale_operands() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let (g1, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let (_g2, _) = doc
        .group_nodes(&[NodeId::Group(g1), NodeId::Object(c)])
        .unwrap();
    let d = extrude_box(&mut doc, 6.0, 0.0, 7.0, 1.0, 0.0, 1.0);
    let hash = doc.state_hash();

    assert_eq!(
        doc.boolean_nodes(BooleanOp::Union, NodeId::Group(g1), NodeId::Object(d))
            .map(|_| ()),
        Err(DocumentError::GroupedOperand),
        "an operand inside another group is refused, like every replacing op"
    );
    assert_eq!(
        doc.boolean_nodes(BooleanOp::Union, NodeId::Object(d), NodeId::Object(d))
            .map(|_| ()),
        Err(DocumentError::Boolean(BooleanError::DegenerateContact)),
        "self-combine is refused"
    );
    assert_eq!(
        doc.boolean_nodes(
            BooleanOp::Union,
            NodeId::Group(GroupId::default()),
            NodeId::Object(d)
        )
        .map(|_| ()),
        Err(DocumentError::UnknownGroup),
        "a stale operand is refused"
    );
    assert_eq!(
        doc.state_hash(),
        hash,
        "refusals leave the document untouched"
    );
    assert!(doc.can_undo(), "only the construction steps are on the log");
}

/// Materials follow the existing boolean rules through a group boolean:
/// painted faces survive onto the result, and the result's base material is
/// operand A's first leaf's base.
#[test]
fn boolean_nodes_preserves_materials() {
    let mut doc = Document::new();
    let a1 = extrude_box(&mut doc, 0.0, 0.0, 2.0, 2.0, 0.0, 2.0);
    let a2 = extrude_box(&mut doc, 1.0, 1.0, 3.0, 3.0, 0.5, 2.0);
    let b = extrude_box(&mut doc, 2.5, 1.5, 4.0, 2.5, 1.0, 2.0);
    let oak = doc.add_material(Material::solid("Oak", Rgba8::rgb(180, 140, 90)));
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220)));
    doc.set_object_material(a1, Some(oak)).unwrap();
    let a1_bottom = face_with_normal(&doc, a1, Vec3::new(0.0, 0.0, -1.0));
    doc.paint_face(a1, a1_bottom, Some(red)).unwrap();
    let b_top = face_with_normal(&doc, b, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_face(b, b_top, Some(blue)).unwrap();
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a1), NodeId::Object(a2)])
        .unwrap();

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Union, NodeId::Group(g), NodeId::Object(b))
        .expect("painted union");
    let NodeId::Object(result) = root else {
        panic!("connected union is one Object");
    };
    assert_eq!(
        doc.object(result).unwrap().default_material(),
        Some(oak),
        "result base material is operand A's first leaf's base"
    );
    assert!(faces_painted(&doc, result, red) >= 1, "A's paint survives");
    assert!(faces_painted(&doc, result, blue) >= 1, "B's paint survives");
}

/// A NESTED group operand composes its whole subtree: an outer group holding
/// an inner group plus its own solid fuses all three levels' leaves before
/// the op applies (nesting appears only in refusal tests otherwise).
#[test]
fn boolean_nodes_composes_nested_group_operands() {
    let mut doc = Document::new();
    // inner{box1} nested in outer{inner, box2}; box1 and box2 overlap each
    // other, and the operand `c` overlaps box2 — one connected union.
    let box1 = extrude_box(&mut doc, 0.0, 0.0, 2.0, 2.0, 0.0, 2.0);
    let box2 = extrude_box(&mut doc, 1.0, 1.0, 3.0, 3.0, 0.5, 2.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(box1)]).unwrap();
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(box2)])
        .unwrap();
    let c = extrude_box(&mut doc, 2.5, 1.5, 4.0, 2.5, 1.0, 1.0);

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Union, NodeId::Group(outer), NodeId::Object(c))
        .expect("nested-group union");
    let NodeId::Object(result) = root else {
        panic!("a connected union of a nested group is one Object");
    };
    assert_eq!(
        doc.object(result).unwrap().watertight(),
        WatertightState::Watertight
    );
    let expected = {
        let v = |x0: f64, y0: f64, x1: f64, y1: f64, z0: f64, z1: f64| {
            (x1 - x0) * (y1 - y0) * (z1 - z0)
        };
        v(0.0, 0.0, 2.0, 2.0, 0.0, 2.0) + v(1.0, 1.0, 3.0, 3.0, 0.5, 2.5)
            + v(2.5, 1.5, 4.0, 2.5, 1.0, 2.0)
            - v(1.0, 1.0, 2.0, 2.0, 0.5, 2.0) // box1∩box2
            - v(2.5, 1.5, 3.0, 2.5, 1.0, 2.0) // box2∩c
    };
    assert!(
        (enclosed_volume(doc.object(result).unwrap()) - expected).abs() < 1e-9,
        "every level of the nested operand contributed its volume"
    );
    assert_eq!(
        doc.top_level_nodes(),
        vec![NodeId::Object(result)],
        "the whole nested operand subtree was consumed"
    );
}

/// FLUSH group members weld during composition and their coplanar seams
/// dissolve on the result: a group of two side-by-side boxes unioned with an
/// interior solid reads as the canonical 2×1×1 box — six faces, no seams
/// (every other boolean_nodes fixture deliberately avoids coplanar faces).
#[test]
fn boolean_nodes_dissolves_seams_between_flush_group_members() {
    let mut doc = Document::new();
    let b1 = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b2 = extrude_box(&mut doc, 1.0, 0.0, 2.0, 1.0, 0.0, 1.0); // flush at x=1
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(b1), NodeId::Object(b2)])
        .unwrap();
    // Strictly interior to the fused slab, so it changes nothing visible —
    // the result must be exactly the seamless slab.
    let c = extrude_box(&mut doc, 0.4, 0.4, 1.6, 0.6, 0.3, 0.4);

    let (root, _) = doc
        .boolean_nodes(BooleanOp::Union, NodeId::Group(g), NodeId::Object(c))
        .expect("flush-members union");
    let NodeId::Object(result) = root else {
        panic!("one connected slab");
    };
    assert_eq!(
        doc.object(result).unwrap().faces().len(),
        6,
        "composition seams between flush members dissolve to the canonical box"
    );
    assert!(
        (enclosed_volume(doc.object(result).unwrap()) - 2.0).abs() < 1e-9,
        "the interior operand adds nothing"
    );
}

proptest! {
    /// Property (the group-ops design §3): unioning a group of disjoint
    /// boxes with a plain box that bridges them is the SAME volume algebra as
    /// unioning the same solids sequentially with the object-level boolean —
    /// same watertightness, same connectivity, same enclosed volume.
    #[test]
    fn boolean_nodes_group_union_matches_sequential_unions(
        dx in 0.05..0.9f64,
        w in 0.2..0.35f64,
    ) {
        // Two disjoint boxes bridged by a tube whose base is COPLANAR with
        // theirs (z = 0), so every case exercises exact coplanar-contact
        // resolution during composition, not just transversal crossings.
        let build = |doc: &mut Document| -> (ObjectId, ObjectId, ObjectId) {
            let a1 = extrude_box(doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
            let a2 = extrude_box(doc, 2.0 + dx, 0.0, 3.0 + dx, 1.0, 0.0, 1.0);
            let c = extrude_box(doc, -0.3, 0.5 - w, 2.3 + dx, 0.5 + w, 0.0, 0.5);
            (a1, a2, c)
        };

        // Compound path: group {a1, a2}, then one group union with c.
        let mut doc1 = Document::new();
        let (a1, a2, c) = build(&mut doc1);
        let (g, _) = doc1
            .group_nodes(&[NodeId::Object(a1), NodeId::Object(a2)])
            .unwrap();
        let (root, _) = doc1
            .boolean_nodes(BooleanOp::Union, NodeId::Group(g), NodeId::Object(c))
            .expect("group union");
        let NodeId::Object(r1) = root else {
            panic!("bridged union is connected — a single Object");
        };

        // Sequential path: (a1 ∪ c) ∪ a2 through the object-level boolean.
        let mut doc2 = Document::new();
        let (a1, a2, c) = build(&mut doc2);
        let (s1, _) = doc2.boolean(BooleanOp::Union, a1, c).expect("a1 ∪ c");
        let (r2, _) = doc2.boolean(BooleanOp::Union, s1, a2).expect("∪ a2");

        let o1 = doc1.object(r1).unwrap();
        let o2 = doc2.object(r2).unwrap();
        prop_assert_eq!(o1.watertight(), WatertightState::Watertight);
        prop_assert_eq!(o2.watertight(), WatertightState::Watertight);
        prop_assert_eq!(o1.split_connected_components().len(), 1);
        prop_assert_eq!(o2.split_connected_components().len(), 1);
        prop_assert!(
            (enclosed_volume(o1) - enclosed_volume(o2)).abs() < 1e-9,
            "both paths enclose the same volume: {} vs {}",
            enclosed_volume(o1),
            enclosed_volume(o2)
        );
    }

    /// Property (the group-ops design §3): a severing group subtract
    /// always yields all-watertight, positive-volume pieces in a result
    /// group, and every boolean_nodes op undoes (and redoes) to the EXACT
    /// prior document state.
    #[test]
    fn boolean_nodes_severs_watertight_and_round_trips_exactly(
        u in 0.05..1.3f64,
        op_pick in 0..3usize,
    ) {
        let mut doc = Document::new();
        let bar = extrude_box(&mut doc, 0.0, 0.0, 3.0, 1.0, 0.0, 1.0);
        let cutter = extrude_box(&mut doc, 1.0 + u, -0.3, 1.5 + u, 1.3, -0.4, 1.8);
        // The cutter arrives NESTED (group in group), so every case also
        // exercises multi-level operand composition.
        let (inner, _) = doc.group_nodes(&[NodeId::Object(cutter)]).unwrap();
        let (g, _) = doc.group_nodes(&[NodeId::Group(inner)]).unwrap();

        let op = [BooleanOp::Union, BooleanOp::Subtract, BooleanOp::Intersect][op_pick];
        let hash_before = doc.state_hash();
        let (root, _) = doc
            .boolean_nodes(op, NodeId::Object(bar), NodeId::Group(g))
            .expect("transversal operands combine cleanly");
        let hash_after = doc.state_hash();

        // Every result piece is watertight with positive volume; a severing
        // subtract arrives as a result group of two.
        let pieces: Vec<ObjectId> = match root {
            NodeId::Object(o) => vec![o],
            NodeId::Group(rg) => doc
                .group_members(rg)
                .unwrap()
                .into_iter()
                .map(|m| match m {
                    NodeId::Object(o) => o,
                    _ => panic!("result group members are Objects"),
                })
                .collect(),
            NodeId::Instance(_) => panic!("a boolean result is never an instance"),
        };
        if op == BooleanOp::Subtract {
            prop_assert_eq!(pieces.len(), 2, "the cut severs the bar");
        }
        for &p in &pieces {
            prop_assert_eq!(
                doc.object(p).unwrap().watertight(),
                WatertightState::Watertight
            );
            prop_assert!(enclosed_volume(doc.object(p).unwrap()) > 0.0);
        }

        doc.undo().expect("undo");
        prop_assert_eq!(doc.state_hash(), hash_before, "undo is exact");
        doc.redo().expect("redo");
        prop_assert_eq!(doc.state_hash(), hash_after, "redo is exact");
        doc.undo().expect("undo again");
        prop_assert_eq!(doc.state_hash(), hash_before, "undo stays exact");
    }
}

// ----------------------------------------------------------------- follow me

/// The x = 0 plane with normal +x (for Follow Me profiles perpendicular to
/// a ground path heading +x).
fn profile_plane_x(x: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(x, 0.0, 0.0),
        Point3::new(x, 1.0, 0.0),
        Point3::new(x, 0.0, 1.0),
    ])
    .expect("vertical plane is well-defined")
}

/// Draw a square profile on the x = `x` plane spanning `[y0, y1] x [z0, z1]`.
fn draw_profile_rect(doc: &mut Document, s: SketchId, x: f64, y0: f64, z0: f64, y1: f64, z1: f64) {
    let sk = doc.sketch_mut(s).expect("sketch is live");
    let corners = [
        (Point3::new(x, y0, z0), Point3::new(x, y1, z0)),
        (Point3::new(x, y1, z0), Point3::new(x, y1, z1)),
        (Point3::new(x, y1, z1), Point3::new(x, y0, z1)),
        (Point3::new(x, y0, z1), Point3::new(x, y0, z0)),
    ];
    for (a, b) in corners {
        sk.add_segment(a, b).expect("profile segment");
    }
}

#[test]
fn follow_me_commits_like_extrusion_and_undo_restores_the_profile() {
    let mut doc = Document::new();

    // Profile: a square on the x = 0 plane.
    let ps = doc.add_sketch(profile_plane_x(0.0));
    draw_profile_rect(&mut doc, ps, 0.0, -0.3, 0.5, 0.3, 1.1);
    let region = only_region(&doc, ps);

    // Path: an L of two sketch edges on the ground, starting on the
    // profile plane.
    let gs = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs).expect("sketch is live");
        sk.add_segment(Point3::ORIGIN, Point3::new(2.0, 0.0, 0.0))
            .expect("path segment");
        sk.add_segment(Point3::new(2.0, 0.0, 0.0), Point3::new(2.0, 2.0, 0.0))
            .expect("path segment");
    }
    let edges: Vec<SketchEdgeId> = doc.sketch(gs).expect("live").edges().keys().collect();

    let (id, change) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::SketchEdges { sketch: gs, edges },
        )
        .expect("follow me");
    assert_eq!(change.objects_touched, vec![id]);
    assert_eq!(change.sketches_touched, vec![ps]);
    assert_eq!(doc.visible_object_ids(), vec![id]);

    let solid = doc.object(id).expect("swept solid is live");
    assert_eq!(solid.watertight(), WatertightState::Watertight);
    assert_eq!(solid.faces().len(), 10, "2 caps + 2 segments x 4 walls");
    assert!(doc.object_solid(id), "export gating sees a solid");

    // The profile sketch was wholly consumed (Model D); the PATH sketch is
    // untouched — its spine stays drawn.
    assert!(doc.sketch(ps).is_none(), "profile sketch became the solid");
    assert_eq!(doc.sketch(gs).expect("path sketch lives").edges().len(), 2);

    // Undo: solid hidden, profile outline back, path still untouched.
    doc.undo().expect("undo follow me");
    assert!(doc.visible_object_ids().is_empty());
    assert_eq!(doc.sketch(ps).expect("profile restored").edges().len(), 4);
    assert_eq!(doc.sketch(gs).expect("path sketch lives").edges().len(), 2);

    // Redo: the same ObjectId returns, the profile is consumed again.
    doc.redo().expect("redo follow me");
    assert_eq!(doc.visible_object_ids(), vec![id]);
    assert!(doc.sketch(ps).is_none());
}

#[test]
fn follow_me_around_a_face_loop_leaves_the_solid_untouched() {
    let mut doc = Document::new();
    let cube = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let top: FaceId = doc
        .object(cube)
        .expect("cube is live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .expect("cube has a top face");

    // Profile on the x = 0.5 plane, straddling the top rim from outside
    // (y < 0), crossing the top face's y = 0 boundary edge mid-span.
    let ps = doc.add_sketch(profile_plane_x(0.5));
    draw_profile_rect(&mut doc, ps, 0.5, -0.3, 0.9, -0.05, 1.15);
    let region = only_region(&doc, ps);

    let (id, _) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::FaceLoop {
                object: cube,
                face: top,
            },
        )
        .expect("follow me around the face loop");

    let ring = doc.object(id).expect("molding ring is live");
    assert_eq!(ring.watertight(), WatertightState::Watertight);
    // Closed 4-corner loop, anchor split: 5 segments x 4 profile edges.
    assert_eq!(ring.faces().len(), 20);
    assert!(doc.object_solid(id));

    // The path solid is untouched — the ring is a separate Object the user
    // may union or subtract explicitly.
    assert_eq!(doc.object(cube).expect("cube lives").faces().len(), 6);
    assert!(doc.visible_object_ids().contains(&cube));

    // Save/load round-trips the swept solid byte-exactly (state hash).
    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load");
    assert_eq!(loaded.state_hash(), doc.state_hash());
}

/// A drawn (curve-attributed) circle path accepts a RADIAL profile — the
/// lathe (the follow-me design §2): path resolution carries each
/// edge's [`kernel::CurveGeom`] to the sweep, which measures
/// perpendicularity against the drawn circle rather than its facet chords
/// (a chord is half a facet angle off the true tangent, so lathes were
/// structurally impossible without the attribution).
#[test]
fn follow_me_lathe_on_a_drawn_circle_path() {
    let mut doc = Document::new();
    let gs = doc.add_sketch(ground());
    draw_circle_curve(&mut doc, gs, Point3::ORIGIN, 2.0, 24);

    // Radial profile: a square on the y = 0 plane — its normal is the
    // circle's analytic tangent at the (2, 0, 0) rim vertex, and the plane
    // contains the circle's axis. Clear of the axis (no self-touch).
    let ps =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 1.0, 0.0)).unwrap());
    {
        let sk = doc.sketch_mut(ps).expect("live");
        let p = [
            Point3::new(1.7, 0.0, -0.25),
            Point3::new(2.3, 0.0, -0.25),
            Point3::new(2.3, 0.0, 0.25),
            Point3::new(1.7, 0.0, 0.25),
        ];
        for k in 0..4 {
            sk.add_segment(p[k], p[(k + 1) % 4])
                .expect("profile segment");
        }
    }
    let region = only_region(&doc, ps);
    let edges: Vec<SketchEdgeId> = doc.sketch(gs).expect("live").edges().keys().collect();

    let (id, _) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::SketchEdges { sketch: gs, edges },
        )
        .expect("radial profile sweeps around the drawn circle");
    let ring = doc.object(id).expect("lathe ring is live");
    assert_eq!(ring.watertight(), WatertightState::Watertight);
    // Seam at the rim vertex the profile plane passes through: no split,
    // 24 segments x 4 profile edges, genus 1.
    assert_eq!(ring.faces().len(), 96);
    assert!(doc.object_solid(id));
}

/// The SketchUp sphere end to end through the document (pole closure, design
/// §9): a drawn circle path on the ground and a second drawn circle standing
/// upright THROUGH the axis as the profile — the maintainer's
/// perpendicular-circles construction. Follow Me splits the crossing profile
/// at the axis and revolves one half into a single watertight sphere.
#[test]
fn follow_me_makes_a_sphere_from_perpendicular_circles() {
    let mut doc = Document::new();
    let gs = doc.add_sketch(ground());
    draw_circle_curve(&mut doc, gs, Point3::ORIGIN, 0.1, 32);

    // Upright profile circle on the x = 0 plane, centered on the z axis at
    // z = 0.1 (radius 0.1): it crosses the axis at (0,0,0) and (0,0,0.2).
    let ps =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0)).unwrap());
    {
        let sk = doc.sketch_mut(ps).expect("live");
        let center = Point3::new(0.0, 0.0, 0.1);
        sk.begin_curve_with(kernel::CurveGeom {
            center,
            radius: 0.1,
        })
        .unwrap();
        let n = 32;
        let pt = |i: usize| {
            let a = (i % n) as f64 / n as f64 * std::f64::consts::TAU;
            Point3::new(0.0, 0.1 * trig::cos(a), 0.1 + 0.1 * trig::sin(a))
        };
        for i in 0..n {
            sk.add_segment(pt(i), pt(i + 1)).unwrap();
        }
        sk.end_curve();
    }
    let region = only_region(&doc, ps);
    let edges: Vec<SketchEdgeId> = doc.sketch(gs).expect("live").edges().keys().collect();

    let (id, _) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::SketchEdges { sketch: gs, edges },
        )
        .expect("perpendicular circles sweep into a sphere");
    let sphere = doc.object(id).expect("sphere is live");
    assert_eq!(sphere.watertight(), WatertightState::Watertight);
    assert!(doc.object_solid(id));
    let center = Point3::new(0.0, 0.0, 0.1);
    for v in sphere.vertices().values() {
        let d = (v.position - center).length();
        assert!((d - 0.1).abs() < 1e-3, "vertex off the sphere: {d}");
    }
}

/// The maintainer's actual file (perpendicular-circles-2.hew): loading it and
/// running Follow Me — path = the ground circle, profile = the upright circle
/// — now yields a sphere where it once refused PathTooTight. Both circles are
/// 32 facets, off phase, so the axis crossings fall mid-facet (the general
/// split path).
#[test]
fn follow_me_makes_a_sphere_from_the_maintainer_fixture() {
    let bytes = std::fs::read(manifest_dir().join("tests/fixtures/perpendicular-circles-2.hew"))
        .expect("fixture reads");
    let mut doc = Document::load(&bytes).expect("fixture loads");
    let sketches = doc.sketch_ids();
    // Path = the ground circle (plane normal +z); profile = the upright one.
    let path_sketch = *sketches
        .iter()
        .find(|&&s| {
            doc.sketch(s)
                .unwrap()
                .plane()
                .normal()
                .approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-6)
        })
        .expect("ground circle path");
    let profile_sketch = *sketches
        .iter()
        .find(|&&s| s != path_sketch)
        .expect("upright profile");
    let region = only_region(&doc, profile_sketch);
    let edges: Vec<SketchEdgeId> = doc.sketch(path_sketch).unwrap().edges().keys().collect();

    let (id, _) = doc
        .follow_me(
            profile_sketch,
            region,
            &kernel::FollowMePath::SketchEdges {
                sketch: path_sketch,
                edges,
            },
        )
        .expect("the maintainer's construction now yields a sphere");
    let sphere = doc.object(id).expect("sphere is live");
    assert_eq!(sphere.watertight(), WatertightState::Watertight);
    assert!(doc.object_solid(id));
    let center = Point3::new(0.0, 0.0, 0.1);
    for v in sphere.vertices().values() {
        let d = (v.position - center).length();
        assert!((d - 0.1).abs() < 2e-3, "vertex off the sphere: {d}");
    }
}

#[test]
fn follow_me_path_resolution_refuses_typed_and_touches_nothing() {
    let mut doc = Document::new();
    let ps = doc.add_sketch(profile_plane_x(0.0));
    draw_profile_rect(&mut doc, ps, 0.0, -0.3, 0.5, 0.3, 1.1);
    let region = only_region(&doc, ps);

    let gs = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs).expect("sketch is live");
        // A branching fork: three edges meeting at (2, 0, 0)...
        sk.add_segment(Point3::ORIGIN, Point3::new(2.0, 0.0, 0.0))
            .expect("segment");
        sk.add_segment(Point3::new(2.0, 0.0, 0.0), Point3::new(4.0, 0.0, 0.0))
            .expect("segment");
        sk.add_segment(Point3::new(2.0, 0.0, 0.0), Point3::new(2.0, 2.0, 0.0))
            .expect("segment");
        // ...plus a disconnected stroke far away.
        sk.add_segment(Point3::new(9.0, 9.0, 0.0), Point3::new(9.5, 9.0, 0.0))
            .expect("segment");
    }
    let all: Vec<SketchEdgeId> = doc.sketch(gs).expect("live").edges().keys().collect();
    let hash_before = doc.state_hash();

    let path = |edges: Vec<SketchEdgeId>| kernel::FollowMePath::SketchEdges { sketch: gs, edges };

    // Branching fork.
    assert!(matches!(
        doc.follow_me(ps, region, &path(all.clone())).unwrap_err(),
        DocumentError::FollowMe(kernel::FollowMeError::PathBranches)
    ));
    // Two disconnected chains (drop one fork arm, keep the far stroke).
    assert!(matches!(
        doc.follow_me(ps, region, &path(vec![all[0], all[1], all[3]]))
            .unwrap_err(),
        DocumentError::FollowMe(kernel::FollowMeError::PathDisconnected)
    ));
    // No edges at all.
    assert!(matches!(
        doc.follow_me(ps, region, &path(Vec::new())).unwrap_err(),
        DocumentError::FollowMe(kernel::FollowMeError::EmptyPath)
    ));
    // A stale edge handle.
    let stale = all[3];
    doc.sketch_mut(gs)
        .expect("live")
        .remove_edge(stale)
        .expect("remove");
    assert!(matches!(
        doc.follow_me(ps, region, &path(vec![all[0], stale]))
            .unwrap_err(),
        DocumentError::FollowMe(kernel::FollowMeError::UnknownPathEdge)
    ));
    let hash_after_removal = doc.state_hash();

    // A sweep refusal from the kernel op surfaces through the same
    // wrapper: a partial sweep of nothing at all is EmptyPath. (The
    // orientation refusals this block once exercised are gone on
    // purpose — auto-orientation folds those profiles and sweeps.)
    assert!(matches!(
        doc.follow_me_to(ps, region, &path(vec![all[0]]), 0.0)
            .unwrap_err(),
        DocumentError::FollowMe(kernel::FollowMeError::EmptyPath)
    ));

    // The failed calls touched nothing (strong guarantee) — only the
    // explicit remove_edge above changed the document.
    assert_ne!(hash_before, hash_after_removal, "remove_edge is real");
    assert_eq!(doc.state_hash(), hash_after_removal);
    assert!(doc.sketch(ps).is_some(), "profile sketch untouched");
    assert!(doc.visible_object_ids().is_empty());

    // Edge 1 runs perpendicular to the profile plane but starts at x = 2,
    // detached from it. That is no longer a refusal: the path is carried
    // rigidly to the profile (design §2a) and the sweep commits — proven
    // here through the document wrapper, after the untouched-hash
    // assertions above.
    let (carried, _) = doc
        .follow_me(ps, region, &path(vec![all[1]]))
        .expect("a detached open path is carried to the profile and sweeps");
    assert!(doc.visible_object_ids().contains(&carried));
    doc.undo().expect("undo the carried sweep");

    // Edge 2 heads +y, never perpendicular to the profile plane — no
    // longer a refusal either: auto-orientation (design §2c) folds the
    // profile upright and the sweep commits through the wrapper. The
    // undo above re-inserted the scaffolding by geometry, so the region
    // handle is fresh — re-query it.
    let region = only_region(&doc, ps);
    let (folded, _) = doc
        .follow_me(ps, region, &path(vec![all[2]]))
        .expect("a parallel profile is folded upright and sweeps");
    assert!(doc.visible_object_ids().contains(&folded));

    // A hidden path sketch is unknown.
    doc.delete_sketch(gs).expect("delete path sketch");
    assert!(matches!(
        doc.follow_me(ps, region, &path(vec![all[0]])).unwrap_err(),
        DocumentError::UnknownSketch
    ));
}

/// The maintainer's `follow-me-2.hew`: a thin tabletop solid (0.1 x 0.2 x
/// 0.015 m) with a rectangle profile and a 24-facet circle profile standing
/// perpendicular to its top rim. Grounds the SOLID-FACE Follow Me path
/// (`follow_me_around_face`, the follow-me design §2) in the real file.
///
/// Swept around the tabletop's TOP face — the flat face the "crown molding
/// around a tabletop" is meant to run around — BOTH profiles yield a
/// watertight molding, deterministically, with the tabletop left as a
/// separate untouched object. Swept around a face the profile is NOT square
/// across, the op refuses TYPED and touches nothing: a side face parallel to
/// the profile plane (`ProfileNotPerpendicular`) or one thinner than the
/// profile is tall (`PathTooTight`). Which FACE is the path is the whole
/// story — only the intended flat face is valid; picking a side face is a
/// correct refusal, never a silent success or a broken solid (rule 4).
#[test]
fn follow_me_molding_around_the_maintainer_tabletop() {
    let bytes =
        std::fs::read(manifest_dir().join("tests/fixtures/follow-me-2.hew")).expect("read fixture");
    let doc = Document::load(&bytes).expect("load fixture");

    // The tabletop is the only world object; pick its axis-aligned faces.
    let cube = *doc.visible_object_ids().first().expect("one object");
    let obj = doc.object(cube).expect("object live");
    let face_with = |pick: fn(Vec3) -> bool| -> FaceId {
        obj.faces()
            .iter()
            .find(|(_, f)| pick(f.plane.normal()))
            .map(|(id, _)| id)
            .expect("a face with that normal")
    };
    let top = face_with(|n| n.z > 0.9); // the tabletop surface
    let side_parallel = face_with(|n| n.y.abs() > 0.9); // profile plane parallel to it
    let side_thin = face_with(|n| n.x.abs() > 0.9); // only 0.015 m thick

    // The two upright profiles (plane normal along y): a rectangle (4 verts)
    // and a drawn circle (24 facet verts). The third sketch is a flat ground
    // rectangle (normal +z) — not a valid upright profile, skipped.
    let mut rect: Option<(SketchId, SketchRegionId)> = None;
    let mut circle: Option<(SketchId, SketchRegionId)> = None;
    for sid in doc.sketch_ids() {
        let s = doc.sketch(sid).expect("sketch live");
        if s.plane().normal().y.abs() < 0.9 {
            continue;
        }
        let region = s.regions().keys().next().expect("one region");
        match s.profile(region).expect("profile").outer().len() {
            4 => rect = Some((sid, region)),
            _ => circle = Some((sid, region)),
        }
    }
    let (rect_sketch, rect_region) = rect.expect("rectangle profile");
    let (circle_sketch, circle_region) = circle.expect("circle profile");

    let hash_before = doc.state_hash();

    // A molding around the TOP face for each profile: watertight, solid, and
    // the tabletop is a separate untouched object (6 faces, still visible).
    // Closed 4-corner loop, anchor-split: 5 segments x profile edges (rect 4
    // -> 20 walls; circle 24 -> 120 walls).
    for (label, sketch, region, walls) in [
        ("rectangle", rect_sketch, rect_region, 20usize),
        ("circle", circle_sketch, circle_region, 120usize),
    ] {
        let mut d = doc.clone();
        let (id, _) = d
            .follow_me(
                sketch,
                region,
                &kernel::FollowMePath::FaceLoop {
                    object: cube,
                    face: top,
                },
            )
            .unwrap_or_else(|e| panic!("{label} molding around the top face: {e:?}"));
        let ring = d.object(id).expect("molding live");
        assert_eq!(
            ring.watertight(),
            WatertightState::Watertight,
            "{label} molding watertight"
        );
        assert_eq!(ring.faces().len(), walls, "{label} molding wall count");
        assert!(d.object_solid(id), "{label} molding solid");
        assert_eq!(
            d.object(cube).expect("tabletop live").faces().len(),
            6,
            "{label}: tabletop untouched"
        );
        assert!(
            d.visible_object_ids().contains(&cube),
            "{label}: tabletop still visible"
        );
    }

    // Swept around a face the profile genuinely cannot ride, the op
    // refuses TYPED and leaves the document byte-for-byte untouched.
    // The parallel side is no longer an ORIENTATION refusal — auto-
    // orientation (design §2c) folds the profile square across the loop
    // — but this top-sized profile is then wider than the side face's
    // thin corners can turn, the same fold-of-material refusal the thin
    // side gets directly.
    // First, the fold's success case: the RECT profile folds square
    // across the parallel side's loop and sweeps a watertight molding.
    {
        let mut d = doc.clone();
        let (id, _) = d
            .follow_me(
                rect_sketch,
                rect_region,
                &kernel::FollowMePath::FaceLoop {
                    object: cube,
                    face: side_parallel,
                },
            )
            .expect("rect folds square across the parallel side and sweeps");
        assert_eq!(
            d.object(id).expect("molding live").watertight(),
            WatertightState::Watertight
        );
    }
    for (label, sketch, region, face, expected) in [
        // The CIRCLE profile also folds square, but is then wider than
        // the side loop's thin corners can turn.
        (
            "parallel side, circle",
            circle_sketch,
            circle_region,
            side_parallel,
            kernel::FollowMeError::PathTooTight,
        ),
        (
            "thin side, rect",
            rect_sketch,
            rect_region,
            side_thin,
            kernel::FollowMeError::PathTooTight,
        ),
        (
            "thin side, circle",
            circle_sketch,
            circle_region,
            side_thin,
            kernel::FollowMeError::PathTooTight,
        ),
    ] {
        {
            let mut d = doc.clone();
            let err = d
                .follow_me(
                    sketch,
                    region,
                    &kernel::FollowMePath::FaceLoop { object: cube, face },
                )
                .expect_err(&format!("{label} must refuse"));
            assert!(
                matches!(err, DocumentError::FollowMe(e) if e == expected),
                "{label}: expected {expected:?}, got {err:?}"
            );
            assert_eq!(
                d.state_hash(),
                hash_before,
                "{label}: document untouched on refusal"
            );
        }
    }
}

/// A 4 x 2 ground rectangle extruded to height 1 — the plain box other
/// face-profile specs sweep from.
fn boxed_document() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let gs = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs).expect("sketch live");
        let c = [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 0.0, 0.0)),
            (Point3::new(4.0, 0.0, 0.0), Point3::new(4.0, 2.0, 0.0)),
            (Point3::new(4.0, 2.0, 0.0), Point3::new(0.0, 2.0, 0.0)),
            (Point3::new(0.0, 2.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ];
        for (a, b) in c {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let region = only_region(&doc, gs);
    let (id, _) = doc.extrude_region(gs, region, 1.0).expect("extrude box");
    (doc, id)
}

#[test]
fn follow_me_face_profile_sweeps_a_separate_object() {
    // A solid FACE as the profile (design §3a): the box's x = 0 side face
    // swept along a drawn path births a NEW object; the box is untouched.
    let (mut doc, cube) = boxed_document();
    let side = {
        let obj = doc.object(cube).expect("box live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().x < -0.9)
            .map(|(id, _)| id)
            .expect("x = 0 side face")
    };
    let ps = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(ps).expect("sketch live");
        // A path heading away from the face — detached, carried (§2a).
        sk.add_segment(Point3::new(-1.0, 1.0, 0.0), Point3::new(-3.0, 1.0, 0.0))
            .expect("path segment");
    }
    let edges: Vec<SketchEdgeId> = doc.sketch(ps).expect("live").edges().keys().collect();
    let path = kernel::FollowMePath::SketchEdges {
        sketch: ps,
        edges: edges.clone(),
    };
    let (swept, _) = doc
        .follow_me_face(cube, side, &path, None)
        .expect("face profile sweeps");
    assert_ne!(swept, cube);
    assert!(doc.visible_object_ids().contains(&swept));
    assert!(doc.visible_object_ids().contains(&cube), "box untouched");
    assert_eq!(
        doc.object(cube).expect("box live").faces().len(),
        6,
        "box untouched"
    );
    let ring = doc.object(swept).expect("swept live");
    assert_eq!(ring.watertight(), WatertightState::Watertight);
    // The 2 x 1 face carried along a 2-long path: an exact 2 x 1 x 2 slab.
    // (Volume via the box-minus… simply: 2 area x 2 length.)
    // Undo hides only the swept object; redo restores it.
    doc.undo().expect("undo sweep");
    assert!(!doc.visible_object_ids().contains(&swept));
    assert!(doc.visible_object_ids().contains(&cube));
    doc.redo().expect("redo sweep");
    assert!(doc.visible_object_ids().contains(&swept));
}

/// `extrude_face_as_new_object` (design tool-parity §2, Ctrl-push/pull):
/// straight-extrudes a solid face's own boundary into a NEW top-level
/// Object, leaving the source untouched — a straight-line sibling of
/// `follow_me_face_profile_sweeps_a_separate_object` above, sharing the
/// same non-merging insertion.
#[test]
fn extrude_face_as_new_object_births_a_coincident_solid_leaving_the_source_untouched() {
    let (mut doc, cube) = boxed_document();
    let original = doc.object(cube).unwrap().clone();
    let top = {
        let obj = doc.object(cube).expect("box live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("z = 1 top face")
    };

    let (boss, change) = doc
        .extrude_face_as_new_object(cube, top, 2.0)
        .expect("extrude the top face into a new object");

    assert_ne!(boss, cube);
    assert!(doc.visible_object_ids().contains(&boss));
    assert!(doc.visible_object_ids().contains(&cube), "source untouched");
    assert!(
        objects_equivalent(doc.object(cube).unwrap(), &original),
        "the source solid's geometry is byte-for-byte untouched"
    );
    assert_eq!(change.objects_touched, vec![boss]);

    let new_obj = doc.object(boss).expect("new object live");
    assert_eq!(new_obj.watertight(), WatertightState::Watertight);
    // The 4 x 2 top face extruded by 2.0: an exact 4 x 2 x 2 slab, coincident
    // with (sharing a footprint with, not merged into) the source's top face.
    assert!((signed_volume(new_obj).abs() - 16.0).abs() < 1e-9);
    assert!(approx_pt(centroid(new_obj), Point3::new(2.0, 1.0, 2.0)));

    // One undo hides only the new object; the source stays exactly as it was
    // the whole time. Redo restores it.
    doc.undo().expect("undo the extrude");
    assert!(!doc.visible_object_ids().contains(&boss));
    assert!(doc.visible_object_ids().contains(&cube));
    assert!(objects_equivalent(doc.object(cube).unwrap(), &original));
    doc.redo().expect("redo the extrude");
    assert!(doc.visible_object_ids().contains(&boss));
}

/// A NEGATIVE distance is honored too — Hew's solids interpenetrate freely
/// (ARCHITECTURE.md), so extruding "into" the source simply births a new
/// solid occupying that space, still leaving the source's own volume
/// untouched.
#[test]
fn extrude_face_as_new_object_accepts_a_negative_distance() {
    let (mut doc, cube) = boxed_document();
    let original = doc.object(cube).unwrap().clone();
    let top = {
        let obj = doc.object(cube).expect("box live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("z = 1 top face")
    };

    let (boss, _) = doc
        .extrude_face_as_new_object(cube, top, -0.5)
        .expect("a negative distance extrudes the other way");
    let new_obj = doc.object(boss).expect("new object live");
    assert_eq!(new_obj.watertight(), WatertightState::Watertight);
    assert!((signed_volume(new_obj).abs() - 4.0).abs() < 1e-9);
    assert!(
        objects_equivalent(doc.object(cube).unwrap(), &original),
        "the source is untouched even when the new solid overlaps its interior"
    );
}

/// Typed refusals: a stale/hidden object, a stale face, a definition-member
/// face (only world objects have a face to extrude at world scale), and a
/// degenerate distance. The document is untouched by every refusal.
#[test]
fn extrude_face_as_new_object_refuses_stale_inputs_and_touches_nothing() {
    let (mut doc, cube) = boxed_document();
    let top = {
        let obj = doc.object(cube).expect("box live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("top face")
    };
    let hash0 = doc.state_hash();

    assert_eq!(
        doc.extrude_face_as_new_object(ObjectId::default(), top, 1.0),
        Err(DocumentError::UnknownObject)
    );
    assert_eq!(
        doc.extrude_face_as_new_object(cube, FaceId::default(), 1.0),
        Err(DocumentError::UnknownFace)
    );
    assert_eq!(
        doc.extrude_face_as_new_object(cube, top, 1e-12),
        Err(DocumentError::Extrude(
            kernel::ExtrudeError::DistanceTooSmall
        ))
    );
    assert_eq!(
        doc.state_hash(),
        hash0,
        "the document is untouched by every refusal so far"
    );

    // A definition member's face is not reachable at world scale — `cube`
    // itself becomes one via `make_component` (a real, successful mutation,
    // not a refusal), so the untouched-check below is against the hash
    // AFTER that legitimate change.
    let (_comp, _inst, _) = doc.make_component(&[NodeId::Object(cube)]).unwrap();
    let hash1 = doc.state_hash();
    assert_eq!(
        doc.extrude_face_as_new_object(cube, top, 1.0),
        Err(DocumentError::UnknownObject),
        "cube is now a definition member, not a world object"
    );
    assert_eq!(
        doc.state_hash(),
        hash1,
        "the document is untouched by the definition-member refusal"
    );
}

#[test]
fn follow_me_merged_consumes_the_path_solid_in_one_undo_step() {
    // design §3b through the REGION-profile gesture: a standing profile
    // sweeps around the box's top face loop and merges with the box in
    // one gesture — here the profile pokes into the box, so the oracle
    // picks Subtract and the rim is carved. ONE undo restores the box,
    // the profile scaffolding, and hides the merge together.
    let (mut doc, cube) = boxed_document();
    let top = {
        let obj = doc.object(cube).expect("box live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("top face")
    };
    // A standing profile mid-edge on the y = 0 rim, half inside the box:
    // plane x = 2 crosses the (0,0,1)→(4,0,1) top edge strictly.
    let ps = doc.add_sketch(profile_plane_x(2.0));
    draw_profile_rect(&mut doc, ps, 2.0, -0.2, 0.8, 0.2, 1.2);
    let region = only_region(&doc, ps);
    let path = kernel::FollowMePath::FaceLoop {
        object: cube,
        face: top,
    };
    let (merged, _) = doc
        .follow_me_merged(ps, region, &path, None)
        .expect("rim profile sweeps and merges");
    assert!(!doc.visible_object_ids().contains(&cube), "base consumed");
    assert!(doc.visible_object_ids().contains(&merged));
    assert_eq!(doc.visible_object_ids().len(), 1, "one gesture, one solid");
    assert_eq!(
        doc.object(merged).expect("merged live").watertight(),
        WatertightState::Watertight
    );
    // The carve removed material: the merged solid is smaller than the box.
    // ONE undo restores everything.
    doc.undo().expect("undo merged sweep");
    assert!(doc.visible_object_ids().contains(&cube), "base restored");
    assert!(!doc.visible_object_ids().contains(&merged));
    assert_eq!(
        doc.sketch(ps)
            .expect("profile sketch restored")
            .edges()
            .len(),
        4,
        "scaffolding restored in the same undo step"
    );
    doc.redo().expect("redo merged sweep");
    assert!(!doc.visible_object_ids().contains(&cube));
    assert!(doc.visible_object_ids().contains(&merged));

    // An edge path has no solid to merge with: typed refusal.
    let mut d2 = Document::new();
    let ps2 = d2.add_sketch(profile_plane_x(0.0));
    draw_profile_rect(&mut d2, ps2, 0.0, -0.2, 0.2, 0.2, 0.6);
    let gs2 = d2.add_sketch(ground());
    d2.sketch_mut(gs2)
        .expect("live")
        .add_segment(Point3::ORIGIN, Point3::new(2.0, 0.0, 0.0))
        .expect("segment");
    let e2: Vec<SketchEdgeId> = d2.sketch(gs2).expect("live").edges().keys().collect();
    let r2 = only_region(&d2, ps2);
    let err = d2
        .follow_me_merged(
            ps2,
            r2,
            &kernel::FollowMePath::SketchEdges {
                sketch: gs2,
                edges: e2,
            },
            None,
        )
        .unwrap_err();
    assert!(matches!(err, DocumentError::UnknownObject));
}

#[test]
fn follow_me_merged_cuts_a_rebate_from_a_profile_at_a_corner_of_the_board() {
    // Issue #75: a board 13 3/8" x 7 3/4" x 3/4", its front face (z = 0)
    // the path, and a 6 mm square drawn on the end face's plane (x = 0) at
    // the front face's corner, over the board. Merged, the sweep cuts a 6 x
    // 6 mm rebate all the way around the front face, in one undo step.
    let (l, w, t, a) = (0.339725, 0.19685, 0.01905, 0.006);
    let mut doc = Document::new();
    let board = extrude_box(&mut doc, 0.0, 0.0, l, w, -t, t);
    let front = {
        let obj = doc.object(board).expect("board live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("front face")
    };
    let ps = doc.add_sketch(profile_plane_x(0.0));
    draw_profile_rect(&mut doc, ps, 0.0, 0.0, -a, a, 0.0);
    let region = only_region(&doc, ps);
    let path = kernel::FollowMePath::FaceLoop {
        object: board,
        face: front,
    };
    let (merged, _) = doc
        .follow_me_merged(ps, region, &path, None)
        .expect("the rebate sweeps and carves");
    let obj = doc.object(merged).expect("merged live");
    obj.validate().expect("valid");
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    let rebate = (l * w - (l - 2.0 * a) * (w - 2.0 * a)) * a;
    let v = enclosed_volume(obj);
    assert!(
        (v - (l * w * t - rebate)).abs() < 1e-12,
        "volume {v}, expected {}",
        l * w * t - rebate
    );
    assert_eq!(
        doc.visible_object_ids(),
        vec![merged],
        "one gesture, one solid"
    );
    doc.undo().expect("undo the rebate");
    assert!(doc.visible_object_ids().contains(&board), "board restored");
    assert!(!doc.visible_object_ids().contains(&merged));
}

/// The #75 playtest board, 0.34 x 0.20 x 0.019 m, flat on the ground, with
/// a 6 mm square drawn ON its x = 0 end face at the top corner `y0..y0+a`
/// (the Rectangle tool's draw-on-face path): the imprint splits the end
/// face and leaves the top face's outer loop with a fifth, collinear
/// vertex where the imprint's top edge meets the board edge. Returns the
/// document, the board, its top face, and the imprinted end-face region.
fn board_with_end_imprint(y0: f64) -> (Document, kernel::ObjectId, FaceId, FaceId) {
    let (l, w, t, a) = (0.34, 0.20, 0.019, 0.006);
    let mut doc = Document::new();
    let board = extrude_box(&mut doc, 0.0, 0.0, l, w, 0.0, t);
    let end = {
        let obj = doc.object(board).expect("board live");
        obj.faces()
            .values()
            .find(|f| f.plane.normal().x < -0.9)
            .map(|f| f.plane)
            .expect("end face")
    };
    let mut objects = doc.draft_participants(end, None);
    if !objects.contains(&board) {
        objects.push(board);
    }
    let ring = [
        Point3::new(0.0, y0, t - a),
        Point3::new(0.0, y0 + a, t - a),
        Point3::new(0.0, y0 + a, t),
        Point3::new(0.0, y0, t),
    ];
    doc.draft(end, None, &objects, "Rectangle", |w| {
        for i in 0..4 {
            w.add_segment(ring[i], ring[(i + 1) % 4])?;
        }
        Ok(())
    })
    .expect("the rectangle imprints the end face");
    let obj = doc.object(board).expect("board live after the imprint");
    let top = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().z > 0.9 && f.plane.signed_distance(Point3::ORIGIN).abs() > 0.01
        })
        .map(|(id, _)| id)
        .expect("top face");
    assert_eq!(
        obj.loop_positions(obj.faces()[top].outer_loop).count(),
        5,
        "the imprint leaves a collinear vertex on the top face's rim"
    );
    let mid = Point3::new(0.0, y0 + a / 2.0, t - a / 2.0);
    let imprint = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().x < -0.9 && {
                let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
                ring.len() == 4 && ring.iter().all(|p| (p.y - mid.y).abs() <= a / 2.0 + 1e-9)
            }
        })
        .map(|(id, _)| id)
        .expect("the imprinted end-face square");
    (doc, board, top, imprint)
}

#[test]
fn follow_me_rebate_still_sweeps_after_an_imprint_on_the_end_face() {
    // Playtest of #75: imprinting a 6 mm square on the board's end face
    // first leaves the top face's rim with a collinear vertex (zero turn).
    // That vertex is no corner — the path's geometry is unchanged — so a
    // 6 mm rebate profile at either top corner of either end still sweeps
    // around the top face and carves the same rebate a clean board gets:
    // a detached-sketch profile through `follow_me_merged`, and the
    // imprinted end-face square itself through `follow_me_face`.
    let (l, w, t, a) = (0.34, 0.20, 0.019, 0.006);
    let expected = l * w * t - (l * w - (l - 2.0 * a) * (w - 2.0 * a)) * a;
    let check = |doc: &Document, merged: kernel::ObjectId, what: &str| {
        let obj = doc.object(merged).expect("merged live");
        obj.validate()
            .unwrap_or_else(|e| panic!("{what}: invalid: {e:?}"));
        assert_eq!(obj.watertight(), WatertightState::Watertight, "{what}");
        let v = enclosed_volume(obj);
        assert!(
            (v - expected).abs() < 1e-12,
            "{what}: volume {v}, expected {expected}"
        );
        assert_eq!(doc.visible_object_ids(), vec![merged], "{what}: one solid");
    };
    for imprint_y in [0.0, w - a] {
        // A detached 6 mm square at every top corner, on the end plane
        // through it, hanging over the board.
        for (x, y0) in [(0.0, 0.0), (0.0, w - a), (l, 0.0), (l, w - a)] {
            let what = format!("imprint at y {imprint_y}, detached profile at ({x}, {y0})");
            let (mut doc, board, top, _) = board_with_end_imprint(imprint_y);
            let plane =
                Plane::from_point_normal(Point3::new(x, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0))
                    .expect("end plane");
            let ring = [
                Point3::new(x, y0, t - a),
                Point3::new(x, y0 + a, t - a),
                Point3::new(x, y0 + a, t),
                Point3::new(x, y0, t),
            ];
            let (report, _) = doc
                .draft_detached_new(plane, None, "Rectangle", |w| {
                    for i in 0..4 {
                        w.add_segment(ring[i], ring[(i + 1) % 4])?;
                    }
                    Ok(())
                })
                .expect("detached profile");
            let ps = report.sketches[0];
            let region = only_region(&doc, ps);
            let path = kernel::FollowMePath::FaceLoop {
                object: board,
                face: top,
            };
            let (merged, _) = doc
                .follow_me_merged(ps, region, &path, None)
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            check(&doc, merged, &what);
        }
        // The imprinted square itself as the profile (a face of the board,
        // so the sweep merges with it).
        let what = format!("imprinted end-face profile at y {imprint_y}");
        let (mut doc, board, top, imprint) = board_with_end_imprint(imprint_y);
        let path = kernel::FollowMePath::FaceLoop {
            object: board,
            face: top,
        };
        let (merged, _) = doc
            .follow_me_face(board, imprint, &path, None)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        check(&doc, merged, &what);
    }
}

#[test]
fn follow_me_sweeps_around_an_instanced_face_in_world_space() {
    // design §2e: a face loop reached through a component instance rides
    // the instance's pose into world space. Box → component; the original
    // instance keeps the identity pose; a second instance is translated
    // +10x. Sweeping around the SECOND instance's top face must produce
    // the molding at the translated position — where that instance
    // actually is, not at the definition's origin.
    let (mut doc, cube) = boxed_document();
    let (comp, _inst0, _) = doc
        .make_component(&[NodeId::Object(cube)])
        .expect("make component");
    let members = doc.def_members(comp).expect("members");
    let member = members[0];
    let pose = Transform::from_affine(&[
        1.0, 0.0, 0.0, 10.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]);
    let (inst2, _) = doc.place_instance(comp, pose).expect("place instance");
    let top = {
        let obj = doc.object(member).expect("member live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("top face")
    };
    // A standing profile mid-edge on the TRANSLATED box's y = 0 rim.
    let ps = doc.add_sketch(profile_plane_x(12.0));
    draw_profile_rect(&mut doc, ps, 12.0, -0.3, 1.0, 0.0, 1.3);
    let region = only_region(&doc, ps);
    let path = kernel::FollowMePath::InstanceFaceLoop {
        instance: inst2,
        object: member,
        face: top,
        occurrence: None,
    };
    let (swept, _) = doc
        .follow_me(ps, region, &path)
        .expect("instanced face loop sweeps in world space");
    let ring = doc.object(swept).expect("molding live");
    assert_eq!(ring.watertight(), WatertightState::Watertight);
    // Every molding vertex hugs the translated footprint (x in ~[9.7,14.3]).
    for v in ring.vertices().values() {
        assert!(
            v.position.x > 9.0 && v.position.x < 15.0,
            "molding must ride the TRANSLATED instance, got x={}",
            v.position.x
        );
    }

    // A reflected pose sweeps too.
    let mirror = Transform::from_affine(&[
        -1.0, 0.0, 0.0, 20.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]);
    let (inst3, _) = doc.place_instance(comp, mirror).expect("place mirrored");
    let ps2 = doc.add_sketch(profile_plane_x(18.0));
    draw_profile_rect(&mut doc, ps2, 18.0, -0.3, 1.0, 0.0, 1.3);
    let r2 = only_region(&doc, ps2);
    let (mirrored_sweep, _) = doc
        .follow_me(
            ps2,
            r2,
            &kernel::FollowMePath::InstanceFaceLoop {
                instance: inst3,
                object: member,
                face: top,
                occurrence: None,
            },
        )
        .expect("a mirrored instance's face loop sweeps");
    let ms = doc.object(mirrored_sweep).expect("mirrored molding live");
    assert_eq!(ms.watertight(), WatertightState::Watertight);
    assert!(ms.signed_volume() > 0.0, "mirrored sweep is outward");
}

/// A box component placed at +10x and wrapped in an outer component, as a
/// face pick through the outer instance reports it: (outer world instance,
/// nested leaf, leaf's top face). Returns (doc, inner component, inner
/// instance, outer component, outer instance, leaf, top face).
fn nested_box_placement() -> (
    Document,
    kernel::ComponentId,
    kernel::InstanceId,
    kernel::ComponentId,
    kernel::InstanceId,
    ObjectId,
    FaceId,
) {
    let (mut doc, cube) = boxed_document();
    let (inner, inner_inst, _) = doc
        .make_component(&[NodeId::Object(cube)])
        .expect("inner component");
    doc.transform_instance(
        inner_inst,
        &Transform::translation(Vec3::new(10.0, 0.0, 0.0)),
    )
    .expect("move inner placement");
    let (outer, outer_inst, _) = doc
        .make_component(&[NodeId::Instance(inner_inst)])
        .expect("outer component");
    let leaf = doc.def_members(inner).expect("inner members")[0];
    let top = doc
        .object(leaf)
        .expect("leaf live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .expect("top face");
    (doc, inner, inner_inst, outer, outer_inst, leaf, top)
}

/// A square profile on the y = `y` plane spanning `[x0, x1] x [z0, z1]`.
fn profile_on_y_plane(
    doc: &mut Document,
    y: f64,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
) -> (SketchId, SketchRegionId) {
    let s = doc.add_sketch(
        Plane::from_polygon(&[
            Point3::new(0.0, y, 0.0),
            Point3::new(1.0, y, 0.0),
            Point3::new(0.0, y, 1.0),
        ])
        .expect("vertical plane"),
    );
    {
        let sk = doc.sketch_mut(s).expect("sketch live");
        let c = [
            Point3::new(x0, y, z0),
            Point3::new(x1, y, z0),
            Point3::new(x1, y, z1),
            Point3::new(x0, y, z1),
        ];
        for i in 0..4 {
            sk.add_segment(c[i], c[(i + 1) % 4])
                .expect("profile segment");
        }
    }
    (s, only_region(doc, s))
}

#[test]
fn follow_me_around_a_nested_placement_face_sweeps_where_the_face_is() {
    // The inference pick of a face inside a nested component reports the
    // OUTER world instance and the nested leaf. The leaf's loop must ride
    // the nested placement's pose AND the outer pose (nested first, then
    // outer), so the molding lands around the face the user clicked.
    let (mut doc, _inner, _inner_inst, _outer, outer_inst, leaf, top) = nested_box_placement();
    let path = kernel::FollowMePath::InstanceFaceLoop {
        instance: outer_inst,
        object: leaf,
        face: top,
        occurrence: None,
    };

    // Identity outer pose: the face really spans world x 10..14. A
    // profile on its y = 0 rim at x = 12 sweeps there.
    let ps = doc.add_sketch(profile_plane_x(12.0));
    draw_profile_rect(&mut doc, ps, 12.0, -0.3, 1.0, 0.0, 1.3);
    let region = only_region(&doc, ps);
    let (swept, _) = doc
        .follow_me(ps, region, &path)
        .expect("a profile on the visible rim of the nested face sweeps");
    let ring = doc.object(swept).expect("molding live");
    assert_eq!(ring.watertight(), WatertightState::Watertight);
    for v in ring.vertices().values() {
        assert!(
            v.position.x > 9.0 && v.position.x < 15.0,
            "molding must ride the nested placement, got x={}",
            v.position.x
        );
    }

    // A profile at x = 2, the definition-local spot where nothing is
    // drawn in world space, must not find a path there.
    let ps2 = doc.add_sketch(profile_plane_x(2.0));
    draw_profile_rect(&mut doc, ps2, 2.0, -0.3, 1.0, 0.0, 1.3);
    let r2 = only_region(&doc, ps2);
    if let Ok((ghost, _)) = doc.follow_me(ps2, r2, &path) {
        let xs: Vec<f64> = doc
            .object(ghost)
            .expect("ghost live")
            .vertices()
            .values()
            .map(|v| v.position.x)
            .collect();
        panic!("swept around a face that is not there: molding x {xs:?}");
    }
}

#[test]
fn follow_me_around_a_nested_placement_face_composes_nested_then_outer_pose() {
    // A rotated outer instance pins the composition order: the leaf maps
    // through the nested +10x translation first, then the outer 90° turn
    // about z, landing at world x -2..0, y 10..14 (the reverse order would
    // put it at x 8..10, y 0..4).
    let (mut doc, _inner, _inner_inst, _outer, outer_inst, leaf, top) = nested_box_placement();
    let turn = Transform::from_affine(&[
        0.0, -1.0, 0.0, 0.0, //
        1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]);
    doc.transform_instance(outer_inst, &turn)
        .expect("turn outer");
    // The leaf's local y = 0 side now faces world +x at x = 0; a profile
    // just outside it on the plane y = 12.
    let (ps, region) = profile_on_y_plane(&mut doc, 12.0, 0.0, 1.0, 0.3, 1.3);
    let (swept, _) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::InstanceFaceLoop {
                instance: outer_inst,
                object: leaf,
                face: top,
                occurrence: None,
            },
        )
        .expect("the turned nested face sweeps");
    let ring = doc.object(swept).expect("molding live");
    assert_eq!(ring.watertight(), WatertightState::Watertight);
    for v in ring.vertices().values() {
        assert!(
            v.position.x > -2.5 && v.position.x < 0.5 && v.position.y > 9.5 && v.position.y < 14.5,
            "molding must ride nested-then-outer pose, got ({}, {})",
            v.position.x,
            v.position.y
        );
    }
}

#[test]
fn follow_me_instance_face_loop_refuses_a_definition_owned_instance() {
    // A nested member instance is not a world operand: its pose is in the
    // owning definition's frame. With the outer instance moved +20y, the
    // nested box shows at world y 20..22; resolving through the member
    // instance alone would sweep at y 0..2, where nothing is. Refused
    // typed, as every other world-path instance operand is.
    let (mut doc, _inner, inner_inst, _outer, outer_inst, leaf, top) = nested_box_placement();
    doc.transform_instance(
        outer_inst,
        &Transform::translation(Vec3::new(0.0, 20.0, 0.0)),
    )
    .expect("move outer");
    let ps = doc.add_sketch(profile_plane_x(12.0));
    draw_profile_rect(&mut doc, ps, 12.0, -0.3, 1.0, 0.0, 1.3);
    let region = only_region(&doc, ps);
    let res = doc.follow_me(
        ps,
        region,
        &kernel::FollowMePath::InstanceFaceLoop {
            instance: inner_inst,
            object: leaf,
            face: top,
            occurrence: None,
        },
    );
    assert!(
        matches!(res, Err(DocumentError::UnknownInstance)),
        "a definition-owned instance is not a world path operand, got {res:?}"
    );
}

#[test]
fn follow_me_instance_face_loop_refuses_an_object_outside_the_instance() {
    // The path object must be placed by the instance (directly or through
    // nested placements). A member of an unrelated definition, paired
    // with some other instance's pose, names no face the user can see.
    let (mut doc, cube) = boxed_document();
    let (comp_b, _inst_b, _) = doc
        .make_component(&[NodeId::Object(cube)])
        .expect("component B");
    let member_b = doc.def_members(comp_b).expect("B members")[0];
    let top_b = doc
        .object(member_b)
        .expect("B member live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .expect("top face");
    // An unrelated component A (a small cube), placed at +10x.
    let gs = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs).expect("sketch live");
        let c = [
            Point3::new(0.0, 5.0, 0.0),
            Point3::new(1.0, 5.0, 0.0),
            Point3::new(1.0, 6.0, 0.0),
            Point3::new(0.0, 6.0, 0.0),
        ];
        for i in 0..4 {
            sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
        }
    }
    let region = only_region(&doc, gs);
    let (cube_a, _) = doc.extrude_region(gs, region, 1.0).expect("cube A");
    let (_comp_a, inst_a, _) = doc
        .make_component(&[NodeId::Object(cube_a)])
        .expect("component A");
    doc.transform_instance(inst_a, &Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("move A");
    // A profile where B's face would land under A's pose (x 10..14).
    let ps = doc.add_sketch(profile_plane_x(12.0));
    draw_profile_rect(&mut doc, ps, 12.0, -0.3, 1.0, 0.0, 1.3);
    let pr = only_region(&doc, ps);
    let res = doc.follow_me(
        ps,
        pr,
        &kernel::FollowMePath::InstanceFaceLoop {
            instance: inst_a,
            object: member_b,
            face: top_b,
            occurrence: None,
        },
    );
    assert!(
        matches!(res, Err(DocumentError::UnknownObject)),
        "an object the instance does not place is refused, got {res:?}"
    );
}

#[test]
fn follow_me_instance_face_loop_refuses_an_ambiguous_nested_leaf() {
    // The outer definition places the inner component twice (+10x and
    // +30x), so (outer instance, leaf, face) names two different faces.
    // Without the placement path the kernel cannot tell which one was
    // picked: it refuses at path resolution rather than sweeping around
    // either one, or around the definition-local loop.
    let (mut doc, cube) = boxed_document();
    let (inner, first, _) = doc
        .make_component(&[NodeId::Object(cube)])
        .expect("inner component");
    doc.transform_instance(first, &Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("move first");
    let (second, _) = doc
        .place_instance(inner, Transform::translation(Vec3::new(30.0, 0.0, 0.0)))
        .expect("second placement");
    let (_outer, outer_inst, _) = doc
        .make_component(&[NodeId::Instance(first), NodeId::Instance(second)])
        .expect("outer component");
    let leaf = doc.def_members(inner).expect("inner members")[0];
    let top = doc
        .object(leaf)
        .expect("leaf live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .expect("top face");
    let path = kernel::FollowMePath::InstanceFaceLoop {
        instance: outer_inst,
        object: leaf,
        face: top,
        occurrence: None,
    };
    for x in [2.0, 12.0, 32.0] {
        let ps = doc.add_sketch(profile_plane_x(x));
        draw_profile_rect(&mut doc, ps, x, -0.3, 1.0, 0.0, 1.3);
        let region = only_region(&doc, ps);
        let res = doc.follow_me(ps, region, &path);
        assert!(
            matches!(res, Err(ref e) if !matches!(e, DocumentError::FollowMe(_))),
            "profile at x={x}: an ambiguous nested leaf is refused at path resolution, got {res:?}"
        );
    }
}

#[test]
fn follow_me_instance_face_loop_resolves_the_one_shown_nested_leaf() {
    // The outer definition places the inner component twice (+10x and
    // +30x), but the +30x member is hidden: only one copy of the leaf's
    // face can be seen or picked, so (outer instance, leaf, face) names
    // exactly that one and the path resolves to it, rather than being
    // refused as ambiguous.
    let (mut doc, cube) = boxed_document();
    let (inner, first, _) = doc
        .make_component(&[NodeId::Object(cube)])
        .expect("inner component");
    doc.transform_instance(first, &Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .expect("move first");
    let (second, _) = doc
        .place_instance(inner, Transform::translation(Vec3::new(30.0, 0.0, 0.0)))
        .expect("second placement");
    let (outer, outer_inst, _) = doc
        .make_component(&[NodeId::Instance(first), NodeId::Instance(second)])
        .expect("outer component");
    doc.open_explode_session(outer_inst).expect("enter outer");
    doc.set_node_user_hidden(NodeId::Instance(second), true);
    doc.close_explode_session().expect("leave outer");
    assert_eq!(
        doc.expanded_def_placements_shown(outer)
            .iter()
            .filter(|s| **s)
            .count(),
        1,
        "one of the two placements is shown"
    );
    let leaf = doc.def_members(inner).expect("inner members")[0];
    let top = doc
        .object(leaf)
        .expect("leaf live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .expect("top face");
    let path = kernel::FollowMePath::InstanceFaceLoop {
        instance: outer_inst,
        object: leaf,
        face: top,
        occurrence: None,
    };
    let (points, closed) = doc
        .follow_me_path_points(&path)
        .expect("the one shown placement resolves");
    assert!(closed);
    assert!(
        points
            .iter()
            .all(|q| (10.0 - 1e-9..=14.0 + 1e-9).contains(&q.x) && (q.z - 1.0).abs() < 1e-9),
        "the loop is the shown +10x copy's top face: {points:?}"
    );
    // A sweep around that face runs where it is seen.
    let ps = doc.add_sketch(profile_plane_x(12.0));
    draw_profile_rect(&mut doc, ps, 12.0, -0.3, 1.0, 0.0, 1.3);
    let region = only_region(&doc, ps);
    doc.follow_me(ps, region, &path)
        .expect("sweep around the shown nested leaf");
}

#[test]
fn follow_me_grouped_births_inside_the_group() {
    // design §2f: a sweep committed while editing a group lands IN the
    // group. Two boxes grouped; a molding swept with follow_me_grouped
    // joins them as a member; undo hides it without disturbing the group.
    let (mut doc, a) = boxed_document();
    let gs2 = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs2).expect("live");
        let c = [
            (Point3::new(6.0, 0.0, 0.0), Point3::new(7.0, 0.0, 0.0)),
            (Point3::new(7.0, 0.0, 0.0), Point3::new(7.0, 1.0, 0.0)),
            (Point3::new(7.0, 1.0, 0.0), Point3::new(6.0, 1.0, 0.0)),
            (Point3::new(6.0, 1.0, 0.0), Point3::new(6.0, 0.0, 0.0)),
        ];
        for (p, q) in c {
            sk.add_segment(p, q).expect("segment");
        }
    }
    let r2 = only_region(&doc, gs2);
    let (b, _) = doc.extrude_region(gs2, r2, 1.0).expect("extrude b");
    let (gid, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let top = {
        let obj = doc.object(a).expect("a live");
        obj.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("top face")
    };
    let ps = doc.add_sketch(profile_plane_x(2.0));
    draw_profile_rect(&mut doc, ps, 2.0, -0.3, 1.0, 0.0, 1.3);
    let region = only_region(&doc, ps);
    let path = kernel::FollowMePath::FaceLoop {
        object: a,
        face: top,
    };
    let (swept, change) = doc
        .follow_me_grouped(ps, region, &path, None, gid)
        .expect("grouped sweep");
    assert_eq!(doc.node_parent(NodeId::Object(swept)), Some(gid));
    assert!(
        doc.group_members(gid)
            .expect("group live")
            .contains(&NodeId::Object(swept)),
        "molding is a member of the edited group"
    );
    assert!(change.groups_touched.contains(&gid));
    doc.undo().expect("undo grouped sweep");
    assert!(!doc.visible_object_ids().contains(&swept));
    assert!(doc.group_members(gid).is_some(), "group survives undo");
}

#[test]
fn island_transform_undo_survives_a_consume_and_restore_cycle() {
    // The playtest panic: draw a profile island, MOVE it
    // (TransformSketchIsland), sweep it (consuming the island's edges),
    // then undo twice. The sweep's undo restores the edges under FRESH
    // island ids, so the island-transform undo used to hit its stale id
    // and panic ("inverse of a validated island transform must
    // re-apply"). It now re-resolves the island by its recorded anchor
    // and restores the geometry exactly.
    let mut doc = Document::new();
    let gs = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs).expect("sketch live");
        sk.add_segment(Point3::ORIGIN, Point3::new(2.0, 0.0, 0.0))
            .expect("path");
    }
    let path_edges: Vec<SketchEdgeId> = doc.sketch(gs).expect("live").edges().keys().collect();
    let ps = doc.add_sketch(profile_plane_x(0.0));
    draw_profile_rect(&mut doc, ps, 0.0, 0.5, 0.5, 1.0, 1.0);
    let island = doc
        .sketch(ps)
        .expect("live")
        .islands()
        .keys()
        .next()
        .expect("one island");
    // Move the profile island down-left, THEN sweep it.
    let shift = Transform::from_affine(&[
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, -0.5, //
        0.0, 0.0, 1.0, -0.5,
    ]);
    doc.transform_sketch_island(ps, island, &shift)
        .expect("move the profile island");
    let region = only_region(&doc, ps);
    let (swept, _) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::SketchEdges {
                sketch: gs,
                edges: path_edges,
            },
        )
        .expect("sweep");
    assert!(doc.visible_object_ids().contains(&swept));

    // Undo #1: the sweep — scaffolding restored under fresh island ids.
    doc.undo().expect("undo the sweep");
    // Undo #2: the island move — used to PANIC on the stale island id.
    doc.undo()
        .expect("undo the island move re-resolves by anchor");
    let sk = doc.sketch(ps).expect("profile sketch live");
    let has_origin_corner = sk.vertices().values().any(|v| {
        v.position
            .approx_eq(Point3::new(0.0, 0.5, 0.5), kernel::tol::POINT_MERGE)
    });
    assert!(
        has_origin_corner,
        "the island is back at its pre-move position"
    );

    // Redo both: the mirror path re-resolves the same way.
    doc.redo().expect("redo the island move");
    doc.redo().expect("redo the sweep");
    assert!(doc.visible_object_ids().contains(&swept));

    // And the same cycle through EXTRUSION (the pre-existing sibling).
    let mut d2 = Document::new();
    let ps2 = d2.add_sketch(ground());
    {
        let sk = d2.sketch_mut(ps2).expect("live");
        let c = [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
            (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
            (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ];
        for (a, b) in c {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let isl2 = d2
        .sketch(ps2)
        .expect("live")
        .islands()
        .keys()
        .next()
        .expect("island");
    let slide = Transform::from_affine(&[
        1.0, 0.0, 0.0, 3.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]);
    d2.transform_sketch_island(ps2, isl2, &slide).expect("move");
    let r2 = only_region(&d2, ps2);
    d2.extrude_region(ps2, r2, 1.0).expect("extrude");
    d2.undo().expect("undo extrude");
    d2.undo().expect("undo island move after extrusion cycle");
}

/// Painting a face, a logical face or a solid with the material it already
/// has changes nothing: no undo step, and Redo survives.
#[test]
fn painting_the_same_material_records_nothing_and_keeps_redo() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("red", Rgba8::rgb(200, 0, 0)));
    let blue = doc.add_material(Material::solid("blue", Rgba8::rgb(0, 0, 200)));
    let top = face_with_normal(&doc, obj, Vec3::new(0.0, 0.0, 1.0));
    doc.paint_logical_face(obj, top, Some(red)).expect("paint");
    doc.set_object_material(obj, Some(red)).expect("base");
    doc.set_object_material(obj, Some(blue)).expect("base");
    doc.undo().expect("undo");
    let depths = (doc.undo_depth(), doc.redo_depth());

    doc.paint_logical_face(obj, top, Some(red)).expect("same");
    doc.paint_face(obj, top, Some(red)).expect("same");
    doc.set_object_material(obj, Some(red)).expect("same");
    assert_eq!((doc.undo_depth(), doc.redo_depth()), depths);

    doc.redo().expect("redo survives");
    assert_eq!(
        doc.object(obj).expect("live").default_material(),
        Some(blue)
    );
    // A real change still records.
    let depth = doc.undo_depth();
    doc.paint_logical_face(obj, top, Some(blue)).expect("paint");
    assert_eq!(doc.undo_depth(), depth + 1);
}

/// A placement painted its own material again records nothing.
#[test]
fn painting_a_placement_its_own_material_records_nothing() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let red = doc.add_material(Material::solid("red", Rgba8::rgb(200, 0, 0)));
    let (_, inst, _) = doc.make_component(&[NodeId::Object(obj)]).expect("make");
    let depth = doc.undo_depth();
    doc.set_instance_material(inst, None).expect("same");
    assert_eq!(doc.undo_depth(), depth);
    doc.set_instance_material(inst, Some(red)).expect("paint");
    assert_eq!(doc.undo_depth(), depth + 1);
    doc.set_instance_material(inst, Some(red)).expect("same");
    assert_eq!(doc.undo_depth(), depth + 1);
}

// --------------------------------------------------------------- annotations

/// A plane whose normal is +Z through the origin (matches [`ground`], spelled
/// out locally so these tests read standalone).
fn xy_plane() -> Plane {
    ground()
}

fn point_anchor(node: Option<NodeId>, p: Point3) -> Anchor {
    Anchor { node, point: p }
}

#[test]
fn add_linear_dimension_is_queryable_and_undoable() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a = point_anchor(Some(NodeId::Object(obj)), Point3::new(0.0, 0.0, 0.0));
    let b = point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.0, 0.0));
    let id = doc
        .add_linear_dimension(a, b, Vec3::new(0.0, -0.5, 0.0), xy_plane(), None)
        .expect("add linear dimension");

    assert_eq!(doc.annotation_ids(), vec![id]);
    assert_eq!(doc.annotation_detached(id), Some(false));
    match doc.annotation(id).expect("live") {
        Annotation::LinearDimension { a, b, .. } => {
            assert_eq!(a.point, Point3::new(0.0, 0.0, 0.0));
            assert_eq!(b.point, Point3::new(1.0, 0.0, 0.0));
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }

    doc.undo().expect("undo create");
    assert!(
        doc.annotation_ids().is_empty(),
        "undo hides the created annotation"
    );
    assert!(doc.annotation(id).is_none());

    doc.redo().expect("redo create");
    assert_eq!(
        doc.annotation_ids(),
        vec![id],
        "redo unhides with the SAME AnnotationId"
    );
}

#[test]
fn add_radial_dimension_is_queryable() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let anchor = point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.5, 0.0));
    let curve = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: xy_plane(),
    };
    let id = doc
        .add_radial_dimension(
            anchor,
            RadialKind::Radius,
            curve,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("add radial dimension");
    match doc.annotation(id).expect("live") {
        Annotation::RadialDimension { kind, curve, .. } => {
            assert_eq!(*kind, RadialKind::Radius);
            assert_eq!(curve.radius, 0.5);
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }
}

#[test]
fn add_leader_text_roundtrip() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let anchor = point_anchor(Some(NodeId::Object(obj)), Point3::new(0.0, 0.0, 1.0));
    let id = doc
        .add_leader_text(anchor, Vec3::new(0.2, 0.2, 0.0), "note".to_string())
        .expect("add leader text");
    match doc.annotation(id).expect("live") {
        Annotation::LeaderText { text, .. } => assert_eq!(text, "note"),
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

#[test]
fn add_linear_dimension_rejects_coincident_anchors() {
    let mut doc = Document::new();
    let p = Point3::new(1.0, 1.0, 1.0);
    let a = point_anchor(None, p);
    let b = point_anchor(None, p);
    assert_eq!(
        doc.add_linear_dimension(a, b, Vec3::ZERO, xy_plane(), None),
        Err(DocumentError::DegenerateAnnotation)
    );
    assert!(doc.annotation_ids().is_empty(), "document untouched on Err");
}

#[test]
fn add_linear_dimension_rejects_non_finite_coordinates() {
    let mut doc = Document::new();
    let nan = f64::NAN;
    let a = point_anchor(None, Point3::new(nan, 0.0, 0.0));
    let b = point_anchor(None, Point3::new(1.0, 0.0, 0.0));
    assert_eq!(
        doc.add_linear_dimension(a, b, Vec3::ZERO, xy_plane(), None),
        Err(DocumentError::DegenerateAnnotation)
    );
}

#[test]
fn add_radial_dimension_rejects_non_positive_radius() {
    let mut doc = Document::new();
    let anchor = point_anchor(None, Point3::ORIGIN);
    let bad_curve = CapturedCurve {
        center: Point3::ORIGIN,
        radius: 0.0,
        plane: xy_plane(),
    };
    assert_eq!(
        doc.add_radial_dimension(
            anchor,
            RadialKind::Radius,
            bad_curve,
            Vec3::new(1.0, 0.0, 0.0),
            None
        ),
        Err(DocumentError::DegenerateAnnotation)
    );
}

#[test]
fn add_annotation_rejects_stale_anchor_node() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.delete_node(NodeId::Object(obj)).expect("delete");
    let a = point_anchor(Some(NodeId::Object(obj)), Point3::ORIGIN);
    let b = point_anchor(None, Point3::new(1.0, 0.0, 0.0));
    assert_eq!(
        doc.add_linear_dimension(a, b, Vec3::ZERO, xy_plane(), None),
        Err(DocumentError::UnknownObject)
    );
}

#[test]
fn delete_annotation_undo_redo_round_trips() {
    let mut doc = Document::new();
    let id = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "x".to_string(),
        )
        .unwrap();
    doc.delete_annotation(id).expect("delete");
    assert!(
        doc.annotation_ids().is_empty(),
        "deleted annotation is hidden"
    );

    doc.undo().expect("undo delete");
    assert_eq!(doc.annotation_ids(), vec![id], "undo unhides it");

    doc.redo().expect("redo delete");
    assert!(doc.annotation_ids().is_empty(), "redo re-hides it");
}

#[test]
fn delete_annotation_rejects_unknown_or_already_hidden() {
    let mut doc = Document::new();
    let id = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "x".to_string(),
        )
        .unwrap();
    doc.delete_annotation(id).unwrap();
    assert_eq!(
        doc.delete_annotation(id),
        Err(DocumentError::UnknownAnnotation)
    );

    let mut other = Document::new();
    let stray = other
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "y".to_string(),
        )
        .unwrap();
    assert_eq!(
        doc.delete_annotation(stray),
        Err(DocumentError::UnknownAnnotation)
    );
}

#[test]
fn update_annotation_replaces_value_clears_detached_and_is_undoable() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(obj)), Point3::ORIGIN),
            Vec3::ZERO,
            "before".to_string(),
        )
        .unwrap();
    // Force a detach so update_annotation's detached-clearing contract is
    // actually exercised. (The replacement below changes the anchor/offset,
    // not just the text, so this is a geometry-changing update — see
    // `update_annotation_text_only_edit_preserves_detached` for the
    // text-only case, which does NOT clear it.)
    doc.delete_node(NodeId::Object(obj)).expect("delete node");
    assert_eq!(doc.annotation_detached(id), Some(true));
    doc.undo().expect("undo delete to get the object back"); // restore geometry, detach recomputed clean
    assert_eq!(doc.annotation_detached(id), Some(false));

    // Re-force detach without a live node, to prove update clears it.
    let obj2 = NodeId::Object(obj);
    doc.delete_node(obj2).unwrap();
    assert_eq!(doc.annotation_detached(id), Some(true));

    let new_value = Annotation::LeaderText {
        anchor: point_anchor(None, Point3::new(2.0, 2.0, 2.0)),
        offset: Vec3::new(1.0, 0.0, 0.0),
        text: "after".to_string(),
    };
    doc.update_annotation(id, new_value.clone())
        .expect("update");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "update clears detached"
    );
    assert_eq!(doc.annotation(id).unwrap(), &new_value);

    doc.undo().expect("undo update");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { text, .. } => assert_eq!(text, "before"),
        other => panic!("expected LeaderText, got {other:?}"),
    }
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "undo restores the detached flag too"
    );

    doc.redo().expect("redo update");
    assert_eq!(doc.annotation(id).unwrap(), &new_value);
    assert_eq!(doc.annotation_detached(id), Some(false));
}

/// A text-only `update_annotation` (anchor/offset/plane/curve identical to
/// the stored value — only `text`/`text_override` differs) leaves an
/// existing `detached` warning exactly as it was; an update that ALSO
/// changes an anchor/geometry field clears it. "Only an explicit update
/// clears it" (the module doc comment) means a geometry-changing one — a
/// Tab-toggle-style text edit is not itself an assertion that the placement
/// is fresh (design-relevant refinement, see `Document::update_annotation`'s
/// doc comment).
#[test]
fn update_annotation_text_only_edit_preserves_detached_geometry_edit_clears() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let anchor = point_anchor(Some(NodeId::Object(obj)), Point3::ORIGIN);
    let offset = Vec3::new(1.0, 0.0, 0.0);
    let id = doc
        .add_leader_text(anchor, offset, "before".to_string())
        .unwrap();
    doc.delete_node(NodeId::Object(obj)).expect("delete node");
    assert_eq!(doc.annotation_detached(id), Some(true));

    // Text-only edit: SAME anchor/offset, different text. Detached stays set.
    let text_only = Annotation::LeaderText {
        anchor,
        offset,
        text: "renamed".to_string(),
    };
    doc.update_annotation(id, text_only.clone())
        .expect("text-only update");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "a text-only edit does not clear a stale detached warning"
    );
    assert_eq!(doc.annotation(id).unwrap(), &text_only);

    // Geometry edit: a different anchor point. Detached clears.
    let geometry_edit = Annotation::LeaderText {
        anchor: point_anchor(None, Point3::new(5.0, 5.0, 5.0)),
        offset,
        text: "renamed".to_string(),
    };
    doc.update_annotation(id, geometry_edit.clone())
        .expect("geometry-changing update");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "an anchor-changing edit clears detached"
    );
    assert_eq!(doc.annotation(id).unwrap(), &geometry_edit);

    // Undo the geometry edit restores the pre-edit (still detached) state.
    doc.undo().expect("undo geometry edit");
    assert_eq!(doc.annotation(id).unwrap(), &text_only);
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "undo restores the exact pre-edit detached flag"
    );

    // Redo re-applies the geometry edit and re-clears detached.
    doc.redo().expect("redo geometry edit");
    assert_eq!(doc.annotation(id).unwrap(), &geometry_edit);
    assert_eq!(doc.annotation_detached(id), Some(false));
}

#[test]
fn update_annotation_rejects_mismatched_kind() {
    let mut doc = Document::new();
    let id = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "x".to_string(),
        )
        .unwrap();
    let dimension = Annotation::LinearDimension {
        a: point_anchor(None, Point3::ORIGIN),
        b: point_anchor(None, Point3::new(1.0, 0.0, 0.0)),
        offset: Vec3::ZERO,
        plane: xy_plane(),
        text_override: None,
    };
    assert_eq!(
        doc.update_annotation(id, dimension),
        Err(DocumentError::MismatchedAnnotationKind)
    );
    // Untouched on error.
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { text, .. } => assert_eq!(text, "x"),
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

#[test]
fn update_annotation_rejects_unknown_id() {
    let mut doc = Document::new();
    let id = doc
        .add_leader_text(
            point_anchor(None, Point3::ORIGIN),
            Vec3::ZERO,
            "x".to_string(),
        )
        .unwrap();
    doc.delete_annotation(id).unwrap();
    let replacement = Annotation::LeaderText {
        anchor: point_anchor(None, Point3::ORIGIN),
        offset: Vec3::ZERO,
        text: "y".to_string(),
    };
    assert_eq!(
        doc.update_annotation(id, replacement),
        Err(DocumentError::UnknownAnnotation)
    );
}

/// The headline re-anchoring spec: move the anchored node, and the
/// dimension's anchor points, offset, and plane carry through EXACTLY (the
/// design's "move the box, the dimension follows"); undo restores the
/// pre-move state bit-for-bit.
#[test]
fn transform_object_reanchors_linear_dimension_and_undo_restores_exact_point() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let b0 = Point3::new(1.0, 0.0, 0.0);
    let offset0 = Vec3::new(0.0, -0.5, 0.0);
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), a0),
            point_anchor(Some(NodeId::Object(obj)), b0),
            offset0,
            xy_plane(),
            None,
        )
        .unwrap();

    let t = Transform::translation(Vec3::new(2.0, 3.0, 4.0));
    doc.transform_object(obj, &t).expect("move");

    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension { a, b, offset, .. } => {
            assert_eq!(
                a.point,
                Point3::new(2.0, 3.0, 4.0),
                "a follows the move exactly"
            );
            assert_eq!(
                b.point,
                Point3::new(3.0, 3.0, 4.0),
                "b follows the move exactly"
            );
            assert_eq!(
                *offset, offset0,
                "a translation doesn't change a placement vector"
            );
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.undo().expect("undo move");
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension { a, b, offset, .. } => {
            assert_eq!(a.point, a0, "undo restores the ORIGINAL point bit-for-bit");
            assert_eq!(b.point, b0);
            assert_eq!(*offset, offset0);
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }

    doc.redo().expect("redo move");
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension { a, b, .. } => {
            assert_eq!(a.point, Point3::new(2.0, 3.0, 4.0));
            assert_eq!(b.point, Point3::new(3.0, 3.0, 4.0));
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
}

/// Re-anchoring under a rotation (not just a translation), to prove the
/// mechanism carries the FULL linear map, not merely an offset.
#[test]
fn transform_object_rotation_reanchors_linear_dimension() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(1.0, 0.0, 0.0);
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), a0),
            point_anchor(None, Point3::new(0.0, 0.0, 1.0)),
            Vec3::new(1.0, 0.0, 0.0),
            xy_plane(),
            None,
        )
        .unwrap();
    // Quarter turn about Z: (1,0,0) -> (0,1,0).
    let t = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap();
    doc.transform_object(obj, &t).expect("rotate");
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension { a, .. } => {
            assert!(
                a.point.approx_eq(Point3::new(0.0, 1.0, 0.0), 1e-9),
                "expected ~ (0,1,0), got {:?}",
                a.point
            );
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
}

/// A [`RadialDimension`]'s captured circle cannot survive a non-similarity
/// (non-uniform-scale) transform — it flags `detached` rather than writing a
/// silently-wrong radius. Undo restores the ORIGINAL attached state exactly
/// (the regression this spec pins: undo must not re-derive `detached` by
/// re-applying the inverse transform, since a non-similarity map's inverse
/// is ALSO non-similarity — see `Document::reanchor_touched`'s doc comment).
#[test]
fn transform_object_non_similarity_scale_detaches_radial_dimension_and_undo_reattaches() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let curve0 = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: xy_plane(),
    };
    let anchor0 = Point3::new(1.0, 0.5, 0.0);
    let id = doc
        .add_radial_dimension(
            point_anchor(Some(NodeId::Object(obj)), anchor0),
            RadialKind::Radius,
            curve0,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    // Non-uniform scale: x2, y1, z1 — not a similarity.
    let t = Transform::scale(Vec3::new(2.0, 1.0, 1.0));
    doc.transform_object(obj, &t).expect("scale");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "a squashed circle can't be represented — flagged detached"
    );
    match doc.annotation(id).unwrap() {
        Annotation::RadialDimension { curve, .. } => {
            assert_eq!(
                curve.radius, 0.5,
                "the stale radius is left as-is, not silently wrong"
            );
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }

    doc.undo().expect("undo scale");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "undo restores the pre-scale attached state EXACTLY, not by re-deriving \
         from the inverse (also non-similarity) transform"
    );
    match doc.annotation(id).unwrap() {
        Annotation::RadialDimension { anchor, curve, .. } => {
            assert_eq!(anchor.point, anchor0);
            assert_eq!(curve.radius, 0.5);
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }

    doc.redo().expect("redo scale");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "redo re-applies the detach exactly"
    );
}

/// The other headline spec: deleting an anchored node detaches the
/// annotation (kept, not deleted, per the design), and undo re-attaches it
/// exactly.
#[test]
fn delete_node_detaches_annotation_and_undo_reattaches() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(obj)), Point3::new(0.5, 0.5, 1.0)),
            Vec3::new(0.1, 0.1, 0.0),
            "label".to_string(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.delete_node(NodeId::Object(obj))
        .expect("delete the anchored object");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "anchored node gone -> detached"
    );
    assert!(
        doc.annotation_ids().contains(&id),
        "detached annotations persist, not deleted"
    );

    doc.undo().expect("undo delete");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "node restored -> re-attached"
    );

    doc.redo().expect("redo delete");
    assert_eq!(doc.annotation_detached(id), Some(true));
}

/// A free-floating anchor (`node: None`) never reanchors and never detaches
/// — it names no node to track.
#[test]
fn free_floating_anchor_is_never_touched_by_transforms_or_deletes() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let p0 = Point3::new(5.0, 5.0, 5.0);
    let id = doc
        .add_leader_text(point_anchor(None, p0), Vec3::ZERO, "free".to_string())
        .unwrap();

    doc.transform_object(obj, &Transform::translation(Vec3::new(1.0, 1.0, 1.0)))
        .unwrap();
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => assert_eq!(anchor.point, p0),
        other => panic!("expected LeaderText, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.delete_node(NodeId::Object(obj)).unwrap();
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "no anchored node -> a deletion elsewhere cannot detach it"
    );
}

/// `transform_group` re-anchors an annotation on a member object, exactly
/// like `transform_object` (the group itself holds no pose — geometry is
/// baked into its leaf objects).
#[test]
fn transform_group_reanchors_annotation_on_member_object() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(obj)]).expect("group");
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(obj)), a0),
            Vec3::ZERO,
            "g".to_string(),
        )
        .unwrap();

    let t = Transform::translation(Vec3::new(10.0, 0.0, 0.0));
    doc.transform_group(group, &t).expect("move group");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => {
            assert_eq!(anchor.point, Point3::new(10.0, 0.0, 0.0));
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }

    doc.undo().expect("undo group move");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => assert_eq!(anchor.point, a0),
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

/// `transform_selection` re-anchors annotations on any touched object,
/// exercising the mixed-selection bake path.
#[test]
fn transform_selection_reanchors_annotation_on_touched_object() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(obj)), a0),
            Vec3::ZERO,
            "s".to_string(),
        )
        .unwrap();

    let t = Transform::translation(Vec3::new(0.0, 7.0, 0.0));
    doc.transform_selection(&[NodeId::Object(obj)], &[], &t)
        .expect("transform selection");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => {
            assert_eq!(anchor.point, Point3::new(0.0, 7.0, 0.0));
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }

    doc.undo().expect("undo");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => assert_eq!(anchor.point, a0),
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

/// `transform_instance` composes a delta into a component instance's pose
/// (never baked); an annotation anchored to the instance still re-anchors
/// exactly, because the composed delta IS the exact world-space map any
/// world point on the instance just moved by.
#[test]
fn transform_instance_reanchors_annotation() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (_component, instance, _) = doc
        .make_component(&[NodeId::Object(obj)])
        .expect("make component");

    let a0 = Point3::new(0.0, 0.0, 0.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Instance(instance)), a0),
            Vec3::ZERO,
            "i".to_string(),
        )
        .unwrap();

    let t = Transform::translation(Vec3::new(0.0, 0.0, 9.0));
    doc.transform_instance(instance, &t).expect("move instance");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => {
            assert_eq!(anchor.point, Point3::new(0.0, 0.0, 9.0));
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.undo().expect("undo instance move");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => assert_eq!(anchor.point, a0),
        other => panic!("expected LeaderText, got {other:?}"),
    }

    doc.redo().expect("redo instance move");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => {
            assert_eq!(anchor.point, Point3::new(0.0, 0.0, 9.0));
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

/// A second, UNRELATED transform after a detach never silently "heals" it —
/// only an explicit `update_annotation` clears `detached` (D1's scope
/// decision, documented on `Document::reanchor_touched`).
#[test]
fn detached_annotation_is_not_silently_healed_by_a_later_transform() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let curve0 = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: xy_plane(),
    };
    let id = doc
        .add_radial_dimension(
            point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.5, 0.0)),
            RadialKind::Radius,
            curve0,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .unwrap();

    // Detach it via a non-similarity scale.
    doc.transform_object(obj, &Transform::scale(Vec3::new(2.0, 1.0, 1.0)))
        .expect("scale");
    assert_eq!(doc.annotation_detached(id), Some(true));

    // A SUBSEQUENT rigid translation (a similarity) must not silently
    // re-attach it.
    doc.transform_object(obj, &Transform::translation(Vec3::new(1.0, 0.0, 0.0)))
        .expect("translate");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "a later unrelated transform must not silently clear a detach"
    );
}

/// The adversarial-review repro for the `Deleted` undo/redo coherence
/// finding: a detach caused by an EARLIER, unrelated mutation (a
/// non-similarity scale) must survive a later delete-of-the-anchored-node
/// and its undo/redo unchanged. Before the fix, undo/redo of `Deleted`
/// re-derived `detached` from current liveness alone
/// (`Document::reevaluate_liveness`), which cannot tell "this node's own
/// liveness caused the detach" apart from "something else did" — undoing
/// the delete made the node live again and silently cleared the flag,
/// re-presenting a stale, incoherent `RadialDimension` as valid AND
/// disabling `reanchor_touched`'s `detached` guard that was supposed to
/// keep protecting it (the compounding half of the finding).
#[test]
fn undo_of_delete_does_not_rederive_a_detach_caused_by_an_earlier_transform() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let curve0 = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: xy_plane(),
    };
    let id = doc
        .add_radial_dimension(
            point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.5, 0.0)),
            RadialKind::Radius,
            curve0,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .unwrap();

    // Detach it via a non-similarity scale — a cause entirely unrelated to
    // the delete that follows.
    doc.transform_object(obj, &Transform::scale(Vec3::new(2.0, 1.0, 1.0)))
        .expect("scale");
    assert_eq!(doc.annotation_detached(id), Some(true));

    // Delete the (already-detached) anchored object.
    doc.delete_node(NodeId::Object(obj)).expect("delete");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "still detached post-delete"
    );

    // Undo the delete: the node comes back live, but the detach predates
    // the delete and has nothing to do with it — undo must not silently
    // re-attach it just because its node is live again.
    doc.undo().expect("undo delete");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "undo of delete must not re-derive (and clear) a detach it didn't cause"
    );

    // The compounding half: with the node live again but the annotation
    // STILL detached, `reanchor_touched`'s guard must keep skipping it —
    // a further transform on the resurrected node must not silently touch
    // the stale curve.
    let curve_before = match doc.annotation(id).unwrap() {
        Annotation::RadialDimension { curve, .. } => *curve,
        other => panic!("expected RadialDimension, got {other:?}"),
    };
    doc.transform_object(obj, &Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .expect("translate the resurrected object");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "a detached annotation stays detached across a later unrelated transform"
    );
    match doc.annotation(id).unwrap() {
        Annotation::RadialDimension { curve, .. } => {
            assert_eq!(
                *curve, curve_before,
                "the stale curve is never silently touched"
            )
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }
    doc.undo().expect("undo the translate");

    // Redo the delete: still detached, verbatim.
    doc.redo().expect("redo delete");
    assert_eq!(doc.annotation_detached(id), Some(true));

    // Unwind past the delete back to before the scale: the TRUE underlying
    // cause reverses exactly, proving the mechanism still works end to end
    // (this isn't just "detached never changes").
    doc.undo().expect("undo delete again");
    assert_eq!(doc.annotation_detached(id), Some(true));
    doc.undo().expect("undo the original scale");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "undoing the transform that actually caused the detach clears it exactly"
    );
}

/// `RadialDimension`'s non-similarity detach freezes the WHOLE record
/// coherently — `anchor.point` and `leader_dir`, not just `curve` — so the
/// leader never ends up pointing away from the stale circle at a
/// brand-new, unrelated position. This is a designed-behavior correction:
/// before the fix, `anchor.point`/`leader_dir` were carried through `t`
/// while `curve` was left frozen, an internally-inconsistent record no
/// existing spec happened to assert against directly (the pre-existing
/// `transform_object_non_similarity_scale_detaches_radial_dimension_and_undo_reattaches`
/// spec only checked `curve.radius`, so it still passes unchanged).
#[test]
fn radial_dimension_non_similarity_detach_freezes_the_whole_record_coherently() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let curve0 = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: xy_plane(),
    };
    let anchor0 = Point3::new(1.0, 0.5, 0.0);
    let leader0 = Vec3::new(1.0, 0.0, 0.0);
    let id = doc
        .add_radial_dimension(
            point_anchor(Some(NodeId::Object(obj)), anchor0),
            RadialKind::Radius,
            curve0,
            leader0,
            None,
        )
        .unwrap();

    doc.transform_object(obj, &Transform::scale(Vec3::new(2.0, 1.0, 1.0)))
        .expect("non-similarity scale");
    assert_eq!(doc.annotation_detached(id), Some(true));
    match doc.annotation(id).unwrap() {
        Annotation::RadialDimension {
            anchor,
            curve,
            leader_dir,
            ..
        } => {
            assert_eq!(
                anchor.point, anchor0,
                "anchor stays at its pre-transform point"
            );
            assert_eq!(
                *leader_dir, leader0,
                "leader direction stays pre-transform too"
            );
            assert_eq!(*curve, curve0, "the captured curve is untouched");
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }
}

/// `LinearDimension`'s rigid-assembly case: BOTH anchors ride the same
/// touched transform under one `t` (here, two objects grouped together and
/// the group moved) — the whole record carries through `t` exactly, same
/// as carrying it through a single-object bake.
///
/// This alone does not discriminate the rigid both-anchor branch from the
/// pre-fix code (01e852e), which unconditionally carried `offset`/`plane`
/// through `t` whenever EITHER anchor was touched — for the both-touched
/// case that unconditional carry and the current "both touched -> carry
/// verbatim" branch compute the identical result, so this scenario alone
/// passes on both revisions. To prove the both-anchor branch (not a
/// collapsed one-anchor path) is actually what ran, a THIRD, uninvolved
/// sibling anchor configuration rides the SAME `t` in the same step: `a2`
/// on `obj_a` (touched), `b2` free-floating (never touched) — the
/// one-anchor case, which 01e852e's unconditional carry gets wrong (it
/// would still apply `t.apply_vector` and the plane map (then named
/// `apply_plane`) to the OLD `offset2`/`plane2` even though only one
/// endpoint moved, producing a placement no longer perpendicular to the
/// new, partially-moved baseline).
#[test]
fn linear_dimension_rigid_both_anchor_case_is_exact() {
    let mut doc = Document::new();
    let obj_a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let obj_b = extrude_box(&mut doc, 5.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(obj_a), NodeId::Object(obj_b)])
        .expect("group both");

    let a0 = Point3::new(0.0, 0.0, 0.0);
    let b0 = Point3::new(5.0, 0.0, 0.0);
    let offset0 = Vec3::new(0.0, 0.0, 0.5);
    let plane0 = xy_plane();
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj_a)), a0),
            point_anchor(Some(NodeId::Object(obj_b)), b0),
            offset0,
            plane0,
            None,
        )
        .unwrap();

    // A sibling ONE-anchor dimension in the same group, riding the SAME
    // `t`: only `a2`'s node (`obj_a`) is touched; `b2` is free-floating.
    // This is the discriminator (see the doc comment above).
    let a2_0 = Point3::new(0.5, 0.5, 0.0);
    let b2_0 = Point3::new(9.0, 9.0, 9.0);
    let offset2_0 = Vec3::new(0.3, -0.2, 0.7);
    let id2 = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj_a)), a2_0),
            point_anchor(None, b2_0),
            offset2_0,
            plane0,
            None,
        )
        .unwrap();

    let t = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.3)
        .unwrap()
        .then(&Transform::translation(Vec3::new(1.0, 2.0, 3.0)));
    doc.transform_group(group, &t)
        .expect("move the whole assembly");

    let expected_a = t.apply_point(a0);
    let expected_b = t.apply_point(b0);
    let expected_offset = t.apply_vector(offset0);
    let expected_plane = t.apply_plane_keeping_side(&plane0).unwrap();
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            ..
        } => {
            assert_eq!(a.point, expected_a, "a carries through t exactly");
            assert_eq!(b.point, expected_b, "b carries through t exactly");
            assert_eq!(*offset, expected_offset, "offset carries through t exactly");
            assert_eq!(*plane, expected_plane, "plane carries through t exactly");
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));

    // The sibling one-anchor case must NOT take the both-anchor "carry
    // verbatim" path: `b2` (never touched) stays exactly put, and the
    // re-derived offset/plane must differ from what 01e852e's
    // unconditional carry would have written (`t.apply_vector(offset2_0)`)
    // — proof the both-anchor branch above ran because it took the SAME
    // `t`, not because the two branches happen to agree.
    match doc.annotation(id2).unwrap() {
        Annotation::LinearDimension { a, b, offset, .. } => {
            assert_eq!(a.point, t.apply_point(a2_0), "a2 carries through t exactly");
            assert_eq!(b.point, b2_0, "b2, never touched, stays exactly put");
            let unconditional_carry = t.apply_vector(offset2_0);
            assert_ne!(
                *offset, unconditional_carry,
                "must not silently reuse 01e852e's unconditional carry, which \
                 ignores that b2 never moved"
            );
            let dir = (b.point - a.point).normalized().unwrap();
            assert!(
                offset.dot(dir).abs() < 1e-9,
                "the re-derived offset stays perpendicular to the NEW baseline"
            );
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id2), Some(false));
}

/// `LinearDimension`'s one-anchor case, rotation sub-case: only `a`'s node
/// is touched, by a rotation about `a`'s OWN point — both endpoints stay
/// numerically unchanged, so `offset`/`plane` must stay unchanged too
/// (not silently rotated, the bug this finding fixes).
#[test]
fn linear_dimension_one_anchor_rotation_about_its_own_point_leaves_offset_and_plane_unchanged() {
    let mut doc = Document::new();
    // A vertex at the world origin so "rotate about a's own point" is just
    // a plain rotation (which already fixes the origin exactly).
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let b0 = Point3::new(1.0, 0.0, 0.0); // free-floating: never touched
    let offset0 = Vec3::new(0.0, 1.0, 0.0); // already exactly perpendicular to b0-a0
    let plane0 = xy_plane();
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), a0),
            point_anchor(None, b0),
            offset0,
            plane0,
            None,
        )
        .unwrap();

    let t = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap();
    doc.transform_object(obj, &t)
        .expect("rotate about the origin");

    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            ..
        } => {
            assert_eq!(
                a.point, a0,
                "a's own point is numerically unchanged by a rotation about it"
            );
            assert_eq!(b.point, b0, "b was never touched");
            assert_eq!(
                *offset, offset0,
                "both endpoints unchanged -> the placement offset must not silently rotate"
            );
            assert_eq!(*plane, plane0, "nor the plane");
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));
}

/// `LinearDimension`'s one-anchor case, translation sub-case: only `a`
/// moves, changing the a-b direction — `offset`/`plane` re-derive sanely
/// (offset stays perpendicular to the NEW baseline; the plane still
/// contains both endpoints), rather than either freezing wrongly or
/// carrying the OLD offset/plane through `t` (which would no longer even
/// be perpendicular to the new baseline).
#[test]
fn linear_dimension_one_anchor_translation_rederives_sanely() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let b0 = Point3::new(1.0, 0.0, 0.0);
    let offset0 = Vec3::new(0.0, 1.0, 0.0);
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), a0),
            point_anchor(None, b0),
            offset0,
            xy_plane(),
            None,
        )
        .unwrap();

    // A generic (non-axis-aligned) translation of `a`'s object, so the new
    // baseline direction is neither the old one nor trivially still
    // orthogonal to `offset0` by coincidence.
    let delta = Vec3::new(0.3, 0.4, 0.0);
    doc.transform_object(obj, &Transform::translation(delta))
        .expect("translate a's object");

    let expected_a = a0 + delta;
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            ..
        } => {
            assert_eq!(a.point, expected_a, "a follows the translation exactly");
            assert_eq!(b.point, b0, "b, never touched, stays exactly put");
            let dir = (b.point - a.point).normalized().unwrap();
            assert!(
                offset.dot(dir).abs() < 1e-9,
                "the re-derived offset stays perpendicular to the NEW baseline: {offset:?} . {dir:?}"
            );
            assert!(
                plane.signed_distance(a.point).abs() < 1e-9,
                "the re-derived plane still contains a"
            );
            assert!(
                plane.signed_distance(b.point).abs() < 1e-9,
                "the re-derived plane still contains b"
            );
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));
}

/// `LinearDimension`'s one-anchor case, degenerate sub-case: the touched
/// anchor moves exactly onto the untouched one, so no a-b direction
/// survives to re-derive a placement from. Rather than write a
/// zero-direction placement (garbage), the whole record freezes at its
/// pre-transform values and the annotation flags `detached`.
#[test]
fn linear_dimension_one_anchor_degenerate_rederivation_detaches_instead_of_writing_garbage() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let b0 = Point3::new(5.0, 0.0, 0.0);
    let offset0 = Vec3::new(0.0, 1.0, 0.0);
    let plane0 = xy_plane();
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), a0),
            point_anchor(None, b0),
            offset0,
            plane0,
            None,
        )
        .unwrap();

    // Move `a`'s object exactly onto `b`'s point.
    doc.transform_object(obj, &Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .expect("move a onto b");

    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "coincident endpoints -> no direction to re-derive from -> detached"
    );
    match doc.annotation(id).unwrap() {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            ..
        } => {
            assert_eq!(
                a.point, a0,
                "frozen at the pre-transform value, not the coincident one"
            );
            assert_eq!(b.point, b0);
            assert_eq!(*offset, offset0, "no garbage placement is ever written");
            assert_eq!(*plane, plane0);
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
}

/// A `transform_group` bake must reanchor an annotation anchored to the
/// GROUP NODE ITSELF, not only to a member object underneath it — the
/// group holds no vertex geometry of its own, but every leaf bakes by the
/// SAME `t`, so a group-anchored annotation must follow exactly like an
/// object-anchored one.
#[test]
fn transform_group_reanchors_annotation_anchored_to_the_group_node_itself() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(obj)]).expect("group");
    let a0 = Point3::new(2.0, 3.0, 0.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Group(group)), a0),
            Vec3::ZERO,
            "grp".to_string(),
        )
        .unwrap();

    let t = Transform::translation(Vec3::new(5.0, 0.0, 0.0));
    doc.transform_group(group, &t).expect("move group");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => {
            assert_eq!(anchor.point, Point3::new(7.0, 3.0, 0.0));
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.undo().expect("undo group move");
    match doc.annotation(id).unwrap() {
        Annotation::LeaderText { anchor, .. } => assert_eq!(anchor.point, a0),
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

/// Deleting a group detaches an annotation anchored to the group node
/// (already held via `delete_node`'s whole-subtree liveness pass, which
/// includes `node` itself — pinned explicitly per the finding).
#[test]
fn delete_node_detaches_annotation_anchored_to_a_group_node() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(obj)]).expect("group");
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Group(group)), Point3::new(1.0, 1.0, 1.0)),
            Vec3::ZERO,
            "grp".to_string(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.delete_node(NodeId::Group(group)).expect("delete group");
    assert_eq!(doc.annotation_detached(id), Some(true));

    doc.undo().expect("undo delete");
    assert_eq!(doc.annotation_detached(id), Some(false));
}

/// Discriminates `delete_node_detaches_annotation_anchored_to_a_group_node`
/// from a naive liveness recompute at undo time (that test alone passes
/// even on a from-scratch re-derivation, since the group is dead both
/// before AND after the delete in that scenario — nothing distinguishes
/// verbatim replay from re-deriving). Mirrors
/// `undo_of_delete_does_not_rederive_a_detach_caused_by_an_earlier_transform`'s
/// OBJECT-anchor trap for a GROUP anchor: a radial dimension anchored to
/// the group node is detached by an EARLIER, unrelated non-similarity
/// transform; deleting the (already-detached) group and undoing it brings
/// the group back live, but the detach predates the delete and has nothing
/// to do with it — a re-derive-at-undo-time implementation would see the
/// group live again and wrongly clear `detached`, while verbatim replay
/// restores the pre-undo snapshot (still detached) exactly.
#[test]
fn delete_node_undo_does_not_rederive_a_group_anchored_detach_caused_by_an_earlier_transform() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(obj)]).expect("group");
    let curve0 = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: xy_plane(),
    };
    let id = doc
        .add_radial_dimension(
            point_anchor(Some(NodeId::Group(group)), Point3::new(1.0, 0.5, 0.0)),
            RadialKind::Radius,
            curve0,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .unwrap();

    // Detach it via a non-similarity scale of the GROUP — a cause entirely
    // unrelated to the delete that follows.
    doc.transform_group(group, &Transform::scale(Vec3::new(2.0, 1.0, 1.0)))
        .expect("non-similarity scale of the group");
    assert_eq!(doc.annotation_detached(id), Some(true));

    // Delete the (already-detached) group node.
    doc.delete_node(NodeId::Group(group)).expect("delete group");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "still detached post-delete"
    );

    // Undo the delete: the group comes back live, but the detach predates
    // the delete and has nothing to do with it — undo must not silently
    // re-attach it just because its node is live again.
    doc.undo().expect("undo delete");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "undo of delete must not re-derive (and clear) a detach it didn't cause"
    );
}

/// A `boolean` combine detaches an annotation anchored to a CONSUMED
/// operand at the moment of consumption (not silently left `false`), and
/// undo/redo restore the recorded snapshot verbatim.
#[test]
fn boolean_detaches_annotation_anchored_to_a_consumed_operand() {
    let mut doc = Document::new();
    let a_obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b_obj = extrude_box(&mut doc, 0.5, 0.5, 1.0, 1.0, 0.0, 1.0);
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(a_obj)), Point3::new(0.25, 0.25, 0.5)),
            Vec3::ZERO,
            "n".to_string(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.boolean(BooleanOp::Union, a_obj, b_obj)
        .expect("union consumes both operands");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "consumption detaches visibly at op time, not silently"
    );

    doc.undo().expect("undo boolean");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "undo restores exactly"
    );

    doc.redo().expect("redo boolean");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "redo re-applies exactly"
    );
}

/// `ungroup` is a missed consumption-family member without this fix: it
/// hides the dissolved `GroupId` (a tombstone) but, unlike `delete_node`,
/// never ran the recorded liveness pass over the group node itself — an
/// annotation anchored to the GROUP stayed live-looking in-session forever
/// (only `Document::save`'s backstop caught it). Members are only
/// reparented, never hidden, so an annotation anchored to a MEMBER is
/// unaffected. Undo/redo restore the recorded snapshot verbatim.
#[test]
fn ungroup_detaches_annotation_anchored_to_the_group_node() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc.group_nodes(&[NodeId::Object(obj)]).expect("group");
    let group_id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Group(group)), Point3::new(1.0, 1.0, 1.0)),
            Vec3::ZERO,
            "grp".to_string(),
        )
        .unwrap();
    let member_id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(obj)), Point3::new(0.5, 0.5, 0.5)),
            Vec3::ZERO,
            "member".to_string(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(group_id), Some(false));
    assert_eq!(doc.annotation_detached(member_id), Some(false));

    doc.ungroup(group).expect("ungroup");
    assert_eq!(
        doc.annotation_detached(group_id),
        Some(true),
        "the dissolved group node is gone -> detached at op time, not just \
         once saved"
    );
    assert_eq!(
        doc.annotation_detached(member_id),
        Some(false),
        "the member is reparented, not hidden -> stays attached"
    );

    doc.undo().expect("undo ungroup");
    assert_eq!(
        doc.annotation_detached(group_id),
        Some(false),
        "undo re-forms the group -> re-attached exactly"
    );

    doc.redo().expect("redo ungroup");
    assert_eq!(
        doc.annotation_detached(group_id),
        Some(true),
        "redo re-applies exactly"
    );
}

/// `make_component` folding a plain OBJECT into a definition detaches an
/// annotation anchored to that object at op time — the object stops being
/// a world node (`ObjectOwner::Definition`) the instant it folds, same
/// treatment as `delete_node`/`boolean`'s consumed operand. This is a plain
/// detach, not a remap onto the new instance (future work, noted on
/// `Document::make_component`'s doc comment): a LATER `transform_instance`
/// on the folded instance must NOT silently drag the frozen annotation
/// along, because its anchor still keys the ORIGINAL object node, which is
/// never in `transform_instance`'s touched set
/// (`[NodeId::Instance(instance)]`) — before this fix, the annotation
/// stayed un-detached and simply stopped tracking anything, silently wrong
/// for the rest of the session. The undo chain (fold, then move) restores
/// exactly.
#[test]
fn make_component_detaches_annotation_anchored_to_the_folded_object_and_freezes_it_through_a_later_instance_move()
 {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let a0 = Point3::new(0.0, 0.0, 0.0);
    let b0 = Point3::new(1.0, 0.0, 0.0);
    let id = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), a0),
            point_anchor(None, b0),
            Vec3::new(0.0, -0.5, 0.0),
            xy_plane(),
            None,
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    let (_component, instance, _) = doc
        .make_component(&[NodeId::Object(obj)])
        .expect("fold the object into a definition");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "the folded object is no longer a world node -> detached at op time"
    );
    let frozen = doc.annotation(id).unwrap().clone();

    // Moving the instance afterward must NOT touch this annotation: its
    // anchor still keys the ORIGINAL object node, never the instance, and a
    // detached record is never silently healed or dragged by an unrelated
    // transform (`Document::reanchor_touched`'s doc comment).
    doc.transform_instance(instance, &Transform::translation(Vec3::new(5.0, 5.0, 5.0)))
        .expect("move the instance");
    assert_eq!(
        doc.annotation(id).unwrap(),
        &frozen,
        "frozen and detached, not dragged by the instance's later move"
    );
    assert_eq!(doc.annotation_detached(id), Some(true));

    doc.undo().expect("undo instance move");
    assert_eq!(doc.annotation(id).unwrap(), &frozen);
    assert_eq!(doc.annotation_detached(id), Some(true));

    doc.undo().expect("undo make_component");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "undo dissolves the fold -> re-attached exactly"
    );

    doc.redo().expect("redo make_component");
    assert_eq!(doc.annotation_detached(id), Some(true));

    doc.redo().expect("redo instance move");
    assert_eq!(doc.annotation(id).unwrap(), &frozen);
    assert_eq!(doc.annotation_detached(id), Some(true));
}

/// Mirrors the fold-family fix for `explode_instance`: an annotation
/// anchored to the INSTANCE NODE detaches the moment the instance is hidden
/// (baked into independent world objects), not silently left `false` until
/// the save-time backstop. Undo/redo restore the recorded snapshot
/// verbatim.
#[test]
fn explode_instance_detaches_annotation_anchored_to_the_instance_node() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (_component, instance, _) = doc
        .make_component(&[NodeId::Object(obj)])
        .expect("make component");
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Instance(instance)), Point3::new(0.0, 0.0, 0.0)),
            Vec3::ZERO,
            "i".to_string(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.explode_instance(instance).expect("explode");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "the instance is hidden -> detached at op time"
    );

    doc.undo().expect("undo explode");
    assert_eq!(
        doc.annotation_detached(id),
        Some(false),
        "undo unhides the instance -> re-attached exactly"
    );

    doc.redo().expect("redo explode");
    assert_eq!(doc.annotation_detached(id), Some(true));
}

/// `make_component` folding a GROUP into a definition re-owns it into the
/// definition's subtree (v15 nested members) — it stops being a live WORLD
/// node, so the group-anchored annotation detaches immediately, at op
/// time, exactly like the delete/boolean family (the fold runs the same
/// recorded liveness pass).
///
/// Across a save/load round trip the anchor NODE persists: a
/// definition-owned group is serialized at v15 (its `owner` field names
/// the definition), exactly like a folded member object always has been —
/// what round-trips is the detached FLAG, never a healthy-looking live
/// anchor.
#[test]
fn make_component_group_fold_detaches_immediately_and_survives_save() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (group, _) = doc
        .group_nodes(&[NodeId::Object(obj)])
        .expect("wrap the object in a group");
    let id = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Group(group)), Point3::new(0.5, 0.5, 0.5)),
            Vec3::ZERO,
            "orphan".to_string(),
        )
        .unwrap();
    assert_eq!(doc.annotation_detached(id), Some(false));

    doc.make_component(&[NodeId::Group(group)])
        .expect("fold the group into a fresh component definition");
    assert_eq!(
        doc.annotation_detached(id),
        Some(true),
        "the fold family fix: make_component now runs the recorded liveness \
         pass over its consumed groups, so this detaches at op time, not \
         only once saved"
    );

    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("loads");
    let loaded_id = *loaded
        .annotation_ids()
        .first()
        .expect("the annotation itself still persists");
    assert_eq!(
        loaded.annotation_detached(loaded_id),
        Some(true),
        "a dead anchor never round-trips as a healthy free anchor"
    );
    match loaded.annotation(loaded_id).unwrap() {
        Annotation::LeaderText { anchor, .. } => {
            assert!(
                anchor.node.is_some(),
                "the definition-owned group IS serialized at v15, so the \
                 anchor node persists — with the detached flag, exactly like \
                 a folded member object's anchor always has"
            )
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }
}

/// A manifest declaring an OLDER version than 13 must never carry
/// `annotations` — presence is version-gated, not merely field-optional
/// (the established `MANIFEST_CLAIMS_RETIRED_VERSION`-style precedent,
/// mirrored for a field introduced too early instead of retired too late).
/// Red-checks with a smuggled-field fixture: a hand-built v12 manifest
/// carrying a (structurally valid) `annotations` entry must be refused
/// typed, never silently loaded.
#[test]
fn load_rejects_a_smuggled_annotations_field_on_a_pre_v13_manifest() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.add_leader_text(
        point_anchor(Some(NodeId::Object(obj)), Point3::new(0.5, 0.5, 0.5)),
        Vec3::ZERO,
        "smuggled".to_string(),
    )
    .unwrap();

    let bytes = doc.save();
    let tampered = downgrade_manifest_version_keeping_annotations(&bytes, 12);
    match Document::load(&tampered) {
        Err(kernel::LoadError::MalformedManifest { .. }) => {}
        other => panic!(
            "expected a typed MalformedManifest refusal for a v12 manifest \
             smuggling annotations, got {other:?}"
        ),
    }
}

/// Rewrites a saved `.hew` zip's `manifest.json` to declare
/// `format_version: to_version`, leaving every other field (including a
/// non-empty `annotations` array, if present) untouched — the "hand-edited
/// or non-conforming file" fixture
/// `load_rejects_a_smuggled_annotations_field_on_a_pre_v13_manifest` needs
/// to red-check the version gate against a REAL zip container, not a
/// synthetic one. Mirrors the manifest-patching helpers already used
/// elsewhere in this file for the same reason (e.g. the v2-tags-stripped
/// fixture).
fn downgrade_manifest_version_keeping_annotations(bytes: &[u8], to_version: u32) -> Vec<u8> {
    use std::io::{Cursor, Read as _, Write as _};

    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();

    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    manifest["format_version"] = serde_json::json!(to_version);
    assert!(
        manifest["annotations"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "fixture sanity: the source document must actually carry an annotation"
    );
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    new_zip.finish().unwrap().into_inner()
}

// ------------------------------------------------------------ reparent

/// `reparent_nodes` is the Outliner's "drag into a group": pure tree
/// bookkeeping, one undo entry, member order restored verbatim on undo.
#[test]
fn reparent_moves_nodes_into_and_out_of_groups_as_one_undo_step() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");
    let before = doc.save();
    let depth = doc.undo_depth();

    // Into the group: appended after the existing members.
    doc.reparent_nodes(&[NodeId::Object(c)], Some(g))
        .expect("move c into g");
    assert_eq!(doc.undo_depth(), depth + 1, "one entry");
    assert_eq!(doc.node_parent(NodeId::Object(c)), Some(g));
    assert_eq!(
        doc.group_members(g).unwrap(),
        vec![NodeId::Object(a), NodeId::Object(b), NodeId::Object(c)]
    );
    assert_eq!(top_set(&doc), HashSet::from([NodeId::Group(g)]));
    // Geometry untouched: the object's vertices are exactly where they were.
    assert_eq!(doc.object(c).unwrap().vertices().len(), 8);

    doc.undo().expect("undo");
    assert_eq!(doc.save(), before, "undo restores the tree byte-exactly");
    doc.redo().expect("redo");
    assert_eq!(doc.node_parent(NodeId::Object(c)), Some(g));

    // Out of the group, back to the top level; the group keeps its order.
    doc.reparent_nodes(&[NodeId::Object(a)], None)
        .expect("move a out");
    assert_eq!(doc.node_parent(NodeId::Object(a)), None);
    assert_eq!(
        doc.group_members(g).unwrap(),
        vec![NodeId::Object(b), NodeId::Object(c)]
    );
    doc.undo().expect("undo out");
    assert_eq!(
        doc.group_members(g).unwrap(),
        vec![NodeId::Object(a), NodeId::Object(b), NodeId::Object(c)],
        "member order comes back verbatim"
    );
}

#[test]
fn reparent_batches_several_nodes_into_one_labeled_entry_and_skips_no_ops() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let c = extrude_box(&mut doc, 4.0, 0.0, 5.0, 1.0, 0.0, 1.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).expect("group");
    doc.set_node_name(NodeId::Group(g), Some("Walls".to_string()))
        .expect("name");
    let depth = doc.undo_depth();
    // `a` is already in `g`: skipped, not an error, not an entry.
    doc.reparent_nodes(&[NodeId::Object(a)], Some(g))
        .expect("no-op");
    assert_eq!(doc.undo_depth(), depth);
    doc.reparent_nodes(
        &[NodeId::Object(a), NodeId::Object(b), NodeId::Object(c)],
        Some(g),
    )
    .expect("batch");
    assert_eq!(doc.undo_depth(), depth + 1);
    assert_eq!(
        doc.peek_undo_meta().map(|m| m.label.as_str()),
        Some("Move 2 items into 'Walls'")
    );
    assert_eq!(doc.group_members(g).unwrap().len(), 3);
    doc.undo().expect("undo batch");
    assert_eq!(doc.group_members(g).unwrap(), vec![NodeId::Object(a)]);
}

#[test]
fn reparent_refuses_cycles_stale_nodes_and_open_sessions() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 2.0, 0.0, 3.0, 1.0, 0.0, 1.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(a)]).expect("inner");
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(b)])
        .expect("outer");
    // A group into its own descendant.
    assert!(matches!(
        doc.reparent_nodes(&[NodeId::Group(outer)], Some(inner)),
        Err(DocumentError::GroupCycle)
    ));
    // A group into itself.
    assert!(matches!(
        doc.reparent_nodes(&[NodeId::Group(inner)], Some(inner)),
        Err(DocumentError::GroupCycle)
    ));
    // A stale node.
    doc.delete_node(NodeId::Object(b)).expect("delete b");
    assert!(matches!(
        doc.reparent_nodes(&[NodeId::Object(b)], Some(inner)),
        Err(DocumentError::UnknownObject)
    ));
    doc.undo().expect("undo delete");
    // During a group edit the tree is surfaced: refused.
    doc.open_group_session(outer).expect("open");
    assert!(matches!(
        doc.reparent_nodes(&[NodeId::Object(b)], Some(inner)),
        Err(DocumentError::ExplodeSessionScope)
    ));
    doc.close_group_session().expect("close");
    // Nested move is fine once closed: b from outer into inner.
    doc.reparent_nodes(&[NodeId::Object(b)], Some(inner))
        .expect("nest deeper");
    assert_eq!(doc.node_parent(NodeId::Object(b)), Some(inner));
    assert_eq!(
        doc.group_members(outer).unwrap(),
        vec![NodeId::Group(inner)]
    );
    let loaded = Document::load(&doc.save()).expect("round trip");
    let outer_loaded = loaded
        .group_ids()
        .into_iter()
        .find(|&g| loaded.node_parent(NodeId::Group(g)).is_none())
        .expect("the outer group survives the round trip");
    let inner_loaded = loaded
        .group_members(outer_loaded)
        .expect("outer members")
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(g) => Some(g),
            _ => None,
        })
        .expect("inner group nested under outer");
    assert_eq!(
        loaded
            .group_members(inner_loaded)
            .expect("inner members")
            .len(),
        2,
        "both objects sit in the inner group after the round trip"
    );
}

// ----------------------------------------- facets of one curved wall merge
//
// A closed around-face Follow Me whose profile plane crosses a facet
// mid-run builds that facet as two halves per band, each claiming the swept
// cylinder from its own station's axis point. They are one wall. The
// fixtures are a 24-sided bolt head with a quarter-arc profile at its top
// rim, before the cut, and the cut as saved with the six halves left apart.

fn wall_merge_fixture(name: &str) -> Document {
    let path = manifest_dir().join(format!("tests/fixtures/{name}"));
    let bytes = std::fs::read(path).expect("read fixture");
    Document::load(&bytes).expect("load fixture")
}

/// Two coplanar faces across an edge that claim one wall.
struct WallPair {
    edge: kernel::EdgeId,
    /// The face on the edge's own half-edge side first.
    faces: (FaceId, FaceId),
    claims: (kernel::SurfaceRef, kernel::SurfaceRef),
}

/// Every pair of faces across an edge with one plane (within the kernel's
/// coplanarity tolerances) whose claims are both present and
/// `same_surface`.
fn same_wall_pairs(obj: &Object) -> Vec<WallPair> {
    let face_of = |h: kernel::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    obj.edges()
        .iter()
        .filter_map(|(edge, e)| {
            let faces = (face_of(e.half_edge), face_of(e.twin_half_edge?));
            let (a, b) = (&obj.faces()[faces.0], &obj.faces()[faces.1]);
            if faces.0 == faces.1
                || (a.plane.normal() - b.plane.normal()).length() >= kernel::tol::NORMAL_DIRECTION
            {
                return None;
            }
            let sample = obj.loop_positions(b.outer_loop).next()?;
            let claims = (a.surface?, b.surface?);
            (a.plane.signed_distance(sample).abs() <= kernel::tol::PLANE_DIST
                && claims.0.same_surface(&claims.1))
            .then_some(WallPair {
                edge,
                faces,
                claims,
            })
        })
        .collect()
}

/// A point strictly inside a convex face: the mean of its outer ring.
fn ring_mean(obj: &Object, face: FaceId) -> Point3 {
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
    let mut sum = Vec3::new(0.0, 0.0, 0.0);
    for p in &ring {
        sum = sum + (*p - Point3::ORIGIN);
    }
    Point3::ORIGIN + sum * (1.0 / ring.len() as f64)
}

/// The face count and the counts of hard, tangent and soft (seam) edges, as
/// `edge_smoothness` reads them.
#[derive(Debug, Default, PartialEq)]
struct SmoothCensus {
    faces: usize,
    hard: usize,
    tangent: usize,
    soft: usize,
}

fn smooth_census(obj: &Object) -> SmoothCensus {
    let mut census = SmoothCensus {
        faces: obj.faces().len(),
        ..SmoothCensus::default()
    };
    for edge in obj.edges().keys() {
        match obj.edge_smoothness(edge) {
            kernel::EdgeSmoothness::Hard => census.hard += 1,
            kernel::EdgeSmoothness::Tangent => census.tangent += 1,
            kernel::EdgeSmoothness::Seam => census.soft += 1,
        }
    }
    census
}

/// The start fixture with the subtractive Follow Me around the head's top
/// face made.
fn wall_merge_cut() -> (Document, ObjectId) {
    let mut doc = wall_merge_fixture("wall-merge-start.hew");
    let head = doc.visible_object_ids()[0];
    let sketch = doc.sketch_ids()[0];
    let region = only_region(&doc, sketch);
    // The head's top: the unclaimed face looking up.
    let top = doc
        .object(head)
        .expect("head")
        .faces()
        .iter()
        .find(|(_, f)| f.surface.is_none() && f.plane.normal().z > 0.99)
        .map(|(id, _)| id)
        .expect("a top face");
    let (cut, _) = doc
        .follow_me_merged_with(
            sketch,
            region,
            &kernel::FollowMePath::FaceLoop {
                object: head,
                face: top,
            },
            None,
            kernel::SweepOptions::default(),
        )
        .expect("the subtractive follow me");
    (doc, cut)
}

/// The cut as saved with its six same-wall pairs left apart, checked to be
/// that: the claims of every pair differ bit for bit.
fn wall_merge_split_cut() -> (Document, ObjectId) {
    let doc = wall_merge_fixture("wall-merge-after-cut-1.4.0.hew");
    let id = doc.visible_object_ids()[0];
    let obj = doc.object(id).expect("object");
    assert_eq!(obj.faces().len(), 176);
    let pairs = same_wall_pairs(obj);
    assert_eq!(pairs.len(), 6, "the six split facets");
    for pair in &pairs {
        assert_ne!(pair.claims.0, pair.claims.1);
    }
    (doc, id)
}

#[test]
fn an_around_face_follow_me_leaves_no_split_same_wall_facet() {
    let (split_doc, split_id) = wall_merge_split_cut();
    let split = split_doc.object(split_id).expect("object");

    let (doc, cut) = wall_merge_cut();
    let obj = doc.object(cut).expect("cut result");
    obj.validate().unwrap();
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    assert_eq!(
        same_wall_pairs(obj).len(),
        0,
        "no same-wall coplanar pair survives the cut"
    );
    for pair in same_wall_pairs(split) {
        let holding = |half: FaceId| -> FaceId {
            let p = ring_mean(split, half);
            let found: Vec<FaceId> = obj
                .faces()
                .keys()
                .filter(|&f| obj.face_contains_point(f, p))
                .collect();
            assert_eq!(found.len(), 1, "one face holds {p:?}");
            found[0]
        };
        let whole = holding(pair.faces.0);
        assert_eq!(whole, holding(pair.faces.1), "both halves are one face");
        assert!(
            obj.faces()[whole]
                .surface
                .is_some_and(|s| s.same_surface(&pair.claims.0)),
            "the whole facet claims the halves' wall"
        );
    }
    assert_eq!(
        obj.faces().len(),
        170,
        "176 faces less the six pairs (the pair scan is clean: report this count)"
    );
}

/// Two 24-segment cylinders of radius 10 mm on one axis, the first from
/// z = 0 to 20 mm, the second from z = 10 to 30 mm, extruded upward from its
/// foot or downward from its head (drawn on a plane that faces down, so its
/// wall's axis points down too), unioned.
fn assert_stacked_cylinders_union_to_whole_walls(upper_downward: bool) {
    const N: usize = 24;
    let mut doc = Document::new();
    let mut cylinder = |z: f64, downward: bool| -> ObjectId {
        let mut corners = [
            Point3::new(0.0, 0.0, z),
            Point3::new(1.0, 0.0, z),
            Point3::new(0.0, 1.0, z),
        ];
        if downward {
            corners.reverse();
        }
        let plane = Plane::from_polygon(&corners).unwrap();
        let sketch = doc.add_sketch(plane);
        let sk = doc.sketch_mut(sketch).unwrap();
        sk.begin_curve_with(kernel::CurveGeom {
            center: Point3::new(0.0, 0.0, z),
            radius: 0.01,
        })
        .unwrap();
        let at = |k: usize| {
            let a = 0.1 + std::f64::consts::TAU * (k % N) as f64 / N as f64;
            Point3::new(0.01 * trig::cos(a), 0.01 * trig::sin(a), z)
        };
        for k in 0..N {
            sk.add_segment(at(k), at(k + 1)).unwrap();
        }
        sk.end_curve();
        let region = only_region(&doc, sketch);
        doc.extrude_region(sketch, region, 0.02).unwrap().0
    };
    let lower = cylinder(0.0, false);
    let upper = if upper_downward {
        cylinder(0.03, true)
    } else {
        cylinder(0.01, false)
    };
    let wall_claim = |id: ObjectId| {
        doc.object(id)
            .unwrap()
            .faces()
            .values()
            .find_map(|f| f.surface)
            .expect("an attributed wall")
    };
    let (a, b) = (wall_claim(lower), wall_claim(upper));
    assert_ne!(a, b, "the operands' claims differ bit for bit");
    assert!(a.same_surface(&b), "and are one wall");
    if upper_downward {
        let (
            kernel::SurfaceRef::Cylinder { axis: up, .. },
            kernel::SurfaceRef::Cylinder { axis: down, .. },
        ) = (a, b)
        else {
            panic!("cylinder walls")
        };
        assert!(up.dot(down) < 0.0, "antiparallel axes: {up:?} {down:?}");
    }

    let (union, _) = doc.boolean(BooleanOp::Union, lower, upper).unwrap();
    let obj = doc.object(union).unwrap();
    obj.validate().unwrap();
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    let walls: Vec<_> = obj
        .faces()
        .values()
        .filter(|f| f.plane.normal().z.abs() < 1e-6)
        .collect();
    assert!(walls.iter().all(|f| f.surface.is_some()));
    assert_eq!(
        (same_wall_pairs(obj).len(), walls.len()),
        (0, N),
        "(same-wall coplanar pairs, wall faces)"
    );
}

#[test]
fn a_union_of_overlapping_coaxial_cylinders_leaves_whole_wall_facets() {
    assert_stacked_cylinders_union_to_whole_walls(false);
}

#[test]
fn a_union_of_antiparallel_coaxial_cylinders_leaves_whole_wall_facets() {
    assert_stacked_cylinders_union_to_whole_walls(true);
}

#[test]
fn erasing_the_seam_lines_of_a_saved_cut_gives_the_whole_cut() {
    let (cut_doc, cut) = wall_merge_cut();
    let expected = smooth_census(cut_doc.object(cut).expect("cut result"));

    let (mut doc, id) = wall_merge_split_cut();
    // The Outliner's line rows: each plane's drawing units on the object.
    // Keys are geometry-derived, so the rows are listed again after each
    // erase.
    let rows = |doc: &Document| -> Vec<(Plane, u64)> {
        let mut out = Vec::new();
        for plane in doc.object_drawing_planes(id) {
            let objects = doc.draft_participants(plane, None);
            let listing = doc.plane_units(plane, None, &objects).expect("listing");
            for unit in listing.units {
                out.extend(unit.edges.iter().map(|e| (plane, e.key)));
            }
        }
        out
    };
    for left in (1..=6).rev() {
        let listed = rows(&doc);
        assert_eq!(listed.len(), left, "seam lines still listed");
        let (plane, key) = listed[0];
        let objects = doc.draft_participants(plane, None);
        doc.begin_draft(plane, None, &objects, "Delete").unwrap();
        let (edges, missing) = doc.draft_edges_for_keys(&[key]);
        assert!(missing.is_empty() && !edges.is_empty());
        for edge in edges {
            doc.draft_sketch_mut().unwrap().remove_edge(edge).unwrap();
        }
        doc.end_draft().unwrap();
        let obj = doc.object(id).expect("the object stays");
        obj.validate().unwrap();
        assert_eq!(obj.watertight(), WatertightState::Watertight);
    }
    assert!(rows(&doc).is_empty());
    assert_eq!(
        smooth_census(doc.object(id).expect("object")),
        expected,
        "erasing the six seams (left) gives what the cut gives (right)"
    );
}

#[test]
fn shielded_coplanar_edges_keep_a_saved_cuts_seams() {
    let (doc, id) = wall_merge_split_cut();
    let mut obj = doc.object(id).expect("object").clone();
    let preserve = obj.coplanar_edge_segments();
    obj.merge_coplanar_faces(&preserve);
    assert_eq!(obj.faces().len(), 176);
    assert_eq!(same_wall_pairs(&obj).len(), 6, "the six seam pairs stay");
}

#[test]
fn an_unshielded_cleanup_merges_a_saved_cuts_seams_and_keeps_each_claim() {
    let (doc, id) = wall_merge_split_cut();
    let mut obj = doc.object(id).expect("object").clone();
    let pairs = same_wall_pairs(&obj);

    assert_eq!(obj.merge_coplanar_faces(&[]), 6, "all six seams dissolve");
    obj.validate().unwrap();
    assert_eq!(same_wall_pairs(&obj).len(), 0);
    assert_eq!(obj.faces().len(), 170);
    for pair in pairs {
        assert!(!obj.edges().contains_key(pair.edge));
        let (survivor, dissolved) = pair.faces;
        assert!(!obj.faces().contains_key(dissolved));
        assert_eq!(
            obj.faces()[survivor].surface,
            Some(pair.claims.0),
            "each survivor keeps its own claim"
        );
    }
}

/// A whole-document rescale carries every annotation with the geometry:
/// anchored and free ends, offsets, planes and captured circles. A detached
/// one moves too and stays detached. Undo and redo are verbatim.
#[test]
fn rescale_document_scales_annotations_and_undo_redo_is_verbatim() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let gone = extrude_box(&mut doc, 5.0, 0.0, 6.0, 1.0, 0.0, 1.0);
    let on = |x: f64| point_anchor(Some(NodeId::Object(obj)), Point3::new(x, 0.0, 0.0));
    let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    let dim = doc
        .add_linear_dimension(on(0.0), on(1.0), Vec3::new(0.0, -0.5, 0.0), plane, None)
        .expect("dimension");
    let free = point_anchor(None, Point3::new(3.0, 0.0, 0.0));
    let half = doc
        .add_linear_dimension(on(0.0), free, Vec3::new(0.0, -0.5, 0.0), xy_plane(), None)
        .expect("half-free dimension");
    let radial = doc
        .add_radial_dimension(
            free,
            RadialKind::Radius,
            CapturedCurve {
                center: Point3::new(2.0, 0.0, 0.0),
                radius: 1.0,
                plane: xy_plane(),
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("radial");
    let label = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(gone)), Point3::new(5.0, 0.0, 0.0)),
            Vec3::new(0.0, -1.0, 0.0),
            "corner".into(),
        )
        .expect("label");
    doc.delete_node(NodeId::Object(gone)).expect("delete");
    assert_eq!(doc.annotation_detached(label), Some(true));
    let before = doc.annotations();

    doc.rescale_document(2.0).expect("rescale");
    let after = doc.annotations();
    match doc.annotation(dim).expect("live") {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            ..
        } => {
            assert_eq!(a.point, Point3::ORIGIN);
            assert_eq!(b.point, Point3::new(2.0, 0.0, 0.0));
            assert_eq!(*offset, Vec3::new(0.0, -1.0, 0.0));
            assert!(plane.signed_distance(Point3::new(0.0, 0.0, 2.0)).abs() < 1e-12);
        }
        other => panic!("{other:?}"),
    }
    match doc.annotation(half).expect("live") {
        Annotation::LinearDimension { b, .. } => {
            assert_eq!(b.point, Point3::new(6.0, 0.0, 0.0));
        }
        other => panic!("{other:?}"),
    }
    match doc.annotation(radial).expect("live") {
        Annotation::RadialDimension { anchor, curve, .. } => {
            assert_eq!(anchor.point, Point3::new(6.0, 0.0, 0.0));
            assert_eq!(curve.center, Point3::new(4.0, 0.0, 0.0));
            assert_eq!(curve.radius, 2.0);
        }
        other => panic!("{other:?}"),
    }
    match doc.annotation(label).expect("live") {
        Annotation::LeaderText { anchor, offset, .. } => {
            assert_eq!(anchor.point, Point3::new(10.0, 0.0, 0.0));
            assert_eq!(*offset, Vec3::new(0.0, -2.0, 0.0));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(doc.annotation_detached(dim), Some(false));
    assert_eq!(doc.annotation_detached(label), Some(true));

    for _ in 0..3 {
        doc.undo().expect("undo");
        assert_eq!(doc.annotations(), before);
        doc.redo().expect("redo");
        assert_eq!(doc.annotations(), after);
    }
    Document::load(&doc.save()).expect("the resized model reopens");
}

/// A shrink that lands a dimension's two ends on one point leaves that
/// dimension frozen and detached, so the saved file still opens.
#[test]
fn rescale_document_detaches_a_dimension_it_would_collapse() {
    let mut doc = Document::new();
    let id = doc
        .add_linear_dimension(
            point_anchor(None, Point3::ORIGIN),
            point_anchor(None, Point3::new(1e-6, 0.0, 0.0)),
            Vec3::new(0.0, 1.0, 0.0),
            xy_plane(),
            None,
        )
        .expect("dimension");
    let before = doc.annotations();
    doc.rescale_document(1e-4).expect("rescale");
    assert_eq!(doc.annotation(id), Some(&before[0].1));
    assert_eq!(doc.annotation_detached(id), Some(true));
    Document::load(&doc.save()).expect("reopens");
    doc.undo().expect("undo");
    assert_eq!(doc.annotations(), before);
}
