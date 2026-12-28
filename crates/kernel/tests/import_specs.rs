// Test-only: the set below is an order-independent equality assertion on
// visible-object ids, not kernel output, so HashSet is fine here. Suppress the
// workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_types)]

//! Acceptance specs for `Document::ingest` (DEVELOPMENT.md rule 3).
//!
//! Tests are written stub-first per : they were un-ignored once
//! `ingest` was implemented in the same PR.

use kernel::{DefRecipe, Document, ImportNode, ImportScene, MeshRecipe, Point3, Transform};

// ─────────────────────────────────────────────────────────── helpers ─────────

/// Closed axis-aligned box as a `MeshRecipe`.
fn box_recipe(name: &str) -> MeshRecipe {
    let (a, b) = (Point3::ORIGIN, Point3::new(1.0, 1.0, 1.0));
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
            vec![0, 3, 2, 1], // bottom (−Z)
            vec![4, 5, 6, 7], // top    (+Z)
            vec![0, 1, 5, 4], // front  (−Y)
            vec![1, 2, 6, 5], // right  (+X)
            vec![2, 3, 7, 6], // back   (+Y)
            vec![3, 0, 4, 7], // left   (−X)
        ],
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// Open box (missing top face) as a `MeshRecipe`.
fn open_box_recipe(name: &str) -> MeshRecipe {
    let mut r = box_recipe(name);
    r.faces.remove(1); // remove the top face
    r.face_materials.remove(1);
    r.face_holes.remove(1);
    r
}

/// A recipe with a degenerate face (only 2 vertices — will fail `from_polygons`).
fn degenerate_recipe(name: &str) -> MeshRecipe {
    MeshRecipe {
        name: name.to_string(),
        positions: vec![Point3::ORIGIN, Point3::new(1.0, 0.0, 0.0)],
        faces: vec![vec![0, 1]], // degenerate: 2 points
        face_materials: vec![kernel::NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn empty_scene(roots: Vec<ImportNode>) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: vec![],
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

// ─────────────────────────────────────────────── specs ───────────────────────

/// Single closed-box recipe → one watertight object, nothing skipped.
#[test]
fn ingest_box_recipe_creates_one_watertight_object() {
    let mut doc = Document::new();
    let before = doc.visible_object_ids().len();

    let scene = empty_scene(vec![ImportNode::Mesh(box_recipe("box"))]);
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();

    assert_eq!(doc.visible_object_ids().len(), before + 1);
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.watertight, 1);
    assert_eq!(report.leaky, 0);
    assert!(report.skipped.is_empty());
    assert!(report.textures_missing.is_empty());
}

/// Open box recipe → leaky object present, not skipped.
#[test]
fn ingest_open_shell_is_leaky() {
    let mut doc = Document::new();
    let scene = empty_scene(vec![ImportNode::Mesh(open_box_recipe("open"))]);
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();

    assert_eq!(report.leaky, 1);
    assert_eq!(report.watertight, 0);
    assert!(report.skipped.is_empty());
    assert_eq!(doc.visible_object_ids().len(), 1);
}

/// Recipe with one good + one degenerate mesh → Ok, good created, one skipped.
#[test]
fn ingest_degenerate_mesh_is_skipped_not_fatal() {
    let mut doc = Document::new();
    let scene = empty_scene(vec![
        ImportNode::Mesh(box_recipe("good")),
        ImportNode::Mesh(degenerate_recipe("bad")),
    ]);
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();

    assert_eq!(doc.visible_object_ids().len(), 1, "good object created");
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].name, "bad");
}

/// A mesh so large its faces have no plane (a cube 1e100 m on a side: each
/// face's Newell vector overflows its length) is skipped with a reason, as
/// any mesh that cannot build is, and the document keeps a good mesh beside
/// it and still saves and reopens. A cube 1e50 m on a side imports.
#[test]
fn ingest_skips_a_mesh_too_large_for_its_face_planes() {
    let scaled = |name: &str, s: f64| {
        let mut r = box_recipe(name);
        for p in &mut r.positions {
            *p = Point3::new(p.x * s, p.y * s, p.z * s);
        }
        r
    };
    let huge = scaled("huge", 1e100);
    assert!(huge.check_builds().is_err(), "the check agrees with ingest");
    let mut doc = Document::new();
    let scene = empty_scene(vec![
        ImportNode::Mesh(box_recipe("good")),
        ImportNode::Mesh(huge),
        ImportNode::Mesh(scaled("large", 1e50)),
    ]);
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.objects_created, 2, "good and large built");
    assert_eq!(report.watertight, 2);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].name, "huge");
    assert!(
        report.skipped[0].reason.contains("degenerate"),
        "a reason a person can read: {}",
        report.skipped[0].reason
    );
    let loaded = Document::load(&doc.save()).expect("the document reopens");
    assert_eq!(loaded.visible_object_ids().len(), 2);
}

/// `MeshRecipe::check_builds` answers, without a document, exactly what
/// `ingest` does with the mesh: a mesh it builds checks `Ok`, and a mesh it
/// skips checks as the error whose text is the skip's reason — a degenerate
/// face, and a quad too small for its plane to be found (5 nm squares:
/// twice their area under 1e-12 m² and narrower than `tol::MIN_FACE_WIDTH`).
/// A box of 0.1 µm squares, which the area floor alone used to refuse, is
/// 0.1 µm wide and builds now.
#[test]
fn check_builds_agrees_with_ingest() {
    let scaled = |name: &str, k: f64| {
        let mut r = box_recipe(name);
        for p in &mut r.positions {
            *p = Point3::new(p.x * k, p.y * k, p.z * k);
        }
        r
    };
    for (recipe, builds) in [
        (box_recipe("good"), true),
        (open_box_recipe("open"), true),
        (degenerate_recipe("bad"), false),
        (scaled("tiny", 5e-9), false),
        (scaled("sub-micron", 1e-7), true),
    ] {
        let name = recipe.name.clone();
        let check = recipe.check_builds();
        let mut doc = Document::new();
        let (report, _) = doc
            .ingest(empty_scene(vec![ImportNode::Mesh(recipe)]), vec![])
            .unwrap();
        assert_eq!(check.is_ok(), builds, "{name}: {check:?}");
        match check {
            Ok(()) => assert!(report.skipped.is_empty(), "{name}"),
            Err(e) => {
                assert_eq!(report.skipped.len(), 1, "{name}");
                assert_eq!(report.skipped[0].reason, e.to_string(), "{name}");
            }
        }
    }
}

/// Multi-node recipe → ingest → undo hides all → redo brings all back.
/// Ids are stable across the cycle.
#[test]
fn ingest_is_atomic_undo_hides_all() {
    let mut doc = Document::new();

    // A scene with: one mesh root + one group containing a mesh.
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![
            ImportNode::Mesh(box_recipe("m1")),
            ImportNode::Group {
                name: "g1".to_string(),
                children: vec![ImportNode::Mesh(box_recipe("m2"))],
                tags: Vec::new(),
                hidden: false,
                key: None,
                locked: false,
            },
        ],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.objects_created, 2);
    let obj_ids: Vec<_> = doc.visible_object_ids();
    assert_eq!(obj_ids.len(), 2);
    let grp_ids: Vec<_> = doc.group_ids();
    assert_eq!(grp_ids.len(), 1);

    // Undo → all created nodes hidden.
    doc.undo().expect("undo import");
    assert_eq!(doc.visible_object_ids().len(), 0);
    assert_eq!(doc.group_ids().len(), 0);

    // Redo → all back.
    doc.redo().expect("redo import");
    assert_eq!(doc.visible_object_ids().len(), 2);
    assert_eq!(doc.group_ids().len(), 1);

    // Ids are exactly the same.
    let after_redo: std::collections::HashSet<_> = doc.visible_object_ids().into_iter().collect();
    for &oid in &obj_ids {
        assert!(after_redo.contains(&oid), "same id after redo");
    }
}

/// Pre-populated doc with one object → ingest another → both visible.
#[test]
fn ingest_merges_not_replaces() {
    let mut doc = Document::new();

    // Pre-existing object via extrude.
    let plane = kernel::Plane::from_polygon(&[
        Point3::ORIGIN,
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(plane);
    let sk = doc.sketch_mut(s).unwrap();
    sk.add_segment(Point3::ORIGIN, Point3::new(1.0, 0.0, 0.0))
        .unwrap();
    sk.add_segment(Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    sk.add_segment(Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0))
        .unwrap();
    sk.add_segment(Point3::new(0.0, 1.0, 0.0), Point3::ORIGIN)
        .unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();

    let before = doc.visible_object_ids().len();
    assert_eq!(before, 1);

    // Ingest one more.
    let scene = empty_scene(vec![ImportNode::Mesh(box_recipe("imported"))]);
    let (report, _) = doc.ingest(scene, vec![]).unwrap();

    assert_eq!(report.objects_created, 1);
    assert_eq!(doc.visible_object_ids().len(), 2);
}

/// Recipe with 2 instances of 1 def → correct component sharing.
#[test]
fn ingest_instance_shares_one_def() {
    let mut doc = Document::new();

    let scene = ImportScene {
        materials: vec![],
        defs: vec![DefRecipe::from_meshes(None, vec![box_recipe("def_mesh")])],
        roots: vec![
            ImportNode::Instance {
                def: 0,
                pose: Transform::IDENTITY,
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
            ImportNode::Instance {
                def: 0,
                pose: Transform::translation(kernel::Vec3::new(2.0, 0.0, 0.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
        ],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, _) = doc.ingest(scene, vec![]).unwrap();

    // The def member itself is created (counts in objects_created).
    assert_eq!(report.objects_created, 1);

    // Two instances placed.
    let inst_ids = doc.instance_ids();
    assert_eq!(inst_ids.len(), 2);

    // Both reference the same component.
    let cid0 = doc.instance_def(inst_ids[0]).unwrap();
    let cid1 = doc.instance_def(inst_ids[1]).unwrap();
    assert_eq!(cid0, cid1, "both instances share one def");

    // Def has exactly one member.
    let members = doc.def_members(cid0).unwrap();
    assert_eq!(members.len(), 1);
}

/// textures_missing is passed through unchanged.
#[test]
fn ingest_passes_through_textures_missing() {
    let mut doc = Document::new();
    let scene = empty_scene(vec![]);
    let missing = vec!["textures/wood.png".to_string(), "uv_map.jpg".to_string()];
    let (report, _) = doc.ingest(scene, missing.clone()).unwrap();
    assert_eq!(report.textures_missing, missing);
}

/// Ingested names land on the document records and survive a save→load round
/// trip (manifest v2). An unnamed instance resolves to its def's name.
#[test]
fn ingest_then_save_load_preserves_names() {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![DefRecipe::from_meshes(
            Some("MyComponent".to_string()),
            vec![box_recipe("def_box")],
        )],
        roots: vec![
            ImportNode::Group {
                name: "MyGroup".to_string(),
                children: vec![ImportNode::Mesh(box_recipe("MyBox"))],
                tags: Vec::new(),
                hidden: false,
                key: None,
                locked: false,
            },
            ImportNode::Instance {
                def: 0,
                pose: Transform::IDENTITY,
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
        ],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, vec![]).unwrap();

    // Names are present right after ingest.
    let assert_names = |doc: &Document| {
        let group_named = doc
            .group_ids()
            .iter()
            .any(|&g| doc.group_name(g) == Some("MyGroup"));
        assert!(group_named, "a group must be named MyGroup");

        let box_named = doc
            .visible_object_ids()
            .iter()
            .any(|&o| doc.object_name(o) == Some("MyBox"));
        assert!(box_named, "a world object must be named MyBox");

        // The instance is unnamed; its def carries the component name.
        let inst = doc.instance_ids();
        assert_eq!(inst.len(), 1, "one instance");
        assert!(
            doc.instance_name(inst[0]).is_none(),
            "instance itself unnamed"
        );
        let cid = doc.instance_def(inst[0]).unwrap();
        assert_eq!(
            doc.component_name(cid),
            Some("MyComponent"),
            "def carries the component name"
        );
    };
    assert_names(&doc);

    // Round-trip through the native file format.
    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load must succeed");
    assert_names(&loaded);
}

/// Imported construction guides ride the same atomic undo step as the
/// geometry: one undo hides them, one redo restores the same ids; degenerate
/// guide inputs are skipped and reported, never fixed up (rule 4).
#[test]
fn ingest_guides_are_atomic_with_the_import() {
    use kernel::{ImportGuide, Vec3};
    let mut doc = Document::new();

    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(box_recipe("m1"))],
        guides: vec![
            ImportGuide::Line {
                dash: kernel::GuideDash::default(),
                origin: Point3::ORIGIN,
                direction: Vec3::new(0.0, 0.0, 3.0), // non-unit: ingest normalizes
                tags: Vec::new(),
                span: kernel::GuideSpan::INFINITE,
            },
            ImportGuide::Point {
                position: Point3::new(1.0, 2.0, 3.0),
                tags: Vec::new(),
            },
            ImportGuide::Line {
                dash: kernel::GuideDash::default(),
                origin: Point3::ORIGIN,
                direction: Vec3::new(0.0, 0.0, 0.0), // degenerate: skipped + reported
                tags: Vec::new(),
                span: kernel::GuideSpan::INFINITE,
            },
        ],
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, change) = doc.ingest(scene, vec![]).unwrap();

    let guide_ids = doc.guide_ids();
    assert_eq!(guide_ids.len(), 2, "two valid guides created");
    assert_eq!(change.guides_touched.len(), 2);
    assert_eq!(
        report.skipped.len(),
        1,
        "the zero-direction guide is reported, not repaired"
    );
    assert!(report.skipped[0].reason.contains("guide"));

    // One undo removes geometry AND guides; one redo restores the same ids.
    doc.undo().expect("undo import");
    assert_eq!(doc.visible_object_ids().len(), 0);
    assert_eq!(doc.guide_ids().len(), 0);
    doc.redo().expect("redo import");
    assert_eq!(doc.visible_object_ids().len(), 1);
    assert_eq!(
        doc.guide_ids(),
        guide_ids,
        "guide ids stable across undo/redo"
    );
}

/// An `ImportNode::Instance` carrying its own name (native `.skp`
/// instance names) surfaces it as the instance's display name; `None` still
/// falls back to the definition's name.
#[test]
fn ingest_instance_own_name_wins_over_def_name() {
    let mut doc = Document::new();

    let scene = ImportScene {
        materials: vec![],
        defs: vec![DefRecipe::from_meshes(
            Some("Wall".to_string()),
            vec![box_recipe("def_mesh")],
        )],
        roots: vec![
            ImportNode::Instance {
                def: 0,
                pose: Transform::IDENTITY,
                name: Some("Front Wall".to_string()),
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
            ImportNode::Instance {
                def: 0,
                pose: Transform::translation(kernel::Vec3::new(2.0, 0.0, 0.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
        ],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, vec![]).unwrap();

    let names: Vec<Option<String>> = doc
        .instance_ids()
        .into_iter()
        .map(|iid| doc.instance_name(iid).map(str::to_string))
        .collect();
    assert!(
        names.contains(&Some("Front Wall".to_string())),
        "own instance name stored; got {names:?}"
    );
    assert!(
        names.contains(&None),
        "unnamed instance stays None (UI falls back to the def name); got {names:?}"
    );
}

// ───────────────────────────── nested definitions (docs/design v15) ──────────

/// A definition whose children include an `Instance` of another definition
/// builds a real nested def: the inner instance is definition-owned, the
/// expansion walks through it, and the document round-trips at v15.
#[test]
fn ingest_builds_nested_definitions() {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![
            // Outer FIRST in recipe order but referencing def 1 — build
            // order must not care about recipe order.
            DefRecipe {
                name: Some("Outer".to_string()),
                children: vec![
                    ImportNode::Mesh(box_recipe("outer_body")),
                    ImportNode::Instance {
                        def: 1,
                        pose: Transform::translation(kernel::Vec3::new(2.0, 0.0, 0.0)),
                        name: None,
                        tags: Vec::new(),
                        hidden: false,
                        key: None,
                        material: None,
                    },
                ],
                locked: false,
            },
            DefRecipe::from_meshes(Some("Inner".to_string()), vec![box_recipe("inner_body")]),
        ],
        roots: vec![ImportNode::Instance {
            def: 0,
            pose: Transform::translation(kernel::Vec3::new(10.0, 0.0, 0.0)),
            name: None,
            tags: Vec::new(),
            hidden: false,
            key: None,
            material: None,
        }],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.objects_created, 2);
    assert!(report.skipped.is_empty());

    // One world instance; the nested one is definition-owned, not a root.
    assert_eq!(doc.instance_ids().len(), 1);
    let world = doc.instance_ids()[0];
    let placements = doc.expanded_placements();
    assert_eq!(
        placements.len(),
        2,
        "outer body + inner body through nesting"
    );
    assert!(placements.iter().all(|(_, _, outer)| *outer == world));
    // The inner body's composed pose carries both translations.
    assert!(placements.iter().any(|(_, pose, _)| {
        pose.apply_point(Point3::ORIGIN)
            .approx_eq(Point3::new(12.0, 0.0, 0.0), 1e-9)
    }));

    // Round trip: the first organically-built nested document.
    let bytes = doc.save();
    let re = Document::load(&bytes).expect("nested ingest round-trips");
    assert_eq!(re.save(), bytes);
    assert_eq!(re.expanded_placements().len(), 2);
}

/// A cyclic definition recipe is refused typed, before any mutation.
#[test]
fn ingest_refuses_cyclic_definition_recipes() {
    let inst = |def: usize| ImportNode::Instance {
        def,
        pose: Transform::IDENTITY,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    };
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![
            DefRecipe {
                name: None,
                children: vec![ImportNode::Mesh(box_recipe("a")), inst(1)],
                locked: false,
            },
            DefRecipe {
                name: None,
                children: vec![ImportNode::Mesh(box_recipe("b")), inst(0)],
                locked: false,
            },
        ],
        roots: vec![],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    assert!(matches!(
        doc.ingest(scene, vec![]),
        Err(kernel::DocumentError::ComponentCycle)
    ));
    // Refused before any mutation: the document is untouched.
    assert!(doc.component_ids().is_empty());
    assert_eq!(doc.visible_object_ids().len(), 0);
}

/// A nested instance whose target definition ends up empty (every mesh
/// rejected) is skipped like a world instance would be — never a dangling
/// reference.
#[test]
fn ingest_skips_nested_instances_of_failed_defs() {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![
            DefRecipe {
                name: Some("Outer".to_string()),
                children: vec![
                    ImportNode::Mesh(box_recipe("outer_body")),
                    ImportNode::Instance {
                        def: 1,
                        pose: Transform::IDENTITY,
                        name: None,
                        tags: Vec::new(),
                        hidden: false,
                        key: None,
                        material: None,
                    },
                ],
                locked: false,
            },
            DefRecipe::from_meshes(Some("Broken".to_string()), vec![degenerate_recipe("bad")]),
        ],
        roots: vec![ImportNode::Instance {
            def: 0,
            pose: Transform::IDENTITY,
            name: None,
            tags: Vec::new(),
            hidden: false,
            key: None,
            material: None,
        }],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, _change) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.skipped.len(), 1);
    // Only Outer survives, with its one real member.
    assert_eq!(doc.component_ids().len(), 1);
    assert_eq!(doc.expanded_placements().len(), 1);
    let bytes = doc.save();
    Document::load(&bytes).expect("still a valid document");
}

/// The width bound at ingest: a recipe DAG that doubles for 21 levels
/// (2^21 placements) refuses typed BEFORE any document mutation.
#[test]
fn ingest_refuses_over_wide_definition_recipes() {
    let inst = |def: usize| ImportNode::Instance {
        def,
        pose: Transform::IDENTITY,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    };
    // defs[0] is the leaf; defs[k] holds two instances of defs[k-1].
    let mut defs = vec![DefRecipe::from_meshes(None, vec![box_recipe("leaf")])];
    for k in 1..=21 {
        defs.push(DefRecipe {
            name: None,
            children: vec![inst(k - 1), inst(k - 1)],
            locked: false,
        });
    }
    let scene = ImportScene {
        materials: vec![],
        defs,
        roots: vec![inst(21)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    assert!(matches!(
        doc.ingest(scene, vec![]),
        Err(kernel::DocumentError::ComponentExpansionExceeded)
    ));
    assert!(doc.component_ids().is_empty(), "refused before mutation");
}

// ── Scene recipes ────────────────────────────────────────────────────────────

#[test]
fn ingest_creates_scenes_from_recipes_keyed_to_the_nodes_it_makes() {
    use kernel::{
        CameraProjection, CameraState, ImportSceneRecipe, ImportTag, Point3, SectionPlaneState,
        Vec3,
    };
    let camera = |x: f64| {
        CameraState::framed(
            CameraProjection::Perspective,
            35.0,
            Point3::new(x, -5.0, 3.0),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        )
    };
    let section = SectionPlaneState {
        origin: Point3::new(0.0, 0.0, 0.5),
        normal: Vec3::new(0.0, 0.0, -1.0),
        active: true,
    };
    let make = || ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![
            ImportNode::Group {
                name: "roof".into(),
                children: vec![ImportNode::Mesh(box_recipe("roof-box"))],
                tags: vec![],
                hidden: false,
                key: Some(7),
                locked: false,
            },
            ImportNode::Mesh(box_recipe("floor")),
        ],
        guides: vec![],
        tags: vec![ImportTag {
            path: vec!["Trees".into()],
            hidden: false,
        }],
        camera: Some(camera(10.0)),
        scenes: vec![
            ImportSceneRecipe {
                view_style: None,
                transition_s: None,
                delay_s: None,
                name: "Plan".into(),
                description: "cut".into(),
                camera: Some(camera(1.0)),
                // 7 = the roof group; 99 names nothing Hew makes a node for
                hidden_keys: Some(vec![7, 99]),
                hidden_tags: Some(vec![vec!["Trees".into()], vec!["Missing".into()]]),
                section: Some(Some(section)),
                display: None,
            },
            ImportSceneRecipe {
                view_style: None,
                transition_s: None,
                delay_s: None,
                name: "Plan".into(),
                description: String::new(),
                camera: None,
                hidden_keys: None,
                hidden_tags: None,
                section: None,
                display: None,
            },
        ],
        section: Some(section),
        view_style: None,
        extra: Default::default(),
        geo: None,
    };

    let mut doc = Document::new();
    doc.ingest(make(), vec![]).unwrap();
    // The saved view and its section cut land in the empty document.
    assert!(same_view(doc.camera_state(), camera(10.0)));
    let scenes = doc.scenes();
    assert_eq!(scenes.len(), 2);
    let plan = &scenes[0];
    assert_eq!(plan.name, "Plan");
    assert_eq!(plan.description, "cut");
    assert!(same_view(plan.camera, camera(1.0)));
    assert_eq!(plan.section, Some(Some(section)));
    let hidden = plan.hidden_nodes.as_ref().expect("captured");
    assert_eq!(
        hidden.len(),
        1,
        "key 7 resolved to the roof group; 99 dropped"
    );
    let roof_sid = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            kernel::NodeId::Group(g) => doc.sid_of(&kernel::EntityRef::Group(g)),
            _ => None,
        })
        .unwrap();
    assert!(hidden.contains(&roof_sid));
    let tags = plan.hidden_tags.as_ref().expect("captured");
    assert_eq!(
        tags.len(),
        1,
        "the declared tag resolved; the unknown path dropped"
    );
    // Duplicate names get a suffix; uncaptured properties stay None.
    let second = &scenes[1];
    assert_eq!(second.name, "Plan (2)");
    assert!(
        second.camera.is_none() && second.hidden_nodes.is_none() && second.hidden_tags.is_none()
    );
    assert!(second.section.is_none());

    // A second import into the now non-empty document keeps the camera.
    doc.ingest(make(), vec![]).unwrap();
    assert!(same_view(doc.camera_state(), camera(10.0)));
    assert_eq!(doc.scenes().len(), 4);
    assert_eq!(doc.scenes()[2].name, "Plan (3)");
}

/// A SketchUp camera's target says only where it looks: the file's may sit
/// a hand's width from the eye or in mid-air. Ingest moves it to where the
/// view line meets the model (the file camera and every scene's), keeping
/// the eye and direction and re-measuring a perspective view's height
/// there; with nothing on the view line it lands at the depth of the
/// model's center, and with no model at all it stays.
#[test]
fn ingest_puts_a_file_cameras_target_on_the_model() {
    use kernel::{CameraProjection, CameraState, ImportSceneRecipe, ImportTag, Point3, Vec3};
    // Looking straight down at the unit box from 10 m up, target 0.2 m away.
    let down = CameraState::framed(
        CameraProjection::Perspective,
        35.0,
        Point3::new(0.5, 0.5, 10.0),
        Point3::new(0.5, 0.5, 9.8),
        Vec3::new(0.0, 1.0, 0.0),
    );
    // Looking past the box: nothing on the line, the center's depth it is.
    let past = CameraState::framed(
        CameraProjection::Parallel,
        35.0,
        Point3::new(-5.0, 0.5, 0.5),
        Point3::new(-4.0, 0.5, 2.5),
        Vec3::new(0.0, 0.0, 1.0),
    );
    let recipe = |cam: CameraState, name: &str| ImportSceneRecipe {
        view_style: None,
        transition_s: None,
        delay_s: None,
        name: name.into(),
        description: String::new(),
        camera: Some(cam),
        hidden_keys: None,
        hidden_tags: None,
        section: None,
        display: None,
    };
    // A second box, hidden by its tag, sits right above the first on the
    // way down: what is not on view is not what the camera looks at.
    let scene = ImportScene {
        materials: vec![],
        defs: vec![kernel::DefRecipe {
            name: Some("hidden box".into()),
            children: vec![ImportNode::Mesh(box_recipe("hidden"))],
            locked: false,
        }],
        roots: vec![
            ImportNode::Mesh(box_recipe("box")),
            ImportNode::Instance {
                def: 0,
                pose: kernel::Transform::translation(Vec3::new(0.0, 0.0, 2.0)),
                name: None,
                tags: vec![vec!["Hidden".into()]],
                hidden: false,
                key: None,
                material: None,
            },
        ],
        guides: vec![],
        tags: vec![ImportTag {
            path: vec!["Hidden".into()],
            hidden: true,
        }],
        camera: Some(down),
        scenes: vec![recipe(down, "Down"), recipe(past, "Past")],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).unwrap();
    let cam = doc.camera_state().expect("adopted");
    assert!((cam.eye - down.eye).length() < 1e-9, "the eye stays");
    assert!(
        (cam.target.z - 1.0).abs() < 1e-9,
        "on the box's top: {:?}",
        cam.target
    );
    assert!(
        (cam.parallel_height - CameraState::height_at_target(cam.eye, cam.target, 35.0)).abs()
            < 1e-9,
        "the height is re-measured at the new target"
    );
    let scenes = doc.scenes();
    let s_down = scenes
        .iter()
        .find(|s| s.name == "Down")
        .unwrap()
        .camera
        .unwrap();
    assert!((s_down.target.z - 1.0).abs() < 1e-9);
    let s_past = scenes
        .iter()
        .find(|s| s.name == "Past")
        .unwrap()
        .camera
        .unwrap();
    let dir = (past.target - past.eye).normalized().unwrap();
    // (The hidden box is not among the model the center is taken from.)
    let expect = (Point3::new(0.5, 0.5, 0.5) - past.eye).dot(dir);
    assert!(
        ((s_past.target - s_past.eye).length() - expect).abs() < 1e-9,
        "the center's depth: {:?}",
        s_past.target
    );
    assert!(
        (s_past.parallel_height - past.parallel_height).abs() < 1e-12,
        "a parallel view keeps its height"
    );

    // No model: the camera is left as the file has it.
    let empty = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![],
        guides: vec![],
        tags: vec![],
        camera: Some(down),
        scenes: vec![],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(empty, vec![]).unwrap();
    assert_eq!(doc.camera_state().unwrap().target, down.target);
}

/// The view `a` is the file's `b`: same eye, direction, up and lens. (The
/// target's depth is Hew's own — ingest moves it onto the model.)
fn same_view(a: Option<kernel::CameraState>, b: kernel::CameraState) -> bool {
    let Some(a) = a else { return false };
    let da = (a.target - a.eye).normalized().unwrap();
    let db = (b.target - b.eye).normalized().unwrap();
    a.projection == b.projection
        && a.fov_deg == b.fov_deg
        && (a.eye - b.eye).length() < 1e-9
        && (a.up - b.up).length() < 1e-9
        && (da - db).length() < 1e-9
}

// ───────────────────────────────────────────── an import built in steps ──────

/// An import built a few items at a time is the import built at once, and
/// says how far it has come: the definitions first (a definition that
/// places another builds after it), then the top-level nodes. Undo takes
/// the stepped import out whole, as it does the one built at once.
#[test]
fn an_import_built_in_steps_is_the_import_built_at_once() {
    use kernel::{DefRecipe, IngestProgress, Vec3};
    let scene = || ImportScene {
        materials: vec![],
        defs: vec![
            DefRecipe {
                name: Some("table".into()),
                children: vec![
                    ImportNode::Mesh(box_recipe("top")),
                    ImportNode::Instance {
                        def: 1,
                        pose: Transform::translation(Vec3::new(0.0, 0.0, -1.0)),
                        name: None,
                        tags: Vec::new(),
                        hidden: false,
                        key: None,
                        material: None,
                    },
                ],
                locked: false,
            },
            DefRecipe {
                name: Some("leg".into()),
                children: vec![ImportNode::Mesh(box_recipe("leg"))],
                locked: false,
            },
        ],
        roots: vec![
            ImportNode::Mesh(box_recipe("floor")),
            ImportNode::Group {
                name: "shelf".into(),
                children: vec![ImportNode::Mesh(box_recipe("board"))],
                tags: Vec::new(),
                hidden: false,
                key: None,
                locked: false,
            },
            ImportNode::Instance {
                def: 0,
                pose: Transform::translation(Vec3::new(3.0, 0.0, 1.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
        ],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut at_once = Document::new();
    let (report_once, _) = at_once.ingest(scene(), vec![]).unwrap();

    let mut stepped = Document::new();
    let mut job = stepped.ingest_begin(scene(), vec![]).unwrap();
    assert_eq!(job.progress(), IngestProgress { done: 0, total: 5 });
    assert!(!job.progress().finished());
    let mut seen = Vec::new();
    loop {
        let p = stepped.ingest_step(&mut job, 1);
        seen.push(p.done);
        assert_eq!(p.total, 5);
        if p.finished() {
            break;
        }
    }
    assert_eq!(
        seen,
        vec![1, 2, 3, 4, 5],
        "one item per step, every step counted"
    );
    // A step past the end builds nothing more.
    assert_eq!(
        stepped.ingest_step(&mut job, 1),
        IngestProgress { done: 5, total: 5 }
    );
    let (report_stepped, _) = stepped.ingest_finish(job);

    assert_eq!(report_stepped.objects_created, report_once.objects_created);
    assert_eq!(
        report_stepped.objects_created, 4,
        "floor, board, and the table's own two"
    );
    assert_eq!(stepped.state_hash(), at_once.state_hash());
    stepped.undo().expect("undo the import");
    assert_eq!(stepped.visible_object_ids().len(), 0);
    stepped.redo().expect("redo the import");
    assert_eq!(stepped.state_hash(), at_once.state_hash());
}

/// Finishing an import that was never stepped builds everything first.
#[test]
fn finishing_an_unstepped_import_builds_it_whole() {
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![
            ImportNode::Mesh(box_recipe("a")),
            ImportNode::Mesh(box_recipe("b")),
        ],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    let job = doc.ingest_begin(scene, vec![]).unwrap();
    let (report, _) = doc.ingest_finish(job);
    assert_eq!(report.objects_created, 2);
    assert_eq!(doc.visible_object_ids().len(), 2);
}

// ───────────────────────────────────────────────────────────── locks ─────────

/// OW-1: a recipe's locks land on the records `ingest` builds. A lock is a
/// shape's: an Object's or a Group's own, a definition's for every
/// placement of it. Undo of the import takes it all away and redo brings
/// it back locked.
#[test]
fn ingest_builds_locked_objects_groups_and_definitions() {
    use kernel::NodeId;
    let mut locked_mesh = box_recipe("Pinned");
    locked_mesh.extra.locked = true;
    let mut scene = empty_scene(vec![
        ImportNode::Mesh(locked_mesh),
        ImportNode::Mesh(box_recipe("Free")),
        ImportNode::Group {
            name: "Shed".into(),
            children: vec![ImportNode::Mesh(box_recipe("Wall"))],
            tags: Vec::new(),
            hidden: false,
            locked: true,
            key: None,
        },
        ImportNode::Instance {
            def: 0,
            pose: Transform::IDENTITY,
            name: None,
            tags: Vec::new(),
            hidden: false,
            key: None,
            material: None,
        },
        ImportNode::Instance {
            def: 0,
            pose: Transform::translation(kernel::Vec3::new(3.0, 0.0, 0.0)),
            name: None,
            tags: Vec::new(),
            hidden: false,
            key: None,
            material: None,
        },
    ]);
    scene.defs = vec![DefRecipe {
        name: Some("Window".into()),
        children: vec![ImportNode::Mesh(box_recipe("Pane"))],
        locked: true,
    }];
    let mut doc = Document::new();
    let before = doc.state_hash();
    let (report, _) = doc.ingest(scene, Vec::new()).unwrap();
    let def = report.defs[0].unwrap();

    let check = |doc: &Document| {
        let nodes = doc.top_level_nodes();
        let named = |n: &NodeId| match *n {
            NodeId::Object(o) => doc.object_name(o).map(str::to_string),
            NodeId::Group(g) => doc.group_name(g).map(str::to_string),
            NodeId::Instance(_) => None,
        };
        let by_name = |name: &str| {
            *nodes
                .iter()
                .find(|n| named(n).as_deref() == Some(name))
                .unwrap()
        };
        assert!(doc.node_locked(by_name("Pinned")));
        assert!(!doc.node_locked(by_name("Free")));
        let shed = by_name("Shed");
        assert!(doc.node_locked(shed));
        // A member of a locked group is frozen by it, not locked itself.
        let NodeId::Group(g) = shed else {
            unreachable!()
        };
        let wall = doc.group_members(g).unwrap()[0];
        assert!(!doc.node_locked(wall));
        assert_eq!(doc.node_frozen(wall), Some(shed));
        assert!(doc.component_locked(def));
        let copies: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| matches!(n, NodeId::Instance(_)))
            .collect();
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().all(|&c| doc.node_locked(c)));
    };
    check(&doc);
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo takes the import away");
    doc.redo().unwrap();
    assert_eq!(
        doc.state_hash(),
        after,
        "redo brings it back, locks and all"
    );
    check(&doc);
}

/// OW-1: a linked set's root member never carries a lock of its own. A
/// recipe that puts one there (a `.skp` Hew wrote, its set's member group
/// locked in SketchUp) has it hoisted onto the definition, as the loader
/// does, and the document passes its invariants.
#[test]
fn ingest_hoists_a_linked_sets_root_member_lock_onto_the_set() {
    use kernel::{AttrDict, AttrValue, ImportAttrTarget, NodeId};
    let mut member = box_recipe("Leg");
    member.extra.locked = true;
    let place = |x: f64| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(kernel::Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    };
    let mut scene = empty_scene(vec![place(0.0), place(2.0)]);
    scene.defs = vec![DefRecipe {
        name: Some("Leg".into()),
        children: vec![ImportNode::Mesh(member)],
        locked: false,
    }];
    let mut linked = AttrDict::new();
    linked
        .entry(kernel::HEW_ATTR_NS.to_string())
        .or_default()
        .insert(kernel::LINKED_ATTR_KEY.to_string(), AttrValue::Bool(true));
    scene.extra.attrs = vec![(ImportAttrTarget::Def(0), linked)];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).unwrap();
    let def = report.defs[0].unwrap();
    assert!(doc.is_linked_set(def));
    assert!(doc.component_locked(def), "the set is locked");
    let member = doc.def_member_nodes(def).unwrap()[0];
    assert!(matches!(member, NodeId::Object(_)), "{member:?}");
    assert!(
        !doc.node_locked(member),
        "the root member's own lock moved onto the set"
    );
    for n in doc.top_level_nodes() {
        assert!(doc.node_locked(n), "every placement of the set is locked");
    }
    // The same member in a definition that is not a linked set keeps its
    // own lock: it is a locked part of a free component.
    let mut member = box_recipe("Knob");
    member.extra.locked = true;
    let mut scene = empty_scene(vec![place(0.0)]);
    scene.defs = vec![DefRecipe {
        name: Some("Drawer".into()),
        children: vec![ImportNode::Mesh(member)],
        locked: false,
    }];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).unwrap();
    let def = report.defs[0].unwrap();
    assert!(!doc.component_locked(def));
    assert!(doc.node_locked(doc.def_member_nodes(def).unwrap()[0]));
}

/// A doubling recipe over one leaf, which is a box or, with `drawing`, one
/// drawn line and nothing else: `defs[k]` places `2^k` leaves, and `roots`
/// places the levels named.
fn doubling_scene(drawing: bool, levels: usize, roots: &[usize]) -> ImportScene {
    let inst = |def: usize| ImportNode::Instance {
        def,
        pose: Transform::IDENTITY,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    };
    let mut defs = vec![DefRecipe {
        name: None,
        children: Vec::new(),
        locked: false,
    }];
    if !drawing {
        defs[0] = DefRecipe::from_meshes(None, vec![box_recipe("leaf")]);
    }
    for k in 1..=levels {
        defs.push(DefRecipe {
            name: None,
            children: vec![inst(k - 1), inst(k - 1)],
            locked: false,
        });
    }
    let mut extra = kernel::ImportSceneExtra::default();
    if drawing {
        extra.sketches.push(kernel::ImportSketch {
            plane: kernel::Plane::from_polygon(&[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ])
            .expect("ground"),
            def: Some(0),
            group: None,
            segments: vec![[Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)]],
            curves: Vec::new(),
            filled: Vec::new(),
            tags: Vec::new(),
            imported: false,
        });
    }
    ImportScene {
        materials: vec![],
        defs,
        roots: roots.iter().map(|&k| inst(k)).collect(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra,
        geo: None,
    }
}

/// The ingest width bound, over the whole scene and per definition: each
/// scene past it is refused before any mutation.
fn over_wide_recipes_are_refused(drawing: bool) {
    // 2 x 2^19 in the world; then one unplaced definition of 2^20.
    for scene in [
        doubling_scene(drawing, 19, &[19, 19]),
        doubling_scene(drawing, 20, &[0]),
    ] {
        let mut doc = Document::new();
        assert!(matches!(
            doc.ingest(scene, vec![]),
            Err(kernel::DocumentError::ComponentExpansionExceeded)
        ));
        assert!(doc.component_ids().is_empty(), "refused before mutation");
    }
}

#[test]
fn ingest_refuses_over_wide_recipes_of_solids() {
    over_wide_recipes_are_refused(false);
}

#[test]
fn ingest_refuses_over_wide_recipes_of_drawings() {
    over_wide_recipes_are_refused(true);
}

#[test]
fn ingest_counts_drawings_within_the_bound() {
    let mut doc = Document::new();
    doc.ingest(doubling_scene(true, 19, &[19]), vec![])
        .expect("within the bound");
    assert_eq!(doc.expanded_total(), 1 << 19);
    Document::load(&doc.save()).expect("and it reopens");
}

// ─────────────────────────────────────── very deep nesting ───────────────────

/// A chain of `depth` nested groups, each the only child of the one above,
/// with a box in the top group, one in the middle and one in the deepest.
/// Built from the inside out, with no recursion of its own.
fn group_chain(depth: usize) -> ImportNode {
    let marks = [0, depth / 2, depth - 1];
    let mut node: Option<ImportNode> = None;
    for level in (0..depth).rev() {
        let mut children = Vec::new();
        if marks.contains(&level) {
            children.push(ImportNode::Mesh(box_recipe(&format!("box{level}"))));
        }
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
    node.expect("depth is at least one")
}

fn deep_world_groups(depth: usize) {
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(empty_scene(vec![group_chain(depth)]), vec![])
        .unwrap();
    assert_eq!(report.objects_created, 3, "depth {depth}: objects");
    assert_eq!(doc.group_ids().len(), depth, "depth {depth}: groups");
    assert_eq!(doc.visible_object_ids().len(), 3);
}

fn deep_definition_groups(depth: usize) {
    let mut scene = empty_scene(vec![ImportNode::Instance {
        def: 0,
        pose: Transform::IDENTITY,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }]);
    scene.defs = vec![DefRecipe {
        name: Some("Deep".into()),
        children: vec![group_chain(depth)],
        locked: false,
    }];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.objects_created, 3, "depth {depth}: objects");
    assert!(report.defs[0].is_some(), "depth {depth}: definition built");
}

#[test]
fn ingest_nests_world_groups_200_levels() {
    deep_world_groups(200);
}
#[test]
fn ingest_nests_world_groups_5000_levels() {
    deep_world_groups(5_000);
}
#[test]
fn ingest_nests_world_groups_100000_levels() {
    deep_world_groups(100_000);
}
#[test]
fn ingest_nests_definition_groups_200_levels() {
    deep_definition_groups(200);
}
#[test]
fn ingest_nests_definition_groups_5000_levels() {
    deep_definition_groups(5_000);
}
#[test]
fn ingest_nests_definition_groups_100000_levels() {
    deep_definition_groups(100_000);
}

/// One 4 x 4 face with the given holes, over the outer ring 0..4 and
/// `extra` points from index 4 up.
fn holed_square(extra: &[(f64, f64)], holes: Vec<Vec<usize>>) -> MeshRecipe {
    let positions = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]
        .iter()
        .chain(extra)
        .map(|&(x, y)| Point3::new(x, y, 0.0))
        .collect();
    MeshRecipe {
        name: "plate".to_string(),
        positions,
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![kernel::NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![holes],
        base_material: kernel::NO_MATERIAL,
        ..Default::default()
    }
}

/// The recipe ingested, saved and loaded again, and what the build did to
/// its holes.
fn reopened(recipe: MeshRecipe) -> (Document, kernel::HoleRepairs) {
    assert_eq!(recipe.check_builds(), Ok(()));
    let repairs = recipe.hole_repairs();
    let scene = empty_scene(vec![ImportNode::Mesh(recipe)]);
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingests");
    assert!(report.skipped.is_empty());
    let doc = Document::load(&doc.save()).expect("the saved document reopens");
    (doc, repairs)
}

/// The one Object of `doc`.
fn only_object(doc: &Document) -> &kernel::Object {
    doc.object(doc.visible_object_ids()[0]).expect("live")
}

/// Loop count, and the vertex count.
fn loops_and_vertices(doc: &Document) -> (usize, usize) {
    let obj = only_object(doc);
    (obj.loops().len(), obj.vertices().len())
}

fn repairs(joined: usize, parted: usize, faces_left_out: usize) -> kernel::HoleRepairs {
    kernel::HoleRepairs {
        joined,
        parted,
        faces_left_out,
        ..kernel::HoleRepairs::default()
    }
}

/// One face cut into pieces by its one hole.
fn one_face_cut() -> kernel::HoleRepairs {
    kernel::HoleRepairs {
        joined_in_cut_faces: 1,
        faces_cut: 1,
        ..repairs(1, 0, 0)
    }
}

#[test]
fn a_hole_sharing_an_edge_with_its_faces_outer_ring_joins_it() {
    let (doc, did) = reopened(holed_square(&[(1.0, 1.0)], vec![vec![1, 0, 4]]));
    assert_eq!(loops_and_vertices(&doc), (1, 5));
    assert_eq!(did, repairs(1, 0, 0));
}

#[test]
fn a_hole_sharing_two_edges_with_its_faces_outer_ring_joins_it() {
    // The corner at 1 cut off by a hole running along both its sides: the
    // corner is in no loop any more, so it goes.
    let (doc, did) = reopened(holed_square(&[], vec![vec![2, 1, 0]]));
    assert_eq!(loops_and_vertices(&doc), (1, 3));
    assert_eq!(did, repairs(1, 0, 0));
}

#[test]
fn two_holes_of_one_face_sharing_an_edge_join() {
    let (doc, did) = reopened(holed_square(
        &[(1.0, 1.0), (1.0, 3.0), (3.0, 3.0), (3.0, 1.0), (3.5, 2.0)],
        vec![vec![4, 5, 6, 7], vec![7, 6, 8]],
    ));
    assert_eq!(loops_and_vertices(&doc), (2, 9));
    assert_eq!(did, repairs(1, 0, 0));
}

/// A 4 x 4 x 2 box with a prism notch cut out of its top, the notch's top
/// edge being the whole front top edge.
fn notched_box() -> MeshRecipe {
    let positions = [
        (0.0, 0.0, 2.0),
        (4.0, 0.0, 2.0),
        (4.0, 4.0, 2.0),
        (0.0, 4.0, 2.0),
        (2.0, 1.0, 2.0),
        (0.0, 0.0, 0.0),
        (4.0, 0.0, 0.0),
        (4.0, 4.0, 0.0),
        (0.0, 4.0, 0.0),
        (0.0, 0.0, 1.0),
        (4.0, 0.0, 1.0),
        (2.0, 1.0, 1.0),
    ];
    let faces = vec![
        vec![0, 1, 2, 3], // top, holed by the notch
        vec![8, 7, 6, 5],
        vec![5, 6, 10, 9],
        vec![6, 7, 2, 1, 10],
        vec![7, 8, 3, 2],
        vec![8, 5, 9, 0, 3],
        vec![9, 10, 11],
        vec![4, 0, 9, 11],
        vec![1, 4, 11, 10],
    ];
    let mut face_holes = vec![Vec::new(); faces.len()];
    face_holes[0] = vec![vec![1, 0, 4]];
    MeshRecipe {
        name: "notched".to_string(),
        positions: positions.map(|(x, y, z)| Point3::new(x, y, z)).to_vec(),
        face_materials: vec![kernel::NO_MATERIAL; faces.len()],
        face_uv_frames: vec![None; faces.len()],
        faces,
        face_holes,
        base_material: kernel::NO_MATERIAL,
        ..Default::default()
    }
}

#[test]
fn a_solid_notched_along_a_whole_edge_imports_watertight() {
    let (mut doc, did) = reopened(notched_box());
    assert_eq!(did, repairs(1, 0, 0));
    let obj = only_object(&doc);
    assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
    assert_eq!((obj.faces().len(), obj.vertices().len()), (9, 12));
    // Nothing is left for a Mend to weld back together.
    let id = doc.visible_object_ids()[0];
    assert!(
        doc.mend(id, &kernel::repair::MendPlan::all(1e-5)).is_err(),
        "a sound solid has nothing to mend"
    );
}

#[test]
fn a_hole_sharing_two_separate_edges_cuts_its_face_in_two() {
    // A band from the bottom side to the top one: what is left of the face
    // is two pieces, which no one loop can bound.
    let recipe = holed_square(&[(1.0, 2.0), (3.0, 2.0)], vec![vec![1, 0, 4, 3, 2, 5]]);
    let (doc, did) = reopened(recipe);
    assert_eq!(loops_and_vertices(&doc), (2, 6));
    assert_eq!(only_object(&doc).faces().len(), 2);
    assert_eq!(did, one_face_cut());
}

#[test]
fn a_hole_touching_its_faces_outline_at_two_points_cuts_it_in_two() {
    let (doc, did) = reopened(holed_square(
        &[(2.0, 1.0), (1.0, 2.0)],
        vec![vec![0, 5, 2, 4]],
    ));
    assert_eq!(only_object(&doc).faces().len(), 2);
    assert_eq!(loops_and_vertices(&doc), (2, 6));
    assert_eq!(did, one_face_cut());
}

#[test]
fn a_hole_touching_its_faces_outline_at_one_point_stays_a_hole() {
    let (doc, did) = reopened(holed_square(&[(2.0, 1.0), (1.0, 2.0)], vec![vec![0, 5, 4]]));
    assert_eq!(loops_and_vertices(&doc), (2, 6));
    assert_eq!(did, repairs(0, 0, 0));
}

/// A 4 x 4 x 2 box with a channel cut clean across its top, the top drawn as
/// the whole square with the channel's mouth as its hole.
fn channeled_box() -> MeshRecipe {
    let positions = [
        (0.0, 0.0, 2.0),
        (1.0, 0.0, 2.0),
        (3.0, 0.0, 2.0),
        (4.0, 0.0, 2.0),
        (4.0, 4.0, 2.0),
        (3.0, 4.0, 2.0),
        (1.0, 4.0, 2.0),
        (0.0, 4.0, 2.0),
        // The channel's floor.
        (1.0, 0.0, 1.0),
        (3.0, 0.0, 1.0),
        (3.0, 4.0, 1.0),
        (1.0, 4.0, 1.0),
        // The bottom.
        (0.0, 0.0, 0.0),
        (4.0, 0.0, 0.0),
        (4.0, 4.0, 0.0),
        (0.0, 4.0, 0.0),
    ];
    let faces = vec![
        vec![0, 1, 2, 3, 4, 5, 6, 7],
        vec![8, 9, 10, 11],
        vec![12, 13, 3, 2, 9, 8, 1, 0],
        vec![13, 14, 4, 3],
        vec![14, 15, 7, 6, 11, 10, 5, 4],
        vec![15, 12, 0, 7],
        vec![1, 8, 11, 6],
        vec![9, 2, 5, 10],
        vec![15, 14, 13, 12],
    ];
    let n = faces.len();
    let mut face_holes = vec![Vec::new(); n];
    face_holes[0] = vec![vec![2, 1, 6, 5]];
    MeshRecipe {
        name: "channeled".to_string(),
        positions: positions.map(|(x, y, z)| Point3::new(x, y, z)).to_vec(),
        faces,
        face_materials: vec![kernel::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes,
        base_material: kernel::NO_MATERIAL,
        ..Default::default()
    }
}

#[test]
fn a_solid_with_a_channel_clean_across_a_face_imports_watertight() {
    let mut recipe = channeled_box();
    recipe.face_materials[0] = 0;
    recipe.extra.face_back_materials = vec![kernel::NO_MATERIAL; recipe.faces.len()];
    recipe.extra.face_back_materials[0] = 0;
    let mut scene = empty_scene(vec![ImportNode::Mesh(recipe)]);
    scene.materials = vec![kernel::Material::solid(
        "red",
        kernel::Rgba8::rgb(255, 0, 0),
    )];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingests");
    assert!(report.skipped.is_empty());
    let mut doc = Document::load(&doc.save()).expect("the saved document reopens");
    let obj = only_object(&doc);
    assert_eq!(obj.watertight(), kernel::WatertightState::Watertight);
    assert_eq!((obj.faces().len(), obj.vertices().len()), (10, 16));
    // Both pieces of the top keep its paint, front and back, and only they.
    let painted = |f: &&kernel::topo::Face| f.material.is_some() && f.back_material.is_some();
    assert_eq!(obj.faces().values().filter(painted).count(), 2);
    assert_eq!(
        obj.faces()
            .values()
            .filter(|f| f.material.is_some())
            .count(),
        2
    );
    let id = doc.visible_object_ids()[0];
    assert!(
        doc.mend(id, &kernel::repair::MendPlan::all(1e-5)).is_err(),
        "a sound solid has nothing to mend"
    );
}

#[test]
fn a_face_its_holes_cover_is_left_out() {
    let nm = kernel::NO_MATERIAL;
    let covers = [
        (vec![], vec![vec![3, 2, 1, 0]]),
        (vec![], vec![vec![2, 1, 0], vec![0, 3, 2]]),
        (
            vec![(2.0, 2.0)],
            vec![vec![1, 0, 4], vec![3, 2, 4], vec![2, 1, 4], vec![0, 3, 4]],
        ),
    ];
    for (extra, holes) in covers {
        // Alone, nothing of the mesh is left to build.
        let alone = holed_square(&extra, holes.clone());
        assert_eq!(
            alone.check_builds(),
            Err(kernel::TopologyError::EmptyObject)
        );
        // Beside another face, that one keeps its own paint.
        let mut recipe = holed_square(&extra, holes);
        let first = recipe.positions.len();
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
            recipe.positions.push(Point3::new(x, y, 5.0));
        }
        recipe.faces.push(vec![first, first + 1, first + 2]);
        recipe.face_materials = vec![nm, 0];
        recipe.extra.face_back_materials = vec![nm, 0];
        recipe.face_uv_frames.push(None);
        recipe.face_holes.push(Vec::new());
        assert_eq!(recipe.hole_repairs(), repairs(0, 0, 1));
        let mut scene = empty_scene(vec![ImportNode::Mesh(recipe)]);
        scene.materials = vec![kernel::Material::solid(
            "red",
            kernel::Rgba8::rgb(255, 0, 0),
        )];
        let mut doc = Document::new();
        doc.ingest(scene, Vec::new()).expect("ingests");
        let doc = Document::load(&doc.save()).expect("the saved document reopens");
        let obj = only_object(&doc);
        assert_eq!((obj.faces().len(), obj.vertices().len()), (1, 3));
        let face = obj.faces().values().next().expect("a face");
        assert!(face.material.is_some() && face.back_material.is_some());
    }
}

#[test]
fn a_vertex_index_past_the_recipes_points_is_refused_beside_a_shared_hole_edge() {
    // One hole that joins its face, one that is built on points of its own:
    // the copies made for it are no points of the recipe.
    let shapes = [
        holed_square(&[(1.0, 1.0)], vec![vec![1, 0, 4]]),
        holed_square(&[(1.0, 2.0), (3.0, 2.0)], vec![vec![1, 0, 4, 3, 2, 5]]),
    ];
    for shape in shapes {
        for second in [[3, 2], [2, 1]] {
            let mut recipe = MeshRecipe {
                positions: shape.positions.clone(),
                faces: shape.faces.clone(),
                face_holes: shape.face_holes.clone(),
                ..Default::default()
            };
            let index = recipe.positions.len();
            recipe.faces.push(vec![second[0], second[1], index]);
            recipe.face_holes.push(Vec::new());
            assert_eq!(
                recipe.check_builds(),
                Err(kernel::TopologyError::InvalidVertexIndex { face: 1, index })
            );
        }
    }
}

#[test]
fn an_error_beside_a_parted_hole_names_the_recipes_own_points() {
    // The second face runs an edge of the hole's the way the hole does.
    let mut recipe = holed_square(&[(1.0, 2.0), (3.0, 2.0)], vec![vec![1, 0, 4, 3, 2, 5]]);
    recipe.positions.push(Point3::new(2.0, 2.0, 3.0));
    for _ in 0..2 {
        recipe.faces.push(vec![1, 5, 6]);
        recipe.face_holes.push(Vec::new());
    }
    let Err(kernel::TopologyError::NonManifoldEdge { from, to }) = recipe.check_builds() else {
        panic!("an edge run twice the same way builds");
    };
    assert!(
        from < 7 && to < 7,
        "({from}, {to}) is not an edge of the recipe"
    );
}

proptest::proptest! {
    /// A hole along any one run of a face's edges joins it: one loop, no
    /// point moved or invented, and exactly the area outside the hole.
    #[test]
    fn a_hole_along_one_run_of_edges_leaves_the_same_region(
        n in 3usize..12,
        run in 1usize..11,
        start in 0usize..12,
        turn in 0usize..13,
        apex in (-0.2f64..0.2, -0.2f64..0.2),
    ) {
        proptest::prop_assume!(run < n);
        let mut positions: Vec<Point3> = (0..n)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                Point3::new(kernel::trig::cos(a), kernel::trig::sin(a), 0.0)
            })
            .collect();
        positions.push(Point3::new(apex.0, apex.1, 0.0));
        // The run turned round, closed through the apex.
        let mut hole: Vec<usize> = (0..=run).rev().map(|k| (start + k) % n).collect();
        hole.push(n);
        let turn = turn % hole.len();
        hole.rotate_left(turn);
        let area = |ring: &[Point3]| -> f64 {
            (0..ring.len())
                .map(|k| (ring[k], ring[(k + 1) % ring.len()]))
                .map(|(p, q)| (p.x * q.y - q.x * p.y) / 2.0)
                .sum()
        };
        let of = |ids: &[usize]| ids.iter().map(|&i| positions[i]).collect::<Vec<_>>();
        let outer: Vec<usize> = (0..n).collect();
        let want = area(&of(&outer)) + area(&of(&hole));
        let recipe = MeshRecipe {
            positions: positions.clone(),
            faces: vec![outer],
            face_holes: vec![vec![hole]],
            ..Default::default()
        };
        let (doc, did) = reopened(recipe);
        proptest::prop_assert_eq!(did, repairs(1, 0, 0));
        proptest::prop_assert_eq!(loops_and_vertices(&doc), (1, n + 2 - run));
        let obj = only_object(&doc);
        let id = obj.loops().keys().next().expect("a loop");
        let ring: Vec<Point3> = obj.loop_positions(id).collect();
        proptest::prop_assert!(ring.iter().all(|p| positions.contains(p)));
        proptest::prop_assert!((area(&ring) - want).abs() < 1e-12);
    }
}

#[test]
fn very_many_holes_along_one_outline_import_in_bounded_time() {
    // Teeth along the bottom side, each touching only the outline: every join
    // walks the whole outline.
    let n = 300;
    let recipe = toothed_outline(n);
    let points = recipe.positions.len();
    // What the limit left unjoined is joined in one pass: every hole is, and
    // no point is dropped or copied.
    let (doc, did) = reopened(recipe);
    assert_eq!(did, repairs(n, 0, 0));
    assert_eq!(only_object(&doc).faces().len(), 1);
    assert_eq!(loops_and_vertices(&doc), (1, points));
}

#[test]
fn holes_the_join_limit_leaves_over_are_each_built_on_points_of_their_own() {
    // The same teeth, and a hole clear of them all. Finding the piece round
    // that hole walks the outline once more, which the limit has no room for,
    // so the one pass is given up and the teeth left over stay unjoined.
    let n = 300;
    let mut recipe = toothed_outline(n);
    let first = recipe.positions.len();
    for (x, y) in [(5000.0, 4.0), (5000.0, 5.0), (5001.0, 4.0)] {
        recipe.positions.push(Point3::new(x, y, 0.0));
    }
    recipe.face_holes[0].push(vec![first, first + 1, first + 2]);
    let points = recipe.positions.len();
    // The outline has 10,003 corners and gains one with each tooth of three:
    // joining the first k walks 10,006 k + k (k - 1) / 2 corners, which passes
    // two million at the 198th.
    let (joined, parted) = (197, 103);
    assert_eq!(joined + parted, n);
    let start = std::time::Instant::now();
    let (doc, did) = reopened(recipe);
    let took = start.elapsed();
    assert_eq!(did, repairs(joined, parted, 0));
    assert_eq!(only_object(&doc).faces().len(), 1);
    // The outline, the clear hole and each tooth left over, which has a copy
    // of one end of the edge it shares.
    assert_eq!(loops_and_vertices(&doc), (2 + parted, points + parted));
    assert!(took < std::time::Duration::from_secs(60), "took {took:?}");
}

/// A long face whose bottom side has 10,000 edges, with `n` triangular holes
/// each along one of them and touching nothing else.
fn toothed_outline(n: usize) -> MeshRecipe {
    let points = 10_000;
    let mut positions: Vec<Point3> = (0..=points)
        .map(|i| Point3::new(i as f64, 0.0, 0.0))
        .collect();
    positions.push(Point3::new(points as f64, 9.0, 0.0));
    positions.push(Point3::new(0.0, 9.0, 0.0));
    let outer = (0..positions.len()).collect();
    let mut holes = Vec::new();
    for i in 0..n {
        holes.push(vec![2 * i + 1, 2 * i, positions.len()]);
        positions.push(Point3::new(2.0 * i as f64 + 0.5, 1.0, 0.0));
    }
    MeshRecipe {
        positions,
        faces: vec![outer],
        face_holes: vec![holes],
        ..Default::default()
    }
}
