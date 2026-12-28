//! Hew geometry kernel.
//!
//! Half-edge mesh `Object`s with tracked watertightness, built strictly from
//! validated input — operations that would produce invalid topology fail with
//! a typed error; nothing is repaired silently.
//!
//! This crate is UI-free and I/O-free by rule (see docs/dev/DEVELOPMENT.md): no rendering,
//! filesystem, or network dependencies, ever. The WASM boundary lives in
//! `crates/wasm-api`.
//!
//! Module map: `math`, `trig`, `tol`, `ids`, `topo`, `error`, `transform`,
//! construction (`build`), the validator (`validate`), and the fully
//! implemented `sketch`, `ops`, `history`, and `serialize`. Executable
//! specs live in `tests/op_specs.rs`.

mod blend;
mod boolean;
mod build;
mod face_pieces;
mod geom2d;
mod offset3d;
mod rederive;
mod retrace;
mod sketch_corner;
mod validate;

pub mod annotation;
pub mod attr;
pub mod axes;
pub mod camera;
pub mod carry;
pub mod changes;
pub mod deform;
pub mod document;
pub mod error;
pub mod geo;
pub mod guide;
pub mod health;
pub mod history;
pub mod ids;
pub mod import;
pub mod loft;
pub mod material;
pub mod math;
pub mod offset;
mod offset_trim;
pub mod ops;
/// The patch primitive and its guards. Crate-internal API; public only so
/// the executable specs can drive it through the `…_for_test` hooks.
#[doc(hidden)]
pub mod patch;
pub mod project;
pub mod repair;
pub mod scenes;
pub mod serialize;
pub mod shape_error;
pub mod shared;
pub mod shell;
pub mod sketch;
pub mod smooth;
/// The skin builder shared by generated sweeps. Crate-internal API; public
/// only so the executable specs can drive it through the `…_for_test` hooks.
#[doc(hidden)]
pub mod station;
pub mod style;
pub mod subdiv;
pub mod surface;
pub mod texture_axes;
pub mod tol;
pub mod topo;
pub mod transform;
pub mod triangulate;
pub mod trig;
pub mod unit_key;

pub use annotation::{Anchor, Annotation, CapturedCurve, RadialKind};
pub use attr::{AttrDict, AttrValue, AttrValueError};
pub use axes::{AxesFrame, AxesFrameError};
pub use blend::{BallAt, Bridge, StationRecord};
pub use blend::{
    BlendEffects, BlendError, BlendFeature, BlendLimit, BlendPick, BlendProfile, BlendReport,
    BlendSpec, BlendStops, Convexity, CornerStyle, LimitFeature, NeighborPushError, PickCandidate,
    ProfileSample, ProfileSeg, ProfileShape, RadiusHandle, adjacency_builds_for_test,
    blend_feature_scans_for_test, blend_put_back_forms_for_test, blend_verifications_for_test,
    bundled as bundled_profiles, chain_query_work_for_test, limit_attempts_for_test,
    limit_probes_for_test, limit_searches_for_test, locate_work_for_test, same_geometry_for_test,
    swept_balls_for_test, swept_rail_check_for_test,
};
pub use camera::{CameraProjection, CameraState};
pub use changes::{
    AttrChange, AttrScope, CHANGE_RING_CAP, ChangeKind, ChangeRecord, ChangeRef, ChangeSet,
};
pub use document::{
    AttrTarget, Axis, BlendPush, CellDecline, CellDeclineReason, CellOutcome, CellScope, CellSeed,
    ClosingEdge, CompoundMeta, CompoundOutcome, CompoundToken, DocChange, DocTransaction, Document,
    DocumentError, DraftCurveRun, DraftEdge, DraftRegion, DraftRegionWhy, DraftReport, DraftStore,
    DraftUnit, DrawingInsert, DrawnInsert, DrawnSource, EntityRef, FlipAbout, FollowMePath,
    FreezeReason, HEW_ATTR_NS, HistoryArg, HistoryEntries, HistoryEntryInfo, HistoryKind,
    HistoryOrigin, IngestJob, IngestProgress, InsertOptions, InsertReport, LINKED_ATTR_KEY,
    LibraryProvenance, LinkPolicy, LinkedJoin, LinkedWrap, MATERIAL_LOOK_LABEL,
    MAX_COMPONENT_DEPTH, MAX_EXPANDED_PLACEMENTS, MAX_OCCURRENCES, MaterialScope, NodeId,
    Occurrence, OpenEdges, PendingActionKind, PlaneListing, PlaneUnits, PlaneUnitsMemo,
    PurgeReport, PushSite, Remap, RenderRoot, WRAPPED_DEF_SID,
};
pub use document::{
    CONTENT_PRINT_SCHEME, LibraryLink, LibraryLinkState, LibraryPrints, LibraryStamp,
    LibraryUpdate, LibraryUpdateReport, PrintDigest, content_print_text, is_current_print,
    library_link_state,
};
pub use document::{
    DEFAULT_HISTORY_BUDGET_BYTES, DEFAULT_HISTORY_MIN_STEPS, HistoryBudget, HistoryMemory,
    HistoryTrim,
};
pub use document::{MAX_ARRAY_COUNT, PathArraySpec};
pub use error::TopologyError;
pub use geo::{GeoReference, GeoReferenceError};
pub use guide::{Guide, GuideDash, GuideSpan};
pub use history::{History, HistoryEntry, HistoryError, KernelOp, KernelOpError, KernelOpReport};
pub use ids::{
    AnnotationId, ComponentId, EdgeId, FaceId, GroupId, GuideId, HalfEdgeId, InstanceId, LoopId,
    MaterialId, ObjectId, ShellId, SketchId, VertexId,
};
pub use import::{
    DefRecipe, HoleRepairs, ImportAttrTarget, ImportGuide, ImportNode, ImportReport, ImportScene,
    ImportSceneExtra, ImportSceneRecipe, ImportSketch, ImportTag, MeshExtra, MeshRecipe,
    SKIP_NON_MANIFOLD_EDGE, SKIP_NON_PLANAR_FACE, SKIP_SPLIT_TOO_COMPLEX, SkippedMesh,
    first_overlapping_holes, rings_trace_each_other, skip_code,
};
pub use material::{
    FaceMaterial, ImageFormat, Material, MaterialPalette, Pbr, PbrMap, Rgba8, Texture, UvFrame,
    material_content_hash,
};
pub use math::{MathError, Plane, Point3, Vec3};
pub use offset::{
    FaceOffsetError, OffsetError, OffsetLoop, ProfileOffset, offset_face_boundary, offset_profile,
};
pub use ops::{
    BooleanError, BooleanOp, BooleanTidy, CollapseSubFaceReport, ExtrudeError, FaceAttrsAt,
    FaceMergeInnerReport, FaceMergeReport, FaceSplitInnerReport, FaceSplitReport, FollowMeError,
    LoopImprintPlan, Operand, PushPullError, PushPullReport, SliceError, StickyError, SweepOptions,
    TransformSubFaceReport,
};
pub use retrace::{FaceRetraceReport, RetracePath};
pub use scenes::{DisplayState, ResolvedScene, Scene, SceneDrift, SceneProps, SectionPlaneState};
pub use serialize::{
    DecodeError, GEOMETRY_FORMAT_VERSION, GEOMETRY_MAX_READ, GeometryBlock, ItemSummary, LoadError,
    MANIFEST_FORMAT_VERSION, MANIFEST_MAX_READ, MaterialSummary, NEEDS_HEW_CONTAINER_34,
    NO_MATERIAL, read_item_asset, read_item_summary, read_item_summary_from_reader,
};
pub use shape_error::ShapeError;
pub use sketch::{
    CurveAnalytic, CurveGeom, CurveRefaceted, EdgeRemoved, MAX_CIRCLE_SEGMENTS,
    MIN_CIRCLE_SEGMENTS, Profile, ProfileError, RegionOffsetAdded, SegmentAdded, Sketch,
    SketchCurveId, SketchCurveKind, SketchCurveRim, SketchEdge, SketchEdgeId, SketchError,
    SketchIsland, SketchIslandId, SketchRegion, SketchRegionId, SketchVertex, SketchVertexId,
    VertexMoved,
};
pub use sketch_corner::{CornerBlendReport, CornerProfile};
pub use style::{SectionLook, ViewStyle};
pub use surface::{EdgeSmoothness, RailGap};
pub use texture_axes::{TextureAxes, TextureProjection};
pub use topo::{
    AnalyticRim, AttrSlot, BlendId, BlendKind, BlendRole, BlendTag, FaceAttrs, Object, SurfaceRef,
    WatertightState,
};
pub use transform::{Transform, TransformError};
pub use unit_key::{SketchUnitKeys, chain_key, curve_key, edge_key, region_key};
