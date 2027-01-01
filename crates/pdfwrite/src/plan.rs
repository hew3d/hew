//! The text plan (docs/design/pdf-fonts.md decision 18): which embedded
//! faces a document needs, and which text items no font can draw.

use crate::fonts::{
    FaceCmaps, builtin_encodable, is_east_asian, is_ignorable, resolve_context_faces, script_face,
    string_needs_font,
};
use crate::{Face, Item, PdfSpec, Step, clean_text};

/// An embedded face in one weight that the document needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceNeed {
    pub face: Face,
    pub bold: bool,
}

/// A text item that has a character no font can draw. `page` and `item`
/// index `spec.pages` and that page's `items`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uncovered {
    pub page: usize,
    pub item: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextPlan {
    pub faces: Vec<FaceNeed>,
    pub uncovered: Vec<Uncovered>,
}

/// Plan the text of `spec` (decision 18). `builtin` items are skipped; the
/// others are read as `clean_text` leaves them, and an uncovered one is
/// reported with its original text. `faces` does not depend on
/// `spec.fonts`. `uncovered` is judged by built-in encodability when
/// `spec.fonts` is empty, and by `step_for` otherwise (each font's `cmap`
/// read once). Never panics: an unusable blob only makes characters
/// uncovered.
pub fn plan(spec: &PdfSpec, blobs: &[&[u8]]) -> TextPlan {
    // (page, item, cleaned text, original text, bold).
    let mut texts: Vec<(usize, usize, String, &str, bool)> = Vec::new();
    for (pi, page) in spec.pages.iter().enumerate() {
        for (ii, item) in page.items.iter().enumerate() {
            if let Item::Text {
                text,
                bold,
                builtin: false,
                ..
            } = item
            {
                texts.push((pi, ii, clean_text(text).into_owned(), text, *bold));
            }
        }
    }

    let mut faces: Vec<FaceNeed> = Vec::new();
    if texts.iter().any(|t| string_needs_font(&t.2)) {
        for (_, _, text, _, bold) in &texts {
            let bold = *bold;
            add(
                &mut faces,
                FaceNeed {
                    face: Face::Sans,
                    bold,
                },
            );
            for ch in text.chars() {
                let east_asian = is_east_asian(ch).then_some(Face::Japanese);
                for face in script_face(ch).into_iter().chain(east_asian) {
                    add(&mut faces, FaceNeed { face, bold });
                }
            }
        }
    }
    faces.sort_by_key(|n| (n.face, n.bold));

    let cmaps = FaceCmaps::new(&spec.fonts, blobs);
    let mut uncovered = Vec::new();
    for (page, item, text, original, _) in &texts {
        let (page, item) = (*page, *item);
        let bad = if spec.fonts.is_empty() {
            // Default-ignorable characters are neither encodable nor missing.
            text.chars()
                .any(|c| !builtin_encodable(c) && !is_ignorable(c))
        } else {
            let ctx = resolve_context_faces(text);
            text.chars()
                .zip(ctx)
                .any(|(c, f)| cmaps.step(c, f) == Step::Uncovered)
        };
        if bad {
            uncovered.push(Uncovered {
                page,
                item,
                text: original.to_string(),
            });
        }
    }
    TextPlan { faces, uncovered }
}

fn add(v: &mut Vec<FaceNeed>, n: FaceNeed) {
    if !v.contains(&n) {
        v.push(n);
    }
}
