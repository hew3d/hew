//! `public_number`: the number a person sees for a release, which is the
//! year for 2013 and later and the release number below that. It is what
//! names the wire format of a saved version ("skp2023", "skp8").

use skp_import::{public_name, public_number, release_name};

#[test]
fn every_release_has_its_public_number() {
    use skpwright::Release as R;
    let expected = [
        (R::R3, 3),
        (R::R4, 4),
        (R::R5, 5),
        (R::R6, 6),
        (R::R7, 7),
        (R::R8, 8),
        (R::R2013, 2013),
        (R::R2014, 2014),
        (R::R2015, 2015),
        (R::R2016, 2016),
        (R::R2017, 2017),
        (R::R2018, 2018),
        (R::R2019, 2019),
        (R::R2020, 2020),
        (R::R2021, 2021),
        (R::R2022, 2022),
        (R::R2023, 2023),
        (R::R2024, 2024),
        (R::R2025, 2025),
        (R::R2026, 2026),
        (R::R2027, 2027),
    ];
    assert_eq!(expected.len(), 21);
    for (release, number) in expected {
        assert_eq!(public_number(release), number, "{release:?}");
    }
}

#[test]
fn it_covers_exactly_the_releases_skpwright_lists_and_agrees_with_the_names() {
    let all: Vec<_> = skpwright::Release::ALL
        .into_iter()
        .chain(skpwright::Release::ARCHIVE)
        .collect();
    assert_eq!(all.len(), 21);
    let mut numbers: Vec<u32> = all.iter().map(|&r| public_number(r)).collect();
    // Never a header number from 13 to 27, never one from 9 to 12.
    assert!(
        numbers
            .iter()
            .all(|n| (3..=8).contains(n) || (2013..=2027).contains(n))
    );
    for &r in &all {
        assert_eq!(release_name(r), format!("SketchUp {}", public_number(r)));
        assert_eq!(
            public_name(&format!("{{{}.0.0}}", r.number())),
            Some(release_name(r))
        );
    }
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 21, "no two releases share a number");
}
