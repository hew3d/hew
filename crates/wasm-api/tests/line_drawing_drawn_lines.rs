//! `Scene::line_drawing` (vector Line art and the SVG export) draws the
//! model's drawn lines, as the bitmap print does.

use wasm_api::Scene;

fn draw(scene: &Scene, opts: &str) -> Vec<f64> {
    let cam = r#"{"eye":[2.0,0.5,10.0],"target":[2.0,0.5,0.0],"up":[0.0,1.0,0.0],"projection":"parallel"}"#;
    let Ok(d) = scene.line_drawing(cam, opts, vec![], vec![], vec![], vec![]) else {
        panic!("line_drawing failed");
    };
    d.coords()
}

/// A drawing with no solid in it is not a blank page. A Selection extent
/// leaves loose lines out.
#[test]
fn a_drawn_line_is_in_the_drawing_and_not_in_a_selection() {
    let mut scene = Scene::new();
    let sketch = scene.begin_ground_sketch().unwrap();
    scene
        .sketch_add_segment(sketch, 1.0, 0.0, 0.0, 3.0, 0.0, 0.0)
        .unwrap();
    let c = draw(&scene, "{}");
    assert_eq!(c.len(), 4, "{c:?}");
    assert_eq!((c[2] - c[0]).abs(), 2.0);
    assert!(draw(&scene, r#"{"only":true}"#).is_empty());
}
