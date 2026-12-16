//! The message for `SkpError::TooManyPlacements` names the cap and does not
//! call the file damaged.
//!
//! A file that nests components past the cap is valid: it is built so its
//! nesting multiplies, and nothing in it is broken. The old sentence said a
//! damaged file can look like this, which was wrong for such a file.

use skp_import::SkpError;

#[test]
fn too_many_placements_names_the_cap() {
    let text = SkpError::TooManyPlacements.to_string();
    let cap = kernel::MAX_EXPANDED_PLACEMENTS.to_string();
    assert!(
        text.contains(&cap),
        "the message should name the cap {cap}, got: {text}"
    );
}

#[test]
fn too_many_placements_does_not_call_the_file_damaged() {
    let text = SkpError::TooManyPlacements.to_string();
    assert!(
        !text.contains("damaged"),
        "a valid file over the cap must not be called damaged, got: {text}"
    );
}
