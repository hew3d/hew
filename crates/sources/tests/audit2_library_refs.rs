//! Addresses as a browser's address bar copies them.
use sources::parse_source_ref;

// Finding A-15: a copied folder address is percent-encoded; it must be
// accepted like the same folder typed in the short form.
#[test]
fn a_percent_encoded_folder_address_is_accepted_like_the_typed_form() {
    for (pasted, typed) in [
        (
            "https://github.com/o/r/tree/main/My%20Parts",
            "github:o/r//My Parts@main",
        ),
        (
            "https://github.com/o/r/tree/main/M%C3%B6bel",
            "github:o/r//Möbel@main",
        ),
    ] {
        let want = parse_source_ref(typed).expect("the typed form is accepted");
        let got = parse_source_ref(pasted).unwrap_or_else(|e| panic!("{pasted:?} refused: {e:?}"));
        assert_eq!(got[0].canonical, want[0].canonical, "{pasted:?}");
    }
}
