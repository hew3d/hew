//! Data from a newer Hew, as the API surfaces report it (future-proof-files
//! D22, D24): the document's load report, a node's own `newer` state, and
//! the text a refused load carries.

use kernel::carry::{CarryKey, CarryRule, NewerData, Since};
use kernel::{Document, EntityRef, LoadError};
use serde_json::{Value, json};

/// The load report as JSON, snake_case like the rest of this crate:
/// `{ features: [{ name, since, rule, approx, owners }],
///    leftovers: [{ feature, label_key, owner_sid }], touched, readonly_owners }`.
/// `name` and `since` are `null` for unclaimed data; `rule` is `"keep"`,
/// `"tied"` or `"readonly"`; `owner_sid` is a decimal string, `null` when
/// the document owns the leftover.
pub fn newer_data_value(report: &NewerData) -> Value {
    json!({
        "features": report.features.iter().map(|f| json!({
            "name": f.name,
            "since": f.since,
            "rule": f.rule.token(),
            "approx": f.approx,
            "owners": f.owners,
        })).collect::<Vec<_>>(),
        "leftovers": report.leftovers.iter().map(|l| json!({
            "feature": l.feature,
            "label_key": l.label_key,
            "owner_sid": l.owner_sid.map(|s| s.to_string()),
        })).collect::<Vec<_>>(),
        "touched": report.touched,
        "readonly_owners": report.readonly_owners,
    })
}

/// The `newer` state of an entity's carry row: `{ since, readonly, approx }`,
/// or `None` when the row holds no data of a feature this build does not
/// know. `since` is the highest among the features whose data the row
/// holds, `major.minor.patch`, `null` when none of it names a feature;
/// `readonly` says the row holds `readonly` data (the owner is frozen, or a
/// component's contents are); `approx` says a build that ignores the data
/// draws the owner differently.
pub fn node_newer(doc: &Document, entity: EntityRef) -> Option<Value> {
    let table = doc.carry();
    if table.is_empty() {
        return None;
    }
    let key = CarryKey::Sid(doc.sid_of(&entity)?);
    let row = table.row(key)?;
    let mut any = false;
    let mut readonly = false;
    let mut since: Option<Since> = None;
    for item in &row.items {
        let decl = item.feature.as_deref().and_then(|f| table.feature(f));
        if decl.is_some_and(|d| d.known) {
            continue;
        }
        any = true;
        if item.rule == CarryRule::Readonly {
            readonly = true;
        }
        if let Some(d) = decl {
            since = since.max(Some(d.release));
        }
    }
    any.then(|| {
        json!({
            "since": since.map(|s| s.to_string()),
            "readonly": readonly,
            "approx": table.approx(key),
        })
    })
}

/// Adds `newer` to `row` when `entity`'s row holds data from a newer Hew.
pub fn add_newer(doc: &Document, entity: EntityRef, row: &mut Value) {
    if let Some(newer) = node_newer(doc, entity) {
        row["newer"] = newer;
    }
}

/// Why a file failed to load, as the person is told (D24): the versioned
/// sentence for a container that needs a later release, today's wording for
/// a newer layout that names none, and `None` for every other error (the
/// caller keeps its own text for those).
pub fn unsupported_version_text(e: &LoadError) -> Option<String> {
    match e {
        LoadError::UnsupportedVersion {
            needs_hew: Some(release),
            ..
        } => Some(format!(
            "This file needs Hew {release} or later. Update Hew and try again."
        )),
        LoadError::UnsupportedVersion {
            needs_hew: None, ..
        } => Some(
            "This file needs a newer version of Hew than this one. Update Hew and try again."
                .to_string(),
        ),
        _ => None,
    }
}

/// Why a file failed to load, for the errors whose own text names the cause:
/// [`unsupported_version_text`], and the `Display` text of the two nesting
/// bounds. `None` for every other error.
pub fn load_failure_text(e: &LoadError) -> Option<String> {
    match e {
        LoadError::TooManyPlacements { .. } | LoadError::NestingTooDeep => Some(e.to_string()),
        _ => unsupported_version_text(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_version_text_is_versioned_only_with_a_release() {
        let with = LoadError::UnsupportedVersion {
            found: 35,
            needs_hew: Some("9.9.0".into()),
        };
        assert_eq!(
            unsupported_version_text(&with).as_deref(),
            Some("This file needs Hew 9.9.0 or later. Update Hew and try again.")
        );
        let without = LoadError::UnsupportedVersion {
            found: 13,
            needs_hew: None,
        };
        assert_eq!(
            unsupported_version_text(&without).as_deref(),
            Some("This file needs a newer version of Hew than this one. Update Hew and try again.")
        );
        assert_eq!(unsupported_version_text(&LoadError::NotAContainer), None);
    }

    #[test]
    fn the_nesting_bounds_are_named_by_their_own_text() {
        let deep = load_failure_text(&LoadError::NestingTooDeep).unwrap();
        assert_eq!(deep, LoadError::NestingTooDeep.to_string());
        let wide = LoadError::TooManyPlacements {
            what: "the document expands",
        };
        assert_eq!(load_failure_text(&wide), Some(wide.to_string()));
        assert_eq!(load_failure_text(&LoadError::NotAContainer), None);
    }

    #[test]
    fn a_plain_document_has_no_newer_state() {
        let doc = Document::new();
        assert_eq!(newer_data_value(&doc.newer_data())["touched"], 0);
        assert!(
            newer_data_value(&doc.newer_data())["features"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
