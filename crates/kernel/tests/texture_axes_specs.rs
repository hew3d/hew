//! Executable specs for where a texture lies on a face without a UV frame
//! (`kernel::TextureAxes`) and the `hefty-texture-axes` feature
//! (HEW_FILE_FORMAT.md, Defined features, §4.5): upright on a wall, riding
//! with its solid, and unchanged in a file from before the feature.

use crate::common;

use common::format_scan as raw;
use kernel::{
    BooleanOp, Document, FaceId, ImageFormat, Material, MaterialId, MaterialScope, NodeId,
    ObjectId, Plane, Point3, Rgba8, Texture, Transform, UvFrame, Vec3,
};
use serde_json::Value;

const FEATURE: &str = "hefty-texture-axes";
const SIZE: [f64; 2] = [0.5, 0.25];

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn boxed(doc: &mut Document, x: f64, w: f64) -> ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    let c = [(x, 0.0), (x + w, 0.0), (x + w, 1.0), (x, 1.0)];
    for i in 0..4 {
        let ((ax, ay), (bx, by)) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(ax, ay, 0.0), Point3::new(bx, by, 0.0))
            .unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap().0
}

fn brick(doc: &mut Document, name: &str, world_size: [f64; 2]) -> MaterialId {
    doc.add_material(Material::textured(
        name,
        Rgba8::rgb(255, 255, 255),
        Texture {
            image: vec![1, 2, 3],
            format: ImageFormat::Png,
            world_size,
        },
    ))
}

/// The face of `o` whose outward normal is `n`.
fn facing(doc: &Document, o: ObjectId, n: Vec3) -> FaceId {
    doc.object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().approx_eq(n, 1e-9))
        .map(|(id, _)| id)
        .expect("a face that way")
}

/// How the face of `o` that faces `n` shows a tile of [`SIZE`].
fn shown(doc: &Document, o: ObjectId, n: Vec3) -> UvFrame {
    let f = facing(doc, o, n);
    let own = doc.object(o).unwrap().faces()[f].uv_frame;
    own.unwrap_or_else(|| doc.face_default_uv_frame(o, f, SIZE).unwrap())
}

/// Whether the picture's top points along `up` in `frame`.
fn top_is(frame: UvFrame, up: Vec3) -> bool {
    frame.t.normalized().unwrap().approx_eq(up, 1e-9)
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

fn manifest(bytes: &[u8]) -> Value {
    let zip = raw::read_zip(bytes).unwrap();
    let (_, text) = zip.iter().find(|(n, _)| n == "manifest.json").unwrap();
    serde_json::from_slice(text).unwrap()
}

fn with_manifest(bytes: &[u8], patch: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut zip = raw::read_zip(bytes).unwrap();
    let entry = zip.iter_mut().find(|(n, _)| n == "manifest.json").unwrap();
    let mut m: Value = serde_json::from_slice(&entry.1).unwrap();
    patch(&mut m);
    entry.1 = serde_json::to_vec_pretty(&m).unwrap();
    raw::write_zip(&zip)
}

/// `doc` as a release from before the feature would have written it: the
/// manifest's text without the members the feature adds, everything else as
/// the writer laid it out.
fn older_file(doc: &Document) -> Vec<u8> {
    let mut zip = raw::read_zip(&doc.save()).unwrap();
    let entry = zip.iter_mut().find(|(n, _)| n == "manifest.json").unwrap();
    let mut text = String::from_utf8(entry.1.to_vec()).unwrap();
    for key in ["texture_axes", "features", "needs_hew"] {
        while let Some(at) = text.find(&format!("\"{key}\":")) {
            remove_member(&mut text, at);
        }
    }
    let text = text.replace("\"format_version\": 34", "\"format_version\": 33");
    entry.1 = text.into_bytes();
    raw::write_zip(&zip)
}

/// Removes the object member whose key starts at `at`, with the comma that
/// parted it from the one before. It is never the first of its object, and
/// no string in it holds a bracket.
fn remove_member(text: &mut String, at: usize) {
    let comma = text[..at].rfind(',').expect("a member before it");
    let mut depth = 0;
    let end = text[at..]
        .char_indices()
        .find(|&(_, c)| {
            match c {
                '{' | '[' => depth += 1,
                '}' | ']' if depth > 0 => depth -= 1,
                ',' | '}' | ']' if depth == 0 => return true,
                _ => {}
            }
            false
        })
        .map(|(i, _)| at + i)
        .expect("the member ends");
    // Up to the comma or the closing line that follows.
    let end = text[..end].trim_end().len();
    text.replace_range(comma..end, "");
}

/// Every entry of the two files is the same, byte for byte. The manifest's
/// `app_version` names the build that wrote it and is left out; the
/// manifest's text is compared, so key order and number form count.
fn assert_same_file(was: &[u8], now: &[u8]) {
    let entries = |bytes: &[u8]| -> Vec<(String, Vec<u8>)> {
        raw::read_zip(bytes)
            .unwrap()
            .into_iter()
            .map(|(name, data)| {
                if name != "manifest.json" {
                    return (name.to_string(), data.to_vec());
                }
                let text = String::from_utf8(data.to_vec()).unwrap();
                let kept: Vec<&str> = text
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("\"app_version\""))
                    .collect();
                (name.to_string(), kept.join("\n").into_bytes())
            })
            .collect()
    };
    let (was, now) = (entries(was), entries(now));
    assert_eq!(was.len(), now.len());
    for (a, b) in was.iter().zip(&now) {
        assert_eq!(a.0, b.0);
        assert!(a.1 == b.1, "{} differs", a.0);
    }
}

const FRONT: Vec3 = Vec3 {
    x: 0.0,
    y: -1.0,
    z: 0.0,
};
const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: 1.0,
};

// ------------------------------------------------------------- the rule

#[test]
fn a_picture_stands_upright_on_every_wall_and_faces_north_on_a_floor() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    for n in [FRONT, -FRONT, v(1.0, 0.0, 0.0), v(-1.0, 0.0, 0.0)] {
        assert!(top_is(shown(&doc, o, n), UP), "{n:?}");
    }
    for n in [UP, -UP] {
        assert!(top_is(shown(&doc, o, n), v(0.0, 1.0, 0.0)), "{n:?}");
    }
}

// ----------------------------------------------------- it rides with it

#[test]
fn a_moved_and_turned_solid_takes_its_pattern_along_and_undo_brings_it_back() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let before = shown(&doc, o, FRONT);
    let bytes = doc.save();
    let t = Transform::rotation(v(1.0, 0.0, 0.0), 0.5)
        .unwrap()
        .then(&Transform::translation(v(0.123, 4.0, 5.0)));
    doc.transform_object(o, &t).unwrap();
    let after = shown(&doc, o, t.apply_vector(FRONT));
    for p in [Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 1.0)] {
        assert!(near(before.apply(p), after.apply(t.apply_point(p))));
    }
    doc.undo().unwrap();
    assert_eq!(doc.save(), bytes);
    doc.redo().unwrap();
    assert_eq!(shown(&doc, o, t.apply_vector(FRONT)), after);
}

#[test]
fn a_scaled_solid_shows_more_tiles_not_larger_ones() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let before = shown(&doc, o, FRONT);
    doc.transform_object(o, &Transform::scale(v(3.0, 1.0, 2.0)))
        .unwrap();
    assert_eq!(shown(&doc, o, FRONT), before);
}

#[test]
fn making_a_component_and_exploding_a_turned_copy_move_no_texture() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 3.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let before = shown(&doc, o, FRONT);
    let (def, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let pose = doc.instance_pose(inst).unwrap();
    let corner = Point3::new(3.0, 0.0, 0.0);
    let (created, _) = doc.explode_instance(inst).unwrap();
    assert!(near(
        shown(&doc, created[0], FRONT).apply(corner),
        before.apply(corner)
    ));
    let t = Transform::rotation(v(0.0, 1.0, 0.0), 0.7).unwrap();
    let (turned, _) = doc.place_instance(def, pose.then(&t)).unwrap();
    let (created, _) = doc.explode_instance(turned).unwrap();
    let after = shown(&doc, created[0], t.apply_vector(FRONT));
    assert!(near(
        after.apply(t.apply_point(corner)),
        before.apply(corner)
    ));
}

// ------------------------------------------------------- the first paint

#[test]
fn a_solid_painted_after_it_was_turned_starts_upright() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    let t = Transform::rotation(v(0.0, 1.0, 0.0), 0.5).unwrap();
    doc.transform_object(o, &t).unwrap();
    doc.set_object_material(o, Some(m)).unwrap();
    assert!(top_is(shown(&doc, o, FRONT), UP));
    // Painting is one step, and repainting keeps the lay it has.
    let depth = doc.undo_depth();
    doc.transform_object(o, &t).unwrap();
    let lay = shown(&doc, o, FRONT);
    assert!(!top_is(lay, UP));
    let other = brick(&mut doc, "other", [1.0, 1.0]);
    doc.set_object_material(o, Some(other)).unwrap();
    assert_eq!(shown(&doc, o, FRONT), lay);
    assert_eq!(doc.undo_depth(), depth + 2);
    doc.undo().unwrap();
    doc.undo().unwrap();
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert!(top_is(shown(&doc, o, FRONT), UP), "redo renews it too");
}

/// The Paint tool's click paints a logical face, one undo step like every
/// other paint, and starts the axes afresh like every other paint.
#[test]
fn a_click_with_the_paint_tool_starts_a_turned_solid_upright() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    let t = Transform::rotation(v(0.0, 1.0, 0.0), 0.5).unwrap();
    doc.transform_object(o, &t).unwrap();
    let before = doc.save();
    let depth = doc.undo_depth();
    let front = facing(&doc, o, FRONT);
    doc.paint_logical_face(o, front, Some(m)).unwrap();
    assert!(top_is(shown(&doc, o, FRONT), UP));
    assert_eq!(doc.undo_depth(), depth + 1);
    let painted = doc.save();
    doc.undo().unwrap();
    assert_eq!(doc.save(), before);
    doc.redo().unwrap();
    assert_eq!(doc.save(), painted);
    assert!(top_is(shown(&doc, o, FRONT), UP));
}

#[test]
fn a_material_on_a_placement_starts_its_members_upright() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.transform_object(o, &Transform::rotation(v(0.0, 1.0, 0.0), 0.5).unwrap())
        .unwrap();
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_instance_material(inst, Some(m)).unwrap();
    assert!(top_is(shown(&doc, o, FRONT), UP));
    let read = Document::load(&doc.save()).unwrap();
    let def = read.instance_def(read.instance_ids()[0]).unwrap();
    let NodeId::Object(member) = read.def_member_nodes(def).unwrap()[0] else {
        panic!("one solid is in it");
    };
    assert!(top_is(shown(&read, member, FRONT), UP));
}

// ------------------------------------------------------------- combining

#[test]
fn a_shifted_solid_joins_the_pattern_and_leaves_no_seam() {
    let mut doc = Document::new();
    let (a, b) = (boxed(&mut doc, 0.0, 1.0), boxed(&mut doc, 5.0, 1.0));
    let m = brick(&mut doc, "brick", SIZE);
    for o in [a, b] {
        doc.set_object_material(o, Some(m)).unwrap();
    }
    for n in [FRONT, -FRONT, UP, -UP, v(1.0, 0.0, 0.0), v(-1.0, 0.0, 0.0)] {
        doc.paint_face(b, facing(&doc, b, n), Some(m)).unwrap();
        doc.paint_face(a, facing(&doc, a, n), Some(m)).unwrap();
    }
    doc.transform_object(b, &Transform::translation(v(-4.13, 0.0, 0.0)))
        .unwrap();
    let (r, _) = doc.boolean(BooleanOp::Union, a, b).unwrap();
    let r = doc.object(r).unwrap();
    assert_eq!(r.faces().len(), 6);
    assert!(r.faces().values().all(|f| f.uv_frame.is_none()));
}

#[test]
fn a_turned_solid_keeps_its_own_lay_through_a_union() {
    let mut doc = Document::new();
    let (a, b) = (boxed(&mut doc, 0.0, 1.0), boxed(&mut doc, 0.0, 1.0));
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(a, Some(m)).unwrap();
    doc.paint_face(b, facing(&doc, b, FRONT), Some(m)).unwrap();
    let t = Transform::rotation(v(0.0, 1.0, 0.0), 0.5)
        .unwrap()
        .then(&Transform::translation(v(0.5, -0.5, 0.0)));
    doc.transform_object(b, &t).unwrap();
    let lay = shown(&doc, b, FRONT);
    let (r, _) = doc.boolean(BooleanOp::Union, a, b).unwrap();
    let kept: Vec<UvFrame> = doc
        .object(r)
        .unwrap()
        .faces()
        .values()
        .filter_map(|f| f.uv_frame)
        .collect();
    assert_eq!(kept, [lay]);
}

// -------------------------------------------------------------- the file

#[test]
fn a_file_without_a_texture_says_nothing_about_it() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    brick(&mut doc, "unused", SIZE);
    let red = doc.add_material(Material::solid("red", Rgba8::rgb(200, 0, 0)));
    doc.set_object_material(o, Some(red)).unwrap();
    doc.transform_object(o, &Transform::translation(v(1.0, 2.0, 3.0)))
        .unwrap();
    let m = manifest(&doc.save());
    assert_eq!(m["format_version"], 33);
    assert!(m["objects"][0].get("texture_axes").is_none());
}

#[test]
fn the_axes_round_trip_and_the_bytes_settle() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let first = manifest(&doc.save());
    assert_eq!(first["format_version"], 34);
    assert_eq!(first["objects"][0]["texture_axes"], serde_json::json!({}));
    assert_eq!(first["features"][FEATURE]["rule"], "keep");
    doc.transform_object(o, &Transform::rotation(v(1.0, 2.0, 3.0), 0.7).unwrap())
        .unwrap();
    let bytes = doc.save();
    let read = Document::load(&bytes).unwrap();
    assert_eq!(read.save(), bytes);
    assert_eq!(
        read.object(read.visible_object_ids()[0])
            .unwrap()
            .texture_axes(),
        doc.object(o).unwrap().texture_axes()
    );
}

#[test]
fn an_older_file_looks_as_it_did_and_keeps_its_bytes() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let old = older_file(&doc);
    let mut read = Document::load(&old).unwrap();
    let o = read.visible_object_ids()[0];
    // The projection every release before the feature drew.
    let (u, w) = kernel::triangulate::plane_basis(FRONT);
    let lay = shown(&read, o, FRONT);
    assert_eq!((lay.s, lay.t), (u * (1.0 / SIZE[0]), w * (1.0 / SIZE[1])));
    assert_eq!(manifest(&read.save())["format_version"], 33);
    assert!(manifest(&read.save()).get("features").is_none());
    assert_same_file(&old, &read.save());
    // Moved, it takes the old lay along, and the file says so.
    let t = Transform::translation(v(0.1, 0.0, 0.2));
    read.transform_object(o, &t).unwrap();
    let again = Document::load(&read.save()).unwrap();
    let moved = shown(&again, again.visible_object_ids()[0], FRONT);
    let p = Point3::new(0.3, 0.0, 0.4);
    assert!(near(lay.apply(p), moved.apply(t.apply_point(p))));
}

#[test]
fn an_older_solid_stands_upright_once_none_of_its_old_textures_is_left() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let plain = boxed(&mut doc, 5.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    brick(&mut doc, "tiles", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let _ = plain;
    let mut read = Document::load(&older_file(&doc)).unwrap();
    let ids = read.visible_object_ids();
    let mats: Vec<MaterialId> = read.materials().keys().collect();
    let (o, plain) = (ids[0], ids[1]);
    // The solid that had no texture is new to it.
    read.set_object_material(plain, Some(mats[1])).unwrap();
    assert!(top_is(shown(&read, plain, FRONT), UP));
    // One face among old ones follows them.
    let front = facing(&read, o, FRONT);
    read.paint_face(o, front, Some(mats[1])).unwrap();
    assert!(!top_is(shown(&read, o, FRONT), UP));
    read.undo().unwrap();
    let before = read.save();
    read.replace_material(MaterialScope::Object(o), Some(mats[0]), Some(mats[1]))
        .unwrap();
    assert!(top_is(shown(&read, o, FRONT), UP));
    read.undo().unwrap();
    assert_eq!(read.save(), before);
    assert!(!top_is(shown(&read, o, FRONT), UP));
}

#[test]
fn a_value_this_build_cannot_read_is_a_leftover_and_the_old_lay_shows() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(o, Some(m)).unwrap();
    let bad = with_manifest(&doc.save(), |m| {
        m["objects"][0]["texture_axes"] = serde_json::json!({ "x": [1, 0, 0] });
    });
    let read = Document::load(&bad).unwrap();
    assert!(!top_is(
        shown(&read, read.visible_object_ids()[0], FRONT),
        UP
    ));
    assert_eq!(
        manifest(&read.save())["objects"][0]["texture_axes"],
        serde_json::json!({ "x": [1, 0, 0] })
    );
}

/// A file a build without the feature wrote: it loads, every textured face
/// without a frame keeps the older lay, and it is written back without the
/// feature.
#[test]
fn a_file_from_before_the_feature_is_written_back_without_it() {
    let bytes = include_bytes!("golden/texture_axes_before.hew");
    let doc = Document::load(bytes).unwrap();
    let mut seen = 0;
    for o in doc.visible_object_ids() {
        let object = doc.object(o).unwrap();
        for (f, face) in object.faces() {
            let size = face
                .material
                .or(object.default_material())
                .and_then(|m| doc.materials()[m].texture.as_ref())
                .map(|t| t.world_size);
            let (Some(size), None) = (size, face.uv_frame) else {
                continue;
            };
            let (u, w) = kernel::triangulate::plane_basis(face.plane.normal());
            let lay = doc.face_default_uv_frame(o, f, size).unwrap();
            assert_eq!((lay.s, lay.t), (u * (1.0 / size[0]), w * (1.0 / size[1])));
            seen += 1;
        }
    }
    assert!(seen > 0, "the file shows a texture");
    let (was, now) = (manifest(bytes), manifest(&doc.save()));
    assert_eq!(was["format_version"], now["format_version"]);
    assert_eq!(was["objects"], now["objects"]);
    assert!(now.get("features").is_none());
    assert_same_file(bytes, &doc.save());
}

/// A texture a placement passes down lies by the older rule in an older
/// file too, and that file keeps its bytes.
#[test]
fn an_older_component_painted_as_a_whole_keeps_its_look_and_bytes() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_instance_material(inst, Some(m)).unwrap();
    let old = older_file(&doc);
    let read = Document::load(&old).unwrap();
    let def = read.instance_def(read.instance_ids()[0]).unwrap();
    let NodeId::Object(member) = read.def_member_nodes(def).unwrap()[0] else {
        panic!("one solid is in it");
    };
    let (u, w) = kernel::triangulate::plane_basis(FRONT);
    let lay = shown(&read, member, FRONT);
    assert_eq!((lay.s, lay.t), (u * (1.0 / SIZE[0]), w * (1.0 / SIZE[1])));
    assert_same_file(&old, &read.save());
}

#[test]
fn a_cut_wall_does_not_read_mirrored() {
    let mut doc = Document::new();
    let a = boxed(&mut doc, 0.0, 3.0);
    let b = boxed(&mut doc, 1.0, 0.5);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(a, Some(m)).unwrap();
    for f in [v(1.0, 0.0, 0.0), v(-1.0, 0.0, 0.0), FRONT, -FRONT] {
        let face = facing(&doc, b, f);
        doc.paint_face(b, face, Some(m)).unwrap();
    }
    // Tipped, so the walls it leaves show a lay of their own.
    let turn = Transform::rotation(v(1.0, 0.0, 0.0), 0.5).unwrap();
    let about = Transform::translation(v(-1.25, -0.5, -0.5))
        .then(&turn)
        .then(&Transform::translation(v(1.25, 0.5, 0.5)));
    doc.transform_object(b, &about).unwrap();
    let out = doc.boolean(BooleanOp::Subtract, a, b).unwrap().0;
    let obj = doc.object(out).unwrap();
    let mut framed = 0;
    for f in obj.faces().values() {
        if let Some(frame) = f.uv_frame {
            framed += 1;
            assert!(frame.s.cross(frame.t).dot(f.plane.normal()) > 0.0);
        }
    }
    assert!(framed > 0, "the turned cutter's walls hold their own lay");
}

#[test]
fn a_new_material_on_an_older_placement_starts_upright() {
    let mut doc = Document::new();
    let o = boxed(&mut doc, 0.0, 1.0);
    let m = brick(&mut doc, "brick", SIZE);
    brick(&mut doc, "tiles", SIZE);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.set_instance_material(inst, Some(m)).unwrap();
    let mut read = Document::load(&older_file(&doc)).unwrap();
    let inst = read.instance_ids()[0];
    let tiles = read.materials().keys().nth(1).unwrap();
    let def = read.instance_def(inst).unwrap();
    let NodeId::Object(member) = read.def_member_nodes(def).unwrap()[0] else {
        panic!("one solid is in it");
    };
    read.set_instance_material(inst, Some(tiles)).unwrap();
    assert!(top_is(shown(&read, member, FRONT), UP));
}

#[test]
fn a_grouped_cutter_leaves_no_mirrored_wall() {
    let mut doc = Document::new();
    let a = boxed(&mut doc, 0.0, 6.0);
    let first = boxed(&mut doc, 1.0, 0.5);
    let second = boxed(&mut doc, 3.0, 0.5);
    let m = brick(&mut doc, "brick", SIZE);
    doc.set_object_material(a, Some(m)).unwrap();
    for b in [first, second] {
        for f in [v(1.0, 0.0, 0.0), v(-1.0, 0.0, 0.0)] {
            let face = facing(&doc, b, f);
            doc.paint_face(b, face, Some(m)).unwrap();
        }
    }
    // Only the second is tipped, so the two differ inside the group.
    let turn = Transform::rotation(v(1.0, 0.0, 0.0), 0.5).unwrap();
    let about = Transform::translation(v(-3.25, -0.5, -0.5))
        .then(&turn)
        .then(&Transform::translation(v(3.25, 0.5, 0.5)));
    doc.transform_object(second, &about).unwrap();
    let group = doc
        .group_nodes(&[NodeId::Object(first), NodeId::Object(second)])
        .unwrap()
        .0;
    let (out, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Object(a), NodeId::Group(group))
        .unwrap();
    // The slots go right through, so more than one solid may come of it.
    let solids = match out {
        NodeId::Object(o) => vec![o],
        NodeId::Group(g) => doc
            .group_members(g)
            .unwrap()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Object(o) => Some(o),
                _ => None,
            })
            .collect(),
        _ => panic!("solids come of it"),
    };
    let mut framed = 0;
    for o in solids {
        for f in doc.object(o).unwrap().faces().values() {
            if let Some(frame) = f.uv_frame {
                framed += 1;
                assert!(frame.s.cross(frame.t).dot(f.plane.normal()) > 0.0);
            }
        }
    }
    assert!(framed > 0, "the tipped cutter's walls hold their own lay");
}
