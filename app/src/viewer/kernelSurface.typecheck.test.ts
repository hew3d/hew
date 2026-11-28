/**
 * SPEC(D7, D15, 4.4): the two kernels against the renderer's interface. Every
 * claim here is a type, checked by `pnpm --dir app typecheck:test`; Vitest
 * erases it, so the one test below only keeps the file a test file.
 *
 * - `ViewerKernelScene` (viewer/kernel.ts) requires exactly the render
 *   methods and marks optional exactly what the viewer kernel lacks.
 * - `SceneRenderer` accepts any `ViewerKernelScene`.
 * - The viewer kernel's `Scene` satisfies it, offers the whole viewer method
 *   list with the app kernel's parameters and results, and offers none of the
 *   methods it must not.
 * - The app kernel's `Scene` has every member, the optional ones too.
 *
 * The viewer kernel's types come from wasm-pack's output for
 * `crates/wasm-viewer`, in `src/wasm/pkg-viewer`.
 */
import { it } from 'vitest'
import type { Scene as AppScene } from '../wasm/pkg/wasm_api.js'
import type * as App from '../wasm/pkg/wasm_api.js'
import type { Scene as ViewerScene } from '../wasm/pkg-viewer/wasm_viewer.js'
import type * as Viewer from '../wasm/pkg-viewer/wasm_viewer.js'
import type { SceneRenderer } from '../viewport/SceneRenderer'
import type { ViewerKernelScene } from './kernel'

/** The render methods: all required. */
type Render =
  | 'object_ids'
  | 'object_mesh'
  | 'member_mesh'
  | 'object_is_imported'
  | 'instance_ids'
  | 'instance_def'
  | 'instance_pose'
  | 'instance_expanded_members'
  | 'instance_expanded_local_poses'
  | 'instance_expanded_inherited'
  | 'instance_expanded_shown'
  | 'component_ids'
  | 'component_rendered_sketches'
  | 'instance_sketch_placements'
  | 'sketch_ids'
  | 'sketch_lines'
  | 'sketch_regions'
  | 'region_boundary'
  | 'sketch_is_imported'
  | 'sketch_owner_object'
  | 'material_info'
  | 'material_texture_bytes'
  | 'material_normal_map_bytes'
  | 'annotation_ids'
  | 'shown_annotation_ids'
  | 'annotation_kind'
  | 'annotation_detached'
  | 'annotation_anchor_node_kind'
  | 'annotation_anchor_node_id'
  | 'annotation_anchor_point'
  | 'annotation_offset'
  | 'annotation_plane'
  | 'annotation_radial_kind'
  | 'annotation_curve'
  | 'annotation_leader_dir'
  | 'annotation_text'
  | 'annotation_text_override'
  | 'annotation_tags'

/** What `SceneRenderer` calls only on paths the viewer never takes. */
type OptionalCalled =
  | 'session_placements'
  | 'guide_ids'
  | 'guide_kind'
  | 'guide_geometry'
  | 'guide_dash'
  | 'health_rim_segments'
  | 'health_rim_highlight'
  | 'face_mesh_range'
  | 'object_drawing_planes'
  | 'plane_units_json'
/** The rest of the two families may be listed too. */
type OptionalAllowed = OptionalCalled | `guide_${string}` | `health_rim_${string}`

/** The viewer's methods beyond rendering: pick and scope, structure and
 * names, size and view. */
type Beyond =
  | 'load'
  | 'free'
  | 'pick_face'
  | 'pick_face_geometry'
  | 'set_pick_scope'
  | 'clear_pick_scope'
  | 'set_hidden'
  | 'top_level_nodes'
  | 'group_members'
  | 'group_ids'
  | 'node_parent'
  | 'node_leaf_objects'
  | 'node_tags'
  | 'component_member_objects'
  | 'object_name'
  | 'group_name'
  | 'instance_name'
  | 'component_name'
  | 'user_hidden_kinds'
  | 'user_hidden_ids'
  | 'tag_meta_paths'
  | 'tag_meta_hidden'
  | 'part_frame_json'
  | 'camera_state'
type Shared = Render | Beyond

/** What the viewer kernel must not offer. */
type Withheld =
  | 'snap'
  | 'set_render_mode'
  | 'pick_sketch_region_geometry'
  | 'plane_units_json'
  | 'object_drawing_planes'
  | 'session_placements'
  | 'health_rim_segments'
  | 'health_rim_highlight'
  | 'guide_ids'
  | 'guide_kind'
  | 'guide_geometry'
  | 'guide_dash'
  | 'face_mesh_range'
  | 'object_bounds'
  | 'measure_json'
  | 'save'

/** Fails to compile, naming the offenders, unless `T` is empty. */
declare function none<T extends never>(): T
/** Fails to compile unless `T` is `true`. */
declare function holds<T extends true>(): T

type OptionalKeys<T> = { [K in keyof T]-?: Record<never, never> extends Pick<T, K> ? K : never }[keyof T]
type RequiredKeys<T> = Exclude<keyof T, OptionalKeys<T>>

type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false

/** The shared methods whose parameters differ between the two kernels. */
type ParametersDiffer = {
  [K in Exclude<Shared, 'free'>]: Same<Parameters<ViewerScene[K]>, Parameters<AppScene[K]>> extends true ? never : K
}[Exclude<Shared, 'free'>]

/** The wrapper classes each kernel declares for itself. */
type Wrappers = 'MeshJs' | 'MaterialJs' | 'FacePickJs' | 'NodeJs' | 'InstanceSketchPlacementsJs' | 'CameraStateJs'
interface AppWrappers {
  MeshJs: App.MeshJs
  MaterialJs: App.MaterialJs
  FacePickJs: App.FacePickJs
  NodeJs: App.NodeJs
  InstanceSketchPlacementsJs: App.InstanceSketchPlacementsJs
  CameraStateJs: App.CameraStateJs
}
interface ViewerWrappers {
  MeshJs: Viewer.MeshJs
  MaterialJs: Viewer.MaterialJs
  FacePickJs: Viewer.FacePickJs
  NodeJs: Viewer.NodeJs
  InstanceSketchPlacementsJs: Viewer.InstanceSketchPlacementsJs
  CameraStateJs: Viewer.CameraStateJs
}
/** Every getter of an app wrapper exists on the viewer's, typed alike. */
type GettersDiffer = {
  [W in Wrappers]: {
    [K in keyof AppWrappers[W]]: K extends keyof ViewerWrappers[W]
      ? Same<ViewerWrappers[W][K], AppWrappers[W][K]> extends true
        ? never
        : `${W}.${K & string}`
      : `${W}.${K & string}`
  }[keyof AppWrappers[W]]
}[Wrappers]

/** The shared methods returning something other than a wrapper, whose
 * results differ between the two kernels. */
type ReturnsWrapper =
  | 'object_mesh'
  | 'member_mesh'
  | 'material_info'
  | 'pick_face'
  | 'pick_face_geometry'
  | 'top_level_nodes'
  | 'group_members'
  | 'instance_sketch_placements'
  | 'camera_state'
type ResultsDiffer = {
  [K in Exclude<Shared, ReturnsWrapper | 'free'>]: Same<ReturnType<ViewerScene[K]>, ReturnType<AppScene[K]>> extends true
    ? never
    : K
}[Exclude<Shared, ReturnsWrapper | 'free'>]

export function claims(viewer: ViewerScene, app: AppScene, structural: ViewerKernelScene): unknown {
  // The interface itself.
  none<Exclude<Render, RequiredKeys<ViewerKernelScene>>>()
  none<Exclude<RequiredKeys<ViewerKernelScene>, Render>>()
  none<Exclude<OptionalCalled, OptionalKeys<ViewerKernelScene>>>()
  none<Exclude<OptionalKeys<ViewerKernelScene>, OptionalAllowed>>()

  // The renderer takes it.
  const forRenderer: ConstructorParameters<typeof SceneRenderer>[1] = structural

  // The viewer kernel satisfies it; the app kernel has all of it.
  const fromViewer: ViewerKernelScene = viewer
  const fromApp: Required<ViewerKernelScene> = app

  // The viewer kernel's surface.
  none<Exclude<Shared, keyof ViewerScene>>()
  none<Extract<keyof ViewerScene, Withheld>>()
  none<ParametersDiffer>()
  none<ResultsDiffer>()
  none<GettersDiffer>()
  holds<Same<ViewerScene['member_part_frame_json'], (instance: bigint, object: bigint) => string>>()

  return [forRenderer, fromViewer, fromApp]
}

it('SPEC(D15): the kernel surfaces are checked by typecheck:test', () => {})
