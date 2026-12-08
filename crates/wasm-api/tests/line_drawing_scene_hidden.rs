//! `Scene::line_drawing` for a print page that renders a Scene: the
//! arguments the print dialog sends (app/src/print/lineArt.ts
//! `requestLineDrawing`) for an Each Scene job. The Scene's resolved hidden
//! sets come in as `hidden_objects` / `hidden_instances` with
//! `hidden_authoritative`, and REPLACE the live document's hidden state, so
//! the page shows what the Scene shows, with either extent:
//! - Model: a part the live document hides now but the Scene shows is drawn.
//! - Selection (`only`): the named leaves, minus what the Scene hides.

use std::collections::BTreeSet;
use wasm_api::Scene;

/// Scene capture bits: hidden nodes and hidden tags.
const HIDDEN_NODES_AND_TAGS: u8 = 2 | 4;

fn cube(scene: &mut Scene, x: f64) -> u64 {
    let sketch = scene.begin_ground_sketch().unwrap();
    let c = [
        (x, 0.0, x + 1.0, 0.0),
        (x + 1.0, 0.0, x + 1.0, 1.0),
        (x + 1.0, 1.0, x, 1.0),
        (x, 1.0, x, 0.0),
    ];
    let mut region = None;
    for (ax, ay, bx, by) in c {
        let r = scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
        if let Some(&id) = r.regions_created().first() {
            region = Some(id);
        }
    }
    scene.extrude_region(sketch, region.unwrap(), 1.0).unwrap()
}

/// The owner sids a drawing's segments report.
fn draw(scene: &Scene, opts: &str, hidden: &[u64], only: &[u64]) -> BTreeSet<u64> {
    let cam = r#"{"eye":[2.0,0.5,10.0],"target":[2.0,0.5,0.0],"up":[0.0,1.0,0.0],"projection":"parallel"}"#;
    let Ok(d) = scene.line_drawing(cam, opts, hidden.to_vec(), vec![], only.to_vec(), vec![])
    else {
        panic!("line_drawing failed");
    };
    d.sids().into_iter().collect()
}

/// Two cubes A (x 0..1) and B (x 3..4) drawn with nothing hidden: the sids
/// each one's segments report.
fn sids_of_both(scene: &Scene, a: u64, b: u64) -> (BTreeSet<u64>, BTreeSet<u64>) {
    let only_a = draw(scene, r#"{"only":true}"#, &[], &[a]);
    let only_b = draw(scene, r#"{"only":true}"#, &[], &[b]);
    assert_eq!(only_a.len(), 1);
    assert_eq!(only_b.len(), 1);
    (only_a, only_b)
}

#[test]
fn a_selection_extent_scene_page_omits_what_the_scene_hides() {
    let mut scene = Scene::new();
    let a = cube(&mut scene, 0.0);
    let b = cube(&mut scene, 3.0);
    let (sid_a, _) = sids_of_both(&scene, a, b);

    // A Scene that hides B; the live view shows B again afterwards.
    scene.set_node_user_hidden(0, b, true).unwrap();
    let sid = scene
        .add_scene(None, HIDDEN_NODES_AND_TAGS, None, None, None)
        .unwrap();
    scene.set_node_user_hidden(0, b, false).unwrap();
    let hidden = scene.resolve_scene(sid).unwrap().hidden_object_ids();
    assert_eq!(hidden, vec![b], "the Scene hides B");

    // Model extent on the Scene page: A only.
    let model = draw(
        &scene,
        r#"{"only":false,"hidden_authoritative":true}"#,
        &hidden,
        &[],
    );
    assert_eq!(model, sid_a, "the Model extent draws A only");

    // Selection extent {A, B} on the same Scene page: still A only.
    let sel = draw(
        &scene,
        r#"{"only":true,"hidden_authoritative":true}"#,
        &hidden,
        &[a, b],
    );
    assert_eq!(
        sel, sid_a,
        "the Scene hides B, so the page must not draw it"
    );
}

#[test]
fn a_scene_page_draws_what_the_scene_shows_but_the_document_hides_now() {
    let mut scene = Scene::new();
    let a = cube(&mut scene, 0.0);
    let b = cube(&mut scene, 3.0);
    let (sid_a, sid_b) = sids_of_both(&scene, a, b);
    let both: BTreeSet<u64> = sid_a.union(&sid_b).copied().collect();

    // A Scene that shows both; the live view hides B afterwards.
    let sid = scene
        .add_scene(None, HIDDEN_NODES_AND_TAGS, None, None, None)
        .unwrap();
    scene.set_node_user_hidden(0, b, true).unwrap();
    let hidden = scene.resolve_scene(sid).unwrap().hidden_object_ids();
    assert!(hidden.is_empty(), "the Scene hides nothing");

    let model = draw(
        &scene,
        r#"{"only":false,"hidden_authoritative":true}"#,
        &hidden,
        &[],
    );
    assert_eq!(model, both, "the Scene shows B, so its page draws B");
}
