//! Loader for the HarfBuzz oracle rows in `fixtures/shape/*.tsv`, written by
//! `tests/gen_shape_fixtures.py` (its header comment defines the columns).

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeRow {
    /// The piece's logical text.
    pub text: String,
    /// `sans`, `arabic`, `symbol` or `dingbats`.
    pub face: String,
    /// `regular` or `bold`.
    pub weight: String,
    /// `ltr` or `rtl`.
    pub direction: String,
    /// Glyph ids in visual order. Empty for `symbol` and `dingbats` rows.
    pub gids: Vec<u32>,
    /// X advances in font units (1000 per em), same order.
    pub advances: Vec<i32>,
    pub x_offsets: Vec<i32>,
    pub y_offsets: Vec<i32>,
    /// UTF-8 byte offsets into `text`, same order.
    pub clusters: Vec<u32>,
    /// The whole string the piece came from.
    pub source: String,
    /// The piece's index in visual order within `source`.
    pub piece: usize,
}

pub fn fixture_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("tests/fixtures/shape")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn nums<T: std::str::FromStr>(s: &str) -> Vec<T> {
    if s == "-" || s.is_empty() {
        return Vec::new();
    }
    s.split(',')
        .map(|n| n.parse().unwrap_or_else(|_| panic!("bad number {n:?}")))
        .collect()
}

/// Rows of `fixtures/shape/<name>.tsv` (name without extension).
pub fn load(name: &str) -> Vec<ShapeRow> {
    let path = fixture_dir().join(format!("{name}.tsv"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    text.lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            assert_eq!(c.len(), 11, "bad row {l:?}");
            ShapeRow {
                text: unescape(c[0]),
                face: c[1].into(),
                weight: c[2].into(),
                direction: c[3].into(),
                gids: nums(c[4]),
                advances: nums(c[5]),
                x_offsets: nums(c[6]),
                y_offsets: nums(c[7]),
                clusters: nums(c[8]),
                source: unescape(c[9]),
                piece: c[10].parse().unwrap(),
            }
        })
        .collect()
}

/// Every fixture file's name.
pub fn names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(fixture_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "tsv").then(|| p.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    v.sort();
    v
}

/// Per glyph of a row, in emitted order: whether it is its cluster's
/// carrier (decision 16): the first glyph of the cluster with a nonzero
/// advance, else its first glyph. Every other glyph is a mark, which
/// decision 14 draws as a path. Empty for built-in rows.
pub fn carrier_flags(row: &ShapeRow) -> Vec<bool> {
    carrier_flags_of(&row.clusters, &row.advances)
}

/// [`carrier_flags`] from cluster values and advances alone.
pub fn carrier_flags_of(clusters: &[u32], advances: &[i32]) -> Vec<bool> {
    (0..clusters.len())
        .map(|i| {
            let same: Vec<usize> = (0..clusters.len())
                .filter(|&j| clusters[j] == clusters[i])
                .collect();
            let carrier = same
                .iter()
                .copied()
                .find(|&j| advances[j] != 0)
                .unwrap_or(same[0]);
            i == carrier
        })
        .collect()
}
