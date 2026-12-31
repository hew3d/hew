//! The busy guard is complete (docs/agents/PLUGINS.md "Compounds"): while
//! a plugin command holds the document, every `Scene` method the UI can
//! reach that could change the document refuses `DocumentBusy`. The UI
//! reaches the kernel only through `Scene`, so a method that forgot the
//! guard is a hole in it; this test reads the source and finds any.
//!
//! The rule: every `pub fn` taking `&mut self` in a `#[wasm_bindgen] impl
//! Scene` block calls `self.ensure_not_busy()` first, unless its name is in
//! `wasm_api::BUSY_EXEMPT` (the bus, view mirrors, the compound controls,
//! and methods that touch only `Scene`'s own caches).
//!
//! One exception, closed by name: a method in `wasm_api::OPEN_FAMILY`
//! (the calls that start, advance or drop a `.skp` open) calls
//! `self.ensure_no_compound()` first instead, the compound half of the
//! guard without the pending-open half. Only those methods call it, and
//! none of them calls `ensure_not_busy`.

use std::path::PathBuf;

/// One `&mut self` method of an exported `impl Scene` block.
struct Method {
    file: String,
    name: String,
    body: String,
}

fn exported_mut_methods() -> Vec<Method> {
    let src =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("src");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&src)
        .expect("src is readable")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("source is readable");
        let lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let exported = lines[i].starts_with("impl Scene")
                && i > 0
                && lines[i - 1].starts_with("#[wasm_bindgen");
            if !exported {
                i += 1;
                continue;
            }
            // The block ends at the closing brace in column 0.
            let end = (i + 1..lines.len())
                .find(|&j| lines[j] == "}")
                .expect("the impl block closes");
            let block = &lines[i + 1..end];
            let starts: Vec<usize> = (0..block.len())
                .filter(|&k| {
                    let t = block[k].trim_start();
                    t.starts_with("pub fn ") || t.starts_with("pub(crate) fn ")
                })
                .collect();
            for (n, &k) in starts.iter().enumerate() {
                let stop = starts.get(n + 1).copied().unwrap_or(block.len());
                let text = block[k..stop].join("\n");
                // The signature runs to the body's opening brace; it may
                // span lines.
                let sig_end = text.find('{').expect("a body");
                let signature = &text[..sig_end];
                if !signature.contains("&mut self") {
                    continue;
                }
                let after_fn = signature.split(" fn ").nth(1).expect("fn name");
                let name = after_fn
                    .split(['(', '<'])
                    .next()
                    .expect("a name")
                    .trim()
                    .to_string();
                out.push(Method {
                    file: path.file_name().unwrap().to_string_lossy().into_owned(),
                    name,
                    body: text[sig_end..].to_string(),
                });
            }
            i = end + 1;
        }
    }
    out
}

/// A method of the open family whose first statement is the compound-only
/// guard.
fn open_family_guarded(m: &Method) -> bool {
    wasm_api::OPEN_FAMILY.contains(&m.name.as_str())
        && m.body[1..]
            .trim_start()
            .starts_with("self.ensure_no_compound()")
}

/// Every `fn` in the crate's sources, private ones and those outside an
/// exported block included: its name and its body up to the next `fn`
/// line, comment lines left out (so a doc comment naming a guard is not
/// a call).
fn every_fn() -> Vec<Method> {
    let src =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("src");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&src)
        .expect("src is readable")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("source is readable");
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        let is_fn = |l: &str| {
            let t = l.trim_start();
            t.starts_with("fn ") || t.starts_with("pub fn ") || t.starts_with("pub(crate) fn ")
        };
        let starts: Vec<usize> = (0..lines.len()).filter(|&k| is_fn(lines[k])).collect();
        for (n, &k) in starts.iter().enumerate() {
            let stop = starts.get(n + 1).copied().unwrap_or(lines.len());
            let text = lines[k..stop].join("\n");
            let Some(sig_end) = text.find('{') else {
                continue;
            };
            let name = text
                .split("fn ")
                .nth(1)
                .expect("fn name")
                .split(['(', '<'])
                .next()
                .expect("a name")
                .trim()
                .to_string();
            out.push(Method {
                file: path.file_name().unwrap().to_string_lossy().into_owned(),
                name,
                body: text[sig_end..].to_string(),
            });
        }
    }
    out
}

/// The open family's exception stays closed: its methods, and only they,
/// start with the compound-only guard; none calls the full guard; each
/// name is a real method; and the list shares nothing with BUSY_EXEMPT.
#[test]
fn only_the_open_family_takes_the_compound_only_guard() {
    let all = every_fn();
    assert!(
        all.len() > 1000,
        "the scan found only {} fns: is it reading the sources?",
        all.len()
    );
    for name in wasm_api::OPEN_FAMILY {
        let found: Vec<&Method> = all.iter().filter(|m| m.name == *name).collect();
        assert!(
            !found.is_empty(),
            "OPEN_FAMILY names {name}, which is no fn in the sources"
        );
        for m in found {
            assert!(
                m.body[1..]
                    .trim_start()
                    .starts_with("self.ensure_no_compound()"),
                "{}::{name} is in OPEN_FAMILY but does not call self.ensure_no_compound() first",
                m.file
            );
            assert!(
                !m.body.contains("ensure_not_busy()"),
                "{}::{name} is in OPEN_FAMILY but calls ensure_not_busy",
                m.file
            );
        }
        assert!(
            !wasm_api::BUSY_EXEMPT.contains(name),
            "{name} is in both OPEN_FAMILY and BUSY_EXEMPT"
        );
    }
    // The guard itself calls it; nothing else outside the family does.
    let strays: Vec<String> = all
        .iter()
        .filter(|m| m.body.contains("self.ensure_no_compound()"))
        .filter(|m| m.name != "ensure_not_busy")
        .filter(|m| !wasm_api::OPEN_FAMILY.contains(&m.name.as_str()))
        .map(|m| format!("{}::{}", m.file, m.name))
        .collect();
    assert!(
        strays.is_empty(),
        "these fns call self.ensure_no_compound() but are not in OPEN_FAMILY: {strays:?}"
    );
}

#[test]
fn every_mutating_scene_method_is_guarded_or_exempt() {
    let methods = exported_mut_methods();
    assert!(
        methods.len() > 150,
        "the scan found only {} methods: is it reading the right blocks?",
        methods.len()
    );
    let missed: Vec<String> = methods
        .iter()
        .filter(|m| !wasm_api::BUSY_EXEMPT.contains(&m.name.as_str()))
        .filter(|m| !open_family_guarded(m))
        .filter(|m| !m.body.contains("ensure_not_busy()"))
        .map(|m| format!("{}::{}", m.file, m.name))
        .collect();
    assert!(
        missed.is_empty(),
        "these &mut self Scene methods neither call self.ensure_not_busy() first nor appear in BUSY_EXEMPT: {missed:?}"
    );
    // The guard is the FIRST statement: nothing reaches the document
    // before it.
    let late: Vec<String> = methods
        .iter()
        .filter(|m| m.body.contains("ensure_not_busy()"))
        .filter(|m| {
            let first = m.body[1..].trim_start();
            !first.starts_with("self.ensure_not_busy()")
        })
        .map(|m| format!("{}::{}", m.file, m.name))
        .collect();
    assert!(
        late.is_empty(),
        "the guard is not the first statement: {late:?}"
    );
    // Every exempt name is a real method, so the list cannot rot.
    for name in wasm_api::BUSY_EXEMPT {
        assert!(
            methods.iter().any(|m| m.name == *name),
            "BUSY_EXEMPT names {name}, which is no &mut self Scene method"
        );
    }
}

/// `api_dispatch` and `api_dispatch_in_forward` are exempt from
/// `ensure_not_busy` by name, so the exemption must be backed by the bus's
/// own guards: both reach `api_dispatch_outcome` (through
/// `api_dispatch_tagged`), and that function refuses a mutating method
/// while a `.skp` open is pending as well as while a compound is open.
/// Without the pending-open half a bus frame edits the live document while
/// an open stages and the edit is lost at the swap (the runtime half is
/// `open_swap_tests`).
#[test]
fn the_bus_exemption_is_backed_by_its_own_compound_and_open_guards() {
    let all = every_fn();
    let body = |name: &str| -> String {
        let found: Vec<&Method> = all.iter().filter(|m| m.name == name).collect();
        assert_eq!(
            found.len(),
            1,
            "expected one fn {name}, found {}",
            found.len()
        );
        found[0].body.clone()
    };
    for entry in ["api_dispatch", "api_dispatch_in_forward"] {
        assert!(
            wasm_api::BUSY_EXEMPT.contains(&entry),
            "{entry} is expected in BUSY_EXEMPT; if it left, this test is stale"
        );
        assert!(
            body(entry).contains("api_dispatch_tagged("),
            "{entry} no longer reaches the bus's own guards through api_dispatch_tagged"
        );
    }
    assert!(
        body("api_dispatch_tagged").contains("api_dispatch_outcome("),
        "api_dispatch_tagged no longer reaches api_dispatch_outcome"
    );
    let outcome = body("api_dispatch_outcome");
    for needle in [
        "self.doc.compound_open()",
        "self.pending_open.is_some()",
        "mutates_document",
    ] {
        assert!(
            outcome.contains(needle),
            "api_dispatch_outcome is the bus's busy guard and no longer mentions `{needle}`"
        );
    }
}

/// The read scope is the connection's alone, and a plugin host opens and
/// closes it around commands that run while a compound holds the document,
/// so both methods are exempt (and, by the test above, real methods).
#[test]
fn the_read_scope_methods_are_exempt() {
    for name in [
        "api_connection_begin_read_scope",
        "api_connection_end_read_scope",
    ] {
        assert!(
            wasm_api::BUSY_EXEMPT.contains(&name),
            "{name} must be in BUSY_EXEMPT"
        );
    }
}

/// The runtime half, through the public surface: with a compound open
/// around a plugin command, the UI's undo and drawing refuse
/// `DocumentBusy`; after the abort they work again.
#[test]
fn ui_methods_refuse_while_a_compound_is_open() {
    let mut scene = wasm_api::Scene::new();
    scene
        .register_plugin_commands(
            "org.hew3d.test",
            r#"[{"id":"hold","class":"mutating","summary":"Holds.","permission":"model.write"}]"#,
        )
        .expect("registers");
    let conn = scene.api_connection_open();
    for frame in [
        r#"{"jsonrpc":"2.0","id":0,"method":"hew.meta.hello","params":{"protocol":1}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"hew.doc.attach","params":{}}"#,
    ] {
        scene.api_dispatch(conn, frame).expect("answers");
    }
    let tagged = scene
        .api_dispatch(
            conn,
            r#"{"jsonrpc":"2.0","id":2,"method":"org.hew3d.test.hold","params":{}}"#,
        )
        .expect("answers");
    let v: serde_json::Value = serde_json::from_str(&tagged).unwrap();
    let forward = v["pending"]["token"].as_u64().expect("forwarded");
    let kt = scene.compound_begin(conn, forward).expect("opens");
    assert!(scene.busy());
    let busy = |e: String| assert!(e.starts_with("DocumentBusy:"), "{e}");
    busy(scene.scene_undo().err().expect("refused").to_string());
    busy(scene.begin_ground_sketch().unwrap_err().to_string());
    busy(scene.replay("{}").unwrap_err().to_string());
    scene.compound_abort(kt).expect("aborts");
    assert!(!scene.busy());
    assert!(scene.begin_ground_sketch().is_ok());
}
