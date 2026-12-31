// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no transcendentals are used to build a kept document).
#![allow(clippy::disallowed_methods)]

//! Two document records that share a name stay two records in a `.skp`.
//! Hew lets component definitions and materials share a name (Make Unique
//! keeps the definition's name; neither rename checks for a namesake), but a
//! save back finds the file's record for a document one by its name. Every
//! same-named definition keeps its own geometry and every same-named
//! material its own color, on the first save over a source and on every
//! save after it, and a material's texture file is named for the image it
//! holds.

use kernel::{
    ComponentId, Document, ImageFormat, KernelOp, Material, MaterialId, NodeId, ObjectId, Plane,
    Point3, Rgba8, Texture, Transform, Vec3,
};
use skp_export::{SkpSource, Target, WriteEnv, export, save};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn targets() -> [Target; 2] {
    [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ]
}

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

/// A unit box on the ground with its corner at `(x, 0)`.
fn cube(doc: &mut Document, x: f64) -> ObjectId {
    let s =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    let c = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    doc.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();
    *doc.live_object_ids().last().unwrap()
}

/// Push the top of definition `def`'s solid up by `by`.
fn raise(doc: &mut Document, def: ComponentId, by: f64) {
    let NodeId::Object(o) = doc.def_member_nodes(def).unwrap()[0] else {
        panic!("a definition holding one solid")
    };
    let top = doc
        .object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .unwrap();
    doc.apply_def_op(
        def,
        o,
        KernelOp::PushPull {
            face: top,
            distance: by,
        },
    )
    .unwrap();
}

/// The height of each top-level placement's solid, ordered by the
/// placement's x position.
fn heights(doc: &Document) -> Vec<f64> {
    let mut v: Vec<(f64, f64)> = doc
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .map(|i| {
            let def: ComponentId = doc.instance_def(i).unwrap();
            let NodeId::Object(o) = doc.def_member_nodes(def).unwrap()[0] else {
                panic!("a definition holding one solid")
            };
            let zs: Vec<f64> = doc
                .object(o)
                .unwrap()
                .vertices()
                .iter()
                .map(|(_, v)| v.position.z)
                .collect();
            let h = zs.iter().copied().fold(f64::MIN, f64::max)
                - zs.iter().copied().fold(f64::MAX, f64::min);
            let x = doc.instance_pose(i).unwrap().to_affine()[3];
            (x, (h * 1e6).round() / 1e6)
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, h)| h).collect()
}

/// Saves `doc` fresh, then over that save twice: once in the same session
/// (Save after Save As) and once after reopening the first file and saving
/// it unchanged. Every result must reopen with `doc`'s geometry.
fn assert_saves_keep_geometry(doc: &Document, what: &str) {
    let want = heights(doc);
    for target in targets() {
        let first = save(doc, target, env(), None).unwrap();
        let (back, src) = open(&first.export.bytes);
        assert_eq!(heights(&back), want, "{what} {target:?}: Save As");

        let again = save(doc, target, env(), Some(&first.source)).unwrap();
        assert_eq!(
            heights(&open(&again.export.bytes).0),
            want,
            "{what} {target:?}: Save after Save As"
        );

        let resaved = save(&back, target, env(), Some(&src)).unwrap();
        assert_eq!(
            heights(&open(&resaved.export.bytes).0),
            want,
            "{what} {target:?}: reopened and saved unchanged"
        );
    }
}

#[test]
fn a_made_unique_copy_keeps_its_own_geometry_across_saves() {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0);
    let (def, _, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    d.set_component_name(def, Some("W".into())).unwrap();
    let (second, _) = d
        .place_instance(def, Transform::translation(Vec3::new(5.0, 0.0, 0.0)))
        .unwrap();
    let (unique, _) = d.make_unique(second).unwrap();
    // Make Unique keeps the definition's name.
    assert_eq!(d.component_name(unique), Some("W"));
    raise(&mut d, unique, 2.0);
    assert_eq!(heights(&d), vec![1.0, 3.0]);
    assert_saves_keep_geometry(&d, "made unique");
}

#[test]
fn two_components_renamed_alike_keep_their_own_geometry_across_saves() {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0);
    let b = cube(&mut d, 5.0);
    let (da, _, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    let (db, _, _) = d.make_component(&[NodeId::Object(b)]).unwrap();
    raise(&mut d, db, 1.0);
    d.set_component_name(da, Some("Part".into())).unwrap();
    d.set_component_name(db, Some("Part".into())).unwrap();
    assert_eq!(heights(&d), vec![1.0, 2.0]);
    assert_saves_keep_geometry(&d, "renamed alike");
}

/// A component renamed after a save to another of the file's definition
/// names: the save over that file rewrites the edited definition in place
/// under its new name, and every save after must still tell the two apart.
#[test]
fn a_component_renamed_to_a_namesake_after_a_save_keeps_its_geometry() {
    for target in targets() {
        let mut d = Document::new();
        let a = cube(&mut d, 0.0);
        let b = cube(&mut d, 5.0);
        let (da, _, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
        let (db, _, _) = d.make_component(&[NodeId::Object(b)]).unwrap();
        d.set_component_name(da, Some("A".into())).unwrap();
        d.set_component_name(db, Some("B".into())).unwrap();
        let first = export(&d, target, env()).unwrap().bytes;

        let (mut doc, src) = open(&first);
        let defs: Vec<ComponentId> = doc
            .top_level_nodes()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Instance(i) => doc.instance_def(i),
                _ => None,
            })
            .collect();
        let da = *defs
            .iter()
            .find(|&&c| doc.component_name(c) == Some("A"))
            .unwrap();
        raise(&mut doc, da, 2.0);
        doc.set_component_name(da, Some("B".into())).unwrap();
        let want = heights(&doc);
        assert_eq!(want, vec![3.0, 1.0]);

        let second = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, src2) = open(&second.export.bytes);
        assert_eq!(heights(&back), want, "{target:?}: first save back");
        let third = save(&back, target, env(), Some(&src2)).unwrap();
        assert_eq!(
            heights(&open(&third.export.bytes).0),
            want,
            "{target:?}: reopened and saved unchanged"
        );
    }
}

// ── Names handed between components ──────────────────────────────────────

/// (x of the solid in the world, component name) per top-level placement.
fn names_by_x(d: &Document) -> Vec<(i64, String)> {
    let mut v: Vec<(i64, String)> = d
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .map(|i| {
            let c = d.instance_def(i).unwrap();
            let NodeId::Object(o) = d.def_member_nodes(c).unwrap()[0] else {
                panic!("a definition holding one solid")
            };
            let x = d
                .object(o)
                .unwrap()
                .vertices()
                .iter()
                .map(|(_, v)| v.position.x)
                .fold(f64::MAX, f64::min)
                + d.instance_pose(i).unwrap().to_affine()[3];
            (
                x.round() as i64,
                d.component_name(c).unwrap_or("").to_string(),
            )
        })
        .collect();
    v.sort();
    v
}

fn component_named(d: &Document, name: &str) -> ComponentId {
    d.component_ids()
        .into_iter()
        .find(|&c| d.component_name(c) == Some(name))
        .unwrap()
}

/// Components "A" (at x 0) and "B" (at x 5), exported to `target`.
fn a_and_b(target: Target) -> Vec<u8> {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0);
    let b = cube(&mut d, 5.0);
    let (da, _, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    let (db, _, _) = d.make_component(&[NodeId::Object(b)]).unwrap();
    d.set_component_name(da, Some("A".into())).unwrap();
    d.set_component_name(db, Some("B".into())).unwrap();
    export(&d, target, env()).unwrap().bytes
}

/// Opens `a_and_b`, applies `renames` in order, and saves back twice (over
/// the file, then over that save): both must reopen with the document's
/// names, which never repeat, so no name needs a number.
fn assert_renames_save_back(case: &str, renames: &[(&str, &str)]) {
    for target in targets() {
        let (mut doc, src) = open(&a_and_b(target));
        let ids: Vec<(ComponentId, &str)> = renames
            .iter()
            .map(|&(from, to)| (component_named(&doc, from), to))
            .collect();
        for (id, to) in ids {
            doc.set_component_name(id, Some(to.into())).unwrap();
        }
        let want = names_by_x(&doc);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            names_by_x(&open(&first.export.bytes).0),
            want,
            "{case} {target:?}: save back"
        );
        let again = save(&doc, target, env(), Some(&first.source)).unwrap();
        assert_eq!(
            names_by_x(&open(&again.export.bytes).0),
            want,
            "{case} {target:?}: second save"
        );
    }
}

#[test]
fn two_components_that_swap_names_save_back_swapped() {
    assert_renames_save_back("swap", &[("A", "B"), ("B", "A")]);
}

#[test]
fn a_name_one_component_gives_up_and_another_takes_saves_back_as_is() {
    assert_renames_save_back("hand on", &[("B", "C"), ("A", "B")]);
}

/// The component definitions of a file, by name, in file order.
fn component_def_names(bytes: &[u8]) -> Vec<String> {
    skpwright::Model::parse(bytes)
        .unwrap()
        .definitions
        .iter()
        .filter(|d| d.kind == skpwright::DefinitionKind::Component)
        .map(|d| d.name.clone())
        .collect()
}

/// A file (from another writer, or an earlier Hew) with two component
/// definitions both named "A", each placed once, saved back unchanged,
/// keeps its two definitions and their names.
#[test]
fn an_unchanged_save_keeps_two_namesake_definitions_as_they_are() {
    for target in targets() {
        let mut model = skpwright::Model::parse(&a_and_b(target)).unwrap();
        for def in &mut model.definitions {
            if def.name == "B" {
                def.name = "A".into();
            }
        }
        let twins = match target {
            Target::Release(r) if r.container() == skpwright::Container::Stream => {
                skpwright::StreamDocument::from_model_with(&model, r, env())
                    .unwrap()
                    .write()
            }
            _ => skpwright::Document::from_model_with(&model, env())
                .unwrap()
                .write()
                .unwrap(),
        };
        assert_eq!(component_def_names(&twins), ["A", "A"], "{target:?}: input");
        let (doc, src) = open(&twins);
        let want = names_by_x(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            names_by_x(&open(&saved.export.bytes).0),
            want,
            "{target:?}: names after an unchanged save"
        );
        assert_eq!(
            component_def_names(&saved.export.bytes),
            ["A", "A"],
            "{target:?}: definitions after an unchanged save"
        );
    }
}

/// Two namesake definitions, one of them edited: each keeps its own
/// geometry, the unchanged one keeps its record, and a second save over the
/// first save's source writes no definition anew.
#[test]
fn an_edited_namesake_definition_saves_back_beside_its_twin() {
    for target in targets() {
        let mut model = skpwright::Model::parse(&a_and_b(target)).unwrap();
        for def in &mut model.definitions {
            if def.name == "B" {
                def.name = "A".into();
            }
        }
        let twins = match target {
            Target::Release(r) if r.container() == skpwright::Container::Stream => {
                skpwright::StreamDocument::from_model_with(&model, r, env())
                    .unwrap()
                    .write()
            }
            _ => skpwright::Document::from_model_with(&model, env())
                .unwrap()
                .write()
                .unwrap(),
        };
        let (mut doc, src) = open(&twins);
        let second = doc
            .top_level_nodes()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Instance(i) => Some(i),
                _ => None,
            })
            .map(|i| doc.instance_def(i).unwrap())
            .nth(1)
            .unwrap();
        raise(&mut doc, second, 0.5);
        let want = heights(&doc);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let mut names = component_def_names(&first.export.bytes);
        names.sort();
        assert_eq!(heights(&open(&first.export.bytes).0), want, "{target:?}");
        assert_eq!(names, ["A", "A#1"], "{target:?}: definitions");
        let again = save(&doc, target, env(), Some(&first.source)).unwrap();
        assert_eq!(heights(&open(&again.export.bytes).0), want, "{target:?}");
        assert_eq!(
            component_def_names(&again.export.bytes),
            component_def_names(&first.export.bytes),
            "{target:?}: definitions after a second save"
        );
    }
}

// ── Materials ────────────────────────────────────────────────────────────

const RED: Rgba8 = Rgba8::rgba(200, 0, 0, 255);
const BLUE: Rgba8 = Rgba8::rgba(0, 0, 200, 255);

fn painted_box(doc: &mut Document, x: f64, name: &str, mat: MaterialId) -> ObjectId {
    let o = cube(doc, x);
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    doc.set_object_material(o, Some(mat)).unwrap();
    o
}

/// A file holding box "A" painted red "Brick", opened from `target`.
fn opened_brick(target: Target) -> (Document, SkpSource) {
    let mut d = Document::new();
    let red = d.add_material(Material::solid("Brick", RED));
    painted_box(&mut d, 0.0, "A", red);
    open(&export(&d, target, env()).unwrap().bytes)
}

/// (object name, the color its first face shows) for each object.
fn colors(doc: &Document) -> Vec<(String, (u8, u8, u8))> {
    let mut v: Vec<_> = doc
        .live_object_ids()
        .into_iter()
        .map(|id| {
            let o = doc.object(id).unwrap();
            let f = o.faces().iter().next().unwrap().1;
            let c = doc
                .material(f.material.or(o.default_material()).expect("painted"))
                .unwrap()
                .color;
            (
                doc.object_name(id).unwrap_or_default().to_string(),
                (c.r, c.g, c.b),
            )
        })
        .collect();
    v.sort();
    v
}

#[test]
fn a_new_material_named_like_the_files_keeps_both_colors_on_save_back() {
    for target in targets() {
        let (mut doc, src) = opened_brick(target);
        let blue = doc.add_material(Material::solid("Brick", BLUE));
        painted_box(&mut doc, 3.0, "B", blue);
        let want = colors(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(colors(&open(&saved.export.bytes).0), want, "{target:?}");
    }
}

/// The fresh writer already keeps same-named materials apart: the save back
/// must behave like it.
#[test]
fn a_fresh_export_keeps_same_named_materials_apart() {
    for target in targets() {
        let (mut doc, _) = opened_brick(target);
        let blue = doc.add_material(Material::solid("Brick", BLUE));
        painted_box(&mut doc, 3.0, "B", blue);
        let want = colors(&doc);
        let bytes = export(&doc, target, env()).unwrap().bytes;
        assert_eq!(colors(&open(&bytes).0), want, "{target:?}");
    }
}

#[test]
fn a_deleted_namesake_does_not_recolor_the_live_material_on_save_back() {
    for target in targets() {
        let (mut doc, src) = opened_brick(target);
        let blue = doc.add_material(Material::solid("Brick", BLUE));
        doc.delete_material(blue).unwrap();
        let want = colors(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(colors(&open(&saved.export.bytes).0), want, "{target:?}");
    }
}

/// Same-named materials stay two records over repeated saves back, whether
/// the same session saves again or the saved file is reopened, and when the
/// first of the two is then deleted.
#[test]
fn same_named_materials_stay_apart_over_repeated_saves() {
    for target in targets() {
        let (mut doc, src) = opened_brick(target);
        let blue = doc.add_material(Material::solid("Brick", BLUE));
        painted_box(&mut doc, 3.0, "B", blue);
        let want = colors(&doc);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        assert_eq!(colors(&open(&second.export.bytes).0), want, "{target:?}");
        let records = skpwright::Model::parse(&second.export.bytes)
            .unwrap()
            .materials
            .len();
        assert_eq!(records, 2, "{target:?}: records pile up");

        let (back, src2) = open(&second.export.bytes);
        let third = save(&back, target, env(), Some(&src2)).unwrap();
        assert_eq!(colors(&open(&third.export.bytes).0), want, "{target:?}");

        let red = doc
            .material_ids()
            .into_iter()
            .find(|&id| doc.material(id).unwrap().color == RED)
            .unwrap();
        doc.delete_material(red).unwrap();
        let a = doc
            .live_object_ids()
            .into_iter()
            .find(|&o| doc.object_name(o) == Some("A"))
            .unwrap();
        doc.set_object_material(a, Some(blue)).unwrap();
        let want = colors(&doc);
        let after = save(&doc, target, env(), Some(&second.source)).unwrap();
        let (back, _) = open(&after.export.bytes);
        assert_eq!(colors(&back), want, "{target:?}: after the delete");
        assert_eq!(back.material_ids().len(), 1, "{target:?}");
    }
}

/// A file that already holds two component definitions of one name: a save
/// back gives each component its own geometry, edited or not.
#[test]
fn a_file_holding_namesake_definitions_saves_back_each_geometry() {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0);
    let b = cube(&mut d, 5.0);
    let (da, _, _) = d.make_component(&[NodeId::Object(a)]).unwrap();
    let (db, _, _) = d.make_component(&[NodeId::Object(b)]).unwrap();
    raise(&mut d, db, 1.0);
    d.set_component_name(da, Some("A".into())).unwrap();
    d.set_component_name(db, Some("B".into())).unwrap();
    for target in targets() {
        let bytes = export(&d, target, env()).unwrap().bytes;
        let mut model = skpwright::Model::parse(&bytes).unwrap();
        for def in &mut model.definitions {
            if def.name == "B" {
                def.name = "A".into();
            }
        }
        let twins = match target {
            Target::Release(r) if r.container() == skpwright::Container::Stream => {
                skpwright::StreamDocument::from_model_with(&model, r, env())
                    .unwrap()
                    .write()
            }
            _ => skpwright::Document::from_model_with(&model, env())
                .unwrap()
                .write()
                .unwrap(),
        };
        let (mut doc, src) = open(&twins);
        assert_eq!(heights(&doc), vec![1.0, 2.0]);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(heights(&open(&saved.export.bytes).0), vec![1.0, 2.0]);

        let first = doc
            .top_level_nodes()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Instance(i) => doc.instance_def(i),
                _ => None,
            })
            .next()
            .unwrap();
        raise(&mut doc, first, 3.0);
        let want = heights(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            heights(&open(&saved.export.bytes).0),
            want,
            "{target:?}: edited"
        );
    }
}

// ── Texture file names ───────────────────────────────────────────────────

fn png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 1, 1);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0])
            .unwrap();
    }
    out
}

fn jpeg_bytes() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../kernel/examples/sample_assets/oak.jpg"),
    )
    .unwrap()
}

fn textured(name: &str, image: Vec<u8>, format: ImageFormat) -> Material {
    let mut m = Material::solid(name.to_string(), Rgba8::rgba(255, 255, 255, 255));
    m.texture = Some(Texture {
        image,
        format,
        world_size: [1.0, 1.0],
    });
    m
}

/// Every textured record's file name carries the extension of the image
/// bytes it holds.
fn assert_texture_names_match_bytes(bytes: &[u8], what: &str) {
    let m = skpwright::Model::parse(bytes).unwrap();
    let mut seen = 0;
    for mat in &m.materials {
        if let skpwright::Material::Textured {
            name,
            texture,
            image_bytes: Some(img),
            ..
        } = mat
        {
            seen += 1;
            let jpeg = img.starts_with(&[0xFF, 0xD8]);
            let file = texture.as_deref().unwrap_or("").to_ascii_lowercase();
            let named_jpeg = file.ends_with(".jpg") || file.ends_with(".jpeg");
            assert_eq!(
                named_jpeg,
                jpeg,
                "{what}: material {name:?} holds {} bytes under texture name {texture:?}",
                if jpeg { "JPEG" } else { "non-JPEG" }
            );
        }
    }
    assert!(seen > 0, "{what}: no textured material written");
}

/// A material's image replaced on save back: the document's "Oak" is now a
/// JPEG where the file's "Oak" record holds a PNG (the old material was
/// renamed and a new one took its name).
#[test]
fn a_replaced_texture_is_named_for_its_new_format_on_save_back() {
    for target in targets() {
        let mut d = Document::new();
        let oak = d.add_material(textured("Oak", png_bytes(), ImageFormat::Png));
        painted_box(&mut d, 0.0, "A", oak);
        let first = export(&d, target, env()).unwrap().bytes;
        assert_texture_names_match_bytes(&first, "fresh export");

        let (mut doc, src) = open(&first);
        let old = doc
            .material_ids()
            .into_iter()
            .find(|&id| doc.material(id).unwrap().name == "Oak")
            .unwrap();
        doc.set_material_name(old, "Old oak".into()).unwrap();
        let new = doc.add_material(textured("Oak", jpeg_bytes(), ImageFormat::Jpeg));
        let o = doc.live_object_ids()[0];
        doc.set_object_material(o, Some(new)).unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        assert_texture_names_match_bytes(&saved.export.bytes, &format!("{target:?} save back"));
    }
}
