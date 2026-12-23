//! Full-sweep outcome of Follow Me placements, for the app's start-verdict
//! oracle (app/src/tools/followMeCornerOracle.test.ts).
//!
//! Reads a JSON array of cases `{id, pts, curves, closed?, ring, normal}`
//! (written by app/scripts/followMeCornerOracleGen.mjs) and prints
//! `[{id, full}]`, where `full` is `"ok"` or the kernel's error. Every path is
//! closed.

use kernel::{CurveGeom, Object, Plane, Point3, Profile, SweepOptions, Vec3};
use serde_json::{Value, json};

fn p3(v: &Value) -> Point3 {
    Point3::new(
        v[0].as_f64().unwrap(),
        v[1].as_f64().unwrap(),
        v[2].as_f64().unwrap(),
    )
}

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).expect("cases.json")).unwrap();
    let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
    let mut out = Vec::new();
    for c in &cases {
        let pts: Vec<Point3> = c["pts"].as_array().unwrap().iter().map(p3).collect();
        let curves: Vec<Option<CurveGeom>> = c["curves"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                (!x.is_null()).then(|| CurveGeom {
                    center: p3(&x["c"]),
                    radius: x["r"].as_f64().unwrap(),
                })
            })
            .collect();
        let ring: Vec<Point3> = c["ring"].as_array().unwrap().iter().map(p3).collect();
        let n = p3(&c["normal"]);
        let full = match Plane::from_point_normal(ring[0], Vec3::new(n.x, n.y, n.z))
            .map_err(|e| format!("PLANE:{e:?}"))
            .and_then(|plane| {
                Profile::new(plane, ring, vec![]).map_err(|e| format!("PROFILE:{e:?}"))
            }) {
            Err(e) => e,
            Ok(prof) => {
                let r = std::panic::catch_unwind(|| {
                    Object::from_follow_me_with(
                        &prof,
                        &pts,
                        true,
                        &curves,
                        None,
                        SweepOptions::default(),
                    )
                    .map(|_| "ok".to_string())
                    .map_err(|e| format!("{e:?}"))
                });
                match r {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => e,
                    Err(_) => "PANIC".into(),
                }
            }
        };
        out.push(json!({ "id": c["id"], "full": full }));
    }
    println!("{}", serde_json::to_string(&out).unwrap());
}
