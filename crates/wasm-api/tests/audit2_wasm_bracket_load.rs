//! A history bracket left open across a document load.

use wasm_api::Scene;

/// Finding D-03: aborting a bracket opened before `load` must not replace the
/// loaded document with the one that was there before.
#[test]
fn aborting_a_bracket_from_before_a_load_keeps_the_loaded_document() {
    let mut other = Scene::new();
    let sketch = other.begin_ground_sketch().unwrap();
    other
        .sketch_add_segment(sketch, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
        .unwrap();
    let bytes = other.save();

    let mut scene = Scene::new();
    scene.history_bracket_open().unwrap();
    assert!(scene.load(&bytes).is_ok());
    let loaded = scene.state_hash();

    // Whether the stale abort errors or does nothing is the fix's choice.
    let _ = scene.history_bracket_abort();
    assert_eq!(
        scene.state_hash(),
        loaded,
        "the loaded document was replaced by the pre-load one"
    );
}
