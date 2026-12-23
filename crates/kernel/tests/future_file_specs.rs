//! Executable specs for the future-proof-files design (docs/design/
//! future-proof-files.md, decisions D1 to D27). Written first, by an agent
//! that wrote no reader code: they define what the reader, the writer and
//! the freeze machinery must do for files from a newer build.
//!
//! Naming: every spec starts with the decision it covers (`d6_...`), so a
//! failure names the decision. Most specs fail today, by `todo!()` in a
//! `// W0 stub` or by an assertion; the ones that already pass say so in
//! their doc comment (they pin the baseline).
//!
//! The files come from the kit in `tests/common/future_file.rs`: a file the
//! baseline writer saved, with future data written into it. Every name the
//! kit uses begins `future-`; no build defines any. `W4` registers one
//! probe feature, `format-probe-ref` (see `leftover.hew`), under the
//! `format-probe` cargo feature.

use kernel::carry::{CarryRule, FeatureDef, NewerData};
use kernel::{
    DecodeError, Document, DocumentError, EntityRef, GeometryBlock, LoadError, NodeId, Object,
    ObjectId, Point3, Transform, Vec3,
};

use crate::common::format_scan as raw;
use crate::common::future_file::{self as ff, Feature, Fixture, Kit};

// ──────────────────────────────────────────────────────────────── helpers

fn scan(bytes: &[u8]) -> raw::Scan {
    raw::scan(bytes).expect("a raw container scan")
}

fn load(fx: &Fixture) -> Document {
    Document::load(&fx.bytes).unwrap_or_else(|e| panic!("{} should load: {e:?}", fx.name))
}

fn load_report(bytes: &[u8]) -> (Document, NewerData) {
    Document::load_with_report(bytes).unwrap_or_else(|e| panic!("should load: {e:?}"))
}

/// The newer-data facts of `doc` now. Takes `&mut` so the spec compiles
/// whether the query needs `&self` or `&mut self` (the design leaves the
/// ring cursor's home open).
fn facts(doc: &mut Document) -> NewerData {
    doc.newer_data()
}

fn obj(doc: &Document, fx: &Fixture, role: &str) -> ObjectId {
    ff::object_by_sid(doc, fx.sid(role))
}

fn node(doc: &Document, fx: &Fixture, role: &str) -> NodeId {
    ff::node_by_sid(doc, fx.sid(role))
}

fn nudge(doc: &mut Document, o: ObjectId) {
    doc.transform_object(o, &ff::shift(0.25)).expect("edit");
}

/// `bytes` with the manifest's `app_version` blanked, as the zip entries.
fn without_app_version(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    raw::read_zip(bytes)
        .expect("zip")
        .into_iter()
        .map(|(n, b)| {
            if n != "manifest.json" {
                return (n, b);
            }
            let text = String::from_utf8(b).expect("utf-8");
            let key = "\"app_version\": \"";
            let at = text.find(key).expect("app_version") + key.len();
            let end = at + text[at..].find('"').unwrap();
            (n, format!("{}{}", &text[..at], &text[end..]).into_bytes())
        })
        .collect()
}

fn manifest_text(bytes: &[u8]) -> String {
    let z = raw::read_zip(bytes).unwrap();
    String::from_utf8(z.into_iter().find(|(n, _)| n == "manifest.json").unwrap().1).unwrap()
}

/// The sids of the objects in `scan` whose entry has post-baseline `key`.
fn objects_with_key(s: &raw::Scan, key: &str) -> Vec<u64> {
    s.entries
        .iter()
        .filter(|e| e.array == "objects" && e.post_keys.iter().any(|k| k == key))
        .filter_map(|e| e.sid)
        .collect()
}

fn objects_with_block(s: &raw::Scan, tag: &str) -> Vec<u64> {
    s.buffers
        .iter()
        .filter(|b| b.tags.iter().any(|t| t == tag))
        .filter_map(|b| b.sid)
        .collect()
}

fn has_key(s: &raw::Scan, array: &str, sid: u64, key: &str) -> bool {
    s.entries
        .iter()
        .any(|e| e.array == array && e.sid == Some(sid) && e.post_keys.iter().any(|k| k == key))
}

fn plain_object_bytes() -> Vec<u8> {
    let mut doc = Document::new();
    let o = ff::board(&mut doc, 0.0);
    doc.object(o).unwrap().encode(&|_| kernel::NO_MATERIAL)
}

// ═══════════════════════════════════════════════════════════════ D1, D3, D4

/// D1, D3. PASSES TODAY: it pins the baseline. Output with nothing new is
/// manifest 33 with geometry 11, byte-identical on a round trip.
#[test]
fn d1_baseline_round_trip_stays_33_11_and_byte_identical() {
    let r = ff::rich();
    let bytes = r.doc.save();
    let s = scan(&bytes);
    assert_eq!(s.container, 33);
    assert_eq!(s.geometry_version, Some(11));
    assert_eq!(s.needs_hew, None);
    assert!(s.features.is_empty() && s.top_post_keys.is_empty() && s.entries.is_empty());
    assert!(s.claimed_entries.is_empty());
    assert!(!s.buffers.is_empty() && s.buffers.iter().all(|b| b.version == 11));
    let again = Document::load(&bytes).expect("baseline loads").save();
    assert_eq!(
        again, bytes,
        "an untouched baseline round trip changes bytes"
    );
}

/// D4. PASSES TODAY with the W0 constant stubs: the writer constants keep
/// their values; the reader bounds are new.
#[test]
fn d4_constants_keep_baseline_values_and_bound_the_reader() {
    assert_eq!(kernel::MANIFEST_FORMAT_VERSION, 33);
    assert_eq!(kernel::GEOMETRY_FORMAT_VERSION, 11);
    assert_eq!(kernel::MANIFEST_MAX_READ, 34);
    assert_eq!(kernel::GEOMETRY_MAX_READ, 12);
    assert_eq!(kernel::NEEDS_HEW_CONTAINER_34, "1.5.1");
}

/// D3. A file with carried data is written as container 34, with every
/// buffer still version 11 (no object has blocks) and
/// `manifest.geometry_version` 11.
#[test]
fn d3_carried_data_without_blocks_saves_as_34_with_v11_buffers() {
    let fx = ff::keep();
    let doc = load(&fx);
    let s = scan(&doc.save());
    assert_eq!(s.container, 34);
    assert_eq!(s.geometry_version, Some(11));
    assert!(
        s.buffers
            .iter()
            .all(|b| b.version == 11 && b.tags.is_empty())
    );
}

/// D3, D5. Every container-34 file carries `needs_hew`, the literal
/// `1.5.1`, whatever the file the data came from said.
#[test]
fn d3_d5_container_34_carries_the_needs_hew_literal() {
    let (kit, _) = Kit::from_saved(&ff::rich().doc.save())
        .needs_hew(Some("9.9.0"))
        .opaque_guide("future-guide");
    let bytes = kit
        .feature(Feature::new(
            "future-keep-guide",
            "keep",
            &["guides#future-guide"],
        ))
        .finish();
    let doc = Document::load(&bytes).expect("loads");
    let s = scan(&doc.save());
    assert_eq!(s.container, 34);
    assert_eq!(s.needs_hew.as_deref(), Some("1.5.1"));
}

/// D3. A buffer is written as version 12 only when that object has blocks
/// in the output.
#[test]
fn d3_buffer_is_v12_only_for_objects_with_blocks() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let s0 = scan(&doc.save());
    assert!(
        s0.buffers
            .iter()
            .all(|b| b.version == 12 && b.tags == ["FTIE"])
    );
    let b1 = obj(&doc, &fx, "box_1");
    nudge(&mut doc, b1);
    let s = scan(&doc.save());
    let one = s
        .buffers
        .iter()
        .find(|b| b.sid == Some(fx.sid("box_1")))
        .unwrap();
    let three = s
        .buffers
        .iter()
        .find(|b| b.sid == Some(fx.sid("box_3")))
        .unwrap();
    assert_eq!((one.version, one.tags.len()), (11, 0));
    assert_eq!(
        (three.version, three.tags.clone()),
        (12, vec!["FTIE".to_string()])
    );
    assert_eq!(s.geometry_version, Some(11));
}

/// D3. A 34 file whose only newer data was dropped at a save is written as
/// 33: no `features`, no `needs_hew`, no zip entries, buffers at 11.
#[test]
fn d3_a_file_whose_newer_data_was_all_dropped_is_written_as_33() {
    let fx2 = {
        let mut d = Document::new();
        let a = ff::board(&mut d, 0.0);
        let kit = Kit::from_saved(&d.save());
        let i = kit.index_of("objects", ff::sid(&d, EntityRef::Object(a)));
        let bytes = kit
            .feature(Feature::new(
                "future-tied",
                "tied",
                &["objects.future_tied", "block:FTIE"],
            ))
            .entry_key("objects", i, "future_tied", "{}")
            .block(i, "FTIE", b"x")
            .finish();
        (bytes, ff::sid(&d, EntityRef::Object(a)))
    };
    let mut doc = Document::load(&fx2.0).expect("34 loads");
    let o = ff::object_by_sid(&doc, fx2.1);
    nudge(&mut doc, o);
    let s = scan(&doc.save());
    assert_eq!(s.container, 33);
    assert_eq!(s.needs_hew, None);
    assert!(s.features.is_empty() && s.top_post_keys.is_empty() && s.entries.is_empty());
    assert!(s.buffers.iter().all(|b| b.version == 11));
}

// ═══════════════════════════════════════════════════════════════════════ D2

/// D2. PASSES TODAY. A 33 manifest may hold none of the extensions:
/// unknown keys in it are dropped as today.
#[test]
fn d2_container_33_drops_unknown_keys_as_today() {
    let doc = ff::rich().doc;
    let baseline = doc.save();
    let kit = Kit::from_saved(&baseline)
        .container(33)
        .top_key("future_x", "1");
    let bytes = kit.finish();
    let loaded = Document::load(&bytes).expect("a 33 manifest with an unknown key loads");
    assert_eq!(
        without_app_version(&loaded.save()),
        without_app_version(&baseline)
    );
}

/// D2. A `features` key in a 33 manifest is `MalformedManifest`.
#[test]
fn d2_container_33_with_features_is_malformed() {
    let bytes = Kit::from_saved(&ff::rich().doc.save())
        .container(33)
        .top_key(
            "features",
            "{\"future-x\":{\"since\":\"9.9.0\",\"rule\":\"keep\",\"claims\":[\"manifest.future_x\"]}}",
        )
        .top_key("future_x", "1")
        .finish();
    assert!(matches!(
        Document::load(&bytes),
        Err(LoadError::MalformedManifest { .. })
    ));
}

/// D2. A version-12 buffer in a 33 manifest is `MalformedManifest`.
#[test]
fn d2_container_33_with_a_v12_buffer_is_malformed() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    let bytes = Kit::from_saved(&doc.save())
        .container(33)
        .block(0, "FTIE", b"x")
        .finish();
    assert!(matches!(
        Document::load(&bytes),
        Err(LoadError::MalformedManifest { .. })
    ));
}

/// D2. A 34 manifest may hold every extension; each fixture that uses
/// them loads.
#[test]
fn d2_container_34_extensions_load() {
    for fx in [
        ff::keep(),
        ff::tied(),
        ff::readonly(),
        ff::readonly_def(),
        ff::approx(),
        ff::others(),
        ff::unclaimed(),
    ] {
        Document::load(&fx.bytes).unwrap_or_else(|e| panic!("{} should load: {e:?}", fx.name));
    }
}

// ═══════════════════════════════════════════════════════════════════════ D5

/// D5. A malformed `needs_hew` is treated as absent: a container above the
/// reader's refuses with no version to name.
#[test]
fn d5_a_malformed_needs_hew_is_treated_as_absent() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    let bytes = Kit::from_saved(&doc.save())
        .container(35)
        .top_key("needs_hew", "7")
        .needs_hew(None)
        .finish();
    assert_eq!(
        Document::load(&bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 35,
            needs_hew: None
        })
    );
}

/// D5. A reader that accepts the container ignores `needs_hew`.
#[test]
fn d5_an_accepting_reader_ignores_needs_hew() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    let bytes = Kit::from_saved(&doc.save())
        .needs_hew(Some("not even a version"))
        .top_key("future_doc", "1")
        .finish();
    Document::load(&bytes).expect("34 with an odd needs_hew still loads");
}

// ═══════════════════════════════════════════════════════════════════════ D6

/// D6. A container above 34 is refused with `UnsupportedVersion` naming the
/// release that reads it.
#[test]
fn d6_container_35_is_unsupported_version() {
    let fx = ff::container_35();
    assert_eq!(
        Document::load(&fx.bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 35,
            needs_hew: Some("9.9.0".to_string())
        })
    );
}

/// D6. A geometry layout above 12 maps to `UnsupportedVersion`, not to
/// `Geometry`, and names no release.
#[test]
fn d6_geometry_13_is_unsupported_version_not_geometry() {
    let fx = ff::geometry_13();
    assert_eq!(
        Document::load(&fx.bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 13,
            needs_hew: None
        })
    );
}

/// D6. The version is read before the manifest is parsed: a container the
/// reader does not know is refused as such even when the rest of the
/// manifest has a shape this build cannot parse.
#[test]
fn d6_the_version_is_peeked_before_the_manifest_is_parsed() {
    let manifest =
        "{\"format_version\":35,\"needs_hew\":\"9.9.0\",\"objects\":\"a string\",\"unheard\":[]}";
    let bytes = raw::write_zip(&[("manifest.json".to_string(), manifest.as_bytes().to_vec())]);
    assert_eq!(
        Document::load(&bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 35,
            needs_hew: Some("9.9.0".to_string())
        })
    );
}

/// D6. PASSES TODAY. A manifest that is not JSON, or has no integer
/// `format_version`, is `MalformedManifest` as today.
#[test]
fn d6_not_json_and_no_integer_version_are_malformed_manifest() {
    for text in [
        "this is not json",
        "{\"objects\":[]}",
        "{\"format_version\":\"34\"}",
        "{\"format_version\":34.5}",
    ] {
        let bytes = raw::write_zip(&[("manifest.json".to_string(), text.as_bytes().to_vec())]);
        assert!(
            matches!(
                Document::load(&bytes),
                Err(LoadError::MalformedManifest { .. })
            ),
            "{text}"
        );
    }
}

/// D6. A refused container is never reported as damaged.
#[test]
fn d6_a_newer_file_is_never_reported_as_damaged() {
    for fx in [ff::container_35(), ff::geometry_13()] {
        match Document::load(&fx.bytes) {
            Err(LoadError::UnsupportedVersion { .. }) => {}
            other => panic!("{}: expected UnsupportedVersion, got {other:?}", fx.name),
        }
    }
}

/// D6. `read_item_summary` peeks the version the same way.
#[test]
fn d6_read_item_summary_peeks_the_version_too() {
    let fx = ff::container_35();
    assert_eq!(
        kernel::read_item_summary(&fx.bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 35,
            needs_hew: Some("9.9.0".to_string())
        })
    );
    // A container-34 file summarizes like any other.
    kernel::read_item_summary(&ff::keep().bytes).expect("34 summarizes");
}

/// D23. `UnsupportedVersion`'s `Display` ends with `(needs Hew X)` when
/// `needs_hew` is present; without one it is today's wording.
#[test]
fn d23_unsupported_version_display_ends_with_the_release() {
    let with = LoadError::UnsupportedVersion {
        found: 35,
        needs_hew: Some("1.6.0".to_string()),
    };
    assert!(with.to_string().ends_with("(needs Hew 1.6.0)"), "{with}");
    let without = LoadError::UnsupportedVersion {
        found: 35,
        needs_hew: None,
    };
    assert!(!without.to_string().contains("needs Hew"), "{without}");
}

// ═══════════════════════════════════════════════════════════════════════ D7

/// D7. A malformed `features` table is `MalformedManifest`.
#[test]
fn d7_a_malformed_features_table_is_malformed_manifest() {
    let ok = "\"since\":\"9.9.0\",\"rule\":\"keep\",\"claims\":[\"manifest.future_doc\"]";
    let cases = [
        ("an array", "[]".to_string()),
        ("an entry that is not an object", "{\"future-a\":3}".to_string()),
        ("no since", "{\"future-a\":{\"rule\":\"keep\",\"claims\":[\"manifest.future_doc\"]}}".to_string()),
        ("no rule", "{\"future-a\":{\"since\":\"9.9.0\",\"claims\":[\"manifest.future_doc\"]}}".to_string()),
        ("no claims", "{\"future-a\":{\"since\":\"9.9.0\",\"rule\":\"keep\"}}".to_string()),
        ("empty claims", "{\"future-a\":{\"since\":\"9.9.0\",\"rule\":\"keep\",\"claims\":[]}}".to_string()),
        ("claims not strings", "{\"future-a\":{\"since\":\"9.9.0\",\"rule\":\"keep\",\"claims\":[1]}}".to_string()),
        ("an upper-case name", format!("{{\"Future-A\":{{{ok}}}}}")),
        ("an underscore in the name", format!("{{\"future_a\":{{{ok}}}}}")),
        ("a non-ASCII name", format!("{{\"fütur\":{{{ok}}}}}")),
        ("approx that is not a bool", "{\"future-a\":{\"since\":\"9.9.0\",\"rule\":\"keep\",\"approx\":\"yes\",\"claims\":[\"manifest.future_doc\"]}}".to_string()),
        // A claim in a known form naming what the baseline defines; one in
        // an unknown form is a newer build's (d8_a_claim_in_an_unknown_form_...).
        ("a claim naming a baseline key", "{\"future-a\":{\"since\":\"9.9.0\",\"rule\":\"keep\",\"claims\":[\"objects.sid\"]}}".to_string()),
        ("since without a patch", "{\"future-a\":{\"since\":\"9.9\",\"rule\":\"keep\",\"claims\":[\"manifest.future_doc\"]}}".to_string()),
    ];
    for (what, table) in cases {
        let bytes = Kit::from_saved(&ff::rich().doc.save())
            .features_raw(&table)
            .top_key("future_doc", "1")
            .finish();
        assert!(
            matches!(
                Document::load(&bytes),
                Err(LoadError::MalformedManifest { .. })
            ),
            "{what} should be MalformedManifest"
        );
    }
}

/// One loose board with `readonly` data of a feature whose `since` is
/// `since`: the file, and the board's sid.
fn readonly_board_since(since: &str) -> (Vec<u8>, u64) {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let sid = ff::sid(&doc, EntityRef::Object(a));
    let kit = Kit::from_saved(&doc.save());
    let i = kit.index_of("objects", sid);
    let bytes = kit
        .feature(Feature::new("future-ro", "readonly", &["objects.future_ro"]).since(since))
        .entry_key("objects", i, "future_ro", "1")
        .finish();
    (bytes, sid)
}

/// D7. `since` is `x.y.z`, optionally followed by a `-suffix` (a
/// pre-release) or a `+suffix` (a build tag). Releases order by the three
/// numbers only, and the declaration is written back as the file wrote
/// it, suffix included.
#[test]
fn d7_since_may_carry_a_pre_release_or_build_suffix() {
    for since in ["9.9.0-beta.1", "9.9.0+build.7", "9.9.0-rc.1+b-5"] {
        let (bytes, sid) = readonly_board_since(since);
        let mut doc =
            Document::load(&bytes).unwrap_or_else(|e| panic!("{since} should load: {e:?}"));
        let o = ff::object_by_sid(&doc, sid);
        match newer_err(doc.transform_object(o, &ff::shift(1.0))) {
            DocumentError::NewerNode { since: s, .. } => assert_eq!(s.to_string(), "9.9.0"),
            _ => unreachable!(),
        }
        assert_eq!(
            facts(&mut doc).features[0].since.as_deref(),
            Some(since),
            "the report names the release as written"
        );
        let saved = scan(&doc.save());
        assert_eq!(saved.features, scan(&bytes).features, "{since}: verbatim");
        assert!(
            saved.features[0]
                .1
                .contains(&format!("\"since\":\"{since}\"")),
            "{since}"
        );
    }

    // Ordering ignores the suffix: 9.10.0-alpha is above 9.9.0+zzz.
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let sid = ff::sid(&doc, EntityRef::Object(a));
    let kit = Kit::from_saved(&doc.save());
    let i = kit.index_of("objects", sid);
    let bytes = kit
        .feature(Feature::new("future-ro-a", "readonly", &["objects.future_a"]).since("9.9.0+zzz"))
        .feature(
            Feature::new("future-ro-b", "readonly", &["objects.future_b"]).since("9.10.0-alpha"),
        )
        .entry_key("objects", i, "future_a", "1")
        .entry_key("objects", i, "future_b", "1")
        .finish();
    let mut loaded = Document::load(&bytes).expect("loads");
    let o = ff::object_by_sid(&loaded, sid);
    match newer_err(loaded.transform_object(o, &ff::shift(1.0))) {
        DocumentError::NewerNode { since, .. } => assert_eq!(since.to_string(), "9.10.0"),
        _ => unreachable!(),
    }
}

/// D22. `readonly_owners` counts distinct owners holding `readonly` data of
/// a feature this build does not know: two features on one owner count
/// once, two owners count twice.
#[test]
fn d22_readonly_owners_counts_distinct_owners() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let b = ff::board(&mut doc, 5.0);
    let sa = ff::sid(&doc, EntityRef::Object(a));
    let sb = ff::sid(&doc, EntityRef::Object(b));
    let kit = Kit::from_saved(&doc.save());
    let ia = kit.index_of("objects", sa);
    let ib = kit.index_of("objects", sb);
    let bytes = kit
        .feature(Feature::new("future-ro-a", "readonly", &["objects.future_a"]).since("9.9.0"))
        .feature(Feature::new("future-ro-b", "readonly", &["objects.future_b"]).since("9.9.0"))
        .entry_key("objects", ia, "future_a", "1")
        .entry_key("objects", ia, "future_b", "1")
        .finish();
    let (mut one, _) = load_report(&bytes);
    assert_eq!(facts(&mut one).readonly_owners, 1);

    let kit = Kit::from_saved(&doc.save());
    let bytes = kit
        .feature(Feature::new("future-ro-a", "readonly", &["objects.future_a"]).since("9.9.0"))
        .feature(Feature::new("future-ro-b", "readonly", &["objects.future_b"]).since("9.9.0"))
        .entry_key("objects", ia, "future_a", "1")
        .entry_key("objects", ib, "future_b", "1")
        .finish();
    let (mut two, report) = load_report(&bytes);
    assert_eq!(report.readonly_owners, 2);
    assert_eq!(facts(&mut two).readonly_owners, 2);
}

/// D7. A `since` that is not `x.y.z` with an optional `-suffix` or
/// `+suffix` is `MalformedManifest`.
#[test]
fn d7_a_since_that_is_not_a_release_is_malformed_manifest() {
    for since in [
        "9.9",
        "9.9.0.1",
        "v9.9.0",
        "9.9.0-",
        "9.9.0+",
        "-9.9.0",
        "9.9.0-be ta",
        "9.9.0_beta",
        "9.9.0-bêta",
        "9.x.0",
        "",
    ] {
        let (bytes, _) = readonly_board_since(since);
        assert!(
            matches!(
                Document::load(&bytes),
                Err(LoadError::MalformedManifest { .. })
            ),
            "since {since:?} should be MalformedManifest"
        );
    }
}

/// D8, D10. A claim in a form this build does not know (its prefix is
/// none of the five) comes from a newer build: the file is refused with
/// `UnsupportedVersion` naming that feature's `since`, the highest when
/// several do, as for an unknown rule. A claim in a known form that names
/// a key, kind or path the baseline defines stays `MalformedManifest`.
#[test]
fn d8_a_claim_in_an_unknown_form_is_unsupported_version() {
    let base = ff::rich().doc.save();
    for claim in [
        "nonsense:thing",
        "objects#future",
        "attr:future",
        "future.key",
        "sketches/curves:future",
        "",
    ] {
        let bytes = Kit::from_saved(&base)
            .feature(
                Feature::new("future-form", "keep", &["manifest.future_doc", claim]).since("9.8.0"),
            )
            .top_key("future_doc", "1")
            .finish();
        assert_eq!(
            Document::load(&bytes).err(),
            Some(LoadError::UnsupportedVersion {
                found: 34,
                needs_hew: Some("9.8.0".to_string())
            }),
            "claim {claim:?}"
        );
    }

    // The highest `since` among the features with such a claim.
    let bytes = Kit::from_saved(&base)
        .feature(Feature::new("future-a", "keep", &["attr:a"]).since("9.8.0"))
        .feature(Feature::new("future-b", "keep", &["attr:b"]).since("9.10.0-rc.1"))
        .feature(Feature::new("future-c", "keep", &["manifest.future_doc"]).since("9.20.0"))
        .top_key("future_doc", "1")
        .finish();
    assert_eq!(
        Document::load(&bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 34,
            needs_hew: Some("9.10.0-rc.1".to_string())
        })
    );

    // Known forms naming the baseline, or naming nothing, are malformed.
    for claim in [
        "objects.sid",
        "objects.",
        "manifest.format_version",
        "manifest.features",
        "manifest.",
        "guides#line",
        "annotations#",
        "block:TOOLONG",
        "block:AB",
        "entry:geometry/x",
        "entry:",
    ] {
        let bytes = Kit::from_saved(&base)
            .feature(Feature::new(
                "future-form",
                "keep",
                &["manifest.future_doc", claim],
            ))
            .top_key("future_doc", "1")
            .finish();
        assert!(
            matches!(
                Document::load(&bytes),
                Err(LoadError::MalformedManifest { .. })
            ),
            "claim {claim:?} should be MalformedManifest"
        );
    }
}

/// D7. The table in a saved file holds exactly the features whose data is
/// in that output: a carried declaration with no data left is dropped.
#[test]
fn d7_a_saved_table_holds_only_features_with_data_in_the_output() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let s = scan(&doc.save());
    assert_eq!(s.feature_names(), ["future-tied", "future-zip"]);
    for role in ["box_1", "box_2", "box_3"] {
        let o = obj(&doc, &fx, role);
        nudge(&mut doc, o);
    }
    let s = scan(&doc.save());
    assert_eq!(
        s.feature_names(),
        ["future-zip"],
        "`future-tied` has no data left; `future-zip` still has its entry"
    );
    assert_eq!(s.claimed_entries.len(), 1);
}

/// D7. A declaration is carried as the file wrote it, `since` and `approx`
/// included.
#[test]
fn d7_declarations_round_trip_verbatim() {
    let fx = ff::approx();
    let doc = load(&fx);
    let before = scan(&fx.bytes);
    let after = scan(&doc.save());
    assert_eq!(before.features, after.features);
    assert!(
        after
            .features
            .iter()
            .all(|(_, d)| d.contains("\"approx\":true"))
    );
}

// ═══════════════════════════════════════════════════════════════ D8 and D9

/// D8. Each of the five claim forms is carried: key on an entry, top-level
/// key, opaque entry by kind, block by tag, zip prefix.
#[test]
fn d8_each_claim_form_is_carried_through_a_save() {
    let keep = ff::keep();
    let tied = ff::tied();
    let ks = scan(&load(&keep).save());
    assert!(
        has_key(&ks, "objects", keep.sid("box_a"), "future_keep"),
        "objects.key"
    );
    assert_eq!(
        ks.top_post_keys,
        ["features", "future_keep_doc", "needs_hew"],
        "manifest.key"
    );
    assert!(
        ks.entries
            .iter()
            .any(|e| e.array == "guides" && e.kind.as_deref() == Some("future-guide")),
        "guides#kind"
    );
    let ts = scan(&load(&tied).save());
    assert_eq!(objects_with_block(&ts, "FTIE").len(), 3, "block:TAG");
    assert_eq!(ts.claimed_entries.len(), 1, "entry:prefix");
}

/// D8. An opaque entry's sid counts toward the duplicate-sid check.
#[test]
fn d8_an_opaque_entry_sid_counts_for_the_duplicate_check() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let dup = ff::sid(&doc, EntityRef::Object(a));
    let kit = Kit::from_saved(&doc.save()).feature(Feature::new(
        "future-keep-guide",
        "keep",
        &["guides#future-guide"],
    ));
    let (kit, opaque) = kit.opaque_guide("future-guide");
    let bytes = kit.finish();
    let text =
        manifest_text(&bytes).replace(&format!("\"sid\":{opaque}"), &format!("\"sid\":{dup}"));
    let bytes = raw::write_zip(
        &raw::read_zip(&bytes)
            .unwrap()
            .into_iter()
            .map(|(n, b)| {
                if n == "manifest.json" {
                    (n, text.clone().into_bytes())
                } else {
                    (n, b)
                }
            })
            .collect::<Vec<_>>(),
    );
    assert!(
        matches!(
            Document::load(&bytes),
            Err(LoadError::MalformedManifest { .. })
        ),
        "a duplicate sid is refused"
    );
    // Control: with its own sid the same file loads, so the refusal above
    // is about the duplicate and nothing else.
    let (kit, _) = Kit::from_saved(&doc.save()).opaque_guide("future-guide");
    let ok = kit
        .feature(Feature::new(
            "future-keep-guide",
            "keep",
            &["guides#future-guide"],
        ))
        .finish();
    Document::load(&ok).expect("an opaque entry with a fresh sid loads");
}

/// D8. An opaque entry's sid counts toward the `next_sid` seat: nothing
/// minted after load reuses it.
#[test]
fn d8_an_opaque_entry_sid_counts_for_the_next_sid_seat() {
    let fx = ff::keep();
    let mut doc = load(&fx);
    let n = ff::board(&mut doc, 8.0);
    let fresh = ff::sid(&doc, EntityRef::Object(n));
    assert!(
        fresh > fx.sid("guide"),
        "minted {fresh}, opaque guide holds {}",
        fx.sid("guide")
    );
}

/// D8/D22. A carried opaque entry may hold any `u64` sid, including values
/// at or above 2^53 and `u64::MAX`: the file loads, the entry's sid is kept
/// on save, and no id minted after the load equals it.
#[test]
fn d22_a_carried_entry_at_the_top_of_the_sid_range_loads_and_never_collides() {
    for recorded in [1u64 << 53, (1u64 << 53) + 7, u64::MAX - 1, u64::MAX] {
        let mut base = Document::new();
        ff::board(&mut base, 0.0);
        let (kit, opaque) = Kit::from_saved(&base.save()).opaque_guide("future-guide");
        let kit = kit.feature(Feature::new(
            "future-keep-guide",
            "keep",
            &["guides#future-guide"],
        ));
        let bytes = kit.finish();
        let text = manifest_text(&bytes)
            .replace(&format!("\"sid\":{opaque}"), &format!("\"sid\":{recorded}"));
        assert!(
            text.contains(&format!("\"sid\":{recorded}")),
            "precondition"
        );
        let bytes = raw::write_zip(
            &raw::read_zip(&bytes)
                .unwrap()
                .into_iter()
                .map(|(n, b)| {
                    if n == "manifest.json" {
                        (n, text.clone().into_bytes())
                    } else {
                        (n, b)
                    }
                })
                .collect::<Vec<_>>(),
        );
        let mut doc = Document::load(&bytes)
            .unwrap_or_else(|e| panic!("carried sid {recorded} must load as recorded: {e:?}"));
        let a = ff::board(&mut doc, 8.0);
        let b = ff::board(&mut doc, 16.0);
        let minted = [
            ff::sid(&doc, EntityRef::Object(a)),
            ff::sid(&doc, EntityRef::Object(b)),
        ];
        assert_ne!(minted[0], minted[1], "carried sid {recorded}");
        assert!(
            !minted.contains(&recorded),
            "carried sid {recorded}: minted {minted:?}"
        );
        let saved = doc.save();
        assert!(
            manifest_text(&saved).contains(&format!("\"sid\":{recorded}")),
            "carried sid {recorded} is kept on save"
        );
        Document::load(&saved)
            .unwrap_or_else(|e| panic!("carried sid {recorded}: the save must reopen: {e:?}"));
    }
}

/// D8, D9. An opaque entry is carried whole; an unknown `kind` with no
/// claim is an error, as today.
#[test]
fn d9_an_unknown_kind_with_no_claim_is_an_error() {
    let base = ff::rich().doc.save();
    let (kit, _) = Kit::from_saved(&base).opaque_guide("future-guide");
    assert!(matches!(
        Document::load(&kit.finish()),
        Err(LoadError::MalformedManifest { .. })
    ));
    let (kit, _) = Kit::from_saved(&base).opaque_annotation("future-note");
    assert!(matches!(
        Document::load(&kit.finish()),
        Err(LoadError::MalformedManifest { .. })
    ));
    // Control: the same guide with a claim loads, so the error above is
    // about the missing claim and nothing else.
    let (kit, _) = Kit::from_saved(&base).opaque_guide("future-guide");
    let claimed = kit
        .feature(Feature::new(
            "future-keep-guide",
            "keep",
            &["guides#future-guide"],
        ))
        .finish();
    Document::load(&claimed).expect("a claimed kind loads");
}

/// D8. An opaque annotation with a claim is carried.
#[test]
fn d8_a_claimed_opaque_annotation_is_carried() {
    let (kit, _) = Kit::from_saved(&ff::rich().doc.save()).opaque_annotation("future-note");
    let bytes = kit
        .feature(Feature::new(
            "future-note",
            "keep",
            &["annotations#future-note"],
        ))
        .finish();
    let doc = Document::load(&bytes).expect("claimed kind loads");
    let s = scan(&doc.save());
    assert!(
        s.entries
            .iter()
            .any(|e| e.array == "annotations" && e.kind.as_deref() == Some("future-note"))
    );
}

/// D9. An unknown block tag with no claim is an error.
#[test]
fn d9_an_unknown_block_tag_with_no_claim_is_an_error() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    let base = doc.save();
    let bytes = Kit::from_saved(&base).block(0, "FZZZ", b"x").finish();
    assert!(matches!(
        Document::load(&bytes),
        Err(LoadError::MalformedManifest { .. } | LoadError::Geometry(_))
    ));
    // Control: claimed, the same block loads.
    let claimed = Kit::from_saved(&base)
        .feature(Feature::new("future-zzz", "tied", &["block:FZZZ"]))
        .block(0, "FZZZ", b"x")
        .finish();
    Document::load(&claimed).expect("a claimed block loads");
}

/// D9. A zip entry that neither the manifest nor a claim names is ignored
/// and dropped, as today.
#[test]
fn d9_an_unclaimed_zip_entry_is_dropped() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    let base = doc.save();
    let bytes = Kit::from_saved(&base)
        .zip_entry("future/orphan.bin", b"nobody claims me")
        .top_key("future_doc", "1")
        .feature(Feature::new("future-doc", "keep", &["manifest.future_doc"]))
        .finish();
    let out = Document::load(&bytes).expect("loads").save();
    assert!(scan(&out).claimed_entries.is_empty());
}

/// D9. An unknown key on an entry, at any depth, is carried under `tied`:
/// kept while the owner is unchanged, dropped when it is edited.
#[test]
fn d9_an_unclaimed_entry_key_is_carried_as_tied() {
    let fx = ff::unclaimed();
    let mut doc = load(&fx);
    let s = scan(&doc.save());
    assert!(has_key(&s, "objects", fx.sid("box_a"), "future_unclaimed"));
    assert_eq!(s.container, 34);
    let a = obj(&doc, &fx, "box_a");
    nudge(&mut doc, a);
    let s = scan(&doc.save());
    assert!(!has_key(&s, "objects", fx.sid("box_a"), "future_unclaimed"));
    assert_eq!(s.container, 33, "nothing carried is left");
}

/// D9. An unknown top-level key is carried under `keep`, through any edit.
#[test]
fn d9_an_unknown_top_level_key_is_carried_as_keep() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let bytes = Kit::from_saved(&doc.save())
        .top_key("future_top", "{\"t\":1}")
        .finish();
    let mut loaded = Document::load(&bytes).expect("loads");
    let o = ff::object_by_sid(&loaded, ff::sid(&doc, EntityRef::Object(a)));
    nudge(&mut loaded, o);
    let s = scan(&loaded.save());
    assert!(s.top_post_keys.iter().any(|k| k == "future_top"));
}

/// D9. An unknown key inside a top-level sub-object (`camera`) is carried
/// under `keep`, and the `deny_unknown_fields` on the `geo` DTO is gone
/// (the camera stands in: both are sub-objects).
#[test]
fn d9_an_unknown_key_inside_camera_is_carried_as_keep() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    doc.set_camera_state(kernel::CameraState {
        projection: kernel::CameraProjection::Perspective,
        fov_deg: 35.0,
        parallel_height: 5.0,
        eye: Point3::new(5.0, -5.0, 5.0),
        target: Point3::new(0.0, 0.0, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        image_width: None,
        aspect_ratio: None,
    });
    let bytes = Kit::from_saved(&doc.save())
        .sub_key("camera", "future_cam", "{\"c\":2}")
        .finish();
    let mut loaded = Document::load(&bytes).expect("loads");
    let o = ff::object_by_sid(&loaded, ff::sid(&doc, EntityRef::Object(a)));
    nudge(&mut loaded, o);
    assert!(manifest_text(&loaded.save()).contains("\"future_cam\": {\"c\":2}"));
}

// ══════════════════════════════════════════════════════════════════════ D10

#[derive(Clone, Copy, Debug, PartialEq)]
enum Owner {
    Object,
    Group,
    Component,
    Instance,
    Sketch,
    Guide,
    Material,
    Annotation,
    Scene,
    Tag,
    Document,
}

/// Every owner kind of the D10 table: the first row (object, group,
/// component) and the eight outside it.
const OWNERS: &[Owner] = &[
    Owner::Object,
    Owner::Group,
    Owner::Component,
    Owner::Instance,
    Owner::Sketch,
    Owner::Guide,
    Owner::Material,
    Owner::Annotation,
    Owner::Scene,
    Owner::Tag,
    Owner::Document,
];

#[derive(Debug, PartialEq)]
enum Outcome {
    Kept,
    Dropped,
    Refused,
}

impl Owner {
    fn array(self) -> Option<&'static str> {
        Some(match self {
            Owner::Object => "objects",
            Owner::Group => "groups",
            Owner::Component => "components",
            Owner::Instance => "instances",
            Owner::Sketch => "sketches",
            Owner::Guide => "guides",
            Owner::Material => "materials",
            Owner::Annotation => "annotations",
            Owner::Scene => "scenes",
            Owner::Tag => "tags",
            Owner::Document => return None,
        })
    }
}

/// The D10 table: what an edit of the owner does to data of each rule.
fn expected(owner: Owner, rule: &str) -> Outcome {
    use Owner::*;
    match (rule, owner) {
        ("keep", _) => Outcome::Kept,
        (_, Scene | Tag | Document) => Outcome::Kept,
        ("tied", _) => Outcome::Dropped,
        ("readonly", Object | Group | Component) => Outcome::Refused,
        ("readonly", _) => Outcome::Dropped,
        _ => unreachable!(),
    }
}

/// Write rule `rule` data onto `owner` of the rich document, load it, edit
/// the owner, save, and report what became of the data.
fn run_case(owner: Owner, rule: &str) -> Outcome {
    let mut r = ff::rich();
    // The rich document plus the two owner kinds it lacks: a leader text
    // and a scene.
    let annotation = r
        .doc
        .add_leader_text(
            kernel::Anchor {
                node: None,
                point: Point3::new(0.0, 12.0, 0.0),
            },
            Vec3::new(0.5, 0.5, 0.0),
            "Future note".to_string(),
        )
        .expect("leader text");
    let scene_sid = r
        .doc
        .add_scene(
            Some("Future scene".to_string()),
            kernel::SceneProps::ALL,
            None,
            None,
            None,
        )
        .expect("scene");
    let doc0 = &r.doc;
    let owner_ref = match owner {
        Owner::Object => EntityRef::Object(r.box_b),
        Owner::Group => EntityRef::Group(r.group),
        Owner::Component => EntityRef::Component(r.component),
        Owner::Instance => EntityRef::Instance(r.instances[0]),
        Owner::Sketch => EntityRef::Sketch(r.sketch),
        Owner::Guide => EntityRef::Guide(r.guide),
        Owner::Material => EntityRef::Material(r.material),
        Owner::Annotation => EntityRef::Annotation(annotation),
        Owner::Scene => EntityRef::Object(r.box_b),
        Owner::Tag => EntityRef::Tag(vec!["Future tag".to_string()]),
        Owner::Document => EntityRef::Object(r.box_b),
    };
    let owner_sid = match owner {
        Owner::Scene => scene_sid,
        _ => ff::sid(doc0, owner_ref),
    };
    let member_sid = ff::sid(doc0, EntityRef::Object(r.group_member));
    let def_member_sid = ff::sid(doc0, EntityRef::Object(r.def_member));
    let kit = Kit::from_saved(&doc0.save());
    let kit = match owner.array() {
        Some(array) => {
            let idx = kit.index_of(array, owner_sid);
            kit.feature(Feature::new(
                "future-rule",
                rule,
                &[&format!("{array}.future_rule")],
            ))
            .entry_key(array, idx, "future_rule", "{\"v\":1}")
        }
        None => kit
            .feature(Feature::new("future-rule", rule, &["manifest.future_rule"]))
            .top_key("future_rule", "{\"v\":1}"),
    };
    let bytes = kit.finish();
    let mut doc = Document::load(&bytes).unwrap_or_else(|e| panic!("{owner:?}/{rule}: {e:?}"));

    // The report names the rule as applied (the D10 table).
    let applied = {
        use Owner::*;
        match (rule, owner) {
            ("keep", _) | (_, Scene | Tag | Document) => CarryRule::Keep,
            ("readonly", Object | Group | Component) => CarryRule::Readonly,
            _ => CarryRule::Tied,
        }
    };
    let report = facts(&mut doc);
    let reported: Vec<CarryRule> = report
        .features
        .iter()
        .filter(|f| f.name.as_deref() == Some("future-rule"))
        .map(|f| f.rule)
        .collect();
    assert_eq!(reported, [applied], "{owner:?}/{rule}: applied rule");

    // An untouched save keeps it, for every rule and owner.
    let survives = |bytes: &[u8]| {
        let s = scan(bytes);
        match owner.array() {
            Some(a) => has_key(&s, a, owner_sid, "future_rule"),
            None => s.top_post_keys.iter().any(|k| k == "future_rule"),
        }
    };
    assert!(
        survives(&doc.save()),
        "{owner:?}/{rule}: untouched save lost it"
    );

    let edit: Result<(), DocumentError> = match owner {
        Owner::Object | Owner::Document => {
            let o = ff::object_by_sid(
                &doc,
                if owner == Owner::Document {
                    ff::sid(doc0, EntityRef::Object(r.box_a))
                } else {
                    owner_sid
                },
            );
            doc.transform_object(o, &ff::shift(0.25)).map(|_| ())
        }
        Owner::Group => {
            let o = ff::object_by_sid(&doc, member_sid);
            doc.delete_node(NodeId::Object(o)).map(|_| ())
        }
        Owner::Component => {
            let c = match ff::entity_by_sid(&doc, owner_sid) {
                Some(EntityRef::Component(c)) => c,
                other => panic!("{other:?}"),
            };
            let o = ff::object_by_sid(&doc, def_member_sid);
            doc.delete_def_member(c, o).map(|_| ())
        }
        Owner::Instance => {
            let i = match ff::entity_by_sid(&doc, owner_sid) {
                Some(EntityRef::Instance(i)) => i,
                other => panic!("{other:?}"),
            };
            doc.transform_instance(i, &ff::shift(0.25)).map(|_| ())
        }
        Owner::Sketch => {
            let s = match ff::entity_by_sid(&doc, owner_sid) {
                Some(EntityRef::Sketch(s)) => s,
                other => panic!("{other:?}"),
            };
            doc.sketch_mut(s)
                .expect("sketch")
                .add_segment(Point3::new(7.0, 7.0, 0.0), Point3::new(8.0, 7.0, 0.0))
                .map(|_| ())
                .map_err(|_| DocumentError::UnknownSketch)
        }
        Owner::Guide => {
            let g = match ff::entity_by_sid(&doc, owner_sid) {
                Some(EntityRef::Guide(g)) => g,
                other => panic!("{other:?}"),
            };
            doc.transform_guide(g, &ff::shift(0.25)).map(|_| ())
        }
        Owner::Material => {
            let m = match ff::entity_by_sid(&doc, owner_sid) {
                Some(EntityRef::Material(m)) => m,
                other => panic!("{other:?}"),
            };
            doc.set_material_alpha(m, 128).map(|_| ())
        }
        Owner::Annotation => {
            let a = match ff::entity_by_sid(&doc, owner_sid) {
                Some(EntityRef::Annotation(a)) => a,
                other => panic!("{other:?}"),
            };
            let moved = match doc.annotation(a).cloned() {
                Some(kernel::Annotation::LeaderText {
                    anchor,
                    offset,
                    text,
                }) => kernel::Annotation::LeaderText {
                    anchor,
                    offset: offset + Vec3::new(0.25, 0.0, 0.0),
                    text,
                },
                other => panic!("{other:?}"),
            };
            doc.update_annotation(a, moved).map(|_| ())
        }
        Owner::Scene => doc.set_scene_description(owner_sid, "Edited".to_string()),
        Owner::Tag => {
            doc.set_tag_hidden(vec!["Future tag".to_string()], true);
            Ok(())
        }
    };
    match edit {
        Err(DocumentError::NewerNode { .. }) => {
            assert!(
                survives(&doc.save()),
                "{owner:?}/{rule}: a refused edit lost the data"
            );
            Outcome::Refused
        }
        Err(e) => panic!("{owner:?}/{rule}: edit failed for another reason: {e:?}"),
        Ok(()) => {
            if survives(&doc.save()) {
                Outcome::Kept
            } else {
                Outcome::Dropped
            }
        }
    }
}

/// D10. `keep` is carried while the owner exists, whatever the owner.
#[test]
fn d10_keep_survives_an_edit_on_every_owner_kind() {
    for &o in OWNERS {
        assert_eq!(run_case(o, "keep"), expected(o, "keep"), "{o:?}");
    }
}

/// D10. `tied` is dropped by an edit of the owner, except on a scene, a tag
/// or the document, where it is applied as `keep`. Every owner kind.
#[test]
fn d10_tied_is_dropped_by_an_edit_except_on_tag_and_document() {
    for &o in OWNERS {
        assert_eq!(run_case(o, "tied"), expected(o, "tied"), "{o:?}");
    }
}

/// D10. `readonly` freezes an object, group or component (the edit is
/// refused, the data kept); on an instance, sketch, guide, material or
/// annotation it is applied as `tied` (the edit goes through and drops
/// it); on a scene, a tag or the document as `keep`. Each of the eight
/// owner kinds outside the table's first row is covered.
#[test]
fn d10_readonly_freezes_object_group_component_and_is_tied_elsewhere() {
    for &o in OWNERS {
        assert_eq!(run_case(o, "readonly"), expected(o, "readonly"), "{o:?}");
    }
}

/// D10. A `block:` claim under `keep` is applied as `tied`: the block goes
/// when its object is edited, while the feature's key on the same object,
/// which is truly `keep`, stays.
#[test]
fn d10_a_block_claim_under_keep_is_applied_as_tied() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let kit = Kit::from_saved(&doc.save());
    let i = kit.index_of("objects", ff::sid(&doc, EntityRef::Object(a)));
    let bytes = kit
        .feature(Feature::new(
            "future-kb",
            "keep",
            &["objects.future_kb", "block:FKBL"],
        ))
        .entry_key("objects", i, "future_kb", "1")
        .block(i, "FKBL", b"x")
        .finish();
    let mut loaded = Document::load(&bytes).expect("loads");
    let sid = ff::sid(&doc, EntityRef::Object(a));
    let s = scan(&loaded.save());
    assert!(has_key(&s, "objects", sid, "future_kb") && objects_with_block(&s, "FKBL") == [sid]);
    let o = ff::object_by_sid(&loaded, sid);
    nudge(&mut loaded, o);
    let s = scan(&loaded.save());
    assert!(has_key(&s, "objects", sid, "future_kb"), "the key is keep");
    assert!(
        objects_with_block(&s, "FKBL").is_empty(),
        "the block is tied"
    );
}

/// D10. A rule string the reader does not know is refused with
/// `UnsupportedVersion`, `needs_hew` taken from that feature's `since`.
#[test]
fn d10_an_unknown_rule_is_unsupported_version_naming_the_feature_since() {
    let bytes = Kit::from_saved(&ff::rich().doc.save())
        .feature(
            Feature::new("future-new-rule", "required", &["manifest.future_doc"]).since("9.8.0"),
        )
        .top_key("future_doc", "1")
        .finish();
    assert_eq!(
        Document::load(&bytes).err(),
        Some(LoadError::UnsupportedVersion {
            found: 34,
            needs_hew: Some("9.8.0".to_string())
        })
    );
}

// ══════════════════════════════════════════════════════════════════════ D11

fn blocks(list: &[(&str, &[u8])]) -> Vec<GeometryBlock> {
    list.iter()
        .map(|(t, b)| GeometryBlock {
            tag: t.as_bytes().try_into().unwrap(),
            bytes: b.to_vec(),
        })
        .collect()
}

/// D11. `encode_with_blocks` writes the version-11 body with the header at
/// 12, then a little-endian u32 count and, per block, tag, u64 length and
/// payload; `decode_with_blocks` returns what was written.
#[test]
fn d11_v12_layout_round_trips() {
    let mut doc = Document::new();
    let o = ff::board(&mut doc, 0.0);
    let object = doc.object(o).unwrap();
    let list = blocks(&[("AAAA", b"first"), ("BBBB", b""), ("CCCC", b"third block")]);
    let bytes = object.encode_with_blocks(&|_| kernel::NO_MATERIAL, 12, &list);
    let body = object.encode(&|_| kernel::NO_MATERIAL);
    let expected = ff::v12_buffer(
        &body,
        &[
            ("AAAA".into(), b"first".to_vec()),
            ("BBBB".into(), vec![]),
            ("CCCC".into(), b"third block".to_vec()),
        ],
    );
    assert_eq!(bytes, expected);
    let (_, back) = Object::decode_with_blocks(&bytes, &|_| None).expect("decodes");
    assert_eq!(back, list);
}

/// D11. `Object::decode` stays and discards blocks.
#[test]
fn d11_decode_discards_blocks() {
    let mut doc = Document::new();
    let o = ff::board(&mut doc, 0.0);
    let object = doc.object(o).unwrap();
    let bytes = object.encode_with_blocks(&|_| kernel::NO_MATERIAL, 12, &blocks(&[("AAAA", b"x")]));
    Object::decode(&bytes, &|_| None).expect("a v12 buffer decodes, blocks discarded");
}

/// D11. A version-11 buffer has no blocks to return.
#[test]
fn d11_a_v11_buffer_decodes_with_no_blocks() {
    let (_, back) = Object::decode_with_blocks(&plain_object_bytes(), &|_| None).expect("decodes");
    assert!(back.is_empty());
}

/// D11. A count, length, order, duplicate-tag or trailing-byte violation is
/// the `DecodeError` variant used today for truncated input.
#[test]
fn d11_every_layout_violation_is_truncated() {
    let body = plain_object_bytes();
    for which in ff::V12_VIOLATIONS {
        let buf = ff::v12_violation(&body, which);
        assert_eq!(
            Object::decode_with_blocks(&buf, &|_| None).err(),
            Some(DecodeError::Truncated),
            "{which}"
        );
        assert!(
            Object::decode(&buf, &|_| None).is_err(),
            "decode too: {which}"
        );
    }
}

/// D11. PASSES TODAY. Version-11 decoding is unchanged, including its
/// tolerance of trailing bytes.
#[test]
fn d11_v11_decoding_tolerates_trailing_bytes() {
    let mut buf = plain_object_bytes();
    buf.extend_from_slice(b"anything at all");
    Object::decode(&buf, &|_| None).expect("v11 ignores what follows the faces");
}

/// D6, D11. PASSES TODAY. A buffer above 12 stays
/// `DecodeError::UnsupportedVersion`.
#[test]
fn d11_a_v13_buffer_is_a_decode_unsupported_version() {
    let mut buf = plain_object_bytes();
    buf[4..8].copy_from_slice(&13u32.to_le_bytes());
    assert_eq!(
        Object::decode(&buf, &|_| None).err(),
        Some(DecodeError::UnsupportedVersion { found: 13 })
    );
}

// ═════════════════════════════════════════════════════════════ D12 and D17

/// D12, D17. A save writes post-baseline keys after the baseline keys of
/// the entry, in ascending key order; top-level post-baseline keys likewise
/// (`features` and `needs_hew` among them); claimed zip entries after the
/// baseline entries in path order. Carried JSON is written back verbatim,
/// whitespace and all.
#[test]
fn d12_d17_order_and_verbatim_text_on_save() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let kit = Kit::from_saved(&doc.save());
    let i = kit.index_of("objects", ff::sid(&doc, EntityRef::Object(a)));
    let odd = "{ \"a\" :  1,\"b\":[ 1,2 ] ,\"z\":{\"y\":null} }";
    let bytes = kit
        .feature(Feature::new(
            "future-many",
            "keep",
            &[
                "objects.future_b",
                "objects.future_a",
                "manifest.future_y",
                "manifest.future_x",
                "entry:future/",
            ],
        ))
        .entry_key("objects", i, "future_b", "2")
        .entry_key("objects", i, "future_a", odd)
        .top_key("future_y", "1")
        .top_key("future_x", odd)
        .zip_entry("future/z.bin", b"z")
        .zip_entry("future/a.bin", b"a")
        .finish();
    let out = Document::load(&bytes).expect("loads").save();
    let s = scan(&out);
    assert_eq!(s.entries[0].post_keys, ["future_a", "future_b"]);
    assert_eq!(
        s.top_post_keys,
        ["features", "future_x", "future_y", "needs_hew"]
    );
    let tail: Vec<&str> = s
        .zip_names
        .iter()
        .map(String::as_str)
        .skip_while(|n| !n.starts_with("future/"))
        .collect();
    assert_eq!(
        tail,
        ["future/a.bin", "future/z.bin"],
        "claimed entries come last, in path order"
    );
    assert!(s.zip_names.iter().position(|n| n == "manifest.json") == Some(0));
    assert!(
        manifest_text(&out).contains(&format!("\"future_a\": {odd}")),
        "verbatim"
    );
}

/// D17. An untouched round trip is byte-identical except for
/// `app_version`, for every fixture a build can load.
#[test]
fn d17_an_untouched_round_trip_is_byte_identical_except_app_version() {
    for fx in [
        ff::keep(),
        ff::tied(),
        ff::readonly(),
        ff::readonly_def(),
        ff::approx(),
        ff::others(),
        ff::unclaimed(),
        ff::leftover(),
    ] {
        let doc = load(&fx);
        assert_eq!(
            without_app_version(&doc.save()),
            without_app_version(&fx.bytes),
            "{}",
            fx.name
        );
    }
}

// ═════════════════════════════════════════════════════════════ D13 and D15

/// D13, D15. A geometry edit drops that owner's `tied` key and block, and
/// only that owner's; the document's `keep` zip entry stays.
#[test]
fn d13_a_geometry_edit_drops_that_owners_tied_data_only() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let b1 = obj(&doc, &fx, "box_1");
    nudge(&mut doc, b1);
    let s = scan(&doc.save());
    assert_eq!(
        objects_with_key(&s, "future_tied"),
        [fx.sid("box_2"), fx.sid("box_3")]
    );
    assert_eq!(
        objects_with_block(&s, "FTIE"),
        [fx.sid("box_2"), fx.sid("box_3")]
    );
    assert_eq!(s.claimed_entries.len(), 1);
}

/// D15. A save never changes the document: saving after an edit and then
/// again gives the same bytes, and undo brings the data back.
#[test]
fn d15_edit_then_undo_restores_tied_data() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let b1 = obj(&doc, &fx, "box_1");
    nudge(&mut doc, b1);
    let first = doc.save();
    assert_eq!(doc.save(), first, "a save changes nothing");
    assert!(!has_key(
        &scan(&first),
        "objects",
        fx.sid("box_1"),
        "future_tied"
    ));
    doc.undo().expect("undo");
    let s = scan(&doc.save());
    assert!(has_key(&s, "objects", fx.sid("box_1"), "future_tied"));
    assert_eq!(objects_with_block(&s, "FTIE").len(), 3);
    assert_eq!(
        without_app_version(&doc.save()),
        without_app_version(&fx.bytes),
        "back at the loaded state the file is the loaded file"
    );
}

/// D15. Delete then undo restores the data; a deleted owner's data is not
/// written.
#[test]
fn d15_delete_then_undo_restores_tied_data() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let n = node(&doc, &fx, "box_2");
    doc.delete_node(n).expect("delete");
    let s = scan(&doc.save());
    assert_eq!(
        objects_with_key(&s, "future_tied"),
        [fx.sid("box_1"), fx.sid("box_3")]
    );
    doc.undo().expect("undo");
    assert_eq!(objects_with_key(&scan(&doc.save()), "future_tied").len(), 3);
}

/// D13. Rename, tag, hide and lock are left out of the fingerprint: the
/// data is written and nothing counts as touched.
#[test]
fn d13_rename_tag_hide_and_lock_do_not_change_the_fingerprint() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let (n1, n2, n3) = (
        node(&doc, &fx, "box_1"),
        node(&doc, &fx, "box_2"),
        node(&doc, &fx, "box_3"),
    );
    doc.set_node_name(n1, Some("renamed".into()))
        .expect("rename");
    doc.add_node_tag(n1, vec!["a tag".into()]).expect("tag");
    doc.set_node_user_hidden(n2, true);
    doc.set_nodes_locked(&[n3], true).expect("lock");
    let s = scan(&doc.save());
    assert_eq!(objects_with_key(&s, "future_tied").len(), 3);
    assert_eq!(objects_with_block(&s, "FTIE").len(), 3);
    assert_eq!(facts(&mut doc).touched, 0);
}

/// D13. Paint changes the fingerprint, on purpose: `tied` data is dropped
/// when anything in it changes (conservative).
#[test]
fn d13_paint_is_an_edit() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let m = doc.add_material(kernel::Material::solid(
        "Paint",
        kernel::Rgba8::rgb(1, 2, 3),
    ));
    let b1 = obj(&doc, &fx, "box_1");
    let face = doc.object(b1).unwrap().faces().keys().next().unwrap();
    doc.paint_face(b1, face, Some(m)).expect("paint");
    let s = scan(&doc.save());
    assert!(!has_key(&s, "objects", fx.sid("box_1"), "future_tied"));
}

/// D13. Editing the values of a material an object wears does not change
/// the object's fingerprint (the closure hashes a rank among sids).
#[test]
fn d13_editing_a_worn_materials_values_keeps_tied_data() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let m = doc.add_material(kernel::Material::solid(
        "Paint",
        kernel::Rgba8::rgb(1, 2, 3),
    ));
    let face = doc.object(a).unwrap().faces().keys().next().unwrap();
    doc.paint_face(a, face, Some(m)).expect("paint");
    let sid = ff::sid(&doc, EntityRef::Object(a));
    let kit = Kit::from_saved(&doc.save());
    let i = kit.index_of("objects", sid);
    let bytes = kit
        .feature(Feature::new("future-t", "tied", &["objects.future_t"]))
        .entry_key("objects", i, "future_t", "1")
        .finish();
    let mut loaded = Document::load(&bytes).expect("loads");
    let mid = match ff::entity_by_sid(&loaded, ff::sid(&doc, EntityRef::Material(m))) {
        Some(EntityRef::Material(m)) => m,
        _ => panic!("material"),
    };
    loaded.set_material_alpha(mid, 100).expect("edit values");
    assert!(has_key(&scan(&loaded.save()), "objects", sid, "future_t"));
}

/// D13. A material's fingerprint covers its whole entry; only the texture
/// and PBR map paths are swapped for a hash of the image bytes. An
/// attribute that happens to be keyed `asset` (at the top of a namespace,
/// or inside a map value) is ordinary entry content: editing it is an edit
/// of the material, exactly like editing an attribute under any other key.
#[test]
fn d13_a_material_attribute_keyed_asset_is_part_of_the_fingerprint() {
    use kernel::{AttrTarget, AttrValue};
    use std::collections::BTreeMap;

    let text = |s: &str| AttrValue::Text(s.into());
    let nested = |s: &str| AttrValue::Map(BTreeMap::from([("asset".to_string(), text(s))]));
    // (attribute key, value written to the file, value after the edit)
    let cases: [(&str, AttrValue, AttrValue); 3] = [
        ("other", text("old"), text("changed")),
        ("asset", text("old"), text("changed")),
        ("wrapped", nested("old"), nested("changed")),
    ];
    for (key, before, after) in cases {
        let mut plain = Document::new();
        let m = plain.add_material(kernel::Material::solid(
            "Paint",
            kernel::Rgba8::rgb(1, 2, 3),
        ));
        plain
            .attr_set(
                AttrTarget::Entity(EntityRef::Material(m)),
                "ext",
                key,
                before,
            )
            .expect("set attribute");
        let ms = ff::sid(&plain, EntityRef::Material(m));
        let kit = Kit::from_saved(&plain.save());
        let i = kit.index_of("materials", ms);
        let bytes = kit
            .feature(Feature::new("future-t", "tied", &["materials.future_t"]))
            .entry_key("materials", i, "future_t", "1")
            .finish();
        let mut doc = Document::load(&bytes).expect("loads");
        assert!(
            has_key(&scan(&doc.save()), "materials", ms, "future_t"),
            "{key}: an unedited material keeps its tied data"
        );
        let mid = match ff::entity_by_sid(&doc, ms) {
            Some(EntityRef::Material(m)) => m,
            _ => panic!("material"),
        };
        doc.attr_set(
            AttrTarget::Entity(EntityRef::Material(mid)),
            "ext",
            key,
            after,
        )
        .expect("edit attribute");
        assert_eq!(
            facts(&mut doc).touched,
            1,
            "{key}: editing a material attribute touches the material"
        );
        assert!(
            !has_key(&scan(&doc.save()), "materials", ms, "future_t"),
            "{key}: editing a material attribute drops its tied data"
        );
    }
}

/// D13. A group's fingerprint is its member list, not its members'
/// content: moving a member leaves the group's data; removing one is an
/// edit of the group. A moved instance is an edit of the instance only; the
/// definition's data stays.
#[test]
fn d13_container_fingerprints_cover_membership_not_content() {
    let r = ff::rich();
    let group_sid = ff::sid(&r.doc, EntityRef::Group(r.group));
    let member_sid = ff::sid(&r.doc, EntityRef::Object(r.group_member));
    let comp_sid = ff::sid(&r.doc, EntityRef::Component(r.component));
    let inst_sid = ff::sid(&r.doc, EntityRef::Instance(r.instances[0]));
    let kit = Kit::from_saved(&r.doc.save());
    let (gi, ci, ii) = (
        kit.index_of("groups", group_sid),
        kit.index_of("components", comp_sid),
        kit.index_of("instances", inst_sid),
    );
    let bytes = kit
        .feature(Feature::new("future-g", "tied", &["groups.future_t"]))
        .feature(Feature::new("future-c", "tied", &["components.future_t"]))
        .feature(Feature::new("future-i", "tied", &["instances.future_t"]))
        .entry_key("groups", gi, "future_t", "1")
        .entry_key("components", ci, "future_t", "1")
        .entry_key("instances", ii, "future_t", "1")
        .finish();
    let mut doc = Document::load(&bytes).expect("loads");
    let m = ff::object_by_sid(&doc, member_sid);
    nudge(&mut doc, m);
    let s = scan(&doc.save());
    assert!(
        has_key(&s, "groups", group_sid, "future_t"),
        "member geometry is not the group's"
    );
    let i = match ff::entity_by_sid(&doc, inst_sid) {
        Some(EntityRef::Instance(i)) => i,
        _ => panic!(),
    };
    doc.transform_instance(i, &ff::shift(0.5)).expect("move");
    let s = scan(&doc.save());
    assert!(
        !has_key(&s, "instances", inst_sid, "future_t"),
        "moving it edits the instance"
    );
    assert!(
        has_key(&s, "components", comp_sid, "future_t"),
        "the definition's data stays"
    );
    doc.delete_node(NodeId::Object(m)).expect("remove a member");
    assert!(
        !has_key(&scan(&doc.save()), "groups", group_sid, "future_t"),
        "membership is an edit"
    );
}

// ══════════════════════════════════════════════════════════════════════ D14

/// D14. Cloning a `Document` clones the carried table.
#[test]
fn d14_a_clone_carries_the_same_data() {
    let doc = load(&ff::tied());
    assert_eq!(doc.clone().save(), doc.save());
}

// ══════════════════════════════════════════════════════════════════════ D16

/// D16. `state_hash` does not see carried data: a loaded fixture hashes as
/// the same model without it.
#[test]
fn d16_state_hash_ignores_carried_data() {
    let fx = ff::tied();
    let doc = load(&fx);
    let mut plain = Document::new();
    for x in [0.0, 2.0, 4.0] {
        ff::board(&mut plain, x);
    }
    assert_eq!(doc.state_hash(), plain.state_hash());
}

/// D16. `save_for_persistence` and its document-id-free twin carry data and
/// apply the same rule as `save`, autosave included: an edited owner has
/// lost its `tied` data in a snapshot exactly as in a manual save.
#[test]
fn d16_persistence_saves_carry_and_apply_the_same_rule() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    for bytes in [
        doc.save_for_persistence(),
        doc.save_for_persistence_without_document_id(),
    ] {
        let s = scan(&bytes);
        assert_eq!(
            (s.container, objects_with_key(&s, "future_tied").len()),
            (34, 3)
        );
    }
    let b1 = obj(&doc, &fx, "box_1");
    nudge(&mut doc, b1);
    for bytes in [
        doc.save_for_persistence(),
        doc.save_for_persistence_without_document_id(),
    ] {
        let s = scan(&bytes);
        assert_eq!(
            objects_with_key(&s, "future_tied"),
            [fx.sid("box_2"), fx.sid("box_3")]
        );
    }
}

// ══════════════════════════════════════════════════════════════════════ D18

fn tied_key_count(doc: &Document) -> usize {
    objects_with_key(&scan(&doc.save()), "future_tied").len()
}

/// D18. A copy never carries: duplicate, array and insert make plain
/// objects; the original keeps its data.
#[test]
fn d18_copies_carry_nothing() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let n1 = node(&doc, &fx, "box_1");
    doc.duplicate_node(n1, &ff::shift(10.0), kernel::LinkPolicy::Independent)
        .expect("copy");
    assert_eq!(tied_key_count(&doc), 3, "the copy has no row");
    assert_eq!(objects_with_block(&scan(&doc.save()), "FTIE").len(), 3);

    let mut other = Document::new();
    other
        .insert_document(
            &doc,
            &kernel::InsertOptions {
                pose: Transform::IDENTITY,
                provenance: None,
                origin: None,
                drawing: kernel::DrawingInsert::Skip,
                hidden_objects: Default::default(),
            },
        )
        .expect("insert");
    let s = scan(&other.save());
    assert_eq!(s.container, 33, "inserting a newer file carries nothing");
    assert!(s.features.is_empty() && s.entries.is_empty() && s.claimed_entries.is_empty());
}

/// The fixtures that carry rows on nodes, loaded.
fn fixtures_with_node_rows() -> Vec<(&'static str, Document)> {
    [
        ff::keep(),
        ff::tied(),
        ff::readonly(),
        ff::readonly_def(),
        ff::approx(),
        ff::others(),
    ]
    .into_iter()
    .map(|fx| (fx.name, load(&fx)))
    .collect()
}

/// The sids that own a row of the carry table.
fn row_sids(doc: &Document) -> Vec<u64> {
    doc.carry()
        .rows()
        .filter_map(|(k, _)| match k {
            kernel::carry::CarryKey::Sid(s) => Some(*s),
            kernel::carry::CarryKey::Document => None,
        })
        .collect()
}

/// The nodes of `doc` that own a row of the carry table.
fn row_nodes(doc: &Document) -> Vec<NodeId> {
    row_sids(doc)
        .into_iter()
        .filter_map(|s| match ff::entity_by_sid(doc, s)? {
            EntityRef::Object(o) => Some(NodeId::Object(o)),
            EntityRef::Group(g) => Some(NodeId::Group(g)),
            EntityRef::Instance(i) => Some(NodeId::Instance(i)),
            _ => None,
        })
        .collect()
}

/// D18. `duplicate_node` (independent and linked) of a node that owns a
/// row, in every fixture: the table gains no row, so neither the copy nor
/// anything it contains carries data, whatever the item's rule (a `tied`
/// row copied would be invisible in the saved bytes, which is why the table
/// itself is held).
#[test]
fn d18_duplicate_node_gives_the_copy_no_row() {
    let mut tried = 0;
    for (name, doc) in fixtures_with_node_rows() {
        let before = row_sids(&doc);
        assert!(!before.is_empty(), "{name} has rows");
        for n in row_nodes(&doc) {
            for policy in [kernel::LinkPolicy::Independent, kernel::LinkPolicy::Linked] {
                let mut d = doc.clone();
                if d.duplicate_node(n, &ff::shift(10.0), policy).is_ok() {
                    tried += 1;
                    assert_eq!(
                        row_sids(&d),
                        before,
                        "{name}: a copy of {n:?} ({policy:?}) took a row"
                    );
                }
                // The array and the placement forms of the same copy.
                let mut d = doc.clone();
                let two = std::num::NonZeroU32::new(2).unwrap();
                if d.duplicate_nodes_array(&[n], &ff::shift(10.0), two, policy)
                    .is_ok()
                {
                    tried += 1;
                    assert_eq!(
                        row_sids(&d),
                        before,
                        "{name}: an array of {n:?} ({policy:?}) took a row"
                    );
                }
                let mut d = doc.clone();
                if d.duplicate_nodes_placements(&[n], &[ff::shift(10.0), ff::shift(20.0)], policy)
                    .is_ok()
                {
                    tried += 1;
                    assert_eq!(
                        row_sids(&d),
                        before,
                        "{name}: placed copies of {n:?} ({policy:?}) took a row"
                    );
                }
            }
        }
    }
    assert!(tried >= 6, "the copies were made ({tried})");
}

/// D18. `extract_item` (a selection copied out, bare or wrapped as a
/// component) carries no table: the item has an empty carry table and
/// saves as a plain container-33 file.
#[test]
fn d18_extract_item_carries_no_table() {
    let mut tried = 0;
    for (name, doc) in fixtures_with_node_rows() {
        for n in row_nodes(&doc) {
            for wrap in [false, true] {
                let Ok(item) = doc.extract_item(&[n], wrap) else {
                    continue;
                };
                tried += 1;
                assert!(
                    item.carry().is_empty(),
                    "{name}: the extracted item of {n:?} (wrap {wrap}) holds a row"
                );
                let s = scan(&item.save());
                assert_eq!(s.container, 33, "{name}: the item saves as a plain file");
                assert!(s.features.is_empty() && s.entries.is_empty());
            }
        }
    }
    assert!(tried >= 6, "the extractions were made ({tried})");
}

/// A deterministic stand-in for the API layer's hash (the kernel has none).
fn lib_digest(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for lane in 0..4u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ lane.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let at = lane as usize * 8;
        out[at..at + 8].copy_from_slice(&h.to_le_bytes());
    }
    out
}

/// A library item of one wrapped, one-box component `h` tall.
fn lib_item(h: f64) -> Document {
    let mut src = Document::new();
    let o = ff::board(&mut src, 0.0);
    if h != 1.0 {
        let face = src
            .object(o)
            .unwrap()
            .faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .expect("a top face");
        src.apply_object_op(o, kernel::KernelOp::PushPull { face, distance: h })
            .expect("push/pull");
    }
    let (_, i, _) = src.make_component(&[NodeId::Object(o)]).expect("component");
    src.extract_item(&[NodeId::Instance(i)], true)
        .expect("extract")
}

fn lib_prov(item: &Document, hash: &str) -> kernel::LibraryProvenance {
    kernel::LibraryProvenance {
        source_id: "leg".to_string(),
        content_hash: hash.to_string(),
        prints: item.content_prints_by_sid(lib_digest),
    }
}

/// D18. Library insert and Update from Library copy content into the model
/// but the data a definition carries stays on its own sid: the update puts
/// no row on the definition's fresh members or on a re-inserted copy.
#[test]
fn d18_library_insert_and_update_give_nothing_a_row() {
    let v1 = lib_item(1.0);
    let v2 = lib_item(1.5);
    let mut doc = Document::new();
    let opts = |item: &Document, hash: &str, at: f64| kernel::InsertOptions {
        pose: ff::shift(at),
        provenance: Some(lib_prov(item, hash)),
        origin: None,
        drawing: kernel::DrawingInsert::Skip,
        hidden_objects: Default::default(),
    };
    doc.insert_document(&v1, &opts(&v1, "h1", 0.0))
        .expect("insert");
    let def = doc.component_ids()[0];
    let def_sid = ff::sid(&doc, EntityRef::Component(def));
    // The model comes back as a file from a newer build: the definition
    // carries a `keep` key.
    let saved = doc.save();
    let kit = Kit::from_saved(&saved);
    let index = kit.index_of("components", def_sid);
    let bytes = kit
        .feature(Feature::new(
            "future-keep-def",
            "keep",
            &["components.future_keep_def"],
        ))
        .entry_key("components", index, "future_keep_def", "{\"n\":1}")
        .finish();
    let mut doc = Document::load(&bytes).expect("loads");
    let before = row_sids(&doc);
    assert_eq!(before, vec![def_sid]);

    // A second insert of the same item, then the update.
    doc.insert_document(&v1, &opts(&v1, "h1", 4.0))
        .expect("insert");
    assert_eq!(row_sids(&doc), before, "an insert gives nothing a row");
    let def = ff::entity_by_sid(&doc, def_sid)
        .and_then(|e| match e {
            EntityRef::Component(c) => Some(c),
            _ => None,
        })
        .expect("the definition");
    let (report, _) = doc
        .update_definitions_from_items(
            &[kernel::LibraryUpdate {
                definition: def,
                item: &v2,
                provenance: lib_prov(&v2, "h2"),
            }],
            lib_digest,
        )
        .expect("update");
    assert_eq!(report.updated, vec![def], "the update ran: {report:?}");
    assert_eq!(row_sids(&doc), before, "an update gives nothing a row");
    let s = scan(&doc.save());
    assert_eq!(
        s.entries.iter().filter(|e| e.array == "components").count(),
        1,
        "the data stays on the one definition"
    );
}

/// D18, D20. An instance copy places the same definition, so its data
/// stays; Make Unique gives a plain definition.
#[test]
fn d18_an_instance_copy_keeps_the_definitions_data_and_make_unique_does_not() {
    let fx = ff::readonly_def();
    let mut doc = load(&fx);
    let i1 = match ff::entity_by_sid(&doc, fx.sid("instance_1")) {
        Some(EntityRef::Instance(i)) => i,
        _ => panic!(),
    };
    doc.duplicate_node(
        NodeId::Instance(i1),
        &ff::shift(9.0),
        kernel::LinkPolicy::Linked,
    )
    .expect("copy");
    let s = scan(&doc.save());
    let with_data = |s: &raw::Scan| s.entries.iter().filter(|e| e.array == "components").count();
    assert_eq!(with_data(&s), 1, "four instances of one definition");
    let (new_def, _) = doc
        .make_unique(i1)
        .expect("Make Unique of a newer-frozen definition is allowed (D20.4)");
    let s = scan(&doc.save());
    assert_eq!(with_data(&s), 1, "the new definition is plain");
    let _ = new_def;
}

// ═════════════════════════════════════════════════════════════ D19 and D20

fn newer_err(r: Result<impl std::fmt::Debug, DocumentError>) -> DocumentError {
    match r {
        Err(e @ DocumentError::NewerNode { .. }) => e,
        other => panic!("expected NewerNode, got {other:?}"),
    }
}

/// D19. A loose object with `readonly` data is frozen as a locked one is,
/// and the refusal is `NewerNode` naming the node and the release.
#[test]
fn d19_a_readonly_object_refuses_edits_with_newer_node() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let loose = obj(&doc, &fx, "loose");
    let e = newer_err(doc.transform_object(loose, &ff::shift(1.0)));
    match e {
        DocumentError::NewerNode {
            node,
            since,
            via_shared_shape,
        } => {
            assert_eq!(node, NodeId::Object(loose));
            assert_eq!(since.to_string(), "9.9.0");
            assert!(!via_shared_shape);
        }
        _ => unreachable!(),
    }
    assert_eq!(
        doc.node_frozen(NodeId::Object(loose)),
        Some(NodeId::Object(loose))
    );
    let face = doc.object(loose).unwrap().faces().keys().next().unwrap();
    newer_err(doc.paint_face(loose, face, None));
    newer_err(doc.set_node_name(NodeId::Object(loose), Some("x".into())));
    newer_err(doc.add_node_tag(NodeId::Object(loose), vec!["t".into()]));
    newer_err(doc.push_pull_through(loose, face, 0.5));
    newer_err(doc.group_nodes(&[NodeId::Object(loose), node(&doc, &fx, "plain")]));
}

/// D19. `NewerNode`'s `since` is the highest among the features freezing
/// the node, compared as release numbers.
#[test]
fn d19_since_is_the_highest_among_the_freezing_features() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let sid = ff::sid(&doc, EntityRef::Object(a));
    let kit = Kit::from_saved(&doc.save());
    let i = kit.index_of("objects", sid);
    let bytes = kit
        .feature(Feature::new("future-ro-a", "readonly", &["objects.future_a"]).since("9.9.0"))
        .feature(Feature::new("future-ro-b", "readonly", &["objects.future_b"]).since("9.10.0"))
        .entry_key("objects", i, "future_a", "1")
        .entry_key("objects", i, "future_b", "1")
        .finish();
    let mut loaded = Document::load(&bytes).expect("loads");
    let o = ff::object_by_sid(&loaded, sid);
    match newer_err(loaded.transform_object(o, &ff::shift(1.0))) {
        DocumentError::NewerNode { since, .. } => assert_eq!(since.to_string(), "9.10.0"),
        _ => unreachable!(),
    }
}

/// D19. A group whose member is read-only refuses to move, and so does a
/// group with `readonly` data of its own; the plain box stays editable.
#[test]
fn d19_freezing_propagates_to_the_group_that_holds_it() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let group = match ff::entity_by_sid(&doc, fx.sid("group")) {
        Some(EntityRef::Group(g)) => g,
        _ => panic!(),
    };
    newer_err(doc.transform_group(group, &ff::shift(1.0)));
    let plain = obj(&doc, &fx, "plain");
    doc.transform_object(plain, &ff::shift(1.0))
        .expect("the plain box is free");
}

/// D19. Component contents with `readonly` data are frozen; its placements
/// are not: an instance can be moved, copied and deleted, but not entered.
#[test]
fn d19_a_readonly_component_freezes_contents_not_placements() {
    let fx = ff::readonly_def();
    let mut doc = load(&fx);
    let inst = |doc: &Document, role: &str| match ff::entity_by_sid(doc, fx.sid(role)) {
        Some(EntityRef::Instance(i)) => i,
        _ => panic!(),
    };
    let (i1, i2, i3) = (
        inst(&doc, "instance_1"),
        inst(&doc, "instance_2"),
        inst(&doc, "instance_3"),
    );
    doc.transform_instance(i1, &ff::shift(1.0)).expect("move");
    doc.duplicate_node(
        NodeId::Instance(i1),
        &ff::shift(5.0),
        kernel::LinkPolicy::Linked,
    )
    .expect("copy");
    doc.delete_node(NodeId::Instance(i3)).expect("delete");
    let member = doc
        .sids()
        .find_map(|(e, _)| match e {
            EntityRef::Object(o) => Some(*o),
            _ => None,
        })
        .expect("the definition's member");
    newer_err(doc.transform_def_member(i2, member, &ff::shift(1.0)));
    newer_err(doc.delete_def_member(
        match ff::entity_by_sid(&doc, fx.sid("component")) {
            Some(EntityRef::Component(c)) => c,
            _ => panic!(),
        },
        member,
    ));
}

/// D20.1. Unlock All acts on the user lock only and leaves a newer-frozen
/// node frozen; so does unlocking it by hand.
#[test]
fn d20_unlock_leaves_a_newer_frozen_node_frozen() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let loose = obj(&doc, &fx, "loose");
    let plain = node(&doc, &fx, "plain");
    doc.set_nodes_locked(&[plain], true)
        .expect("lock the plain box");
    let _ = doc.unlock_all();
    assert!(doc.node_frozen(plain).is_none(), "the user lock is gone");
    newer_err(doc.transform_object(loose, &ff::shift(1.0)));
}

/// D20.2. Delete is allowed on a newer-frozen node, and undoable; the node
/// returns still frozen. A group whose frozen descendants are all "newer"
/// is deletable as well.
#[test]
fn d20_delete_is_allowed_on_a_newer_frozen_node() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let loose = obj(&doc, &fx, "loose");
    doc.delete_node(NodeId::Object(loose)).expect("delete");
    let s = scan(&doc.save());
    assert!(
        !has_key(&s, "objects", fx.sid("loose"), "future_ro"),
        "a deleted owner's data is not written"
    );
    doc.undo().expect("undo");
    newer_err(doc.transform_object(loose, &ff::shift(1.0)));
    assert!(has_key(
        &scan(&doc.save()),
        "objects",
        fx.sid("loose"),
        "future_ro"
    ));
    let group = node(&doc, &fx, "group");
    doc.delete_node(group)
        .expect("a group whose only frozen member is newer-frozen");
    doc.undo().expect("undo");
}

/// D20.2. Not when an ancestor group is frozen.
#[test]
fn d20_delete_is_refused_under_a_frozen_ancestor() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let group = node(&doc, &fx, "group");
    doc.set_nodes_locked(&[group], true)
        .expect("lock the group");
    let member = obj(&doc, &fx, "group_ro");
    assert!(doc.delete_node(NodeId::Object(member)).is_err());
}

/// D20.2. `delete_definition` follows the rule; Purge Unused skips a
/// newer-frozen definition.
#[test]
fn d20_definitions_delete_and_purge() {
    let fx = ff::readonly_def();
    let mut doc = load(&fx);
    for role in ["instance_1", "instance_2", "instance_3"] {
        let i = match ff::entity_by_sid(&doc, fx.sid(role)) {
            Some(EntityRef::Instance(i)) => i,
            _ => panic!(),
        };
        doc.delete_node(NodeId::Instance(i))
            .expect("delete a placement");
    }
    doc.purge_unused().expect("purge");
    let s = scan(&doc.save());
    assert!(
        s.entries.iter().any(|e| e.array == "components"),
        "Purge Unused skips a newer-frozen definition"
    );
    let c = match ff::entity_by_sid(&doc, fx.sid("component")) {
        Some(EntityRef::Component(c)) => c,
        _ => panic!(),
    };
    doc.delete_definition(c)
        .expect("delete_definition follows the delete rule");
}

/// D20.3. Cut leaves a newer-frozen node behind, as it does a locked one:
/// the kernel refuses it.
#[test]
fn d20_cut_refuses_a_newer_frozen_node() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let loose = node(&doc, &fx, "loose");
    newer_err(doc.cut_selection(&[loose]));
}

/// D20.4. Make Unique of an instance of a newer-frozen definition gives a
/// plain, editable definition; the other instances stay frozen.
#[test]
fn d20_make_unique_gives_a_plain_editable_definition() {
    let fx = ff::readonly_def();
    let mut doc = load(&fx);
    let inst = |doc: &Document, role: &str| match ff::entity_by_sid(doc, fx.sid(role)) {
        Some(EntityRef::Instance(i)) => i,
        _ => panic!(),
    };
    let (i1, i2) = (inst(&doc, "instance_1"), inst(&doc, "instance_2"));
    let member = doc
        .sids()
        .find_map(|(e, _)| match e {
            EntityRef::Object(o) => Some(*o),
            _ => None,
        })
        .unwrap();
    doc.make_unique(i1).expect("Make Unique");
    // The copy's member is a new object; find the one that is not frozen.
    let candidates: Vec<ObjectId> = doc
        .sids()
        .filter_map(|(e, _)| match e {
            EntityRef::Object(o) => Some(*o),
            _ => None,
        })
        .collect();
    let editable = candidates
        .into_iter()
        .any(|o| doc.transform_def_member(i1, o, &ff::shift(0.1)).is_ok());
    assert!(editable, "the new definition can be edited");
    newer_err(doc.transform_def_member(i2, member, &ff::shift(1.0)));
}

/// Rescale is refused while any newer-frozen node exists (section 5).
#[test]
fn d19_rescale_is_refused_while_anything_is_newer_frozen() {
    let mut doc = load(&ff::readonly());
    assert!(doc.rescale_document(2.0).is_err());
}

/// How the one frozen member of the group documents below is frozen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MemberFreeze {
    /// The person locked it.
    Lock,
    /// It holds `readonly` data from a newer Hew.
    Newer,
}

/// Handles into [`group_doc`].
#[derive(Clone, Copy)]
struct GroupDoc {
    /// A group of the frozen member and a plain one.
    inner: kernel::GroupId,
    /// A group holding `inner` and another plain board.
    outer: kernel::GroupId,
    frozen: NodeId,
    loose: NodeId,
}

/// A loose board, and boards `frozen` and `plain` grouped as `inner`,
/// which sits with a fourth board in `outer`; `frozen` locked or holding
/// `readonly` data. The same handles name the same things in both.
fn group_doc(how: MemberFreeze) -> (Document, GroupDoc) {
    let mut doc = Document::new();
    let frozen = ff::board(&mut doc, 0.0);
    let plain = ff::board(&mut doc, 2.0);
    let beside = ff::board(&mut doc, 4.0);
    let loose = ff::board(&mut doc, 8.0);
    let (inner, _) = doc
        .group_nodes(&[NodeId::Object(frozen), NodeId::Object(plain)])
        .expect("group");
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(beside)])
        .expect("group");
    let sids = [
        ff::sid(&doc, EntityRef::Group(inner)),
        ff::sid(&doc, EntityRef::Group(outer)),
        ff::sid(&doc, EntityRef::Object(frozen)),
        ff::sid(&doc, EntityRef::Object(loose)),
    ];
    let bytes = match how {
        MemberFreeze::Lock => doc.save(),
        MemberFreeze::Newer => {
            let kit = Kit::from_saved(&doc.save());
            let i = kit.index_of("objects", sids[2]);
            kit.feature(Feature::new(
                "future-ro",
                "readonly",
                &["objects.future_ro"],
            ))
            .entry_key("objects", i, "future_ro", "1")
            .finish()
        }
    };
    let mut doc = Document::load(&bytes).expect("loads");
    let node = |s: u64| ff::node_by_sid(&doc, s);
    let (NodeId::Group(inner), NodeId::Group(outer)) = (node(sids[0]), node(sids[1])) else {
        panic!("groups")
    };
    let handles = GroupDoc {
        inner,
        outer,
        frozen: node(sids[2]),
        loose: node(sids[3]),
    };
    if how == MemberFreeze::Lock {
        doc.set_nodes_locked(&[handles.frozen], true).expect("lock");
    }
    (doc, handles)
}

type GroupOp = fn(&mut Document, &GroupDoc, kernel::GroupId) -> Result<(), DocumentError>;

/// Every edit that takes a whole group (and so everything in it): each
/// runs on the inner group and on the outer one.
fn group_ops() -> Vec<(&'static str, GroupOp)> {
    use kernel::{AttrTarget, AttrValue, BooleanOp, FlipAbout, LinkPolicy};
    vec![
        ("transform_group", |d, _, g| {
            d.transform_group(g, &ff::shift(1.0)).map(|_| ())
        }),
        ("transform_selection", |d, _, g| {
            d.transform_selection(&[NodeId::Group(g)], &[], &ff::shift(1.0))
                .map(|_| ())
        }),
        ("transform_mixed_selection", |d, _, g| {
            d.transform_mixed_selection(&[NodeId::Group(g)], &[], &[], &ff::shift(1.0))
                .map(|_| ())
        }),
        ("rotate", |d, _, g| {
            let t = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.5).expect("rotation");
            d.transform_selection(&[NodeId::Group(g)], &[], &t)
                .map(|_| ())
        }),
        ("scale", |d, _, g| {
            d.transform_selection(&[NodeId::Group(g)], &[], &Transform::uniform_scale(2.0))
                .map(|_| ())
        }),
        ("flip_nodes", |d, _, g| {
            d.flip_nodes(
                &[NodeId::Group(g)],
                &[],
                Vec3::new(1.0, 0.0, 0.0),
                FlipAbout::Center,
            )
            .map(|_| ())
        }),
        ("flip_mixed", |d, _, g| {
            d.flip_mixed(
                &[NodeId::Group(g)],
                &[],
                &[],
                Vec3::new(1.0, 0.0, 0.0),
                FlipAbout::Center,
            )
            .map(|_| ())
        }),
        ("ungroup", |d, _, g| d.ungroup(g).map(|_| ())),
        ("group_nodes", |d, h, g| {
            d.group_nodes(&[NodeId::Group(g), h.loose]).map(|_| ())
        }),
        ("reparent out", |d, _, g| {
            d.reparent_nodes(&[NodeId::Group(g)], None).map(|_| ())
        }),
        ("make_component", |d, _, g| {
            d.make_component(&[NodeId::Group(g)]).map(|_| ())
        }),
        ("wrap_linked", |d, _, g| {
            d.wrap_linked(NodeId::Group(g)).map(|_| ())
        }),
        ("boolean union", |d, h, g| {
            d.boolean_nodes(BooleanOp::Union, NodeId::Group(g), h.loose)
                .map(|_| ())
        }),
        ("boolean subtract", |d, h, g| {
            d.boolean_nodes(BooleanOp::Subtract, h.loose, NodeId::Group(g))
                .map(|_| ())
        }),
        ("cut_selection", |d, _, g| {
            d.cut_selection(&[NodeId::Group(g)]).map(|_| ())
        }),
        ("set_node_name", |d, _, g| {
            d.set_node_name(NodeId::Group(g), Some("x".into()))
                .map(|_| ())
        }),
        ("add_node_tag", |d, _, g| {
            d.add_node_tag(NodeId::Group(g), vec!["t".into()])
                .map(|_| ())
        }),
        ("attr_set", |d, _, g| {
            d.attr_set(
                AttrTarget::Entity(EntityRef::Group(g)),
                "ns",
                "k",
                AttrValue::Bool(true),
            )
            .map(|_| ())
        }),
        ("linked copy", |d, _, g| {
            d.duplicate_node(NodeId::Group(g), &ff::shift(20.0), LinkPolicy::Linked)
                .map(|_| ())
        }),
        ("linked array", |d, _, g| {
            d.duplicate_nodes_array(
                &[NodeId::Group(g)],
                &ff::shift(20.0),
                std::num::NonZeroU32::new(2).unwrap(),
                LinkPolicy::Linked,
            )
            .map(|_| ())
        }),
        ("linked flip copy", |d, _, g| {
            d.flip_copy(
                &[NodeId::Group(g)],
                Vec3::new(1.0, 0.0, 0.0),
                FlipAbout::Point(Point3::new(30.0, 0.0, 0.0)),
                LinkPolicy::Linked,
            )
            .map(|_| ())
        }),
        ("rescale_document", |d, _, _| {
            d.rescale_document(2.0).map(|_| ())
        }),
        ("delete_node", |d, _, g| {
            d.delete_node(NodeId::Group(g)).map(|_| ())
        }),
        ("delete_selection", |d, _, g| {
            d.delete_selection(&[NodeId::Group(g)], &[], &[])
                .map(|_| ())
        }),
    ]
}

/// D20.2: the deletes, which a lock on a member refuses and "newer" lets
/// through.
fn is_delete(op: &str) -> bool {
    matches!(op, "delete_node" | "delete_selection")
}

/// D19, section 5 ("Move a group that contains an R object: refused") and
/// playtest step 17: moving, rotating, scaling or flipping a group that
/// holds a read-only object, directly or one group further down, is
/// refused with `NewerNode` and changes nothing; so is every other edit a
/// user lock on that member refuses its group today. Deleting the group
/// stays allowed (D20.2), and undo brings it back still frozen.
#[test]
fn d19_every_refusal_a_locked_member_gives_its_group_holds_under_newer() {
    let mut lock_refusals = 0;
    for (what, op) in group_ops() {
        for outer in [false, true] {
            let at = |h: &GroupDoc| if outer { h.outer } else { h.inner };
            let (mut locked, lh) = group_doc(MemberFreeze::Lock);
            let by_lock = op(&mut locked, &lh, at(&lh));
            let (mut newer, nh) = group_doc(MemberFreeze::Newer);
            let before = newer.state_hash();
            let by_newer = op(&mut newer, &nh, at(&nh));
            let case = format!(
                "{what} on the {} group",
                if outer { "outer" } else { "inner" }
            );
            match (&by_lock, &by_newer) {
                (Err(DocumentError::LockedNode { .. }), _) if is_delete(what) => {
                    lock_refusals += 1;
                    assert!(
                        by_newer.is_ok(),
                        "{case}: a delete is allowed: {by_newer:?}"
                    );
                    newer.undo().expect("undo");
                    assert_eq!(newer.state_hash(), before, "{case}: undo brings it back");
                    assert!(
                        matches!(
                            newer.node_frozen_reason(nh.frozen),
                            Some(kernel::FreezeReason::Newer { .. })
                        ),
                        "{case}: back, still frozen"
                    );
                }
                (Err(DocumentError::LockedNode { .. }), Err(DocumentError::NewerNode { .. })) => {
                    lock_refusals += 1;
                    assert_eq!(newer.state_hash(), before, "{case}: nothing changed");
                }
                (Err(DocumentError::LockedNode { .. }), other) => {
                    panic!("{case}: a lock refuses it, newer data gave {other:?}")
                }
                _ => {}
            }
        }
    }
    // The list is the lock's: most of it refuses.
    assert!(lock_refusals >= 20, "only {lock_refusals} lock refusals");
}

/// Section 5 and playtest step 17, by name: Move of the group holding the
/// read-only box is refused with `NewerNode`, through each path a Move
/// takes, and the group stays where it was.
#[test]
fn d19_moving_a_group_that_holds_a_read_only_object_is_refused() {
    let fx = ff::readonly();
    let mut doc = load(&fx);
    let group = node(&doc, &fx, "group");
    let NodeId::Group(g) = group else { panic!() };
    let before = doc.state_hash();
    newer_err(doc.transform_group(g, &ff::shift(1.0)));
    newer_err(doc.transform_selection(&[group], &[], &ff::shift(1.0)));
    newer_err(doc.transform_mixed_selection(&[group], &[], &[], &ff::shift(1.0)));
    newer_err(doc.flip_nodes(
        &[group],
        &[],
        Vec3::new(1.0, 0.0, 0.0),
        kernel::FlipAbout::Center,
    ));
    assert_eq!(doc.state_hash(), before);
    // The read-only member alone may be deleted (D20.2).
    doc.delete_node(node(&doc, &fx, "group_ro"))
        .expect("the member alone is deleted");
}

/// The handles into [`linked_set_doc`].
struct LinkedSet {
    copies: Vec<kernel::InstanceId>,
}

/// Where a linked set's newer data sits.
#[derive(Clone, Copy, Debug)]
enum SetNewer {
    /// On the set's definition (its contents are frozen).
    Definition,
    /// On the Object inside it.
    Member,
    /// Nowhere: a plain set, in a document that carries other data.
    Nowhere,
}

/// A linked set of a board placed `copies` times, with `readonly` data
/// where `at` says, plus a loose box holding `keep` data so the document
/// always carries something.
fn linked_set_doc(at: SetNewer, copies: usize) -> (Document, LinkedSet) {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let other = ff::board(&mut doc, 20.0);
    doc.duplicate_nodes_array(
        &[NodeId::Object(a)],
        &ff::shift(3.0),
        std::num::NonZeroU32::new(u32::try_from(copies - 1).unwrap()).unwrap(),
        kernel::LinkPolicy::Linked,
    )
    .expect("linked copies");
    let def = doc.object_owner_component(a).expect("wrapped");
    assert!(doc.is_linked_set(def));
    let def_sid = ff::sid(&doc, EntityRef::Component(def));
    let member_sid = ff::sid(&doc, EntityRef::Object(a));
    let other_sid = ff::sid(&doc, EntityRef::Object(other));
    let kit = Kit::from_saved(&doc.save());
    let o = kit.index_of("objects", other_sid);
    let mut kit = kit
        .feature(Feature::new(
            "future-keep",
            "keep",
            &["objects.future_keep"],
        ))
        .entry_key("objects", o, "future_keep", "1");
    match at {
        SetNewer::Definition => {
            let c = kit.index_of("components", def_sid);
            kit = kit
                .feature(Feature::new(
                    "future-ro",
                    "readonly",
                    &["components.future_ro"],
                ))
                .entry_key("components", c, "future_ro", "1");
        }
        SetNewer::Member => {
            let m = kit.index_of("objects", member_sid);
            kit = kit
                .feature(Feature::new(
                    "future-ro",
                    "readonly",
                    &["objects.future_ro"],
                ))
                .entry_key("objects", m, "future_ro", "1");
        }
        SetNewer::Nowhere => {}
    }
    let doc = Document::load(&kit.finish()).expect("loads");
    let mut placed: Vec<kernel::InstanceId> = doc
        .sids()
        .filter_map(|(e, _)| match e {
            EntityRef::Instance(i) => Some(*i),
            _ => None,
        })
        .collect();
    placed.sort_by_key(|&i| ff::sid(&doc, EntityRef::Instance(i)));
    assert_eq!(placed.len(), copies);
    (doc, LinkedSet { copies: placed })
}

type SetOp = fn(&mut Document, &LinkedSet) -> Result<(), DocumentError>;

/// The user edits that end with the last-copy bake: each takes one copy
/// out of a set of two.
fn last_copy_ops() -> Vec<(&'static str, SetOp)> {
    vec![
        ("delete_node", |d, s| {
            d.delete_node(NodeId::Instance(s.copies[1])).map(|_| ())
        }),
        ("delete_selection", |d, s| {
            d.delete_selection(&[NodeId::Instance(s.copies[1])], &[], &[])
                .map(|_| ())
        }),
        ("explode_instance", |d, s| {
            d.explode_instance(s.copies[1]).map(|_| ())
        }),
        ("explode_instances", |d, s| {
            d.explode_instances(&[s.copies[1]]).map(|_| ())
        }),
        ("unlink_copies", |d, s| {
            d.unlink_copies(&[s.copies[1]]).map(|_| ())
        }),
    ]
}

/// D18, D19, the last-copy rule: a user edit that leaves a linked set
/// with one copy makes that copy plain as a step of the same edit. When
/// the set holds data from a newer Hew (on its definition or on its
/// member), that bake would make plain copies of it, so the whole edit is
/// refused with `NewerNode` and the document is untouched, rather than
/// going through with the bake left out.
#[test]
fn d19_an_edit_whose_last_copy_bake_meets_newer_data_is_refused_whole() {
    for at in [SetNewer::Definition, SetNewer::Member] {
        for (what, op) in last_copy_ops() {
            let (mut doc, set) = linked_set_doc(at, 2);
            let before = doc.state_hash();
            let undo_depth = doc.undo_depth();
            match op(&mut doc, &set) {
                Err(DocumentError::NewerNode { .. }) => {}
                other => panic!("{at:?}/{what}: expected NewerNode, got {other:?}"),
            }
            assert_eq!(doc.state_hash(), before, "{at:?}/{what}: untouched");
            assert_eq!(doc.undo_depth(), undo_depth, "{at:?}/{what}: no undo entry");
        }
    }
}

/// The last-copy rule as before where no bake is needed or nothing newer
/// is in the set: a set of three loses one copy and stays a set; a plain
/// set in a document that carries other data bakes its last copy.
#[test]
fn d19_the_last_copy_rule_is_unchanged_where_nothing_newer_is_baked() {
    for at in [SetNewer::Definition, SetNewer::Member] {
        let (mut doc, set) = linked_set_doc(at, 3);
        doc.delete_node(NodeId::Instance(set.copies[2]))
            .unwrap_or_else(|e| panic!("{at:?}: two copies stay, nothing bakes: {e:?}"));
    }
    for (what, op) in last_copy_ops() {
        let (mut doc, set) = linked_set_doc(SetNewer::Nowhere, 2);
        op(&mut doc, &set).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(
            !doc.node_is_live(NodeId::Instance(set.copies[0])),
            "{what}: the last copy was made plain"
        );
    }
}

/// D19, D20. The explicit Unlink of a linked set's last copies follows the
/// implicit bake's rule: Unlinking every copy of a set that holds newer data
/// (on its definition or its member) is `NewerNode` and changes nothing;
/// Unlinking a copy that is not the last stays allowed where two or more
/// copies remain.
#[test]
fn d19_unlinking_every_copy_of_a_newer_set_is_refused_whole() {
    for at in [SetNewer::Definition, SetNewer::Member] {
        for n in [2, 3] {
            let (mut doc, set) = linked_set_doc(at, n);
            let before = doc.state_hash();
            let undo_depth = doc.undo_depth();
            match doc.unlink_copies(&set.copies) {
                Err(DocumentError::NewerNode { .. }) => {}
                other => panic!("{at:?}/{n}: expected NewerNode, got {other:?}"),
            }
            assert_eq!(doc.state_hash(), before, "{at:?}/{n}: untouched");
            assert_eq!(doc.undo_depth(), undo_depth, "{at:?}/{n}: no undo entry");
        }
    }
}

#[test]
fn d19_unlinking_a_copy_that_is_not_the_last_stays_allowed() {
    for at in [SetNewer::Member, SetNewer::Nowhere] {
        let (mut doc, set) = linked_set_doc(at, 3);
        doc.unlink_copies(&set.copies[..1])
            .unwrap_or_else(|e| panic!("{at:?}: two copies stay: {e:?}"));
    }
    // A plain set unlinked whole is allowed.
    let (mut doc, set) = linked_set_doc(SetNewer::Nowhere, 2);
    doc.unlink_copies(&set.copies).expect("plain set unlinks");
}

// ══════════════════════════════════════════════════════════════════════ D21

/// D21. `touched` counts owners whose `tied` data a save now would not
/// write; it falls again after undo and counts a deleted owner.
#[test]
fn d21_touched_follows_the_edits() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    assert_eq!(facts(&mut doc).touched, 0);
    let b1 = obj(&doc, &fx, "box_1");
    nudge(&mut doc, b1);
    assert_eq!(facts(&mut doc).touched, 1);
    let b2 = obj(&doc, &fx, "box_2");
    nudge(&mut doc, b2);
    assert_eq!(facts(&mut doc).touched, 2);
    doc.undo().expect("undo");
    assert_eq!(
        facts(&mut doc).touched,
        1,
        "the value can fall again after undo"
    );
    doc.delete_node(node(&doc, &fx, "box_3")).expect("delete");
    assert_eq!(facts(&mut doc).touched, 2, "a deleted owner counts");
}

/// D21. A rename or a lock does not raise `touched` even though the change
/// ring lists it.
#[test]
fn d21_renames_and_locks_do_not_touch() {
    let fx = ff::tied();
    let mut doc = load(&fx);
    let n = node(&doc, &fx, "box_1");
    doc.set_node_name(n, Some("x".into())).expect("rename");
    doc.set_nodes_locked(&[n], true).expect("lock");
    assert_eq!(facts(&mut doc).touched, 0);
}

// ══════════════════════════════════════════════════════════════════════ D22

/// D22. A baseline file's report is empty; `newer_data` agrees.
#[test]
fn d22_a_baseline_report_is_empty() {
    let (mut doc, report) = load_report(&ff::rich().doc.save());
    assert_eq!(report, NewerData::default());
    assert_eq!(facts(&mut doc), report);
}

/// D22. The report lists each carried feature once, with its declaration
/// and its owner count; `newer_data` returns the same facts at load.
#[test]
fn d22_report_lists_features_with_since_rule_and_owners() {
    let (mut doc, report) = load_report(&ff::keep().bytes);
    let mut names: Vec<_> = report.features.iter().map(|f| f.name.clone()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            Some("future-keep-doc".into()),
            Some("future-keep-guide".into()),
            Some("future-keep-key".into())
        ]
    );
    for f in &report.features {
        assert_eq!(
            (f.since.as_deref(), f.rule, f.approx, f.owners),
            (Some("9.9.0"), CarryRule::Keep, false, 1)
        );
    }
    assert!(report.leftovers.is_empty());
    assert_eq!(report.touched, 0);
    assert_eq!(facts(&mut doc), report);

    let (_, report) = load_report(&ff::readonly().bytes);
    assert_eq!(report.features.len(), 1);
    assert_eq!(report.features[0].rule, CarryRule::Readonly);
    assert_eq!(
        report.features[0].owners, 2,
        "the loose box and the box in the group"
    );

    let (_, report) = load_report(&ff::approx().bytes);
    assert!(report.features.len() == 2 && report.features.iter().all(|f| f.approx));
}

/// D22, D9. Unclaimed data is reported with no name and no version, under
/// the rule it was carried by.
#[test]
fn d22_unclaimed_data_has_no_name_or_since() {
    let (_, report) = load_report(&ff::unclaimed().bytes);
    assert_eq!(report.features.len(), 1);
    let f = &report.features[0];
    assert_eq!(
        (f.name.clone(), f.since.clone(), f.rule, f.owners),
        (None, None, CarryRule::Tied, 1)
    );
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    let bytes = Kit::from_saved(&doc.save())
        .top_key("future_top", "1")
        .finish();
    let (_, report) = load_report(&bytes);
    assert_eq!(
        report.features[0].rule,
        CarryRule::Keep,
        "an unknown top-level key is keep"
    );
}

/// D22, D25. Opening yields no unsaved-changes mark.
#[test]
fn d25_opening_a_newer_file_does_not_mark_it_changed() {
    let (doc, _) = load_report(&ff::tied().bytes);
    assert!(doc.at_saved_mark());
}

// ══════════════════════════════════════════════════════════════════════ D26

/// The D26 self-test, over any slice of entries. Returns the problems.
fn registry_problems(defs: &[FeatureDef], format_doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    let owner_forms = |c: &str| {
        c.starts_with("objects.")
            || c.starts_with("groups.")
            || c.starts_with("components.")
            || c.starts_with("block:")
    };
    let mut seen = std::collections::BTreeSet::new();
    // D12: entries, and the claims inside each, are listed in ascending
    // order, which is the order a save writes them.
    if defs.windows(2).any(|w| w[0].name >= w[1].name) {
        out.push("entries are not in ascending name order".to_string());
    }
    for d in defs {
        if d.claims.windows(2).any(|w| w[0] >= w[1]) {
            out.push(format!("{}: claims are not in ascending order", d.name));
        }
        if !seen.insert(d.name) {
            out.push(format!("{}: listed twice", d.name));
        }
        // The probe features (D28) exist only under `format-probe` and
        // are not part of the format; the doc names real features only.
        if !d.name.starts_with("format-probe") && !format_doc.contains(d.name) {
            out.push(format!("{}: not named in HEW_FILE_FORMAT.md", d.name));
        }
        if d.name.is_empty()
            || !d
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-' || b.is_ascii_digit())
        {
            out.push(format!("{}: not lowercase ASCII with hyphens", d.name));
        }
        if d.claims.is_empty() {
            out.push(format!("{}: no claims", d.name));
        }
        if d.rule == CarryRule::Readonly && !d.claims.iter().all(|c| owner_forms(c)) {
            out.push(format!(
                "{}: readonly on an owner kind outside object, group, component",
                d.name
            ));
        }
        if d.rule == CarryRule::Keep && d.claims.iter().any(|c| c.starts_with("block:")) {
            out.push(format!("{}: a block: claim under keep", d.name));
        }
    }
    out
}

/// D26. Every registry entry is named in `HEW_FILE_FORMAT.md`, applies
/// `readonly` only to an object, group or component, never claims a
/// `block:` under `keep`, and is well formed. PASSES VACUOUSLY TODAY: the
/// registry ships empty.
#[test]
fn d26_registry_self_test() {
    let format_doc = include_str!("../../../docs/dev/HEW_FILE_FORMAT.md");
    let problems = registry_problems(kernel::carry::FEATURES, format_doc);
    assert!(problems.is_empty(), "{problems:?}");
}

/// D26. The self-test itself catches each failure it names. PASSES TODAY.
#[test]
fn d26_the_self_test_catches_what_it_names() {
    let mk = |name, rule, claims| FeatureDef {
        name,
        since: "9.9.0",
        rule,
        approx: false,
        claims,
        label_key: "k",
        validate: None,
    };
    let doc = "future-fine";
    assert!(
        registry_problems(&[mk("future-fine", CarryRule::Keep, &["objects.x"])], doc).is_empty()
    );
    for (bad, what) in [
        (
            mk("future-undocumented", CarryRule::Keep, &["objects.x"]),
            "not named",
        ),
        (
            mk("Future-Fine", CarryRule::Keep, &["objects.x"]),
            "lowercase",
        ),
        (
            mk("future-fine", CarryRule::Readonly, &["guides#x"]),
            "readonly",
        ),
        (
            mk("future-fine", CarryRule::Readonly, &["manifest.x"]),
            "readonly",
        ),
        (
            mk("future-fine", CarryRule::Keep, &["block:ABCD"]),
            "block:",
        ),
        (mk("future-fine", CarryRule::Keep, &[]), "no claims"),
    ] {
        let p = registry_problems(&[bad], doc);
        assert!(p.iter().any(|m| m.contains(what)), "{what}: {p:?}");
    }
}

// ══════════════════════════════════════════════════════════════════════ D27

/// D27, D28. `leftover.hew` read by a build that knows `format-probe-ref`:
/// the dangling reference is not an error, it is a leftover under `keep`,
/// listed in the report; it is written on save; `discard_leftovers` removes
/// it, marks the document changed, and the next load has none.
#[cfg(feature = "format-probe")]
#[test]
fn d27_a_dangling_reference_is_a_leftover_not_an_error() {
    let fx = ff::leftover();
    let (mut doc, report) = load_report(&fx.bytes);
    assert_eq!(report.leftovers.len(), 1);
    let l = &report.leftovers[0];
    assert_eq!(
        (l.feature.as_str(), l.owner_sid),
        (ff::PROBE_REF_FEATURE, Some(fx.sid("box_a")))
    );
    assert!(
        report
            .features
            .iter()
            .all(|f| f.name.as_deref() != Some(ff::PROBE_REF_FEATURE)),
        "a feature this build knows is not 'newer'"
    );
    assert!(
        has_key(
            &scan(&doc.save()),
            "objects",
            fx.sid("box_a"),
            ff::PROBE_REF_KEY
        ),
        "kept until cleaned up"
    );
    assert!(doc.at_saved_mark());
    assert_eq!(doc.discard_leftovers(), 1);
    assert!(
        !doc.at_saved_mark(),
        "discarding marks the document changed"
    );
    assert!(facts(&mut doc).leftovers.is_empty());
    let saved = doc.save();
    assert!(!has_key(
        &scan(&saved),
        "objects",
        fx.sid("box_a"),
        ff::PROBE_REF_KEY
    ));
    assert!(load_report(&saved).1.leftovers.is_empty());
}

/// D27, D28. A leftover is not undoable: undo does not bring it back.
#[cfg(feature = "format-probe")]
#[test]
fn d27_discard_leftovers_is_not_undoable() {
    let fx = ff::leftover();
    let (mut doc, _) = load_report(&fx.bytes);
    let depth = doc.undo_depth();
    doc.discard_leftovers();
    assert_eq!(doc.undo_depth(), depth);
    assert!(!has_key(
        &scan(&doc.save()),
        "objects",
        fx.sid("box_a"),
        ff::PROBE_REF_KEY
    ));
    let _ = doc.undo();
    assert!(!has_key(
        &scan(&doc.save()),
        "objects",
        fx.sid("box_a"),
        ff::PROBE_REF_KEY
    ));
}

/// D14, D27. An aborted bracket keeps the live carry table, so a discard
/// made inside it stays discarded and the document stays changed.
#[cfg(feature = "format-probe")]
#[test]
fn d27_discard_inside_an_aborted_bracket_stays_changed() {
    let fx = ff::leftover();
    let (mut doc, _) = load_report(&fx.bytes);
    doc.mark_saved();
    let txn = doc.begin_transaction();
    assert_eq!(doc.discard_leftovers(), 1);
    doc.abort_transaction(txn);
    assert!(!has_key(
        &scan(&doc.save()),
        "objects",
        fx.sid("box_a"),
        ff::PROBE_REF_KEY
    ));
    assert!(!doc.at_saved_mark());
}

/// D27, D28. A masked load reads as a build that does not know the
/// feature: the same key is plain carried data, with no leftover.
#[cfg(feature = "format-probe")]
#[test]
fn d27_a_masked_load_has_no_leftover() {
    let fx = ff::leftover();
    let doc = Document::load_masked(&fx.bytes, &[ff::PROBE_REF_FEATURE]).expect("loads masked");
    assert!(has_key(
        &scan(&doc.save()),
        "objects",
        fx.sid("box_a"),
        ff::PROBE_REF_KEY
    ));
    let mut doc = doc;
    assert!(facts(&mut doc).leftovers.is_empty());
}

/// D28. Every claim form of D8, every rule of D10 on the owner kinds a
/// registry entry may use, one `approx`, and the reference feature with
/// its `validate` are in the registry. Under `format-probe` the registry
/// is the probes and the released features.
#[cfg(feature = "format-probe")]
#[test]
fn d28_the_probes_cover_the_claim_forms_and_rule_cells() {
    let (defs, released): (Vec<_>, Vec<_>) = kernel::carry::FEATURES
        .iter()
        .partition(|d| d.name.starts_with("format-probe"));
    let released: Vec<_> = released.iter().map(|d| d.name).collect();
    assert_eq!(
        released,
        ["blend-picks", "blend-sides", "hefty-texture-axes"]
    );
    let claims: Vec<&str> = defs.iter().flat_map(|d| d.claims.iter().copied()).collect();
    let any = |f: &dyn Fn(&str) -> bool| claims.iter().any(|c| f(c));
    assert!(any(&|c| c.starts_with("objects.")), "entry key");
    assert!(any(&|c| c.starts_with("manifest.")), "manifest key");
    assert!(any(&|c| c.starts_with("guides#")), "guide kind");
    assert!(any(&|c| c.starts_with("annotations#")), "annotation kind");
    assert!(any(&|c| c.starts_with("block:")), "block");
    assert!(any(&|c| c.starts_with("entry:")), "zip prefix");
    for rule in [CarryRule::Keep, CarryRule::Tied, CarryRule::Readonly] {
        // The D10 table's rows: (object, group, component), (instance,
        // sketch, guide, material, annotation), (scene, tag, document).
        // `readonly` may be declared only on the first row (D26).
        let on = |array: &str| {
            defs.iter()
                .any(|d| d.rule == rule && d.claims.iter().any(|c| c.starts_with(array)))
        };
        let row1 = ["objects.", "groups.", "components."];
        let row23 = [
            "instances.",
            "sketches.",
            "guides.",
            "materials.",
            "annotations.",
            "scenes.",
            "tags.",
            "manifest.",
        ];
        assert!(row1.iter().all(|a| on(a)), "{rule:?} on every row-1 kind");
        if rule != CarryRule::Readonly {
            assert!(row23.iter().all(|a| on(a)), "{rule:?} on every other kind");
        }
    }
    assert!(defs.iter().any(|d| d.approx));
    let r = kernel::carry::known_feature(ff::PROBE_REF_FEATURE).expect("the reference probe");
    assert_eq!(
        (r.rule, r.claims),
        (CarryRule::Keep, &["objects.probe_ref"][..])
    );
    assert!(r.validate.is_some());
}

/// D28, D10, D8. Every claim of every probe, written into a file, is
/// carried by a build that knows the probe, under the rule the D10 table
/// gives its owner; a build that does not know it reports it as newer and
/// writes the same bytes back; post-baseline keys are written in ascending
/// order (D12).
#[cfg(feature = "format-probe")]
#[test]
fn d28_every_probe_claim_is_carried_under_its_rule_and_round_trips_masked() {
    let r = ff::rich();
    let base = r.doc.save();
    let arrays = [
        "components",
        "groups",
        "guides",
        "instances",
        "materials",
        "objects",
        "sketches",
        "tags",
    ];
    // The probes only: a released feature's `validate` does not accept the
    // stand-in values written here.
    for def in kernel::carry::FEATURES
        .iter()
        .filter(|d| d.name.starts_with("format-probe"))
    {
        let mut kit = Kit::from_saved(&base);
        let mut feature = Feature::new(def.name, def.rule.token(), def.claims).since(def.since);
        if def.approx {
            feature = feature.approx();
        }
        kit = kit.feature(feature);
        let mut injected = 0;
        for claim in def.claims {
            if let Some(key) = claim.strip_prefix("manifest.") {
                kit = kit.top_key(key, "1");
            } else if let Some(tag) = claim.strip_prefix("block:") {
                kit = kit.block(1, tag, b"x");
            } else if let Some(prefix) = claim.strip_prefix("entry:") {
                kit = kit.zip_entry(&format!("{prefix}a.bin"), b"a");
            } else if let Some(kind) = claim.strip_prefix("guides#") {
                kit = kit.opaque_guide(kind).0;
            } else if let Some(kind) = claim.strip_prefix("annotations#") {
                kit = kit.opaque_annotation(kind).0;
            } else {
                let (array, key) = claim.split_once('.').expect("an entry-key claim");
                if !arrays.contains(&array) {
                    continue; // no scene or annotation entity in the document
                }
                let value = if key == "probe_ref" {
                    kit.sid("objects", 1).to_string()
                } else {
                    "1".to_string()
                };
                kit = kit.entry_key(array, 0, key, &value);
            }
            injected += 1;
        }
        let bytes = kit.finish();

        let (doc, report) = load_report(&bytes);
        assert!(
            report.features.is_empty() && report.leftovers.is_empty(),
            "{}: a known feature is not newer and its data is live: {report:?}",
            def.name
        );
        let items: Vec<_> = doc
            .carry()
            .rows()
            .flat_map(|(_, row)| row.items.iter().map(move |i| (row.owner, i)))
            .filter(|(_, i)| i.feature.as_deref() == Some(def.name))
            .collect();
        assert_eq!(items.len(), injected, "{}", def.name);
        for (owner, item) in items {
            let want = match &item.data {
                kernel::carry::CarriedData::Entry { .. } => CarryRule::Keep,
                kernel::carry::CarriedData::Block(_) => match owner.apply(def.rule) {
                    CarryRule::Keep => CarryRule::Tied,
                    r => r,
                },
                _ => owner.apply(def.rule),
            };
            assert_eq!(item.rule, want, "{} on {owner:?}", def.name);
        }

        let masked = Document::load_masked(&bytes, &[def.name]).expect("loads masked");
        let reported = masked.newer_data();
        // One line per (feature, applied rule): owners of different kinds
        // may apply the declared rule differently (D10).
        assert!(!reported.features.is_empty(), "{}", def.name);
        assert!(reported.features.iter().all(|f| {
            f.name.as_deref() == Some(def.name)
                && f.approx == def.approx
                && f.since.as_deref() == Some(def.since)
        }));
        assert_eq!(
            without_app_version(&masked.save()),
            without_app_version(&bytes),
            "{}: a masked round trip is byte-identical",
            def.name
        );
        assert_eq!(
            without_app_version(&doc.save()),
            without_app_version(&bytes),
            "{}: and so is an unmasked one",
            def.name
        );
        let s = scan(&bytes);
        assert!(
            s.entries
                .iter()
                .all(|e| e.post_keys.windows(2).all(|w| w[0] < w[1]))
        );
        assert!(s.top_post_keys.windows(2).all(|w| w[0] < w[1]));
    }
}

/// D27, D28. A reference to a live object is not a leftover; a reference
/// to a deleted one is, at the next load, and is dropped by cleanup.
#[cfg(feature = "format-probe")]
#[test]
fn d27_the_reference_probe_validates_that_its_target_is_live() {
    let mut doc = Document::new();
    let a = ff::board(&mut doc, 0.0);
    let b = ff::board(&mut doc, 2.0);
    let (sid_b, ai) = {
        let kit = Kit::from_saved(&doc.save());
        (
            ff::sid(&doc, EntityRef::Object(b)),
            kit.index_of("objects", ff::sid(&doc, EntityRef::Object(a))),
        )
    };
    let write = |doc: &Document, target: u64| {
        let kit = Kit::from_saved(&doc.save());
        kit.feature(Feature::new(
            ff::PROBE_REF_FEATURE,
            "keep",
            &["objects.probe_ref"],
        ))
        .entry_key("objects", ai, ff::PROBE_REF_KEY, &target.to_string())
        .finish()
    };
    let bytes = write(&doc, sid_b);
    assert!(load_report(&bytes).1.leftovers.is_empty());
    // Delete the target in the session: the reference dangles in the next
    // file, not in this session.
    let (mut loaded, _) = load_report(&bytes);
    let bo = ff::object_by_sid(&loaded, sid_b);
    loaded.delete_node(NodeId::Object(bo)).expect("delete");
    assert!(facts(&mut loaded).leftovers.is_empty());
    let saved = loaded.save();
    let (mut reloaded, report) = load_report(&saved);
    assert_eq!(report.leftovers.len(), 1);
    assert_eq!(report.leftovers[0].label_key, "format-probe.ref");
    assert_eq!(reloaded.discard_leftovers(), 1);
    assert_eq!(reloaded.discard_leftovers(), 0);
}

// ═════════════════════════════════════════════════════════ the kit and fixtures

/// The ten fixtures are what section 6 says, and the raw scanner sees
/// them as such. PASSES TODAY: this checks the kit, not the reader.
#[test]
fn kit_the_ten_fixtures_hold_what_the_design_says() {
    let all = ff::all();
    let names: Vec<_> = all.iter().map(|f| f.name).collect();
    assert_eq!(
        names,
        [
            "keep",
            "tied",
            "readonly",
            "readonly-def",
            "approx",
            "others",
            "unclaimed",
            "container-35",
            "geometry-13",
            "leftover"
        ]
    );
    let by = |n: &str| scan(&all.iter().find(|f| f.name == n).unwrap().bytes);
    for fx in &all {
        let s = scan(&fx.bytes);
        assert!(s.container >= 34, "{}", fx.name);
        assert_eq!(s.geometry_version, Some(11), "{}", fx.name);
        assert!(s.needs_hew.is_some(), "{}", fx.name);
        assert!(
            String::from_utf8_lossy(&raw::read_zip(&fx.bytes).unwrap()[0].1)
                .contains("\"app_version\": \"9.9.0\"")
        );
    }
    let k = by("keep");
    assert_eq!(
        k.feature_names(),
        ["future-keep-doc", "future-keep-guide", "future-keep-key"]
    );
    assert_eq!(
        k.top_post_keys,
        ["features", "future_keep_doc", "needs_hew"]
    );
    assert_eq!(k.entries.iter().filter(|e| e.array == "objects").count(), 1);
    assert!(
        k.entries
            .iter()
            .any(|e| e.array == "guides" && e.kind.as_deref() == Some("future-guide"))
    );
    let t = by("tied");
    assert_eq!(objects_with_key(&t, "future_tied").len(), 3);
    assert_eq!(objects_with_block(&t, "FTIE").len(), 3);
    assert_eq!(t.claimed_entries.len(), 1);
    assert!(t.buffers.iter().all(|b| b.version == 12));
    let r = by("readonly");
    assert_eq!(objects_with_key(&r, "future_ro").len(), 2);
    assert_eq!(r.buffers.len(), 4);
    assert_eq!(
        by("readonly-def")
            .entries
            .iter()
            .filter(|e| e.array == "components")
            .count(),
        1
    );
    assert_eq!(by("readonly-def").buffers.len(), 1);
    assert!(
        by("approx")
            .features
            .iter()
            .all(|(_, d)| d.contains("\"approx\":true"))
    );
    let o = by("others");
    assert!(
        ["guides", "materials", "sketches"]
            .iter()
            .all(|a| o.entries.iter().any(|e| &e.array == a))
    );
    let u = by("unclaimed");
    assert!(u.features.is_empty() && u.entries.len() == 1);
    assert_eq!(by("container-35").container, 35);
    assert_eq!(by("container-35").needs_hew.as_deref(), Some("9.9.0"));
    let g = by("geometry-13");
    assert_eq!(
        (
            g.container,
            g.buffers.iter().filter(|b| b.version == 13).count()
        ),
        (34, 1)
    );
    assert!(objects_with_key(&by("leftover"), ff::PROBE_REF_KEY).len() == 1);
}

/// Writes the fixtures to disk for the playtest: set `HEW_FIXTURE_OUT` to a
/// directory and run
/// `HEW_FIXTURE_OUT=/some/dir cargo test -p kernel --test all -- --ignored write_fixtures`.
#[test]
#[ignore = "writes files: set HEW_FIXTURE_OUT"]
fn write_fixtures_to_disk() {
    let dir = std::env::var("HEW_FIXTURE_OUT").expect("set HEW_FIXTURE_OUT to an output directory");
    let paths = ff::write_all(std::path::Path::new(&dir)).expect("write");
    assert_eq!(paths.len(), 10);
}

// ═══════════════════════════════════════════════════ review survivors

/// D3. A `keep` key inside a top-level sub-object the save no longer
/// writes (axes reset to identity, the view style cleared, the
/// geo-reference removed) has nowhere to go. The save is decided from what
/// it actually wrote: the 33/11 baseline, not a 34 with nothing newer in
/// it.
#[test]
fn d3_a_kept_key_whose_sub_object_is_gone_saves_as_33() {
    type Set = fn(&mut Document);
    let cases: [(&str, Set, Set); 3] = [
        (
            "axes",
            |d| {
                d.set_axes(
                    Point3::new(1.0, 2.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                )
                .expect("axes");
            },
            |d| {
                d.set_axes(
                    Point3::new(0.0, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                )
                .expect("reset axes");
            },
        ),
        (
            "view_style",
            |d| {
                d.set_view_style(Some(kernel::style::ViewStyle {
                    background: [10, 20, 30],
                    sky: None,
                    ground: None,
                    axes: true,
                    section: kernel::style::SectionLook::default(),
                    guides_color: None,
                    guides_hidden: None,
                }))
            },
            |d| d.set_view_style(None),
        ),
        (
            "geo",
            |d| {
                d.set_geo_reference(Some(kernel::GeoReference {
                    name: "grid".to_string(),
                    scale: 1.0,
                    ..Default::default()
                }))
                .expect("geo");
            },
            |d| {
                d.set_geo_reference(None).expect("clear geo");
            },
        ),
    ];
    for (parent, set, clear) in cases {
        let mut doc = Document::new();
        ff::board(&mut doc, 0.0);
        set(&mut doc);
        let bytes = Kit::from_saved(&doc.save())
            .sub_key(parent, "future_sub", "{\"s\":1}")
            .finish();
        let mut loaded = Document::load(&bytes).expect("loads");
        // Still written while the sub-object is.
        assert_eq!(scan(&loaded.save()).container, 34, "{parent}: carried");
        clear(&mut loaded);
        let saved = loaded.save();
        let s = scan(&saved);
        assert_eq!(s.container, 33, "{parent}: nothing newer was written");
        assert_eq!(s.needs_hew, None, "{parent}");
        assert!(
            s.features.is_empty() && s.top_post_keys.is_empty(),
            "{parent}"
        );
        assert!(s.buffers.iter().all(|b| b.version == 11), "{parent}");
        assert!(!manifest_text(&saved).contains("future_sub"), "{parent}");
    }
}

/// D9. A baseline key the typed writer omits (`camera.image_width: null`,
/// skipped when unset) is not newer data, even below the top level: the
/// report is empty, nothing is carried and a save is 33.
#[test]
fn d9_an_omitted_baseline_key_below_the_top_level_is_not_newer_data() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    doc.set_camera_state(kernel::CameraState {
        projection: kernel::CameraProjection::Perspective,
        fov_deg: 35.0,
        parallel_height: 5.0,
        eye: Point3::new(5.0, -5.0, 5.0),
        target: Point3::new(0.0, 0.0, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        image_width: None,
        aspect_ratio: None,
    });
    let bytes = Kit::from_saved(&doc.save())
        .sub_key("camera", "image_width", "null")
        .finish();
    let (mut loaded, report) = load_report(&bytes);
    assert!(report.features.is_empty(), "{report:?}");
    assert!(report.leftovers.is_empty() && report.touched == 0);
    assert!(loaded.carry().is_empty(), "nothing is carried");
    assert!(facts(&mut loaded).features.is_empty());
    let s = scan(&loaded.save());
    assert_eq!(s.container, 33);
    assert_eq!(s.needs_hew, None);
}

/// D6. The peek reads an object only: a manifest that is a JSON array is
/// `MalformedManifest`, whatever its elements; an integer `format_version`
/// past `u32` is a newer container (`found` saturates), not damage.
#[test]
fn d6_the_peek_wants_an_object_and_saturates_a_huge_version() {
    for text in ["[35,\"9.9.0\",{}]", "[34]", "\"34\"", "34"] {
        let bytes = raw::write_zip(&[("manifest.json".to_string(), text.as_bytes().to_vec())]);
        assert!(
            matches!(
                Document::load(&bytes),
                Err(LoadError::MalformedManifest { .. })
            ),
            "{text}: {:?}",
            Document::load(&bytes).err()
        );
    }
    for version in ["4294967296", "18446744073709551615", "18446744073709551616"] {
        let text = format!("{{\"format_version\":{version},\"needs_hew\":\"9.9.0\"}}");
        let bytes = raw::write_zip(&[("manifest.json".to_string(), text.into_bytes())]);
        assert_eq!(
            Document::load(&bytes).err(),
            Some(LoadError::UnsupportedVersion {
                found: u32::MAX,
                needs_hew: Some("9.9.0".to_string())
            }),
            "{version}"
        );
    }
}

/// D19, D20.4. Make Unique on the last placement of a linked set retires
/// the set, so its data from a newer Hew (on the definition or on its
/// member) would go with it: refused with `NewerNode`, untouched, the same
/// predicate as the last-copy bake. Make Unique on a placement that leaves
/// another stays allowed, and so does the last one of a plain set.
#[test]
fn d20_make_unique_of_a_newer_sets_last_placement_is_refused() {
    for at in [SetNewer::Definition, SetNewer::Member] {
        let (mut doc, set) = linked_set_doc(at, 2);
        doc.make_unique(set.copies[0])
            .unwrap_or_else(|e| panic!("{at:?}: another copy stays: {e:?}"));
        let before = doc.state_hash();
        let undo_depth = doc.undo_depth();
        match doc.make_unique(set.copies[1]) {
            Err(DocumentError::NewerNode { .. }) => {}
            other => panic!("{at:?}: expected NewerNode, got {other:?}"),
        }
        assert_eq!(doc.state_hash(), before, "{at:?}: untouched");
        assert_eq!(doc.undo_depth(), undo_depth, "{at:?}: no undo entry");
    }
    let (mut doc, set) = linked_set_doc(SetNewer::Nowhere, 2);
    doc.make_unique(set.copies[0]).expect("plain set");
    doc.make_unique(set.copies[1])
        .expect("plain set, last copy");
}

/// D20.4. A component definition is not retired when its last placement is
/// made unique (it stays in the file, unplaced), so Make Unique of every
/// instance of an R definition is allowed and the definition keeps its
/// data.
#[test]
fn d20_make_unique_of_every_instance_of_an_r_definition_keeps_its_data() {
    let fx = ff::readonly_def();
    let mut doc = load(&fx);
    for role in ["instance_1", "instance_2", "instance_3"] {
        let Some(EntityRef::Instance(i)) = ff::entity_by_sid(&doc, fx.sid(role)) else {
            panic!("{role}");
        };
        doc.make_unique(i)
            .unwrap_or_else(|e| panic!("{role}: {e:?}"));
    }
    let s = scan(&doc.save());
    assert!(has_key(
        &s,
        "components",
        fx.sid("component"),
        "future_ro_def"
    ));
}

/// D9. A key that appears twice in an object the typed parse reads as a
/// map keeps its last value, as in every baseline reader; the shadowed
/// value's keys are not lifted as newer data.
#[test]
fn d9_a_shadowed_duplicate_member_is_not_newer_data() {
    let mut doc = Document::new();
    ff::board(&mut doc, 0.0);
    doc.attr_set(
        kernel::AttrTarget::Document,
        "com.example",
        "b",
        kernel::AttrValue::Int(2),
    )
    .expect("attr");
    let bytes = Kit::from_saved(&doc.save()).container(34).finish();
    let zip = raw::read_zip(&bytes).unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for (n, b) in zip {
        if n == "manifest.json" {
            let text = String::from_utf8(b).unwrap();
            let at = text.find("\"com.example\":").expect("namespace");
            let text = format!(
                "{}\"com.example\": {{\"a\": 1}},\n    {}",
                &text[..at],
                &text[at..]
            );
            entries.push((n, text.into_bytes()));
        } else {
            entries.push((n, b));
        }
    }
    let (mut loaded, report) = load_report(&raw::write_zip(&entries));
    assert!(report.features.is_empty(), "{report:?}");
    assert!(
        loaded.carry().is_empty(),
        "the shadowed member is not carried"
    );
    let saved = loaded.save();
    assert_eq!(scan(&saved).container, 33);
    assert!(!manifest_text(&saved).contains("\"a\": 1"));
    let _ = facts(&mut loaded);
}

/// D9/D12. Two claimed zip entries whose raw names differ but decode to
/// the same path (a UTF-8 "é" and an unflagged CP437 0x82) cannot both be
/// written back: a zip holds one entry per name. The approved ruling is
/// that such a file is refused at load with a typed malformed-manifest
/// error; loading it is a defect.
#[test]
fn claimed_zip_entries_decoding_to_one_path_are_refused_at_load() {
    let mut plain = Document::new();
    ff::board(&mut plain, 0.1);
    let mut bytes = Kit::from_saved(&plain.save())
        .feature(Feature::new("future-zip", "keep", &["entry:future-zip/"]))
        .zip_entry("future-zip/\u{e9}", b"utf8 entry")
        .zip_entry("future-zip/@", b"cp437 entry")
        .finish();
    // The ASCII name carries no UTF-8 flag; turn its '@' into 0x82 (CP437
    // 'é') in the local header and the central directory. Entries are
    // stored, so the CRC covers the data only and stays valid.
    let needle = b"future-zip/@";
    let hits: Vec<usize> = (0..=bytes.len() - needle.len())
        .filter(|&i| &bytes[i..i + needle.len()] == needle)
        .collect();
    assert_eq!(hits.len(), 2, "one local header and one central record");
    for i in hits {
        bytes[i + needle.len() - 1] = 0x82;
    }
    {
        let zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes[..])).expect("zip opens");
        let decoded: Vec<String> = zip
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .filter(|n| n.starts_with("future-zip/"))
            .collect();
        assert_eq!(
            decoded,
            vec!["future-zip/\u{e9}".to_string(); 2],
            "precondition: two entries, one decoded name"
        );
    }

    assert!(
        matches!(
            Document::load(&bytes),
            Err(LoadError::MalformedManifest { .. })
        ),
        "two entries decoding to one claimed path must be refused as a malformed manifest"
    );
}
