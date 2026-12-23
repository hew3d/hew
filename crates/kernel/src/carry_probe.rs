//! Probe features (future-proof-files D28): test features that stand in for
//! a real format addition so that the reader, the writer and the freeze
//! machinery have something to exercise while the registry would otherwise
//! ship empty. Compiled only under the `format-probe` cargo feature; a
//! build without it has no probe symbols (see the production wall test in
//! `carry.rs`).
//!
//! Between them the entries claim every form of D8 and, on every owner kind
//! a registry entry may use, every rule of the D10 table. `readonly` on an
//! instance, sketch, guide, material or annotation, and on a scene, tag or
//! the document, is a cell the D26 self-test forbids a registry entry to
//! use; those cells are covered by features a test file declares for itself.
//! Entries are listed in ascending name order, and every claim list is in
//! ascending order.

use crate::carry::{CarriedData, CarriedItem, CarryRule, FeatureDef, SidObjects};
use crate::document::Document;

/// The reference probe: a `keep` key `probe_ref` on an object holding
/// another object's `sid`. The reference is live when an object with that
/// `sid` exists; a dangling one is a leftover at load (D27).
pub const REF_FEATURE: &str = "format-probe-ref";

/// The released entries, then the probe entries, in ascending name order.
pub static FEATURES: &[FeatureDef] = &[
    crate::carry::BLEND_PICKS,
    crate::carry::BLEND_SIDES,
    // `approx` (D7): a `tied` feature that a build ignoring it draws
    // differently.
    FeatureDef {
        name: "format-probe-approx",
        since: "1.5.1",
        rule: CarryRule::Tied,
        approx: true,
        claims: &["block:PRAP", "objects.probe_approx"],
        label_key: "format-probe.approx",
        validate: None,
    },
    // `keep` on every owner kind, and every claim form: entry keys on each
    // array, a top-level key, opaque guide and annotation kinds, a zip
    // prefix. (A `block:` claim may not be `keep`.)
    FeatureDef {
        name: "format-probe-keep",
        since: "1.5.1",
        rule: CarryRule::Keep,
        approx: false,
        claims: &[
            "annotations#probe-keep",
            "annotations.probe_keep",
            "components.probe_keep",
            "entry:probe-keep/",
            "groups.probe_keep",
            "guides#probe-keep",
            "guides.probe_keep",
            "instances.probe_keep",
            "manifest.probe_keep",
            "materials.probe_keep",
            "objects.probe_keep",
            "scenes.probe_keep",
            "sketches.probe_keep",
            "tags.probe_keep",
        ],
        label_key: "format-probe.keep",
        validate: None,
    },
    // `readonly`, on the owner kinds that may freeze: object, group,
    // component, and a block of an object.
    FeatureDef {
        name: "format-probe-readonly",
        since: "1.5.1",
        rule: CarryRule::Readonly,
        approx: false,
        claims: &[
            "block:PRRO",
            "components.probe_readonly",
            "groups.probe_readonly",
            "objects.probe_readonly",
        ],
        label_key: "format-probe.readonly",
        validate: None,
    },
    FeatureDef {
        name: REF_FEATURE,
        since: "1.5.1",
        rule: CarryRule::Keep,
        approx: false,
        claims: &["objects.probe_ref"],
        label_key: "format-probe.ref",
        validate: Some(validate_ref),
    },
    // `tied` on every owner kind (on a scene, a tag and the document it is
    // applied as `keep`, D10), and every claim form.
    FeatureDef {
        name: "format-probe-tied",
        since: "1.5.1",
        rule: CarryRule::Tied,
        approx: false,
        claims: &[
            "annotations#probe-tied",
            "annotations.probe_tied",
            "block:PRTI",
            "components.probe_tied",
            "entry:probe-tied/",
            "groups.probe_tied",
            "guides#probe-tied",
            "guides.probe_tied",
            "instances.probe_tied",
            "manifest.probe_tied",
            "materials.probe_tied",
            "objects.probe_tied",
            "scenes.probe_tied",
            "sketches.probe_tied",
            "tags.probe_tied",
        ],
        label_key: "format-probe.tied",
        validate: None,
    },
    crate::carry::TEXTURE_AXES,
];

/// `format-probe-ref`'s `validate`: the item is a key whose value is the
/// `sid` of a live object.
fn validate_ref(
    doc: &Document,
    objects: &SidObjects,
    _owner: Option<u64>,
    item: &CarriedItem,
) -> bool {
    let CarriedData::Key { raw, .. } = &item.data else {
        return true;
    };
    let Ok(sid) = raw.trim().parse::<u64>() else {
        return false;
    };
    objects.id(sid).is_some_and(|o| doc.object(o).is_some())
}
