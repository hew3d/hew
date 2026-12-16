//! A `.skp` open and an import-as-the-document build a document of their
//! own and swap it in only on success:
//! a refused or dropped open leaves the live document
//! as it was, every mutator outside the open family refuses while an open
//! is pending, and a recorded open replays to the same document.
//!
//! Driven through the JS-free cores (`open_skp_begin_core`,
//! `open_skp_step_core`, `import_as_document_core`): the public wrappers
//! only convert their results to JS values, which cannot run natively.

use super::*;

const BOX: &[u8] = include_bytes!("../../skp-import/tests/fixtures/box-component.skp");
const GLB: &[u8] = include_bytes!("../../gltf-import/tests/fixtures/box.glb");
const STL: &[u8] = include_bytes!("../../stl-import/tests/fixtures/cube_binary.stl");

/// `box-component.skp` with 64 bytes of `0xff` at 10752: the reader accepts
/// the file at the begin and `ImportJob::finish` refuses it as
/// `SkpError::Unreadable` inside a step. The damage is pinned by
/// `crates/skp-import/tests/import_specs.rs`
/// (`a_file_of_which_the_fallback_reads_nothing_is_refused_as_unreadable`).
fn unreadable_skp() -> Vec<u8> {
    const OFFSET: usize = 10_752;
    const LEN: usize = 64;
    let mut b = BOX.to_vec();
    b[OFFSET..OFFSET + LEN].fill(0xff);
    b
}

/// A scene holding something of its own, with an undo step: the earlier
/// document an open must leave as it was.
fn earlier_document() -> Scene {
    let mut scene = Scene::new();
    scene.import_gltf_core(GLB).expect("the glb imports");
    assert!(!scene.doc.live_object_ids().is_empty());
    assert!(scene.can_scene_undo());
    scene
}

/// What must not change about the live document while an open is pending
/// or after one is refused.
#[derive(Debug, PartialEq)]
struct Snapshot {
    hash: u64,
    bytes: Vec<u8>,
    can_undo: bool,
    epoch: u64,
}

fn snapshot(scene: &Scene) -> Snapshot {
    Snapshot {
        hash: scene.doc.state_hash(),
        bytes: scene.doc.save_for_persistence(),
        can_undo: scene.doc.can_undo(),
        epoch: scene.doc_epoch,
    }
}

/// The pending open's own document's hash.
fn staged_hash(scene: &Scene) -> u64 {
    scene
        .pending_open
        .as_ref()
        .expect("an open is pending")
        .doc
        .state_hash()
}

/// Steps the open to its end, one item a step.
fn finish(scene: &mut Scene) -> Result<Box<OpenedSkp>, ApiError> {
    for _ in 0..100_000 {
        if let OpenStep::Done(opened) = scene.open_skp_step_core(0.0)? {
            return Ok(opened);
        }
    }
    panic!("the open never finished");
}

fn busy_message(e: ApiError) -> String {
    assert!(e.0.starts_with("DocumentBusy:"), "{}", e.0);
    e.0
}

#[test]
fn an_open_builds_its_own_document_and_swaps_it_in_at_the_end() {
    let mut scene = earlier_document();
    let before = snapshot(&scene);
    let first = scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    assert_eq!(first.phase, "shapes");
    let mut phases = vec![first.phase];
    loop {
        match scene.open_skp_step_core(0.0).unwrap() {
            OpenStep::Progress(p) => {
                // Every step but the last leaves the live document alone.
                assert_eq!(
                    snapshot(&scene),
                    before,
                    "the live document moved at {}",
                    p.phase
                );
                if phases.last() != Some(&p.phase) {
                    phases.push(p.phase);
                }
            }
            OpenStep::Done(opened) => {
                assert_eq!(opened.container, Scene::skp_container(BOX));
                assert!(!opened.container.is_empty());
                break;
            }
        }
    }
    assert_eq!(phases, ["shapes", "objects", "finishing", "source"]);
    assert!(scene.pending_open.is_none());
    assert_ne!(scene.doc.state_hash(), before.hash);
    assert!(scene.doc_epoch > before.epoch);
    // The file is the document's own: no undo back to blank, a source kept.
    assert!(!scene.can_scene_undo());
    assert!(scene.skp_source.is_some());
    // The same document an additive import into a blank one makes.
    let mut blank = Scene::new();
    blank.import_skp_core(BOX).unwrap();
    assert_eq!(scene.doc.state_hash(), blank.doc.state_hash());
}

#[test]
fn a_pending_open_refuses_every_other_mutator_and_leaves_both_documents() {
    let mut scene = earlier_document();
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    scene.open_skp_step_core(0.0).unwrap();
    let live = snapshot(&scene);
    let staged = staged_hash(&scene);

    let msg = busy_message(scene.begin_ground_sketch().unwrap_err());
    assert!(msg.contains("being opened"), "{msg}");
    busy_message(scene.scene_undo().err().expect("refused"));
    busy_message(scene.replay("{}").unwrap_err());
    // The guard every other mutator, the additive imports included, calls
    // first.
    busy_message(scene.ensure_not_busy().unwrap_err());

    assert_eq!(snapshot(&scene), live);
    assert_eq!(staged_hash(&scene), staged);
    // The open goes on from where it was.
    finish(&mut scene).unwrap();
    assert!(scene.begin_ground_sketch().is_ok());
}

/// One bus frame on a fresh attached connection: the reply's JSON.
fn bus(scene: &mut Scene, conn: u32, id: u32, method: &str, params: &str) -> serde_json::Value {
    let frame = format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#);
    let reply = scene
        .api_dispatch_reply(conn, &frame)
        .expect("a request is answered");
    serde_json::from_str(&reply).expect("a reply is JSON")
}

/// The bus is exempt from `ensure_not_busy` by name, so it carries its own
/// pending-open guard: a mutating method refuses `document_busy` while an
/// open is staging (an edit would land on the live document and be lost at
/// the swap), and a read-only one still answers.
#[test]
fn a_pending_open_refuses_a_mutating_bus_method_and_answers_a_read() {
    let mut scene = earlier_document();
    let conn = scene.api_connection_open();
    bus(&mut scene, conn, 1, "hew.meta.hello", r#"{"protocol":1}"#);
    bus(&mut scene, conn, 2, "hew.doc.attach", "{}");
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    scene.open_skp_step_core(0.0).unwrap();
    let live = snapshot(&scene);

    let refused = bus(
        &mut scene,
        conn,
        3,
        "hew.sketch.draw_rect",
        r#"{"plane":{"ground":true},"corner_a":[0,0,0],"corner_b":[1,1,0]}"#,
    );
    assert!(refused.get("result").is_none(), "{refused}");
    assert_eq!(
        refused["error"]["data"]["refusal"], "document_busy",
        "{refused}"
    );
    assert_eq!(snapshot(&scene), live, "a refused frame changes nothing");

    let read = bus(&mut scene, conn, 4, "hew.doc.health", "{}");
    assert!(read.get("result").is_some(), "{read}");
    assert_eq!(snapshot(&scene), live);

    // Once the open lands the bus works on the new document again.
    finish(&mut scene).unwrap();
    let after = bus(
        &mut scene,
        conn,
        5,
        "hew.sketch.draw_rect",
        r#"{"plane":{"ground":true},"corner_a":[0,0,0],"corner_b":[1,1,0]}"#,
    );
    assert!(after.get("result").is_some(), "{after}");
}

#[test]
fn a_step_advances_the_open() {
    let mut scene = earlier_document();
    let first = scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    let next = match scene.open_skp_step_core(0.0).unwrap() {
        OpenStep::Progress(p) => p,
        OpenStep::Done(_) => panic!("one item does not finish the box"),
    };
    assert_ne!(next, first, "the step did no work");
    assert!(scene.pending_open.is_some());
}

#[test]
fn a_second_begin_drops_the_staged_document() {
    let mut scene = earlier_document();
    let before = snapshot(&scene);
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    // Into the objects stage, so the staged document holds something.
    while scene
        .pending_open
        .as_ref()
        .unwrap()
        .doc
        .live_object_ids()
        .is_empty()
    {
        scene.open_skp_step_core(0.0).unwrap();
    }
    let progressed = staged_hash(&scene);
    let again = scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    assert_eq!(again.phase, "shapes");
    assert_ne!(staged_hash(&scene), progressed);
    assert!(
        scene
            .pending_open
            .as_ref()
            .unwrap()
            .doc
            .live_object_ids()
            .is_empty()
    );
    assert_eq!(snapshot(&scene), before);
    finish(&mut scene).unwrap();
}

#[test]
fn a_load_drops_the_staged_document() {
    let mut scene = earlier_document();
    let (other, other_hash) = {
        let mut s = Scene::new();
        s.import_stl_core(STL, 0.001, None).unwrap();
        (s.doc.save_for_persistence(), s.doc.state_hash())
    };
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    scene.open_skp_step_core(0.0).unwrap();
    scene.load_core(&other).unwrap();
    assert!(scene.pending_open.is_none());
    assert_eq!(scene.doc.state_hash(), other_hash);
    let Err(e) = scene.open_skp_step_core(0.0) else {
        panic!("no open");
    };
    assert_eq!(e.0, "SKP: no open under way");
    // A load that fails keeps the open.
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    assert!(scene.load_core(b"not a hew file").is_err());
    assert!(scene.pending_open.is_some());
}

#[test]
fn a_refused_open_leaves_the_document_as_it_was() {
    let mut scene = earlier_document();
    let before = snapshot(&scene);
    let first = scene.open_skp_begin_core(unreadable_skp()).unwrap();
    assert_eq!(first.phase, "shapes");
    let Err(e) = finish(&mut scene) else {
        panic!("refused");
    };
    assert!(e.0.starts_with("SKP: "), "{}", e.0);
    assert!(e.0.contains("could not read the model"), "{}", e.0);
    assert!(scene.pending_open.is_none());
    assert!(scene.skp_source.is_none());
    assert_eq!(snapshot(&scene), before);
    // The earlier document is live and editable, and its undo is its own.
    scene.scene_undo().expect("the earlier import undoes");
    assert!(scene.doc.live_object_ids().is_empty());
}

#[test]
fn a_begin_the_reader_refuses_leaves_the_document_and_no_open() {
    let mut scene = earlier_document();
    let before = snapshot(&scene);
    let Err(e) = scene.open_skp_begin_core(b"not a sketchup file".to_vec()) else {
        panic!("refused");
    };
    assert!(e.0.starts_with("SKP: "), "{}", e.0);
    assert!(scene.pending_open.is_none());
    assert_eq!(snapshot(&scene), before);
}

#[test]
fn the_open_family_refuses_inside_a_plugin_compound() {
    let mut scene = earlier_document();
    scene
        .register_plugin_commands(
            "org.hew3d.test",
            r#"[{"id":"hold","class":"mutating","summary":"Holds.","permission":"model.write"}]"#,
        )
        .expect("registers");
    let conn = scene.api_connection_open();
    for frame in [
        r#"{"jsonrpc":"2.0","id":0,"method":"hew.meta.hello","params":{"protocol":1}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.attach","params":{}}"#,
    ] {
        scene.api_dispatch(conn, frame).expect("answers");
    }
    let tagged = scene
        .api_dispatch(
            conn,
            r#"{"jsonrpc":"2.0","id":2,"method":"org.hew3d.test.hold","params":{}}"#,
        )
        .expect("answers");
    let v: serde_json::Value = serde_json::from_str(&tagged).unwrap();
    let forward = v["pending"]["token"].as_u64().expect("forwarded");
    let kt = scene.compound_begin(conn, forward).expect("opens");
    let blank = blank_document_bytes();
    let msg = busy_message(scene.load_core(&blank).unwrap_err());
    assert!(msg.contains("plugin"), "{msg}");
    busy_message(scene.ensure_no_compound().unwrap_err());
    scene.compound_abort(kt).expect("aborts");
    scene.load_core(&blank).unwrap();
}

/// An open the app abandons after a step refused (a compound opened
/// between steps) must not stay pending: the app toasts and gives up, and
/// every mutator would otherwise refuse `DocumentBusy` until the next open
/// or load. Driven through the public step, whose refusal converts to a JS
/// error that cannot be built natively; the panic is the conversion, and
/// what the open left behind is what is checked.
#[test]
fn an_open_whose_step_is_refused_for_a_plugin_compound_is_no_longer_pending() {
    let mut scene = earlier_document();
    scene
        .register_plugin_commands(
            "org.hew3d.test",
            r#"[{"id":"hold","class":"mutating","summary":"Holds.","permission":"model.write"}]"#,
        )
        .expect("registers");
    let conn = scene.api_connection_open();
    for frame in [
        r#"{"jsonrpc":"2.0","id":0,"method":"hew.meta.hello","params":{"protocol":1}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.attach","params":{}}"#,
    ] {
        scene.api_dispatch(conn, frame).expect("answers");
    }
    // The plugin command is forwarded before the open begins: the bus
    // refuses a mutating method (a plugin's included) while one is pending,
    // so the compound can only open between steps for a command that was
    // already running.
    let tagged = scene
        .api_dispatch(
            conn,
            r#"{"jsonrpc":"2.0","id":2,"method":"org.hew3d.test.hold","params":{}}"#,
        )
        .expect("answers");
    let v: serde_json::Value = serde_json::from_str(&tagged).unwrap();
    let forward = v["pending"]["token"].as_u64().expect("forwarded");
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    let kt = scene.compound_begin(conn, forward).expect("opens");

    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = scene.open_skp_step(0.0);
    }));
    assert!(refused.is_err(), "the step must refuse inside a compound");
    scene.compound_abort(kt).expect("aborts");
    assert!(
        scene.pending_open.is_none(),
        "the refused step left the open pending"
    );
    assert!(scene.ensure_not_busy().is_ok());
    assert!(scene.begin_ground_sketch().is_ok());
}

#[test]
fn import_as_the_document_replaces_on_success_and_keeps_on_refusal() {
    let mut scene = earlier_document();
    let before = snapshot(&scene);
    let Err(e) = scene.import_as_document_core(&ImportFile::Skp(&unreadable_skp())) else {
        panic!("refused");
    };
    assert!(e.0.contains("could not read the model"), "{}", e.0);
    assert_eq!(snapshot(&scene), before);
    let Err(e) = scene.import_as_document_core(&ImportFile::Stl {
        bytes: b"solid nothing\nendsolid nothing\n",
        unit_scale: 0.001,
        name: None,
    }) else {
        panic!("refused");
    };
    assert!(e.0.starts_with("STL: "), "{}", e.0);
    assert_eq!(snapshot(&scene), before);

    let (report, _) = scene
        .import_as_document_core(&ImportFile::Stl {
            bytes: STL,
            unit_scale: 0.001,
            name: Some("cube".into()),
        })
        .unwrap();
    assert!(report.objects_created > 0);
    let mut blank = Scene::new();
    blank
        .import_stl_core(STL, 0.001, Some("cube".into()))
        .unwrap();
    assert_eq!(scene.doc.state_hash(), blank.doc.state_hash());
    // An import stays one undo step, back to the blank document.
    assert!(scene.can_scene_undo());
    scene.scene_undo().unwrap();
    assert!(scene.doc.live_object_ids().is_empty());

    let no_images = ImageMap::new();
    let other = ImportFile::of_kind("obj", STL, &no_images, 1.0, None);
    assert!(matches!(other, Err(ApiError(m)) if m.starts_with("BadFormat:")));
}

#[test]
fn import_as_the_document_drops_a_pending_open() {
    let mut scene = earlier_document();
    scene.open_skp_begin_core(BOX.to_vec()).unwrap();
    scene
        .import_as_document_core(&ImportFile::Gltf(GLB))
        .unwrap();
    assert!(scene.pending_open.is_none());
}

/// Records `body` on `scene` and returns the recording JSON and the
/// document it left.
fn recorded(scene: &mut Scene, body: impl FnOnce(&mut Scene)) -> (String, Vec<u8>, u64) {
    recording::reset();
    scene.start_recording();
    body(scene);
    scene.stop_recording();
    let bytes = scene.doc.save_for_persistence();
    let hash = scene.doc.state_hash();
    (scene.take_recording(), bytes, hash)
}

#[test]
fn a_recorded_open_replays_to_the_same_document() {
    let mut scene = Scene::new();
    let (json, bytes, hash) = recorded(&mut scene, |scene| {
        scene.import_gltf_core(GLB).unwrap();
        // A refused open records nothing.
        scene.open_skp_begin_core(unreadable_skp()).unwrap();
        assert!(finish(scene).is_err());
        scene.open_skp_begin_core(BOX.to_vec()).unwrap();
        finish(scene).unwrap();
        // An edit after the open, on the opened document.
        scene.begin_ground_sketch().unwrap();
    });
    let rec: recording::Recording = serde_json::from_str(&json).unwrap();
    let methods: Vec<&str> = rec
        .calls
        .iter()
        .map(|c| match c {
            recording::RecordedCall::ImportGltf { .. } => "import_gltf",
            recording::RecordedCall::Load { .. } => "load",
            recording::RecordedCall::ImportSkp { .. } => "import_skp",
            recording::RecordedCall::BeginGroundSketch => "begin_ground_sketch",
            _ => "other",
        })
        .collect();
    assert_eq!(
        methods,
        ["import_gltf", "load", "import_skp", "begin_ground_sketch"]
    );
    assert!(matches!(
        &rec.calls[1],
        recording::RecordedCall::Load { bytes } if *bytes == blank_document_bytes()
    ));

    let mut replayed = Scene::new();
    let replayed_hash = replayed.replay(&json).unwrap();
    assert_eq!(replayed_hash, hash);
    assert_eq!(replayed_hash, rec.golden_hash);
    assert_eq!(replayed.doc.save_for_persistence(), bytes);
    recording::reset();
}

#[test]
fn a_recorded_import_as_the_document_replays_to_the_same_document() {
    let mut scene = Scene::new();
    let (json, bytes, hash) = recorded(&mut scene, |scene| {
        scene.import_gltf_core(GLB).unwrap();
        assert!(
            scene
                .import_as_document_core(&ImportFile::Skp(&unreadable_skp()))
                .is_err()
        );
        scene
            .import_as_document_core(&ImportFile::Stl {
                bytes: STL,
                unit_scale: 0.001,
                name: Some("cube".into()),
            })
            .unwrap();
        scene.begin_ground_sketch().unwrap();
    });
    let rec: recording::Recording = serde_json::from_str(&json).unwrap();
    assert_eq!(
        rec.calls.len(),
        4,
        "gltf, load, stl, sketch: {:?}",
        rec.calls.len()
    );
    let mut replayed = Scene::new();
    assert_eq!(replayed.replay(&json).unwrap(), hash);
    assert_eq!(replayed.doc.save_for_persistence(), bytes);
    recording::reset();
}
