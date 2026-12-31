//! The shared vectors and the ordering the derived versions must have
//! (docs/design/dev-version.md section 6).

use build_version::derive;
use semver::Version;
use serde_json::Value;

fn vectors() -> Vec<Value> {
    let text = std::fs::read_to_string(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/vectors.json"),
    )
    .expect("vectors.json");
    serde_json::from_str::<Vec<Value>>(&text).expect("vectors.json parses")
}

fn opt(v: &Value) -> Option<&str> {
    v.as_str()
}

#[test]
fn vectors_has_all_cases() {
    assert_eq!(vectors().len(), 23);
}

#[test]
fn derive_matches_every_vector() {
    for v in vectors() {
        let got = derive(
            v["preview"].as_bool().unwrap(),
            opt(&v["pre"]),
            opt(&v["release"]),
        );
        assert_eq!(got.as_deref(), opt(&v["expect"]), "{}", v["name"]);
    }
}

#[test]
fn every_non_null_expect_parses_as_semver() {
    for v in vectors() {
        if let Some(e) = opt(&v["expect"]) {
            Version::parse(e).unwrap_or_else(|err| panic!("{}: {e}: {err}", v["name"]));
        }
    }
}

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

fn strictly_ascending(chain: &[&str]) {
    for w in chain.windows(2) {
        assert!(v(w[0]) < v(w[1]), "{} < {}", w[0], w[1]);
    }
}

#[test]
fn preview_versions_sort_between_their_pre_release_and_the_next() {
    strictly_ascending(&[
        "1.6.0-pre.4",
        "1.6.0-pre.4.dev.1.gf21768dd",
        "1.6.0-pre.5",
        "1.6.0",
    ]);
}

#[test]
fn release_line_versions_sort_between_the_release_and_the_next_pre_release() {
    strictly_ascending(&["1.5.2", "1.6.0-dev.29.gf21768dd", "1.6.0-pre.1", "1.6.0"]);
}
