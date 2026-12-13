//! Executable specs for recording and replaying a blend whose spec carries
//! the person's pick: the call is recorded as received, so a replay makes
//! the same document, pick included, and a spec without a pick is recorded
//! as it always was.

use wasm_api::Scene;

/// A 1 m box on the ground.
fn unit_box(scene: &mut Scene) -> u64 {
    let sketch = scene.begin_ground_sketch().unwrap();
    let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for i in 0..4 {
        let ((ax, ay), (bx, by)) = (c[i], c[(i + 1) % 4]);
        scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    scene.extrude_region(sketch, region, 1.0).unwrap()
}

/// The box's top edge along y = 0.
fn front_edge(scene: &Scene) -> u64 {
    scene
        .pick_solid_edge(0.5, 0.02, 10.0, 0.0, 0.0, -1.0, 0.05)
        .unwrap()
        .expect("the top edge is in range")
        .edge()
}

struct Recorded {
    scene: Scene,
    spec: String,
    json: String,
    golden: u64,
}

/// Records a box and one round on its front edge, the spec ending in
/// `extra`.
fn record(extra: impl FnOnce(u64) -> String) -> Recorded {
    let mut scene = Scene::new();
    scene.start_recording();
    let obj = unit_box(&mut scene);
    let e = front_edge(&scene);
    let spec = format!(
        r#"{{"edges":["{e}"],"profile":{{"kind":"round","radius":0.1,"segments":6}}{}}}"#,
        extra(e)
    );
    scene.blend_edges(obj, &spec).unwrap();
    scene.stop_recording();
    let golden = scene.state_hash();
    let json = scene.take_recording();
    Recorded {
        scene,
        spec,
        json,
        golden,
    }
}

/// The spec as the recording holds it: a JSON string inside the recording.
fn holds_spec(r: &Recorded) -> bool {
    let quoted = serde_json::to_string(&r.spec).unwrap();
    r.json.contains(&quoted)
}

/// The zip entries are stored, so a manifest key is in the file's bytes.
fn writes_picks(bytes: &[u8]) -> bool {
    bytes.windows(13).any(|w| w == b"\"blend_picks\"")
}

fn replayed(r: &Recorded) -> Scene {
    let mut scene = Scene::new();
    assert_eq!(scene.replay(&r.json).unwrap(), r.golden);
    assert_eq!(scene.save(), r.scene.save());
    scene
}

#[test]
fn a_recorded_blend_with_a_pick_replays_to_the_same_state() {
    let r = record(|e| format!(r#","pick":{{"exact":["{e}"]}}"#));
    assert!(holds_spec(&r), "recorded as received: {}", r.json);
    replayed(&r);
}

/// The state hash leaves the pick out, so the saved file says whether the
/// replay made it.
#[test]
fn a_replayed_blend_keeps_its_pick() {
    let r = record(|e| format!(r#","pick":{{"exact":["{e}"]}}"#));
    assert!(writes_picks(&r.scene.save()), "the live document");
    assert!(writes_picks(&replayed(&r).save()), "the replayed document");
}

#[test]
fn a_recorded_blend_without_a_pick_keeps_its_bytes() {
    let r = record(|_| String::new());
    assert!(holds_spec(&r), "recorded as received: {}", r.json);
    assert!(!r.json.contains("pick\\\""), "{}", r.json);
    assert!(!writes_picks(&replayed(&r).save()));
}

/// The recording of [`record`] with no pick, as written before specs could
/// carry one.
const BEFORE_PICKS: &str = r#"{"version":2,"calls":[{"method":"begin_ground_sketch"},{"method":"sketch_add_segment","sketch":4294967297,"a":[0.0,0.0,0.0],"b":[1.0,0.0,0.0]},{"method":"sketch_add_segment","sketch":4294967297,"a":[1.0,0.0,0.0],"b":[1.0,1.0,0.0]},{"method":"sketch_add_segment","sketch":4294967297,"a":[1.0,1.0,0.0],"b":[0.0,1.0,0.0]},{"method":"sketch_add_segment","sketch":4294967297,"a":[0.0,1.0,0.0],"b":[0.0,0.0,0.0]},{"method":"extrude_region","sketch":4294967297,"region":4294967297,"distance":1.0},{"method":"blend_edges","object":4294967297,"spec":"{\"edges\":[\"4294967305\"],\"profile\":{\"kind\":\"round\",\"radius\":0.1,\"segments\":6}}"}],"golden_hash":16051619201748244865}"#;

/// An older recording replays to the hash it holds, and the same calls are
/// still recorded byte for byte.
#[test]
fn a_recording_made_before_picks_replays_and_is_written_the_same() {
    assert_eq!(record(|_| String::new()).json, BEFORE_PICKS);
    let mut scene = Scene::new();
    let hash = scene.replay(BEFORE_PICKS).unwrap();
    assert!(BEFORE_PICKS.ends_with(&format!(r#""golden_hash":{hash}}}"#)));
    assert!(!writes_picks(&scene.save()));
}

/// A spec read and written again gains no `pick` key when it has none, and
/// keeps both lists when it has one.
#[test]
fn the_spec_writes_its_pick_only_when_it_has_one() {
    let without =
        r#"{"edges":["4294967297"],"profile":{"kind":"round","radius":0.1,"segments":6}}"#;
    let spec: kernel::BlendSpec = serde_json::from_str(without).unwrap();
    assert!(spec.pick.is_none());
    let written = serde_json::to_value(&spec).unwrap();
    assert!(written.get("pick").is_none(), "{written}");

    let with = r#"{"edges":["4294967297"],"profile":{"kind":"round","radius":0.1,"segments":6},"pick":{"follow":["4294967297"]}}"#;
    let spec: kernel::BlendSpec = serde_json::from_str(with).unwrap();
    let pick = spec.pick.as_ref().expect("a pick");
    assert_eq!((pick.follow.len(), pick.exact.len()), (1, 0));
    let written = serde_json::to_value(&spec).unwrap();
    assert_eq!(written["pick"]["follow"], serde_json::json!(["4294967297"]));
}
