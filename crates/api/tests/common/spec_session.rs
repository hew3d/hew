//! A one-connection, one-document session for command-level specs.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response};
use kernel::Document;
use serde_json::{Value, json};

/// The registry every dispatch runs against.
static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

pub struct Session {
    conn: Connection,
    doc: Document,
    next: i64,
}

impl Session {
    pub fn new() -> Session {
        let mut s = Session {
            conn: Connection::new(Grant::core(), "test").with_strict_refusals(),
            doc: Document::new(),
            next: 0,
        };
        s.ok("hew.meta.hello", json!({ "protocol": 1 }));
        s.ok("hew.doc.attach", json!({}));
        s
    }

    fn call(&mut self, method: &str, params: Value) -> Response {
        self.next += 1;
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(self.next)),
            method: method.to_string(),
            params: Some(params),
        };
        let DispatchOutcome::Reply(r) =
            self.conn
                .dispatch(&REGISTRY, &mut self.doc, &mut NoHost, request)
        else {
            panic!("{method} replies")
        };
        r
    }

    /// The command's own result, inside its envelope when it has one.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method} refused: {:?}", r.error);
        let v = r.result.expect("a successful reply carries a result");
        match v.get("results") {
            Some(results) => results[0].clone(),
            None => v,
        }
    }

    /// The refusal's `error.data`; the document must be untouched.
    pub fn refused(&mut self, method: &str, params: Value) -> Value {
        let before = self.doc.state_hash();
        let r = self.call(method, params);
        let data = r
            .error
            .unwrap_or_else(|| panic!("{method} was accepted"))
            .data
            .expect("refusal data");
        assert_eq!(self.doc.state_hash(), before, "a refusal changes nothing");
        data
    }
}
