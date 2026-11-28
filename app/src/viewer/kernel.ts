/**
 * The kernel as `SceneRenderer` sees it. Structural, so both the app's
 * `Scene` (crates/wasm-api) and the viewer's (crates/wasm-viewer) satisfy it
 * without either being named here. Names, parameters and results are
 * `wasm-api`'s. kernelSurface.typecheck.test.ts holds both kernels to it.
 *
 * The required members are what drawing a model takes. The optional ones are
 * called only on paths the viewer never takes, and the viewer kernel does not
 * offer them: the renderer reads a missing one as an empty answer.
 */

/** A tessellated object. */
export interface ViewerMeshJs {
  positions(): Float32Array
  normals(): Float32Array
  colors(): Float32Array
  uvs(): Float32Array
  indices(): Uint32Array
  edge_positions(): Float32Array
  soft_edge_positions(): Float32Array
  tangent_edge_positions(): Float32Array
  cage_edge_positions(): Float32Array
  group_material_ids(): BigUint64Array
  group_starts(): Uint32Array
  group_counts(): Uint32Array
  group_backs(): Uint8Array
  watertight(): boolean
  free(): void
}

/** One material's look. */
export interface ViewerMaterialJs {
  name(): string
  r(): number
  g(): number
  b(): number
  a(): number
  has_texture(): boolean
  world_w(): number
  world_h(): number
  has_normal_map(): boolean
  has_pbr(): boolean
  metallic(): number
  roughness(): number
  free(): void
}

/** The sketches a component placement draws, each with its pose. */
export interface ViewerSketchPlacementsJs {
  sketches(): BigUint64Array
  poses(): Float64Array
  len(): number
  is_empty(): boolean
  free(): void
}

export interface ViewerKernelScene {
  // Objects, instances and components.
  object_ids(): BigUint64Array
  object_mesh(object: bigint): ViewerMeshJs
  member_mesh(object: bigint, inherited: bigint): ViewerMeshJs
  object_is_imported(object: bigint): boolean
  instance_ids(): BigUint64Array
  instance_def(instance: bigint): bigint | undefined
  instance_pose(instance: bigint): Float64Array | undefined
  instance_expanded_members(instance: bigint): BigUint64Array
  instance_expanded_local_poses(instance: bigint): Float64Array
  instance_expanded_inherited(instance: bigint): BigUint64Array
  instance_expanded_shown(instance: bigint): Uint8Array
  component_ids(): BigUint64Array

  // Sketches.
  component_rendered_sketches(component: bigint): BigUint64Array
  instance_sketch_placements(instance: bigint): ViewerSketchPlacementsJs
  sketch_ids(): BigUint64Array
  sketch_lines(sketch: bigint): Float32Array
  sketch_regions(sketch: bigint): BigUint64Array
  region_boundary(sketch: bigint, region: bigint): Float32Array
  sketch_is_imported(sketch: bigint): boolean
  sketch_owner_object(sketch: bigint): bigint | undefined

  // Materials.
  material_info(id: bigint): ViewerMaterialJs | undefined
  material_texture_bytes(id: bigint): Uint8Array | undefined
  material_normal_map_bytes(id: bigint): Uint8Array | undefined

  // Dimensions and labels.
  annotation_ids(): BigUint64Array
  shown_annotation_ids(): BigUint64Array
  annotation_kind(id: bigint): string | undefined
  annotation_detached(id: bigint): boolean | undefined
  annotation_anchor_node_kind(id: bigint, which: number): number | undefined
  annotation_anchor_node_id(id: bigint, which: number): bigint | undefined
  annotation_anchor_point(id: bigint, which: number): Float64Array | undefined
  annotation_offset(id: bigint): Float64Array | undefined
  annotation_plane(id: bigint): Float64Array | undefined
  annotation_radial_kind(id: bigint): string | undefined
  annotation_curve(id: bigint): Float64Array | undefined
  annotation_leader_dir(id: bigint): Float64Array | undefined
  annotation_text(id: bigint): string | undefined
  annotation_text_override(id: bigint): string | undefined
  annotation_tags(id: bigint): string[]

  // Editing session (targeted refresh).
  session_placements?(): BigUint64Array

  // Construction guides.
  guide_ids?(): BigUint64Array
  guide_kind?(guide: bigint): string | undefined
  guide_geometry?(guide: bigint): Float64Array | undefined
  guide_dash?(guide: bigint): number | undefined

  // Model Health overlay.
  health_rim_segments?(ids: BigUint64Array): Float32Array
  health_rim_highlight?(id: bigint, rim: number): Float32Array

  // Face mask, face cue and texture preview.
  face_mesh_range?(object: bigint, face: bigint): Uint32Array | undefined

  // Lines and regions drawn on a solid's face (the imprint overlay).
  object_drawing_planes?(object: bigint): Float64Array
  plane_units_json?(ctx: string): string
}

/** A face a pick hit. */
export interface ViewerFacePickJs {
  /** The leaf object: a world object, or a definition member when
   *  `instance()` is set. */
  object(): bigint
  face(): bigint
  /** The outermost world instance, for a hit on placed geometry. */
  instance(): bigint | undefined
  /** Distance along the ray. */
  depth(): number
  free(): void
}

/** A node handle with its kind: `"object"`, `"group"` or `"instance"`. */
export interface ViewerNodeJs {
  readonly kind: string
  readonly id: bigint
}

/** The camera saved in a file. */
export interface ViewerCameraStateJs {
  /** `"perspective"` or `"parallel"`. */
  projection(): string
  fov_deg(): number
  /** The height the view spans at the target, meters. */
  parallel_height(): number
  eye_x(): number
  eye_y(): number
  eye_z(): number
  target_x(): number
  target_y(): number
  target_z(): number
  up_x(): number
  up_y(): number
  up_z(): number
  free(): void
}

/**
 * What a viewer needs beyond drawing: picking, the document's structure and
 * names, a part's size and the saved camera. The viewer kernel's `Scene`
 * satisfies it.
 */
export interface ViewerSessionScene extends ViewerKernelScene {
  // Pick and scope.
  pick_face(ox: number, oy: number, oz: number, dx: number, dy: number, dz: number): ViewerFacePickJs | undefined
  pick_face_geometry(ox: number, oy: number, oz: number, dx: number, dy: number, dz: number): ViewerFacePickJs | undefined
  /** Prefers hits inside the scope; with none, the nearest hit overall. */
  set_pick_scope(objects: BigUint64Array, instances: BigUint64Array, frame_sketches: boolean): void
  clear_pick_scope(): void
  set_hidden(object_ids: BigUint64Array, instance_ids: BigUint64Array): void

  // Structure and names.
  top_level_nodes(): ViewerNodeJs[]
  group_members(group: bigint): ViewerNodeJs[]
  group_ids(): BigUint64Array
  node_parent(kind: number, id: bigint): bigint | undefined
  node_leaf_objects(kind: number, id: bigint): BigUint64Array
  node_tags(kind: number, id: bigint): string[]
  component_member_objects(component: bigint): BigUint64Array
  object_name(object: bigint): string | undefined
  group_name(group: bigint): string | undefined
  instance_name(instance: bigint): string | undefined
  component_name(component: bigint): string | undefined
  user_hidden_kinds(): Uint8Array
  user_hidden_ids(): BigUint64Array
  tag_meta_paths(): string[]
  tag_meta_hidden(): Uint8Array

  // Size and view.
  part_frame_json(kind: number, id: bigint): string
  member_part_frame_json(instance: bigint, object: bigint): string
  camera_state(): ViewerCameraStateJs | undefined
}
