//! The cost of reading and writing a `.hew` file grows with the file, not
//! with its square or worse. Each spec compares two files of about the same
//! size that differ only in the shape the cost depends on, timed in turns
//! (best of three), so the ratio holds on a busy machine where an absolute
//! limit would not. The nested-component spec instead races a walk whose
//! correct cost is microseconds against one that would take minutes.
//!
//! ```text
//! cargo test -p kernel --test all hew_file_cost_specs:: -- --nocapture
//! ```

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::common::format_scan as raw;
use crate::common::future_file::{Feature, Kit};
use crate::common::sketch_ladder::{self, Ladder, Leaf};
use kernel::{Document, Plane, Point3, read_item_summary};
use serde_json::{Value, json};

/// The best of three timings of `f`, taken in turn with `g`'s, so both see
/// the same machine load.
fn race(f: impl Fn(), g: impl Fn()) -> (Duration, Duration) {
    let (mut a, mut b) = (Duration::MAX, Duration::MAX);
    for _ in 0..3 {
        let t = Instant::now();
        f();
        a = a.min(t.elapsed());
        let t = Instant::now();
        g();
        b = b.min(t.elapsed());
    }
    (a, b)
}

/// `bytes` with its manifest rewritten by `edit`.
fn with_manifest(bytes: &[u8], edit: impl Fn(&mut Value)) -> Vec<u8> {
    let mut zip = raw::read_zip(bytes).unwrap();
    for (name, data) in zip.iter_mut() {
        if name == "manifest.json" {
            let mut m: Value = serde_json::from_slice(data).unwrap();
            edit(&mut m);
            *data = serde_json::to_vec_pretty(&m).unwrap();
        }
    }
    raw::write_zip(&zip)
}

// ───────────────────────────── nested definitions whose leaves are empty

/// `levels` component definitions: each but the last holds two member
/// instances of the next, the last holds nothing, and one world instance
/// places the first. The placement count is zero at every level, so the
/// width bound passes; the instance paths number 2^(levels - 1).
fn empty_leaf_chain(levels: usize) -> Vec<u8> {
    let id = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    with_manifest(&Document::new().save(), |m| {
        let mut sid = 1u64;
        let mut comps = Vec::new();
        let mut insts = Vec::new();
        for l in 0..levels {
            let mut members = Vec::new();
            if l + 1 < levels {
                for _ in 0..2 {
                    members.push(json!({"kind": "instance", "id": insts.len()}));
                    insts.push(json!({
                        "id": insts.len(), "sid": sid, "def": l + 1, "pose": id, "owner": l
                    }));
                    sid += 1;
                }
            }
            comps.push(json!({"id": l, "sid": sid, "members": members}));
            sid += 1;
        }
        let root = insts.len();
        insts.push(json!({"id": root, "sid": sid, "def": 0, "pose": id}));
        m["components"] = json!(comps);
        m["instances"] = json!(insts);
        m["roots"] = json!([{"kind": "instance", "id": root}]);
    })
}

/// A file of nested definitions that place nothing loads and opens at once: every expansion an open runs (the renderer's and
/// the inference scene's placements, their shown and inherited flags, the
/// drawn lines inside definitions) has nothing to report and must not walk
/// every instance path to find that out. 28 levels is 2^27 paths: minutes
/// of walking where the answer takes microseconds.
#[test]
fn nested_definitions_with_empty_leaves_open_without_walking_every_path() {
    let bytes = empty_leaf_chain(28);
    assert!(bytes.len() < 32 * 1024, "{} bytes", bytes.len());
    let doc = Document::load(&bytes).unwrap_or_else(|e| {
        panic!("the crafted file must load, or the spec measures nothing: {e:?}")
    });
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let world = doc.instance_ids();
        assert_eq!(world.len(), 1, "one world instance");
        let def = doc.instance_def(world[0]).unwrap();
        type Step = Box<dyn Fn(&Document) -> usize>;
        let steps: [(&str, Step); 5] = [
            (
                "expanded_placements",
                Box::new(|d| d.expanded_placements().len()),
            ),
            (
                "expanded_def_placements",
                Box::new(move |d| d.expanded_def_placements(def).len()),
            ),
            (
                "expanded_def_placements_shown",
                Box::new(move |d| d.expanded_def_placements_shown(def).len()),
            ),
            (
                "instance_expanded_inherited",
                Box::new(move |d| d.instance_expanded_inherited(world[0]).len()),
            ),
            (
                "expanded_def_sketch_placements",
                Box::new(move |d| d.expanded_def_sketch_placements(def).len()),
            ),
        ];
        for (name, step) in steps {
            let _ = tx.send(Err(name));
            assert_eq!(step(&doc), 0, "{name} places nothing");
        }
        let _ = tx.send(Ok(()));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut at = "starting";
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Ok(())) => return,
            Ok(Err(name)) => at = name,
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the walk panicked in {at}"),
            Err(mpsc::RecvTimeoutError::Timeout) => panic!(
                "{at} still walking after 10 s: it visits every one of the 2^27 instance \
                 paths of definitions that place nothing"
            ),
        }
    }
}

// ───────────────────── unknown keys below a known sub-object of a newer file

/// A container-34 file whose `camera` holds `k` keys this build does not
/// know, each named differently; or, with `nested` false, the same keys at
/// the top level of the manifest, where no probe is needed: the same bytes
/// and the same number of carried keys.
fn camera_with_unknown_keys(k: usize, nested: bool) -> Vec<u8> {
    let camera = "\"projection\":\"perspective\",\"fov_deg\":45.0,\"parallel_height\":1.0,\
                  \"eye\":[1,1,1],\"target\":[0,0,0],\"up\":[0,0,1]";
    let kit = Kit::from_saved(&Document::new().save());
    if nested {
        let keys: Vec<String> = (0..k).map(|i| format!("\"future_k{i}\":1")).collect();
        kit.top_key("camera", &format!("{{{camera},{}}}", keys.join(",")))
            .finish()
    } else {
        let mut kit = kit.top_key("camera", &format!("{{{camera}}}"));
        for i in 0..k {
            kit = kit.top_key(&format!("future_k{i}"), "1");
        }
        kit.finish()
    }
}

/// Opening a newer file sorts every unknown key it finds: carried data, or
/// a baseline field the typed manifest wrote back as absent. That sort must
/// not cost one parse of the whole manifest per distinct key name, or a
/// file of a few thousand keys inside `camera` takes seconds to open and
/// to list in a library folder.
#[test]
fn many_distinct_unknown_keys_below_a_known_object_open_in_linear_time() {
    let k = 3000;
    let nested = camera_with_unknown_keys(k, true);
    let flat = camera_with_unknown_keys(k, false);
    assert!(
        nested.len().abs_diff(flat.len()) < nested.len() / 4,
        "about the same bytes"
    );
    Document::load(&nested).expect("the nested file opens");
    Document::load(&flat).expect("the flat file opens");

    let (n, f) = race(
        || drop(Document::load(&nested).unwrap()),
        || drop(Document::load(&flat).unwrap()),
    );
    println!("load: {k} keys in camera {n:?}, the same keys at the top level {f:?}");
    assert!(
        n < f * 5,
        "{k} unknown keys inside camera open {:.0}x slower than the same keys at the top \
         level ({n:?} against {f:?}): one whole-manifest parse per key",
        n.as_secs_f64() / f.as_secs_f64()
    );

    let (n, f) = race(
        || drop(read_item_summary(&nested).unwrap()),
        || drop(read_item_summary(&flat).unwrap()),
    );
    println!("summary: {k} keys in camera {n:?}, the same keys at the top level {f:?}");
    assert!(
        n < f * 5,
        "the library summary of {k} unknown keys inside camera is {:.0}x slower ({n:?} \
         against {f:?})",
        n.as_secs_f64() / f.as_secs_f64()
    );
}

// ───────────────────────────────── the library summary's profile-chain test

/// One world sketch of `n` edges on the x axis: an open chain, or with
/// `closed` the same edges with the last one turned back to the start.
fn one_sketch(n: usize, closed: bool) -> Vec<u8> {
    let mut d = Document::new();
    let s = d.add_sketch(
        Plane::from_polygon(&[
            Point3::ORIGIN,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .unwrap(),
    );
    d.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::ORIGIN, Point3::new(1.0, 0.0, 0.0))
        .unwrap();
    with_manifest(&d.save(), |m| {
        m["sketches"][0]["vertices"] = (0..=n).map(|i| json!({"id": i, "p": [i, 0, 0]})).collect();
        m["sketches"][0]["edges"] = (0..n)
            .map(|i| {
                let to = if closed && i + 1 == n { 0 } else { i + 1 };
                json!({"id": i, "from": i, "to": to})
            })
            .collect();
    })
}

/// A library listing reads a summary of every item, which asks whether the
/// item is one drawn profile. Following the chain must look up each next
/// edge, not rescan the edge list from the start at every step.
#[test]
fn profile_chain_summary_follows_the_chain_in_linear_time() {
    let n = 10_000;
    let chain = one_sketch(n, false);
    let ring = one_sketch(n, true);
    assert!(read_item_summary(&chain).unwrap().profile_chain_only);
    assert!(!read_item_summary(&ring).unwrap().profile_chain_only);

    let (c, r) = race(
        || drop(read_item_summary(&chain).unwrap()),
        || drop(read_item_summary(&ring).unwrap()),
    );
    println!("summary of {n} edges: open chain {c:?}, closed ring {r:?}");
    assert!(
        c < r * 4,
        "the summary of an open chain of {n} edges is {:.0}x slower than of the same \
         edges closed ({c:?} against {r:?}): the chain walk rescans every edge per step",
        c.as_secs_f64() / r.as_secs_f64()
    );
}

// ─────────────────────────────── saving keys carried on many entries

/// A container-34 file of `n` guide points; the `keyed` guides carry a
/// keep key of a newer build.
fn guides_with_keys(n: usize, keyed: std::ops::Range<usize>) -> Vec<u8> {
    let mut plain = Document::new();
    plain.add_guide_point(Point3::ORIGIN).unwrap();
    let base = with_manifest(&plain.save(), |m| {
        let one = m["guides"][0].clone();
        let first = one["sid"].as_u64().unwrap();
        m["guides"] = (0..n)
            .map(|i| {
                let mut g = one.clone();
                g["id"] = i.into();
                g["sid"] = (first + i as u64).into();
                g["p"] = json!([i, 0, 0]);
                g
            })
            .collect();
        if let Some(next) = m.get("next_sid").and_then(Value::as_u64) {
            m["next_sid"] = (next + n as u64).into();
        }
    });
    let mut kit =
        Kit::from_saved(&base).feature(Feature::new("future-keep", "keep", &["guides.future_k"]));
    for i in keyed {
        kit = kit.entry_key("guides", i, "future_k", "1");
    }
    kit.finish()
}

/// Every save of a newer file decides, per carried key, whether its owner
/// is still in the output. That lookup must not scan the output's entries
/// from the start for every key: the same keys on the last entries of a
/// long array must save about as fast as on the first.
#[test]
fn saving_keys_carried_on_late_entries_costs_what_early_entries_cost() {
    let (n, keys) = (8000, 1000);
    let early = Document::load(&guides_with_keys(n, 0..keys)).unwrap();
    let late = Document::load(&guides_with_keys(n, n - keys..n)).unwrap();
    for d in [&early, &late] {
        let zip = raw::read_zip(&d.save()).unwrap();
        let manifest = zip
            .iter()
            .find(|(name, _)| name == "manifest.json")
            .unwrap();
        let text = String::from_utf8_lossy(&manifest.1).into_owned();
        assert_eq!(
            text.matches("\"future_k\"").count(),
            keys,
            "every key is carried"
        );
    }

    let (l, e) = race(|| drop(late.save()), || drop(early.save()));
    println!("save of {n} guides, {keys} keyed: on the last {l:?}, on the first {e:?}");
    assert!(
        l < e * 2,
        "saving {keys} carried keys on the last of {n} entries is {:.1}x slower than on the \
         first ({l:?} against {e:?}): each key's owner is found by a scan from the start",
        l.as_secs_f64() / e.as_secs_f64()
    );
}

// ───────────────────── nested definitions whose drawings are all deleted

/// The drawing twin of
/// [`nested_definitions_with_empty_leaves_open_without_walking_every_path`]:
/// a definition whose drawing was deleted draws nothing, so the walk of the
/// drawn lines skips every path to it.
#[test]
fn deleted_drawings_under_nested_definitions_list_without_walking_every_path() {
    let mut doc = Document::new();
    let (def, inst) = sketch_ladder::unit_component(&mut doc, Leaf::Drawing);
    for s in doc.def_member_sketches(def).unwrap() {
        doc.delete_sketch(s).unwrap();
    }
    // 2^27 instance paths and nothing placed.
    let top = Ladder::from(&mut doc, def, inst, 27).defs[27];
    assert_eq!(doc.def_placement_count(top), 0);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(doc.expanded_def_sketch_placements(top).len());
    });
    let listed = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("still walking the 2^27 instance paths after 10 s");
    assert_eq!(listed, 0);
}
