//! System font enumeration + reading for the 3D Text font picker
//! (docs/design/3d-text-fonts.md). Desktop-only; the web build uses
//! `window.queryLocalFonts()` instead (`app/src/text/fontSources.ts`).
//!
//! Uses `fontdb` (MIT/Apache-2.0, pure Rust, no system font-library
//! linking) to enumerate installed font FACES rather than shelling out to
//! a native font panel: the design (docs/design/3d-text-fonts.md) chose
//! enumeration specifically because outline extraction needs bytes, and a
//! native panel would only hand back a descriptor that still needs
//! resolving to a file on each platform — enumeration already has the file.
//! `fontdb` is a dependency of the TAURI SHELL CRATE ONLY (`shells/tauri/
//! src-tauri/Cargo.toml`) — kernel crates stay free of new dependencies per
//! DEVELOPMENT.md rule 1, and this never touches them.
//!
//! ## Security: `read_font_file` takes a TOKEN, never a path
//!
//! This is the load-bearing property of this module, so it is repeated at
//! every place that could weaken it: `read_font_file` accepts an opaque
//! `token` string and NOTHING ELSE that could resolve to a filesystem
//! path. If it instead took a path — even one that "looked like" it came
//! from `list_system_fonts` — a compromised or malicious webview could
//! simply invoke `read_font_file` with any path on disk, and Tauri's
//! `#[tauri::command]` commands need no capability grant to be reachable
//! (see the `ApprovedPaths` doc comment on the pre-existing `read_file` in
//! `main.rs`, which this module's registry mirrors): that would make this
//! command an unscoped arbitrary-file-read primitive, in an app whose
//! entire purpose is opening user documents that may contain sensitive
//! content. The fix is the same shape `main.rs` already uses for
//! `read_file`/`write_file`: a server-side registry that is the ONLY way an
//! entry can ever exist, populated exclusively by `list_system_fonts` and
//! `find_pdf_japanese_fonts` from the shell's own walk of the filesystem
//! (never from anything the renderer sends), mapping an opaque token to the `(PathBuf, face_index)` pair the
//! renderer is never allowed to construct on its own. `read_font_file`
//! looks up the token and refuses anything not found — there is no branch
//! anywhere in this file that reads a caller-supplied path string. Do not
//! "simplify" this by accepting a path directly; that removes the entire
//! guarantee this module exists to provide. See
//! `read_font_file_refuses_a_path_smuggled_through_token` below, red-checked
//! against a stripped guard to confirm it actually catches the regression.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tauri::Manager;

use pdfwrite::sysfont::{
    check_japanese_face, extract_ttc_face, has_wght_axis, japanese_candidates, Candidate,
    FaceEntry, Os,
};

/// One selectable system font face, as sent to the webview. Deliberately
/// carries NO filesystem path — only `token` can ever be exchanged for
/// bytes (via `read_font_file`), and a token is meaningless outside this
/// process's own registry. `family`/`style` are for display; previews don't
/// need the raw bytes either (system fonts are already installed on the
/// machine, so the picker renders a row's own name with plain CSS
/// `font-family` — see the design doc's "Previews are free" note).
#[derive(Clone, serde::Serialize)]
pub struct SystemFontFace {
    pub token: String,
    pub family: String,
    /// Human-readable style label derived from weight + italic/oblique
    /// (e.g. "Regular", "Bold", "Bold Italic", "Light Oblique").
    pub style: String,
    pub weight: u16,
    pub italic: bool,
    pub monospace: bool,
}

/// The registry backing the security property above: `tokens` is the only
/// path from a token back to a real file, and it is populated exclusively
/// inside `enumerate_system_fonts` and `find_pdf_japanese_fonts_impl`.
/// `faces` memoizes the system scan — `fontdb` walks the font directories on
/// disk and is slow enough to notice if the picker re-ran it on every open
/// (docs/design/3d-text-fonts.md); it runs at most once per app session.
/// `cache` memoizes the picker's list made from it, and `japanese` the answer
/// of `find_pdf_japanese_fonts`.
#[derive(Default)]
pub struct SystemFontState {
    cache: Mutex<Option<Vec<SystemFontFace>>>,
    tokens: Mutex<HashMap<String, (PathBuf, u32)>>,
    faces: Mutex<Option<Arc<Vec<FaceRecord>>>>,
    japanese: Mutex<Option<Option<PdfJapaneseFonts>>>,
}

/// An installed face as the scan found it, kept inside the shell. It carries
/// every family name the face has, not only the one the picker shows.
struct FaceRecord {
    path: PathBuf,
    index: u32,
    families: Vec<String>,
    style: fontdb::Style,
    weight: u16,
    monospace: bool,
}

/// A coarse weight-name ladder matching CSS's named weight buckets — good
/// enough for a picker's style label; this app doesn't need finer-grained
/// numeric weight display.
fn weight_name(weight: u16) -> &'static str {
    match weight {
        0..=149 => "Thin",
        150..=249 => "Extra Light",
        250..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "SemiBold",
        650..=749 => "Bold",
        750..=849 => "Extra Bold",
        _ => "Black",
    }
}

/// Combines the weight name with an italic/oblique suffix, e.g. "Bold
/// Italic" — the `style` field of `SystemFontFace`.
fn style_label(style: fontdb::Style, weight: u16) -> String {
    let base = weight_name(weight);
    match style {
        fontdb::Style::Normal => base.to_string(),
        fontdb::Style::Italic => format!("{base} Italic"),
        fontdb::Style::Oblique => format!("{base} Oblique"),
    }
}

/// True for macOS's private/hidden UI-internal family names (a leading
/// `.`, e.g. `.Apple SD Gothic NeoI Regular`) — Font Book and every native
/// font picker hide these from the user too; they are implementation
/// details of the system UI, not fonts anyone would deliberately choose
/// for 3D Text.
fn is_hidden_family(name: &str) -> bool {
    name.starts_with('.')
}

/// The faces in `db` that have a file on disk. A face without one
/// (`fontdb::Source::Binary`, which the loaders used here never produce, but
/// the enum allows) is skipped — there would be nothing to read later.
fn face_records(db: &fontdb::Database) -> Vec<FaceRecord> {
    db.faces()
        .filter_map(|face| {
            let path = match &face.source {
                // `fontdb`'s default features (this crate never overrides them)
                // include `fs` + `memmap`, so `SharedFile` is always present in
                // this build — no `cfg` gate needed on OUR crate's own features,
                // which don't define a "memmap"/"fs" feature at all.
                fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => p.clone(),
                fontdb::Source::Binary(_) => return None,
            };
            Some(FaceRecord {
                path,
                index: face.index,
                families: face.families.iter().map(|(name, _)| name.clone()).collect(),
                style: face.style,
                weight: face.weight.0,
                monospace: face.monospaced,
            })
        })
        .collect()
}

/// Every installed face, scanned on the first call.
fn system_faces(state: &SystemFontState) -> Arc<Vec<FaceRecord>> {
    let mut faces = state.faces.lock().unwrap_or_else(|e| e.into_inner());
    faces.get_or_insert_with(scan_system_faces).clone()
}

fn scan_system_faces() -> Arc<Vec<FaceRecord>> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    Arc::new(face_records(&db))
}

/// Assigns each installed face a fresh opaque token, records
/// `token -> (path, face_index)` in `tokens` (see this module's top-of-file
/// security doc comment), and returns the display-facing list. Hidden
/// dot-prefixed families are skipped (see `is_hidden_family`).
fn enumerate_system_fonts(
    faces: &[FaceRecord],
    tokens: &mut HashMap<String, (PathBuf, u32)>,
) -> Vec<SystemFontFace> {
    let mut result = Vec::new();
    let mut counter: u64 = 0;
    for face in faces {
        let Some(family) = face.families.first() else {
            continue;
        };
        if is_hidden_family(family) {
            continue;
        }
        counter += 1;
        let token = format!("sysfont-{counter}");
        tokens.insert(token.clone(), (face.path.clone(), face.index));
        result.push(SystemFontFace {
            token,
            family: family.clone(),
            style: style_label(face.style, face.weight),
            weight: face.weight,
            italic: face.style != fontdb::Style::Normal,
            monospace: face.monospace,
        });
    }
    result
}

/// List every enumerable system font face (cached after the first call —
/// see [`SystemFontState`]'s doc comment).
#[tauri::command]
pub fn list_system_fonts(state: tauri::State<SystemFontState>) -> Vec<SystemFontFace> {
    let mut cache = state.cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(list) = cache.as_ref() {
        return list.clone();
    }
    let faces = system_faces(&state);
    let mut tokens = state.tokens.lock().unwrap_or_else(|e| e.into_inner());
    let list = enumerate_system_fonts(&faces, &mut tokens);
    *cache = Some(list.clone());
    list
}

/// The answer of `find_pdf_japanese_fonts`
/// (docs/design/japanese-pdf-font.md D13): font tokens `read_font_file`
/// takes. `bold` is `None` when the regular file serves both weights.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PdfJapaneseFonts {
    pub regular: String,
    pub bold: Option<String>,
}

/// A candidate that passed the native check.
struct Chosen<'a> {
    regular: &'a FaceRecord,
    bold: Option<&'a FaceRecord>,
}

/// The bytes of one face, split out of its collection if it is in one.
fn face_bytes(path: &Path, face_index: u32) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() >= 4 && &bytes[0..4] == b"ttcf" {
        extract_ttc_face(&bytes, face_index)
    } else {
        Ok(bytes)
    }
}

/// Reads one candidate and runs the native check on it (D10). A regular file
/// with a `wght` axis serves both weights (D11).
fn try_candidate<'a>(faces: &'a [FaceRecord], candidate: &Candidate) -> Result<Chosen<'a>, String> {
    let regular = &faces[candidate.regular];
    let regular_bytes = face_bytes(&regular.path, regular.index)?;
    let bold = candidate
        .bold
        .filter(|_| !has_wght_axis(&regular_bytes))
        .map(|id| &faces[id]);
    let bold_bytes = bold.map(|b| face_bytes(&b.path, b.index)).transpose()?;
    check_japanese_face(&regular_bytes, bold_bytes.as_deref())?;
    Ok(Chosen { regular, bold })
}

/// The first candidate that passes, in this system's order. The font
/// libraries may panic on a damaged font, which costs that candidate only.
fn pick_japanese(faces: &[FaceRecord]) -> Option<Chosen<'_>> {
    let os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
    let entries: Vec<FaceEntry> = faces
        .iter()
        .enumerate()
        .map(|(id, face)| FaceEntry {
            id,
            families: face.families.clone(),
            weight: face.weight,
            italic: face.style != fontdb::Style::Normal,
        })
        .collect();
    japanese_candidates(os, &entries)
        .iter()
        .find_map(|candidate| {
            std::panic::catch_unwind(|| try_candidate(faces, candidate))
                .ok()?
                .ok()
        })
}

/// The logic behind `find_pdf_japanese_fonts`. `font_dir` is what
/// `HEW_PDF_FONT_DIR` named (D16): scan only that directory. The first
/// answer, "none" included, is kept for the session.
fn find_pdf_japanese_fonts_impl(
    state: &SystemFontState,
    font_dir: Option<&Path>,
) -> Option<PdfJapaneseFonts> {
    // Held for the whole lookup, so that a second caller waits for the answer.
    let mut answer = state.japanese.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = answer.as_ref() {
        return found.clone();
    }
    let faces = std::panic::catch_unwind(|| match font_dir {
        Some(dir) => {
            let mut db = fontdb::Database::new();
            db.load_fonts_dir(dir);
            Arc::new(face_records(&db))
        }
        // The picker's scan if there is one. A scan made here is not kept:
        // a print must not decide what the picker lists later.
        None => {
            let cached = state
                .faces
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            cached.unwrap_or_else(scan_system_faces)
        }
    })
    .unwrap_or_default();
    let chosen = pick_japanese(&faces);
    match &chosen {
        Some(c) => eprintln!(
            "hew: find_pdf_japanese_fonts: using {}",
            c.regular.families.first().map_or("", String::as_str)
        ),
        None => eprintln!("hew: find_pdf_japanese_fonts: no usable Japanese font"),
    }
    let found = chosen.map(|c| {
        let mut tokens = state.tokens.lock().unwrap_or_else(|e| e.into_inner());
        let mut register = |token: &str, face: &FaceRecord| {
            tokens.insert(token.to_string(), (face.path.clone(), face.index));
            token.to_string()
        };
        PdfJapaneseFonts {
            regular: register("sysfont-pdf-regular", c.regular),
            bold: c.bold.map(|b| register("sysfont-pdf-bold", b)),
        }
    });
    *answer = Some(found.clone());
    found
}

/// Find an installed font to draw Japanese PDF text with
/// (docs/design/japanese-pdf-font.md D13). Async, and the work runs on a
/// blocking thread: a system font scan and the check are too slow for the
/// main thread.
#[tauri::command]
pub async fn find_pdf_japanese_fonts(
    app: tauri::AppHandle,
) -> Result<Option<PdfJapaneseFonts>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let font_dir = std::env::var_os("HEW_PDF_FONT_DIR").map(PathBuf::from);
        find_pdf_japanese_fonts_impl(&app.state::<SystemFontState>(), font_dir.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
}

/// The real logic behind the `read_font_file` command, factored out as a
/// plain function so a unit test can drive it directly against a real
/// `SystemFontState` without needing a live `tauri::AppHandle` (`tauri::State`
/// can only be constructed from one — see `main.rs`'s `resolved_window_title`
/// doc comment for the same "pure core, thin command wrapper" split, used
/// there for exactly this reason).
///
/// `token` is the ONLY input; there is no path parameter here and there
/// must never be one (see this module's top-of-file security doc comment).
/// An unrecognized token (never issued by this module's two listings, or issued in
/// a since-restarted process — tokens are never persisted across launches)
/// is refused BEFORE any filesystem access is attempted — the lookup
/// happens first, and a miss returns `Err` without ever calling
/// `std::fs::read`. A `.ttc` source is extracted to a standalone face via
/// [`pdfwrite::sysfont::extract_ttc_face`] first; a plain `.ttf`/`.otf` is returned as-is.
fn read_font_file_impl(state: &SystemFontState, token: &str) -> Result<Vec<u8>, String> {
    let (path, face_index) = {
        let tokens = state.tokens.lock().map_err(|e| e.to_string())?;
        tokens
            .get(token)
            .cloned()
            .ok_or_else(|| format!("read_font_file: unrecognized token {token:?}"))?
    };
    face_bytes(&path, face_index)
        .map_err(|e| format!("read_font_file failed for token {token:?}: {e}"))
}

/// Read the font bytes for `token` — the renderer's ONLY way to fetch font
/// bytes. See [`read_font_file_impl`] for the actual logic and this
/// module's top-of-file doc comment for why `token` (never a path) is the
/// only accepted input.
///
/// Returns a raw IPC response (like `main.rs`'s `read_file`) rather than a
/// `Vec<u8>`, for the same reason: a multi-megabyte CJK collection face
/// marshalled as a JSON number array would block the webview thread parsing
/// it.
#[tauri::command]
pub fn read_font_file(
    state: tauri::State<SystemFontState>,
    token: String,
) -> Result<tauri::ipc::Response, String> {
    read_font_file_impl(&state, &token).map(tauri::ipc::Response::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// THE security property this module exists to guarantee, exercised
    /// against the REAL `read_font_file_impl` (not just its backing
    /// HashMap): a token `list_system_fonts` never issued must be refused,
    /// and — the actual arbitrary-file-read risk — a caller cannot smuggle
    /// a filesystem path through the `token` parameter and have it resolve
    /// as if it had been enumerated. A real temp file stands in for an
    /// enumerated font; the registry is seeded with a token pointing at it
    /// (mirroring what `list_system_fonts` would have done), and only THAT
    /// exact token may read it.
    ///
    /// Red-checked: temporarily changing `read_font_file_impl` to treat its
    /// `token` argument as a path and read it directly (deleting the
    /// registry lookup) makes this test fail — the "a path smuggled through
    /// `token`" assertion below starts passing (the file it must never be
    /// able to read gets read), proving the test actually exercises the
    /// guard rather than passing vacuously. Restored immediately after
    /// confirming the failure; see the implementation report for the
    /// transcript.
    #[test]
    fn read_font_file_refuses_a_path_smuggled_through_token() {
        let dir = std::env::temp_dir().join(format!("hew-fonts-redcheck-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let enumerated_path = dir.join("enumerated.ttf");
        std::fs::write(&enumerated_path, b"pretend-font-bytes-for-the-real-token").unwrap();
        let not_enumerated_path = dir.join("never-enumerated-secret.txt");
        std::fs::write(
            &not_enumerated_path,
            b"this must never be readable via read_font_file",
        )
        .unwrap();

        let state = SystemFontState::default();
        {
            let mut tokens = state.tokens.lock().unwrap();
            // Mirrors exactly what `list_system_fonts` would have inserted
            // for one enumerated face — the ONLY legitimate entry.
            tokens.insert("sysfont-1".into(), (enumerated_path.clone(), 0));
        }

        // The real token round-trips to the real bytes.
        let ok =
            read_font_file_impl(&state, "sysfont-1").expect("the enumerated token must resolve");
        assert_eq!(ok, b"pretend-font-bytes-for-the-real-token");

        // A token nobody issued is refused outright.
        assert!(read_font_file_impl(&state, "sysfont-999").is_err());

        // THE attack this guard exists to stop: passing a real, readable
        // filesystem path (one that was never enumerated) AS the token.
        // If `read_font_file_impl` ever degenerated into reading its
        // argument as a path, this would succeed and return the secret
        // file's contents — it must instead be refused exactly like any
        // other unrecognized token.
        let smuggled = read_font_file_impl(&state, not_enumerated_path.to_str().unwrap());
        assert!(
            smuggled.is_err(),
            "a filesystem path passed as `token` must be refused, not read"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn weight_name_covers_the_full_ladder() {
        assert_eq!(weight_name(100), "Thin");
        assert_eq!(weight_name(400), "Regular");
        assert_eq!(weight_name(700), "Bold");
        assert_eq!(weight_name(900), "Black");
    }

    #[test]
    fn style_label_appends_italic_or_oblique() {
        assert_eq!(style_label(fontdb::Style::Normal, 400), "Regular");
        assert_eq!(style_label(fontdb::Style::Italic, 700), "Bold Italic");
        assert_eq!(style_label(fontdb::Style::Oblique, 300), "Light Oblique");
    }

    #[test]
    fn is_hidden_family_flags_only_dot_prefixed_names() {
        assert!(is_hidden_family(".Apple SD Gothic NeoI Regular"));
        assert!(!is_hidden_family("Apple SD Gothic Neo"));
        assert!(!is_hidden_family("Menlo"));
    }

    const JAPANESE_TTC: &[u8] =
        include_bytes!("../../../../crates/pdfwrite/tests/fixtures/japanese/noto-sans-jp-cff.ttc");

    /// A scratch font directory holding `files`, removed on drop.
    struct FontDir(PathBuf);

    impl FontDir {
        fn new(tag: &str, files: &[(&str, &[u8])]) -> Self {
            let dir =
                std::env::temp_dir().join(format!("hew-pdf-fonts-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, bytes) in files {
                std::fs::write(dir.join(name), bytes).unwrap();
            }
            FontDir(dir)
        }
    }

    impl Drop for FontDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Face 0 of the fixture collection as a font of its own: a candidate
    /// family with one weight.
    fn japanese_face_zero() -> Vec<u8> {
        let d = JAPANESE_TTC;
        let u32at = |o: usize| read_u32(d, o).unwrap() as usize;
        let dir = u32at(12);
        let n = read_u16(d, dir + 4).unwrap() as usize;
        let mut out = d[dir..dir + 12].to_vec();
        let mut tables = Vec::new();
        let mut at = 12 + n * 16;
        for i in 0..n {
            let r = dir + 12 + i * 16;
            let (off, len) = (u32at(r + 8), u32at(r + 12));
            out.extend_from_slice(&d[r..r + 8]);
            out.extend_from_slice(&(at as u32).to_be_bytes());
            out.extend_from_slice(&(len as u32).to_be_bytes());
            tables.extend_from_slice(&d[off..off + len]);
            tables.resize(tables.len().next_multiple_of(4), 0);
            at = 12 + n * 16 + tables.len();
        }
        out.extend(tables);
        out
    }

    #[test]
    fn japanese_fonts_of_a_collection_are_two_readable_tokens() {
        let dir = FontDir::new("ttc", &[("japanese.ttc", JAPANESE_TTC)]);
        let state = SystemFontState::default();
        let found = find_pdf_japanese_fonts_impl(&state, Some(&dir.0))
            .expect("the fixture is a candidate on every OS");
        let regular = read_font_file_impl(&state, &found.regular).unwrap();
        let bold =
            read_font_file_impl(&state, found.bold.as_deref().expect("a bold face")).unwrap();
        assert_eq!(&regular[..4], b"OTTO", "split out of the collection");
        assert_eq!(&bold[..4], b"OTTO");
        assert_ne!(regular, bold);
    }

    #[test]
    fn japanese_bold_is_null_when_one_file_serves_both_weights() {
        let face = japanese_face_zero();
        let dir = FontDir::new("one", &[("japanese.otf", &face)]);
        let state = SystemFontState::default();
        let found = find_pdf_japanese_fonts_impl(&state, Some(&dir.0)).expect("a candidate");
        assert_eq!(found.bold, None);
        assert_eq!(read_font_file_impl(&state, &found.regular).unwrap(), face);
    }

    #[test]
    fn japanese_fonts_are_null_for_an_empty_directory() {
        let dir = FontDir::new("empty", &[]);
        let state = SystemFontState::default();
        assert_eq!(find_pdf_japanese_fonts_impl(&state, Some(&dir.0)), None);
    }

    #[test]
    fn japanese_fonts_are_cached_for_the_session() {
        let found_dir = FontDir::new("cached", &[("japanese.ttc", JAPANESE_TTC)]);
        let state = SystemFontState::default();
        let first = find_pdf_japanese_fonts_impl(&state, Some(&found_dir.0));
        assert!(first.is_some());
        std::fs::remove_file(found_dir.0.join("japanese.ttc")).unwrap();
        assert_eq!(
            find_pdf_japanese_fonts_impl(&state, Some(&found_dir.0)),
            first
        );

        // A completed "none" is kept too.
        let none_dir = FontDir::new("cached-none", &[]);
        let state = SystemFontState::default();
        assert_eq!(
            find_pdf_japanese_fonts_impl(&state, Some(&none_dir.0)),
            None
        );
        std::fs::write(none_dir.0.join("japanese.ttc"), JAPANESE_TTC).unwrap();
        assert_eq!(
            find_pdf_japanese_fonts_impl(&state, Some(&none_dir.0)),
            None
        );
    }

    /// The 3D Text picker's list is not touched by the PDF lookup, and its
    /// rows keep their fields.
    #[test]
    fn japanese_lookup_leaves_the_system_font_list_unchanged() {
        let dir = FontDir::new("list", &[("japanese.ttc", JAPANESE_TTC)]);
        let state = SystemFontState::default();
        let row = SystemFontFace {
            token: "sysfont-1".into(),
            family: "Picker Row".into(),
            style: "Regular".into(),
            weight: 400,
            italic: false,
            monospace: false,
        };
        let before = serde_json::to_value(vec![row.clone()]).unwrap();
        *state.cache.lock().unwrap() = Some(vec![row]);
        assert!(find_pdf_japanese_fonts_impl(&state, Some(&dir.0)).is_some());
        let after = state.cache.lock().unwrap().clone().expect("still cached");
        assert_eq!(serde_json::to_value(after).unwrap(), before);
        assert_eq!(
            before[0].as_object().unwrap().keys().collect::<Vec<_>>(),
            ["family", "italic", "monospace", "style", "token", "weight"]
        );
    }

    /// A PDF print must not decide what the 3D Text picker lists for the rest
    /// of the session: with no list scanned yet, the lookup scans for itself.
    #[test]
    fn japanese_lookup_does_not_fill_an_empty_face_list() {
        let state = SystemFontState::default();
        // The system's own fonts, as with no `HEW_PDF_FONT_DIR`.
        let _ = find_pdf_japanese_fonts_impl(&state, None);
        assert!(state.faces.lock().unwrap().is_none());
    }
}
