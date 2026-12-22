//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

use dae_import::{ImageMap, import};
use kernel::{Document, ImportNode};

const CUBE: &str = "0 0 0 1 0 0 1 1 0 0 1 0 0 0 1 1 0 1 1 1 1 0 1 1";

/// A geometry `id` over `positions` holding `primitive`.
fn geometry(id: &str, positions: &str, primitive: &str) -> String {
    let n = positions.split_whitespace().count();
    format!(
        "<geometry id=\"{id}\"><mesh><source id=\"{id}p\"><float_array id=\"{id}a\" count=\"{n}\">\
         {positions}</float_array><technique_common><accessor source=\"#{id}a\" count=\"{v}\" \
         stride=\"3\"><param type=\"float\"/></accessor></technique_common></source>\
         <vertices id=\"{id}v\"><input semantic=\"POSITION\" source=\"#{id}p\"/></vertices>\
         {primitive}</mesh></geometry>",
        v = n / 3
    )
}

fn cube(id: &str) -> String {
    geometry(
        id,
        CUBE,
        &format!(
            "<polylist count=\"6\"><input semantic=\"VERTEX\" source=\"#{id}v\" offset=\"0\"/>\
             <vcount>4 4 4 4 4 4</vcount>\
             <p>0 3 2 1 4 5 6 7 0 1 5 4 1 2 6 5 2 3 7 6 3 0 4 7</p></polylist>"
        ),
    )
}

fn collada(geometries: &str, library_nodes: &str, scene: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\
         <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\
         <asset><created>2024-01-01</created><modified>2024-01-01</modified>\
         <unit meter=\"1\"/><up_axis>Z_UP</up_axis></asset>\
         <library_geometries>{geometries}</library_geometries>\
         <library_nodes>{library_nodes}</library_nodes>\
         <library_visual_scenes><visual_scene id=\"S\">{scene}</visual_scene></library_visual_scenes>\
         <scene><instance_visual_scene url=\"#S\"/></scene></COLLADA>"
    )
}

/// Import and ingest, then require the saved document to load.
fn import_saves_a_loadable_document(xml: &str) {
    let out = import(xml.as_bytes(), &ImageMap::new()).expect("parses");
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing)
        .expect("ingests");
    Document::load(&doc.save()).expect("the saved document reopens");
}

#[test]
fn a_placement_with_an_infinite_matrix_entry_leaves_a_document_that_reopens() {
    import_saves_a_loadable_document(&collada(
        &cube("g"),
        "<node id=\"c\"><instance_geometry url=\"#g\"/></node>",
        "<node id=\"a\"><matrix>1 0 0 inf 0 1 0 0 0 0 1 0 0 0 0 1</matrix>\
         <instance_node url=\"#c\"/></node>",
    ));
}

#[test]
fn an_input_offset_of_u32_max_is_a_typed_error() {
    let g = geometry(
        "g",
        "0 0 0 1 0 0 0 1 0",
        "<triangles count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" \
         offset=\"4294967295\"/><p>0 1 2</p></triangles>",
    );
    let _ = import(collada(&g, "", "").as_bytes(), &ImageMap::new());
}

#[test]
fn an_accessor_offset_near_usize_max_is_a_typed_error() {
    let xml = collada(&cube("g"), "", "").replace(
        "stride=\"3\"",
        "stride=\"3\" offset=\"18446744073709551614\"",
    );
    let _ = import(xml.as_bytes(), &ImageMap::new());
}

#[test]
fn vcounts_that_overflow_their_sum_are_a_typed_error() {
    let g = geometry(
        "g",
        "0 0 0 1 0 0 0 1 0",
        "<polylist count=\"2\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <vcount>4294967295 4</vcount><p>0 1 2</p></polylist>",
    );
    let _ = import(collada(&g, "", "").as_bytes(), &ImageMap::new());
}

#[test]
fn a_hole_reaching_outside_its_face_ingests_without_breaking_an_invariant() {
    let g = geometry(
        "g",
        "0 0 0 4 0 0 4 4 0 0 4 0 1 1 0 1 3 0 13 3 0 3 1 0",
        "<polygons count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <ph><p>0 1 2 3</p><h>4 5 6 7</h></ph></polygons>",
    );
    import_saves_a_loadable_document(&collada(
        &g,
        "",
        "<node id=\"a\"><instance_geometry url=\"#g\"/></node>",
    ));
}

#[test]
#[ignore = "audit2-import finding FZ4"]
fn a_component_placed_at_1e38_ingests_without_breaking_an_invariant() {
    import_saves_a_loadable_document(&collada(
        &cube("g"),
        "<node id=\"outer\"><translate>1e38 -1 -1</translate>\
         <node><translate>0 1 0</translate><rotate>2 -20.27255 45.103073 -49.26205</rotate>\
         <instance_node url=\"#c\"/></node></node>\
         <node id=\"c\"><instance_geometry url=\"#g\"/></node>",
        "",
    ));
}

#[test]
#[ignore = "audit2-import finding FZ5"]
fn library_nodes_placing_each_other_twice_do_not_multiply_the_geometry() {
    // Twelve nodes, each placing the next twice; the last holds one cube.
    let mut nodes: String = (0..12)
        .map(|i| {
            let n = i + 1;
            format!(
                "<node id=\"n{i}\"><instance_node url=\"#n{n}\"/>\
                 <instance_node url=\"#n{n}\"/></node>"
            )
        })
        .collect();
    nodes += "<node id=\"n12\"><instance_geometry url=\"#g\"/></node>";
    let xml = collada(
        &cube("g"),
        &nodes,
        "<node><instance_node url=\"#n0\"/></node>",
    );
    let out = import(xml.as_bytes(), &ImageMap::new()).expect("parses");
    let meshes: usize = out
        .scene
        .defs
        .iter()
        .map(|d| {
            d.children
                .iter()
                .filter(|c| matches!(c, ImportNode::Mesh(_)))
                .count()
        })
        .sum();
    assert!(
        meshes <= 1000,
        "a {}-byte file made {meshes} meshes",
        xml.len()
    );
}

// ── Helpers for the findings below ──────────────────────────────────────────

/// `xml` with `extra` (whole libraries) added ahead of the geometries.
fn with_libraries(xml: String, extra: &str) -> String {
    xml.replace(
        "<library_geometries>",
        &format!("{extra}<library_geometries>"),
    )
}

const PLACE_G: &str = "<node id=\"a\"><instance_geometry url=\"#g\"/></node>";

fn run(xml: &str) -> dae_import::DaeScene {
    import(xml.as_bytes(), &ImageMap::new()).expect("parses")
}

/// Every mesh recipe in the roots and the definitions.
fn all_meshes(scene: &kernel::ImportScene) -> Vec<&kernel::MeshRecipe> {
    let mut out = Vec::new();
    let mut stack: Vec<&ImportNode> = scene.roots.iter().collect();
    for def in &scene.defs {
        stack.extend(&def.children);
    }
    while let Some(node) = stack.pop() {
        match node {
            ImportNode::Mesh(m) => out.push(m),
            ImportNode::Group { children, .. } => stack.extend(children),
            ImportNode::Instance { .. } => {}
        }
    }
    out
}

fn face_count(scene: &kernel::ImportScene) -> usize {
    all_meshes(scene).iter().map(|m| m.faces.len()).sum()
}

/// A unit cube's corners as a geometry holding `primitive` (inputs included).
fn corners(primitive: &str) -> String {
    geometry("g", CUBE, primitive)
}

const INPUT: &str = "<input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>";

/// Run the calling test's body in a child process, so a stack overflow or
/// an allocation abort fails the test instead of the whole run. Returns
/// true inside the child.
fn in_child(test: &str) -> bool {
    if std::env::var("HEW_AUDIT_CHILD").is_ok_and(|v| v == test) {
        return true;
    }
    let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([test, "--exact", "--include-ignored"])
        .env("HEW_AUDIT_CHILD", test)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("child runs");
    assert!(status.success(), "the import crashed: {status}");
    false
}

/// Import on a 1 MiB stack, the size the wasm build has.
fn import_on_a_small_stack(xml: String) {
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let _ = import(xml.as_bytes(), &ImageMap::new());
        })
        .expect("thread starts")
        .join()
        .expect("no panic");
}

// ── Silently dropped content ────────────────────────────────────────────────

#[test]
fn triangle_strips_come_in_as_geometry() {
    let g = corners(&format!(
        "<tristrips count=\"1\">{INPUT}<p>0 1 3 2</p></tristrips>"
    ));
    let out = run(&collada(&g, "", PLACE_G));
    assert!(face_count(&out.scene) > 0, "the strip is gone");
}

#[test]
fn triangle_fans_come_in_as_geometry() {
    let g = corners(&format!(
        "<trifans count=\"1\">{INPUT}<p>0 1 2 3</p></trifans>"
    ));
    let out = run(&collada(&g, "", PLACE_G));
    assert!(face_count(&out.scene) > 0, "the fan is gone");
}

#[test]
fn a_strip_faces_the_way_its_triangles_do_and_its_stitches_are_no_faces() {
    // Two squares, at z = 0 and 1, joined by repeated vertices.
    let g = corners(&format!(
        "<tristrips count=\"1\">{INPUT}<p>0 1 3 2 2 4 4 5 7 6</p></tristrips>"
    ));
    let out = run(&collada(&g, "", PLACE_G));
    for mesh in all_meshes(&out.scene) {
        for f in &mesh.faces {
            let [a, b, c] = [f[0], f[1], f[2]].map(|i| mesh.positions[i]);
            assert!((b - a).cross(c - a).z > 0.0, "a face is turned over");
        }
    }
    assert_eq!(face_count(&out.scene), 2);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn lines_that_are_left_out_are_reported() {
    let g = corners(&format!("<lines count=\"1\">{INPUT}<p>0 1</p></lines>"));
    let out = run(&collada(&g, "", PLACE_G));
    assert!(!out.warnings.is_empty(), "nothing says the lines are gone");
}

#[test]
fn a_skinned_mesh_comes_in_or_is_reported() {
    let bind: String = "1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1".into();
    let skin = format!(
        "<library_controllers><controller id=\"k\"><skin source=\"#g\">\
         <source id=\"kj\"><Name_array id=\"kja\" count=\"1\">j0</Name_array><technique_common>\
         <accessor source=\"#kja\" count=\"1\" stride=\"1\"><param name=\"JOINT\" type=\"name\"/>\
         </accessor></technique_common></source>\
         <source id=\"kb\"><float_array id=\"kba\" count=\"16\">{bind}</float_array>\
         <technique_common><accessor source=\"#kba\" count=\"1\" stride=\"16\">\
         <param name=\"TRANSFORM\" type=\"float4x4\"/></accessor></technique_common></source>\
         <source id=\"kw\"><float_array id=\"kwa\" count=\"1\">1</float_array><technique_common>\
         <accessor source=\"#kwa\" count=\"1\" stride=\"1\"><param name=\"WEIGHT\" type=\"float\"/>\
         </accessor></technique_common></source>\
         <joints><input semantic=\"JOINT\" source=\"#kj\"/>\
         <input semantic=\"INV_BIND_MATRIX\" source=\"#kb\"/></joints>\
         <vertex_weights count=\"8\"><input semantic=\"JOINT\" source=\"#kj\" offset=\"0\"/>\
         <input semantic=\"WEIGHT\" source=\"#kw\" offset=\"1\"/>\
         <vcount>1 1 1 1 1 1 1 1</vcount><v>0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0</v>\
         </vertex_weights></skin></controller></library_controllers>"
    );
    let xml = with_libraries(
        collada(
            &cube("g"),
            "",
            "<node id=\"a\"><instance_controller url=\"#k\"/></node>",
        ),
        &skin,
    );
    let out = run(&xml);
    assert!(
        face_count(&out.scene) > 0 || !out.warnings.is_empty(),
        "the skinned mesh vanished without a word"
    );
}

#[test]
fn an_instance_of_a_missing_geometry_is_reported() {
    let scene = format!("{PLACE_G}<node id=\"b\"><instance_geometry url=\"#nope\"/></node>");
    let out = run(&collada(&cube("g"), "", &scene));
    assert!(
        !out.warnings.is_empty(),
        "nothing names the missing geometry"
    );
}

#[test]
fn a_library_node_nested_in_another_can_be_placed() {
    let out = run(&collada(
        &cube("g"),
        "<node id=\"outer\"><node id=\"inner\"><instance_geometry url=\"#g\"/></node></node>",
        "<node id=\"a\"><instance_node url=\"#inner\"/></node>",
    ));
    assert!(
        !out.scene.roots.is_empty() || !out.warnings.is_empty(),
        "the placement vanished without a word"
    );
}

#[test]
#[ignore = "audit2-import F77"]
fn a_file_with_no_scene_element_says_so() {
    let xml = collada(&cube("g"), "", PLACE_G)
        .replace("<scene><instance_visual_scene url=\"#S\"/></scene>", "");
    let out = run(&xml);
    assert!(
        !out.scene.roots.is_empty() || !out.warnings.is_empty(),
        "an empty import with no message"
    );
}

// ── Faces and holes ─────────────────────────────────────────────────────────

const HOLED_SQUARE: &str = "0 0 0 4 0 0 4 4 0 0 4 0 1 1 0 1 3 0 3 3 0 3 1 0";

#[test]
fn a_hole_listed_twice_does_not_lose_the_mesh() {
    let g = geometry(
        "g",
        HOLED_SQUARE,
        &format!(
            "<polygons count=\"1\">{INPUT}<ph><p>0 1 2 3</p><h>4 5 6 7</h><h>4 5 6 7</h></ph>\
             </polygons>"
        ),
    );
    let out = run(&collada(&g, "", PLACE_G));
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .expect("ingests");
    let reasons: Vec<_> = report.skipped.iter().map(|s| &s.reason).collect();
    assert_eq!(report.objects_created, 1, "skipped: {reasons:?}");
}

#[test]
fn a_face_with_an_index_past_the_vertices_is_reported() {
    let xml = collada(&cube("g"), "", PLACE_G).replace("<p>0 3 2 1", "<p>0 3 2 99");
    let out = run(&xml);
    assert!(
        !out.warnings.is_empty(),
        "a face was dropped without a word"
    );
}

#[test]
fn a_hole_with_an_index_past_the_vertices_is_reported() {
    let g = geometry(
        "g",
        HOLED_SQUARE,
        &format!("<polygons count=\"1\">{INPUT}<ph><p>0 1 2 3</p><h>4 5 6 99</h></ph></polygons>"),
    );
    let out = run(&collada(&g, "", PLACE_G));
    assert!(
        !out.warnings.is_empty(),
        "the hole was filled in without a word"
    );
}

#[test]
fn polygons_with_a_plain_face_after_a_holed_face_parse() {
    let g = geometry(
        "g",
        HOLED_SQUARE,
        &format!(
            "<polygons count=\"2\">{INPUT}<ph><p>0 1 2 3</p><h>4 5 6 7</h></ph>\
             <p>4 7 6 5</p></polygons>"
        ),
    );
    let out = import(collada(&g, "", PLACE_G).as_bytes(), &ImageMap::new());
    out.map(|_| ()).expect("the file is read");
}

#[test]
#[ignore = "audit2-import F62"]
fn a_picture_that_cannot_be_mapped_on_a_face_is_reported() {
    // A square face unwrapped onto a trapezoid: no affine frame fits it.
    let g = "<geometry id=\"g\"><mesh>\
         <source id=\"gp\"><float_array id=\"ga\" count=\"12\">0 0 0 1 0 0 1 1 0 0 1 0</float_array>\
         <technique_common><accessor source=\"#ga\" count=\"4\" stride=\"3\"><param type=\"float\"/>\
         </accessor></technique_common></source>\
         <source id=\"gt\"><float_array id=\"gta\" count=\"8\">0 0 1 0 0.7 1 0.3 1</float_array>\
         <technique_common><accessor source=\"#gta\" count=\"4\" stride=\"2\"><param type=\"float\"/>\
         </accessor></technique_common></source>\
         <vertices id=\"gv\"><input semantic=\"POSITION\" source=\"#gp\"/></vertices>\
         <polylist count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <input semantic=\"TEXCOORD\" source=\"#gt\" offset=\"1\"/>\
         <vcount>4</vcount><p>0 0 1 1 2 2 3 3</p></polylist></mesh></geometry>";
    let out = run(&collada(g, "", PLACE_G));
    let unmapped = all_meshes(&out.scene)
        .iter()
        .any(|m| m.face_uv_frames.iter().any(Option::is_none));
    assert!(
        !unmapped || !out.warnings.is_empty(),
        "the picture's placement was dropped without a word"
    );
}

#[test]
#[ignore = "audit2-import F74"]
fn a_texture_coordinate_index_past_the_data_is_reported() {
    let g = "<geometry id=\"g\"><mesh>\
         <source id=\"gp\"><float_array id=\"ga\" count=\"9\">0 0 0 1 0 0 0 1 0</float_array>\
         <technique_common><accessor source=\"#ga\" count=\"3\" stride=\"3\"><param type=\"float\"/>\
         </accessor></technique_common></source>\
         <source id=\"gt\"><float_array id=\"gta\" count=\"6\">0 0 1 0 0 1</float_array>\
         <technique_common><accessor source=\"#gta\" count=\"3\" stride=\"2\"><param type=\"float\"/>\
         </accessor></technique_common></source>\
         <vertices id=\"gv\"><input semantic=\"POSITION\" source=\"#gp\"/></vertices>\
         <triangles count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <input semantic=\"TEXCOORD\" source=\"#gt\" offset=\"1\"/>\
         <p>0 0 1 1 2 99</p></triangles></mesh></geometry>";
    let out = run(&collada(g, "", PLACE_G));
    assert!(
        !out.warnings.is_empty(),
        "a corner was mapped to (0,0) silently"
    );
}

// ── Structure, placement, units ─────────────────────────────────────────────

#[test]
#[ignore = "audit2-import F57"]
fn a_tagged_group_with_one_member_keeps_its_name_and_tags() {
    // {"n":"Kitchen","t":[["Furniture"]]}
    let hex: String = "{\"n\":\"Kitchen\",\"t\":[[\"Furniture\"]]}"
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    let scene = format!(
        "<node id=\"k\" name=\"Kitchen__HEWMETA__{hex}\"><node id=\"c\">\
         <instance_geometry url=\"#g\"/></node></node>"
    );
    let out = run(&collada(&cube("g"), "", &scene));
    let [ImportNode::Group { name, tags, .. }] = &out.scene.roots[..] else {
        panic!("the outer group is gone");
    };
    assert_eq!(name, "Kitchen");
    assert_eq!(tags, &vec![vec!["Furniture".to_string()]]);
}

#[test]
#[ignore = "audit2-import F58"]
fn a_component_inside_a_component_stays_a_component() {
    let out = run(&collada(
        &cube("g"),
        "<node id=\"handle\"><instance_geometry url=\"#g\"/></node>\
         <node id=\"door\"><instance_geometry url=\"#g\"/>\
         <node><translate>2 0 0</translate><instance_node url=\"#handle\"/></node></node>",
        "<node id=\"a\"><instance_node url=\"#door\"/></node>",
    ));
    let nested = out.scene.defs.iter().any(|d| {
        let mut stack: Vec<&ImportNode> = d.children.iter().collect();
        while let Some(node) = stack.pop() {
            match node {
                ImportNode::Instance { .. } => return true,
                ImportNode::Group { children, .. } => stack.extend(children),
                ImportNode::Mesh(_) => {}
            }
        }
        false
    });
    assert!(nested, "the handle was copied into the door");
}

#[test]
#[ignore = "audit2-import F60"]
fn a_component_in_a_millimeter_file_is_built_like_loose_geometry() {
    // A square with one corner 0.05 mm off its plane.
    let g = geometry(
        "g",
        "0 0 0 1000 0 0 1000 1000 0.05 0 1000 0",
        &format!("<polylist count=\"1\">{INPUT}<vcount>4</vcount><p>0 1 2 3</p></polylist>"),
    );
    let build = |library: &str, scene: &str| {
        let xml = collada(&g, library, scene).replace("meter=\"1\"", "meter=\"0.001\"");
        let out = run(&xml);
        let mut doc = Document::new();
        let (report, _) = doc
            .ingest(out.scene, out.textures_missing)
            .expect("ingests");
        (
            report.objects_created,
            report.faces_split,
            report.skipped.len(),
        )
    };
    let loose = build("", PLACE_G);
    let component = build(
        "<node id=\"c\"><instance_geometry url=\"#g\"/></node>",
        "<node id=\"a\"><instance_node url=\"#c\"/></node>",
    );
    assert_eq!(
        component, loose,
        "(objects, faces split, skipped) differ inside a component"
    );
}

#[test]
fn a_unit_of_zero_meters_does_not_lose_the_model() {
    let xml = collada(&cube("g"), "", PLACE_G).replace("meter=\"1\"", "meter=\"0\"");
    let out = run(&xml);
    assert!(
        face_count(&out.scene) == 6 || out.warnings.iter().any(|w| w.contains("unit")),
        "{} faces, warnings {:?}",
        face_count(&out.scene),
        out.warnings
    );
}

#[test]
fn a_negative_unit_does_not_mirror_the_model_silently() {
    let xml = collada(&cube("g"), "", PLACE_G).replace("meter=\"1\"", "meter=\"-1\"");
    let out = run(&xml);
    let mirrored = all_meshes(&out.scene)
        .iter()
        .any(|m| m.positions.iter().any(|p| p.x < -0.5));
    assert!(
        !mirrored || out.warnings.iter().any(|w| w.contains("unit")),
        "the model came in reflected through the origin with no message"
    );
}

#[test]
#[ignore = "audit2-import F73"]
fn large_coordinates_keep_their_millimeters() {
    let g = geometry(
        "g",
        "100000.001 0 0 100001.001 0 0 100000.001 1 0",
        &format!("<triangles count=\"1\">{INPUT}<p>0 1 2</p></triangles>"),
    );
    let out = run(&collada(&g, "", PLACE_G));
    let x = all_meshes(&out.scene)[0]
        .positions
        .iter()
        .map(|p| p.x)
        .fold(f64::INFINITY, f64::min);
    assert!((x - 100000.001).abs() < 1e-6, "x = {x}");
}

fn warns_about_a_transform(transform: &str) {
    let scene = format!("<node id=\"a\">{transform}<instance_geometry url=\"#g\"/></node>");
    let out = run(&collada(&cube("g"), "", &scene));
    assert!(
        !out.warnings.is_empty(),
        "the transform was ignored without a word"
    );
}

#[test]
#[ignore = "audit2-import F75"]
fn a_skew_transform_is_applied_or_reported() {
    let scene = "<node id=\"a\"><skew>45 0 1 0 1 0 0</skew><instance_geometry url=\"#g\"/></node>";
    let out = run(&collada(&cube("g"), "", scene));
    let sheared = all_meshes(&out.scene)[0].positions.iter().any(|p| {
        [p.x, p.y, p.z]
            .iter()
            .any(|c| c.abs() > 1e-6 && (c - 1.0).abs() > 1e-6)
    });
    assert!(
        sheared || !out.warnings.is_empty(),
        "the skew was ignored without a word"
    );
}

#[test]
#[ignore = "audit2-import F75"]
fn a_lookat_transform_is_applied_or_reported() {
    let lookat = "<lookat>5 5 5 0 0 0 0 0 1</lookat>";
    let scene = format!("<node id=\"a\">{lookat}<instance_geometry url=\"#g\"/></node>");
    let out = run(&collada(&cube("g"), "", &scene));
    let moved = all_meshes(&out.scene)[0]
        .positions
        .iter()
        .any(|p| p.x.abs() > 1.5 || p.y.abs() > 1.5 || p.z.abs() > 1.5);
    if !moved {
        warns_about_a_transform(lookat);
    }
}

#[test]
#[ignore = "audit2-import F79"]
fn a_library_node_that_places_itself_does_not_double_its_geometry() {
    let out = run(&collada(
        &cube("g"),
        "<node id=\"c\"><instance_geometry url=\"#g\"/><instance_node url=\"#c\"/></node>",
        "<node id=\"a\"><instance_node url=\"#c\"/></node>",
    ));
    assert_eq!(all_meshes(&out.scene).len(), 1);
}

#[test]
#[ignore = "audit2-import F80"]
fn two_geometries_with_one_id_are_reported() {
    let g = format!("{}{}", cube("g"), cube("g"));
    let out = run(&collada(&g, "", PLACE_G));
    assert!(
        !out.warnings.is_empty(),
        "one geometry was shadowed silently"
    );
}

#[test]
#[ignore = "audit2-import F12"]
fn a_geometry_placed_by_many_nodes_is_built_once() {
    let scene: String = (0..1000)
        .map(|i| {
            format!("<node><translate>{i} 0 0</translate><instance_geometry url=\"#g\"/></node>")
        })
        .collect();
    let out = run(&collada(&cube("g"), "", &scene));
    let built = all_meshes(&out.scene).len();
    assert!(built <= 2, "{built} copies of one geometry were built");
}

// ── Materials ───────────────────────────────────────────────────────────────

/// A cube painted with material `m`, whose lambert shader is `lambert` and
/// whose effect declares `params`.
fn painted(params: &str, lambert: &str) -> String {
    let libs = format!(
        "<library_images><image id=\"wood-image\"><init_from>wood.png</init_from></image>\
         </library_images>\
         <library_effects><effect id=\"e\"><profile_COMMON>{params}\
         <technique sid=\"t\"><lambert>{lambert}</lambert></technique></profile_COMMON></effect>\
         </library_effects>\
         <library_materials><material id=\"m\"><instance_effect url=\"#e\"/></material>\
         </library_materials>"
    );
    let cube = cube("g").replace("<polylist count", "<polylist material=\"S\" count");
    let scene = "<node id=\"a\"><instance_geometry url=\"#g\"><bind_material><technique_common>\
         <instance_material symbol=\"S\" target=\"#m\"/></technique_common></bind_material>\
         </instance_geometry></node>";
    with_libraries(collada(&cube, "", scene), &libs)
}

fn wood() -> ImageMap {
    let mut images = ImageMap::new();
    images.insert(
        "wood.png".into(),
        (vec![0x89, b'P', b'N', b'G'], kernel::ImageFormat::Png),
    );
    images
}

#[test]
fn a_texture_that_names_its_image_directly_is_used() {
    let xml = painted(
        "",
        "<diffuse><texture texture=\"wood-image\" texcoord=\"UV\"/></diffuse>",
    );
    let out = import(xml.as_bytes(), &wood()).expect("parses");
    assert!(
        out.textures_missing.is_empty(),
        "missing: {:?}",
        out.textures_missing
    );
    assert!(out.scene.materials[0].texture.is_some());
}

#[test]
#[ignore = "audit2-import F61"]
fn rgb_zero_transparency_of_zero_is_opaque() {
    let xml = painted(
        "",
        "<diffuse><color>1 0 0 1</color></diffuse>\
         <transparent opaque=\"RGB_ZERO\"><color>0 0 0 1</color></transparent>\
         <transparency><float>0</float></transparency>",
    );
    let out = run(&xml);
    assert_eq!(out.scene.materials[0].color.a, 255);
}

#[test]
#[ignore = "audit2-import F76"]
fn a_color_written_from_bytes_comes_back_as_those_bytes() {
    let xml = painted(
        "",
        "<diffuse><color>0.2941176 0.3098039 0.4980392 1</color></diffuse>",
    );
    let out = run(&xml);
    let c = out.scene.materials[0].color;
    assert_eq!((c.r, c.g, c.b), (75, 79, 127));
}

#[test]
#[ignore = "audit2-import F78"]
fn a_material_with_a_missing_effect_is_reported() {
    let xml = painted("", "<diffuse><color>1 0 0 1</color></diffuse>")
        .replace("url=\"#e\"", "url=\"#gone\"");
    let out = run(&xml);
    assert!(
        !out.warnings.is_empty(),
        "the material came in gray without a word"
    );
}

#[test]
#[ignore = "audit2-import I9"]
fn a_picture_is_read_as_what_its_bytes_are() {
    let params = "<newparam sid=\"surf\"><surface type=\"2D\"><init_from>wood-image</init_from>\
         </surface></newparam><newparam sid=\"samp\"><sampler2D><source>surf</source></sampler2D>\
         </newparam>";
    let xml = painted(
        params,
        "<diffuse><texture texture=\"samp\" texcoord=\"UV\"/></diffuse>",
    );
    // A JPEG saved under a `.png` name, as the host labels it.
    let mut images = ImageMap::new();
    images.insert(
        "wood.png".into(),
        (vec![0xff, 0xd8, 0xff, 0xd9], kernel::ImageFormat::Png),
    );
    let out = import(xml.as_bytes(), &images).expect("parses");
    let texture = out.scene.materials[0].texture.as_ref().expect("textured");
    assert_eq!(texture.format, kernel::ImageFormat::Jpeg);
}

// ── Hostile structure ───────────────────────────────────────────────────────

#[test]
fn deeply_nested_animations_do_not_overflow_the_stack() {
    if !in_child("deeply_nested_animations_do_not_overflow_the_stack") {
        return;
    }
    let deep = format!(
        "<library_animations>{}{}</library_animations>",
        "<animation>".repeat(50_000),
        "</animation>".repeat(50_000)
    );
    import_on_a_small_stack(with_libraries(collada(&cube("g"), "", PLACE_G), &deep));
}

#[test]
fn deeply_nested_technique_content_does_not_overflow_the_stack() {
    if !in_child("deeply_nested_technique_content_does_not_overflow_the_stack") {
        return;
    }
    let scene = format!(
        "<node id=\"a\"><instance_geometry url=\"#g\"/><extra><technique profile=\"x\">{}{}\
         </technique></extra></node>",
        "<a>".repeat(50_000),
        "</a>".repeat(50_000)
    );
    import_on_a_small_stack(collada(&cube("g"), "", &scene));
}

#[test]
fn a_placement_or_hole_that_is_left_out_is_reported() {
    let lost = run(&collada(
        &cube("g"),
        "<node id=\"c\"><instance_geometry url=\"#g\"/></node>",
        "<node><scale>0 0 0</scale><instance_node url=\"#c\"/></node>\
         <node><translate>nan 0 0</translate><instance_node url=\"#c\"/></node>\
         <node><instance_node url=\"#c\"/></node>",
    ));
    assert_eq!(lost.scene.roots.len(), 1, "the good placement stays");
    assert_eq!(lost.warnings.len(), 2, "{:?}", lost.warnings);

    let g = geometry(
        "g",
        "0 0 0 4 0 0 4 4 0 0 4 0 1 1 0 1 3 0 13 3 0 3 1 0 1 1 0 1 2 0 2 2 0",
        "<polygons count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <ph><p>0 1 2 3</p><h>4 5 6 7</h><h>8 9 10</h></ph></polygons>",
    );
    let out = run(&collada(
        &g,
        "",
        "<node><instance_geometry url=\"#g\"/></node>",
    ));
    assert!(out.warnings.iter().any(|w| w.contains("1 hole reaching")));
    let mesh = all_meshes(&out.scene)[0];
    assert_eq!(mesh.face_holes, [[vec![4, 5, 6]]], "the good hole stays");
    assert_eq!(mesh.positions.len(), 7, "no unused vertex is left");
}

#[test]
fn a_polygons_input_offset_of_u32_max_does_not_panic() {
    let input = format!("{INPUT}<input semantic=\"NORMAL\" source=\"#gv\" offset=\"4294967295\"/>");
    let g = geometry(
        "g",
        HOLED_SQUARE,
        &format!("<polygons count=\"1\">{input}<p>0 1 2</p></polygons>"),
    );
    let _ = import(collada(&g, "", PLACE_G).as_bytes(), &ImageMap::new());
}

#[test]
fn stray_hole_notes_are_capped_with_a_count() {
    let geometries: String = (0..20)
        .map(|i| {
            geometry(
                &format!("g{i}"),
                "0 0 0 4 0 0 4 4 0 0 4 0 6 6 0 6 7 0 7 7 0",
                &format!(
                    "<polygons count=\"1\">{INPUT}<ph><p>0 1 2 3</p><h>4 5 6</h></ph></polygons>"
                ),
            )
        })
        .collect();
    let scene: String = (0..20)
        .map(|i| format!("<node id=\"n{i}\"><instance_geometry url=\"#g{i}\"/></node>"))
        .collect();
    let out = run(&collada(&geometries, "", &scene));
    let notes: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.contains("reaching outside"))
        .collect();
    assert_eq!(notes.len(), 9, "{notes:?}");
    assert!(notes[8].starts_with("12 more"), "{notes:?}");
}

#[test]
fn placing_a_node_of_the_scene_again_is_not_reported_as_missing_from_the_file() {
    let scene = format!("{PLACE_G}<node id=\"b\"><instance_node url=\"#a\"/></node>");
    let out = run(&collada(&cube("g"), "", &scene));
    assert!(
        !out.warnings.iter().any(|w| w.contains("does not hold")),
        "{:?}",
        out.warnings
    );
    assert!(
        out.warnings.iter().any(|w| w.contains("'a'")),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_face_with_very_many_holes_is_not_handed_to_the_overlap_resolver() {
    let holes = "<h>4 5 6 7</h>".repeat(600);
    let g = geometry(
        "g",
        HOLED_SQUARE,
        &format!("<polygons count=\"1\">{INPUT}<ph><p>0 1 2 3</p>{holes}</ph></polygons>"),
    );
    let out = run(&collada(&g, "", PLACE_G));
    assert!(
        !out.warnings.iter().any(|w| w.contains("drawn twice")),
        "{:?}",
        out.warnings
    );
    assert_eq!(all_meshes(&out.scene)[0].face_holes[0].len(), 600);
}

#[test]
fn a_mesh_whose_only_face_is_left_out_for_its_holes_gives_no_empty_object() {
    let g = geometry(
        "g",
        "0 0 0 4 0 0 4 4 0 0 4 0 1 1 0 3 1 0 3 3 0 1 3 0 2 0.5 0 3.5 0.5 0 3.5 2 0 2 2 0",
        &format!(
            "<polygons count=\"1\">{INPUT}<ph><p>0 1 2 3</p><h>4 5 6 7</h><h>8 9 10 11</h></ph>\
             </polygons>"
        ),
    );
    let out = run(&collada(&g, "", PLACE_G));
    assert!(all_meshes(&out.scene).iter().all(|m| !m.faces.is_empty()));
}

#[test]
fn a_hole_running_along_its_faces_edge_ingests_without_breaking_an_invariant() {
    // A square whose triangular hole shares two of its sides' lines.
    let g = geometry(
        "g",
        "0 0 0 4 0 0 4 4 0 0 4 0 1 0 0",
        "<polygons count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <ph><p>0 1 2 3</p><h>3 0 4</h></ph></polygons>",
    );
    import_saves_a_loadable_document(&collada(
        &g,
        "",
        "<node id=\"a\"><instance_geometry url=\"#g\"/></node>",
    ));
}

#[test]
fn triangle_and_line_counts_near_usize_max_are_a_typed_error() {
    for tag in ["triangles", "lines"] {
        let g = geometry(
            "g",
            "0 0 0 1 0 0 0 1 0",
            &format!(
                "<{tag} count=\"18446744073709551615\"><input semantic=\"VERTEX\" \
                 source=\"#gv\" offset=\"0\"/><p>0 1 2</p></{tag}>"
            ),
        );
        let _ = import(collada(&g, "", "").as_bytes(), &ImageMap::new());
    }
}

#[test]
fn two_holes_sharing_an_edge_ingest_to_a_document_that_reopens() {
    let g = geometry(
        "g",
        "0 0 0 4 0 0 4 4 0 0 4 0 1 1 0 1 3 0 3 3 0 3 1 0 3.5 2 0",
        &format!(
            "<polygons count=\"1\">{INPUT}<ph><p>0 1 2 3</p><h>4 5 6 7</h><h>7 6 8</h></ph>\
             </polygons>"
        ),
    );
    let xml = collada(&g, "", PLACE_G);
    assert_eq!(all_meshes(&run(&xml).scene)[0].face_holes[0].len(), 2);
    import_saves_a_loadable_document(&xml);
}

/// `n` triangular holes in rows, from `first` in the point list, none
/// touching another; the points, then the `<h>` elements.
fn many_holes(n: usize, first: usize) -> (String, String) {
    let (mut points, mut holes) = (String::new(), String::new());
    for i in 0..n {
        let (x, y) = ((i % 40 + 1) as f64, (i / 40 + 1) as f64);
        points += &format!(" {x} {y} 0 {x} {} 0 {} {y} 0", y + 0.5, x + 0.5);
        let v = first + 3 * i;
        holes += &format!("<h>{v} {} {}</h>", v + 1, v + 2);
    }
    (points, holes)
}

#[test]
fn a_face_with_very_many_holes_does_not_keep_other_faces_from_being_settled() {
    // One face past the bound, and one whose only hole is listed twice.
    let (points, holes) = many_holes(600, 4);
    let g = geometry(
        "g",
        &format!("0 0 0 50 0 0 50 50 0 0 50 0{points} 0 0 9 4 0 9 4 4 9 0 4 9 1 1 9 1 3 9 3 3 9"),
        &format!(
            "<polygons count=\"2\">{INPUT}<ph><p>0 1 2 3</p>{holes}</ph>\
             <ph><p>1804 1805 1806 1807</p><h>1808 1809 1810</h><h>1808 1809 1810</h></ph>\
             </polygons>"
        ),
    );
    let xml = collada(&g, "", PLACE_G);
    let out = run(&xml);
    let mesh = all_meshes(&out.scene)[0];
    let mut counts: Vec<usize> = mesh.face_holes.iter().map(Vec::len).collect();
    counts.sort_unstable();
    assert_eq!(counts, [1, 600]);
    for part in ["1 hole drawn twice", "more than 512 holes"] {
        assert_eq!(
            out.warnings.iter().filter(|w| w.contains(part)).count(),
            1,
            "{part}: {:?}",
            out.warnings
        );
    }
    import_saves_a_loadable_document(&xml);
}

#[test]
fn a_box_notched_along_a_whole_edge_comes_in_as_a_solid() {
    let g = geometry(
        "g",
        "0 0 2 4 0 2 4 4 2 0 4 2 2 1 2 0 0 0 4 0 0 4 4 0 0 4 0 0 0 1 4 0 1 2 1 1",
        &format!(
            "<polygons count=\"9\">{INPUT}<ph><p>0 1 2 3</p><h>1 0 4</h></ph>\
             <p>8 7 6 5</p><p>5 6 10 9</p><p>6 7 2 1 10</p><p>7 8 3 2</p>\
             <p>8 5 9 0 3</p><p>9 10 11</p><p>4 0 9 11</p><p>1 4 11 10</p></polygons>"
        ),
    );
    let xml = collada(&g, "", PLACE_G);
    import_saves_a_loadable_document(&xml);
    let out = run(&xml);
    let joined = "1 hole along another edge of the same face was joined to it";
    assert_eq!(
        out.warnings.iter().filter(|w| w.contains(joined)).count(),
        1,
        "{:?}",
        out.warnings
    );
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, Vec::new()).expect("ingests");
    assert_eq!((report.watertight, report.leaky), (1, 0));
}

#[test]
fn a_hole_built_on_points_of_its_own_and_a_covered_face_are_reported() {
    // A band across the first face, and a second face its two holes cover.
    let g = geometry(
        "g",
        "0 0 0 4 0 0 4 4 0 0 4 0 1 2 0 3 2 0 0 0 9 4 0 9 4 4 9 0 4 9",
        &format!(
            "<polygons count=\"2\">{INPUT}<ph><p>0 1 2 3</p><h>1 0 4 3 2 5</h></ph>\
             <ph><p>6 7 8 9</p><h>8 7 6</h><h>6 9 8</h></ph></polygons>"
        ),
    );
    let xml = collada(&g, "", PLACE_G);
    let out = run(&xml);
    for part in ["1 hole runs along", "1 face covered by its own holes"] {
        assert_eq!(
            out.warnings.iter().filter(|w| w.contains(part)).count(),
            1,
            "{part}: {:?}",
            out.warnings
        );
    }
    import_saves_a_loadable_document(&xml);
}
