//! `ref_resolution_failed` on a `/region_id` that is missing because the
//! draw made several regions: the explanation and `detail` say how many.

#[path = "common/spec_session.rs"]
mod spec_session;

use serde_json::{Value, json};
use spec_session::Session;

const BAD_REF: &str = "outline#/region_id";

const BOWTIE: [[f64; 2]; 5] = [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]];

fn labeled(mut command: Value, label: &str) -> Value {
    command["as"] = json!(label);
    command
}

fn draw(points: &[[f64; 2]], detached: bool) -> Value {
    let points: Vec<Value> = points.iter().map(|p| json!([p[0], p[1], 0])).collect();
    json!({ "method": "hew.sketch.draw_line",
            "params": { "plane": { "ground": true }, "points": points, "detached": detached } })
}

fn extrude(reference: &str) -> Value {
    json!({ "method": "hew.solid.extrude",
            "params": { "region": { "$ref": reference }, "distance": 1.0 } })
}

/// Asserts the refusal says the draw made `n` regions.
fn assert_region_count(data: &Value, n: u64) {
    assert_eq!(data["refusal"], "ref_resolution_failed", "{data}");
    assert_eq!(data["failed_index"], 1, "{data}");
    assert_eq!(data["detail"]["reference"], BAD_REF, "{data}");
    assert_eq!(data["detail"]["region_count"], n, "{data}");
    let explanation = data["explanation"].as_str().expect("text");
    assert!(explanation.contains("region_ids"), "{explanation}");
    assert!(
        explanation
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == n.to_string()),
        "the count {n}: {explanation}"
    );
}

fn run(commands: Vec<Value>) -> Value {
    Session::new().refused("hew.doc.transact", json!({ "commands": commands }))
}

#[test]
fn a_detached_outline_running_corner_to_corner_reports_two_regions() {
    let mut s = Session::new();
    let rect = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "ground": true }, "corner_a": [0, 0, 0], "corner_b": [1, 1, 0] }),
    );
    s.ok(
        "hew.solid.extrude",
        json!({ "region": rect["region_id"], "distance": 1.0 }),
    );
    let outline = draw(
        &[
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.5, 1.5],
            [0.0, 1.0],
            [0.0, 0.0],
        ],
        true,
    );
    let data = s.refused(
        "hew.doc.transact",
        json!({ "commands": [labeled(outline, "outline"), extrude(BAD_REF)] }),
    );
    assert_region_count(&data, 2);
}

#[test]
fn a_bowtie_reports_two_regions() {
    let data = run(vec![
        labeled(draw(&BOWTIE, false), "outline"),
        extrude(BAD_REF),
    ]);
    assert_region_count(&data, 2);
}

#[test]
fn an_open_line_reports_no_regions() {
    let data = run(vec![
        labeled(draw(&[[0.0, 0.0], [1.0, 0.0]], false), "outline"),
        extrude(BAD_REF),
    ]);
    assert_region_count(&data, 0);
}

#[test]
fn an_open_line_is_not_told_to_reference_a_region_id() {
    let data = run(vec![
        labeled(draw(&[[0.0, 0.0], [1.0, 0.0]], false), "outline"),
        extrude(BAD_REF),
    ]);
    assert_eq!(data["detail"]["region_count"], 0, "{data}");
    let explanation = data["explanation"].as_str().expect("text");
    // There is no id to reference, so the text must not offer one.
    assert!(!explanation.contains("region_ids/0"), "{explanation}");
    assert!(!explanation.contains("one of those ids"), "{explanation}");
    assert!(explanation.contains("closed no loop"), "{explanation}");
}

#[test]
fn other_unresolved_references_are_unchanged() {
    // Other paths on the same two-region result.
    for reference in ["outline#/curve_id", "outline#/region_ids/5"] {
        let data = run(vec![
            labeled(draw(&BOWTIE, false), "outline"),
            extrude(reference),
        ]);
        assert_eq!(data["refusal"], "ref_resolution_failed", "{data}");
        assert_eq!(data["detail"], json!({ "reference": reference }));
    }
    // `/region_id` on a result that lists no regions at all.
    let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]];
    let data = run(vec![
        labeled(draw(&square, false), "outline"),
        labeled(extrude(BAD_REF), "solid"),
        extrude("solid#/region_id"),
    ]);
    assert_eq!(data["refusal"], "ref_resolution_failed", "{data}");
    assert_eq!(data["detail"], json!({ "reference": "solid#/region_id" }));
}
