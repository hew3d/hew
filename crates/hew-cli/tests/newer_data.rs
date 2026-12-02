//! Data from a newer Hew through the headless host (future-proof-files W7,
//! design D22 to D25): `hew.doc.open` and `hew.query.scene` report
//! `newer_data`, a node frozen only by newer data answers `frozen` true,
//! `locked` false and `newer`, an edit to it refuses `newer_node`, and a file
//! that needs a later Hew is `load_failed` with the release named. The
//! files are the W0 kit's, shared by path.

#[path = "../../kernel/tests/common/format_scan.rs"]
mod format_scan;
#[path = "../../kernel/tests/common/future_file.rs"]
mod future_file;

use api::{Connection, DispatchOutcome, Grant, Registry, Request, RequestId};
use hew_cli::host::CliHost;
use kernel::Document;
use serde_json::{Value, json};
use std::path::PathBuf;

struct Session {
    conn: Connection,
    doc: Document,
    host: CliHost,
    next: i64,
}

impl Session {
    fn new() -> Session {
        let mut s = Session {
            conn: Connection::new(Grant::core(), "t"),
            doc: Document::new(),
            host: CliHost::new(),
            next: 0,
        };
        s.call("hew.meta.hello", json!({ "protocol": 1 }));
        s
    }

    fn call(&mut self, method: &str, params: Value) -> api::Response {
        self.next += 1;
        let request = Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(self.next)),
            method: method.to_string(),
            params: Some(params),
            document: None,
        };
        match self.conn.dispatch(
            &Registry::protocol_1(),
            &mut self.doc,
            &mut self.host,
            request,
        ) {
            DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r) => r,
            DispatchOutcome::Dropped | DispatchOutcome::Forward(_) => unreachable!(),
        }
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method}: {:?}", r.error);
        r.result.expect("a result")
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-newer-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &std::path::Path, f: &future_file::Fixture) -> String {
    let path = dir.join(format!("{}.hew", f.name));
    std::fs::write(&path, &f.bytes).unwrap();
    path.to_str().unwrap().to_string()
}

#[test]
fn open_and_scene_report_newer_data() {
    let dir = scratch("keep");
    let f = future_file::keep();
    let path = write(&dir, &f);
    let mut s = Session::new();
    let opened = s.result("hew.doc.open", json!({ "path": path }));
    let features = opened["newer_data"]["features"].as_array().unwrap();
    assert_eq!(features.len(), 3, "{opened}");
    for feature in features {
        assert_eq!(feature["since"], "9.9.0");
        assert_eq!(feature["rule"], "keep");
        assert_eq!(feature["approx"], false);
    }
    assert_eq!(opened["newer_data"]["touched"], 0);
    let scene = s.result("hew.query.scene", json!({}));
    assert_eq!(scene["newer_data"], opened["newer_data"]);

    // An ordinary file's open says nothing of it; the scene still does.
    let plain = write(
        &dir,
        &future_file::Fixture {
            name: "plain",
            bytes: Document::new().save(),
            sids: Default::default(),
        },
    );
    let opened = s.result("hew.doc.open", json!({ "path": plain }));
    assert!(opened.get("newer_data").is_none(), "{opened}");
    let scene = s.result("hew.query.scene", json!({}));
    assert_eq!(
        scene["newer_data"],
        json!({ "features": [], "leftovers": [], "touched": 0, "readonly_owners": 0 })
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_read_only_node_is_frozen_not_locked_and_refuses_with_newer_node() {
    let dir = scratch("readonly");
    let f = future_file::readonly();
    let path = write(&dir, &f);
    let mut s = Session::new();
    s.result("hew.doc.open", json!({ "path": path }));
    let rows = s.result("hew.query.occurrences", json!({}));
    let rows = rows["occurrences"].as_array().expect("rows").clone();
    let mut frozen_newer = 0;
    let mut plain = 0;
    let mut ro_id = None;
    for row in &rows {
        if row["kind"] != "object" {
            continue;
        }
        if let Some(newer) = row.get("newer") {
            assert_eq!(
                newer,
                &json!({ "since": "9.9.0", "readonly": true, "approx": false })
            );
            assert_eq!(row["frozen"], true, "{row}");
            assert_eq!(row["locked"], false, "{row}");
            frozen_newer += 1;
            ro_id = Some(row["id"].as_str().unwrap().to_string());
        } else {
            assert_eq!(row["locked"], false);
            plain += 1;
        }
    }
    assert_eq!((frozen_newer, plain), (2, 2), "{rows:?}");

    // The same row from hew.query.entity.
    let id = ro_id.unwrap();
    let entity = s.result("hew.query.entity", json!({ "id": id }));
    assert_eq!(entity["frozen"], true);
    assert_eq!(entity["locked"], false);
    assert_eq!(entity["newer"]["readonly"], true);

    // An edit is refused with a code of its own, naming the release.
    let r = s.call("hew.entity.rename", json!({ "id": id, "name": "x" }));
    let error = r.error.expect("refused");
    let data = error.data.expect("data");
    assert_eq!(data["refusal"], "newer_node", "{data}");
    assert_eq!(data["detail"]["since"], "9.9.0", "{data}");
    assert!(
        data["explanation"].as_str().unwrap().contains("9.9"),
        "{data}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_needs_a_later_hew_is_load_failed_with_the_release() {
    let dir = scratch("v35");
    let f = future_file::container_35();
    let path = write(&dir, &f);
    let mut s = Session::new();
    let r = s.call("hew.doc.open", json!({ "path": path }));
    let error = r.error.expect("refused");
    let data = error.data.expect("data");
    assert_eq!(data["refusal"], "load_failed", "{data}");
    let text = data["explanation"].as_str().unwrap();
    assert!(
        text.contains("This file needs Hew 9.9.0 or later. Update Hew and try again."),
        "{text}"
    );
    assert!(!text.contains("damaged"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
