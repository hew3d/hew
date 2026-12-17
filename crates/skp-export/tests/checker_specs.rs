//! What the sweep (`examples/skp_sweep.rs`) judges a file by: which files it
//! takes, what it edits, and what its strict comparison calls a difference.
//!
//! The comparison is [`compare`], and the sweep's own [`check`] judges by
//! the same rules. It is separate from [`common::near`] and `DocD`
//! equality, which the other test files keep using.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use common::sweep::{EditReport, EditStep, Want, check, compare, edit, open, walk};
use kernel::{
    AttrTarget, AttrValue, Document, GuideDash, GuideSpan, ImageFormat, ImportGuide, ImportNode,
    ImportScene, ImportSceneExtra, ImportSketch, ImportTag, InstanceId, Material, MaterialId,
    NodeId, ObjectId, Plane, Point3, Rgba8, SceneProps, SectionPlaneState, Texture, Transform,
    Vec3,
};
use skp_export::{Target, WriteEnv, export};

// ── Helpers ───────────────────────────────────────────────────────────────

/// The digest's resolution is process-wide, so comparisons run one at a
/// time.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn diff(want: &Document, got: &Document) -> Vec<String> {
    let _one = serial();
    compare(want, got)
}

#[track_caller]
fn assert_same(want: &Document, got: &Document, what: &str) {
    let d = diff(want, got);
    assert!(d.is_empty(), "{what}: reported as different: {d:#?}");
}

#[track_caller]
fn assert_differs(want: &Document, got: &Document, what: &str) {
    let d = diff(want, got);
    assert!(!d.is_empty(), "{what}: not reported");
}

fn pt(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn flat(origin: Point3, normal: Vec3) -> Plane {
    Plane::from_point_normal(origin, normal).unwrap()
}

/// A 1 m square drawn on the ground with a corner at (`x`, `y`).
fn square(doc: &mut Document, x: f64, y: f64, normal: Vec3) -> kernel::SketchId {
    let s = doc.add_sketch(flat(Point3::ORIGIN, normal));
    let c = [
        pt(x, y, 0.0),
        pt(x + 1.0, y, 0.0),
        pt(x + 1.0, y + 1.0, 0.0),
        pt(x, y + 1.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    s
}

/// A 1 m box with a corner at (`x`, `y`, 0).
fn board(doc: &mut Document, x: f64, y: f64) -> ObjectId {
    let s = square(doc, x, y, v(0.0, 0.0, 1.0));
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, 1.0).unwrap().0
}

fn lock(doc: &mut Document, node: NodeId) {
    doc.set_nodes_locked(&[node], true).unwrap();
}

fn group(doc: &mut Document, members: &[NodeId]) -> NodeId {
    NodeId::Group(doc.group_nodes(members).unwrap().0)
}

fn component(doc: &mut Document, members: &[NodeId]) -> (kernel::ComponentId, InstanceId) {
    let (def, instance, _) = doc.make_component(members).unwrap();
    (def, instance)
}

fn paint(name: &str, r: u8) -> Material {
    Material::solid(
        name,
        Rgba8 {
            r,
            g: 100,
            b: 100,
            a: 255,
        },
    )
}

fn empty_import() -> ImportScene {
    ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra::default(),
    }
}

fn ingest(scene: ImportScene) -> Document {
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).unwrap();
    doc
}

// ── The test suites' comparison is left alone ────────────────

#[test]
fn guard_the_suites_near_still_forgives_one_on_any_number() {
    assert!(common::near("regions 3 at 10", "regions 4 at 11"));
    assert!(!common::near("regions 3", "regions 5"));
}

// ── The edits skip what is locked and say what they could not ─

/// Where a placement stands: an instance's pose, or a group's vertices.
/// `None` once it is deleted.
fn stands(doc: &Document, node: NodeId) -> Option<Vec<f64>> {
    match node {
        NodeId::Object(o) => doc.object(o).map(|obj| {
            obj.vertices()
                .iter()
                .flat_map(|(_, v)| [v.position.x, v.position.y, v.position.z])
                .collect()
        }),
        NodeId::Group(g) => doc.group_members(g).map(|m| {
            m.into_iter()
                .flat_map(|n| stands(doc, n).unwrap_or_default())
                .collect()
        }),
        NodeId::Instance(i) => doc
            .instance_def(i)
            .and(doc.instance_pose(i))
            .map(|p| p.to_affine().to_vec()),
    }
}

/// [`edit`], which must not panic whatever the document refuses.
#[track_caller]
fn edited(doc: &mut Document) -> EditReport {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| edit(doc)))
        .unwrap_or_else(|_| panic!("edit() panicked instead of skipping"))
}

/// Of `nodes`, exactly one is deleted, exactly one is moved, and the rest
/// stand where they did.
#[track_caller]
fn assert_one_moved_one_deleted(before: &Document, after: &Document, nodes: &[NodeId]) {
    let deleted = nodes
        .iter()
        .filter(|&&n| stands(after, n).is_none())
        .count();
    let moved = nodes
        .iter()
        .filter(|&&n| stands(after, n).is_some_and(|s| Some(s) != stands(before, n)))
        .count();
    assert_eq!((moved, deleted), (1, 1), "(moved, deleted) of {nodes:?}");
}

#[test]
fn edit_passes_over_a_locked_object() {
    let mut doc = Document::new();
    let [a, b, c] = [0.0, 3.0, 6.0].map(|x| NodeId::Object(board(&mut doc, x, 0.0)));
    lock(&mut doc, a);
    let before = doc.clone();
    let report = edited(&mut doc);
    assert_eq!(stands(&doc, a), stands(&before, a), "the locked box");
    let lifted: Vec<f64> = stands(&before, b)
        .unwrap()
        .chunks(3)
        .flat_map(|p| [p[0], p[1], p[2] + 0.5])
        .collect();
    assert_eq!(stands(&doc, b), Some(lifted), "the first unlocked box");
    assert_eq!(stands(&doc, c), None, "the second unlocked box");
    assert!(report.skipped.is_empty(), "{report:?}");
}

#[test]
fn edit_moves_one_group_and_deletes_another() {
    let mut doc = Document::new();
    let groups = [0.0, 3.0, 6.0].map(|x| {
        let o = board(&mut doc, x, 0.0);
        group(&mut doc, &[NodeId::Object(o)])
    });
    let before = doc.clone();
    let report = edited(&mut doc);
    assert_one_moved_one_deleted(&before, &doc, &groups);
    assert!(report.skipped.is_empty(), "{report:?}");
}

#[test]
fn edit_moves_one_placement_of_a_component_and_deletes_another() {
    let mut doc = Document::new();
    let o = board(&mut doc, 0.0, 0.0);
    let (def, first) = component(&mut doc, &[NodeId::Object(o)]);
    let mut nodes = vec![NodeId::Instance(first)];
    for x in [3.0, 6.0] {
        let pose = Transform::translation(v(x, 0.0, 0.0));
        nodes.push(NodeId::Instance(doc.place_instance(def, pose).unwrap().0));
    }
    let before = doc.clone();
    edited(&mut doc);
    assert_one_moved_one_deleted(&before, &doc, &nodes);
}

#[test]
fn edit_counts_groups_and_components_alike_as_placements() {
    let mut doc = Document::new();
    let a = board(&mut doc, 0.0, 0.0);
    let g = group(&mut doc, &[NodeId::Object(a)]);
    let b = board(&mut doc, 3.0, 0.0);
    let (_, i) = component(&mut doc, &[NodeId::Object(b)]);
    let before = doc.clone();
    edited(&mut doc);
    assert_one_moved_one_deleted(&before, &doc, &[g, NodeId::Instance(i)]);
}

#[test]
fn edit_passes_over_a_locked_placement() {
    let mut doc = Document::new();
    let nodes = [0.0, 3.0, 6.0].map(|x| {
        let o = board(&mut doc, x, 0.0);
        NodeId::Instance(component(&mut doc, &[NodeId::Object(o)]).1)
    });
    lock(&mut doc, nodes[0]);
    let before = doc.clone();
    edited(&mut doc);
    assert_eq!(stands(&doc, nodes[0]), stands(&before, nodes[0]), "locked");
    assert_one_moved_one_deleted(&before, &doc, &nodes[1..]);
}

/// A group that holds a locked Object is not itself locked, and the document
/// refuses to move or delete it: both steps are skipped and named.
#[test]
fn edit_names_each_step_the_document_refuses() {
    let mut doc = Document::new();
    let groups = [0.0, 3.0].map(|x| {
        let o = board(&mut doc, x, 0.0);
        let g = group(&mut doc, &[NodeId::Object(o)]);
        lock(&mut doc, NodeId::Object(o));
        g
    });
    let before = doc.clone();
    let report = edited(&mut doc);
    for g in groups {
        assert_eq!(stands(&doc, g), stands(&before, g), "refused group");
    }
    let skipped: Vec<EditStep> = report.skipped.iter().map(|s| s.0).collect();
    for step in [EditStep::MovePlacement, EditStep::DeletePlacement] {
        assert!(skipped.contains(&step), "{step:?} not in {report:?}");
        assert!(report.note().contains(step.name()), "{:?}", report.note());
    }
    // The steps after a refused one still run.
    assert_eq!(
        doc.top_level_nodes().len(),
        before.top_level_nodes().len() + 1,
        "the new box"
    );
}

// ── Every name ending in .skp ────────────────────────────────

fn swept(dir: &Path, resaved: bool) -> Vec<String> {
    let mut out: Vec<PathBuf> = Vec::new();
    walk(dir, &mut out, resaved);
    let mut names: Vec<String> = out
        .iter()
        .map(|p| {
            let name = p.strip_prefix(dir).unwrap().to_string_lossy();
            name.replace('\\', "/")
        })
        .collect();
    names.sort();
    names
}

#[test]
fn walk_takes_every_name_that_ends_in_skp() {
    let dir = std::env::temp_dir().join(format!("hew-sweep-walk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    for f in [
        "a.skp",
        "B.SKP",
        "c.Skp",
        ".skp",
        "sub/.SKP",
        "sub/d-resaved.skp",
        "e.skpx",
        "fskp",
        "g.skp.bak",
        "h.hew",
    ] {
        std::fs::write(dir.join(f), b"").unwrap();
    }
    let (plain, resaved) = (swept(&dir, false), swept(&dir, true));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(plain, [".skp", "B.SKP", "a.skp", "c.Skp", "sub/.SKP"]);
    assert_eq!(resaved, ["sub/d-resaved.skp"]);
}

// ── Sibling order never causes a difference ──────────────────

/// Two 1 m boxes (or squares) whose x differ by less than the tolerance, so
/// which sorts first turns on that: `a` at y = 5 m, `b` at y = 2 m. The
/// pair below is within tolerance of itself and sorts the other way.
const WANT_X: [f64; 2] = [0.0, 0.000_008];
const GOT_X: [f64; 2] = [0.000_009, 0.000_008];
const YS: [f64; 2] = [5.0, 2.0];

fn two_boards(doc: &mut Document, x: [f64; 2]) -> [NodeId; 2] {
    [0, 1].map(|i| NodeId::Object(board(doc, x[i], YS[i])))
}

#[test]
fn top_level_nodes_compare_as_a_matched_set() {
    let build = |x| {
        let mut doc = Document::new();
        two_boards(&mut doc, x);
        doc
    };
    assert_same(&build(WANT_X), &build(GOT_X), "roots");
}

#[test]
fn a_groups_children_compare_as_a_matched_set() {
    let build = |x| {
        let mut doc = Document::new();
        let pair = two_boards(&mut doc, x);
        group(&mut doc, &pair);
        doc
    };
    assert_same(&build(WANT_X), &build(GOT_X), "group children");
}

#[test]
fn a_definitions_members_compare_as_a_matched_set() {
    let build = |x| {
        let mut doc = Document::new();
        let pair = two_boards(&mut doc, x);
        component(&mut doc, &pair);
        doc
    };
    assert_same(&build(WANT_X), &build(GOT_X), "definition members");
}

#[test]
fn world_sketches_compare_as_a_matched_set() {
    let build = |x: [f64; 2]| {
        let mut doc = Document::new();
        for i in 0..2 {
            square(&mut doc, x[i], YS[i], v(0.0, 0.0, 1.0));
        }
        doc
    };
    assert_same(&build(WANT_X), &build(GOT_X), "world sketches");
}

#[test]
fn a_definitions_sketches_compare_as_a_matched_set() {
    let build = |x: [f64; 2]| {
        let mut scene = empty_import();
        scene.defs = vec![kernel::DefRecipe {
            name: Some("Drawing".into()),
            children: Vec::new(),
            locked: false,
        }];
        scene.roots = vec![ImportNode::Instance {
            def: 0,
            pose: Transform::IDENTITY,
            name: None,
            tags: Vec::new(),
            hidden: false,
            key: None,
            material: None,
        }];
        scene.extra.sketches = (0..2)
            .map(|i| {
                let (x, y) = (x[i], YS[i]);
                ImportSketch {
                    plane: flat(Point3::ORIGIN, v(0.0, 0.0, 1.0)),
                    def: Some(0),
                    group: None,
                    segments: vec![[pt(x, y, 0.0), pt(x + 1.0, y, 0.0)]],
                    curves: Vec::new(),
                    filled: Vec::new(),
                    tags: Vec::new(),
                    imported: false,
                }
            })
            .collect();
        ingest(scene)
    };
    let want = build(WANT_X);
    let def = want.instance_def(want.instance_ids()[0]).unwrap();
    assert_eq!(want.def_member_sketches(def).map(|s| s.len()), Some(2));
    assert_same(&want, &build(GOT_X), "definition sketches");
}

/// Matching is one to one: two of one thing are not one of it and one of
/// another.
#[test]
fn a_matched_set_still_counts_each_sibling_once() {
    let build = |second: f64| {
        let mut doc = Document::new();
        board(&mut doc, 0.0, 0.0);
        board(&mut doc, second, 0.0);
        doc
    };
    assert_differs(&build(3.0), &build(0.0), "got lacks the box at 3 m");
    assert_differs(&build(0.0), &build(3.0), "got lacks the second at 0");
}

// ── 0.01 mm on lengths and positions, nothing else ───────────

fn one_board(x: f64) -> Document {
    let mut doc = Document::new();
    board(&mut doc, x, 0.0);
    doc
}

#[test]
fn a_position_within_a_hundredth_of_a_millimeter_is_the_same() {
    for x in [0.000_009, -0.000_009] {
        assert_same(&one_board(0.0), &one_board(x), "9 um");
    }
}

#[test]
fn a_position_past_a_hundredth_of_a_millimeter_is_a_difference() {
    for x in [0.000_015, -0.000_015] {
        assert_differs(&one_board(0.0), &one_board(x), "15 um");
    }
}

#[test]
fn a_digit_in_a_name_is_compared_exactly() {
    let build = |name: &str| {
        let mut doc = one_board(0.0);
        let o = doc.top_level_nodes()[0];
        doc.set_node_name(o, Some(name.into())).unwrap();
        doc
    };
    assert_differs(&build("Part 1"), &build("Part 2"), "names");
}

#[test]
fn a_count_off_by_one_is_a_difference() {
    let want = one_board(0.0);
    let mut got = want.clone();
    let NodeId::Object(o) = got.top_level_nodes()[0] else {
        unreachable!()
    };
    let edge = got.object(o).unwrap().edges().iter().next().unwrap().0;
    got.set_edge_soft_for_test(o, edge, true);
    assert_differs(&want, &got, "one more soft edge");
}

#[test]
fn a_color_channel_off_by_one_is_a_difference() {
    let build = |r| {
        let mut doc = one_board(0.0);
        let NodeId::Object(o) = doc.top_level_nodes()[0] else {
            unreachable!()
        };
        let m = doc.add_material(paint("Red", r));
        let f = doc.object(o).unwrap().faces().iter().next().unwrap().0;
        doc.paint_face(o, f, Some(m)).unwrap();
        doc
    };
    assert_differs(&build(200), &build(201), "face color");
}

#[test]
fn an_attribute_number_off_by_one_is_a_difference() {
    let build = |n| {
        let mut doc = one_board(0.0);
        doc.attr_set(AttrTarget::Document, "ns", "count", AttrValue::Int(n))
            .unwrap();
        doc
    };
    assert_differs(&build(4), &build(5), "attribute");
}

/// The sweep's own check judges by the same rules.
#[test]
fn check_reports_a_name_off_by_one_digit() {
    let _one = serial();
    let env = WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    };
    let mut doc = one_board(0.0);
    let o = doc.top_level_nodes()[0];
    doc.set_node_name(o, Some("Part 1".into())).unwrap();
    let bytes = export(&doc, Target::ByContent, env).unwrap().bytes;
    // What the file reads back as, so that only the rename differs.
    let doc = open(&bytes).unwrap().0;
    let o = doc.top_level_nodes()[0];
    let problems = |want: &Document| {
        let mut out = Vec::new();
        check(
            "export",
            &bytes,
            Target::ByContent,
            &Want::of(want),
            &mut out,
        );
        out
    };
    assert_eq!(problems(&doc), Vec::<String>::new());
    let mut other = doc.clone();
    other.set_node_name(o, Some("Part 2".into())).unwrap();
    assert!(!problems(&other).is_empty(), "not reported");
}

// ── A placement's paint ──────────────────────────────────────

/// One placement of a boxed component, painted as given.
fn painted(material: Option<Material>) -> (Document, InstanceId) {
    let mut doc = one_board(0.0);
    let o = doc.top_level_nodes()[0];
    let (_, instance) = component(&mut doc, &[o]);
    // Both materials are in every palette, so only the paint differs.
    let id: Option<MaterialId> = material.map(|m| doc.add_material(m));
    if id.is_some() {
        doc.set_instance_material(instance, id).unwrap();
    }
    (doc, instance)
}

fn textured(mut m: Material) -> Material {
    m.texture = Some(Texture {
        image: vec![1, 2, 3],
        format: ImageFormat::Png,
        world_size: [1.0, 1.0],
    });
    m
}

#[test]
fn a_placements_lost_paint_is_a_difference() {
    let (want, _) = painted(Some(paint("Red", 200)));
    let (got, _) = painted(None);
    assert_differs(&want, &got, "painted against unpainted");
}

#[test]
fn a_placements_paint_compares_by_name_color_and_texture_flag() {
    let (want, _) = painted(Some(paint("Red", 200)));
    for (other, what) in [
        (paint("Rot", 200), "name"),
        (paint("Red", 201), "color"),
        (textured(paint("Red", 200)), "texture flag"),
    ] {
        let (got, _) = painted(Some(other));
        assert_differs(&want, &got, what);
    }
    let (same, _) = painted(Some(paint("Red", 200)));
    assert_same(&want, &same, "the same paint");
}

#[test]
fn a_hidden_placements_paint_is_compared() {
    let hidden = |r| {
        let (mut doc, i) = painted(Some(paint("Red", r)));
        doc.set_node_user_hidden(NodeId::Instance(i), true);
        doc
    };
    assert_differs(&hidden(200), &hidden(90), "hidden placement's paint");
}

#[test]
fn a_nested_placements_paint_is_compared() {
    let nested = |r| {
        let (mut doc, i) = painted(Some(paint("Red", r)));
        component(&mut doc, &[NodeId::Instance(i)]);
        doc
    };
    assert_differs(&nested(200), &nested(90), "nested placement's paint");
}

// ── A guide by kind, geometry, first tag and dash ────────────

/// The whole line through `origin` along `direction`, or the stretch of it
/// from `from` to `to`.
fn line(
    origin: Point3,
    direction: Vec3,
    from: Option<f64>,
    to: Option<f64>,
) -> (ImportGuide, &'static [&'static str]) {
    (
        ImportGuide::Line {
            origin,
            direction,
            span: GuideSpan { from, to },
            dash: GuideDash::DASHED,
            tags: Vec::new(),
        },
        &[],
    )
}

/// A document holding one guide, tagged with each of `tags` in order. Every
/// such document declares the same tags.
fn guided(guide: (ImportGuide, &[&str])) -> Document {
    let (mut guide, names) = guide;
    let paths: Vec<Vec<String>> = names.iter().map(|n| vec![n.to_string()]).collect();
    match &mut guide {
        ImportGuide::Line { tags, .. } | ImportGuide::Point { tags, .. } => *tags = paths,
    }
    let mut scene = empty_import();
    scene.tags = ["A", "B", "C"]
        .map(|n| ImportTag {
            path: vec![n.to_string()],
            hidden: false,
        })
        .into();
    scene.guides = vec![guide];
    let doc = ingest(scene);
    assert_eq!(doc.guide_ids().len(), 1, "the guide was not taken");
    doc
}

fn x() -> Vec3 {
    v(1.0, 0.0, 0.0)
}

#[test]
fn a_guide_line_is_the_same_from_any_point_and_either_direction() {
    let want = guided(line(pt(1.0, 2.0, 0.0), x(), None, None));
    for (origin, direction, what) in [
        (pt(7.5, 2.0, 0.0), x(), "another origin"),
        (pt(1.0, 2.0, 0.0), v(-1.0, 0.0, 0.0), "opposite direction"),
        (
            pt(-3.0, 2.000_009, 0.0),
            v(-1.0, 0.0, 0.0),
            "both, 9 um off",
        ),
    ] {
        let got = guided(line(origin, direction, None, None));
        assert_same(&want, &got, what);
    }
}

#[test]
fn a_parallel_or_turned_guide_line_is_a_difference() {
    let want = guided(line(pt(1.0, 2.0, 0.0), x(), None, None));
    let beside = guided(line(pt(1.0, 2.001, 0.0), x(), None, None));
    assert_differs(&want, &beside, "1 mm beside");
    let turned = guided(line(pt(1.0, 2.0, 0.0), v(1.0, 0.01, 0.0), None, None));
    assert_differs(&want, &turned, "turned");
}

#[test]
fn a_guide_segment_keeps_its_ends_whichever_end_it_is_told_from() {
    let want = guided(line(pt(0.0, 0.0, 0.0), x(), Some(0.0), Some(2.0)));
    let from_the_far_end = guided(line(
        pt(2.0, 0.0, 0.0),
        v(-1.0, 0.0, 0.0),
        Some(0.0),
        Some(2.0),
    ));
    assert_same(&want, &from_the_far_end, "the same two ends");
    let from_elsewhere = guided(line(pt(-1.0, 0.0, 0.0), x(), Some(1.0), Some(3.0)));
    assert_same(&want, &from_elsewhere, "the same two ends, origin off it");
}

#[test]
fn a_guides_kind_and_ends_are_compared() {
    let o = Point3::ORIGIN;
    let segment = guided(line(o, x(), Some(0.0), Some(2.0)));
    let ray = guided(line(o, x(), Some(0.0), None));
    let whole = guided(line(o, x(), None, None));
    let longer = guided(line(o, x(), Some(0.0), Some(3.0)));
    assert_differs(&segment, &whole, "segment against line");
    assert_differs(&ray, &whole, "ray against line");
    assert_differs(&segment, &ray, "segment against ray");
    assert_differs(&segment, &longer, "another end");
}

/// A ray is not a line: turning it round is a different guide.
#[test]
fn a_guide_ray_keeps_its_direction() {
    let want = guided(line(Point3::ORIGIN, x(), Some(0.0), None));
    let turned = guided(line(Point3::ORIGIN, v(-1.0, 0.0, 0.0), Some(0.0), None));
    assert_differs(&want, &turned, "ray turned round");
}

#[test]
fn a_guide_point_is_compared_as_a_position() {
    let point = |x| {
        guided((
            ImportGuide::Point {
                position: pt(x, 0.0, 0.0),
                tags: Vec::new(),
            },
            &[],
        ))
    };
    assert_same(&point(0.0), &point(0.000_009), "9 um");
    assert_differs(&point(0.0), &point(0.000_015), "15 um");
}

#[test]
fn only_a_guides_first_tag_is_compared() {
    let tagged = |tags: &'static [&'static str]| {
        let (g, _) = line(Point3::ORIGIN, x(), None, None);
        guided((g, tags))
    };
    assert_differs(&tagged(&["A"]), &tagged(&["B"]), "first tag");
    assert_differs(&tagged(&["A"]), &tagged(&[]), "tag lost");
    assert_same(&tagged(&["A", "B"]), &tagged(&["A", "C"]), "second tag");
    assert_same(&tagged(&["A", "B"]), &tagged(&["A"]), "second tag dropped");
}

#[test]
fn a_guides_dash_is_compared() {
    let dashed = |d| {
        let (mut g, t) = line(Point3::ORIGIN, x(), None, None);
        if let ImportGuide::Line { dash, .. } = &mut g {
            *dash = d;
        }
        guided((g, t))
    };
    assert_differs(
        &dashed(GuideDash::DASHED),
        &dashed(GuideDash::DOTTED),
        "dash",
    );
}

// ── A sketch plane's sign ────────────────────────────────────

#[test]
fn guard_a_sketch_plane_is_compared_with_its_sign() {
    let drawn = |z| {
        let mut doc = Document::new();
        square(&mut doc, 0.0, 0.0, v(0.0, 0.0, z));
        doc
    };
    assert_differs(&drawn(1.0), &drawn(-1.0), "the plane faces the other way");
}

// ── A section plane is a plane ───────────────────────────────

fn cut(origin: Point3, normal: Vec3, active: bool) -> SectionPlaneState {
    SectionPlaneState {
        origin,
        normal,
        active,
    }
}

fn up() -> Vec3 {
    v(0.0, 0.0, 1.0)
}

/// A box cut by `model`, with one scene whose cut is `scene`.
fn cut_document(model: SectionPlaneState, scene: SectionPlaneState) -> Document {
    let mut doc = one_board(0.0);
    doc.set_section_plane(scene).unwrap();
    let props = SceneProps {
        section: true,
        ..SceneProps::NONE
    };
    doc.add_scene(Some("Cut".into()), props, None, None, None)
        .unwrap();
    doc.set_section_plane(model).unwrap();
    doc
}

/// Each case once as the model's cut and once as a scene's.
#[track_caller]
fn cuts(b: SectionPlaneState, differs: bool, what: &str) {
    let a = cut(pt(0.0, 0.0, 0.5), up(), true);
    let want = cut_document(a, a);
    for (got, whose) in [
        (cut_document(b, a), "model's cut"),
        (cut_document(a, b), "scene's cut"),
    ] {
        let d = diff(&want, &got);
        assert_eq!(!d.is_empty(), differs, "{whose}, {what}: {d:#?}");
    }
}

#[test]
fn a_cut_is_the_same_wherever_its_origin_lies_on_it() {
    cuts(cut(pt(3.0, -2.0, 0.5), up(), true), false, "origin slid");
}

#[test]
fn a_cut_at_another_distance_is_a_difference() {
    cuts(cut(pt(0.0, 0.0, 0.6), up(), true), true, "100 mm higher");
}

#[test]
fn a_cut_facing_the_other_way_is_a_difference() {
    cuts(
        cut(pt(0.0, 0.0, 0.5), v(0.0, 0.0, -1.0), true),
        true,
        "flipped",
    );
}

#[test]
fn a_cut_switched_off_is_a_difference() {
    cuts(cut(pt(0.0, 0.0, 0.5), up(), false), true, "inactive");
}
