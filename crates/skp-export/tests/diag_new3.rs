//! A tag that uses a custom line style (a thirteenth, beyond the twelve
//! stock ones) must not make the save fail. The reader returns the
//! style's index; the writer refuses any index over the stock count.

use kernel::Document;
use skp_export::{SkpSource, Target, WriteEnv, save};

/// The writer refuses an index the reader produced, so a file like this
/// cannot be built in code. The test is skipped where the corpus is absent.
#[test]
fn a_tag_with_a_custom_line_style_saves() {
    let Some(root) = std::env::var_os("HEW_SKP_CORPUS") else {
        eprintln!("HEW_SKP_CORPUS unset: skipped");
        return;
    };
    let path = std::path::Path::new(&root).join(
        "github/iamahsanmehmood__openskp/packages/cpp/tests/fixtures/sdk_saved_tag_line_styles_2025.skp",
    );
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("corpus file absent: skipped");
        return;
    };
    let out = skp_import::import(&bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.clone(), &doc, &provenance, &report);
    let env = WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    };
    for target in [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ] {
        let saved = save(&doc, target, env, Some(&src));
        assert!(
            saved.is_ok(),
            "{target:?}: a tag with a custom line style refuses the save: {:?}",
            saved.err()
        );
    }
}
