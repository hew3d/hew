//! What one import builds at most, and where it may lie.

use dae_import::limits::{Limits, MAX_PLACEMENTS};
use dae_import::{DaeScene, ImageMap, import, import_with_limits};
use kernel::{Document, ImportNode};

/// A unit cube, 12 triangles.
fn cube(id: &str) -> String {
    format!(
        "<geometry id=\"{id}\"><mesh><source id=\"{id}p\"><float_array id=\"{id}a\" count=\"24\">\
         0 0 0 1 0 0 1 1 0 0 1 0 0 0 1 1 0 1 1 1 1 0 1 1</float_array><technique_common>\
         <accessor source=\"#{id}a\" count=\"8\" stride=\"3\"><param type=\"float\"/></accessor>\
         </technique_common></source>\
         <vertices id=\"{id}v\"><input semantic=\"POSITION\" source=\"#{id}p\"/></vertices>\
         <polylist count=\"6\"><input semantic=\"VERTEX\" source=\"#{id}v\" offset=\"0\"/>\
         <vcount>4 4 4 4 4 4</vcount>\
         <p>0 3 2 1 4 5 6 7 0 1 5 4 1 2 6 5 2 3 7 6 3 0 4 7</p></polylist></mesh></geometry>"
    )
}

/// One triangle.
fn triangle(id: &str) -> String {
    format!(
        "<geometry id=\"{id}\"><mesh><source id=\"{id}p\"><float_array id=\"{id}a\" count=\"9\">\
         0 0 0 1 0 0 0 1 0</float_array><technique_common>\
         <accessor source=\"#{id}a\" count=\"3\" stride=\"3\"><param type=\"float\"/></accessor>\
         </technique_common></source>\
         <vertices id=\"{id}v\"><input semantic=\"POSITION\" source=\"#{id}p\"/></vertices>\
         <triangles count=\"1\"><input semantic=\"VERTEX\" source=\"#{id}v\" offset=\"0\"/>\
         <p>0 1 2</p></triangles></mesh></geometry>"
    )
}

fn collada(meter: &str, geometries: &str, library_nodes: &str, scene: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\
         <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\
         <asset><created>2024-01-01</created><modified>2024-01-01</modified>\
         <unit meter=\"{meter}\"/><up_axis>Z_UP</up_axis></asset>\
         <library_geometries>{geometries}</library_geometries>\
         <library_nodes>{library_nodes}</library_nodes>\
         <library_visual_scenes><visual_scene id=\"S\">{scene}</visual_scene></library_visual_scenes>\
         <scene><instance_visual_scene url=\"#S\"/></scene></COLLADA>"
    )
}

fn budget(placements: usize, triangles: u64, xml: &str) -> DaeScene {
    let limits = Limits {
        placements,
        triangles,
    };
    import_with_limits(xml.as_bytes(), &ImageMap::new(), limits).expect("imports")
}

fn run(xml: &str) -> DaeScene {
    import(xml.as_bytes(), &ImageMap::new()).expect("imports")
}

/// (meshes built, instances placed)
fn built(out: &DaeScene) -> (usize, usize) {
    let mut stack: Vec<&ImportNode> = out.scene.roots.iter().collect();
    for def in &out.scene.defs {
        stack.extend(&def.children);
    }
    let (mut meshes, mut instances) = (0, 0);
    while let Some(node) = stack.pop() {
        match node {
            ImportNode::Mesh(_) => meshes += 1,
            ImportNode::Instance { .. } => instances += 1,
            ImportNode::Group { children, .. } => stack.extend(children),
        }
    }
    (meshes, instances)
}

fn left_out(copies: u64, triangles: u64) -> String {
    let ies = if copies == 1 { "y" } else { "ies" };
    format!(
        "Left out {copies} cop{ies} of repeated parts ({triangles} triangles). \
         This file holds more than Hew can build."
    )
}

/// Ingest, save and reopen.
fn reopens(out: DaeScene) -> usize {
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .expect("ingests");
    Document::load(&doc.save()).expect("the saved document reopens");
    report.objects_created
}

/// `levels` library nodes, each placing the next twice; the last holds a cube.
fn doubling(levels: usize) -> String {
    let mut nodes: String = (0..levels)
        .map(|i| {
            let n = i + 1;
            format!(
                "<node id=\"n{i}\"><instance_node url=\"#n{n}\"/>\
                 <instance_node url=\"#n{n}\"/></node>"
            )
        })
        .collect();
    nodes += &format!("<node id=\"n{levels}\"><instance_geometry url=\"#g\"/></node>");
    collada(
        "1",
        &cube("g"),
        &nodes,
        "<node><instance_node url=\"#n0\"/></node>",
    )
}

#[test]
fn parts_that_double_thirty_times_are_counted_without_being_built() {
    let out = budget(MAX_PLACEMENTS, 1000, &doubling(30));
    // 83 cubes are the most that 1,000 triangles hold.
    let copies = (1u64 << 30) - 83;
    assert!(
        out.warnings.contains(&left_out(copies, copies * 12)),
        "{:?}",
        out.warnings
    );
    assert_eq!(built(&out).1, 1, "the scene's one placement");
    reopens(out);
}

#[test]
fn parts_that_place_nothing_thirty_times_over_finish() {
    let xml = doubling(30).replace("<instance_geometry url=\"#g\"/>", "");
    assert_eq!(built(&run(&xml)), (0, 0));
}

fn a_hundred_cubes() -> String {
    let scene: String = (0..100)
        .map(|i| {
            format!(
                "<node><translate>{} 0 0</translate><instance_geometry url=\"#g\"/></node>",
                2 * i
            )
        })
        .collect();
    collada("1", &cube("g"), "", &scene)
}

#[test]
fn copies_past_the_triangle_budget_are_left_out_and_counted() {
    let out = budget(MAX_PLACEMENTS, 65, &a_hundred_cubes());
    assert_eq!(built(&out).0, 5);
    assert!(
        out.warnings.contains(&left_out(95, 1140)),
        "{:?}",
        out.warnings
    );
    assert_eq!(reopens(out), 5);
}

#[test]
fn copies_past_the_placement_budget_are_left_out_and_counted() {
    let out = budget(7, 1_000_000, &a_hundred_cubes());
    assert_eq!(built(&out).0, 7);
    assert!(
        out.warnings.contains(&left_out(93, 1116)),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_part_larger_than_the_budget_used_once_is_built() {
    let scene = "<node><instance_geometry url=\"#g\"/></node>";
    let out = budget(MAX_PLACEMENTS, 11, &collada("1", &cube("g"), "", scene));
    assert_eq!(built(&out).0, 1);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(reopens(out), 1);
}

#[test]
fn a_part_larger_than_the_budget_is_built_once_however_often_it_is_placed() {
    let out = budget(MAX_PLACEMENTS, 11, &a_hundred_cubes());
    assert_eq!(built(&out).0, 1);
    assert!(
        out.warnings.contains(&left_out(99, 1188)),
        "{:?}",
        out.warnings
    );
    assert_eq!(reopens(out), 1);
}

#[test]
fn every_different_part_comes_in_once_and_only_copies_are_left_out() {
    let geometries = format!("{}{}", cube("g"), triangle("t"));
    let scene = "<node><instance_geometry url=\"#g\"/></node>\
                 <node><instance_geometry url=\"#t\"/></node>\
                 <node><instance_geometry url=\"#g\"/></node>";
    let out = budget(MAX_PLACEMENTS, 11, &collada("1", &geometries, "", scene));
    assert_eq!(built(&out).0, 2);
    assert!(
        out.warnings.contains(&left_out(1, 12)),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_part_first_met_inside_a_component_after_the_budget_is_spent_comes_in() {
    let geometries = format!("{}{}", cube("g"), triangle("t"));
    let library = "<node id=\"c\"><instance_node url=\"#a\"/><instance_node url=\"#a\"/>\
                   <instance_node url=\"#b\"/></node>\
                   <node id=\"a\"><instance_geometry url=\"#g\"/></node>\
                   <node id=\"b\"><instance_node url=\"#d\"/></node>\
                   <node id=\"d\"><instance_geometry url=\"#t\"/></node>";
    let scene = "<node><instance_node url=\"#c\"/></node>";
    let out = budget(
        MAX_PLACEMENTS,
        11,
        &collada("1", &geometries, library, scene),
    );
    let placed = &out.scene.defs[0];
    assert_eq!(placed.name.as_deref(), Some("c"));
    assert_eq!(placed.children.len(), 2, "the cube once and the triangle");
}

#[test]
fn parts_that_double_thirty_times_over_one_large_part_build_it_once() {
    let out = budget(MAX_PLACEMENTS, 11, &doubling(30));
    let copies = (1u64 << 30) - 1;
    assert!(
        out.warnings.contains(&left_out(copies, copies * 12)),
        "{:?}",
        out.warnings
    );
    assert_eq!(built(&out).1, 1, "the scene's one placement");
    reopens(out);
}

#[test]
fn placements_of_a_component_past_the_budget_are_left_out() {
    let scene = "<node><instance_node url=\"#c\"/></node>".repeat(5);
    let library = "<node id=\"c\"><instance_geometry url=\"#g\"/></node>";
    let out = budget(3, 1000, &collada("1", &cube("g"), library, &scene));
    assert_eq!(built(&out), (1, 3));
    assert!(
        out.warnings.contains(&left_out(2, 24)),
        "{:?}",
        out.warnings
    );
}

#[test]
fn the_budget_goes_to_what_the_scene_places() {
    // The unplaced part is listed first; the placed one gets the triangles.
    let library = "<node id=\"spare\"><instance_geometry url=\"#g\"/></node>\
                   <node id=\"used\"><instance_geometry url=\"#g\"/></node>";
    let scene = "<node><instance_node url=\"#used\"/></node>";
    let out = budget(100, 12, &collada("1", &cube("g"), library, scene));
    assert_eq!(built(&out), (1, 1));
    assert_eq!(out.scene.defs[0].name.as_deref(), Some("used"));
    assert!(
        out.warnings.contains(&left_out(1, 12)),
        "{:?}",
        out.warnings
    );
}

/// Three triangles on one edge: not a surface, so the heal splits it into
/// three open sheets.
fn fin(id: &str) -> String {
    format!(
        "<geometry id=\"{id}\"><mesh><source id=\"{id}p\"><float_array id=\"{id}a\" count=\"15\">\
         0 0 0 1 0 0 0 1 0 0 0 1 0 -1 0</float_array><technique_common>\
         <accessor source=\"#{id}a\" count=\"5\" stride=\"3\"><param type=\"float\"/></accessor>\
         </technique_common></source>\
         <vertices id=\"{id}v\"><input semantic=\"POSITION\" source=\"#{id}p\"/></vertices>\
         <triangles count=\"3\"><input semantic=\"VERTEX\" source=\"#{id}v\" offset=\"0\"/>\
         <p>0 1 2 0 1 3 0 1 4</p></triangles></mesh></geometry>"
    )
}

#[test]
fn a_part_that_splits_past_the_placement_budget_is_left_out_and_counted() {
    let scene = "<node><instance_geometry url=\"#f\"/></node>".repeat(2);
    let xml = collada("1", &fin("f"), "", &scene);
    assert_eq!(built(&run(&xml)).0, 6, "three pieces a copy");

    let out = budget(1, 1000, &xml);
    assert_eq!(built(&out).0, 0);
    assert!(out.warnings.contains(&left_out(2, 6)), "{:?}", out.warnings);

    let out = budget(4, 1000, &xml);
    assert_eq!(built(&out).0, 3);
    assert!(out.warnings.contains(&left_out(1, 3)), "{:?}", out.warnings);
}

#[test]
fn a_component_part_that_splits_past_the_placement_budget_is_left_out() {
    let library = "<node id=\"c\"><instance_geometry url=\"#f\"/></node>";
    let scene = "<node><instance_node url=\"#c\"/></node>";
    let out = budget(2, 1000, &collada("1", &fin("f"), library, scene));
    assert_eq!(built(&out), (0, 0));
    assert!(out.warnings.contains(&left_out(1, 3)), "{:?}", out.warnings);
}

/// Part `p` places `l`, a mesh under 3,000 empty nodes, `times` times and
/// then `m`, which holds a mesh of its own: flattening `p` takes more steps
/// than one import walks.
fn past_the_walk_budget(times: usize) -> String {
    let geometries = format!("{}{}", triangle("g"), triangle("t"));
    let library = format!(
        "<node id=\"l\"><instance_geometry url=\"#g\"/>{}</node>\
         <node id=\"m\"><instance_geometry url=\"#t\"/></node>\
         <node id=\"p\">{}<instance_node url=\"#m\"/></node>",
        "<node/>".repeat(3000),
        "<instance_node url=\"#l\"/>".repeat(times),
    );
    let scene = "<node><instance_node url=\"#p\"/></node>";
    collada("1", &geometries, &library, scene)
}

const UNCOUNTED: &str =
    "Left out some parts that could not be counted. This file holds more than Hew can build.";

#[test]
fn a_part_never_counted_when_the_walk_budget_runs_out_is_still_reported() {
    // Every placement of `l` still fits; only `m` is lost.
    let out = run(&past_the_walk_budget(2665));
    assert_eq!(out.warnings, [UNCOUNTED]);
}

#[test]
fn counted_and_uncounted_losses_are_both_reported() {
    let out = run(&past_the_walk_budget(3000));
    assert!(
        out.warnings.iter().any(|w| w == UNCOUNTED),
        "{:?}",
        out.warnings
    );
    assert!(
        out.warnings
            .iter()
            .any(|w| w.ends_with("triangles). This file holds more than Hew can build.")),
        "{:?}",
        out.warnings
    );
}

// ── Distance ────────────────────────────────────────────────────────────────

#[test]
fn a_piece_past_ten_thousand_kilometers_is_left_out_and_named() {
    let scene = "<node id=\"near\"><instance_geometry url=\"#g\"/></node>\
                 <node id=\"far\"><translate>20000000 0 0</translate>\
                 <instance_geometry url=\"#g\"/></node>";
    let out = run(&collada("1", &cube("g"), "", scene));
    assert_eq!(built(&out).0, 1);
    assert!(
        out.warnings.contains(
            &"1 piece more than 10,000 km from the origin was left out: 'far'".to_string()
        ),
        "{:?}",
        out.warnings
    );
}

#[test]
fn only_eight_far_pieces_are_named() {
    let scene: String = (0..11)
        .map(|i| {
            format!(
                "<node id=\"p{i}\"><translate>2e7 0 0</translate>\
                 <instance_node url=\"#c\"/></node>"
            )
        })
        .collect();
    // Placements named by the placing node.
    let scene = scene.replace("<node id=\"p", "<node name=\"p");
    let library = "<node id=\"c\"><instance_geometry url=\"#g\"/></node>";
    let out = run(&collada("1", &cube("g"), library, &scene));
    assert_eq!(built(&out).1, 0);
    let expected = "11 pieces more than 10,000 km from the origin were left out: 'p0', 'p1', \
                    'p2', 'p3', 'p4', 'p5', 'p6', 'p7' and 3 more";
    assert!(
        out.warnings.iter().any(|w| w == expected),
        "{:?}",
        out.warnings
    );
}

/// A tilted cube just inside the bound, loose and as a component.
fn just_inside(meter: &str, library_offset: &str, offset: &str) {
    let tilt = "<rotate>1 2 3 37.3</rotate>";
    let library = format!(
        "<node id=\"c\"><translate>{library_offset} 0 0</translate>{tilt}\
         <instance_geometry url=\"#g\"/></node>"
    );
    let scene = format!(
        "<node id=\"loose\"><translate>{offset} {offset} {offset}</translate>{tilt}\
         <instance_geometry url=\"#g\"/></node>\
         <node id=\"placed\"><translate>-{offset} {offset} -{offset}</translate>{tilt}\
         <instance_node url=\"#c\"/></node>"
    );
    let out = run(&collada(meter, &cube("g"), &library, &scene));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(built(&out), (2, 1));
    assert_eq!(reopens(out), 2);
}

#[test]
fn a_rotated_part_just_inside_the_bound_saves_and_reopens() {
    // 5,773 km on each axis is 9,999 km from the origin.
    just_inside("1", "0", "5773000");
}

#[test]
fn a_part_far_from_its_components_origin_saves_and_reopens() {
    just_inside("1", "9999000", "1000");
    just_inside("0.001", "9999000000", "1000000");
    just_inside("0.0254", "393000000", "39370");
}

// ── Notices and fallbacks ───────────────────────────────────────────────────

#[test]
fn a_file_with_no_scene_element_brings_in_its_first_scene() {
    let xml = collada(
        "1",
        &cube("g"),
        "",
        "<node><instance_geometry url=\"#g\"/></node>",
    )
    .replace("<scene><instance_visual_scene url=\"#S\"/></scene>", "");
    let out = run(&xml);
    assert_eq!(built(&out).0, 1);
    assert_eq!(
        out.warnings,
        ["the file does not say which scene to show; the first one in it was used"]
    );
}

/// A cube of material `m` whose lambert holds `lambert`.
fn painted(lambert: &str) -> String {
    let materials = format!(
        "<library_effects><effect id=\"e\"><profile_COMMON><technique sid=\"t\">\
         <lambert>{lambert}</lambert></technique></profile_COMMON></effect></library_effects>\
         <library_materials><material id=\"m\"><instance_effect url=\"#e\"/></material>\
         </library_materials>"
    );
    collada("1", &cube("g"), "", "").replace(
        "<library_geometries>",
        &format!("{materials}<library_geometries>"),
    )
}

#[test]
fn see_through_reads_as_its_opaque_attribute_says() {
    let alpha = |opaque: &str, color: &str, amount: &str| {
        let out = run(&painted(&format!(
            "<diffuse><color>1 0 0 1</color></diffuse>\
             <transparent{opaque}><color>{color}</color></transparent>\
             <transparency><float>{amount}</float></transparency>"
        )));
        out.scene.materials[0].color.a
    };
    assert_eq!(alpha("", "1 1 1 1", "1"), 255);
    assert_eq!(alpha(" opaque=\"A_ONE\"", "0 0 0 0.2", "1"), 51);
    assert_eq!(alpha(" opaque=\"RGB_ZERO\"", "1 1 1 1", "1"), 0);
    assert_eq!(alpha(" opaque=\"RGB_ZERO\"", "0 0 0 1", "1"), 255);
    assert_eq!(alpha(" opaque=\"RGB_ZERO\"", "1 1 1 1", "0.25"), 191);
}

#[test]
fn a_part_that_places_itself_is_reported() {
    let library = "<node id=\"c\"><instance_geometry url=\"#g\"/>\
                   <instance_node url=\"#c\"/></node>";
    let out = run(&collada(
        "1",
        &cube("g"),
        library,
        "<node><instance_node url=\"#c\"/></node>",
    ));
    assert!(
        out.warnings
            .contains(&"parts that place themselves were placed once: 'c'".to_string()),
        "{:?}",
        out.warnings
    );
}

#[test]
fn parts_turned_many_ways_at_the_bound_save_and_reopen() {
    let scene: String = (0..24)
        .map(|i| {
            format!(
                "<node id=\"n{i}\"><translate>{} 5773000 -5773000</translate>\
                 <rotate>1 {} {} {}</rotate><instance_geometry url=\"#g\"/></node>",
                5_773_000 - 10 * i,
                i % 5,
                i % 7,
                7.3 * f64::from(i + 1),
            )
        })
        .collect();
    let out = run(&collada("1", &cube("g"), "", &scene));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(reopens(out), 24);
}
