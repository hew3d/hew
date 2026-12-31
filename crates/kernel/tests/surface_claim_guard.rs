//! Source guard: a surface claim is compared with `SurfaceRef::same_claim`,
//! never with `==` or `!=`.
//!
//! A `SurfaceRef` derives `PartialEq`, so `a.surface == b.surface` compiles
//! and compares the claim field by field. Two faces on the same wall with
//! claims that differ only bit for bit then count as different, and a merge
//! or a retrace refuses to join them. `same_claim` is the rule that says
//! when two claims are the same wall; this guard keeps the field comparison
//! from coming back at the next call site.
//!
//! The scan is textual on purpose. It reads every `.rs` file under
//! `crates/kernel/src` with `std::fs`, drops comments and literals, collapses
//! whitespace, skips `#[cfg(test)]` items, and looks at the operands of each
//! `==` and `!=`. It flags an operand that ends in `.surface`, or in an
//! identifier that is `surface` or ends in `_surface`, with or without a
//! `Some(...)` wrapper or a postfix `?` (so `obj.faces.get(f)?.surface` and
//! `a.surface?` are flagged). It keeps the original line number of each
//! operator.
//! There is no parser and no new dependency.
//!
//! Blind spots. The guard does not catch these; review has to:
//! - whole-`FaceAttrs` equality (`a.attrs == b.attrs`), which compares the
//!   claim inside another struct without naming `surface`;
//! - `contains`, `position`, `dedup` and other slice searches over claims;
//! - a claim held in a local or field whose name does not end in `surface`;
//! - comparisons inside macros such as `assert_eq!` in non-test code;
//! - method-call suffixes on an operand, such as `a.surface.clone() == b`
//!   or `.as_ref()` on both sides: an operand that ends in a call is read
//!   as a call, not as a claim.
//!
//! The allowlist starts empty. An entry is a (path, comparison text) pair,
//! and adding one is a decision for review, not a way to get green.

use std::fs;
use std::path::{Path, PathBuf};

/// (path relative to `src/`, comparison text as the failure report prints
/// it). Starts empty.
const ALLOWLIST: &[(&str, &str)] = &[];

/// One flagged comparison: the original line of its operator and the
/// whitespace-collapsed text around it.
#[derive(Debug, PartialEq)]
struct Hit {
    line: usize,
    text: String,
}

/// A char of the scan, tagged with the 1-based line it came from.
type Tagged = Vec<(char, usize)>;

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Stage 1: drop comments and blank out the contents of string and char
/// literals, keeping the tokens' boundaries. Lifetimes (`'a`) are kept.
fn strip(src: &str) -> Tagged {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let at = |k: usize| chars.get(k).copied();
    let mut out: Tagged = Vec::with_capacity(n);
    let mut line = 1usize;
    let mut i = 0usize;
    while i < n {
        let c = chars[i];
        if c == '\n' {
            out.push((' ', line));
            line += 1;
            i += 1;
        } else if c == '/' && at(i + 1) == Some('/') {
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            out.push((' ', line));
        } else if c == '/' && at(i + 1) == Some('*') {
            // Block comments nest in Rust.
            let mut depth = 0usize;
            while i < n {
                if chars[i] == '/' && at(i + 1) == Some('*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && at(i + 1) == Some('/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            out.push((' ', line));
        } else if c == 'r'
            && (i == 0
                || !is_ident(chars[i - 1])
                || (chars[i - 1] == 'b' && (i < 2 || !is_ident(chars[i - 2]))))
            && raw_string_hashes(&chars, i).is_some()
        {
            // Raw string r"..." or r#"..."#: no escapes, closed by a quote
            // followed by the same number of hashes.
            let hashes = raw_string_hashes(&chars, i).unwrap_or(0);
            let start_line = line;
            let mut k = i + 1 + hashes + 1;
            while k < n {
                if chars[k] == '"' && (0..hashes).all(|h| at(k + 1 + h) == Some('#')) {
                    k += 1 + hashes;
                    break;
                }
                if chars[k] == '\n' {
                    line += 1;
                }
                k += 1;
            }
            out.push(('"', start_line));
            out.push(('"', start_line));
            i = k;
        } else if c == '"' {
            let start_line = line;
            i += 1;
            while i < n && chars[i] != '"' {
                let step = if chars[i] == '\\' { 2 } else { 1 };
                line += chars[i..(i + step).min(n)]
                    .iter()
                    .filter(|&&ch| ch == '\n')
                    .count();
                i += step;
            }
            i += 1;
            out.push(('"', start_line));
            out.push(('"', start_line));
        } else if c == '\'' {
            if at(i + 1) == Some('\\') {
                // Escaped char literal: '\n', '\'', '\u{..}'.
                let mut k = i + 3;
                while k < n && chars[k] != '\'' {
                    k += 1;
                }
                i = k + 1;
                out.push(('\'', line));
                out.push(('\'', line));
            } else if at(i + 1).is_some_and(|ch| ch != '\n') && at(i + 2) == Some('\'') {
                // Plain char literal: 'x'. Anything else starting with a
                // quote is a lifetime or a label, and its identifier is
                // scanned as ordinary code.
                i += 3;
                out.push(('\'', line));
                out.push(('\'', line));
            } else {
                out.push(('\'', line));
                i += 1;
            }
        } else {
            out.push((c, line));
            i += 1;
        }
    }
    out
}

/// If `chars[i]` starts a raw string literal (`r"` or `r#"`), the number of
/// hashes; otherwise `None`.
fn raw_string_hashes(chars: &[char], i: usize) -> Option<usize> {
    let mut k = i + 1;
    while k < chars.len() && chars[k] == '#' {
        k += 1;
    }
    (k < chars.len() && chars[k] == '"').then_some(k - i - 1)
}

/// Stage 2: collapse every run of whitespace to one space, and drop that
/// space when either side is `.`, `(`, `)`, `[` or `]`, so a chain rustfmt
/// split across lines reads as one operand.
fn collapse(src: &Tagged) -> Tagged {
    let glue = |ch: char| matches!(ch, '.' | '(' | ')' | '[' | ']');
    let mut out: Tagged = Vec::with_capacity(src.len());
    let mut pending: Option<usize> = None;
    for &(c, line) in src {
        if c.is_whitespace() {
            pending.get_or_insert(line);
            continue;
        }
        let spaced = pending
            .take()
            .filter(|_| out.last().is_some_and(|&(prev, _)| !glue(prev)) && !glue(c));
        if let Some(l) = spaced {
            out.push((' ', l));
        }
        out.push((c, line));
    }
    out
}

/// Index just past the end of the item that starts at or after `from`: the
/// first `;` at brace depth 0, or the `}` that closes the first brace.
fn item_end(chars: &[char], from: usize) -> usize {
    let mut depth = 0i64;
    let mut opened = false;
    for (k, &ch) in chars.iter().enumerate().skip(from) {
        match ch {
            '{' => {
                depth += 1;
                opened = true;
            }
            '}' => {
                depth -= 1;
                if depth < 0 || (opened && depth == 0) {
                    return k + 1;
                }
            }
            ';' if depth == 0 => return k + 1,
            _ => {}
        }
    }
    chars.len()
}

/// Stage 3: remove every `#[cfg(test)]` item, leaving one space in its place.
fn drop_cfg_test(t: &Tagged) -> Tagged {
    let pat: Vec<char> = "#[cfg(test)]".chars().collect();
    let chars: Vec<char> = t.iter().map(|&(c, _)| c).collect();
    let mut out: Tagged = Vec::with_capacity(t.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i..].starts_with(&pat) {
            out.push((' ', t[i].1));
            i = item_end(&chars, i + pat.len());
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// Index of the bracket that opens the group closed at `close`, scanning
/// backward.
fn open_before(c: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i64;
    for k in (0..=close).rev() {
        match c[k] {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// Index just past the bracket group that opens at `open`, scanning forward.
fn close_after(c: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &ch) in c.iter().enumerate().skip(open) {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The expression that ends just before `end`: identifiers, paths, field
/// accesses, `&`, `*` and bracket groups, with the spaces already gone.
fn left_operand(c: &[char], end: usize) -> String {
    let mut stop = end;
    while stop > 0 && c[stop - 1] == ' ' {
        stop -= 1;
    }
    let mut s = stop;
    while s > 0 {
        let ch = c[s - 1];
        if ch == ')' || ch == ']' {
            match open_before(c, s - 1) {
                Some(o) => s = o,
                None => break,
            }
        } else if is_ident(ch) || matches!(ch, '.' | ':' | '&' | '*' | '?') {
            s -= 1;
        } else {
            break;
        }
    }
    c[s..stop].iter().collect()
}

/// The expression that starts at `start`: the same shape as `left_operand`.
fn right_operand(c: &[char], start: usize) -> String {
    let mut s = start;
    while s < c.len() && (c[s] == ' ' || c[s] == '&' || c[s] == '*') {
        s += 1;
    }
    let mut e = s;
    while e < c.len() {
        let ch = c[e];
        if ch == '(' || ch == '[' {
            match close_after(c, e) {
                Some(after) => e = after,
                None => break,
            }
        } else if is_ident(ch) || matches!(ch, '.' | ':' | '?') {
            e += 1;
        } else {
            break;
        }
    }
    c[s..e].iter().collect()
}

/// If `s` is exactly `head` followed by a body and a `)` that closes it,
/// the body. `head` ends in `(`.
fn wrapped<'a>(s: &'a str, head: &str) -> Option<&'a str> {
    let body = s.strip_prefix(head)?.strip_suffix(')')?;
    let mut depth = 0i64;
    for ch in body.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    (depth == 0).then_some(body)
}

/// Whether an operand ends in a surface claim: `surface` or `*_surface` as
/// its last identifier, with or without `Some(...)` or parentheses around
/// it.
fn is_surface_operand(s: &str) -> bool {
    let s = s.trim_start_matches(['&', '*']).trim_end_matches('?');
    if let Some(inner) = wrapped(s, "Some(") {
        return is_surface_operand(inner);
    }
    if let Some(inner) = wrapped(s, "(") {
        return is_surface_operand(inner);
    }
    let total = s.chars().count();
    let ident_len = s.chars().rev().take_while(|&ch| is_ident(ch)).count();
    if ident_len == 0 {
        return false;
    }
    let ident: String = s.chars().skip(total - ident_len).collect();
    ident == "surface" || ident.ends_with("_surface")
}

/// Every `==` or `!=` in `src`, outside test code, whose left or right
/// operand is a surface claim.
fn claim_comparisons(src: &str) -> Vec<Hit> {
    let t = drop_cfg_test(&collapse(&strip(src)));
    let c: Vec<char> = t.iter().map(|&(ch, _)| ch).collect();
    let mut hits = Vec::new();
    let mut i = 0usize;
    while i + 1 < c.len() {
        let is_op = match (c[i], c[i + 1]) {
            ('=', '=') => {
                !(i > 0 && matches!(c[i - 1], '=' | '!' | '<' | '>')) && c.get(i + 2) != Some(&'=')
            }
            ('!', '=') => true,
            _ => false,
        };
        if !is_op {
            i += 1;
            continue;
        }
        let left = left_operand(&c, i);
        let right = right_operand(&c, i + 2);
        if is_surface_operand(&left) || is_surface_operand(&right) {
            hits.push(Hit {
                line: t[i].1,
                text: format!("{left} {}{} {right}", c[i], c[i + 1]),
            });
        }
        i += 2;
    }
    hits
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_surface_claim_is_compared_with_equality_outside_tests() {
    let root =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("src");
    let mut files = Vec::new();
    collect_rs(&root, &mut files);
    files.sort();

    let mut report = Vec::new();
    for file in &files {
        let src =
            fs::read_to_string(file).unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let rel = file
            .strip_prefix(&root)
            .unwrap_or(file)
            .display()
            .to_string();
        for hit in claim_comparisons(&src) {
            if ALLOWLIST.iter().any(|&(f, t)| f == rel && t == hit.text) {
                continue;
            }
            report.push(format!("  src/{rel}:{}: {}", hit.line, hit.text));
        }
    }
    assert!(
        report.is_empty(),
        "a surface claim (SurfaceRef) is compared with == or != outside test \
         code. Compare claims with SurfaceRef::same_claim instead: it says \
         when two claims are the same wall, and field equality does not.\n{}",
        report.join("\n")
    );
}

#[cfg(test)]
mod matcher {
    use super::claim_comparisons;

    fn lines_of(src: &str) -> Vec<usize> {
        claim_comparisons(src).iter().map(|h| h.line).collect()
    }

    #[test]
    fn flags_the_shapes() {
        assert_eq!(lines_of("fn f() { if a.surface != b.surface {} }"), [1]);
        assert_eq!(
            lines_of("fn f() { x.faces[f].surface == first_surface; }"),
            [1]
        );
        assert_eq!(lines_of("fn f() { Some(a.surface) == b; }"), [1]);
        assert_eq!(lines_of("fn f() { a == Some(inner_surface); }"), [1]);
        assert_eq!(lines_of("fn f() { let ok = surface == other; }"), [1]);
        assert_eq!(lines_of("fn f() { a.surface != b; }"), [1]);
        assert_eq!(lines_of("fn f() { m.face_b_surface != c.surface_x; }"), [1]);
    }

    #[test]
    fn flags_a_claim_behind_a_try_operator() {
        assert_eq!(
            lines_of("fn f() { if claim == obj.faces.get(f)?.surface {} }"),
            [1]
        );
        assert_eq!(
            lines_of("fn f() { if claim != obj.faces.get(f)?.surface {} }"),
            [1]
        );
        assert_eq!(lines_of("fn f() { if a.surface? == b {} }"), [1]);
        assert_eq!(lines_of("fn f() { if b != a.surface? {} }"), [1]);
    }

    #[test]
    fn ignores_the_near_miss() {
        assert!(lines_of("fn f() { if is_accepted_surface(id) == accepted {} }").is_empty());
        assert!(lines_of("fn f() { if surface_count == 3 {} }").is_empty());
        assert!(lines_of("fn f() { if a.surface.clone() == b {} }").is_empty());
        assert!(lines_of("fn f() { if a.surfaces == b {} }").is_empty());
        assert!(lines_of("fn f() { if a <= b.surface {} }").is_empty());
        assert!(lines_of("fn f() { if a.surface.as_ref() == b.surface.as_ref() {} }").is_empty());
        assert!(lines_of("fn f() { if a.surfaces? == b {} }").is_empty());
        assert!(lines_of("fn f() { if is_ok(x)? == y {} }").is_empty());
        assert!(lines_of("fn f() { if a.surface?.id == b {} }").is_empty());
    }

    #[test]
    fn skips_cfg_test_items() {
        let src = "#[cfg(test)]\nmod t {\n    fn f() { assert!(a.surface == b.surface); }\n}\n\
                   fn g() { if a.surface == b.surface {} }\n";
        assert_eq!(lines_of(src), [5]);
        let semi = "#[cfg(test)]\nuse x::y;\nfn g() { if a.surface != b {} }\n";
        assert_eq!(lines_of(semi), [3]);
    }

    #[test]
    fn handles_a_comparison_split_across_lines() {
        let src = "fn f() {\n    let x = p\n        || fa.surface\n        != fb.surface;\n}\n";
        // The report names the line of the operator, not of the operand.
        assert_eq!(lines_of(src), [4]);
        let chain =
            "fn f() {\n    if obj.faces[f]\n        .surface\n        == first_surface {}\n}\n";
        assert_eq!(lines_of(chain), [4]);
    }

    #[test]
    fn ignores_comments_and_string_literals() {
        let src = "// a.surface == b.surface\n/* x == surface /* nested a.surface != b */ */\n\
                   fn f() { let s = \"a.surface == b.surface\"; let r = r#\"x == surface\"#; }\n";
        assert!(lines_of(src).is_empty());
    }

    #[test]
    fn lifetimes_and_char_literals_do_not_hide_code() {
        let life = "fn f<'a>(s: &'a str) { if a.surface == b.surface {} }\n";
        assert_eq!(lines_of(life), [1]);
        let quote = "fn f() { let q = '\"'; if a.surface == b.surface {} }\n";
        assert_eq!(lines_of(quote), [1]);
        let esc = "fn f() { let q = '\\''; if a.surface == b.surface {} }\n";
        assert_eq!(lines_of(esc), [1]);
    }

    #[test]
    fn reports_the_original_line_after_a_multiline_string() {
        let src = "fn f() {}\n// c\nlet s = \"x\n\"; if a.surface != b {}\n";
        assert_eq!(lines_of(src), [4]);
    }
}
