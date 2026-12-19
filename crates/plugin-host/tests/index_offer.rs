//! `offer`, `blocks_for`, `stage_target`, `verify_package` and
//! `verify_entry` (INDEX-PLAN I4, I5, I28 to I31). Written before the
//! implementation.

#![cfg(hew_preview)]

mod common;
#[path = "common/index_list.rs"]
mod index_list;

use index_list::*;
use plugin_host::index::{
    InstalledState, NeededPlugin, Offer, OfferKind, PluginList, SourceKind, StageError,
    VerifyError, blocks_for, offer, stage_target, verify_entry, verify_package,
};
use plugin_host::semver::{Version, VersionReq};
use plugin_host::{hew_range_ok, package_sha256, read_package_zip};
use proptest::prelude::*;
use serde_json::{Value, json};

/// The offer for [`A`].
fn off(list: &PluginList, installed: &[InstalledState]) -> Option<Offer> {
    offer(list, A, &running(), installed)
}

fn the(list: &PluginList, installed: &[InstalledState]) -> Offer {
    off(list, installed).expect("a row")
}

fn bare(kind: OfferKind) -> Offer {
    Offer {
        kind,
        version: None,
        needs_hew: None,
        needs_plugins: Vec::new(),
        newer: None,
        reason: None,
        link: None,
    }
}

fn naming(kind: OfferKind, version: &str) -> Offer {
    Offer {
        version: Some(version.into()),
        ..bare(kind)
    }
}

fn id_block() -> Offer {
    Offer {
        reason: Some("Bad.".into()),
        link: Some("https://example.com/why".into()),
        ..bare(OfferKind::Blocked)
    }
}

fn needed(range: &str) -> Vec<NeededPlugin> {
    vec![NeededPlugin {
        id: B.into(),
        name: format!("Name of {B}"),
        range: range.into(),
    }]
}

fn one(versions: Vec<Value>) -> PluginList {
    list(vec![plugin(A, versions)], vec![])
}

/// Alpha 1.1.0 requiring beta `>=2.0.0`, and beta itself.
fn with_requirement() -> PluginList {
    list(
        vec![
            plugin(A, vec![requires("1.1.0", B, ">=2.0.0")]),
            plugin(B, vec![ver("2.0.0")]),
        ],
        vec![],
    )
}

// ---- step 1: a developer folder -------------------------------------------

#[test]
fn step_1_a_developer_folder_has_a_row_that_offers_nothing() {
    let dir = InstalledState {
        source: SourceKind::Dir,
        ..inst(A, "1.0.0")
    };
    assert_eq!(
        off(&one(vec![ver("2.0.0")]), std::slice::from_ref(&dir)),
        Some(bare(OfferKind::Folder))
    );
    let blocked = list(vec![plugin(A, vec![ver("2.0.0")])], vec![block_id(A)]);
    assert_eq!(
        off(&blocked, std::slice::from_ref(&dir)),
        Some(bare(OfferKind::Folder))
    );
    // An id the list does not hold has no row at all.
    assert_eq!(off(&list(vec![], vec![]), &[dir]), None);
}

// ---- step 2: unreadable ---------------------------------------------------

#[test]
fn step_2_an_unreadable_folder_comes_before_a_block() {
    let l = list(vec![plugin(A, vec![ver("2.0.0")])], vec![block_id(A)]);
    assert_eq!(the(&l, &[unreadable(A)]), bare(OfferKind::Unreadable));
    assert_eq!(
        the(&list(vec![], vec![]), &[unreadable(A)]),
        bare(OfferKind::Unreadable)
    );
}

// ---- step 3: the whole id is blocked --------------------------------------

#[test]
fn step_3_a_block_of_the_id_blocks_installed_or_not() {
    let l = list(vec![plugin(A, vec![ver("2.0.0")])], vec![block_id(A)]);
    assert_eq!(the(&l, &[]), id_block());
    assert_eq!(the(&l, &[inst(A, "1.0.0")]), id_block());
    let absent = list(vec![], vec![block_id(A)]);
    assert_eq!(the(&absent, &[inst(A, "1.0.0")]), id_block());
}

// ---- step 4: candidates and the best --------------------------------------

#[test]
fn step_4_best_is_the_highest_ok_unblocked_runnable_version() {
    let l = list(
        vec![plugin(
            A,
            vec![
                status("6.0.0", "held"),
                status("5.0.0", "gone"),
                ver("4.0.0"),
                hew("3.0.0", ">=9"),
                api("2.0.0", 2),
                ver("1.9.0"),
                ver("1.10.0"),
            ],
        )],
        vec![block_version(A, "4.0.0")],
    );
    assert_eq!(the(&l, &[]), naming(OfferKind::Install, "1.10.0"));
}

#[test]
fn step_4_a_preview_of_a_release_runs_what_the_release_runs() {
    let l = one(vec![hew("1.0.0", ">=1.6.0")]);
    let got = offer(&l, A, &v("1.6.0-pre.2"), &[]).expect("a row");
    assert_eq!(got, naming(OfferKind::Install, "1.0.0"));
}

// ---- step 5: the installed version is blocked ------------------------------

#[test]
fn step_5_replace_names_the_best_even_when_it_is_lower() {
    let l = list(
        vec![plugin(A, vec![ver("2.0.0"), ver("1.0.0")])],
        vec![block_version(A, "2.0.0")],
    );
    let want = Offer {
        reason: Some("Broken.".into()),
        ..naming(OfferKind::Replace, "1.0.0")
    };
    assert_eq!(the(&l, &[inst(A, "2.0.0")]), want);
}

#[test]
fn step_5_blocked_when_nothing_can_replace_it() {
    let want = Offer {
        reason: Some("Broken.".into()),
        ..bare(OfferKind::Blocked)
    };
    let block = || vec![block_version(A, "1.0.0")];
    let installed = [inst(A, "1.0.0")];

    let unrunnable = list(
        vec![plugin(A, vec![hew("2.0.0", ">=9"), ver("1.0.0")])],
        block(),
    );
    assert_eq!(the(&unrunnable, &installed), want);

    let unmet = list(vec![plugin(A, vec![requires("2.0.0", B, ">=1")])], block());
    assert_eq!(the(&unmet, &installed), want);

    // Step 5 is ahead of step 6.
    let gone_from_list = list(vec![delisted(A, vec![ver("2.0.0")])], block());
    assert_eq!(the(&gone_from_list, &installed), want);
    assert_eq!(the(&list(vec![], block()), &installed), want);
}

// ---- step 6: not on the list ----------------------------------------------

#[test]
fn step_6_installed_and_not_on_the_list_is_unlisted() {
    let installed = [inst(A, "1.0.0")];
    assert_eq!(
        the(&list(vec![], vec![]), &installed),
        bare(OfferKind::Unlisted)
    );
    let l = list(vec![delisted(A, vec![ver("2.0.0")])], vec![]);
    assert_eq!(the(&l, &installed), bare(OfferKind::Unlisted));
}

// ---- step 7: an update ----------------------------------------------------

#[test]
fn step_7_a_higher_best_is_an_update_for_a_file_install_too() {
    let l = one(vec![ver("1.1.0"), ver("1.0.0")]);
    let file = InstalledState {
        source: SourceKind::File,
        ..inst(A, "1.0.0")
    };
    for installed in [inst(A, "1.0.0"), file] {
        let got = the(&l, &[installed]);
        assert_eq!(
            (got.kind, got.version.as_deref()),
            (OfferKind::Update, Some("1.1.0"))
        );
    }
}

#[test]
fn step_7_an_update_with_an_unmet_requirement_needs_the_plugin() {
    let l = with_requirement();
    let want = Offer {
        needs_plugins: needed(">=2.0.0"),
        ..naming(OfferKind::NeedsPlugin, "1.1.0")
    };
    assert_eq!(the(&l, &[inst(A, "1.0.0"), inst(B, "1.0.0")]), want);
    assert_eq!(
        the(&l, &[inst(A, "1.0.0"), inst(B, "2.0.0")]),
        naming(OfferKind::Update, "1.1.0")
    );
}

// ---- step 8: current ------------------------------------------------------

#[test]
fn step_8_current_names_a_newer_version_this_hew_cannot_run() {
    let l = one(vec![api("1.3.0", 2), hew("1.2.0", ">=9"), ver("1.0.0")]);
    let want = Offer {
        newer: Some("1.3.0".into()),
        ..bare(OfferKind::Current)
    };
    assert_eq!(the(&l, &[inst(A, "1.0.0")]), want);
}

#[test]
fn step_8_current_ignores_held_gone_blocked_and_lower_versions() {
    let l = list(
        vec![plugin(
            A,
            vec![
                with(status("4.0.0", "held"), "api", json!(2)),
                with(status("3.0.0", "gone"), "api", json!(2)),
                hew("2.0.0", ">=9"),
                ver("1.0.0"),
                ver("0.9.0"),
            ],
        )],
        vec![block_version(A, "2.0.0")],
    );
    assert_eq!(the(&l, &[inst(A, "1.0.0")]), bare(OfferKind::Current));
    // An installed version the list no longer holds is compared by number.
    assert_eq!(the(&l, &[inst(A, "1.5.0")]), bare(OfferKind::Current));
}

// ---- step 9: install ------------------------------------------------------

#[test]
fn step_9_not_installed_is_install() {
    let l = one(vec![ver("1.0.0")]);
    assert_eq!(the(&l, &[]), naming(OfferKind::Install, "1.0.0"));
}

#[test]
fn step_9_a_requirement_is_met_only_by_a_good_installed_version() {
    let l = with_requirement();
    let want = Offer {
        needs_plugins: needed(">=2.0.0"),
        ..naming(OfferKind::NeedsPlugin, "1.1.0")
    };
    let blocked = InstalledState {
        blocked: true,
        ..inst(B, "2.0.0")
    };
    for installed in [
        vec![],
        vec![inst(B, "1.0.0")],
        vec![blocked],
        vec![unreadable(B)],
    ] {
        assert_eq!(the(&l, &installed), want, "{installed:?}");
    }
    assert_eq!(
        the(&l, &[inst(B, "2.1.0")]),
        naming(OfferKind::Install, "1.1.0")
    );
}

#[test]
fn step_9_a_requirement_the_list_does_not_name_is_shown_by_id() {
    let l = one(vec![requires("1.0.0", "com.example.other", ">=1")]);
    let got = the(&l, &[]);
    assert_eq!(got.kind, OfferKind::NeedsPlugin);
    assert_eq!(got.needs_plugins.len(), 1);
    assert_eq!(got.needs_plugins[0].name, "com.example.other");
}

// ---- step 10: needs a newer Hew -------------------------------------------

#[test]
fn step_10_needs_hew_takes_the_range_of_the_highest_candidate() {
    let l = one(vec![hew("2.0.0", ">=9"), hew("1.0.0", ">=8")]);
    let want = Offer {
        needs_hew: Some(">=9".into()),
        ..bare(OfferKind::NeedsHew)
    };
    assert_eq!(the(&l, &[]), want);
}

#[test]
fn step_10_needs_hew_has_no_range_when_only_api_is_wrong() {
    let plain = one(vec![api("1.0.0", 2)]);
    assert_eq!(the(&plain, &[]), bare(OfferKind::NeedsHew));
    let ranged = one(vec![with(api("1.0.0", 2), "hewRange", json!(">=1.0"))]);
    assert_eq!(the(&ranged, &[]), bare(OfferKind::NeedsHew));
}

// ---- step 11: only blocked versions ---------------------------------------

#[test]
fn step_11_no_candidates_and_a_blocked_version_is_blocked() {
    let l = list(
        vec![plugin(A, vec![ver("1.0.0")])],
        vec![block_version(A, "1.0.0")],
    );
    let want = Offer {
        reason: Some("Broken.".into()),
        ..bare(OfferKind::Blocked)
    };
    assert_eq!(the(&l, &[]), want);
}

// ---- step 12: no row ------------------------------------------------------

#[test]
fn step_12_otherwise_no_row() {
    assert_eq!(off(&list(vec![], vec![]), &[]), None);
    assert_eq!(off(&one(vec![status("1.0.0", "held")]), &[]), None);
    assert_eq!(off(&one(vec![status("1.0.0", "gone")]), &[]), None);
    assert_eq!(off(&one(vec![]), &[]), None);
    let l = list(vec![delisted(A, vec![ver("1.0.0")])], vec![]);
    assert_eq!(off(&l, &[]), None);
}

// ---- blocks_for (I29) -----------------------------------------------------

#[test]
fn blocks_for_matches_the_id_or_the_version() {
    let l = list(
        vec![],
        vec![
            block_version(A, "1.0.0"),
            block_id(B),
            block_version(B, "1.0.0"),
        ],
    );
    let reason = |id, version: Option<&str>| {
        blocks_for(&l, id, version.map(v).as_ref()).map(|b| b.reason.clone())
    };
    assert_eq!(reason(A, Some("1.0.0")).as_deref(), Some("Broken."));
    assert_eq!(reason(A, Some("1.0.1")), None);
    assert_eq!(reason(A, None), None);
    // The block of the whole id wins over a block of one version.
    assert_eq!(reason(B, Some("1.0.0")).as_deref(), Some("Bad."));
    assert_eq!(reason(B, Some("7.0.0")).as_deref(), Some("Bad."));
    assert_eq!(reason(B, None).as_deref(), Some("Bad."));
    assert_eq!(reason("com.example.other", Some("1.0.0")), None);
}

// ---- stage_target (I31) ---------------------------------------------------

fn target(
    list: &PluginList,
    requested: &str,
    installed: &[InstalledState],
) -> Result<String, StageError> {
    stage_target(list, A, requested, &running(), installed).map(|(p, x)| {
        assert_eq!(p.id, A);
        x.version.clone()
    })
}

#[test]
fn a_stage_request_takes_the_offers_version() {
    let l = one(vec![ver("1.1.0"), ver("1.0.0")]);
    assert_eq!(target(&l, "1.1.0", &[]), Ok("1.1.0".into()));
    // A stale row asked for another version.
    assert_eq!(target(&l, "1.0.0", &[]), Ok("1.1.0".into()));
    assert_eq!(target(&l, "9.0.0", &[]), Ok("1.1.0".into()));
    assert_eq!(target(&l, "1.1.0", &[inst(A, "1.0.0")]), Ok("1.1.0".into()));
    let replace = list(
        vec![plugin(A, vec![ver("2.0.0"), ver("1.0.0")])],
        vec![block_version(A, "2.0.0")],
    );
    assert_eq!(
        target(&replace, "2.0.0", &[inst(A, "2.0.0")]),
        Ok("1.0.0".into())
    );
}

#[test]
fn a_stage_request_for_a_blocked_id_is_install_blocked() {
    let whole = list(vec![plugin(A, vec![ver("1.0.0")])], vec![block_id(A)]);
    assert_eq!(
        target(&whole, "1.0.0", &[]),
        Err(StageError::Blocked("Bad.".into()))
    );
    let only_version = list(
        vec![plugin(A, vec![ver("1.0.0")])],
        vec![block_version(A, "1.0.0")],
    );
    for installed in [vec![], vec![inst(A, "1.0.0")]] {
        assert_eq!(
            target(&only_version, "1.0.0", &installed),
            Err(StageError::Blocked("Broken.".into()))
        );
    }
}

#[test]
fn a_stage_request_with_nothing_to_install_is_not_on_the_list() {
    let l = one(vec![ver("1.0.0")]);
    let not = Err(StageError::NotOnList);
    assert_eq!(target(&list(vec![], vec![]), "1.0.0", &[]), not);
    assert_eq!(target(&l, "1.0.0", &[inst(A, "1.0.0")]), not);
    assert_eq!(target(&l, "1.0.0", &[unreadable(A)]), not);
    assert_eq!(target(&one(vec![hew("1.0.0", ">=9")]), "1.0.0", &[]), not);
    assert_eq!(target(&with_requirement(), "1.1.0", &[]), not);
}

#[test]
fn stage_errors_have_their_refusal_names() {
    assert_eq!(StageError::Blocked(String::new()).name(), "install_blocked");
    assert_eq!(StageError::NotOnList.name(), "install_not_on_list");
    assert_eq!(VerifyError::HashMismatch.name(), "install_hash_mismatch");
    assert_eq!(VerifyError::EntryMismatch.name(), "install_entry_mismatch");
}

// ---- verify (I4) ----------------------------------------------------------

#[test]
fn verify_package_wants_the_records_size_and_hash() {
    let bytes = common::package_with(&[]);
    let mut record = one(vec![ver("1.0.0")]).plugins[0].versions[0].clone();
    record.sha256 = package_sha256(&bytes);
    record.bytes = bytes.len() as u64;
    assert_eq!(verify_package(&bytes, &record), Ok(()));

    let mismatch = Err(VerifyError::HashMismatch);
    let mut other = bytes.clone();
    *other.last_mut().unwrap() ^= 1;
    assert_eq!(verify_package(&other, &record), mismatch);
    assert_eq!(verify_package(&bytes[1..], &record), mismatch);
    // The right hash with the wrong size is refused too.
    for size in [record.bytes - 1, record.bytes + 1] {
        let mut wrong = record.clone();
        wrong.bytes = size;
        assert_eq!(verify_package(&bytes, &wrong), mismatch);
    }
}

#[test]
fn verify_entry_wants_the_manifests_id_and_version_to_match() {
    let package = read_package_zip(&common::package_with(&[])).expect("a package");
    let record = |version| one(vec![ver(version)]).plugins[0].versions[0].clone();
    let id = "com.example.fixture";
    assert_eq!(verify_entry(&package, id, &record("1.0.0")), Ok(()));
    let mismatch = Err(VerifyError::EntryMismatch);
    assert_eq!(verify_entry(&package, id, &record("1.0.1")), mismatch);
    assert_eq!(verify_entry(&package, A, &record("1.0.0")), mismatch);
}

// ---- properties -----------------------------------------------------------

const VERSIONS: [&str; 5] = ["0.9.0", "1.0.0", "1.1.0", "2.0.0", "10.0.0"];

fn any_version() -> impl Strategy<Value = &'static str> {
    prop::sample::select(&VERSIONS[..])
}

fn any_versions(other: &'static str) -> impl Strategy<Value = Vec<Value>> {
    let one = (
        prop::sample::select(vec!["ok", "ok", "held", "gone"]),
        prop::sample::select(vec![None, Some(">=1.0"), Some(">=9")]),
        prop::sample::select(vec![1u64, 1, 2]),
        prop::option::weighted(0.3, prop::sample::select(vec![">=1.0.0", ">=2.0.0"])),
    );
    prop::collection::btree_map(any_version(), one, 0..5).prop_map(move |m| {
        m.into_iter()
            .map(|(version, (st, range, a, req))| {
                let mut e = with(status(version, st), "api", json!(a));
                if let Some(range) = range {
                    e["hewRange"] = json!(range);
                }
                if let Some(req) = req {
                    e["requires"] = json!([{ "id": other, "range": req }]);
                }
                e
            })
            .collect()
    })
}

fn any_list() -> impl Strategy<Value = PluginList> {
    let block = (
        prop::sample::select(vec![A, B]),
        prop::option::weighted(0.85, any_version()),
    )
        .prop_map(|(id, version)| match version {
            Some(x) => block_version(id, x),
            None => block_id(id),
        });
    (
        any_versions(B),
        any_versions(A),
        prop::bool::weighted(0.8),
        prop::collection::vec(block, 0..4),
    )
        .prop_map(|(a, b, listed, blocked)| {
            let mut pa = plugin(A, a);
            pa["listed"] = json!(listed);
            list(vec![pa, plugin(B, b)], blocked)
        })
}

fn any_installed() -> impl Strategy<Value = Vec<InstalledState>> {
    let one = |id: &'static str| {
        prop::option::of((
            any_version(),
            prop::sample::select(vec![SourceKind::File, SourceKind::Index, SourceKind::Dir]),
            prop::bool::weighted(0.2),
            prop::bool::weighted(0.1),
        ))
        .prop_map(move |o| {
            o.map(|(version, source, blocked, broken)| {
                if broken {
                    unreadable(id)
                } else {
                    InstalledState {
                        source,
                        blocked,
                        ..inst(id, version)
                    }
                }
            })
        })
    };
    (one(A), one(B)).prop_map(|(a, b)| a.into_iter().chain(b).collect())
}

/// The rules every named version obeys, checked without the code under test.
fn check_named(list: &PluginList, version: &str) -> Result<(), TestCaseError> {
    let p = list.plugins.iter().find(|p| p.id == A).expect("alpha");
    prop_assert!(p.listed);
    let x = p
        .versions
        .iter()
        .find(|x| x.version == version)
        .expect("a listed version");
    prop_assert_eq!(x.status, plugin_host::index::Status::Ok);
    prop_assert!(
        !list
            .blocked
            .iter()
            .any(|b| b.id == A && b.version.as_deref().is_none_or(|bv| bv == version))
    );
    prop_assert_eq!(x.api, 1);
    let range = x
        .hew_range
        .as_deref()
        .map(|r| VersionReq::parse(r).unwrap());
    prop_assert!(range.is_none_or(|r| hew_range_ok(&r, &running())));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2048, ..ProptestConfig::default() })]

    #[test]
    fn an_offer_never_names_a_version_it_must_not(
        l in any_list(), installed in any_installed()
    ) {
        let Some(got) = off(&l, &installed) else { return Ok(()) };
        let names_one = matches!(
            got.kind,
            OfferKind::Install | OfferKind::Update | OfferKind::Replace | OfferKind::NeedsPlugin
        );
        prop_assert_eq!(got.version.is_some(), names_one, "{:?}", got);
        if let Some(version) = &got.version {
            check_named(&l, version)?;
            let have = installed.iter().find(|i| i.id == A).and_then(|i| i.version.clone());
            if let Some(have) = have && got.kind != OfferKind::Replace {
                prop_assert!(Version::parse(version).unwrap() > have, "{:?}", got);
            }
        }
    }

    #[test]
    fn a_staged_version_obeys_the_same_rules(
        l in any_list(), installed in any_installed(), requested in any_version()
    ) {
        if let Ok((_, x)) = stage_target(&l, A, requested, &running(), &installed) {
            check_named(&l, &x.version)?;
            let offered = off(&l, &installed).expect("a row");
            prop_assert!(matches!(
                offered.kind,
                OfferKind::Install | OfferKind::Update | OfferKind::Replace
            ));
            prop_assert_eq!(offered.version.as_deref(), Some(x.version.as_str()));
        }
    }
}
