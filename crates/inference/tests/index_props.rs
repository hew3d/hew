//! Property-based tests for the spatial index (DEVELOPMENT.md rule 3),
//! mirroring `crates/kernel/tests/props.rs`: over random scenes (solids
//! under random placements, plus guides, sketch and transient segments) and
//! random queries (rays, apertures, locks, constraint planes), the indexed
//! hot paths must return byte-for-byte the same results as the linear
//! reference scan (`resolve_linear` / `pick_face_linear`) — the index may
//! only prune, never decide. The scoped face pick (crate docs, *Occlusion*)
//! is held to the same bar under every face policy, and to the depth-sorted
//! hit list (`pick_face_hits_linear`) as its oracle.

use inference::{
    ApertureMode, Axis, FacePolicy, InferenceScene, PickRay, PickScope, SnapKind, SnapLock,
    SnapQuery, SnapWeights,
};
use kernel::trig;
use kernel::{Guide, InstanceId, Object, ObjectId, Plane, Point3, SketchId, Transform, Vec3};
use proptest::prelude::*;

/// Minimum |det| of the three edge vectors for a generated tetrahedron
/// (6x its volume), as in the kernel's own props: keeps every face far from
/// degenerate so `from_polygons` accepts it.
const MIN_TETRA_DET: f64 = 1.0;

/// Generation gate for usable ray directions (meters²). The engine itself
/// rejects degenerate directions via `normalized()`; this only keeps the
/// generator from wasting cases on them.
const MIN_RAY_LEN_SQ: f64 = 1e-6;

/// Aperture generation bounds, as log₁₀ of radians: log-uniform from
/// 1e-9 rad to 2.5 rad. The low decades reach the regime where the exact
/// cone test's `acos(depth/dist)` saturates (indexed/linear divergence
/// there needs aperture ≲ 3e-7 · depth — unreachable from the earlier
/// uniform 0.005..2.5 draw, which is fully contained in this range); the
/// top crosses FRAC_PI_2, so the "cone is the whole front half-space"
/// branch of the index still gets generated too.
const LOG10_APERTURE_MIN: f64 = -9.0;
const LOG10_APERTURE_MAX: f64 = 0.397_940_008_672_037_6; // log10(2.5)

fn arb_point(range: f64) -> impl Strategy<Value = Point3> {
    (-range..range, -range..range, -range..range).prop_map(|(x, y, z)| Point3::new(x, y, z))
}

/// A solid as polygon soup (positions + CCW face index loops), like the
/// kernel props' `Soup`.
type Soup = (Vec<Point3>, Vec<Vec<usize>>);

/// A solid as polygon soup: an axis-aligned box or a well-conditioned
/// tetrahedron (both accepted by `Object::from_polygons`).
fn arb_solid() -> impl Strategy<Value = Soup> {
    let boxes =
        (arb_point(20.0), (0.1..8.0f64, 0.1..8.0f64, 0.1..8.0f64)).prop_map(|(p, (dx, dy, dz))| {
            let (x, y, z) = (p.x, p.y, p.z);
            let vertices = vec![
                Point3::new(x, y, z),
                Point3::new(x + dx, y, z),
                Point3::new(x + dx, y + dy, z),
                Point3::new(x, y + dy, z),
                Point3::new(x, y, z + dz),
                Point3::new(x + dx, y, z + dz),
                Point3::new(x + dx, y + dy, z + dz),
                Point3::new(x, y + dy, z + dz),
            ];
            let faces = vec![
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ];
            (vertices, faces)
        });
    let tetras = (
        arb_point(20.0),
        arb_point(20.0),
        arb_point(20.0),
        arb_point(20.0),
    )
        .prop_filter_map("tetrahedron too close to degenerate", |(p0, p1, p2, p3)| {
            let det = (p1 - p0).cross(p2 - p0).dot(p3 - p0);
            if det.abs() < MIN_TETRA_DET {
                return None;
            }
            let vertices = if det > 0.0 {
                vec![p0, p1, p2, p3]
            } else {
                vec![p0, p1, p3, p2]
            };
            let faces = vec![vec![0, 2, 1], vec![0, 3, 2], vec![0, 1, 3], vec![1, 2, 3]];
            Some((vertices, faces))
        });
    prop_oneof![boxes, tetras]
}

/// A placement: scale (possibly non-uniform and possibly mirrored —
/// instance poses admit reflection, exercising the inverse-transpose plane
/// path in both orientations), then a rotation about a model axis, then a
/// translation.
fn arb_placement() -> impl Strategy<Value = Transform> {
    (
        (0.25..3.0f64, 0.25..3.0f64, 0.25..3.0f64),
        any::<bool>(),
        prop_oneof![Just(Axis::X), Just(Axis::Y), Just(Axis::Z)],
        0.0..std::f64::consts::TAU,
        arb_point(40.0),
    )
        .prop_map(|((sx, sy, sz), mirror, axis, angle, t)| {
            let sx = if mirror { -sx } else { sx };
            Transform::scale(Vec3::new(sx, sy, sz))
                .then(&Transform::rotation(axis.unit(), angle).expect("model axis is unit"))
                .then(&Transform::translation(t.to_vec()))
        })
}

fn arb_guide() -> impl Strategy<Value = Guide> {
    prop_oneof![
        (
            arb_point(30.0),
            prop_oneof![Just(Axis::X), Just(Axis::Y), Just(Axis::Z)]
        )
            .prop_map(|(origin, axis)| Guide::Line {
                origin,
                direction: axis.unit(),
                span: kernel::GuideSpan::INFINITE
            }),
        arb_point(30.0).prop_map(|position| Guide::Point { position }),
    ]
}

fn arb_segments() -> impl Strategy<Value = Vec<(Point3, Point3)>> {
    prop::collection::vec((arb_point(30.0), arb_point(30.0)), 0..4)
}

#[derive(Debug, Clone)]
struct SceneSpec {
    /// Each instanced solid either defines its own member (`share == false`)
    /// or re-places the previous entry's member (`share == true`), so the
    /// generated scenes cover both one-placement-per-member and the
    /// mechanism the index exists for: N poses walking ONE shared DefIndex.
    solids: Vec<(Soup, Transform, bool)>,
    guides: Vec<Guide>,
    sketch: Vec<(Point3, Point3)>,
    transient: Vec<(Point3, Point3)>,
}

fn arb_scene() -> impl Strategy<Value = SceneSpec> {
    (
        prop::collection::vec((arb_solid(), arb_placement(), any::<bool>()), 1..5),
        prop::collection::vec(arb_guide(), 0..3),
        arb_segments(),
        arb_segments(),
    )
        .prop_map(|(solids, guides, sketch, transient)| SceneSpec {
            solids,
            guides,
            sketch,
            transient,
        })
}

fn build_scene(spec: &SceneSpec) -> InferenceScene {
    let mut scene = InferenceScene::new();
    // Distinct member ids per defining solid (shared definition storage has
    // replace semantics per member — one label for different geometry would
    // silently collapse the scene to the last solid). Ids stay opaque labels
    // to the scene; a scratch slotmap mints them like the guide mint below.
    // A `share`-flagged solid instead adds another placement of the PREVIOUS
    // member (its own soup goes unused), so shared-DefIndex walks with
    // several independent poses get randomized coverage too.
    let mut member_mint: slotmap::SlotMap<ObjectId, ()> = slotmap::SlotMap::with_key();
    let mut last_member: Option<ObjectId> = None;
    for (i, ((positions, faces), placement, share)) in spec.solids.iter().enumerate() {
        if i == 0 {
            // One world object; the rest register as placements of definition
            // members.
            let object =
                Object::from_polygons(positions, faces).expect("generated solids are valid");
            scene.add_object(ObjectId::default(), &object, placement);
            continue;
        }
        let member = match last_member {
            Some(member) if *share => member,
            _ => {
                let object =
                    Object::from_polygons(positions, faces).expect("generated solids are valid");
                let member = member_mint.insert(());
                scene.set_def_member(member, &object);
                member
            }
        };
        scene.add_placement(InstanceId::default(), member, placement);
        last_member = Some(member);
    }
    // Distinct ids per guide (add_guide has replace semantics — a shared
    // id would keep only the last one, hiding every multi-guide code path,
    // including guide × guide intersections). Mint real ids from a scratch
    // Document, the same way the app does.
    let mut id_mint = kernel::Document::new();
    for guide in &spec.guides {
        let gid = match guide {
            Guide::Point { position } => id_mint.add_guide_point(*position),
            Guide::Line {
                origin, direction, ..
            } => id_mint.add_guide_line(*origin, *direction),
        }
        .expect("generated guides are finite");
        scene.add_guide(gid, guide);
    }
    let sketch_segs: Vec<(kernel::SketchEdgeId, Point3, Point3)> = spec
        .sketch
        .iter()
        .map(|&(a, b)| (kernel::SketchEdgeId::default(), a, b))
        .collect();
    scene.add_sketch(SketchId::default(), &sketch_segs);
    for &(a, b) in &spec.transient {
        scene.add_transient_segment(a, b);
    }
    scene
}

#[derive(Debug, Clone)]
struct QuerySpec {
    origin: Point3,
    target: Point3,
    aperture: f64,
    /// Cone (radians) or cylinder (meters) tolerance shape — randomized so
    /// this property covers the SAME indexed≡linear acceptance criterion for
    /// the parallel-projection prune (`Aabb::maybe_in_cylinder`) that it
    /// already covers for the perspective cone.
    aperture_mode: ApertureMode,
    anchor: Option<Point3>,
    lock: Option<SnapLock>,
    plane: Option<(Axis, f64)>,
    /// Per-kind snap gravity. Randomized (not pinned to the shipped profile)
    /// because a weight is what widens both the exact cone test AND the
    /// index's prune cone: if the two ever fall out of step — most obviously
    /// by boosting a kind `SnapWeights::max_indexed` forgets to account for —
    /// the indexed path throws away a candidate the linear reference keeps,
    /// and only a boosted-weight case can catch it.
    weights: SnapWeights,
}

/// Random gravity: the shipped profile, precision mode, or an arbitrary kind
/// boosted to an arbitrary weight (including the indexed kinds, which are the
/// ones that stress the prune).
fn arb_weights() -> impl Strategy<Value = SnapWeights> {
    prop_oneof![
        Just(SnapWeights::default()),
        Just(SnapWeights::uniform()),
        // Any kind, any weight.
        ((0..SnapKind::COUNT), 1.0..inference::GRAVITY_MAX)
            .prop_map(|(i, w)| { SnapWeights::default().with(SnapKind::ALL[i], w) }),
        // An arm dedicated to the kinds the index actually prunes for: these
        // are the only weights that can put the prune cone and the exact test
        // out of step, so they get their own share of the cases rather than
        // one-in-twelve of the arm above. This is breadth, not a guarantee —
        // whether a pruned candidate would also have WON is geometry-dependent,
        // so a broken `max_indexed` only trips this property some of the time.
        // The deterministic guard for that coupling is
        // `boosting_an_indexed_kind_still_matches_the_linear_reference` in
        // `inference_specs.rs`, which is built to fail every run.
        (
            prop_oneof![
                Just(SnapKind::Endpoint),
                Just(SnapKind::Midpoint),
                Just(SnapKind::OnEdge),
                Just(SnapKind::Intersection),
            ],
            1.0..inference::GRAVITY_MAX,
        )
            .prop_map(|(k, w)| SnapWeights::default().with(k, w)),
    ]
}

fn arb_query() -> impl Strategy<Value = QuerySpec> {
    (
        arb_point(60.0),
        arb_point(40.0),
        // Log-uniform (see LOG10_APERTURE_MIN/MAX): tiny saturation-window
        // apertures through past-FRAC_PI_2 half-space cones. Reused verbatim
        // as a world-radius range when `aperture_mode` draws `Cylinder` —
        // the same tiny-to-huge spread is exactly what stresses a radius
        // prune too (near-zero radius through radii dwarfing the scene).
        (LOG10_APERTURE_MIN..LOG10_APERTURE_MAX).prop_map(|e| trig::powf(10f64, e)),
        prop_oneof![Just(ApertureMode::Cone), Just(ApertureMode::Cylinder)],
        prop::option::of(arb_point(30.0)),
        prop::option::of(prop_oneof![
            Just(SnapLock::Axis(Axis::X)),
            Just(SnapLock::Axis(Axis::Y)),
            Just(SnapLock::Axis(Axis::Z)),
            Just(SnapLock::Direction(Vec3::new(1.0, 1.0, 0.0))),
        ]),
        prop::option::of((
            prop_oneof![Just(Axis::X), Just(Axis::Y), Just(Axis::Z)],
            -10.0..10.0f64,
        )),
        arb_weights(),
    )
        .prop_filter_map(
            "ray direction too short",
            |(origin, target, aperture, aperture_mode, anchor, lock, plane, weights)| {
                if (target - origin).length_squared() < MIN_RAY_LEN_SQ {
                    return None;
                }
                Some(QuerySpec {
                    origin,
                    target,
                    aperture,
                    aperture_mode,
                    anchor,
                    lock,
                    plane,
                    weights,
                })
            },
        )
}

fn to_query(spec: &QuerySpec) -> SnapQuery {
    SnapQuery {
        weights: spec.weights,
        ray: PickRay {
            origin: spec.origin,
            direction: spec.target - spec.origin,
        },
        anchor: spec.anchor,
        lock: spec.lock,
        aperture: spec.aperture,
        aperture_mode: spec.aperture_mode,
        constraint_plane: spec.plane.map(|(axis, offset)| {
            Plane::from_point_normal(Point3::ORIGIN + axis.unit() * offset, axis.unit())
                .expect("model axis is unit")
        }),
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

proptest! {
    /// The acceptance criterion for the spatial index: on any scene and any
    /// query, `resolve` (indexed) ≡ `resolve_linear` (full scan) and
    /// `pick_face` ≡ `pick_face_linear`, bit for bit.
    #[test]
    fn indexed_queries_equal_the_linear_reference(
        scene_spec in arb_scene(),
        query_spec in arb_query(),
    ) {
        let scene = build_scene(&scene_spec);
        let query = to_query(&query_spec);
        prop_assert_eq!(scene.resolve(&query), scene.resolve_linear(&query));
        prop_assert_eq!(
            scene.pick_face(&query.ray),
            scene.pick_face_linear(&query.ray)
        );
    }

    /// Equivalence must survive mutation + lazy rebuild: after removing the
    /// world object (index invalidated, then rebuilt on the next query),
    /// the indexed and linear answers still agree.
    #[test]
    fn equivalence_holds_after_invalidation(
        scene_spec in arb_scene(),
        query_spec in arb_query(),
    ) {
        let mut scene = build_scene(&scene_spec);
        let query = to_query(&query_spec);
        // Warm the index, mutate, then re-query: a stale index would show
        // up as a divergence from the linear reference.
        let _ = scene.resolve(&query);
        scene.remove_object(ObjectId::default());
        prop_assert_eq!(scene.resolve(&query), scene.resolve_linear(&query));
        prop_assert_eq!(
            scene.pick_face(&query.ray),
            scene.pick_face_linear(&query.ray)
        );
    }

    /// Equivalence must also survive idempotent removals on a warm index.
    /// Removing an id that may or may not be registered (single-solid specs
    /// register no instances, so the instance removal is a pure no-op there;
    /// the repeated object removal is a no-op always) must keep the indexed
    /// answers equal to the linear reference: a no-op removal changes no
    /// candidates and keeps the index, a real one invalidates it — getting
    /// either side wrong diverges here.
    #[test]
    fn equivalence_holds_after_idempotent_removal(
        scene_spec in arb_scene(),
        query_spec in arb_query(),
    ) {
        let mut scene = build_scene(&scene_spec);
        let query = to_query(&query_spec);
        let _ = scene.resolve(&query); // warm the index
        scene.remove_instance(InstanceId::default());
        prop_assert_eq!(scene.resolve(&query), scene.resolve_linear(&query));
        scene.remove_object(ObjectId::default());
        let _ = scene.resolve(&query); // warm again
        scene.remove_object(ObjectId::default()); // unknown now: no-op
        prop_assert_eq!(scene.resolve(&query), scene.resolve_linear(&query));
        prop_assert_eq!(
            scene.pick_face(&query.ray),
            scene.pick_face_linear(&query.ray)
        );
    }
}

/// The face policies the scoped-pick properties sweep.
const SCOPE_POLICIES: [FacePolicy; 3] = [
    FacePolicy::Opaque,
    FacePolicy::SeeThrough,
    FacePolicy::Absent,
];

/// What the scoped pick must return: nothing under `Absent`; under
/// `Opaque` or `SeeThrough` with a scope, the first depth-sorted hit whose
/// owner is in it, else the first hit; otherwise the first hit.
fn scoped_oracle(
    scene: &InferenceScene,
    ray: &PickRay,
    policy: FacePolicy,
    scope: Option<&PickScope>,
) -> Option<(inference::SnapSource, f64)> {
    let hits = scene.pick_face_hits_linear(ray);
    match (policy, scope) {
        (FacePolicy::Absent, _) => None,
        (FacePolicy::Opaque | FacePolicy::SeeThrough, Some(scope)) => hits
            .iter()
            .find(|(s, _)| s.in_scope(scope))
            .or(hits.first())
            .copied(),
        _ => hits.first().copied(),
    }
}

proptest! {
    /// The scoped face pick: indexed ≡ linear, bit for bit, under every
    /// policy with and without a scope; and both equal the oracle over the
    /// depth-sorted hit list. Rays aim at a chosen solid (with a random
    /// eye), so most cases cross several owners; the scope names a random
    /// subset of owners, sometimes padded with stale ids.
    #[test]
    fn the_scoped_pick_is_the_first_in_scope_hit_else_the_first_hit(
        scene_spec in arb_scene(),
        eye in arb_point(60.0),
        aim_at in any::<prop::sample::Index>(),
        jitter in arb_point(0.5),
        picks in prop::collection::vec(any::<bool>(), 5),
        stale in any::<bool>(),
        scoped in any::<bool>(),
    ) {
        let (mut scene, owners, aims) = build_owned_scene(&scene_spec);
        let target = aims[aim_at.index(aims.len())] + jitter.to_vec();
        prop_assume!((target - eye).length_squared() >= MIN_RAY_LEN_SQ);
        let ray = PickRay { origin: eye, direction: target - eye };
        let scope = scoped.then(|| {
            let mut scope = PickScope::default();
            for (&(object, instance), &pick) in owners.iter().zip(&picks) {
                if !pick {
                    continue;
                }
                match instance {
                    Some(i) => { scope.instances.insert(i); }
                    None => { scope.objects.insert(object); }
                }
            }
            if stale {
                // Keys past every minted one name nothing in the scene.
                let mut o: slotmap::SlotMap<ObjectId, ()> = slotmap::SlotMap::with_key();
                let mut i: slotmap::SlotMap<InstanceId, ()> = slotmap::SlotMap::with_key();
                let mut last = (o.insert(()), i.insert(()));
                for _ in 0..16 {
                    last = (o.insert(()), i.insert(()));
                }
                scope.objects.insert(last.0);
                scope.instances.insert(last.1);
            }
            scope
        });
        scene.set_pick_scope(scope.clone());
        for policy in SCOPE_POLICIES {
            scene.set_face_policy(policy);
            let want = scoped_oracle(&scene, &ray, policy, scope.as_ref());
            prop_assert_eq!(scene.pick_face(&ray), want, "{:?} indexed", policy);
            prop_assert_eq!(scene.pick_face_linear(&ray), want, "{:?} linear", policy);
            // Nothing in scope under the ray: the unscoped pick, exactly.
            if want.is_none_or(|(s, _)| scope.as_ref().is_none_or(|sc| !s.in_scope(sc))) {
                let mut bare = scene.clone();
                bare.set_pick_scope(None);
                prop_assert_eq!(bare.pick_face(&ray), want, "{:?} unscoped", policy);
            }
        }
    }
}

/// A scene for the scoped-pick property: every solid its own owner (world
/// objects and placements alike carry distinct ids, so a scope can name any
/// subset), with `share`-flagged placements re-placing the previous member
/// as sibling placements do. Returns the scene, each solid's owner as a
/// scope entry, and each solid's world-space centroid to aim at.
#[allow(clippy::type_complexity)]
fn build_owned_scene(
    spec: &SceneSpec,
) -> (
    InferenceScene,
    Vec<(ObjectId, Option<InstanceId>)>,
    Vec<Point3>,
) {
    let mut scene = InferenceScene::new();
    let mut objects: slotmap::SlotMap<ObjectId, ()> = slotmap::SlotMap::with_key();
    let mut instances: slotmap::SlotMap<InstanceId, ()> = slotmap::SlotMap::with_key();
    let mut owners = Vec::new();
    let mut aims = Vec::new();
    // The previous member and its definition-space centroid.
    let mut last_member: Option<(ObjectId, Point3)> = None;
    for (i, ((positions, faces), placement, share)) in spec.solids.iter().enumerate() {
        let object = Object::from_polygons(positions, faces).expect("generated solids are valid");
        let sum = positions.iter().fold(Vec3::ZERO, |acc, p| acc + p.to_vec());
        let centroid = Point3::ORIGIN + sum * (1.0 / positions.len() as f64);
        // Even slots: world objects; odd slots: placements.
        if i % 2 == 0 {
            let id = objects.insert(());
            scene.add_object(id, &object, placement);
            owners.push((id, None));
            aims.push(placement.apply_point(centroid));
            continue;
        }
        let (member, local_centroid) = match last_member {
            Some(prev) if *share => prev,
            _ => {
                let member = objects.insert(());
                scene.set_def_member(member, &object);
                (member, centroid)
            }
        };
        let instance = instances.insert(());
        scene.add_placement(instance, member, placement);
        owners.push((member, Some(instance)));
        aims.push(placement.apply_point(local_centroid));
        last_member = Some((member, local_centroid));
    }
    (scene, owners, aims)
}

/// Deterministic indexed/linear parity at REAL guide crossings. The random
/// generators essentially never place a guide exactly through a segment
/// (POINT_MERGE is 1e-9 against meter-scale draws), so the property test
/// above cannot reach the Intersection candidate path — this spec pins it:
/// guide × object edge, guide × sketch segment, and guide × guide must all
/// snap as Intersection at the crossing, identically on both paths.
#[test]
fn intersection_snaps_agree_between_indexed_and_linear_paths() {
    let mut scene = InferenceScene::new();

    // Unit cube at the origin.
    let vertices = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(1.0, 1.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ];
    let faces: Vec<Vec<usize>> = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![2, 3, 7, 6],
        vec![1, 2, 6, 5],
        vec![0, 4, 7, 3],
    ];
    let cube = Object::from_polygons(&vertices, &faces).expect("cube");
    scene.add_object(ObjectId::default(), &cube, &Transform::IDENTITY);

    // A sketch segment on the ground, away from the cube.
    scene.add_sketch(
        SketchId::default(),
        &[(
            kernel::SketchEdgeId::default(),
            Point3::new(0.0, 3.0, 0.0),
            Point3::new(2.0, 3.0, 0.0),
        )],
    );

    // Guides minted with distinct ids: one through the cube's top-front
    // edge, one through the sketch segment, one crossing the second guide.
    let mut id_mint = kernel::Document::new();
    let mut add_line = |scene: &mut InferenceScene, origin: Point3, direction: Vec3| {
        let gid = id_mint
            .add_guide_line(origin, direction)
            .expect("finite guide");
        scene.add_guide(
            gid,
            &Guide::Line {
                origin,
                direction,
                span: kernel::GuideSpan::INFINITE,
            },
        );
    };
    add_line(
        &mut scene,
        Point3::new(0.25, -5.0, 1.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    add_line(
        &mut scene,
        Point3::new(0.7, -5.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    add_line(
        &mut scene,
        Point3::new(-5.0, 3.5, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
    );

    let crossings = [
        (Point3::new(0.25, 0.0, 1.0), "guide x cube edge"),
        (Point3::new(0.7, 3.0, 0.0), "guide x sketch segment"),
        (Point3::new(0.7, 3.5, 0.0), "guide x guide"),
    ];
    for (p, what) in crossings {
        let query = SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay {
                origin: Point3::new(p.x, p.y, p.z + 5.0),
                direction: Vec3::new(0.0, 0.0, -1.0),
            },
            anchor: None,
            lock: None,
            aperture: 0.01,
            aperture_mode: ApertureMode::Cone,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        };
        let indexed = scene.resolve(&query);
        let linear = scene.resolve_linear(&query);
        assert_eq!(indexed, linear, "indexed/linear parity at {what}");
        let snap = indexed.unwrap_or_else(|| panic!("{what} snaps"));
        assert_eq!(
            snap.kind,
            inference::SnapKind::Intersection,
            "{what} snaps as Intersection"
        );
        assert!(
            (snap.position - p).length() < 1e-9,
            "{what} lands on the crossing"
        );
    }
}

/// A box on a coarse integer grid: such boxes share corners, edges and
/// faces all the time, so equal candidates tie and their order decides.
fn arb_grid_box() -> impl Strategy<Value = Soup> {
    ((0..4i32, 0..4i32, 0..3i32), (1..3i32, 1..3i32, 1..3i32)).prop_map(|(p, d)| {
        let at = |x: i32, y: i32, z: i32| Point3::new(f64::from(x), f64::from(y), f64::from(z));
        let ((x, y, z), (dx, dy, dz)) = (p, d);
        let vertices = vec![
            at(x, y, z),
            at(x + dx, y, z),
            at(x + dx, y + dy, z),
            at(x, y + dy, z),
            at(x, y, z + dz),
            at(x + dx, y, z + dz),
            at(x + dx, y + dy, z + dz),
            at(x, y + dy, z + dz),
        ];
        let faces = vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        (vertices, faces)
    })
}

/// What a session does to a document's world solids between two queries.
#[derive(Debug, Clone, Copy)]
enum WorldEdit {
    /// The object changed: it registers again.
    Again(usize),
    Remove(usize),
    /// Everything registers afresh, as a visibility change does.
    Rebuild,
}

proptest! {
    /// Registering a world object deferred changes no answer: every snap
    /// and pick is the one eager registration gives, bit for bit and ties
    /// included, among placed members, through edits, and under every face
    /// policy.
    #[test]
    fn deferred_world_objects_answer_as_eager_ones_do(
        soups in prop::collection::vec(prop_oneof![3 => arb_grid_box(), 1 => arb_solid()], 1..6),
        placed in prop::collection::vec((arb_grid_box(), 0..3i32), 0..3),
        edits in prop::collection::vec(prop_oneof![
            (0..6usize).prop_map(WorldEdit::Again),
            (0..6usize).prop_map(WorldEdit::Remove),
            Just(WorldEdit::Rebuild),
        ], 0..4),
        target in (0..5i32, 0..5i32, 0..5i32),
        eye in arb_point(30.0),
        jitter in arb_point(0.05),
        query_spec in arb_query(),
    ) {
        let mut ids: slotmap::SlotMap<ObjectId, ()> = slotmap::SlotMap::with_key();
        let mut iids: slotmap::SlotMap<InstanceId, ()> = slotmap::SlotMap::with_key();
        let build = |(p, f): &Soup| Object::from_polygons(p, f).expect("generated solids are valid");
        let world: Vec<(ObjectId, Object)> =
            soups.iter().map(|s| (ids.insert(()), build(s))).collect();
        let members: Vec<(ObjectId, InstanceId, Object, Transform)> = placed
            .iter()
            .map(|(s, dx)| {
                let shift = Transform::translation(Vec3::new(f64::from(*dx), 0.0, 0.0));
                (ids.insert(()), iids.insert(()), build(s), shift)
            })
            .collect();
        let source = |id: ObjectId| {
            let own = world.iter().map(|(i, o)| (*i, o));
            own.chain(members.iter().map(|(i, _, o, _)| (*i, o)))
                .find(|(i, _)| *i == id)
                .map(|(_, o)| o)
        };
        let target = Point3::new(f64::from(target.0), f64::from(target.1), f64::from(target.2));
        let aimed = target + jitter.to_vec() - eye;
        prop_assume!(aimed.length_squared() >= MIN_RAY_LEN_SQ);
        let free = to_query(&query_spec);
        let aimed = SnapQuery { ray: PickRay { origin: eye, direction: aimed }, ..to_query(&query_spec) };

        let mut scenes = [InferenceScene::new(), InferenceScene::new()];
        let add = |scene: &mut InferenceScene, deferred: bool, i: usize| {
            let (id, object) = &world[i];
            if deferred {
                scene.add_object_deferred(*id, object);
            } else {
                scene.add_object(*id, object, &Transform::IDENTITY);
            }
        };
        let all = |scene: &mut InferenceScene, deferred: bool| {
            for i in 0..world.len() {
                add(scene, deferred, i);
            }
            for (member, instance, object, pose) in &members {
                scene.set_def_member(*member, object);
                scene.add_placement(*instance, *member, pose);
            }
        };
        for (scene, deferred) in scenes.iter_mut().zip([false, true]) {
            all(scene, deferred);
        }
        let agree = |scenes: &mut [InferenceScene; 2]| -> Result<(), TestCaseError> {
            for policy in SCOPE_POLICIES {
                for scene in scenes.iter_mut() {
                    scene.set_face_policy(policy);
                }
                let [eager, deferred] = &*scenes;
                for q in [&free, &aimed] {
                    prop_assert_eq!(
                        deferred.resolve_from(q, &source),
                        eager.resolve_from(q, &source),
                        "{:?}", policy
                    );
                    prop_assert_eq!(
                        deferred.pick_face_from(&q.ray, &source),
                        eager.pick_face_from(&q.ray, &source),
                        "{:?}", policy
                    );
                }
            }
            Ok(())
        };
        agree(&mut scenes)?;
        for edit in edits {
            for (scene, deferred) in scenes.iter_mut().zip([false, true]) {
                match edit {
                    WorldEdit::Again(i) => add(scene, deferred, i % world.len()),
                    WorldEdit::Remove(i) => scene.remove_object(world[i % world.len()].0),
                    WorldEdit::Rebuild => {
                        scene.clear_solids();
                        all(scene, deferred);
                    }
                }
            }
            agree(&mut scenes)?;
        }
    }
}
