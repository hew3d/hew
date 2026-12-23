//! hew.compute.measure centroid of a small solid far from the origin lies
//! at its middle: the divergence sums are taken about a point of the solid.

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId};
use kernel::Document;
use serde_json::{Value, json};

fn call(
    reg: &api::Registry,
    doc: &mut Document,
    conn: &mut Connection,
    method: &str,
    params: Value,
) -> Value {
    let req = Request {
        document: None,
        jsonrpc: "2.0".into(),
        id: Some(RequestId::Number(3)),
        method: method.to_string(),
        params: Some(params),
    };
    match conn.dispatch(reg, doc, &mut NoHost, req) {
        DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r) => serde_json::to_value(r).unwrap(),
        other => panic!("{method}: {other:?}"),
    }
}

#[test]
fn measure_centroid_of_a_small_box_far_out_lies_at_its_middle() {
    let reg = api::Registry::protocol_1();
    let mut doc = Document::new();
    let mut conn = Connection::new(Grant::core(), "spec");
    for (m, p) in [
        ("hew.meta.hello", json!({ "protocol": 1 })),
        ("hew.doc.attach", json!({})),
    ] {
        let r = call(&reg, &mut doc, &mut conn, m, p);
        assert!(r.get("error").is_none(), "{m}: {r}");
    }
    let mut bad = Vec::new();
    for (s, d) in [
        (0.005, 10.0),
        (0.1, 100.0),
        (0.005, 100.0),
        (0.01, 1000.0),
        (0.005, 1000.0),
        (1.0, 10000.0),
        (0.005, 10000.0),
    ] {
        let lo = [d, d * 1.3, d * 0.7];
        let hi = [lo[0] + s, lo[1] + s, lo[2] + s];
        let r = call(
            &reg,
            &mut doc,
            &mut conn,
            "hew.compute.measure",
            json!({ "solid": { "box": { "min": lo, "max": hi } } }),
        );
        assert!(r.get("error").is_none(), "{r}");
        let m = &r["result"];
        let v = m["volume"].as_f64().unwrap();
        let c: Vec<f64> = (0..3).map(|k| m["centroid"][k].as_f64().unwrap()).collect();
        let err = (0..3)
            .map(|k| (c[k] - (lo[k] + s / 2.0)).abs())
            .fold(0.0, f64::max);
        println!(
            "s={s} d={d}: volume ratio {} centroid {c:?} max err {err:e} m ({} sides)",
            v / (s * s * s),
            err / s
        );
        if err > s * 1e-3 {
            bad.push(format!("side {s} at {d}: centroid {c:?}, off by {err} m"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
