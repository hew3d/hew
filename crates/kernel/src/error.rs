//! Typed topology errors (DEVELOPMENT.md rule 4: fail loudly, never repair).

use crate::ids::{EdgeId, FaceId, HalfEdgeId, LoopId, VertexId};
use crate::topo::WatertightState;

/// An operation would have produced (or an `Object` contains) invalid
/// topology.
///
/// Construction variants carry indices into the caller's input; validation
/// variants carry kernel handles. A validation variant surfacing outside the
/// validator is a kernel bug, not a user error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopologyError {
    // --- construction (indices refer to the caller's input arrays) ---
    /// The input describes no geometry at all.
    EmptyObject,
    /// Face `face` refers to vertex `index`, which is out of range.
    InvalidVertexIndex {
        /// Index of the offending face in the input.
        face: usize,
        /// The out-of-range vertex index.
        index: usize,
    },
    /// Face `face` has fewer than 3 vertices, repeats a vertex, or has no
    /// well-defined normal.
    DegenerateFace {
        /// Index of the offending face in the input.
        face: usize,
    },
    /// Face `face` has a vertex farther than `tol::PLANE_DIST` from its plane.
    NonPlanarFace {
        /// Index of the offending face in the input.
        face: usize,
    },
    /// Face `face` of an imported mesh is past the import planarity gate
    /// and the split into flat pieces along its own points ran out of the
    /// mesh's work allowance before it was done. Raised only while
    /// importing (the mesh is skipped and reported), never for an action
    /// a person takes.
    SplitTooComplex {
        /// Index of the offending face in the input.
        face: usize,
    },
    /// The directed edge `from -> to` is traversed by more than one face:
    /// either more than two faces share the edge, or two faces are wound
    /// inconsistently.
    NonManifoldEdge {
        /// Input index of the edge's start vertex.
        from: usize,
        /// Input index of the edge's end vertex.
        to: usize,
    },
    /// Vertex `index` is not used by any face.
    UnreferencedVertex {
        /// The unused vertex's index in the input.
        index: usize,
    },
    /// Two hole loops of face `face` overlap: one crosses the other, lies
    /// inside it, or traces it (see [`TopologyError::HolesOverlap`]).
    OverlappingHoles {
        /// Index of the offending face in the input.
        face: usize,
        /// Index of the first hole in the face's hole list.
        hole: usize,
        /// Index of the hole it overlaps (greater than `hole`).
        other: usize,
    },

    // --- validation (handles into kernel storage) ---
    /// A stored handle points at a missing element.
    DanglingHandle {
        /// Which link was dangling.
        context: &'static str,
    },
    /// `next`/`prev` of this half-edge are not mutually inverse.
    BrokenLink {
        /// The offending half-edge.
        half_edge: HalfEdgeId,
    },
    /// Twin pointers are not a proper involution or disagree with the edge.
    BrokenTwin {
        /// The offending half-edge.
        half_edge: HalfEdgeId,
    },
    /// A half-edge appears in no loop, or in more than one.
    LoopMembership {
        /// The offending half-edge.
        half_edge: HalfEdgeId,
    },
    /// An edge and its half-edges disagree about each other.
    EdgeHalfEdgeMismatch {
        /// The offending edge.
        edge: EdgeId,
    },
    /// An edge is marked both soft and creased: a soft seam can never be a
    /// crease (true-curves.md §6.1).
    EdgeCreaseConflict {
        /// The offending edge.
        edge: EdgeId,
    },
    /// A loop and its face disagree about each other.
    LoopFaceMismatch {
        /// The offending loop.
        loop_id: LoopId,
    },
    /// A vertex holds a non-finite coordinate (NaN or infinity). Committed
    /// geometry is always finite; this is the backstop that keeps a
    /// non-finite value introduced anywhere (a NaN/Inf operation parameter,
    /// a degenerate division) from surviving `validate()` — every geometric
    /// predicate below (planarity, containment, normalization) compares with
    /// `>`/`<`, which IEEE-754 evaluates false against NaN, so they all fail
    /// OPEN on a non-finite input and must never be reached with one.
    VertexNotFinite {
        /// The offending vertex.
        vertex: VertexId,
    },
    /// A face has a boundary vertex farther than `tol::PLANE_DIST` from its
    /// stored plane.
    FaceGeometryNotPlanar {
        /// The offending face.
        face: FaceId,
    },
    /// A face's outer loop is too small for its plane to be recomputed from
    /// its vertices, as the file loader does (twice its area under 1e-12 m²
    /// and narrower than [`crate::tol::MIN_FACE_WIDTH`]): the state could be
    /// saved but never reopened, so it is never committed.
    FaceTooSmallToReopen {
        /// The offending face.
        face: FaceId,
    },
    /// A face's stored plane is not one a file stores for its outer loop:
    /// not finite, its normal not a unit vector, or facing against the
    /// winding of the loop (`serialize::stored_plane_fault`). The
    /// writer leaves such a plane out and the reader refits one, so the
    /// face would reopen on a different plane; no operation commits it.
    FacePlaneInvalid {
        /// The offending face.
        face: FaceId,
    },
    /// A loop visits one vertex more than once. Every loop is simple; two
    /// loops of one face may share a vertex (a hole touching the outer loop
    /// or another hole at one point), never an edge.
    LoopNotSimple {
        /// The offending loop.
        loop_id: LoopId,
    },
    /// Both sides of one edge lie on the same face: two of its loops share
    /// the edge, or one loop runs out along it and back (a bridge or an
    /// antenna), which no face describes.
    EdgeWithinOneFace {
        /// The offending edge.
        edge: EdgeId,
    },
    /// Two edges join the same two vertices: one straight segment held by
    /// more than two faces. The file format stores faces as vertex loops
    /// and rebuilds each edge from the vertex pair its loops traverse, so
    /// such an object would save bytes that never reopen.
    EdgesShareEndpoints {
        /// One of the two edges.
        edge: EdgeId,
        /// The other edge between the same two vertices.
        other: EdgeId,
    },
    /// A face's inner (hole) loop lies entirely outside the face's outer
    /// boundary: the hole belongs to some other region of the plane, so the
    /// face's ring structure does not describe its geometry.
    HoleOutsideFace {
        /// The offending face.
        face: FaceId,
        /// The displaced hole loop.
        loop_id: LoopId,
    },
    /// Two hole loops of one face overlap: an edge of one properly crosses
    /// an edge of the other, a point of one lies strictly inside the other,
    /// or the two trace the same outline. The region between them is no
    /// face (the tessellator could not bridge it), so holes are disjoint
    /// but for isolated touching points and runs along each other. Held of
    /// every native object; an imported object is held to it where it is
    /// built ([`TopologyError::OverlappingHoles`]), not where it is loaded
    /// or edited, so a document saved before the check still opens.
    HolesOverlap {
        /// The offending face.
        face: FaceId,
        /// One of the two holes.
        loop_id: LoopId,
        /// The hole it overlaps.
        other: LoopId,
    },
    /// A face's analytic [`crate::topo::SurfaceRef`] disagrees with its
    /// geometry: non-unit axis, degenerate radius, a chord plane not
    /// parallel to the axis or farther from it than the radius, or a
    /// boundary vertex outside the cylinder. A stale claim is a validator
    /// failure, never a silent lie (map-or-drop —
    /// the true-curves design).
    FaceSurfaceMismatch {
        /// The offending face.
        face: FaceId,
    },
    /// An edge's analytic circle claim ([`crate::topo::Edge::curve`])
    /// disagrees with its geometry: a degenerate radius, or an endpoint not
    /// within tolerance of the claimed radius from the center (the edge is
    /// not a chord facet of that circle). A stale claim is a validator
    /// failure, never a silent lie (map-or-drop — the true-curves design).
    EdgeCurveMismatch {
        /// The offending edge.
        edge: EdgeId,
    },
    /// A vertex's `outgoing` half-edge does not originate at it.
    VertexOutgoingMismatch {
        /// The offending vertex.
        vertex: VertexId,
    },
    /// A vertex is not the origin of any half-edge.
    OrphanVertex {
        /// The offending vertex.
        vertex: VertexId,
    },
    /// A face belongs to zero shells or more than one shell.
    FaceShellMembership {
        /// The offending face.
        face: FaceId,
    },
    /// The stored watertightness flag disagrees with the actual topology.
    WatertightFlagMismatch {
        /// What the flag should have been.
        expected: WatertightState,
    },
}

impl std::fmt::Display for TopologyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use TopologyError::*;
        match self {
            EmptyObject => write!(f, "input describes no geometry"),
            InvalidVertexIndex { face, index } => {
                write!(f, "face {face} refers to out-of-range vertex index {index}")
            }
            DegenerateFace { face } => write!(f, "face {face} is degenerate"),
            NonPlanarFace { face } => write!(f, "face {face} is not planar"),
            SplitTooComplex { face } => {
                write!(f, "face {face} is too complex to split into flat pieces")
            }
            NonManifoldEdge { from, to } => write!(
                f,
                "directed edge {from} -> {to} is traversed by more than one face \
                 (non-manifold or inconsistent winding)"
            ),
            UnreferencedVertex { index } => {
                write!(f, "vertex {index} is not used by any face")
            }
            OverlappingHoles { face, hole, other } => {
                write!(f, "face {face} has holes {hole} and {other} that overlap")
            }
            DanglingHandle { context } => write!(f, "dangling handle: {context}"),
            BrokenLink { half_edge } => {
                write!(
                    f,
                    "half-edge {half_edge:?} has inconsistent next/prev links"
                )
            }
            BrokenTwin { half_edge } => {
                write!(f, "half-edge {half_edge:?} has inconsistent twin links")
            }
            LoopMembership { half_edge } => {
                write!(f, "half-edge {half_edge:?} is not in exactly one loop")
            }
            EdgeHalfEdgeMismatch { edge } => {
                write!(f, "edge {edge:?} disagrees with its half-edges")
            }
            EdgeCreaseConflict { edge } => {
                write!(f, "edge {edge:?} is marked both soft and creased")
            }
            LoopFaceMismatch { loop_id } => {
                write!(f, "loop {loop_id:?} disagrees with its face")
            }
            VertexNotFinite { vertex } => {
                write!(
                    f,
                    "vertex {vertex:?} has a non-finite (NaN/infinite) coordinate"
                )
            }
            FaceGeometryNotPlanar { face } => {
                write!(f, "face {face:?} has vertices off its stored plane")
            }
            FaceTooSmallToReopen { face } => {
                write!(
                    f,
                    "face {face:?} is too small to recompute its plane on load"
                )
            }
            FacePlaneInvalid { face } => {
                write!(
                    f,
                    "face {face:?}: the face's plane is not one a file stores for its \
                     outer loop: not unit, or facing against the loop's winding"
                )
            }
            LoopNotSimple { loop_id } => {
                write!(f, "loop {loop_id:?} visits a vertex more than once")
            }
            EdgeWithinOneFace { edge } => {
                write!(f, "both sides of edge {edge:?} lie on one face")
            }
            EdgesShareEndpoints { edge, other } => {
                write!(f, "edges {edge:?} and {other:?} join the same two vertices")
            }
            HoleOutsideFace { face, loop_id } => {
                write!(
                    f,
                    "face {face:?} owns hole loop {loop_id:?} that lies outside its outer boundary"
                )
            }
            HolesOverlap {
                face,
                loop_id,
                other,
            } => {
                write!(
                    f,
                    "face {face:?} has hole loops {loop_id:?} and {other:?} that overlap"
                )
            }
            FaceSurfaceMismatch { face } => {
                write!(
                    f,
                    "face {face:?} analytic surface disagrees with its geometry"
                )
            }
            EdgeCurveMismatch { edge } => {
                write!(
                    f,
                    "edge {edge:?} analytic circle disagrees with its geometry"
                )
            }
            VertexOutgoingMismatch { vertex } => {
                write!(
                    f,
                    "vertex {vertex:?} outgoing half-edge does not start there"
                )
            }
            OrphanVertex { vertex } => {
                write!(f, "vertex {vertex:?} is not the origin of any half-edge")
            }
            FaceShellMembership { face } => {
                write!(f, "face {face:?} is not in exactly one shell")
            }
            WatertightFlagMismatch { expected } => {
                write!(f, "watertight flag is wrong, expected {expected:?}")
            }
        }
    }
}

impl std::error::Error for TopologyError {}
