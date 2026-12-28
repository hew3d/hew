//! Named tolerance constants (DEVELOPMENT.md rule 6).
//!
//! All kernel lengths are f64 meters. This module is the only place an
//! epsilon literal may appear; everything else refers to these by name.

/// Two points closer than this are considered coincident (meters).
pub const POINT_MERGE: f64 = 1e-9;

/// A blend that Push/Pull would leave smaller than this is removed
/// (meters). Equal to `MIN_FILLET_SIZE` in `app/src/tools/filletMath.ts`,
/// the floor the Fillet tool applies to its own sizes, so the two tools
/// agree.
pub const BLEND_KEEP_MIN: f64 = 1e-6;

/// Maximum distance from a face's plane for a vertex to count as lying on it
/// (meters).
pub const PLANE_DIST: f64 = 1e-9;

/// Planarity tolerance for faces built from *imported* foreign geometry
/// (meters). COLLADA/SketchUp coordinates are f32, so a face the user drew flat
/// arrives up to ~1e-4 m off its best-fit plane purely from single-precision
/// quantization — far past [`PLANE_DIST`]'s nanometer gate, which is meant for
/// f64 geometry built by exact kernel construction. This wider gate accepts such
/// faces as the single planar polygon they represent (preserving editability)
/// while still rejecting genuinely warped surfaces (centimeter-scale and up).
/// Import-only: native ops and booleans keep [`PLANE_DIST`].
pub const IMPORT_PLANE_DIST: f64 = 1e-3;

/// The grid `hew.query.signature` rounds vertex coordinates to (meters):
/// 1 µm, in the part's own frame.
pub const SIGNATURE_QUANTUM: f64 = 1e-6;

/// How far apart, on each world axis, a posed vertex of a linked set and
/// the joiner's matching vertex may be for `Document::join_linked` to
/// accept the pose (meters). Two vertices the signature rounds into the
/// same 1 µm cell of a rotated frame can sit up to √3 µm apart along a
/// world axis, so the check allows two quanta: anything the signature
/// calls identical passes, and a pose off by a visible amount does not.
pub const LINK_POSE_MATCH: f64 = 2.0 * SIGNATURE_QUANTUM;

/// Vectors shorter than this cannot be meaningfully normalized (meters).
pub const NORMALIZE_MIN_LENGTH: f64 = 1e-12;

/// The shortest edge a ring under the area cutoff may have and still give a
/// face of an imported object its plane (meters;
/// `serialize::outer_ring_plane`): ten times [`POINT_MERGE`]. Far above the rounding of any coordinate Hew models at
/// (2e-12 m at 10 km), so the ring's shape, and the verdict, do not depend
/// on where it sits.
pub const SMALL_RING_MIN_EDGE: f64 = 10.0 * POINT_MERGE;

/// How far from a sliver a ring under the area cutoff must be to give a face
/// its plane (dimensionless; `serialize::outer_ring_plane`): its Newell
/// vector (twice its area, taken about its own first vertex) must be at
/// least this times its perimeter squared — a triangle at least a
/// millionth as tall as it is wide.
pub const SMALL_RING_MIN_SHAPE: f64 = 1e-6;

/// The narrowest face that keeps a plane when its area alone is too small
/// (meters; [`POINT_MERGE`] × 10).
///
/// `math::Plane::from_polygon` accepts a ring whose Newell vector (twice
/// its area) reaches [`NORMALIZE_MIN_LENGTH`], and otherwise one whose
/// width (the Newell length over half the perimeter: a triangle's height
/// over its long side, a strip's short side) reaches this. The area floor
/// alone refused every face under about a micron square however well its
/// plane was known, so a cut passing a fraction of a micron from a mesh
/// vertex could not be kept. Width is a property of the ring alone, so the
/// builder, the validator and the file loader agree on it by construction.
///
/// Why ten nanometers: a vertex may sit [`PLANE_DIST`] off its face's
/// plane, and on a strip of width `w` that much noise tilts the Newell
/// normal by about `PLANE_DIST / w`. At 10 nm the worst case is 0.1 rad, so
/// the normal cannot flip or turn sideways (which would leave the face
/// impossible to triangulate for display); near 1 nm it could.
///
/// This is what may exist, not what a cut leaves: a boolean tidies away
/// the pieces of its own cut narrower than [`FEATURE_MIN`].
pub const MIN_FACE_WIDTH: f64 = 10.0 * POINT_MERGE;

/// Nothing narrower than this is a feature (meters; 0.1 µm): the narrowest
/// face a boolean leaves from its own cut.
///
/// A cut through a dense mesh leaves slivers at every size down to the
/// merge distance where it passes near a vertex. Points merge at
/// [`POINT_MERGE`] and a face needs [`MIN_FACE_WIDTH`] to keep a stable
/// plane, so a piece between the two is distinct but cannot be kept, and
/// lowering the width floor cannot close that gap while vertices may sit
/// [`PLANE_DIST`] off their planes. The boolean closes it from the other
/// side: it welds the points of its cut around any face it made narrower
/// than this, moving nothing farther than [`TIDY_REACH`], and reports what
/// it merged (`ops::BooleanTidy`; DEVELOPMENT.md rule 4).
///
/// Why 0.1 µm, and absolute: it is a thousand times below what an eye
/// resolves (about 100 µm), hundreds of times below the finest
/// resin-printer pixel, ten times below the 1 µm grid an STL written to
/// three decimals of a millimeter sits on (and below
/// [`SIGNATURE_QUANTUM`]), and about half of what visible light can
/// resolve. The reason is physical, so it does not scale with the model: a
/// relative tolerance would make the same cut behave differently after the
/// object is scaled or moved beside something large. It is ten times
/// [`MIN_FACE_WIDTH`] on purpose, so a face a boolean leaves at this width
/// cannot drift under the validity floor through rounding or a later
/// transform. Faces between the two stay legal everywhere else (a file
/// holding one opens, a scale making one succeeds); a boolean neither
/// preserves them through its cut nor manufactures them.
pub const FEATURE_MIN: f64 = 1e-7;

/// The farthest the boolean's tidy moves any point (meters;
/// [`FEATURE_MIN`] × 2): a cut point welds to an anchor no farther than
/// this, and anchors never move, so clusters cannot chain along a strip.
pub const TIDY_REACH: f64 = 2.0 * FEATURE_MIN;

/// The most a face of a boolean's second operand may part from the plane of
/// a face of the first, anywhere on their overlap, and still be moved onto
/// it (meters; [`PLANE_DIST`] × 10).
///
/// Faces that cross at a few nanoradians stay within nanometers of each
/// other, and the line where they cross is known no better than rounding
/// over that angle, so the arrangement can take them neither as coplanar
/// nor as crossing. The failures measured part by up to 5 nm; twice that
/// covers them. The planes must also meet over the overlap: parallel faces
/// this far apart are left as they are.
pub const COPLANAR_SNAP: f64 = 10.0 * PLANE_DIST;

/// Two unit normals whose difference is shorter than this are considered the
/// same direction (dimensionless).
pub const NORMAL_DIRECTION: f64 = 1e-9;

/// Largest difference between two unit normals (dimensionless; a chord of
/// the unit circle, here `2·sin(20°)`, a 40° angle) for which an edge where
/// a rolling-ball fillet's facet strip meets a face outside the fillet still
/// counts as the fillet's tangent rail (`Object::edge_smoothness`). The
/// strip's facets are flat and unclaimed, so at the rail a facet's normal
/// leans off the true tangent by up to half a segment step, which a swept
/// ball's widest sweep at the fewest segments brings near this. The strip's
/// end caps meet the faces they stop against at about a right angle, far
/// past it, and stay creases.
pub const BLEND_RAIL_NORMAL: f64 = 0.684_040_286_651_337_4;

/// The sine of the largest angle between two claimed faces' outward
/// normals at a refused blend vertex for them to count as meeting flush
/// there (`BlendError::BlendFacesFlush`, D-234): 2°, well under any corner
/// a ball could not roll into for another reason, and above the error of a
/// claimed surface's normal evaluated at a faceted vertex.
pub const BLEND_FLUSH_SIN: f64 = 0.034_899_496_702_500_97;

/// The allowance for a fillet strip that claims its surface (a torus or
/// cylinder piece; dimensionless, `2·sin(0.5°)`, a 1° angle), measured
/// ACROSS the edge: the strip's claimed normal against the neighbor's facet
/// plane, each with its component along the edge removed. The strip rolls on
/// the neighbor's flat facets, so where the neighbor claims a curved surface
/// (a revolved dome's sphere) the claimed normals differ by facet error, but
/// that error turns about the edge's own direction; across it the strip
/// meets the facet within a few hundredths of a degree (about 0.2° on a
/// 4 × 24 dome). A crease a later cut or a side face makes runs across the
/// edge and stays a crease down to 1°.
pub const BLEND_CLAIMED_RAIL_NORMAL: f64 = 0.017_453_070_996_747_87;

/// Maximum ratio of an offset miter join's vertex displacement to the
/// offset distance (dimensionless) — the classic 2D stroke miter limit,
/// applied by `offset::offset_loop`.
///
/// A uniform boundary offset moves every EDGE by exactly `|d|`, but a miter
/// VERTEX moves `d / sin(θ/2)` for interior angle θ: as a corner sharpens
/// toward a needle, the join point runs away unboundedly (a 1° dart offsets
/// its tip ~115·|d|; ~1e7·|d| is reachable), producing a loop that passes
/// every simplicity/winding check while being geometrically absurd for a
/// "uniform band" — so the offset REFUSES typed past this ratio rather than
/// emit it (rule 4's posture: a typed refusal, never a silently wrong Ok).
///
/// 20 admits every corner with interior angle ≳ 5.7° (2·asin(1/20)): a 15°
/// corner's ratio is 1/sin(7.5°) ≈ 7.7 and a 30° corner's ≈ 3.9, both
/// comfortably inside — deliberately far more permissive than the
/// stroke-rendering defaults (SVG miterlimit 4, PostScript 10), because a
/// sharp hand-drawn dart is legitimate CAD geometry; only the needle regime
/// whose miter dwarfs the requested distance is refused.
pub const OFFSET_MITER_LIMIT: f64 = 20.0;

/// Guard band for the inference index's pick-cone node test (dimensionless).
///
/// The exact per-candidate test (`cone_test` in the inference crate) accepts
/// a candidate when `acos(depth / dist) <= aperture`, where `depth` (a dot
/// product) and `dist` (a square-rooted squared length) round independently.
/// The computed cosine therefore carries a few ulps of absolute error —
/// bounded by e ≈ 8 · 2⁻⁵³ ≈ 9e-16 across the dot product, squared length,
/// square root, division, and acos. Because cos θ ≈ 1 − θ²/2 near zero,
/// that error is √-amplified in angle: candidates up to
/// √(a² + 2e) − a ≤ √(2e) ≈ 4.2e-8 rad *outside* the true cone of
/// half-angle `a` can pass (when the quotient rounds to exactly 1.0 the
/// computed angle saturates to 0 and passes ANY aperture). Away from zero
/// the same cosine error inflates the admitted cone's tangent by at most a
/// factor of 1 + e/(sin²a · cos a) ≤ 1 + e/CONE_SLACK for every aperture at
/// least CONE_SLACK short of π/2.
///
/// A conservative box-vs-cone test must therefore admit a band outside the
/// mathematically exact cone: `CONE_SLACK · depth` of extra lateral radius
/// plus a `(1 + CONE_SLACK)` factor on the tangent dominates both regimes,
/// provided cone pruning is disabled for apertures within CONE_SLACK of
/// π/2. 1e-7 (≈ 6.7 · √(f64::EPSILON)) leaves ≥ 2× margin over the
/// 4.2e-8 rad saturation bound and ≥ 10× over the multiplicative bound.
pub const CONE_SLACK: f64 = 1e-7;

/// Smallest sine of the angle between an edge and a face's plane at which
/// the inference layer offers the point where the edge passes through the
/// face (dimensionless).
///
/// The crossing point is `a + (b − a) · da / (da − db)` from the endpoints'
/// signed plane distances, and `|da − db|` is the edge's length times this
/// sine. Each distance carries rounding of order ε · X for coordinates of
/// magnitude X (the plane's offset is one f64), so the point's error along
/// the edge is about ε · X / sine. Below this sine the edge lies in the
/// plane for every practical purpose — an edge 1 m long whose ends are a
/// few nanometres either side of the plane, as a transform chain or a
/// quantized import leaves a flush panel's edge — and the "crossing" is an
/// arbitrary point along it, which must not be offered as a snap. At 1e-6
/// (a fifth of an arc second) the error bound is ε · X / 1e-6, about a
/// tenth of a nanometre at metre scale and some 20 µm at 100 km, and no edge a
/// person draws through a face is anywhere near it.
pub const EDGE_FACE_GRAZING_SINE: f64 = 1e-6;

/// Smallest sine of the angle between two faces' planes at which the
/// inference layer offers the line where the faces meet (dimensionless).
///
/// Two planes meet along the line `p + t · (n₁ × n₂)`, and `|n₁ × n₂|` is
/// this sine. A point of the line is recovered from the planes' offsets
/// divided by that sine squared, so each offset's rounding (of order ε · X
/// for coordinates of magnitude X) moves the line across the faces by about
/// ε · X / sine. Below this sine the planes are parallel for every practical
/// purpose — two faces a quantized import or a transform chain left a few
/// nanoradians from coplanar — and the "line" is an arbitrary stripe of
/// either face, which must not be offered as a snap. The same figure as
/// [`EDGE_FACE_GRAZING_SINE`] for the same reason: at 1e-6 the error bound
/// is a tenth of a nanometre at metre scale, and no two faces a person
/// builds to meet are anywhere near it.
pub const FACE_MEETING_PARALLEL_SINE: f64 = 1e-6;

/// Relative depth skin for snap-occlusion culling in the inference layer
/// (dimensionless fraction). When deciding whether an opaque face hides a snap
/// candidate, a face counts as an occluder only if it lies at least this
/// fraction nearer than the candidate along the ray *to that candidate*. This
/// keeps a candidate's own (coplanar) face — and faces sharing its edge — from
/// self-occluding it, robustly across the full range of scene scales (a fixed
/// absolute skin would misbehave on very large or very small models).
pub const OCCLUSION_REL: f64 = 1e-6;

/// Maximum miter elongation at a Follow Me path joint (dimensionless).
///
/// At a joint turning by angle θ, the profile ring is carried onto the
/// bisector plane by projecting along the incoming segment; every projected
/// displacement is stretched by the classic stroke miter ratio
/// `1 / cos(θ/2)`. As θ approaches a reversal (θ → 180°) that ratio
/// diverges: a joint only 1e-3 rad short of doubling back stretches ~2000×,
/// committing a "valid" watertight solid whose miter spike is thousands of
/// times the model's own scale — geometrically absurd, yet caught by
/// nothing structural (the spike is manifold, and the advance check bounds
/// only the compressed inner side of a bend, never the stretched outer
/// side).
///
/// A joint whose ratio would exceed this limit refuses as
/// `FollowMeError::PathReverses` — a near-reversal is the same physical
/// configuration as an exact reversal, approached in the limit. 8 admits
/// every ordinary bend with wide margin (a 90° turn stretches 1.41×, 135°
/// stretches 2.61×, even 150° only 3.86×) while refusing joints within
/// ~14° of a full reversal, where no usefully bounded miter exists
/// (the follow-me design §3).
pub const FOLLOW_ME_MITER_LIMIT: f64 = 8.0;

/// Maximum deviation from unit length or from exact perpendicularity a
/// candidate drawing-axes basis vector may carry and still count as
/// orthonormal (dimensionless; `crate::axes::AxesFrame`).
///
/// Matches [`NORMAL_DIRECTION`]'s magnitude (two unit directions differing by
/// less than this are the same direction): the tool-parity axes tool builds
/// its candidate frame the same way — normalizing clicked/snapped directions
/// in f64 — so the same few-ULP budget applies. Loose enough to admit any
/// frame built from genuinely orthogonal input, tight enough to reject a
/// frame that is only approximately orthonormal (rule 4: refused, never
/// silently re-orthonormalized).
pub const AXES_ORTHONORMAL: f64 = 1e-9;

/// Scene camera drift, position components (meters): the eye and target of
/// the live camera must each sit within this of a Scene's captured camera
/// for the Scene to count as still matching (docs/design/scenes.md §3.1).
/// A tween landing or an orbit-and-return leaves float noise far below this;
/// a deliberate move is far above it.
pub const SCENE_CAMERA_POSITION: f64 = 1e-4;

/// Scene camera drift, direction components (dimensionless): the `up`
/// vector's tolerance under the same test.
pub const SCENE_CAMERA_DIRECTION: f64 = 1e-4;

/// Scene camera drift, field of view (degrees).
pub const SCENE_CAMERA_FOV_DEG: f64 = 1e-2;

/// Section-plane normal unit-length tolerance (dimensionless): a stored or
/// supplied normal whose length is further than this from 1 is refused, not
/// renormalized (rule 4). Looser than [`AXES_ORTHONORMAL`] because the
/// normal originates in the app's double-precision normalization of a face
/// normal, not in exact kernel construction.
pub const SECTION_NORMAL_UNIT: f64 = 1e-6;

/// Agreement required between a blend's current faces and a forward re-blend
/// of its measured section before removal or resize may act: looser than
/// [`POINT_MERGE`] because the comparison spans a restore and a re-blend,
/// each with its own rounding; far below any visible or printable size.
pub const BLEND_VERIFY: f64 = 1e-7;

/// Coplanarity gate used when regrouping triangles into polygons after a
/// deformation (`planarize`). Equal to [`PLANE_DIST`]; named for intent.
pub const PLANARIZE_COPLANAR: f64 = PLANE_DIST;

/// How near a Loft rail must pass to a profile vertex to touch it: looser
/// than [`POINT_MERGE`] because a rail is a separate drawing snapped to each
/// profile, and one drawn and then offset or rotated may drift further.
pub const LOFT_RAIL_TOUCH: f64 = 1e-6;

/// How far a swept blend's rail point may sit off a facet edge or seam and
/// still be moved onto it exactly (meters; [`POINT_MERGE`] × 1e3, the "D-55
/// slack"). The station solve leaves rail points nanometers off the edges
/// they belong on; this is wider than that noise, far below any visible size.
pub const SWEPT_SLACK: f64 = POINT_MERGE * 1e3;

/// How far a swept blend's rail point may sit off a facet's plane (or a rail
/// off its seam segment) and still count as on it (meters; [`PLANE_DIST`] ×
/// 1e3). The plane analogue of [`SWEPT_SLACK`].
pub const SWEPT_PLANE_SLACK: f64 = PLANE_DIST * 1e3;

/// Fraction of an object's `planarity_tol` within which two swept-blend
/// points on imported (f32-noisy) facets are the same point (dimensionless).
pub const IMPORT_MERGE_REL: f64 = 1e-4;

/// Residual (meters) at or below which a swept-blend ball counts as touching
/// both side surfaces at its solved center.
pub const BLEND_CONTACT_RESIDUAL: f64 = 1e-13;

/// Residual (meters) at or below which the Newton solve of a ball corner
/// against two surfaces stops.
pub const BLEND_CORNER_RESIDUAL: f64 = 1e-14;

/// First step (meters) of the search along a facet line for where the second
/// side is touched too; it doubles until it brackets the crossing.
pub const BLEND_BRACKET_START: f64 = 1e-9;

/// How far (meters) the corner ball found by bisection may lie from the one
/// solved from the three facet planes before the corner is refused.
pub const BLEND_CORNER_AGREE: f64 = 1e-6;

/// The smallest blend size the limit search tries, as a fraction of the
/// requested size (dimensionless).
pub const BLEND_LIMIT_FLOOR_REL: f64 = 1e-6;

/// Two seam angles closer than this (radians) are the same seam when a
/// blend is restored.
pub const BLEND_SEAM_ANGLE: f64 = 1e-9;

/// How far the dot product of a strip facet's rail edge and the candidate
/// edge may fall short of 1 for them to count as parallel (dimensionless;
/// flat strips and rims, whose chords are exactly homothetic).
pub const BLEND_RAIL_PARALLEL_DEFECT: f64 = 1e-9;

/// How far, as a fraction of the chain's length, a radius handle may land
/// past or short of a chain end and still mean that end (dimensionless).
/// The Fillet tool measures its chain from segments that crossed the wasm
/// boundary in single precision, so an end handle it places at "the end"
/// arrives within about 1e-7 of it; 1e-6 covers that with margin and is
/// still far below any handle a person would place on purpose.
pub const BLEND_HANDLE_END_SLACK: f64 = 1e-6;

/// Least dot product of a rail edge and the candidate edge to count as
/// parallel on a tapered (cone) strip (dimensionless).
pub const BLEND_RAIL_PARALLEL_TAPERED: f64 = 0.99;

/// Cross-product tolerance (dimensionless in the profile's own units) of the
/// segment-meets-segment test on a custom blend profile.
pub const PROFILE_SEGMENT_EPS: f64 = 1e-12;

/// Smallest arc radius (profile units) a custom blend profile may have.
pub const PROFILE_ARC_MIN_RADIUS: f64 = 1e-6;

/// Relative difference of an arc's start and end radii a custom blend
/// profile tolerates (dimensionless).
pub const PROFILE_ARC_RADIUS_REL: f64 = 1e-9;

/// How far a custom blend profile's last point may lie from its closing
/// point on the axis (profile units).
pub const PROFILE_CLOSURE: f64 = 1e-12;

/// How far a custom blend profile's samples may stray outside its unit box
/// (profile units).
pub const PROFILE_BOX_SLACK: f64 = 1e-9;

/// Cross-product length (sine of the angle, dimensionless) at or below which
/// two unit vectors count as parallel when finding the minimal rotation
/// between them (`deform`).
pub const ROTATION_PARALLEL_SIN: f64 = 1e-15;

/// How far the length of a projection direction may differ from 1
/// (dimensionless; `project`).
pub const PROJECT_DIR_UNIT: f64 = 1e-9;

/// Slack on the 0..1 parameter of a point along a source edge for it to
/// count as within the edge (dimensionless; `project`).
pub const SPAN_PARAM_SLACK: f64 = 1e-9;

/// The least fold (dimensionless: the difference between the two band
/// faces' unit normals, here `2·sin(0.5°)`, a 1° angle) by which a Loft
/// column that is a corner in one profile of a span (or the fan diagonal
/// beside it) must stand out from the surface beside it to draw as a
/// crease: it creases where its fold angle exceeds both the reference's
/// plus this angle and twice the reference's (D-126). Below a degree over flat neighbors it
/// is no visible crease, and a hard edge there would break the rim it
/// meets into slivers.
pub const LOFT_CREASE_FOLD: f64 = 0.017_453_070_996_747_87;

/// Floor on the chord-length knot spacing of a Loft's Catmull–Rom path
/// (square-root-of-meters), so coincident rows do not repeat a knot.
pub const LOFT_KNOT_MIN: f64 = 1e-12;

/// Relative difference of two enclosed-region areas that still counts as a
/// tie when picking the unbounded cycle (dimensionless; `sketch`).
pub const AREA_TIE_REL: f64 = 1e-9;

/// Least vertical extent (parameter-plane units) a polygon edge needs to be
/// crossed by the horizontal ray that finds a hole's bridge; a flatter edge is
/// treated as horizontal and skipped (`triangulate`).
pub const TRIANGULATE_FLAT_EDGE: f64 = 1e-14;

/// How near (parameter-plane units, in each coordinate) a hole-bridge ray's
/// crossing must be to an edge end to snap to that vertex (`triangulate`).
pub const TRIANGULATE_VERTEX_HIT: f64 = 1e-12;

/// Cross-product tolerance per unit of (segment length + 1) for a point to
/// count as collinear with a segment in the triangulator (`triangulate`).
pub const TRIANGULATE_COLLINEAR: f64 = 1e-12;

/// Slack, in angular steps (dimensionless), subtracted before rounding up the
/// station count of a twisted sweep, so a whole number of steps (to rounding)
/// is not one more (`ops`).
pub const TWIST_STEP_ROUNDING: f64 = 1e-9;

/// Floor (meters; [`POINT_MERGE`] × 1e3) on the median object extent that
/// scales the patch tolerances, so a degenerate patch does not collapse them.
pub const PATCH_MIN_EXTENT: f64 = POINT_MERGE * 1e3;

/// Mend's default weld distance as a fraction of the object's diameter
/// (dimensionless; `repair::mend`): about 2 µm on a 63 mm print — past
/// the 1 µm grid an STL written to three decimals of a millimeter sits
/// on, so the points such a file meant as one meet, and far below any
/// printed feature (a 0.5 mm stroke is 250 times wider).
pub const WELD_DEFAULT_REL: f64 = 3e-5;

/// The shortest weld distance Mend accepts (meters; [`POINT_MERGE`] × 10):
/// anything closer is already one point to the kernel. An object whose
/// planarity tolerance is tighter (native geometry) welds at most that far.
pub const WELD_MIN: f64 = POINT_MERGE * 10.0;

/// The making tolerance (meters): 0.01 mm. A difference smaller than this
/// does not exist as far as a person is concerned, so it is never grounds for
/// a refusal. See the Guiding Light in DEVELOPMENT.md section 3. A drawing
/// drag landing this close to its plane lands on it.
pub const MAKING: f64 = 1e-5;

/// How far past a wall's highest point a through push's tool clears it
/// (meters), when the wall and the tool's side drift apart by no more than
/// [`MAKING`] over the push: far above what the boolean needs to tell the
/// two apart, a tenth of what a person could measure.
pub const PUSH_FILM_CLEARANCE: f64 = MAKING / 10.0;

/// The most a corner of such a tool moves, as a multiple of how far its
/// sides move (dimensionless). Past it (two sides almost in line) the corner
/// becomes a small jog instead.
pub const PUSH_FILM_MITER: f64 = 4.0;
