//! Specs for the tag-path screen an import applies to guides, sketches and
//! annotations: a dropped path is reported by entity (and path), and a
//! whitespace-only segment is treated like an empty one, matching
//! `rename_tag`.

use kernel::{
    Anchor, Annotation, Document, DocumentError, GuideDash, GuideSpan, ImportGuide, ImportScene,
    ImportSceneExtra, ImportSketch, Plane, Point3, SkippedMesh, Vec3,
};

fn scene() -> ImportScene {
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

fn path(segs: &[&str]) -> Vec<String> {
    segs.iter().map(|s| s.to_string()).collect()
}

fn guide_point(x: f64, tags: Vec<Vec<String>>) -> ImportGuide {
    ImportGuide::Point {
        position: Point3::new(x, 0.0, 0.0),
        tags,
    }
}

fn guide_line(x: f64, tags: Vec<Vec<String>>) -> ImportGuide {
    ImportGuide::Line {
        origin: Point3::new(x, 0.0, 0.0),
        direction: Vec3::new(0.0, 1.0, 0.0),
        span: GuideSpan::INFINITE,
        dash: GuideDash::default(),
        tags,
    }
}

fn sketch(x: f64, tags: Vec<Vec<String>>) -> ImportSketch {
    ImportSketch {
        plane: Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        def: None,
        group: None,
        tags,
        segments: vec![[Point3::new(x, 0.0, 0.0), Point3::new(x + 1.0, 0.0, 0.0)]],
        curves: Vec::new(),
        filled: Vec::new(),
        imported: false,
    }
}

fn note(x: f64) -> Annotation {
    Annotation::LeaderText {
        anchor: Anchor {
            node: None,
            point: Point3::new(x, 0.0, 0.0),
        },
        offset: Vec3::new(0.0, 0.0, 1.0),
        text: format!("note {x}"),
    }
}

fn tag_lines(skipped: &[SkippedMesh]) -> Vec<&SkippedMesh> {
    skipped
        .iter()
        .filter(|s| s.reason.contains("tag"))
        .collect()
}

/// The names of the tag-related skip lines are pairwise distinct.
fn assert_distinct(lines: &[&SkippedMesh], want: usize) {
    assert_eq!(lines.len(), want, "one line per bad path: {}", {
        lines
            .iter()
            .map(|s| format!("{} / {}", s.name, s.reason))
            .collect::<Vec<_>>()
            .join("; ")
    });
    let mut names: Vec<&str> = lines.iter().map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), want, "each line names its own entity");
}

#[test]
fn two_sketches_with_bad_tags_give_two_distinguishable_lines() {
    let mut s = scene();
    s.extra.sketches = vec![
        sketch(0.0, vec![path(&["A", ""])]),
        sketch(5.0, vec![path(&["B", ""])]),
    ];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    assert_eq!(doc.sketch_ids().len(), 2, "the sketches are kept");
    assert_distinct(&tag_lines(&report.skipped), 2);
}

#[test]
fn two_guides_with_bad_tags_give_two_distinguishable_lines() {
    let mut s = scene();
    s.guides = vec![
        guide_point(0.0, vec![path(&[""])]),
        guide_line(5.0, vec![path(&["B", ""])]),
    ];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    assert_distinct(&tag_lines(&report.skipped), 2);
}

#[test]
fn two_annotations_with_bad_tags_give_two_distinguishable_lines() {
    let mut s = scene();
    s.extra.annotations = vec![note(0.0), note(1.0)];
    s.extra.annotation_tags = vec![vec![path(&["A", ""])], vec![path(&["B", ""])]];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    assert_eq!(doc.annotation_ids().len(), 2, "the annotations are kept");
    assert_distinct(&tag_lines(&report.skipped), 2);
}

#[test]
fn a_skip_line_carries_the_bad_path() {
    let mut s = scene();
    s.extra.sketches = vec![sketch(0.0, vec![path(&["Floor", "  "])])];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    let lines = tag_lines(&report.skipped);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].name.contains("Floor") || lines[0].reason.contains("Floor"),
        "the line names the path: {} / {}",
        lines[0].name,
        lines[0].reason
    );
}

#[test]
fn a_whitespace_only_segment_is_dropped_and_reported_on_import() {
    for bad in ["  ", "\t", " \t "] {
        let mut s = scene();
        s.extra.sketches = vec![sketch(0.0, vec![path(&["Good"]), path(&["Floor", bad])])];
        s.guides = vec![guide_point(0.0, vec![path(&["Good"]), path(&[bad])])];
        s.extra.annotations = vec![note(0.0)];
        s.extra.annotation_tags = vec![vec![path(&["Good"]), path(&["X", bad])]];
        let mut doc = Document::new();
        let (report, _) = doc.ingest(s, Vec::new()).unwrap();
        assert_eq!(
            tag_lines(&report.skipped).len(),
            3,
            "{bad:?}: sketch, guide and annotation each report: {:?}",
            report
                .skipped
                .iter()
                .map(|s| (&s.name, &s.reason))
                .collect::<Vec<_>>()
        );
        let sk = doc.sketch_ids()[0];
        assert_eq!(doc.sketch_tags(sk), [path(&["Good"])], "{bad:?}");
        let an = doc.annotation_ids()[0];
        assert_eq!(doc.annotation_tags(an), [path(&["Good"])], "{bad:?}");
        let g = doc.guide_ids()[0];
        assert_eq!(doc.guide_tags(g), [path(&["Good"])], "{bad:?}");
    }
}

#[test]
fn an_empty_segment_or_empty_path_is_still_dropped_and_reported() {
    let mut s = scene();
    s.extra.sketches = vec![sketch(0.0, vec![path(&["Good"]), path(&["Floor", ""])])];
    s.guides = vec![guide_point(0.0, vec![path(&["Good"]), Vec::new()])];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    assert_eq!(tag_lines(&report.skipped).len(), 2);
    assert_eq!(doc.sketch_tags(doc.sketch_ids()[0]), [path(&["Good"])]);
    assert_eq!(doc.guide_tags(doc.guide_ids()[0]), [path(&["Good"])]);
}

#[test]
fn rename_tag_still_refuses_a_whitespace_only_segment() {
    let mut s = scene();
    s.extra.sketches = vec![sketch(0.0, vec![path(&["Good"])])];
    s.tags = vec![kernel::ImportTag {
        path: path(&["Good"]),
        hidden: false,
    }];
    let mut doc = Document::new();
    doc.ingest(s, Vec::new()).unwrap();
    for bad in ["  ", "\t"] {
        assert_eq!(
            doc.rename_tag(&path(&["Good"]), path(&["Ok", bad])).err(),
            Some(DocumentError::InvalidTagPath),
            "{bad:?}"
        );
    }
}

// ───────────────────── round 2: registry, object tags, wording ─────────────────────

fn box_mesh(name: &str, tags: Vec<Vec<String>>) -> kernel::MeshRecipe {
    let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
    kernel::MeshRecipe {
        name: name.to_string(),
        positions: vec![
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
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
        tags,
        extra: Default::default(),
    }
}

fn dump(skipped: &[SkippedMesh]) -> String {
    skipped
        .iter()
        .map(|s| format!("[{} | {}]", s.name, s.reason))
        .collect::<Vec<_>>()
        .join(" ")
}

/// D14-1: a declared registry path with a blank or empty segment is not
/// registered (so it cannot keep a hidden flag no entity carries), and the
/// drop is reported naming the path. Good declared tags still register.
#[test]
fn a_declared_tag_with_a_blank_segment_is_not_registered_and_is_reported() {
    for bad in ["  ", "\t", ""] {
        let mut s = scene();
        s.tags = vec![
            kernel::ImportTag {
                path: path(&["Floor", bad]),
                hidden: true,
            },
            kernel::ImportTag {
                path: path(&["Good"]),
                hidden: false,
            },
        ];
        let mut doc = Document::new();
        let (report, _) = doc.ingest(s, Vec::new()).unwrap();
        let reg: Vec<Vec<String>> = doc.tag_meta().map(|(p, _)| p.to_vec()).collect();
        assert!(
            reg.contains(&path(&["Good"])),
            "{bad:?}: the good tag registers: {reg:?}"
        );
        assert!(
            !reg.contains(&path(&["Floor", bad])),
            "{bad:?}: the bad path is not registered: {reg:?}"
        );
        let hit: Vec<_> = report
            .skipped
            .iter()
            .filter(|l| l.name.contains("Floor") || l.reason.contains("Floor"))
            .collect();
        assert_eq!(
            hit.len(),
            1,
            "{bad:?}: reported once: {}",
            dump(&report.skipped)
        );
    }
}

/// D14-1: a declared registry entry with an empty path is reported too
/// (today it is dropped silently).
#[test]
fn a_declared_empty_tag_path_is_reported() {
    let mut s = scene();
    s.tags = vec![kernel::ImportTag {
        path: Vec::new(),
        hidden: false,
    }];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    assert_eq!(
        tag_lines(&report.skipped).len(),
        1,
        "{}",
        dump(&report.skipped)
    );
}

/// D14-1: an object's own tag with a blank segment is dropped from the
/// object, reported naming the object, and the object (and its good tag)
/// is kept: the same rule as guides, sketches and annotations.
/// Today the path is kept verbatim and nothing is reported.
#[test]
fn an_object_tag_with_a_blank_segment_is_dropped_reported_and_the_object_kept() {
    for bad in ["  ", "\t", ""] {
        let mut s = scene();
        s.roots = vec![kernel::ImportNode::Mesh(box_mesh(
            "wallbox",
            vec![path(&["Good"]), path(&["Floor", bad])],
        ))];
        let mut doc = Document::new();
        let (report, _) = doc.ingest(s, Vec::new()).unwrap();
        let ids = doc.live_object_ids();
        assert_eq!(ids.len(), 1, "{bad:?}: the object is kept");
        assert_eq!(
            doc.node_tags(kernel::NodeId::Object(ids[0])),
            [path(&["Good"])],
            "{bad:?}: only the good tag stays"
        );
        let hit: Vec<_> = tag_lines(&report.skipped)
            .into_iter()
            .filter(|l| l.name.contains("wallbox"))
            .collect();
        assert_eq!(
            hit.len(),
            1,
            "{bad:?}: one line names the object: {}",
            dump(&report.skipped)
        );
    }
}

/// D14-2: the reason quotes each segment, so a blank or empty segment is
/// visible, and ["A / B"] differs from ["A", "B"].
#[test]
fn the_skip_reason_quotes_each_segment() {
    let mut s = scene();
    s.extra.sketches = vec![sketch(0.0, vec![path(&["Floor", "  "])])];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    let lines = tag_lines(&report.skipped);
    assert_eq!(lines.len(), 1);
    let r = &lines[0].reason;
    assert!(r.contains("\"Floor\""), "Floor is quoted alone: {r}");
    assert!(
        r.contains("\"  \""),
        "the blank segment is quoted alone: {r}"
    );
}

#[test]
fn the_skip_reason_tells_a_slash_in_a_segment_from_two_segments() {
    let mut s = scene();
    s.extra.sketches = vec![
        sketch(0.0, vec![path(&["A / B", ""])]),
        sketch(5.0, vec![path(&["A", "B", ""])]),
    ];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    let lines = tag_lines(&report.skipped);
    assert_eq!(lines.len(), 2);
    assert_ne!(
        lines[0].reason, lines[1].reason,
        "[\"A / B\", \"\"] and [\"A\", \"B\", \"\"] print apart"
    );
    // The blank trailing segment is visible, not just trailing space.
    for l in &lines {
        assert!(
            l.reason.contains("\"\""),
            "empty segment shown: {}",
            l.reason
        );
    }
}

/// D14-3: one entity, two bad paths: two lines, and a reader can tell them
/// apart by reason even where the paths differ only in blank width.
#[test]
fn two_bad_paths_on_one_entity_are_told_apart_by_reason() {
    let mut s = scene();
    s.extra.sketches = vec![sketch(0.0, vec![path(&["A", ""]), path(&["A", "  "])])];
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    let lines = tag_lines(&report.skipped);
    assert_eq!(lines.len(), 2, "{}", dump(&report.skipped));
    // Compare with whitespace collapsed, as a reader of a toast would.
    let norm = |r: &str| r.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_ne!(
        norm(&lines[0].reason),
        norm(&lines[1].reason),
        "reasons read alike: {}",
        dump(&report.skipped)
    );
}
