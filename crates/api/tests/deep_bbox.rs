//! `entity_bbox` / `node_bbox` over a 100,000-level group chain, on a 1 MiB
//! stack (the wasm default). The query used to recurse once per level. Each
//! run re-executes this test binary as a child so a stack overflow is a
//! failing test, not an aborted run.

use api::Grant;
use api::NoHost;
use api::commands::Ctx;
use kernel::{
    DefRecipe, Document, EntityRef, ImportNode, ImportScene, MeshRecipe, NodeId, Point3, Transform,
    Vec3,
};
use std::collections::BTreeMap;

const DEPTH: usize = 100_000;
const STACK: usize = 1024 * 1024;
const CHILD_ENV: &str = "HEW_DEEP_BBOX_CHILD";

/// A box from `a` to `b`.
fn box_recipe(name: &str, a: Point3, b: Point3) -> MeshRecipe {
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            Point3::new(a.x, a.y, a.z),
            Point3::new(b.x, a.y, a.z),
            Point3::new(b.x, b.y, a.z),
            Point3::new(a.x, b.y, a.z),
            Point3::new(a.x, a.y, b.z),
            Point3::new(b.x, a.y, b.z),
            Point3::new(b.x, b.y, b.z),
            Point3::new(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// The boxes of the chain: (level, min, max). Each one alone holds one
/// face of the union's box, so a box dropped from the walk changes the
/// answer.
fn boxes() -> [(usize, Point3, Point3); 4] {
    [
        (0, Point3::new(-3.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
        (1, Point3::new(0.0, 0.0, -4.0), Point3::new(5.0, 1.0, 1.0)),
        (
            DEPTH / 2,
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 7.0, 1.0),
        ),
        (
            DEPTH - 1,
            Point3::new(0.0, -2.0, 0.0),
            Point3::new(1.0, 1.0, 9.0),
        ),
    ]
}

/// `DEPTH` nested groups, a box at the top, the next level, the middle
/// and the deepest one.
fn chain() -> ImportNode {
    let mut node: Option<ImportNode> = None;
    for level in (0..DEPTH).rev() {
        let mut children: Vec<ImportNode> = boxes()
            .into_iter()
            .filter(|b| b.0 == level)
            .map(|(_, a, b)| ImportNode::Mesh(box_recipe(&format!("box{level}"), a, b)))
            .collect();
        children.extend(node.take());
        node = Some(ImportNode::Group {
            name: format!("g{level}"),
            children,
            tags: Vec::new(),
            hidden: false,
            key: None,
            locked: false,
        });
    }
    node.unwrap()
}

fn scene(roots: Vec<ImportNode>) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: Vec::<DefRecipe>::new(),
        roots,
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

fn body() {
    let mut doc = Document::new();
    doc.ingest(scene(vec![chain()]), vec![]).unwrap();
    let top = doc
        .group_ids()
        .into_iter()
        .find(|g| doc.node_parent(NodeId::Group(*g)).is_none())
        .expect("a top group");
    // A move bakes the same shift into every box at every level.
    doc.transform_group(top, &Transform::translation(Vec3::new(10.0, 20.0, 30.0)))
        .unwrap();
    let grant = Grant::core();
    let mut host = NoHost;
    let mut tokens = BTreeMap::new();
    let mut imported = 0;
    let ctx = Ctx {
        doc: &mut doc,
        host: &mut host,
        face_tokens: &mut tokens,
        current_label: None,
        grant: &grant,
        imported_bytes: &mut imported,
    };
    let (lo, hi) = api::locate::entity_bbox(&ctx, &EntityRef::Group(top)).expect("a box");
    assert_eq!(
        (lo, hi),
        (Point3::new(7.0, 18.0, 26.0), Point3::new(15.0, 27.0, 39.0))
    );
    let nb = api::locate::node_bbox(&ctx, NodeId::Group(top)).expect("a box");
    assert_eq!(nb, (lo, hi));
}

#[test]
fn group_bbox_of_a_deep_chain_on_a_small_stack() {
    if std::env::var_os(CHILD_ENV).is_some() {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(body)
            .unwrap()
            .join()
            .expect("bbox panicked");
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "group_bbox_of_a_deep_chain_on_a_small_stack",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "child died: {}\n{}{}",
        out.status,
        stdout,
        String::from_utf8_lossy(&out.stderr)
    );
    // A test name that selects nothing exits 0 too ("running 0 tests").
    assert!(
        stdout.contains("running 1 test\n") && stdout.contains("test result: ok. 1 passed"),
        "the child did not run exactly one test:\n{stdout}"
    );
}
