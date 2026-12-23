//! The cost of arranging a cut face in a boolean. Each face a boolean cuts
//! is partitioned by imprinting its boundary and the seams across it onto
//! a sketch on its plane and reading back the regions. Built one segment
//! at a time ([`Sketch::add_segment`]), every segment copies the whole
//! sketch, scans every edge and recomputes every region, so a face of E
//! edges costs at least E² and a plate with a grid of round holes took
//! seconds to minutes to notch. [`Sketch::add_segments`] builds exactly
//! the same sketch, in the same order, with a grid and one region
//! recompute.
//!
//! The specs compare the boolean's cut cap with the regions one-by-one
//! insertion traces, and bound the cost of the whole boolean by the cost
//! of arranging that cap's edges in bulk: a ratio of two times on the
//! same thread, so machine load moves both together.
//!
//! `notch_scaling_times` (ignored) prints the times across plate sizes;
//! run it optimized:
//!
//! ```text
//! cargo test --release -p kernel --test all boolean_arrangement_cost_specs -- --ignored --nocapture
//! ```

use std::time::Duration;

use kernel::{BooleanOp, Document, Object, ObjectId, Plane, Point3, Sketch, Transform, Vec3};

/// The CPU time this thread has used. On Linux the kernel's per-thread
/// count, so other work on the machine does not inflate it; elsewhere
/// wall time since the first call.
fn cpu() -> Duration {
    // The count of a running thread is brought up to date when it is
    // switched out; yielding first makes the reading current.
    #[cfg(target_os = "linux")]
    std::thread::yield_now();
    #[cfg(target_os = "linux")]
    if let Ok(s) = std::fs::read_to_string("/proc/thread-self/schedstat")
        && let Some(ns) = s.split_whitespace().next().and_then(|t| t.parse().ok())
    {
        return Duration::from_nanos(ns);
    }
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let a = cpu();
    let r = f();
    (r, cpu() - a)
}

fn plane_at(z: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .unwrap()
}

fn loop_segs(p: &[(f64, f64)], z: f64) -> Vec<(Point3, Point3)> {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            (Point3::new(a.0, a.1, z), Point3::new(b.0, b.1, z))
        })
        .collect()
}

/// The edges of a unit square with an `n` × `n` grid of 24-sided holes,
/// at height `z`: `4 + 24·n²` edges.
fn plate_segs(n: usize, z: f64) -> Vec<(Point3, Point3)> {
    let mut s = loop_segs(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], z);
    let step = 1.0 / (n as f64 + 1.0);
    for i in 0..n {
        for j in 0..n {
            let c = ((i as f64 + 1.0) * step, (j as f64 + 1.0) * step);
            let pts: Vec<_> = (0..24)
                .map(|k| {
                    let t = k as f64 / 24.0 * std::f64::consts::TAU;
                    (
                        c.0 + 0.3 * step * kernel::trig::cos(t),
                        c.1 + 0.3 * step * kernel::trig::sin(t),
                    )
                })
                .collect();
            s.extend(loop_segs(&pts, z));
        }
    }
    s
}

/// Extrudes the largest region `segs` trace on the ground by `h`, then
/// lifts the result by `z`.
fn extrude(doc: &mut Document, segs: &[(Point3, Point3)], h: f64, z: f64) -> ObjectId {
    let s = doc.add_sketch(plane_at(0.0));
    doc.sketch_mut(s).unwrap().add_segments(segs).unwrap();
    let sk = doc.sketch(s).unwrap();
    let r = doc
        .extrudable_regions(s)
        .unwrap()
        .into_iter()
        .max_by(|a, b| {
            sk.region_area(*a)
                .unwrap()
                .total_cmp(&sk.region_area(*b).unwrap())
        })
        .unwrap();
    let (o, _) = doc.extrude_region(s, r, h).unwrap();
    if z != 0.0 {
        doc.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, z)))
            .unwrap();
    }
    o
}

const THICKNESS: f64 = 0.05;
const NOTCH: f64 = 0.03;

/// A plate of `n` × `n` holes and a box through its (0, 0) corner, wider
/// than the plate is thick, so a Subtract notches both caps.
fn plate_and_notch(n: usize) -> (Document, ObjectId, ObjectId) {
    let mut doc = Document::new();
    let plate = extrude(&mut doc, &plate_segs(n, 0.0), THICKNESS, 0.0);
    let notch = extrude(
        &mut doc,
        &loop_segs(
            &[(-0.1, -0.1), (NOTCH, -0.1), (NOTCH, NOTCH), (-0.1, NOTCH)],
            0.0,
        ),
        0.1,
        -0.02,
    );
    (doc, plate, notch)
}

type Ring = Vec<(i64, i64, i64)>;

/// A loop as its corners rounded to 1e-9, rotated to start at the least
/// and read in the direction whose second corner is least, so the same
/// cycle compares equal whichever corner and winding it starts from.
fn canonical(ring: impl IntoIterator<Item = Point3>) -> Ring {
    let q = |x: f64| (x * 1e9).round() as i64;
    let r: Ring = ring.into_iter().map(|p| (q(p.x), q(p.y), q(p.z))).collect();
    let n = r.len();
    let at = (0..n).min_by_key(|&i| r[i]).unwrap();
    let fwd: Ring = (0..n).map(|k| r[(at + k) % n]).collect();
    let back: Ring = (0..n).map(|k| r[(at + n - k) % n]).collect();
    fwd.min(back)
}

/// Every face of `obj` lying in the plane `z`, as its outer loop and its
/// sorted holes.
fn faces_at(obj: &Object, z: f64) -> Vec<(Ring, Vec<Ring>)> {
    let mut out: Vec<(Ring, Vec<Ring>)> = obj
        .faces()
        .values()
        .filter(|f| {
            obj.loop_positions(f.outer_loop)
                .all(|p| (p.z - z).abs() < 1e-9)
        })
        .map(|f| {
            let mut holes: Vec<Ring> = f
                .inner_loops
                .iter()
                .map(|&l| canonical(obj.loop_positions(l)))
                .collect();
            holes.sort();
            (canonical(obj.loop_positions(f.outer_loop)), holes)
        })
        .collect();
    out.sort();
    out
}

/// The cap at `z` as one-by-one insertion arranges it: the plate's edges,
/// then the notch's two seams across it, each through
/// [`Sketch::add_segment`]; the region kept is the one outside the notch
/// and the holes.
fn one_by_one_cap(n: usize, z: f64) -> (Ring, Vec<Ring>) {
    let mut sk = Sketch::on_plane(plane_at(z));
    let p = |x: f64, y: f64| Point3::new(x, y, z);
    let mut segs = plate_segs(n, z);
    segs.push((p(NOTCH, 0.0), p(NOTCH, NOTCH)));
    segs.push((p(NOTCH, NOTCH), p(0.0, NOTCH)));
    for (a, b) in segs {
        sk.add_segment(a, b).unwrap();
    }
    let kept = sk
        .regions()
        .keys()
        .max_by(|a, b| {
            sk.region_area(*a)
                .unwrap()
                .total_cmp(&sk.region_area(*b).unwrap())
        })
        .unwrap();
    let r = &sk.regions()[kept];
    let pos = |v| sk.vertices()[v].position;
    let mut holes: Vec<Ring> = r
        .holes
        .iter()
        .map(|h| canonical(h.iter().map(|&v| pos(v))))
        .collect();
    holes.sort();
    (canonical(r.outer.iter().map(|&v| pos(v))), holes)
}

/// The notched plate's caps are exactly the regions one-by-one insertion
/// traces for the plate's edges and the notch's seams: whatever builds the
/// arrangement, the result does not change.
#[test]
fn notched_caps_match_one_by_one_arrangement() {
    let n = 3;
    let (mut doc, plate, notch) = plate_and_notch(n);
    let (out, _) = doc.boolean(BooleanOp::Subtract, plate, notch).unwrap();
    let obj = doc.object(out).unwrap();
    obj.validate().expect("the notched plate validates");
    for z in [0.0, THICKNESS] {
        let caps = faces_at(obj, z);
        assert_eq!(caps.len(), 1, "one cap at z = {z}");
        let want = one_by_one_cap(n, z);
        assert_eq!(caps[0].1.len(), n * n, "every hole kept at z = {z}");
        assert_eq!(
            caps[0], want,
            "the cap at z = {z} is the region one-by-one insertion traces"
        );
    }
}

/// (cap edges, CPU time of the Subtract, least CPU time of three bulk
/// arrangements of one cap's edges)
fn measure(n: usize) -> (usize, Duration, Duration) {
    let (mut doc, plate, notch) = plate_and_notch(n);
    let segs = plate_segs(n, THICKNESS);
    let bulk = (0..3)
        .map(|_| {
            timed(|| {
                let mut s = Sketch::on_plane(plane_at(THICKNESS));
                s.add_segments(&segs).unwrap();
                s
            })
            .1
        })
        .min()
        .unwrap();
    let (r, boolean) = timed(|| doc.boolean(BooleanOp::Subtract, plate, notch).map(|_| ()));
    r.unwrap();
    (segs.len(), boolean, bulk)
}

/// How many bulk arrangements of one cap the whole Subtract may cost. It
/// cuts two caps; the rest is classifying their regions, the walls it
/// cuts, and building and checking the result.
const BUDGET: u32 = 40;

/// Notching a plate of 36 round holes (868 edges on each cap) costs a few
/// bulk arrangements of a cap, not hundreds.
#[test]
fn notching_a_many_edged_cap_costs_a_few_arrangements_of_it() {
    let ratio = |b: Duration, k: Duration| b.as_secs_f64() / k.as_secs_f64().max(1e-9);
    let (edges, mut boolean, mut bulk) = measure(6);
    if boolean >= bulk * BUDGET {
        // One retry, keeping the better ratio, so a burst of preemption on
        // a loaded machine is not read as the cost of the operation.
        let (_, b, k) = measure(6);
        if ratio(b, k) < ratio(boolean, bulk) {
            (boolean, bulk) = (b, k);
        }
    }
    let ratio = ratio(boolean, bulk);
    assert!(
        boolean < bulk * BUDGET,
        "Subtract notching a cap of {edges} edges took {boolean:?} CPU, \
         {ratio:.0} times the {bulk:?} one bulk arrangement of that cap takes \
         (budget {BUDGET}): the cut faces are being arranged one segment at a time"
    );
}

#[test]
#[ignore = "timing report; run optimized with --ignored --nocapture"]
fn notch_scaling_times() {
    for n in [2usize, 3, 4, 6, 8] {
        let (edges, boolean, bulk) = measure(n);
        println!(
            "holes {:3} cap edges {edges:5} | subtract {boolean:?} | one bulk cap {bulk:?} | ratio {:.0}",
            n * n,
            boolean.as_secs_f64() / bulk.as_secs_f64().max(1e-9)
        );
    }
}
