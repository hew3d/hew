//! The open report counts only the layer line styles a save back keeps: a
//! stock style (one of the twelve SketchUp lists) is kept; a custom style
//! is not, so a file whose only line styles are custom shows no line-style
//! item.
//!
//! The writer never emits a custom style, so these files are built from a
//! fixture's own bytes: a thirteenth style record is added to the file's
//! line-style list, and two layers are pointed at a stock and a custom one.

use skp_import::skpwright::{Document, Record};

/// The entity id of the appended style. The reader numbers the line-style
/// records in order, so this one is index 12: a custom style.
const CUSTOM: u64 = 0x7FFF_0001;

fn fixture(dir: &str, name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures")
        .join(dir)
        .join(name),
    )
    .unwrap()
}

/// The fixture with a custom style appended to its line-style list, and its
/// first two layers set to a custom or a stock style each.
fn with_layer_styles(first_custom: bool, second_custom: bool) -> Vec<u8> {
    let mut doc = Document::open(&fixture("2027", "f-layer-linestyle.skp")).unwrap();
    let mut top = doc.tree().unwrap();
    let stock = top
        .path(&[0x0208, 0x4074, 0x4075])
        .expect("the file lists its line styles")
        .children()
        .iter()
        .find(|r| r.tag == 0x4076)
        .and_then(|r| r.get(0x05DC)?.get(0x05DE)?.uint())
        .expect("a stock line style with an id");
    top.path_mut(&[0x0208, 0x4074, 0x4075])
        .expect("the file lists its line styles")
        .children_mut()
        .unwrap()
        .push(Record::kids(
            0x4076,
            vec![
                Record::kids(0x05DC, vec![Record::narrow(0x05DE, CUSTOM)]),
                Record::string(0x4077, "Custom"),
                Record::string(0x4078, ""),
                Record::f64(0x407A, 1.0),
                Record::f64(0x4079, 1.0),
                Record::u8(0x407C, 0),
            ],
        ));
    let id_of = |custom: bool| if custom { CUSTOM } else { stock };
    // The fixture's other layers carry stock styles too: clear every layer's
    // style first, so only the two layers set here are counted.
    let mut layers: Vec<&mut Record> = top
        .path_mut(&[0x01F8, 0x3A98, 0x3A99])
        .expect("the file lists its layers")
        .children_mut()
        .unwrap()
        .iter_mut()
        .filter(|r| r.tag == 0x3C8C)
        .collect();
    for layer in &mut layers {
        layer.remove(0x3C91);
    }
    assert!(layers.len() >= 2, "the fixture has two layers");
    layers[0].set(Record::narrow(0x3C91, id_of(first_custom)));
    layers[1].set(Record::narrow(0x3C91, id_of(second_custom)));
    doc.set_tree(&top);
    doc.write().unwrap()
}

/// The items of the open report's kept-but-not-shown line, empty when the
/// report has none.
fn kept_items(bytes: &[u8]) -> Vec<String> {
    let out = skp_import::import(bytes).unwrap();
    out.warnings
        .iter()
        .find(|w| w.starts_with("Kept but not shown or editable"))
        .map(|note| {
            note.trim_start_matches("Kept but not shown or editable: ")
                .split(", ")
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn only_the_stock_line_style_is_counted_as_kept() {
    // One layer on a stock style, one on the custom style.
    let items = kept_items(&with_layer_styles(false, true));
    assert!(
        items.iter().any(|i| i == "1 layer line style"),
        "the one stock style is kept and counted: {items:?}"
    );
    assert!(
        !items.iter().any(|i| i.starts_with("2 layer line style")),
        "the custom style is not counted: {items:?}"
    );
}

#[test]
fn a_file_whose_only_line_styles_are_custom_shows_no_line_style_item() {
    let items = kept_items(&with_layer_styles(true, true));
    assert!(
        !items.iter().any(|i| i.contains("layer line style")),
        "custom styles are not kept, so none is counted: {items:?}"
    );
}
