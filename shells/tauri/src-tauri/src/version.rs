//! The version this app reports in its outbound identifiers (Report Bug
//! payloads, the relay and report User-Agent, the live discovery file): the
//! release tag's version when the release workflow stamped one at compile
//! time (`HEW_RELEASE_VERSION`, the same stamp `hew-cli` and `hew-relay`
//! read), else the version derived from git by the build script
//! (`HEW_DERIVED_VERSION`), else this crate's own. An empty value counts as
//! unset.

pub const VERSION: &str = version_from(
    option_env!("HEW_RELEASE_VERSION"),
    option_env!("HEW_DERIVED_VERSION"),
    env!("CARGO_PKG_VERSION"),
);

/// This crate's own version, whatever the stamp says: what a check that
/// needs a semantic version falls back to when the stamp is not one.
#[cfg(hew_preview)]
pub const PACKAGE: &str = env!("CARGO_PKG_VERSION");

pub const fn version_from(
    release: Option<&'static str>,
    derived: Option<&'static str>,
    package: &'static str,
) -> &'static str {
    match release {
        Some(v) if !v.is_empty() => v,
        _ => match derived {
            Some(v) if !v.is_empty() => v,
            _ => package,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::version_from;

    #[test]
    fn the_stamp_wins_and_empty_or_missing_falls_back() {
        let derived = Some("1.6.0-dev.1.gaaaaaaaa");
        assert_eq!(
            version_from(Some("1.5.0-pre.x"), derived, "1.3.1"),
            "1.5.0-pre.x"
        );
        assert_eq!(version_from(Some(""), None, "1.3.1"), "1.3.1");
        assert_eq!(version_from(None, None, "1.3.1"), "1.3.1");
        assert_eq!(
            version_from(None, derived, "1.3.1"),
            "1.6.0-dev.1.gaaaaaaaa"
        );
        assert_eq!(
            version_from(Some(""), derived, "1.3.1"),
            "1.6.0-dev.1.gaaaaaaaa"
        );
        assert_eq!(version_from(None, Some(""), "1.3.1"), "1.3.1");
    }
}
