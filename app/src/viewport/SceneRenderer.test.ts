/**
 * Tests for SceneRenderer: double-sided rendering of open (non-watertight)
 * shells, the targeted (incremental) refresh path (`refreshTouched`) that
 * rebuilds only touched groups on large documents, GPU-instanced component
 * placements (RR16), and the interactions between the per-instance visibility
 * mechanisms — hidden set, selection materialization, isolation, and the
 * pose fast path — plus instance-aware bounds for zoom-extents (RR17).
 *
 * An open shell's tessellation can carry inward-wound triangles, so a
 * single-sided material (`FrontSide`/`BackSide`) renders those faces
 * invisible from the "wrong" side (looks like an empty wireframe). Watertight
 * solids keep the previous single-sided behavior; non-watertight ones always
 * render `THREE.DoubleSide` regardless of reflection. Reflected (det < 0)
 * poses need side compensation only on the BATCH path (`BackSide` bucket —
 * per-slot poses live in a shader attribute), never on a MATERIALIZED group,
 * whose `group.matrix` pose already gets the renderer's own winding flip.
 *
 * Instances draw as one THREE.InstancedMesh (+ one instanced-edge
 * LineSegments) per (definition member, side bucket); per-instance state
 * (selection, transform preview) MATERIALIZES the placement into a classic
 * `Instance_${id}` Group and zeroes its batch slot.
 *
 * Only object construction is exercised — no renderer/WebGL — so a plain
 * `THREE.Scene()` stands in for the live scene, matching the pattern already
 * used by `InfiniteGrid.test.ts`. The mock WasmScene follows the same
 * plain-object style as `panels/scenePanels.test.tsx`.
 */

import { describe, expect, it, vi, afterEach } from 'vitest'
import * as THREE from 'three'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { EDGE_COLOR_HOVER, EDGE_COLOR_SEE_THROUGH_DARK, EDGE_COLOR_SELECTED, SceneRenderer as HostedRenderer, edgeColorFor, toggledRenderMode, type SectionWidgetCoverage } from './SceneRenderer'
import { appSceneEnv } from './appSceneEnv'
import { phongLook } from './pbrLook'
import { facePlaneBasis } from './geoHelpers'
import { buildInstancePreviewClone } from '../tools/transformPreview'
import { buildSelectionPreview } from '../tools/transformSelection'
import { ScaleTool } from '../tools/ScaleTool'
import type { NodeRef } from '../panels/treeModel'
import { setThemeSetting } from '../settings/theme'
import { createFatLineContext } from './fatLine'
import { expandByVisibleObject } from './visibleBounds'
import type { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'

const SENTINEL = BigInt('18446744073709551615') // u64::MAX — default material group

/** The renderer as the app hosts it: with the app's theme, length format and
 *  reduced-motion preference. */
class SceneRenderer extends HostedRenderer {
  constructor(threeScene: THREE.Scene, wasmScene: WasmScene) {
    super(threeScene, wasmScene, appSceneEnv())
  }
}

/** A one-triangle mesh, shaped like the real `MeshJs` FFI surface. */
function makeMesh(watertight: boolean) {
  return {
    positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
    normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
    indices: () => new Uint32Array([0, 1, 2]),
    colors: () => new Float32Array([1, 1, 1, 1, 1, 1, 1, 1, 1]),
    uvs: () => new Float32Array([0, 0, 1, 0, 0, 1]),
    group_material_ids: () => new BigUint64Array([SENTINEL]),
    group_starts: () => new Uint32Array([0]),
    group_counts: () => new Uint32Array([3]),
    group_backs: () => new Uint8Array([0]),
    edge_positions: () => new Float32Array([0, 0, 0, 1, 0, 0]),
    tangent_edge_positions: () => new Float32Array(0),
    cage_edge_positions: () => new Float32Array(0),
    watertight: () => watertight,
    free: vi.fn(),
  }
}

/** Identity local pose (row-major 3×4) — the def-local pose every FLAT
 * definition's members carry (nesting-parity.md / module doc: a flat
 * definition's expanded placements are identical to `component_member_objects`
 * with identity local poses). Declared ahead of `makeScene` (which needs it
 * as a default) — `IDENTITY_POSE` below is the same array, kept as a
 * separately named const so each reads clearly at its own call sites. */
const IDENTITY_LOCAL_POSE = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]

/** `u64::MAX`, the kernel's "no material" sentinel. */
const NO_MATERIAL = 0xffff_ffff_ffff_ffffn

/** One definition member an instance places — `localPose` is the row-major
 * 3×4 DEF-LOCAL pose (identity for a flat definition's members; a nested
 * definition's own internal placement otherwise). Repeats are legal: the
 * same `memberId` can appear more than once (a nested definition placing
 * one leaf several times). */
interface MockPlacement {
  memberId: bigint
  localPose: number[]
  /** The definition hides this placement (`instance_expanded_shown` 0). */
  hidden?: boolean
}

/** Mock WasmScene; only the methods SceneRenderer's `refresh`/instance path
 * touches are provided. `objects`/`instances` map id → watertight (objects)
 * or → { def, pose, memberIds, memberWatertight } (instances). `placements`
 * is optional — omitted, an instance's expanded placements are exactly
 * `memberIds` at the identity local pose (flat-definition parity); provide
 * it explicitly to test a nested definition's non-identity/repeated
 * placements (`instance_expanded_members`/`instance_expanded_local_poses`,
 * not just `component_member_objects`). */
function makeScene(opts: {
  objects?: Record<string, boolean>
  instances?: Record<string, {
    def: bigint
    pose: number[]
    memberIds: bigint[]
    memberWatertight: Record<string, boolean>
    placements?: MockPlacement[]
    /** The material each placement inherits (`instance_expanded_inherited`),
     * parallel to the placements; omitted, none. */
    inherited?: bigint[]
  }>
  /** Instances rendering a definition on loan to an open session — the
   *  kernel's `session_placements` (live sibling placements). Mutable by
   *  reference, like `objects`/`instances`, so a test can open a session
   *  between refreshes. Empty by default (no session). */
  sessionPlacements?: bigint[]
}): WasmScene {
  const objects = opts.objects ?? {}
  const instances = opts.instances ?? {}
  const sessionPlacements = opts.sessionPlacements ?? []
  const placementsOf = (inst: { memberIds: bigint[]; placements?: MockPlacement[] }): MockPlacement[] =>
    inst.placements ?? inst.memberIds.map((memberId) => ({ memberId, localPose: IDENTITY_LOCAL_POSE }))
  const scene: Record<string, unknown> = {
    object_ids: () => BigUint64Array.from(Object.keys(objects).map(BigInt)),
    instance_ids: () => BigUint64Array.from(Object.keys(instances).map(BigInt)),
    // vi.fn so the targeted-refresh tests can count exactly which meshes get
    // re-pulled across the (mock) wasm boundary.
    object_mesh: vi.fn((id: bigint) => {
      if (id.toString() in objects) return makeMesh(objects[id.toString()])
      for (const inst of Object.values(instances)) {
        if (inst.memberIds.includes(id)) return makeMesh(inst.memberWatertight[id.toString()])
      }
      throw new Error(`unexpected object_mesh(${id})`)
    }),
    instance_def: (id: bigint) => instances[id.toString()]?.def,
    instance_pose: (id: bigint) =>
      instances[id.toString()] !== undefined ? Float64Array.from(instances[id.toString()].pose) : undefined,
    component_member_objects: (componentId: bigint) => {
      const inst = Object.values(instances).find((i) => i.def === componentId)
      return BigUint64Array.from(inst?.memberIds ?? [])
    },
    instance_expanded_members: (id: bigint) => {
      const inst = instances[id.toString()]
      if (inst === undefined) return new BigUint64Array()
      return BigUint64Array.from(placementsOf(inst).map((p) => p.memberId))
    },
    instance_expanded_local_poses: (id: bigint) => {
      const inst = instances[id.toString()]
      if (inst === undefined) return new Float64Array()
      return Float64Array.from(placementsOf(inst).flatMap((p) => p.localPose))
    },
    instance_expanded_shown: (id: bigint) => {
      const inst = instances[id.toString()]
      if (inst === undefined) return new Uint8Array()
      return Uint8Array.from(placementsOf(inst).map((p) => (p.hidden === true ? 0 : 1)))
    },
    instance_expanded_inherited: (id: bigint) => {
      const inst = instances[id.toString()]
      if (inst === undefined) return new BigUint64Array()
      return BigUint64Array.from(placementsOf(inst).map((_, i) => inst.inherited?.[i] ?? NO_MATERIAL))
    },
    // A member drawn under an inherited material (a painted placement):
    // its baked colors are black, so a test can tell the variants apart.
    member_mesh: vi.fn((id: bigint, _inherited: bigint) => {
      for (const inst of Object.values(instances)) {
        if (inst.memberIds.includes(id)) {
          return { ...makeMesh(inst.memberWatertight[id.toString()]), colors: () => new Float32Array(9) }
        }
      }
      throw new Error(`unexpected member_mesh(${id})`)
    }),
    // No def-owned sketches by default — overridden by callers that seed
    // `defSketches` (see `makeSceneWithDefSketches` in the def-sketch
    // rendering describe block below).
    component_member_sketches: () => new BigUint64Array(),
    component_rendered_sketches: () => new BigUint64Array(),
    component_sketch_frame: () => Float64Array.from([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]),
    session_placements: () => BigUint64Array.from(sessionPlacements),
    component_ids: () =>
      BigUint64Array.from([...new Set(Object.values(instances).map((i) => i.def))]),
    sketch_ids: () => new BigUint64Array(),
    guide_ids: () => new BigUint64Array(),
    guide_dash: () => undefined,
  }
  // The kernel's one walk of what an instance draws: by default its
  // definition's rendered sketches, each at the definition's sketch frame
  // (identity unless a test lends the definition to a session). A test seeds
  // nested drawing by overriding this.
  scene.instance_sketch_placements = (instanceId: bigint) => {
    const def = (scene.instance_def as (id: bigint) => bigint | undefined)(instanceId)
    const sketches = def === undefined
      ? new BigUint64Array()
      : (scene.component_rendered_sketches as (c: bigint) => BigUint64Array)(def)
    const frame = def === undefined ? [] : Array.from((scene.component_sketch_frame as (c: bigint) => Float64Array)(def))
    return placementsOfSketches(sketches, sketches.length === 0 ? [] : Array.from(sketches, () => frame).flat())
  }
  return scene as unknown as WasmScene
}

/** The definition drawing as the shader sees it, read from a renderer's
 *  batches: what each instance draws, placed by the same arithmetic. */
interface DefDrawingView {
  batches: Map<bigint, import('./defDrawing').DefDrawBatch>
  rows: Map<bigint, { slot: number; ranges: { batch: import('./defDrawing').DefDrawBatch; start: number; count: number }[] }>
  states: import('./defDrawing').DefInstanceStates | null
}

function defDrawing(renderer: HostedRenderer): DefDrawingView {
  const r = renderer as unknown as {
    defDrawBatches: DefDrawingView['batches']
    defDrawRows: DefDrawingView['rows']
    defDrawStates: DefDrawingView['states']
  }
  return { batches: r.defDrawBatches, rows: r.defDrawRows, states: r.defDrawStates }
}

/** Instance ids that have drawing rows, sorted. */
function drawnInstances(renderer: HostedRenderer): string[] {
  return [...defDrawing(renderer).rows.keys()].map(String).sort()
}

/** The world segment endpoints one instance draws, as the line shader computes
 *  them from the textures (visible or not). */
function placedLinePoints(renderer: HostedRenderer, instance: bigint): number[] {
  const rows = defDrawing(renderer).rows.get(instance)
  const out: number[] = []
  for (const range of rows?.ranges ?? []) {
    for (const part of range.batch.lines) {
      const segments = part.segments.image.data as Float32Array
      const placements = part.placements.image.data as Float32Array
      for (let row = range.start; row < range.start + range.count; row++) {
        if (row < part.firstRow || row >= part.firstRow + part.rowCount) continue
        const m = placements.subarray((row - part.firstRow) * 16, (row - part.firstRow) * 16 + 12)
        const origin = part.mesh.position
        for (let i = 0; i < part.segmentCount * 2; i++) {
          const [x, y, z] = [segments[i * 4], segments[i * 4 + 1], segments[i * 4 + 2]]
          out.push(
            m[0] * x + m[1] * y + m[2] * z + m[3] + origin.x,
            m[4] * x + m[5] * y + m[6] * z + m[7] + origin.y,
            m[8] * x + m[9] * y + m[10] * z + m[11] + origin.z,
          )
        }
      }
    }
  }
  return out
}

/** One instance's fill rows: each region's matrix in the lit and the dimmed
 *  mesh, in world space. */
function fillRows(renderer: HostedRenderer, instance: bigint): { lit: THREE.Matrix4; dim: THREE.Matrix4 }[] {
  const out: { lit: THREE.Matrix4; dim: THREE.Matrix4 }[] = []
  for (const range of defDrawing(renderer).rows.get(instance)?.ranges ?? []) {
    for (const fill of range.batch.fills) {
      for (let row = range.start; row < range.start + range.count; row++) {
        const at = (mesh: THREE.InstancedMesh): THREE.Matrix4 => {
          const m = new THREE.Matrix4()
          mesh.getMatrixAt(row, m)
          return m.premultiply(mesh.matrixWorld)
        }
        out.push({ lit: at(fill.lit), dim: at(fill.dim) })
      }
    }
  }
  return out
}

function instanceState(renderer: HostedRenderer, instance: bigint): { visible: boolean; dim: number } {
  const { rows, states } = defDrawing(renderer)
  const slot = rows.get(instance)!.slot
  return { visible: states!.visible(slot), dim: states!.dim(slot) }
}

/** Every material of the definition drawing, lines and fills. */
function defMaterials(renderer: HostedRenderer): THREE.Material[] {
  return [...defDrawing(renderer).batches.values()].flatMap((b) => [
    ...b.lines.map((l) => l.mesh.material as THREE.Material),
    ...b.fills.flatMap((f) => [f.lit.material as THREE.Material, f.dim.material]),
  ])
}

/** An `InstanceSketchPlacementsJs` double. */
function placementsOfSketches(sketches: BigUint64Array | bigint[], poses: number[]): unknown {
  const ids = BigUint64Array.from(sketches)
  return {
    len: () => ids.length,
    is_empty: () => ids.length === 0,
    sketches: () => ids,
    poses: () => Float64Array.from(poses),
    free: () => {},
  }
}

/** Identity pose (row-major 3x4: no rotation/reflection, zero translation). */
const IDENTITY_POSE = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
/** A pose with a negative determinant (mirrored / reflected instance). */
const REFLECTED_POSE = [-1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]

function facesMaterial(root: THREE.Group, name: string): THREE.MeshPhongMaterial {
  const group = root.getObjectByName(name)
  if (group === undefined) throw new Error(`no group named ${name}`)
  const facesMesh = group.children[0] as THREE.Mesh
  const mat = facesMesh.material
  return (Array.isArray(mat) ? mat[0] : mat) as THREE.MeshPhongMaterial
}

/** All instanced face batches under the renderer's instances group. */
function instancedBatches(root: THREE.Group): THREE.InstancedMesh[] {
  const out: THREE.InstancedMesh[] = []
  root.traverse((o) => {
    if ((o as THREE.InstancedMesh).isInstancedMesh === true) out.push(o as THREE.InstancedMesh)
  })
  return out
}

/** All instanced edge objects (LineSegments over an InstancedBufferGeometry). */
function instancedEdges(root: THREE.Group): THREE.LineSegments[] {
  const out: THREE.LineSegments[] = []
  root.traverse((o) => {
    if (
      o instanceof THREE.LineSegments &&
      (o.geometry as THREE.InstancedBufferGeometry).isInstancedBufferGeometry === true
    ) {
      out.push(o)
    }
  })
  return out
}

/** All MATERIALIZED per-instance groups (`Instance_${id}`). */
function materializedGroups(root: THREE.Group): THREE.Group[] {
  const out: THREE.Group[] = []
  root.traverse((o) => {
    if (o instanceof THREE.Group && o.name.startsWith('Instance_')) out.push(o)
  })
  return out
}

function batchMaterial(mesh: THREE.InstancedMesh): THREE.MeshPhongMaterial {
  const mat = mesh.material
  return (Array.isArray(mat) ? mat[0] : mat) as THREE.MeshPhongMaterial
}

function slotMatrices(mesh: THREE.InstancedMesh): THREE.Matrix4[] {
  const out: THREE.Matrix4[] = []
  for (let i = 0; i < mesh.count; i++) {
    const m = new THREE.Matrix4()
    mesh.getMatrixAt(i, m)
    out.push(m)
  }
  return out
}

/** True when the slot matrix's linear part is all-zero (suppressed slot —
 * zero scale draws nothing; translation is kept for bounding boxes). */
function isDegenerate(m: THREE.Matrix4): boolean {
  const e = m.elements
  return [0, 1, 2, 4, 5, 6, 8, 9, 10].every((i) => e[i] === 0)
}

describe('SceneRenderer — an object the kernel cannot tessellate (#77)', () => {
  const refusal = () => {
    throw new Error('UnbridgeableHole: face FaceId(158v1) has a hole that cannot be bridged')
  }

  it('skips a standalone object that throws and still draws the others, toasting once', () => {
    const objects: Record<string, boolean> = { '1': true, '2': true }
    const scene = makeScene({ objects })
    const good = (scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh
    ;(scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh = (id: bigint) =>
      id === 1n ? refusal() : good(id)
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    const onUnrenderable = vi.fn()
    renderer.onUnrenderable = onUnrenderable
    expect(() => renderer.refresh()).not.toThrow()
    expect(renderer.getObjectGroup(1n)).toBeNull()
    expect(renderer.getObjectGroup(2n)).not.toBeNull()
    renderer.refresh()
    expect(onUnrenderable).toHaveBeenCalledTimes(1)
  })

  it('a kernel trap is not "part left out": it propagates and no toast fires', () => {
    const scene = makeScene({ objects: { '1': true } })
    ;(scene as unknown as { object_mesh: () => unknown }).object_mesh = () => {
      throw new WebAssembly.RuntimeError('unreachable')
    }
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    const onUnrenderable = vi.fn()
    renderer.onUnrenderable = onUnrenderable
    expect(() => renderer.refresh()).toThrow(WebAssembly.RuntimeError)
    expect(onUnrenderable).not.toHaveBeenCalled()
  })

  it('a placed member that throws is left out without crashing instance paths', () => {
    const scene = makeScene({
      instances: { '10': { def: 1n, pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], memberIds: [5n], memberWatertight: { '5': true } } },
    })
    ;(scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh = refusal
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    const onUnrenderable = vi.fn()
    renderer.onUnrenderable = onUnrenderable
    expect(() => renderer.refreshInstances()).not.toThrow()
    expect(() => renderer.instanceFaceParts(10n)).not.toThrow()
    expect(onUnrenderable).toHaveBeenCalledTimes(1)
  })
})

describe('SceneRenderer — double-sided rendering for open shells', () => {
  it('a watertight object keeps THREE.FrontSide', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').side).toBe(THREE.FrontSide)
  })

  it('a non-watertight (open) object renders THREE.DoubleSide', () => {
    const scene = makeScene({ objects: { '2': false } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(facesMaterial(renderer.objectsGroup, 'Object_2').side).toBe(THREE.DoubleSide)
  })

  it('re-refreshing after an edit updates the side (e.g. a leaky object closed up to watertight)', () => {
    const objects: Record<string, boolean> = { '3': false }
    const scene = makeScene({ objects })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(facesMaterial(renderer.objectsGroup, 'Object_3').side).toBe(THREE.DoubleSide)

    objects['3'] = true
    renderer.refresh()
    expect(facesMaterial(renderer.objectsGroup, 'Object_3').side).toBe(THREE.FrontSide)
  })

  it('a watertight instance member with an identity pose keeps THREE.FrontSide', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batchMaterial(batches[0]).side).toBe(THREE.FrontSide)
  })

  it('a watertight instance member with a reflected pose keeps THREE.BackSide', () => {
    const scene = makeScene({
      instances: {
        '11': { def: 101n, pose: REFLECTED_POSE, memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batchMaterial(batches[0]).side).toBe(THREE.BackSide)
  })

  it('a non-watertight instance member renders THREE.DoubleSide even with a reflected pose', () => {
    const scene = makeScene({
      instances: {
        '12': { def: 102n, pose: REFLECTED_POSE, memberIds: [1n], memberWatertight: { '1': false } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batchMaterial(batches[0]).side).toBe(THREE.DoubleSide)
  })
})

/** The mock's `object_mesh` as a spy, for call-count assertions. */
function meshSpy(scene: WasmScene): ReturnType<typeof vi.fn> {
  return (scene as unknown as { object_mesh: ReturnType<typeof vi.fn> }).object_mesh
}

describe('SceneRenderer — tangent edges (View ▸ Tangent Edges)', () => {
  const TANGENT = new Float32Array([0, 0, 0, 0, 0, 1])
  function tangentScene(extra: Parameters<typeof makeScene>[0]) {
    const scene = makeScene(extra)
    const base = scene.object_mesh as unknown as (id: bigint) => object
    ;(scene as unknown as { object_mesh: unknown }).object_mesh = vi.fn((id: bigint) => ({
      ...base(id),
      tangent_edge_positions: () => TANGENT,
      cage_edge_positions: () => new Float32Array(0),
    }))
    return scene
  }

  it('builds a hidden half-opacity line per object and shows it with the setting', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), tangentScene({ objects: { '1': true } }))
    renderer.refresh()
    expect(renderer.getTangentEdgeInfo()).toEqual({ lines: 1, visible: 0, segments: 1 })
    const group = renderer.objectsGroup.getObjectByName('Object_1') as THREE.Group
    const tangent = group.children.find(
      (c) => c instanceof THREE.LineSegments && (c.material as THREE.LineBasicMaterial).opacity === 0.5,
    ) as THREE.LineSegments
    expect((tangent.material as THREE.LineBasicMaterial).transparent).toBe(true)
    renderer.setTangentEdgesVisible(true)
    expect(renderer.getTangentEdgeInfo().visible).toBe(1)
    renderer.setTangentEdgesVisible(false)
    expect(renderer.getTangentEdgeInfo().visible).toBe(0)
  })

  it('a rebuild while the setting is on keeps the lines visible, and a plain object has none', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), tangentScene({ objects: { '1': true } }))
    renderer.setTangentEdgesVisible(true)
    renderer.refresh()
    expect(renderer.getTangentEdgeInfo().visible).toBe(1)
    renderer.refreshTouched({ objectIds: [1n] })
    expect(renderer.getTangentEdgeInfo()).toEqual({ lines: 1, visible: 1, segments: 1 })
    const plain = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    plain.refresh()
    expect(plain.getTangentEdgeInfo().lines).toBe(0)
  })

  it('disposes the tangent geometry and material with the object', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), tangentScene({ objects: { '1': true } }))
    renderer.refresh()
    const group = renderer.objectsGroup.getObjectByName('Object_1') as THREE.Group
    const tangent = group.children.find(
      (c) => c instanceof THREE.LineSegments && (c.material as THREE.LineBasicMaterial).opacity === 0.5,
    ) as THREE.LineSegments
    const geo = vi.spyOn(tangent.geometry, 'dispose')
    const mat = vi.spyOn(tangent.material as THREE.Material, 'dispose')
    renderer.refreshTouched({ objectIds: [1n] })
    expect(geo).toHaveBeenCalled()
    expect(mat).toHaveBeenCalled()
  })

  it('instanced members get a tangent batch that follows the setting', () => {
    const renderer = new SceneRenderer(
      new THREE.Scene(),
      tangentScene({
        instances: { '10': { def: 5n, memberIds: [20n], memberWatertight: { '20': true }, pose: IDENTITY_POSE } },
      }),
    )
    renderer.refresh()
    expect(renderer.getTangentEdgeInfo()).toEqual({ lines: 1, visible: 0, segments: 1 })
    renderer.setTangentEdgesVisible(true)
    expect(renderer.getTangentEdgeInfo().visible).toBe(1)
  })

  it('print edge collection includes tangent lines only while the setting is on', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), tangentScene({ objects: { '1': true } }))
    renderer.refresh()
    const off = renderer.collectPrintEdgeSegments().length
    renderer.setTangentEdgesVisible(true)
    expect(renderer.collectPrintEdgeSegments().length).toBe(off + 6)
  })
})

describe('SceneRenderer — targeted refresh (refreshTouched)', () => {
  it('rebuilds only the touched object group and leaves untouched groups alone', () => {
    const scene = makeScene({ objects: { '1': true, '2': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const untouchedBefore = renderer.objectsGroup.getObjectByName('Object_2')
    const touchedBefore = renderer.objectsGroup.getObjectByName('Object_1')
    meshSpy(scene).mockClear()

    renderer.refreshTouched({ objectIds: [1n] })

    // Only the touched object crossed the wasm boundary again.
    expect(meshSpy(scene)).toHaveBeenCalledTimes(1)
    expect(meshSpy(scene)).toHaveBeenCalledWith(1n)
    // Untouched group is the SAME THREE.Group (no dispose/re-upload);
    // the touched one was replaced.
    expect(renderer.objectsGroup.getObjectByName('Object_2')).toBe(untouchedBefore)
    expect(renderer.objectsGroup.getObjectByName('Object_1')).not.toBe(touchedBefore)
  })

  it('disposes the replaced group\'s GPU resources on a targeted rebuild', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const group = renderer.objectsGroup.getObjectByName('Object_1') as THREE.Group
    const oldFaces = group.children[0] as THREE.Mesh
    const disposeSpy = vi.spyOn(oldFaces.geometry, 'dispose')

    renderer.refreshTouched({ objectIds: [1n] })

    expect(disposeSpy).toHaveBeenCalled()
  })

  it('catches creations and deletions the caller could not enumerate (id-set diff)', () => {
    const objects: Record<string, boolean> = { '1': true, '2': true }
    const scene = makeScene({ objects })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const survivorBefore = renderer.objectsGroup.getObjectByName('Object_1')

    // A through-cut-like mutation: object 2 consumed, object 3 created —
    // the caller only knows "something changed", passes no touched ids.
    delete objects['2']
    objects['3'] = true
    renderer.refreshTouched({})

    expect(renderer.objectsGroup.getObjectByName('Object_2')).toBeUndefined()
    expect(renderer.objectsGroup.getObjectByName('Object_3')).toBeDefined()
    // The untouched survivor was not rebuilt.
    expect(renderer.objectsGroup.getObjectByName('Object_1')).toBe(survivorBefore)
  })

  it('re-pulls a live sibling placement so a solid created mid-session draws on it (ARCHITECTURE 2.11)', () => {
    // A component session is open: object 1 is the session's world member
    // (drawn by the object path) AND the member the sibling instance 10
    // draws through the inverse session pose; the kernel reports 10 as a
    // session placement. A world object 2 is then created inside the
    // session — the tool's commit names only `objectIds: [2]`, yet the
    // sibling's expanded placements now include 2 as well.
    const objects: Record<string, boolean> = { '1': true }
    const memberWatertight: Record<string, boolean> = { '1': true }
    const instances = {
      '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight },
    }
    const scene = makeScene({ objects, instances, sessionPlacements: [10n] })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(instancedBatches(renderer.instancesGroup)).toHaveLength(1)

    objects['2'] = true
    instances['10'].memberIds.push(2n)
    instances['10'].memberWatertight['2'] = true
    renderer.refreshTouched({ objectIds: [2n] })

    // The new solid draws twice: once as a world object, once instanced
    // on the sibling — a second batch, with the sibling's slot in it.
    expect(renderer.objectsGroup.getObjectByName('Object_2')).toBeDefined()
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(2)
    for (const b of batches) expect(b.count).toBe(1)

    // And a session edit on the shared member re-pulls its mesh for the
    // sibling batch too (the dirty-member path), not just the object group.
    meshSpy(scene).mockClear()
    renderer.refreshTouched({ objectIds: [1n] })
    expect(meshSpy(scene).mock.calls.filter((c) => c[0] === 1n).length).toBeGreaterThanOrEqual(2)
  })

  it('a touched instance updates its batch slot in place, without re-pulling shared member geometry', () => {
    const instances = {
      '10': { def: 100n, pose: [...IDENTITY_POSE], memberIds: [1n], memberWatertight: { '1': true } },
      '11': { def: 100n, pose: [...IDENTITY_POSE], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batchBefore = instancedBatches(renderer.instancesGroup)[0]
    meshSpy(scene).mockClear()

    // Move instance 10 by +5 in X (row-major 3×4: tx is element 3).
    instances['10'].pose = [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0]
    renderer.refreshTouched({ instanceIds: [10n] })

    // Member cache intact (a pose change never invalidates def geometry),
    // and the batch is the SAME object — no GPU buffer rebuild.
    expect(meshSpy(scene)).not.toHaveBeenCalled()
    const batchAfter = instancedBatches(renderer.instancesGroup)[0]
    expect(batchAfter).toBe(batchBefore)
    // One slot carries the new translation; the other is untouched.
    const tx = slotMatrices(batchAfter).map((m) => m.elements[12])
    expect(tx).toContain(5)
    expect(tx).toContain(0)
    // The instanced edge rows follow the same pose (imRow0.w = tx).
    const edgeGeo = instancedEdges(renderer.instancesGroup)[0]
      .geometry as THREE.InstancedBufferGeometry
    const row0 = edgeGeo.getAttribute('imRow0') as THREE.InstancedBufferAttribute
    const edgeTx = [row0.getW(0), row0.getW(1)]
    expect(edgeTx).toContain(5)
    expect(edgeTx).toContain(0)
  })

  it('a def-member edit rebuilds the member batch once for ALL placements', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batchBefore = instancedBatches(renderer.instancesGroup)[0]
    meshSpy(scene).mockClear()

    // e.g. push_pull_in_component / painting instanced geometry commits the
    // definition MEMBER object id (1n).
    renderer.refreshTouched({ objectIds: [1n] })

    // Shared geometry re-pulled exactly once (cache dropped, then re-filled
    // by the batch rebuild), and the batch replaced, still covering both
    // placements.
    expect(meshSpy(scene)).toHaveBeenCalledTimes(1)
    expect(meshSpy(scene)).toHaveBeenCalledWith(1n)
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batches[0]).not.toBe(batchBefore)
    expect(batches[0].count).toBe(2)
  })

  it('a touched component id also rebuilds the member batches (components_touched path)', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batchBefore = instancedBatches(renderer.instancesGroup)[0]
    meshSpy(scene).mockClear()

    renderer.refreshTouched({ componentIds: [100n] })

    expect(meshSpy(scene)).toHaveBeenCalledTimes(1)
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batches[0]).not.toBe(batchBefore)
  })

  it('a definition member BORN by an in-instance op (Follow Me / extrude-in-instance) renders on every instance, from objectIds alone (component-edit-parity gap)', () => {
    // Mirrors the real commit path: `follow_me_around_face_in_instance` /
    // `extrude_region_in_instance` return only the new member's own object
    // id (no DocChange, no instance/component id) — Viewport's commit
    // handler for both tools calls exactly `refreshTouched({ objectIds:
    // [objectId] })`. The new member is a definition member, so it is
    // excluded from `object_ids()` (world objects only) and was never
    // cached, so a naive "invalidate if cached" check misses it entirely.
    const instances: Record<
      string,
      { def: bigint; pose: number[]; memberIds: bigint[]; memberWatertight: Record<string, boolean> }
    > = {
      '10': { def: 100n, pose: [...IDENTITY_POSE], memberIds: [1n], memberWatertight: { '1': true } },
      '11': { def: 100n, pose: [...IDENTITY_POSE], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(instancedBatches(renderer.instancesGroup)).toHaveLength(1)

    // The definition gains a second member (2n) — the kernel lands it on
    // every instance of the definition at once, exactly like a sweep or an
    // extrude committed inside one instance's own editing context.
    instances['10'].memberIds = [1n, 2n]
    instances['10'].memberWatertight = { ...instances['10'].memberWatertight, '2': true }
    instances['11'].memberIds = [1n, 2n]
    instances['11'].memberWatertight = { ...instances['11'].memberWatertight, '2': true }

    renderer.refreshTouched({ objectIds: [2n] })

    const batches = instancedBatches(renderer.instancesGroup)
    const newMemberBatch = batches.find((b) => b.name.startsWith('InstanceBatch_2_'))
    expect(newMemberBatch).toBeDefined()
    // BOTH instances gained render geometry for the new member, not just
    // whichever instance happened to be edited.
    expect(newMemberBatch?.count).toBe(2)
  })

  it('full refresh() still rebuilds every group (fallback path unchanged)', () => {
    const scene = makeScene({ objects: { '1': true, '2': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const g1 = renderer.objectsGroup.getObjectByName('Object_1')
    const g2 = renderer.objectsGroup.getObjectByName('Object_2')
    meshSpy(scene).mockClear()

    renderer.refresh()

    expect(meshSpy(scene)).toHaveBeenCalledTimes(2)
    expect(renderer.objectsGroup.getObjectByName('Object_1')).not.toBe(g1)
    expect(renderer.objectsGroup.getObjectByName('Object_2')).not.toBe(g2)
  })

  it('refreshTouched returns the full watertight map, like refresh()', () => {
    const scene = makeScene({ objects: { '1': true, '2': false } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    const wt = renderer.refreshTouched({ objectIds: [1n] })

    expect(wt.get(1n)).toBe(true)
    expect(wt.get(2n)).toBe(false)
  })
})

describe('SceneRenderer — GPU-instanced placements (RR16)', () => {
  /** Three placements of one single-member definition. */
  function threePlacements() {
    return makeScene({
      instances: {
        '10': { def: 100n, pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
        '12': { def: 100n, pose: [1, 0, 0, 4, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
  }

  it('N placements of one definition draw as ONE batch (InstancedMesh + instanced edges), not N groups', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), threePlacements())
    renderer.refresh()

    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batches[0].count).toBe(3)
    const edges = instancedEdges(renderer.instancesGroup)
    expect(edges).toHaveLength(1)
    expect((edges[0].geometry as THREE.InstancedBufferGeometry).instanceCount).toBe(3)
    expect(materializedGroups(renderer.instancesGroup)).toHaveLength(0)

    // Draw-object count via traversal: exactly 2 renderable objects (the
    // batch mesh + the batch edges) regardless of placement count.
    let drawObjects = 0
    renderer.instancesGroup.traverse((o) => {
      if ((o as THREE.Mesh).isMesh === true || o instanceof THREE.LineSegments) drawObjects++
    })
    expect(drawObjects).toBe(2)

    // Every slot carries its placement's translation.
    const tx = slotMatrices(batches[0]).map((m) => m.elements[12]).sort()
    expect(tx).toEqual([0, 2, 4])
  })

  it('selecting an instance materializes it (orange edges) and zero-scales its batch slot; deselecting restores it', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), threePlacements())
    renderer.refresh()

    renderer.setSelectedInstances([11n])

    const group = renderer.instancesGroup.getObjectByName('Instance_11') as THREE.Group
    expect(group).toBeDefined()
    const edgeLines = group.children.find((c) => c instanceof THREE.LineSegments) as THREE.LineSegments
    expect((edgeLines.material as THREE.LineBasicMaterial).color.getHex()).toBe(0xffaa00)
    // The materialized group carries the placement pose.
    expect(group.matrix.elements[12]).toBe(2)
    // Its batch slot is suppressed (zero linear part, translation kept);
    // the other two slots still draw.
    const batch = instancedBatches(renderer.instancesGroup)[0]
    const slots = slotMatrices(batch)
    expect(slots.filter(isDegenerate)).toHaveLength(1)
    expect(slots.find(isDegenerate)?.elements[12]).toBe(2)

    renderer.setSelectedInstances([])

    expect(renderer.instancesGroup.getObjectByName('Instance_11')).toBeUndefined()
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(0)
  })

  it('highlights only selected definition members in the active placement', () => {
    const scene = makeScene({
      instances: {
        '10': {
          def: 100n,
          pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0],
          memberIds: [1n, 2n],
          memberWatertight: { '1': true, '2': true },
        },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelectedInstanceMembers(10n, [2n])

    const group = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    const first = group.getObjectByName('InstanceEdge_10_1_0') as THREE.LineSegments
    const second = group.getObjectByName('InstanceEdge_10_2_1') as THREE.LineSegments
    expect((first.material as THREE.LineBasicMaterial).color.getHex()).not.toBe(0xffaa00)
    expect((second.material as THREE.LineBasicMaterial).color.getHex()).toBe(0xffaa00)

    renderer.setSelectedInstanceMembers(10n, [])
    expect((second.material as THREE.LineBasicMaterial).color.getHex()).not.toBe(0xffaa00)
  })

  it('hidden instances zero their slot without materializing; setHidden round-trips', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), threePlacements())
    renderer.refresh()
    const batch = instancedBatches(renderer.instancesGroup)[0]

    renderer.setHidden([], [10n])

    expect(materializedGroups(renderer.instancesGroup)).toHaveLength(0)
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)

    renderer.setHidden([], [])

    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(0)
  })

  it('reflected placements split into their own bucket with BackSide', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: REFLECTED_POSE, memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(2)
    expect(batches.map((b) => b.count)).toEqual([1, 1])
    const sides = batches.map((b) => batchMaterial(b).side).sort()
    expect(sides).toEqual([THREE.FrontSide, THREE.BackSide].sort())
    expect(instancedEdges(renderer.instancesGroup)).toHaveLength(2)
  })

  it('a selected reflected placement materializes with FrontSide (renderer already flips winding for det<0 world matrices)', () => {
    const scene = makeScene({
      instances: {
        '11': { def: 101n, pose: REFLECTED_POSE, memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    renderer.setSelectedInstances([11n])

    const group = renderer.instancesGroup.getObjectByName('Instance_11') as THREE.Group
    expect(group).toBeDefined()
    // The materialized group carries the reflected pose as an Object3D
    // matrix — WebGLRenderer reverses the front-face winding for any Mesh
    // whose world matrix has a negative determinant, so the materials must
    // stay FrontSide. BackSide here double-flips: the solid renders
    // inside-out and per-face paint disappears behind the culled faces.
    expect(group.matrix.determinant()).toBeLessThan(0)
    const faceMesh = group.children.find((c) => (c as THREE.Mesh).isMesh === true) as THREE.Mesh
    const mats = Array.isArray(faceMesh.material) ? faceMesh.material : [faceMesh.material]
    expect(mats.length).toBeGreaterThan(0)
    for (const m of mats) {
      expect((m as THREE.MeshPhongMaterial).side).toBe(THREE.FrontSide)
    }
    // The batch bucket keeps its BackSide compensation — there the pose
    // lives in a per-slot shader attribute the renderer's determinant
    // check cannot see.
    const batch = instancedBatches(renderer.instancesGroup)[0]
    expect(batchMaterial(batch).side).toBe(THREE.BackSide)
  })

  it('a non-watertight member of a selected reflected placement still materializes DoubleSide', () => {
    const scene = makeScene({
      instances: {
        '12': { def: 102n, pose: REFLECTED_POSE, memberIds: [1n], memberWatertight: { '1': false } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    renderer.setSelectedInstances([12n])

    const group = renderer.instancesGroup.getObjectByName('Instance_12') as THREE.Group
    const faceMesh = group.children.find((c) => (c as THREE.Mesh).isMesh === true) as THREE.Mesh
    const mats = Array.isArray(faceMesh.material) ? faceMesh.material : [faceMesh.material]
    for (const m of mats) {
      expect((m as THREE.MeshPhongMaterial).side).toBe(THREE.DoubleSide)
    }
  })

  it('getInstanceGroup materializes on demand for transform preview and restores on the next refresh', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), threePlacements())
    renderer.refresh()
    expect(materializedGroups(renderer.instancesGroup)).toHaveLength(0)

    const group = renderer.getInstanceGroup(12n)

    expect(group).not.toBeNull()
    expect(group?.name).toBe('Instance_12')
    expect(renderer.instancesGroup.getObjectByName('Instance_12')).toBe(group)
    const batch = instancedBatches(renderer.instancesGroup)[0]
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)

    // The commit that ends a preview refreshes the scene — the placement
    // returns to its batch.
    renderer.refreshTouched({})

    expect(renderer.instancesGroup.getObjectByName('Instance_12')).toBeUndefined()
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(0)
  })

  it('a selected instance survives a full refresh materialized (selection re-applied)', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), threePlacements())
    renderer.refresh()
    renderer.setSelectedInstances([10n])

    renderer.refresh()

    const group = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    expect(group).toBeDefined()
    const edgeLines = group.children.find((c) => c instanceof THREE.LineSegments) as THREE.LineSegments
    expect((edgeLines.material as THREE.LineBasicMaterial).color.getHex()).toBe(0xffaa00)
  })

  it('buildExportScene still emits node-per-instance with shared geometry', () => {
    const scene = makeScene({
      objects: { '1': true },
      instances: {
        '10': { def: 100n, pose: [1, 0, 0, 3, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [2n], memberWatertight: { '2': true } },
        '11': { def: 100n, pose: IDENTITY_POSE, memberIds: [2n], memberWatertight: { '2': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    const root = renderer.buildExportScene()

    expect(root.getObjectByName('Object_1')).toBeDefined()
    const node10 = root.getObjectByName('Instance_10') as THREE.Group
    const node11 = root.getObjectByName('Instance_11') as THREE.Group
    expect(node10).toBeDefined()
    expect(node11).toBeDefined()
    // The node carries the pose as a node transform.
    expect(node10.matrix.elements[12]).toBe(3)
    const member = node10.getObjectByName('Instance_10_member_2_0') as THREE.Mesh
    expect(member).toBeDefined()
    // Geometry is shared by reference with the live batch; materials are
    // fresh MeshStandardMaterial.
    const batch = instancedBatches(renderer.instancesGroup)[0]
    expect(member.geometry).toBe(batch.geometry)
    const mat = Array.isArray(member.material) ? member.material[0] : member.material
    expect((mat as THREE.MeshStandardMaterial).isMeshStandardMaterial).toBe(true)

    renderer.disposeExportScene(root)
  })

  it('adding a placement of an existing definition rebuilds its batch to cover it', () => {
    const instances: Record<string, { def: bigint; pose: number[]; memberIds: bigint[]; memberWatertight: Record<string, boolean> }> = {
      '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(instancedBatches(renderer.instancesGroup)[0].count).toBe(1)

    instances['11'] = { def: 100n, pose: [1, 0, 0, 7, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } }
    renderer.refreshTouched({ instanceIds: [11n] })

    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches).toHaveLength(1)
    expect(batches[0].count).toBe(2)
    const tx = slotMatrices(batches[0]).map((m) => m.elements[12]).sort()
    expect(tx).toEqual([0, 7])
  })

  describe('a member the definition hides', () => {
    it('suppresses its slot in every placement, and shows it again when setHidden finds it shown', () => {
      const placements: MockPlacement[] = [
        { memberId: 1n, localPose: IDENTITY_LOCAL_POSE },
        { memberId: 2n, localPose: IDENTITY_LOCAL_POSE, hidden: true },
      ]
      const inst = (x: number) => ({
        def: 100n,
        pose: [1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0],
        memberIds: [1n, 2n],
        memberWatertight: { '1': true, '2': true },
        placements,
      })
      const scene = makeScene({ instances: { '10': inst(0), '11': inst(5) } })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()
      const slots = (member: bigint) => {
        const batch = instancedBatches(renderer.instancesGroup).find((b) => b.name.startsWith(`InstanceBatch_${member}_`))
        if (batch === undefined) throw new Error(`no batch for member ${member}`)
        return slotMatrices(batch)
      }
      expect(slots(1n).every((m) => !isDegenerate(m))).toBe(true)
      expect(slots(2n).every((m) => isDegenerate(m))).toBe(true)

      // The member's tag is shown again: the next setHidden re-reads it.
      placements[1] = { ...placements[1], hidden: false }
      renderer.setHidden([], [])
      expect(slots(2n).every((m) => !isDegenerate(m))).toBe(true)
    })
  })

  describe('nested definitions — repeated placements of one member', () => {
    it('one instance whose expanded members list the same member twice with different local poses gets two slots with distinct composed matrices', () => {
      const scene = makeScene({
        instances: {
          '10': {
            def: 100n,
            pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0], // instance translated +5 in X
            memberIds: [1n, 1n], // the SAME member, placed twice
            memberWatertight: { '1': true },
            placements: [
              { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] }, // def-local -1 in X
              { memberId: 1n, localPose: [1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0] },  // def-local +1 in X
            ],
          },
        },
      })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()

      // Still one batch (one member, one bucket) — but with TWO slots.
      const batches = instancedBatches(renderer.instancesGroup)
      expect(batches).toHaveLength(1)
      expect(batches[0].count).toBe(2)

      // World X = instance pose (5) composed with each placement's own
      // local pose (-1 / +1) — two DISTINCT slot matrices, not one slot
      // written twice or a slot dropped for the repeat.
      const tx = slotMatrices(batches[0]).map((m) => m.elements[12]).sort((a, b) => a - b)
      expect(tx).toEqual([4, 6])
    })

    it('a placement-only pose change (member sequence unchanged) takes the fast in-place write path, not a rebuild', () => {
      const instances: Record<string, {
        def: bigint
        pose: number[]
        memberIds: bigint[]
        memberWatertight: Record<string, boolean>
        placements?: { memberId: bigint; localPose: number[] }[]
      }> = {
        '10': {
          def: 100n,
          pose: IDENTITY_POSE,
          memberIds: [1n, 1n],
          memberWatertight: { '1': true },
          placements: [
            { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] },
            { memberId: 1n, localPose: [1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0] },
          ],
        },
      }
      const scene = makeScene({ instances })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()
      const batchBefore = instancedBatches(renderer.instancesGroup)[0]
      meshSpy(scene).mockClear()

      // Only the SECOND placement's local pose moves (1 -> 3); the member
      // sequence (memberId per index) is unchanged, so this must NOT
      // rebuild the batch.
      instances['10'].placements = [
        { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] },
        { memberId: 1n, localPose: [1, 0, 0, 3, 0, 1, 0, 0, 0, 0, 1, 0] },
      ]
      renderer.refreshTouched({ instanceIds: [10n] })

      // Member cache intact (a pose-only change never invalidates def
      // geometry) and the batch is the SAME object — no GPU buffer rebuild.
      expect(meshSpy(scene)).not.toHaveBeenCalled()
      const batchAfter = instancedBatches(renderer.instancesGroup)[0]
      expect(batchAfter).toBe(batchBefore)
      const tx = slotMatrices(batchAfter).map((m) => m.elements[12]).sort((a, b) => a - b)
      expect(tx).toEqual([-1, 3])
    })

    it('_materialize builds one face/edge mesh per placement, each transformed by its own local pose', () => {
      const scene = makeScene({
        instances: {
          '10': {
            def: 100n,
            pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0],
            memberIds: [1n, 1n],
            memberWatertight: { '1': true },
            placements: [
              { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] },
              { memberId: 1n, localPose: [1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0] },
            ],
          },
        },
      })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()
      renderer.setSelectedInstances([10n]) // force materialization

      const group = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
      expect(group).toBeDefined()
      // The group itself carries only the INSTANCE pose (+5 in X).
      expect(group.matrix.elements[12]).toBe(5)

      const first = group.getObjectByName('InstanceFace_10_1_0') as THREE.Mesh
      const second = group.getObjectByName('InstanceFace_10_1_1') as THREE.Mesh
      expect(first).toBeDefined()
      expect(second).toBeDefined()
      // Each child mesh carries its OWN placement's def-local pose.
      expect(first.matrix.elements[12]).toBe(-1)
      expect(second.matrix.elements[12]).toBe(1)
    })

    it('buildExportScene emits one child mesh per placement, transformed by its own local pose', () => {
      const scene = makeScene({
        instances: {
          '10': {
            def: 100n,
            pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0],
            memberIds: [1n, 1n],
            memberWatertight: { '1': true },
            placements: [
              { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] },
              { memberId: 1n, localPose: [1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0] },
            ],
          },
        },
      })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()

      const root = renderer.buildExportScene()
      const node = root.getObjectByName('Instance_10') as THREE.Group
      expect(node.matrix.elements[12]).toBe(5)
      const first = node.getObjectByName('Instance_10_member_1_0') as THREE.Mesh
      const second = node.getObjectByName('Instance_10_member_1_1') as THREE.Mesh
      expect(first).toBeDefined()
      expect(second).toBeDefined()
      expect(first.matrix.elements[12]).toBe(-1)
      expect(second.matrix.elements[12]).toBe(1)

      renderer.disposeExportScene(root)
    })

    it('a mirrored LOCAL pose buckets its placement separately even under a plain outer instance pose, and re-batches independently of its sibling placement (review regression guard)', () => {
      // Outer instance pose is a plain identity — the bug this guards
      // against bucketed every placement of an instance by the OUTER pose
      // alone, so a nested member mirrored only in its LOCAL pose rendered
      // inside-out (batched FrontSide instead of BackSide).
      const instances: Record<string, {
        def: bigint
        pose: number[]
        memberIds: bigint[]
        memberWatertight: Record<string, boolean>
        placements?: { memberId: bigint; localPose: number[] }[]
      }> = {
        '10': {
          def: 100n,
          pose: IDENTITY_POSE,
          memberIds: [1n, 1n], // the same member, placed twice
          memberWatertight: { '1': true },
          placements: [
            { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] }, // plain, tx=-1
            { memberId: 1n, localPose: [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0] }, // mirrored (det<0), tx=1
          ],
        },
      }
      const scene = makeScene({ instances })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()

      // The two placements of the SAME member land in DIFFERENT buckets —
      // two batches, one FrontSide (the plain placement) and one BackSide
      // (the locally-mirrored placement) — not one shared bucket.
      let batches = instancedBatches(renderer.instancesGroup)
      expect(batches).toHaveLength(2)
      expect(batches.map((b) => b.count)).toEqual([1, 1])
      const bySide = new Map(batches.map((b) => [batchMaterial(b).side, b]))
      expect([...bySide.keys()].sort()).toEqual([THREE.FrontSide, THREE.BackSide].sort())
      expect(slotMatrices(bySide.get(THREE.FrontSide)!)[0].elements[12]).toBe(-1)
      expect(slotMatrices(bySide.get(THREE.BackSide)!)[0].elements[12]).toBe(1)

      // Flip ONLY the second placement's local pose sign back to plain
      // (mirrored -> unmirrored); the first placement's local pose is
      // untouched.
      instances['10'].placements = [
        { memberId: 1n, localPose: [1, 0, 0, -1, 0, 1, 0, 0, 0, 0, 1, 0] },
        { memberId: 1n, localPose: [1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0] },
      ]
      renderer.refreshTouched({ instanceIds: [10n] })

      // Both placements now share the plain (FrontSide) bucket — the second
      // placement's bucket moved on its own; the first placement's slot
      // (tx=-1) survives untouched, and no BackSide batch remains.
      batches = instancedBatches(renderer.instancesGroup)
      expect(batches).toHaveLength(1)
      expect(batchMaterial(batches[0]).side).toBe(THREE.FrontSide)
      const tx = slotMatrices(batches[0]).map((m) => m.elements[12]).sort((a, b) => a - b)
      expect(tx).toEqual([-1, 1])
    })
  })
})

describe('buildInstancePreviewClone — drag ghost sits on the selected instance', () => {
  /** World-space bounding-box center of an object (after world matrices update). */
  function worldCenter(obj: THREE.Object3D): THREE.Vector3 {
    return new THREE.Box3().setFromObject(obj).getCenter(new THREE.Vector3())
  }

  // Definition-local geometry (one triangle + one edge) spans x[0,1] y[0,1]
  // z[0,0]; its local bbox center is (0.5, 0.5, 0). The OLD buggy clone reset
  // the pose to identity, so the ghost sat here regardless of the placement.
  const DEF_ORIGIN_CENTER: [number, number, number] = [0.5, 0.5, 0]

  // Poses with axis-aligned (diagonal) linear parts so the transformed AABB
  // center is exactly the pose applied to the local center — covers the four
  // cases the bug report names: plain, translated-far, mirrored, scaled.
  const cases: Array<[string, number[]]> = [
    ['plain (identity)', IDENTITY_POSE],
    ['translated far from the origin', [1, 0, 0, 100, 0, 1, 0, -50, 0, 0, 1, 30]],
    ['mirrored (negative determinant)', REFLECTED_POSE],
    ['non-uniformly scaled', [2, 0, 0, 4, 0, 3, 0, -7, 0, 0, 0.5, 9]],
  ]

  for (const [label, pose] of cases) {
    it(`preview world center matches the instance, not the definition origin — ${label}`, () => {
      const scene3 = new THREE.Scene()
      const renderer = new SceneRenderer(scene3, makeScene({
        instances: {
          '20': { def: 200n, pose, memberIds: [1n], memberWatertight: { '1': true } },
        },
      }))
      renderer.refresh()

      const live = renderer.getInstanceGroup(20n)
      expect(live).not.toBeNull()
      const preview = buildInstancePreviewClone(live)
      expect(preview).not.toBeNull()
      scene3.add(preview!)
      scene3.updateMatrixWorld(true)

      const previewC = worldCenter(preview!)
      const liveC = worldCenter(live!)
      expect(previewC.x).toBeCloseTo(liveC.x, 6)
      expect(previewC.y).toBeCloseTo(liveC.y, 6)
      expect(previewC.z).toBeCloseTo(liveC.z, 6)
    })
  }

  it('a far placement ghost sits at the placement, not the definition origin (regression guard)', () => {
    const scene3 = new THREE.Scene()
    const renderer = new SceneRenderer(scene3, makeScene({
      instances: {
        '20': { def: 200n, pose: [1, 0, 0, 100, 0, 1, 0, -50, 0, 0, 1, 30], memberIds: [1n], memberWatertight: { '1': true } },
      },
    }))
    renderer.refresh()

    const preview = buildInstancePreviewClone(renderer.getInstanceGroup(20n))!
    scene3.add(preview)
    scene3.updateMatrixWorld(true)

    const c = worldCenter(preview)
    // Pose applied to the local center (0.5, 0.5, 0): (100.5, -49.5, 30).
    expect(c.x).toBeCloseTo(100.5, 6)
    expect(c.y).toBeCloseTo(-49.5, 6)
    expect(c.z).toBeCloseTo(30, 6)
    // NOT at the definition origin — the exact symptom the maintainer saw.
    expect(c.distanceTo(new THREE.Vector3(...DEF_ORIGIN_CENTER))).toBeGreaterThan(50)
  })

  it('selecting the SECOND of two far-apart placements ghosts on the second, not the first', () => {
    const scene3 = new THREE.Scene()
    const renderer = new SceneRenderer(scene3, makeScene({
      instances: {
        '20': { def: 200n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
        '21': { def: 200n, pose: [1, 0, 0, 80, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    }))
    renderer.refresh()

    const preview = buildInstancePreviewClone(renderer.getInstanceGroup(21n))!
    scene3.add(preview)
    scene3.updateMatrixWorld(true)

    const c = worldCenter(preview)
    // The second placement is at x≈80.5, not the first at x≈0.5.
    expect(c.x).toBeCloseTo(80.5, 6)
  })

  it('driving the wrapper position translates the ghost from the instance pose', () => {
    const scene3 = new THREE.Scene()
    const renderer = new SceneRenderer(scene3, makeScene({
      instances: {
        '20': { def: 200n, pose: [1, 0, 0, 100, 0, 1, 0, -50, 0, 0, 1, 30], memberIds: [1n], memberWatertight: { '1': true } },
      },
    }))
    renderer.refresh()

    const preview = buildInstancePreviewClone(renderer.getInstanceGroup(20n))!
    scene3.add(preview)
    scene3.updateMatrixWorld(true)
    const start = worldCenter(preview)

    // Mirror how MoveTool drives the ghost: set the outer wrapper's position
    // to the world-space drag delta.
    preview.position.set(3, 7, -2)
    scene3.updateMatrixWorld(true)
    const moved = worldCenter(preview)

    expect(moved.x).toBeCloseTo(start.x + 3, 6)
    expect(moved.y).toBeCloseTo(start.y + 7, 6)
    expect(moved.z).toBeCloseTo(start.z - 2, 6)
  })
})

describe('group drag preview + scale pivot include leaf INSTANCES, not just objects', () => {
  // A group of one world object (near the origin) and one component instance
  // placed far away in +X. The object's mesh spans x[0,1]; the instance is at
  // x≈100. `node_leaf_objects` stops at instances, so a group preview built
  // from it alone would omit the instance entirely.
  function groupOfObjectAndFarInstance() {
    return new SceneRenderer(new THREE.Scene(), makeScene({
      objects: { '1': true },
      instances: {
        '20': { def: 200n, pose: [1, 0, 0, 100, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [2n], memberWatertight: { '2': true } },
      },
    }))
  }

  // Minimal wasm surface the group-preview / pivot enumeration needs: a group
  // whose members are the world object AND the placed instance.
  const groupMembersScene = {
    group_members: () => [
      { kind: 'object', id: 1n },
      { kind: 'instance', id: 20n },
    ],
  } as unknown as WasmScene

  const groupNode: NodeRef = { kind: 'group', id: 999n }

  it('the group drag ghost spans BOTH the object and the far instance', () => {
    const renderer = groupOfObjectAndFarInstance()
    renderer.refresh()

    const preview = buildSelectionPreview(
      groupMembersScene,
      renderer.objectsGroup,
      (id) => renderer.getInstanceGroup(id),
      [groupNode],
    )
    expect(preview).not.toBeNull()

    const scene3 = new THREE.Scene()
    scene3.add(preview!)
    scene3.updateMatrixWorld(true)
    const box = new THREE.Box3().setFromObject(preview!)

    // Object leaf contributes near the origin; instance leaf contributes at
    // x≈100. Without the instance the ghost would stop near x=1 (the bug).
    expect(box.min.x).toBeLessThan(1.5)
    expect(box.max.x).toBeGreaterThan(99)
  })

  it('ScaleTool pivot for the group sits at the combined center, not just the object', () => {
    const renderer = groupOfObjectAndFarInstance()
    renderer.refresh()

    const tool = new ScaleTool(
      groupMembersScene,
      new THREE.Group(),
      renderer.objectsGroup,
      [],
      () => { /* onCommit */ },
      () => { /* onToast */ },
      (id) => renderer.getInstanceGroup(id),
    )
    // `_selectionCenter` became `_selectionBox` (the nonuniform-scale gizmo
    // needs the full box, not just its center) — derive the center the same
    // way the tool itself now does.
    const box = (tool as unknown as {
      _selectionBox(nodes: NodeRef[]): THREE.Box3 | null
    })._selectionBox([groupNode])

    expect(box).not.toBeNull()
    const center = box!.getCenter(new THREE.Vector3())
    // Object center x≈0.5, instance center x≈100.5 → combined center x≈50.5.
    // Object-only (the bug) would land near x≈0.5.
    expect(center.x).toBeGreaterThan(40)
    expect(center.x).toBeLessThan(60)
  })
})

describe('SceneRenderer — selection highlight survives object rebuilds', () => {
  const EDGE_SELECTED = 0xffaa00
  const EDGE_NORMAL = 0x1a1a1a

  /** The edge-lines material color of the named object group. */
  function edgeColorOf(root: THREE.Group, name: string): number {
    const group = root.getObjectByName(name)
    if (group === undefined) throw new Error(`no group named ${name}`)
    const edges = group.children[1] as THREE.LineSegments
    return (edges.material as THREE.LineBasicMaterial).color.getHex()
  }

  it('a selected object keeps its orange edges across a targeted refresh (transform-commit path)', () => {
    // The maintainer's repro: rotate a selected cube 90° — the commit's
    // targeted refresh rebuilt the object's scene nodes and the outline
    // vanished while the Outliner still showed it selected. The rebuild
    // must re-apply the highlight to the fresh nodes.
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelected([1n])
    expect(edgeColorOf(renderer.objectsGroup, 'Object_1')).toBe(EDGE_SELECTED)

    renderer.refreshTouched({ objectIds: [1n] })
    expect(edgeColorOf(renderer.objectsGroup, 'Object_1')).toBe(EDGE_SELECTED)
  })

  it('a selected object keeps its orange edges across a full refresh (boolean/undo path)', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelected([1n])

    renderer.refresh()
    expect(edgeColorOf(renderer.objectsGroup, 'Object_1')).toBe(EDGE_SELECTED)
  })

  it('deselecting after a rebuild restores the normal edge color (selection list bookkeeping)', () => {
    // Guards the fix's bookkeeping: the rebuilt object must be BACK in the
    // renderer's selected list, or a later setSelected([]) would skip the
    // restore and strand the orange edges.
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelected([1n])
    renderer.refreshTouched({ objectIds: [1n] })

    renderer.setSelected([])
    expect(edgeColorOf(renderer.objectsGroup, 'Object_1')).toBe(EDGE_NORMAL)
  })

  it('a deleted object drops cleanly out of the selection list (no resurrection)', () => {
    const objects: Record<string, boolean> = { '1': true, '2': true }
    const scene = makeScene({ objects })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelected([1n, 2n])

    delete objects['2']
    renderer.refresh()
    expect(renderer.objectsGroup.getObjectByName('Object_2')).toBeUndefined()
    // The survivor keeps its highlight; the dead id is gone from the list.
    expect(edgeColorOf(renderer.objectsGroup, 'Object_1')).toBe(EDGE_SELECTED)
    renderer.setSelected([])
    expect(edgeColorOf(renderer.objectsGroup, 'Object_1')).toBe(EDGE_NORMAL)
  })
})

describe('SceneRenderer — instance-aware bounds for zoom-extents (RR17)', () => {
  it('batch edge geometry bounds follow the instance poses, not the definition-space soup', () => {
    // One placement far from the origin. The edge geometry's own position
    // attribute spans [0,1] in definition space; without the bounds
    // delegation to the face InstancedMesh, Box3.expandByObject would union
    // in that phantom region at the origin.
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: [1, 0, 0, 100, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    const box = new THREE.Box3().expandByObject(renderer.instancesGroup)
    expect(box.min.x).toBeGreaterThanOrEqual(99)
    expect(box.max.x).toBeLessThanOrEqual(102)

    // The bounding sphere delegates the same way.
    const edgeGeo = instancedEdges(renderer.instancesGroup)[0].geometry
    edgeGeo.computeBoundingSphere()
    expect(edgeGeo.boundingSphere?.center.x).toBeGreaterThanOrEqual(99)
  })

  it('a pose fast-path write invalidates the edge bounds (zoom-extents follows the move)', () => {
    const instances = {
      '10': { def: 100n, pose: [...IDENTITY_POSE], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    // Compute (and thereby cache) the bounds once at the identity pose.
    const before = new THREE.Box3().expandByObject(renderer.instancesGroup)
    expect(before.max.x).toBeLessThanOrEqual(2)

    // Move the instance via the in-place slot-write fast path.
    instances['10'].pose = [1, 0, 0, 50, 0, 1, 0, 0, 0, 0, 1, 0]
    renderer.refreshTouched({ instanceIds: [10n] })

    const after = new THREE.Box3().expandByObject(renderer.instancesGroup)
    expect(after.min.x).toBeGreaterThanOrEqual(49)
    expect(after.max.x).toBeLessThanOrEqual(52)
  })

  it('a hidden placement contributes nothing to bounds, not even its translation', () => {
    // The guest-house regression: a file-hidden stray instance ~900 m out.
    // Its degenerate slot keeps the translation (so restoring is a matrix
    // write), but bounds must skip it entirely — otherwise zoom-extents
    // frames the stray and the camera re-frames past its own far plane.
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: [...IDENTITY_POSE], memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: [1, 0, 0, -921, 0, 1, 0, -144, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setHidden([], [11n])

    const box = new THREE.Box3().expandByObject(renderer.instancesGroup)
    expect(box.min.x).toBeGreaterThanOrEqual(-1)
    expect(box.max.x).toBeLessThanOrEqual(2)

    // Unhide: the stray placement's true pose returns to the bounds.
    renderer.setHidden([], [])
    const unhidden = new THREE.Box3().expandByObject(renderer.instancesGroup)
    expect(unhidden.min.x).toBeLessThanOrEqual(-920)
  })

  it('a batch whose every placement is hidden yields empty bounds', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: [1, 0, 0, 77, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setHidden([], [10n])

    const box = new THREE.Box3().expandByObject(renderer.instancesGroup)
    expect(box.isEmpty()).toBe(true)
  })
})

describe('SceneRenderer — hidden/selected/isolation interactions (RR17)', () => {
  /** Three placements of one single-member definition, with mutable poses. */
  function threePlacementsMutable() {
    const instances: Record<string, { def: bigint; pose: number[]; memberIds: bigint[]; memberWatertight: Record<string, boolean> }> = {
      '10': { def: 100n, pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      '11': { def: 100n, pose: [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      '12': { def: 100n, pose: [1, 0, 0, 4, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
    }
    return { instances, scene: makeScene({ instances }) }
  }

  it('hiding a selected (materialized) instance hides its Group; unhide restores visibility, slot stays suppressed', () => {
    const { scene } = threePlacementsMutable()
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelectedInstances([11n])
    const group = renderer.instancesGroup.getObjectByName('Instance_11') as THREE.Group
    const batch = instancedBatches(renderer.instancesGroup)[0]
    expect(group.visible).toBe(true)

    renderer.setHidden([], [11n])

    expect(group.visible).toBe(false)
    // The slot stays suppressed (it was already, for materialization).
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)

    renderer.setHidden([], [])

    // Unhidden but still selected: visible group, slot still suppressed so
    // the placement is not drawn twice.
    expect(group.visible).toBe(true)
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)
  })

  it('selecting an already-hidden instance materializes it invisible; deselect leaves the slot degenerate (still hidden)', () => {
    const { scene } = threePlacementsMutable()
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batch = instancedBatches(renderer.instancesGroup)[0]
    renderer.setHidden([], [11n])

    renderer.setSelectedInstances([11n])

    const group = renderer.instancesGroup.getObjectByName('Instance_11') as THREE.Group
    expect(group).toBeDefined()
    // The materialized group respects the hidden set.
    expect(group.visible).toBe(false)
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)

    renderer.setSelectedInstances([])

    // Deselecting must NOT restore the slot to the live pose — the instance
    // is still hidden.
    expect(renderer.instancesGroup.getObjectByName('Instance_11')).toBeUndefined()
    const slots = slotMatrices(batch)
    expect(slots.filter(isDegenerate)).toHaveLength(1)
    expect(slots.find(isDegenerate)?.elements[12]).toBe(2)
  })

  it('a pose fast-path write on a hidden instance keeps the slot degenerate; the new pose lands on unhide', () => {
    const { instances, scene } = threePlacementsMutable()
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setHidden([], [10n])
    const batch = instancedBatches(renderer.instancesGroup)[0]

    // Move the hidden instance via the in-place slot-write fast path.
    instances['10'].pose = [1, 0, 0, 9, 0, 1, 0, 0, 0, 0, 1, 0]
    renderer.refreshTouched({ instanceIds: [10n] })

    // The write must not resurrect the instance: still exactly one
    // suppressed slot, now carrying the NEW translation (kept for bounds).
    const slots = slotMatrices(batch)
    const degenIdx = slots.findIndex(isDegenerate)
    expect(slots.filter(isDegenerate)).toHaveLength(1)
    expect(slots[degenIdx].elements[12]).toBe(9)
    // The instanced edge rows are suppressed the same way (zero linear part,
    // translation kept in imRow0.w).
    const edgeGeo = instancedEdges(renderer.instancesGroup)[0]
      .geometry as THREE.InstancedBufferGeometry
    const row0 = edgeGeo.getAttribute('imRow0') as THREE.InstancedBufferAttribute
    expect(row0.getX(degenIdx)).toBe(0)
    expect(row0.getW(degenIdx)).toBe(9)

    renderer.setHidden([], [])

    // Unhiding restores the live pose written while hidden.
    const live = slotMatrices(batch)
    expect(live.filter(isDegenerate)).toHaveLength(0)
    expect(live.map((m) => m.elements[12])).toContain(9)
  })

  it('isolation (setActiveContext) materializes the lit instance, dims the batch, and exit restores the batch', () => {
    const { scene } = threePlacementsMutable()
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batch = instancedBatches(renderer.instancesGroup)[0]

    renderer.setActiveContext(null, new Set([11n]))

    // The lit placement materializes at full strength...
    const group = renderer.instancesGroup.getObjectByName('Instance_11') as THREE.Group
    expect(group).toBeDefined()
    const faceMesh = group.children.find((c) => (c as THREE.Mesh).isMesh === true) as THREE.Mesh
    const faceMat = (Array.isArray(faceMesh.material) ? faceMesh.material[0] : faceMesh.material) as THREE.MeshPhongMaterial
    expect(faceMat.opacity).toBe(1)
    // ...its batch slot is suppressed so it doesn't double-draw...
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)
    // ...and the remaining batched placements dim — the theme-tuned
    // CONTEXT_DIM_OPACITY (component-edit-parity.md Finding 2; this suite
    // runs in the node env, where `getResolvedTheme()` has no `matchMedia`
    // to resolve 'auto' against and falls back to 'dark').
    expect(batchMaterial(batch).opacity).toBeCloseTo(0.55)
    const batchEdges = instancedEdges(renderer.instancesGroup)[0]
    expect((batchEdges.material as THREE.LineBasicMaterial).opacity).toBeCloseTo(0.55)

    renderer.setActiveContext(null, null)

    // Exit: the placement returns to its batch, and the batch un-dims.
    expect(renderer.instancesGroup.getObjectByName('Instance_11')).toBeUndefined()
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(0)
    expect(batchMaterial(batch).opacity).toBe(1)
    expect((batchEdges.material as THREE.LineBasicMaterial).opacity).toBe(1)
  })

  it('instanced batches follow the mode too', () => {
    const { scene } = threePlacementsMutable()
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batch = instancedBatches(renderer.instancesGroup)[0]
    renderer.setRenderMode('xray')
    expect(batchMaterial(batch).opacity).toBeCloseTo(0.4)
    expect(batchMaterial(batch).depthWrite).toBe(false)
    renderer.setRenderMode('wireframe')
    expect(batchMaterial(batch).colorWrite).toBe(false)
  })
})

describe('SceneRenderer — definition-owned sketch rendering (component-edit-parity.md Finding 1)', () => {
  /**
   * Two placements (10n at the origin, 11n translated +5 in X) of one
   * definition (100n) with a single def-owned sketch (500n, handle-space
   * region 1n: the unit square). `live` toggles whether
   * `component_member_sketches` reports the sketch at all — the wasm-api
   * fix (`crates/wasm-api/src/lib.rs`) is what actually excludes an undone/
   * deleted sketch there; this only has to prove the RENDERER reacts
   * correctly to what that accessor reports, mirroring member OBJECTS.
   */
  function makeDefSketchScene(live: boolean): WasmScene {
    const instances = {
      '10': { def: 100n, pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      '11': { def: 100n, pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances }) as unknown as Record<string, unknown>
    scene.component_rendered_sketches = (componentId: bigint) =>
      live && componentId === 100n ? BigUint64Array.from([500n]) : new BigUint64Array()
    // A closed unit square in DEFINITION-LOCAL coordinates (z=0 plane).
    scene.sketch_lines = (id: bigint) =>
      id === 500n
        ? new Float32Array([
            0, 0, 0, 1, 0, 0,
            1, 0, 0, 1, 1, 0,
            1, 1, 0, 0, 1, 0,
            0, 1, 0, 0, 0, 0,
          ])
        : new Float32Array()
    scene.sketch_regions = (id: bigint) => (id === 500n ? BigUint64Array.from([1n]) : new BigUint64Array())
    scene.region_boundary = (sketch: bigint, region: bigint) =>
      sketch === 500n && region === 1n
        ? new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
        : new Float32Array()
    return scene as unknown as WasmScene
  }

  it('draws one batch for the sketch, with a row for each instance placed at that instance\'s own pose', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(true))
    renderer.refresh()

    expect(drawnInstances(renderer)).toEqual(['10', '11'])
    const { batches } = defDrawing(renderer)
    expect([...batches.keys()]).toEqual([500n])
    const batch = batches.get(500n)!
    expect(batch.rowCount).toBe(2)
    expect(batch.lines).toHaveLength(1)
    expect(batch.lines[0].mesh.geometry.instanceCount).toBe(4 * 2)
    expect(batch.fills).toHaveLength(1)

    // The same definition-local segments, placed by the rows: instance 10 at
    // the origin, instance 11 translated +5 in X.
    expect(placedLinePoints(renderer, 10n).slice(0, 6)).toEqual([0, 0, 0, 1, 0, 0])
    expect(placedLinePoints(renderer, 11n).slice(0, 6)).toEqual([5, 0, 0, 6, 0, 0])
    expect(fillRows(renderer, 10n)[0].lit.elements[12]).toBe(0)
    expect(fillRows(renderer, 11n)[0].lit.elements[12]).toBe(5)
  })

  it('asks for the placement list once per definition, not once per instance', () => {
    const scene = makeDefSketchScene(true) as unknown as Record<string, unknown>
    const walk = vi.fn(scene.instance_sketch_placements as (id: bigint) => unknown)
    scene.instance_sketch_placements = walk
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refreshInstances()
    expect(drawnInstances(renderer)).toEqual(['10', '11'])
    expect(walk).toHaveBeenCalledTimes(1)
  })

  it('a sibling of an open session draws the session\'s world drawing through the inverse session pose (ARCHITECTURE 2.11)', () => {
    // The definition is on loan: the entered placement 11 (at +5 x) is
    // hidden, so only sibling 10 is live. The kernel reports the session's
    // WORLD sketch (drawn where 11 sits, x in [5, 6]) and the inverse
    // session pose (-5 x) as the frame; the sibling's rows compose
    // pose(10) × frame, which brings the drawing back onto 10.
    const instances = {
      '10': { def: 100n, pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances, sessionPlacements: [10n] }) as unknown as Record<string, unknown>
    scene.component_rendered_sketches = (componentId: bigint) =>
      componentId === 100n ? BigUint64Array.from([500n]) : new BigUint64Array()
    scene.component_sketch_frame = (componentId: bigint) =>
      Float64Array.from(componentId === 100n ? [1, 0, 0, -5, 0, 1, 0, 0, 0, 0, 1, 0] : [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])
    scene.sketch_lines = (id: bigint) =>
      id === 500n ? new Float32Array([5, 0, 0, 6, 0, 0, 6, 0, 0, 6, 1, 0]) : new Float32Array()
    scene.sketch_regions = () => new BigUint64Array()
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()

    // The kernel's placements carry the inverse session pose, so the drawing
    // is already back in the instance's frame: the lines start at the origin.
    expect(placedLinePoints(renderer, 10n).slice(0, 3)).toEqual([0, 0, 0])
  })

  it('draws the lines and fill of a nested definition at their placement pose inside the instance', () => {
    const instances = {
      '10': { def: 100n, pose: [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances }) as unknown as Record<string, unknown>
    // Sketch 500 is the definition's own (identity); 501 belongs to a nested
    // definition placed +3 in y, with a fill.
    scene.component_rendered_sketches = () => BigUint64Array.from([500n])
    scene.instance_sketch_placements = () =>
      placementsOfSketches([500n, 501n], [
        1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0,
        1, 0, 0, 0, 0, 1, 0, 3, 0, 0, 1, 0,
      ])
    scene.sketch_lines = (id: bigint) => new Float32Array(id === 500n ? [0, 0, 0, 1, 0, 0] : [0, 0, 0, 0, 1, 0])
    scene.sketch_regions = (id: bigint) => (id === 501n ? BigUint64Array.from([1n]) : new BigUint64Array())
    scene.region_boundary = () => new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()

    // Both sketches' segments, the nested one carried through its pose.
    expect(placedLinePoints(renderer, 10n)).toEqual([2, 0, 0, 3, 0, 0, 2, 3, 0, 2, 4, 0])
    const fills = fillRows(renderer, 10n)
    expect(fills).toHaveLength(1)
    expect([fills[0].lit.elements[12], fills[0].lit.elements[13]]).toEqual([2, 3])
  })

  /** One instance (10n) whose drawing places the SAME sketch (500n, one
   *  region) twice at different poses — a component holding two instances of
   *  a drawn component. */
  function makeTwiceNestedScene(): WasmScene {
    const instances = {
      '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeScene({ instances }) as unknown as Record<string, unknown>
    scene.component_rendered_sketches = () => BigUint64Array.from([500n])
    scene.instance_sketch_placements = () =>
      placementsOfSketches([500n, 500n], [
        1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0,
        1, 0, 0, 4, 0, 1, 0, 0, 0, 0, 1, 0,
      ])
    scene.sketch_lines = () => new Float32Array([0, 0, 0, 1, 0, 0])
    scene.sketch_regions = () => BigUint64Array.from([1n])
    scene.region_boundary = () => new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
    return scene as unknown as WasmScene
  }

  it('keeps one row per placement when the same nested sketch is placed twice, and disposes and dims both', () => {
    setThemeSetting('dark')
    const renderer = new SceneRenderer(new THREE.Scene(), makeTwiceNestedScene())
    renderer.refresh()
    expect(fillRows(renderer, 10n).map((f) => f.lit.elements[12])).toEqual([0, 4])

    // Both dim with the edit context (sibling of the edited instance): out of
    // the lit mesh, into the dimmed one.
    renderer.setActiveContext(new Set([2n]), new Set([99n]))
    expect(instanceState(renderer, 10n).dim).toBeLessThan(1)
    for (const row of fillRows(renderer, 10n)) {
      expect(isDegenerate(row.lit)).toBe(true)
      expect(isDegenerate(row.dim)).toBe(false)
    }
    const [batch] = [...defDrawing(renderer).batches.values()]
    expect(batch.fills[0].dim.material.opacity).toBeLessThan(batch.fills[0].lit.material.opacity)

    // Everything disposes on the rebuild.
    const parts = batch.lines
    const spies = [
      ...parts.flatMap((p) => [p.mesh.geometry, p.mesh.material as THREE.Material, p.segments, p.placements]),
      ...batch.fills.flatMap((f) => [f.lit.geometry, f.lit.material, f.dim.material, f.lit, f.dim]),
      defDrawing(renderer).states!.texture,
    ].map((o) => vi.spyOn(o as { dispose(): void }, 'dispose'))
    renderer.refreshAllSketches()
    for (const sp of spies) expect(sp).toHaveBeenCalled()
  })

  it('draws the lines and fills of an instance posed with a mirroring transform', () => {
    const instances = {
      '10': { def: 100n, pose: [-1, 0, 0, 8, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
    }
    const scene = makeDefSketchScene(true) as unknown as Record<string, unknown>
    const mirrored = makeScene({ instances }) as unknown as Record<string, unknown>
    scene.instance_ids = mirrored.instance_ids
    scene.instance_def = mirrored.instance_def
    scene.instance_pose = mirrored.instance_pose
    scene.instance_expanded_members = mirrored.instance_expanded_members
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refreshAllSketches()

    expect(placedLinePoints(renderer, 10n).slice(0, 6)).toEqual([8, 0, 0, 7, 0, 0])
    expect(fillRows(renderer, 10n)[0].lit.determinant()).toBeLessThan(0)
    // The mirroring is in the row, not in the drawn object: three flips the
    // front face of a mirrored object, which culls a fat line's quad.
    const [batch] = [...defDrawing(renderer).batches.values()]
    expect(batch.lines[0].mesh.matrixWorld.determinant()).toBeGreaterThan(0)
    // A fill is two-sided, so its mirrored rows draw.
    expect(batch.fills[0].lit.material.side).toBe(THREE.DoubleSide)
  })

  it('splits a batch whose segments or rows exceed one texture, covering every pair once', () => {
    const instances = Object.fromEntries(
      Array.from({ length: 6 }, (_, i) => [
        String(10 + i),
        { def: 100n, pose: [1, 0, 0, 10 * i, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      ]),
    )
    const scene = makeScene({ instances }) as unknown as Record<string, unknown>
    const lines = new Float32Array(20 * 6)
    for (let i = 0; i < 20; i++) lines.set([i, 0, 0, i, 1, 0], i * 6)
    scene.component_rendered_sketches = () => BigUint64Array.from([500n])
    scene.sketch_lines = () => lines
    scene.sketch_regions = () => new BigUint64Array()
    // A 4×4 texture holds 8 segments or 4 rows.
    const renderer = new HostedRenderer(new THREE.Scene(), scene as unknown as WasmScene, { maxTextureSize: 4 })
    renderer.refreshAllSketches()

    const [batch] = [...defDrawing(renderer).batches.values()]
    expect(batch.lines).toHaveLength(3 * 2)
    for (const part of batch.lines) {
      for (const texture of [part.segments, part.placements]) {
        expect(texture.image.width).toBeLessThanOrEqual(4)
        expect(texture.image.height).toBeLessThanOrEqual(4)
      }
      expect(part.mesh.geometry.instanceCount).toBe(part.segmentCount * part.rowCount)
    }
    for (let i = 0; i < 6; i++) {
      const points = placedLinePoints(renderer, BigInt(10 + i))
      expect(points).toHaveLength(20 * 6)
      const xs = new Set<number>()
      for (let k = 0; k < points.length; k += 6) xs.add(points[k] - 10 * i)
      expect(xs.size).toBe(20)
    }
    renderer.dispose()
  })

  it('reports the placed drawing as its bounds, without the hidden instances', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(true))
    renderer.refresh()
    const bounds = (): number[] => {
      const box = expandByVisibleObject(new THREE.Box3(), renderer.sketchGroup)
      expect(new THREE.Box3().setFromObject(renderer.sketchGroup)).toEqual(box)
      return box.isEmpty() ? [] : [...box.min.toArray(), ...box.max.toArray()]
    }
    expect(bounds()).toEqual([0, 0, 0, 6, 1, 0])
    renderer.setHidden([], [11n])
    expect(bounds()).toEqual([0, 0, 0, 1, 1, 0])
    renderer.setHidden([], [10n, 11n])
    expect(bounds()).toEqual([])
    renderer.setHidden([], [])
    expect(bounds()).toEqual([0, 0, 0, 6, 1, 0])
  })

  it('keeps the line width and canvas size of the fat-line context, and a print pass inks and restores them', () => {
    const context = createFatLineContext()
    context.updateResolutions(300, 200)
    const renderer = new HostedRenderer(new THREE.Scene(), makeDefSketchScene(true), { fatLines: context })
    renderer.refresh()
    const [batch] = [...defDrawing(renderer).batches.values()]
    const material = batch.lines[0].mesh.material as LineMaterial
    expect(material.resolution.toArray()).toEqual([300, 200])
    context.updateResolutions(640, 480)
    expect(material.resolution.toArray()).toEqual([640, 480])
    const width = material.linewidth
    context.setWidthScale(3)
    expect(material.linewidth).toBe(width * 3)
    context.setWidthScale(1)

    const color = material.color.getHex()
    renderer.beginPrintPass({ style: 'lineart', restrictTo: null, includeGuides: false, sketchLineWidthPx: 7 })
    expect(material.linewidth).toBe(7)
    expect(material.color.getHex()).toBe(0)
    for (const f of batch.fills) expect([f.lit.visible, f.dim.visible]).toEqual([false, false])
    renderer.endPrintPass()
    expect(material.linewidth).toBe(width)
    expect(material.color.getHex()).toBe(color)
    for (const f of batch.fills) expect([f.lit.visible, f.dim.visible]).toEqual([true, true])

    // Disposal drops the material from the context.
    renderer.dispose()
    context.updateResolutions(10, 10)
    expect(material.resolution.toArray()).toEqual([640, 480])
  })

  it('skips the per-instance placement walk when no definition draws anything', () => {
    const scene = makeDefSketchScene(false) as unknown as Record<string, unknown>
    const walk = vi.fn(scene.instance_sketch_placements as (id: bigint) => unknown)
    scene.instance_sketch_placements = walk
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()
    expect(walk).not.toHaveBeenCalled()
  })

  it('a targeted refresh leaves the rebuilt drawing\'s lines and fills clipped by the active section', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(true))
    renderer.refresh()
    renderer.setSectionPlane({ origin: [0.5, 0, 0], normal: [1, 0, 0], active: true })
    renderer.refreshTouched({ instanceIds: [10n] })
    const mats = defMaterials(renderer)
    expect(mats.length).toBe(3)
    for (const m of mats) expect(m.clippingPlanes?.length).toBe(1)
  })

  it('an undone/deleted def sketch (component_member_sketches no longer reports it) renders nothing', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(false))
    renderer.refresh()

    expect(drawnInstances(renderer)).toEqual([])
    expect(defDrawing(renderer).batches.size).toBe(0)
    expect(renderer.sketchGroup.children).toHaveLength(0)
  })

  it('refreshAllSketches rebuilds def sketches too, so a draw/undo inside an instance updates without a separate call', () => {
    const scene = makeDefSketchScene(true) as unknown as Record<string, unknown>
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()
    expect(drawnInstances(renderer)).toHaveLength(2)

    // Simulate the sketch's creation being undone: the wasm accessor now
    // reports no live sketches for the component.
    scene.component_rendered_sketches = () => new BigUint64Array()
    renderer.refreshAllSketches()

    expect(drawnInstances(renderer)).toHaveLength(0)
    expect(renderer.sketchGroup.children).toHaveLength(0)
  })

  /** Whether `instance` draws: its state texel and its fill rows. */
  function drawn(renderer: HostedRenderer, instance: bigint): boolean {
    const visible = instanceState(renderer, instance).visible
    for (const row of fillRows(renderer, instance)) {
      expect(isDegenerate(row.lit)).toBe(!visible)
      expect(isDegenerate(row.dim)).toBe(true)
    }
    return visible
  }

  it('hiding an instance hides its drawing too, and it stays hidden through a targeted refresh (delta-review Finding 1)', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(true))
    renderer.refresh()
    expect(drawnInstances(renderer)).toEqual(['10', '11'])

    renderer.setHidden([], [10n])
    expect(drawn(renderer, 10n)).toBe(false)
    expect(drawn(renderer, 11n)).toBe(true)

    // The drawing is rebuilt from scratch — a targeted refresh touching the
    // hidden instance must not let it slip back into view.
    renderer.refreshTouched({ instanceIds: [10n] })
    expect(drawn(renderer, 10n)).toBe(false)

    renderer.setHidden([], [])
    expect(drawn(renderer, 10n)).toBe(true)
  })

  it('stays hidden through refreshAllSketches and refreshInstances too — every rebuild path reasserts it', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(true))
    renderer.refresh()
    renderer.setHidden([], [10n])

    renderer.refreshAllSketches()
    expect(drawn(renderer, 10n)).toBe(false)

    renderer.refreshInstances()
    expect(drawn(renderer, 10n)).toBe(false)
    // The sibling instance was never hidden.
    expect(drawn(renderer, 11n)).toBe(true)
  })

  it('a hide in Shop Mode\'s fade hides the drawing at once', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeDefSketchScene(true))
    renderer.refresh()
    renderer.setHiddenFaded([], [10n], 200)
    expect(drawn(renderer, 10n)).toBe(false)
    expect(drawn(renderer, 11n)).toBe(true)
  })
})

describe('SceneRenderer — edit-context dimming (component-edit-parity.md Finding 2)', () => {
  // These literals mirror `CONTEXT_DIM_OPACITY` in SceneRenderer.ts — kept
  // as plain numbers here (not exported) so this suite pins the OBSERVABLE
  // contract (what opacity actually lands on the geometry) rather than
  // reaching into the module's internals.
  const DIM = { light: 0.65, dark: 0.55 } as const

  afterEach(() => {
    // `theme.ts` is a module-level singleton — restore the default so a
    // theme choice here can't leak into another test file's assumptions.
    setThemeSetting('auto')
  })

  /** One world object (1n) plus two placements (10n, 11n) of one definition
   * (100n member object 2n) — enough to exercise "edited" (instance 10, its
   * own member object 2n lit), "sibling" (instance 11, same definition, same
   * member geometry — batched dimming is the only thing that can tell them
   * apart), and "world" (object 1n) side by side. */
  function makeMixedScene(): WasmScene {
    return makeScene({
      objects: { '1': true },
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [2n], memberWatertight: { '2': true } },
        '11': { def: 100n, pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [2n], memberWatertight: { '2': true } },
      },
    })
  }

  for (const theme of ['light', 'dark'] as const) {
    it(`${theme} theme: edited instance ≈ full opacity; its sibling and the world dim to ${DIM[theme]}`, () => {
      setThemeSetting(theme)
      const scene = makeMixedScene()
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()

      // Enter instance 10's editing context — the real Viewport wiring
      // lights the definition's member OBJECT ids (`activeLitSet`) AND the
      // specific instance being edited (`activeLitInstanceSet`).
      renderer.setActiveContext(new Set([2n]), new Set([10n]))

      // World object 1n: never the thing being edited from inside an
      // instance context, so it takes the theme's dim value.
      expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBeCloseTo(DIM[theme])

      // Edited instance (10n): materializes at (near-)full opacity.
      const edited = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
      expect(edited).toBeDefined()
      const editedFace = edited.children.find((c) => (c as THREE.Mesh).isMesh === true) as THREE.Mesh
      const editedMat = (Array.isArray(editedFace.material) ? editedFace.material[0] : editedFace.material) as THREE.MeshPhongMaterial
      expect(editedMat.opacity).toBe(1)

      // Sibling instance (11n) of the SAME definition: stays batched (never
      // individually lit) and its batch dims — this is the placement the
      // pre-fix bug dimmed identically to the edited one, since member ids
      // alone can't tell two instances of one definition apart.
      const batch = instancedBatches(renderer.instancesGroup)[0]
      expect(batchMaterial(batch).opacity).toBeCloseTo(DIM[theme])

      // Exiting the context restores everyone to full opacity regardless of
      // theme.
      renderer.setActiveContext(null, null)
      expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(1)
      expect(batchMaterial(instancedBatches(renderer.instancesGroup)[0]).opacity).toBe(1)
    })
  }

  it('sketches inside the edited instance stay full-contrast while a world sketch and a sibling instance\'s sketch dim', () => {
    setThemeSetting('dark')
    const instances = {
      '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [2n], memberWatertight: { '2': true } },
      '11': { def: 100n, pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [2n], memberWatertight: { '2': true } },
    }
    const scene = makeScene({ instances }) as unknown as Record<string, unknown>
    // A def-owned sketch (500n) shared by both instances of definition 100n —
    // component_member_sketches answers per-DEFINITION, so the SAME sketch
    // renders through both instances' poses (the sole scenario Finding 1
    // exists for).
    const square = new Float32Array([0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0])
    scene.component_rendered_sketches = (c: bigint) => (c === 100n ? BigUint64Array.from([500n]) : new BigUint64Array())
    scene.sketch_lines = (id: bigint) => (id === 500n ? square : new Float32Array())
    scene.sketch_regions = () => new BigUint64Array()
    scene.region_boundary = () => new Float32Array()
    // A world sketch too, so the "world sketches always dim" half of the
    // fix is exercised in the same test.
    scene.sketch_ids = () => BigUint64Array.from([999n])
    const worldSketchLines = scene.sketch_lines as (id: bigint) => Float32Array
    scene.sketch_lines = (id: bigint) => (id === 999n ? square : worldSketchLines(id))

    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()
    renderer.refreshAllSketches()

    renderer.setActiveContext(new Set([2n]), new Set([10n]))

    const worldLineMat = (renderer as unknown as { sketchLines: { material: LineMaterial } | null }).sketchLines?.material
    expect(worldLineMat?.opacity).toBeCloseTo(DIM.dark)

    // The edited instance's lines keep full opacity, its sibling's dim: the
    // factor is per instance in the shared state texture, and the batch they
    // share draws blended while any of its rows is dimmed.
    expect(instanceState(renderer, 10n)).toEqual({ visible: true, dim: 1 })
    expect(instanceState(renderer, 11n).dim).toBeCloseTo(DIM.dark)
    const [batch] = [...defDrawing(renderer).batches.values()]
    expect(batch.lines[0].mesh.material.transparent).toBe(true)
    expect(batch.lines[0].mesh.material.opacity).toBe(1)

    renderer.setActiveContext(null, null)
    expect(instanceState(renderer, 11n)).toEqual({ visible: true, dim: 1 })
    expect(batch.lines[0].mesh.material.transparent).toBe(false)
  })
})

/** Edge LineBasicMaterial for a named object group (mirrors `facesMaterial`). */
function edgesMaterial(root: THREE.Group, name: string): THREE.LineBasicMaterial {
  const group = root.getObjectByName(name)
  if (group === undefined) throw new Error(`no group named ${name}`)
  const edges = group.children[1] as THREE.LineSegments
  return edges.material as THREE.LineBasicMaterial
}

describe('SceneRenderer — section plane (DESIGN §3/§4)', () => {
  const PLANE = { origin: [0, 0, 0] as [number, number, number], normal: [0, 0, 1] as [number, number, number], active: true }

  it('draws the cut profile in the document style\'s color and width, Hew\'s own without one', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane({ origin: [0.5, 0, 0], normal: [1, 0, 0], active: true })
    const cut = () => {
      renderer.debugSectionCutSegments()
      const line = renderer.sectionCutGroup.children[0] as unknown as { material: { color: THREE.Color; linewidth: number } }
      return { hex: line.material.color.getHex(), width: line.material.linewidth }
    }
    expect(cut()).toEqual({ hex: 0x000000, width: 2.5 })
    renderer.setSectionCutStyle([200, 0, 10], 5)
    expect(cut()).toEqual({ hex: 0xc8000a, width: 5 })
    // A width past what reads as a line is held to the widest.
    renderer.setSectionCutStyle([200, 0, 10], 400)
    expect(cut().width).toBe(12)
    // No style: back to Hew's own.
    renderer.setSectionCutStyle(null, null)
    expect(cut()).toEqual({ hex: 0x000000, width: 2.5 })
  })

  it('draws the cut profile where the active section passes through drawn solids, and only there', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(renderer.debugSectionCutSegments()).toHaveLength(0)

    // The fake mesh is one triangle (0,0,0)-(1,0,0)-(0,1,0); a plane at
    // x = 0.5 crosses two of its edges, at (0.5,0,0) and (0.5,0.5,0).
    const atX = (x: number) => ({ origin: [x, 0, 0] as [number, number, number], normal: [1, 0, 0] as [number, number, number], active: true })
    renderer.setSectionPlane(atX(0.5))
    let segs = renderer.debugSectionCutSegments()
    expect(segs).toHaveLength(1)
    const ends = [segs[0].slice(0, 3), segs[0].slice(3, 6)].sort((a, b) => a[1] - b[1])
    expect(ends[0][0]).toBeCloseTo(0.5)
    expect(ends[0][1]).toBeCloseTo(0)
    expect(ends[1][0]).toBeCloseTo(0.5)
    expect(ends[1][1]).toBeCloseTo(0.5)
    // The profile is an overlay: never clipped itself.
    renderer.sectionCutGroup.traverse((child) => {
      const mat = (child as Partial<THREE.Mesh>).material
      if (mat !== undefined && !Array.isArray(mat)) expect(mat.clippingPlanes).toBeFalsy()
    })

    // A hidden solid has no profile; revealing it brings the profile back.
    renderer.setHidden([1n], [])
    expect(renderer.debugSectionCutSegments()).toHaveLength(0)
    renderer.setHidden([], [])
    expect(renderer.debugSectionCutSegments()).toHaveLength(1)

    // An offset sweep moves the profile with the plane.
    renderer.updateSectionPlaneOffset(atX(0.25))
    segs = renderer.debugSectionCutSegments()
    expect(segs).toHaveLength(1)
    expect(segs[0][0]).toBeCloseTo(0.25)
    expect(segs[0][3]).toBeCloseTo(0.25)

    // A plane missing every solid, an inactive section, and no section
    // draw nothing.
    renderer.updateSectionPlaneOffset(atX(2))
    expect(renderer.debugSectionCutSegments()).toHaveLength(0)
    renderer.setSectionPlane({ ...atX(0.5), active: false })
    expect(renderer.debugSectionCutSegments()).toHaveLength(0)
    renderer.setSectionPlane(atX(0.5))
    expect(renderer.debugSectionCutSegments()).toHaveLength(1)
    renderer.setSectionPlane(null)
    expect(renderer.debugSectionCutSegments()).toHaveLength(0)
  })

  it('with no section, solid materials carry no clipping plane', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes).toBeFalsy()
  })

  it('an active section applies clippingPlanes + DoubleSide to object face AND edge materials', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').side).toBe(THREE.FrontSide)

    renderer.setSectionPlane(PLANE)

    const faceMat = facesMaterial(renderer.objectsGroup, 'Object_1')
    expect(faceMat.clippingPlanes).toHaveLength(1)
    expect(faceMat.clippingPlanes?.[0]).toBeInstanceOf(THREE.Plane)
    expect(faceMat.side).toBe(THREE.DoubleSide)

    const edgeMat = edgesMaterial(renderer.objectsGroup, 'Object_1')
    expect(edgeMat.clippingPlanes).toHaveLength(1)
  })

  it('REMOVES the +normal (near/outer) side and KEEPS the -normal (interior) side', () => {
    // The whole point of the clip-side fix: placed on a top face (outward
    // normal +Z), the section must cut away the material ABOVE and reveal the
    // interior BELOW. three.js keeps `distanceToPoint >= 0`, discards `< 0`.
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane(PLANE) // origin [0,0,0], normal [0,0,1]

    const clip = facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes?.[0] as THREE.Plane
    expect(clip).toBeInstanceOf(THREE.Plane)
    // The clip-plane normal is the NEGATED section normal.
    expect(clip.normal.z).toBeCloseTo(-1, 10)
    // A point ABOVE (the +normal / near side you clicked) is CUT AWAY (< 0)...
    expect(clip.distanceToPoint(new THREE.Vector3(0, 0, 5))).toBeLessThan(0)
    // ...and a point BELOW (the -normal / interior side) is KEPT (>= 0).
    expect(clip.distanceToPoint(new THREE.Vector3(0, 0, -5))).toBeGreaterThan(0)
  })

  it('offset preserves the clip side — sweeping down keeps removing the top', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane(PLANE)
    // Sweep the section down to z = -3.
    renderer.updateSectionPlaneOffset({ ...PLANE, origin: [0, 0, -3] })

    const clip = facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes?.[0] as THREE.Plane
    expect(clip.normal.z).toBeCloseTo(-1, 10)
    // Above the swept plane (z > -3) is still removed; below is kept.
    expect(clip.distanceToPoint(new THREE.Vector3(0, 0, 0))).toBeLessThan(0)
    expect(clip.distanceToPoint(new THREE.Vector3(0, 0, -5))).toBeGreaterThan(0)
  })

  it('an active section applies clippingPlanes to instanced-batch face AND edge materials', () => {
    const scene = makeScene({
      instances: { '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } } },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    renderer.setSectionPlane(PLANE)

    const batch = instancedBatches(renderer.instancesGroup)[0]
    expect(batchMaterial(batch).clippingPlanes).toHaveLength(1)
    expect(batchMaterial(batch).side).toBe(THREE.DoubleSide)
    const edges = instancedEdges(renderer.instancesGroup)[0]
    expect((edges.material as THREE.LineBasicMaterial).clippingPlanes).toHaveLength(1)
  })

  it('an active section applies clippingPlanes to a MATERIALIZED (selected) instance', () => {
    const scene = makeScene({
      instances: { '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } } },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSelectedInstances([10n])

    renderer.setSectionPlane(PLANE)

    const group = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    expect(group).toBeDefined()
    const faceMesh = group.children.find((c) => (c as THREE.Mesh).isMesh === true) as THREE.Mesh
    const faceMat = (Array.isArray(faceMesh.material) ? faceMesh.material[0] : faceMesh.material) as THREE.MeshPhongMaterial
    expect(faceMat.clippingPlanes).toHaveLength(1)
    expect(faceMat.side).toBe(THREE.DoubleSide)
  })

  // Regression: selecting/entering/preview-materializing a component
  // instance while a section is ALREADY active must not render it whole
  // again. _materialize builds fresh (unclipped) materials, so every path
  // reaching it must reassert the clip — via _syncMaterialized for
  // selection/isolation/refresh, and explicitly in getInstanceGroup.
  const INSTANCE_SCENE = () =>
    makeScene({
      instances: { '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } } },
    })

  function materializedFaceMat(renderer: SceneRenderer): THREE.MeshPhongMaterial {
    const group = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    expect(group).toBeDefined()
    const faceMesh = group.children.find((c) => (c as THREE.Mesh).isMesh === true) as THREE.Mesh
    return (Array.isArray(faceMesh.material) ? faceMesh.material[0] : faceMesh.material) as THREE.MeshPhongMaterial
  }

  it('selecting an instance AFTER a section is active clips the freshly materialized instance', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), INSTANCE_SCENE())
    renderer.refresh()
    renderer.setSectionPlane(PLANE) // section active first — instance is batched, not yet materialized

    renderer.setSelectedInstances([10n]) // materializes it now

    const faceMat = materializedFaceMat(renderer)
    expect(faceMat.clippingPlanes).toHaveLength(1)
    expect(faceMat.side).toBe(THREE.DoubleSide)
  })

  it('getInstanceGroup (transform preview / marquee) clips the on-demand materialized instance under an active section', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), INSTANCE_SCENE())
    renderer.refresh()
    renderer.setSectionPlane(PLANE)

    renderer.getInstanceGroup(10n) // materializes on demand, bypassing _syncMaterialized

    const faceMat = materializedFaceMat(renderer)
    expect(faceMat.clippingPlanes).toHaveLength(1)
    expect(faceMat.side).toBe(THREE.DoubleSide)
  })

  it('entering a context (setActiveContext isolation) clips the freshly materialized lit instance', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), INSTANCE_SCENE())
    renderer.refresh()
    renderer.setSectionPlane(PLANE)

    renderer.setActiveContext(null, new Set([10n])) // lit instance materializes

    const faceMat = materializedFaceMat(renderer)
    expect(faceMat.clippingPlanes).toHaveLength(1)
    expect(faceMat.side).toBe(THREE.DoubleSide)
  })

  it('OVERLAY materials never carry the clipping plane: guides and the section widget itself', () => {
    const scene = makeScene({ objects: { '1': true } })
    ;(scene as unknown as { guide_kind: (id: bigint) => string }).guide_kind = () => 'line'
    ;(scene as unknown as { guide_geometry: (id: bigint) => Float64Array }).guide_geometry = () =>
      new Float64Array([0, 0, 0, 1, 0, 0])
    ;(scene as unknown as { guide_ids: () => BigUint64Array }).guide_ids = () => new BigUint64Array([1n])
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.refreshGuides()

    renderer.setSectionPlane(PLANE)

    // Construction guide — a genuine pre-existing overlay.
    const guideLine = renderer.guidesGroup.children.find(
      (c) => c instanceof THREE.LineSegments,
    ) as THREE.LineSegments
    expect(guideLine).toBeDefined()
    expect((guideLine.material as THREE.Material).clippingPlanes).toBeFalsy()

    // The section widget's own fill/outline/arrow must not clip themselves.
    const widget = renderer.sectionGroup.getObjectByName('SectionWidget') as THREE.Group
    expect(widget).toBeDefined()
    for (const child of widget.children) {
      const mat = (child as THREE.Mesh | THREE.LineSegments).material as THREE.Material
      expect(mat.clippingPlanes).toBeFalsy()
    }
  })

  it('deactivating (active: false) clears the plane from solids and restores natural side, but keeps the widget', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane(PLANE)
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes).toHaveLength(1)

    renderer.setSectionPlane({ ...PLANE, active: false })

    expect(facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes).toBeFalsy()
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').side).toBe(THREE.FrontSide)
    expect(renderer.sectionGroup.getObjectByName('SectionWidget')).toBeDefined()
  })

  it('deleting the section (null) clears the plane from solids AND removes the widget', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane(PLANE)

    renderer.setSectionPlane(null)

    expect(facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes).toBeFalsy()
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').side).toBe(THREE.FrontSide)
    expect(renderer.sectionGroup.children).toHaveLength(0)
  })

  it('updateSectionPlaneOffset mutates the SAME Plane object in place — no material touch needed', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane(PLANE)
    const planeRef = facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes?.[0]
    expect(planeRef).toBeDefined()

    renderer.updateSectionPlaneOffset({ ...PLANE, origin: [0, 0, 5] })

    // Same object reference — the array was never reassigned by the offset path.
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').clippingPlanes?.[0]).toBe(planeRef)
    // The point (0,0,5) now lies exactly on the plane.
    expect((planeRef as THREE.Plane).distanceToPoint(new THREE.Vector3(0, 0, 5))).toBeCloseTo(0, 10)
    // The widget followed the offset too.
    const widget = renderer.sectionGroup.getObjectByName('SectionWidget') as THREE.Group
    expect(widget.position.z).toBeCloseTo(5, 10)
  })

  it('a rebuild after activation re-applies the clip to freshly-created geometry', () => {
    const objects: Record<string, boolean> = { '1': true }
    const scene = makeScene({ objects })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane(PLANE)

    // A new object appears (e.g. an extrusion) — refresh rebuilds its material fresh.
    objects['2'] = true
    renderer.refresh()

    expect(facesMaterial(renderer.objectsGroup, 'Object_2').clippingPlanes).toHaveLength(1)
    expect(facesMaterial(renderer.objectsGroup, 'Object_2').side).toBe(THREE.DoubleSide)
  })

  it('sectionWidgetCoverage returns a positive, floored size for an empty scene', () => {
    const scene = makeScene({})
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const coverage = renderer.sectionWidgetCoverage([0, 0, 0], [0, 0, 1])
    expect(coverage.halfU).toBeGreaterThan(0)
    expect(coverage.halfV).toBeGreaterThan(0)
    expect(coverage.offsetU).toBe(0)
    expect(coverage.offsetV).toBe(0)
  })
})

// tape-measure-rework WP-6: GUIDE_COLOR moved to viewport/guideColors.ts as
// the single source of truth shared with TapeMeasureTool's own preview —
// this is a one-line regression check that the refactor didn't change the
// actual rendered value.
describe('SceneRenderer — committed-guide color (tape-measure-rework WP-6)', () => {
  it('still renders committed line guides at 0x555555 after the GUIDE_COLOR de-duplication', () => {
    const scene = makeScene({ objects: {} })
    ;(scene as unknown as { guide_kind: (id: bigint) => string }).guide_kind = () => 'line'
    ;(scene as unknown as { guide_geometry: (id: bigint) => Float64Array }).guide_geometry = () =>
      new Float64Array([0, 0, 0, 1, 0, 0])
    ;(scene as unknown as { guide_ids: () => BigUint64Array }).guide_ids = () => new BigUint64Array([1n])
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.refreshGuides()

    const guideLine = renderer.guidesGroup.children.find(
      (c) => c instanceof THREE.LineSegments,
    ) as THREE.LineSegments
    expect(guideLine).toBeDefined()
    const mat = guideLine.material as THREE.LineDashedMaterial
    expect(mat.color.getHex()).toBe(new THREE.Color(0x555555).getHex())
  })
})

// ---------------------------------------------------------------------------
// D1 (section-plane-polish): the committed widget must always fully
// surround the model — size AND offset the quad to the visible-scene AABB
// projected into the plane's own (u, v) basis, not a diagonal-based square
// centered on the click point; and it must re-size when the model changes
// (staleness fix), including via the offset-drag path.
// ---------------------------------------------------------------------------
describe('SceneRenderer — section widget coverage (D1, section-plane-polish)', () => {
  /** A one-triangle mesh at an arbitrary world offset — lets a test build an
   * OFF-CENTER model instead of every object sharing `makeMesh`'s fixed
   * (0,0,0)-(1,0,0)-(0,1,0) triangle. */
  function makeMeshAt(offset: [number, number, number]) {
    const [ox, oy, oz] = offset
    return {
      positions: () => new Float32Array([ox, oy, oz, ox + 1, oy, oz, ox, oy + 1, oz]),
      normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
      indices: () => new Uint32Array([0, 1, 2]),
      colors: () => new Float32Array([1, 1, 1, 1, 1, 1, 1, 1, 1]),
      uvs: () => new Float32Array([0, 0, 1, 0, 0, 1]),
      group_material_ids: () => new BigUint64Array([SENTINEL]),
      group_starts: () => new Uint32Array([0]),
      group_counts: () => new Uint32Array([3]),
      group_backs: () => new Uint8Array([0]),
      edge_positions: () => new Float32Array([ox, oy, oz, ox + 1, oy, oz]),
      tangent_edge_positions: () => new Float32Array(0),
      cage_edge_positions: () => new Float32Array(0),
      watertight: () => true,
      free: vi.fn(),
    }
  }

  /** A scene with a single object built from an arbitrary mesh factory,
   * bypassing `makeScene`'s fixed-position `makeMesh`. */
  function makeOffsetScene(offset: [number, number, number]): WasmScene {
    return {
      object_ids: () => BigUint64Array.from([1n]),
      instance_ids: () => new BigUint64Array(),
      object_mesh: vi.fn(() => makeMeshAt(offset)),
      instance_def: () => undefined,
      instance_pose: () => undefined,
      component_member_objects: () => new BigUint64Array(),
      component_member_sketches: () => new BigUint64Array(),
      component_ids: () => new BigUint64Array(),
      sketch_ids: () => new BigUint64Array(),
      guide_ids: () => new BigUint64Array(),
    } as unknown as WasmScene
  }

  /** World-space bounds of the mesh `makeOffsetScene` builds at `offset`. */
  function worldBounds(offset: [number, number, number]) {
    const [ox, oy, oz] = offset
    return { min: [ox, oy, oz] as V3Tuple, max: [ox + 1, oy + 1, oz] as V3Tuple }
  }
  type V3Tuple = [number, number, number]

  /** Every corner of `debugSectionWidgetCorners()` must be OUTSIDE (or on)
   * `bounds` in the plane's own (u, v) basis — i.e. the rendered rectangle
   * fully contains the model's projected footprint. Trivial when `bounds`
   * degenerates to a point on the plane's own axis, but the real assertion
   * here is over the projected 2D extent. */
  function assertCoversWorldBounds(
    corners: V3Tuple[],
    origin: V3Tuple,
    normal: V3Tuple,
    bounds: { min: V3Tuple; max: V3Tuple },
  ) {
    const basis = facePlaneBasis(normal)
    expect(basis).not.toBeNull()
    const { u, v } = basis as { u: V3Tuple; v: V3Tuple }
    const project = (p: V3Tuple): [number, number] => {
      const dx = p[0] - origin[0], dy = p[1] - origin[1], dz = p[2] - origin[2]
      return [dx * u[0] + dy * u[1] + dz * u[2], dx * v[0] + dy * v[1] + dz * v[2]]
    }
    const cornerUV = corners.map(project)
    const rectMinU = Math.min(...cornerUV.map((c) => c[0]))
    const rectMaxU = Math.max(...cornerUV.map((c) => c[0]))
    const rectMinV = Math.min(...cornerUV.map((c) => c[1]))
    const rectMaxV = Math.max(...cornerUV.map((c) => c[1]))

    const modelCorners: V3Tuple[] = [
      [bounds.min[0], bounds.min[1], bounds.min[2]], [bounds.max[0], bounds.min[1], bounds.min[2]],
      [bounds.min[0], bounds.max[1], bounds.min[2]], [bounds.max[0], bounds.max[1], bounds.min[2]],
      [bounds.min[0], bounds.min[1], bounds.max[2]], [bounds.max[0], bounds.min[1], bounds.max[2]],
      [bounds.min[0], bounds.max[1], bounds.max[2]], [bounds.max[0], bounds.max[1], bounds.max[2]],
    ]
    for (const mc of modelCorners) {
      const [mu, mv] = project(mc)
      expect(mu).toBeGreaterThanOrEqual(rectMinU - 1e-9)
      expect(mu).toBeLessThanOrEqual(rectMaxU + 1e-9)
      expect(mv).toBeGreaterThanOrEqual(rectMinV - 1e-9)
      expect(mv).toBeLessThanOrEqual(rectMaxV + 1e-9)
    }
  }

  it('an OFF-CENTER model is fully covered when the section sits at the model itself (horizontal plane)', () => {
    const offset: [number, number, number] = [50, 30, 10]
    const scene = makeOffsetScene(offset)
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    // Origin at the model's own corner (a realistic click point — a section
    // is placed ON a face of the model), normal +Z.
    const origin: [number, number, number] = [offset[0], offset[1], offset[2]]
    renderer.setSectionPlane({ origin, normal: [0, 0, 1], active: true })

    const corners = renderer.debugSectionWidgetCorners()
    expect(corners).not.toBeNull()
    assertCoversWorldBounds(corners as [number, number, number][], origin, [0, 0, 1], worldBounds(offset))
  })

  it('an OFF-CENTER model is fully covered for a diagonal (non-axis-aligned) plane orientation', () => {
    const offset: [number, number, number] = [-20, 40, 5]
    const scene = makeOffsetScene(offset)
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const origin: [number, number, number] = [offset[0], offset[1], offset[2]]
    // Non-axis-aligned unit normal.
    const rawNormal: [number, number, number] = [1, 1, 1]
    const len = Math.hypot(...rawNormal)
    const normal: [number, number, number] = [rawNormal[0] / len, rawNormal[1] / len, rawNormal[2] / len]
    renderer.setSectionPlane({ origin, normal, active: true })

    const corners = renderer.debugSectionWidgetCorners()
    expect(corners).not.toBeNull()
    assertCoversWorldBounds(corners as [number, number, number][], origin, normal, worldBounds(offset))
  })

  it('an OFF-CENTER model is fully covered when the section origin sits far from the model (empty-ground placement)', () => {
    const offset: [number, number, number] = [100, 100, 0]
    const scene = makeOffsetScene(offset)
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    // Origin far from the model — the old diagonal/2-centered-at-origin
    // approach would badly under-cover this; the coverage must offset the
    // rectangle toward the model instead.
    const origin: [number, number, number] = [0, 0, 0]
    renderer.setSectionPlane({ origin, normal: [0, 0, 1], active: true })

    const corners = renderer.debugSectionWidgetCorners()
    expect(corners).not.toBeNull()
    assertCoversWorldBounds(corners as [number, number, number][], origin, [0, 0, 1], worldBounds(offset))
  })

  it('the widget GROWS after a model edit adds geometry beyond its current coverage (staleness fix)', () => {
    const objects: Record<string, boolean> = { '1': true } // origin-ish, from makeScene's fixed triangle
    const scene = makeScene({ objects })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane({ origin: [0, 0, 0], normal: [0, 0, 1], active: true })

    const before = renderer.currentSectionWidgetCoverage()
    expect(before).not.toBeNull()

    // Extend the mock scene with a second, far-away object and refresh —
    // the same seam (`_syncMaterialized`, reached via `refreshInstances`
    // inside `refresh`) that reasserts the section clip must also re-size
    // the widget.
    ;(scene as unknown as { object_ids: () => BigUint64Array }).object_ids = () =>
      BigUint64Array.from([1n, 2n])
    const originalMesh = (scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh
    ;(scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh = (id: bigint) => {
      if (id === 2n) return makeMeshAt([200, 200, 0])
      return (originalMesh as (id: bigint) => unknown)(id)
    }
    renderer.refresh()

    const after = renderer.currentSectionWidgetCoverage()
    expect(after).not.toBeNull()
    expect((after as SectionWidgetCoverage).halfU).toBeGreaterThan((before as SectionWidgetCoverage).halfU)
  })

  // Regression (adversarial review, coverage-math finding): a pure
  // selection/isolation change never touches geometry or visibility, so it
  // must NOT pay for a scene-AABB walk + widget rebuild on every click.
  it('a pure selection change (setSelectedInstances) does NOT rebuild the widget', () => {
    const scene = makeScene({
      instances: { '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } } },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setSectionPlane({ origin: [0, 0, 0], normal: [0, 0, 1], active: true })

    const widgetBefore = renderer.sectionGroup.getObjectByName('SectionWidget')
    expect(widgetBefore).toBeDefined()

    // Materializes the instance out of its batch — a pure selection change,
    // no geometry or visibility change.
    renderer.setSelectedInstances([10n])

    const widgetAfter = renderer.sectionGroup.getObjectByName('SectionWidget')
    // Same object IDENTITY — `_rebuildSectionWidget` always constructs a
    // fresh `THREE.Group`, so an unchanged reference proves no rebuild ran.
    expect(widgetAfter).toBe(widgetBefore)
  })

  // Regression (adversarial review, setHidden staleness): revealing a
  // previously-hidden object changes exactly what `sectionWidgetCoverage`'s
  // `expandByVisibleObject` walk sees (it prunes `visible === false`
  // subtrees), so it must re-size the widget on the same beat as adding new
  // geometry does — `setHidden` was the one bounds-changing seam that
  // didn't call `_resizeSectionWidget()`.
  it('the widget GROWS after revealing a previously-hidden object outside its current coverage (setHidden staleness fix)', () => {
    const objects: Record<string, boolean> = { '1': true, '2': true }
    const scene = makeScene({ objects })
    const originalMesh = (scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh
    ;(scene as unknown as { object_mesh: (id: bigint) => unknown }).object_mesh = (id: bigint) => {
      if (id === 2n) return makeMeshAt([200, 200, 0])
      return (originalMesh as (id: bigint) => unknown)(id)
    }
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    // Object 2 starts hidden — the section is placed while only object 1 is visible.
    renderer.setHidden([2n], [])
    renderer.setSectionPlane({ origin: [0, 0, 0], normal: [0, 0, 1], active: true })
    const before = renderer.currentSectionWidgetCoverage()
    expect(before).not.toBeNull()

    // Reveal object 2 — nothing about the SECTION changed, only visibility.
    renderer.setHidden([], [])

    const after = renderer.currentSectionWidgetCoverage()
    expect(after).not.toBeNull()
    expect((after as SectionWidgetCoverage).halfU).toBeGreaterThan((before as SectionWidgetCoverage).halfU)
  })

  it('an offset-drag (pure sweep along the normal) keeps the widget correctly positioned — the cached coverage travels with the live origin', () => {
    const offset: [number, number, number] = [10, 0, 0]
    const scene = makeOffsetScene(offset)
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const origin: [number, number, number] = [offset[0], offset[1], offset[2]]
    renderer.setSectionPlane({ origin, normal: [0, 0, 1], active: true })
    const beforeCoverage = renderer.currentSectionWidgetCoverage()

    // Sweep the origin along the normal (Z) — offset-along-normal never
    // changes the required (u, v) coverage (see `updateSectionPlaneOffset`'s
    // doc comment), so the CACHED coverage rectangle is unchanged...
    renderer.updateSectionPlaneOffset({ origin: [origin[0], origin[1], origin[2] + 5], normal: [0, 0, 1], active: true })
    expect(renderer.currentSectionWidgetCoverage()).toEqual(beforeCoverage)

    // ...but the WORLD corners follow the new origin (the widget visually
    // stays sized-and-offset correctly, not stuck at the old height).
    const corners = renderer.debugSectionWidgetCorners() as [number, number, number][]
    for (const c of corners) expect(c[2]).toBeCloseTo(5, 10)
    assertCoversWorldBounds(
      corners,
      [origin[0], origin[1], origin[2] + 5],
      [0, 0, 1],
      worldBounds(offset),
    )
  })
})

describe('SceneRenderer — isolate fade (setHiddenFaded/tickFades, Shop Mode)', () => {
  it('fades an object out over the given duration, then hides it and resets opacity to 1', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    // Pin `performance.now()` for the ARM call only, so the tween's
    // internal `startMs` is exactly `t0` — `tickFades` below takes an
    // explicit timestamp, so nothing else needs mocking.
    const t0 = 1_000
    const nowSpy = vi.spyOn(performance, 'now').mockReturnValue(t0)
    renderer.setHiddenFaded([1n], [], 240)
    nowSpy.mockRestore()
    // Still visible mid-fade — only opacity should have moved, not the
    // group's own visibility (that flips only once the tween completes).
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(true)
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(1)

    expect(renderer.tickFades(t0 + 60)).toBe(true)
    const midOpacity = facesMaterial(renderer.objectsGroup, 'Object_1').opacity
    expect(midOpacity).toBeGreaterThan(0)
    expect(midOpacity).toBeLessThan(1)
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(true)

    expect(renderer.tickFades(t0 + 240)).toBe(false)
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(false)
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(1)
  })

  it('fades an object back in symmetrically on un-isolate, unhiding immediately and animating opacity up', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setHidden([1n], []) // starts hidden, instant
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(false)

    const t0 = 2_000
    const nowSpy = vi.spyOn(performance, 'now').mockReturnValue(t0)
    renderer.setHiddenFaded([], [], 240)
    nowSpy.mockRestore()
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(true)
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(0)

    renderer.tickFades(t0 + 120)
    const midOpacity = facesMaterial(renderer.objectsGroup, 'Object_1').opacity
    expect(midOpacity).toBeGreaterThan(0)
    expect(midOpacity).toBeLessThan(1)

    expect(renderer.tickFades(t0 + 240)).toBe(false)
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(1)
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(true)
  })

  it('falls back to the plain instant setHidden when fadeMs is not positive', () => {
    const scene = makeScene({ objects: { '1': true } })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()

    renderer.setHiddenFaded([1n], [], 0)

    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(false)
    expect(renderer.tickFades(performance.now())).toBe(false)
  })

  it('a still-batched (un-materialized) instance hides instantly via slot degeneration, never animated — it shares its InstancedMesh material with its batch-mates', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const batch = instancedBatches(renderer.instancesGroup)[0]

    renderer.setHiddenFaded([], [10n], 240)

    expect(materializedGroups(renderer.instancesGroup)).toHaveLength(0)
    expect(slotMatrices(batch).filter(isDegenerate)).toHaveLength(1)
    // No tween was armed for it — nothing left in flight for tickFades to
    // advance next frame.
    expect(renderer.tickFades(performance.now())).toBe(false)
  })

  it('respects prefers-reduced-motion by falling back to the instant path', () => {
    const originalWindow = (globalThis as { window?: unknown }).window
    ;(globalThis as unknown as { window: { matchMedia: (q: string) => { matches: boolean } } }).window = {
      matchMedia: (query: string) => ({ matches: query === '(prefers-reduced-motion: reduce)' }),
    }
    try {
      const scene = makeScene({ objects: { '1': true } })
      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()

      renderer.setHiddenFaded([1n], [], 240)

      expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(false)
      expect(renderer.tickFades(performance.now())).toBe(false)
    } finally {
      if (originalWindow === undefined) delete (globalThis as { window?: unknown }).window
      else (globalThis as unknown as { window: unknown }).window = originalWindow
    }
  })
})

// Regression: a large SketchUp import painted hundreds of untextured
// materials, and `_buildMaterialArray` used to pass `color`/`map` as
// `undefined` for every one of them — a value THREE's `Material.setValues()`
// treats as a caller mistake and `console.warn`s about, once per key per
// material. That flooded the diagnostic log's 200-line tail (docs/dev/
// DIAGNOSTICS.md) and pushed everything else out of it. A minimal fake scene
// with its own painted (non-SENTINEL, untextured) material, kept separate
// from `makeScene`/`makeMesh` above rather than extending those shared
// helpers — every other test in this file relies on their SENTINEL-only mesh.
describe('SceneRenderer — untextured painted materials', () => {
  it('never logs a THREE.Material undefined-parameter warning, and still renders via vertex colors', () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const paintedMesh = {
        positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
        normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
        indices: () => new Uint32Array([0, 1, 2]),
        colors: () => new Float32Array([1, 1, 1, 1, 1, 1, 1, 1, 1]),
        uvs: () => new Float32Array([0, 0, 1, 0, 0, 1]),
        // A real (non-SENTINEL) palette material id, unlike every other
        // test's mesh in this file.
        group_material_ids: () => new BigUint64Array([7n]),
        group_starts: () => new Uint32Array([0]),
        group_counts: () => new Uint32Array([3]),
        group_backs: () => new Uint8Array([0]),
        edge_positions: () => new Float32Array([0, 0, 0, 1, 0, 0]),
        tangent_edge_positions: () => new Float32Array(0),
        cage_edge_positions: () => new Float32Array(0),
        watertight: () => true,
        free: vi.fn(),
      }
      const materialInfo = {
        has_texture: () => false,
        r: () => 200,
        g: () => 100,
        b: () => 50,
        a: () => 255,
        has_pbr: () => false,
        metallic: () => 0,
        roughness: () => 1,
        has_normal_map: () => false,
        free: vi.fn(),
      }
      const scene = {
        object_ids: () => new BigUint64Array([1n]),
        instance_ids: () => new BigUint64Array(),
        object_mesh: () => paintedMesh,
        instance_def: () => undefined,
        instance_pose: () => undefined,
        component_member_objects: () => new BigUint64Array(),
        instance_expanded_members: () => new BigUint64Array(),
        instance_expanded_local_poses: () => new Float64Array(),
        instance_expanded_shown: () => new Uint8Array(),
        component_member_sketches: () => new BigUint64Array(),
        component_ids: () => new BigUint64Array(),
        sketch_ids: () => new BigUint64Array(),
        guide_ids: () => new BigUint64Array(),
        material_info: () => materialInfo,
      } as unknown as WasmScene

      const renderer = new SceneRenderer(new THREE.Scene(), scene)
      renderer.refresh()

      const mat = facesMaterial(renderer.objectsGroup, 'Object_1')
      expect(mat.vertexColors).toBe(true)
      expect(mat.map).toBeNull()
      expect(warnSpy).not.toHaveBeenCalled()
    } finally {
      warnSpy.mockRestore()
    }
  })
})

describe('SceneRenderer — Model Health overlay split', () => {
  const overlay = (over: Partial<import('../health/healthReport').HealthOverlay> = {}) => ({
    ids: [1n, 2n],
    warnIds: [],
    rev: 0,
    current: null,
    capPreview: null,
    ...over,
  })
  const setup = () => {
    const base = makeScene({ objects: { '1': false, '2': false } })
    const rimSegments = vi.fn(() => new Float32Array([0, 0, 0, 1, 0, 0]))
    const rimHighlight = vi.fn(() => new Float32Array([0, 0, 0, 0, 1, 0]))
    const scene = Object.assign(base, { health_rim_segments: rimSegments, health_rim_highlight: rimHighlight })
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    return { renderer, rimSegments, rimHighlight }
  }

  it('moving the current finding / preview does not re-read the listed rims', () => {
    const { renderer, rimSegments, rimHighlight } = setup()
    renderer.setHealthOverlay(overlay())
    expect(rimSegments).toHaveBeenCalledTimes(1)
    renderer.setHealthOverlay(overlay({ current: { id: 1n, rim: 0 } }))
    renderer.setHealthOverlay(overlay({ current: { id: 1n, rim: 1 } }))
    renderer.setHealthOverlay(overlay({ current: { id: 1n, rim: 1 }, capPreview: [{ id: 2n, rim: 0 }] }))
    expect(rimSegments).toHaveBeenCalledTimes(1)
    expect(rimHighlight).toHaveBeenCalledTimes(4)
  })

  it('a changed listed set or document revision re-reads the listed rims', () => {
    const { renderer, rimSegments } = setup()
    renderer.setHealthOverlay(overlay())
    renderer.setHealthOverlay(overlay({ ids: [1n] }))
    expect(rimSegments).toHaveBeenCalledTimes(2)
    renderer.setHealthOverlay(overlay({ ids: [1n], rev: 1 }))
    expect(rimSegments).toHaveBeenCalledTimes(3)
    renderer.setHealthOverlay(null)
    renderer.setHealthOverlay(overlay({ ids: [1n], rev: 1 }))
    expect(rimSegments).toHaveBeenCalledTimes(4)
  })
})

describe('SceneRenderer — view-only isolation fade (setIsolationFade)', () => {
  const faceOpacity = (root: THREE.Object3D, name: string): number => {
    const mesh = root.getObjectByName(name) as THREE.Mesh
    const mat = mesh.material
    return ((Array.isArray(mat) ? mat[0] : mat) as THREE.MeshPhongMaterial).opacity
  }

  it('a faded world object stays drawn at 25 % although hidden; plain hidden objects do not draw', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true, '2': true, '3': true } }))
    renderer.refresh()
    renderer.setIsolationFade({ objects: new Set([2n]), instances: new Map() })
    renderer.setHidden([2n, 3n], [])
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(true)
    expect(renderer.objectsGroup.getObjectByName('Object_2')?.visible).toBe(true)
    expect(facesMaterial(renderer.objectsGroup, 'Object_2').opacity).toBeCloseTo(0.25)
    const edge = (renderer.objectsGroup.getObjectByName('Object_2') as THREE.Group).children.find(
      (c) => c instanceof THREE.LineSegments,
    ) as THREE.LineSegments
    expect((edge.material as THREE.LineBasicMaterial).opacity).toBeCloseTo(0.25)
    expect(renderer.objectsGroup.getObjectByName('Object_3')?.visible).toBe(false)
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(1)
  })

  it('clearing the fade restores full opacity and the plain hidden state', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true, '2': true } }))
    renderer.refresh()
    renderer.setIsolationFade({ objects: new Set([2n]), instances: new Map() })
    renderer.setHidden([2n], [])
    renderer.setIsolationFade(null)
    expect(renderer.objectsGroup.getObjectByName('Object_2')?.visible).toBe(false)
    renderer.setHidden([], [])
    expect(renderer.objectsGroup.getObjectByName('Object_2')?.visible).toBe(true)
    expect(facesMaterial(renderer.objectsGroup, 'Object_2').opacity).toBe(1)
  })

  it('fades only the other members of the one isolated instance; other placements stay hidden', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [5n, 6n], memberWatertight: { '5': false, '6': true } },
        '11': { def: 100n, pose: IDENTITY_POSE, memberIds: [5n, 6n], memberWatertight: { '5': false, '6': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setIsolationFade({ objects: new Set(), instances: new Map([[10n, new Set([5n])]]) })
    renderer.setHidden([6n], [11n])
    // Instance 10 drew out of its batch so its members can fade individually.
    const g10 = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    expect(g10.visible).toBe(true)
    expect(faceOpacity(g10, 'InstanceFace_10_5_0')).toBe(1)
    expect(faceOpacity(g10, 'InstanceFace_10_6_1')).toBeCloseTo(0.25)
    // The other placement draws nothing: not materialized, its batch slot zeroed.
    expect(renderer.instancesGroup.getObjectByName('Instance_11')).toBeUndefined()
    const batches = instancedBatches(renderer.instancesGroup)
    expect(batches.every((b) => slotMatrices(b).every(isDegenerate))).toBe(true)
    // Ending isolation brings every member back at full strength.
    renderer.setIsolationFade(null)
    renderer.setHidden([], [])
    const back = renderer.instancesGroup.getObjectByName('Instance_10')
    if (back !== undefined) expect(faceOpacity(back, 'InstanceFace_10_6_1')).toBe(1)
  })

  it('a wholly faded instance (rest of a group) draws faded though hidden', () => {
    const scene = makeScene({
      instances: { '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [5n], memberWatertight: { '5': true } } },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setIsolationFade({ objects: new Set(), instances: new Map([[10n, new Set<bigint>()]]) })
    renderer.setHidden([], [10n])
    const g = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    expect(g.visible).toBe(true)
    expect(faceOpacity(g, 'InstanceFace_10_5_0')).toBeCloseTo(0.25)
  })

  it('a print pass ignores isolation: base hidden set, no fade; the isolated view returns after', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true, '2': true, '3': true, '4': true } }))
    renderer.refresh()
    // 2 is isolated; 1 is faded context; 3 is the person's own hidden; 4 is hidden by isolation.
    renderer.setIsolationFade({ objects: new Set([1n]), instances: new Map() }, { objects: [3n], instances: [] })
    renderer.setHidden([1n, 3n, 4n], [])
    const visible = (id: number) => renderer.objectsGroup.getObjectByName(`Object_${id}`)?.visible
    expect([1, 2, 3, 4].map(visible)).toEqual([true, true, false, false])
    renderer.beginPrintPass({ style: 'shaded', restrictTo: null, includeGuides: true })
    expect([1, 2, 3, 4].map(visible)).toEqual([true, true, false, true])
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBe(1)
    renderer.endPrintPass()
    expect([1, 2, 3, 4].map(visible)).toEqual([true, true, false, false])
    expect(facesMaterial(renderer.objectsGroup, 'Object_1').opacity).toBeCloseTo(0.25)
  })

  it('a Selection-extent print does not draw the faded context', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true, '2': true } }))
    renderer.refresh()
    renderer.setIsolationFade({ objects: new Set([1n]), instances: new Map() }, { objects: [], instances: [] })
    renderer.setHidden([1n], [])
    renderer.beginPrintPass({ style: 'shaded', restrictTo: { objects: new Set([2n]), instances: new Set() }, includeGuides: true })
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(false)
    expect(renderer.objectsGroup.getObjectByName('Object_2')?.visible).toBe(true)
    renderer.endPrintPass()
  })
})

describe('SceneRenderer — a painted back on an open shell', () => {
  /** A one-triangle open shell whose face has a painted back: the back's
   *  group is the same triangle wound the other way, as the tessellator
   *  emits it (`group_backs` 1). */
  function meshWithBack() {
    return {
      ...makeMesh(false),
      positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0]),
      normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, -1, 0, 0, -1, 0, 0, -1]),
      indices: () => new Uint32Array([0, 1, 2, 3, 5, 4]),
      colors: () => new Float32Array(18).fill(1),
      uvs: () => new Float32Array(12),
      group_material_ids: () => new BigUint64Array([SENTINEL, SENTINEL]),
      group_starts: () => new Uint32Array([0, 3]),
      group_counts: () => new Uint32Array([3, 3]),
      group_backs: () => new Uint8Array([0, 1]),
    }
  }
  function materialsOf(renderer: SceneRenderer, name: string): THREE.MeshPhongMaterial[] {
    const group = renderer.objectsGroup.getObjectByName(name)
    if (group === undefined) throw new Error(`no group named ${name}`)
    return (group.children[0] as THREE.Mesh).material as THREE.MeshPhongMaterial[]
  }

  it('draws the back one-sided and keeps it so after the section clip is reasserted', () => {
    const scene = makeScene({ objects: { '9': false } })
    ;(scene as unknown as { object_mesh: unknown }).object_mesh = vi.fn(() => meshWithBack())
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const [front, back] = materialsOf(renderer, 'Object_9')
    // The open shell draws both sides; its painted back only the one side
    // that faces away from the face's front, or it would cover the front.
    expect(front.side).toBe(THREE.DoubleSide)
    expect(back.side).toBe(THREE.FrontSide)
    // Every rebuild reasserts the section state, which restores each
    // material's natural side: the back's is its one side, not the shell's.
    renderer.setSectionPlane(null)
    expect(materialsOf(renderer, 'Object_9')[1].side).toBe(THREE.FrontSide)
    // An active section forces every solid double-sided, and letting it go
    // brings the back's one side back.
    renderer.setSectionPlane({ origin: [0.5, 0, 0], normal: [1, 0, 0], active: true })
    expect(materialsOf(renderer, 'Object_9')[1].side).toBe(THREE.DoubleSide)
    renderer.setSectionPlane(null)
    expect(materialsOf(renderer, 'Object_9')[1].side).toBe(THREE.FrontSide)
    expect(materialsOf(renderer, 'Object_9')[0].side).toBe(THREE.DoubleSide)
  })
})

describe('SceneRenderer — guide spans (segments and rays)', () => {
  function guideRenderer(geometry: number[]) {
    const scene = makeScene({ objects: {} })
    ;(scene as unknown as { guide_kind: (id: bigint) => string }).guide_kind = () => 'line'
    ;(scene as unknown as { guide_geometry: (id: bigint) => Float64Array }).guide_geometry = () =>
      new Float64Array(geometry)
    ;(scene as unknown as { guide_ids: () => BigUint64Array }).guide_ids = () => new BigUint64Array([1n])
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.refreshGuides()
    return renderer
  }
  it('draws each line guide with its own stipple mask, short dashes when it has none', () => {
    const scene = makeScene({ objects: {} })
    ;(scene as unknown as { guide_kind: (id: bigint) => string }).guide_kind = () => 'line'
    ;(scene as unknown as { guide_geometry: (id: bigint) => Float64Array }).guide_geometry = () =>
      new Float64Array([0, 0, 0, 1, 0, 0])
    ;(scene as unknown as { guide_ids: () => BigUint64Array }).guide_ids = () => new BigUint64Array([1n, 2n])
    ;(scene as unknown as { guide_dash: (id: bigint) => number | undefined }).guide_dash = (id) =>
      id === 1n ? 0x1c47 : undefined
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.refreshGuides()
    const line = renderer.guidesGroup.children.find((c) => c instanceof THREE.LineSegments) as THREE.LineSegments
    const stipple = Array.from(line.geometry.getAttribute('stipple').array)
    expect(stipple).toEqual([0x1c47, 0x1c47, 0x3333, 0x3333])
  })

  function drawn(renderer: SceneRenderer): { pos: number[]; dist: number[] } {
    const line = renderer.guidesGroup.children.find((c) => c instanceof THREE.LineSegments) as THREE.LineSegments
    return {
      pos: Array.from(line.geometry.getAttribute('position').array),
      dist: Array.from(line.geometry.getAttribute('lineDistance').array),
    }
  }
  const view = (focus: [number, number, number]) => ({
    focus,
    eye: [focus[0], focus[1] - 5, focus[2]] as [number, number, number],
    dir: [0, 1, 0] as [number, number, number],
    spanAtFocus: 4,
    perspective: false,
  })

  it('a 6-element line still draws as an infinite window', () => {
    const r = guideRenderer([0, 0, 0, 1, 0, 0])
    r.updateGuideExtents(view([3, 0, 0]))
    const { dist } = drawn(r)
    expect(dist[0]).toBeLessThan(0)
    expect(dist[1]).toBeGreaterThan(3)
  })

  it('a short segment draws exactly between its ends whatever the window', () => {
    const r = guideRenderer([1, 2, 3, 1, 0, 0, 0, 0.0127])
    r.updateGuideExtents(view([40, 2, 3]))
    const { pos, dist } = drawn(r)
    expect(pos[0]).toBeCloseTo(1, 6)
    expect(pos[3]).toBeCloseTo(1.0127, 5)
    expect(dist[0]).toBe(0)
    expect(dist[1]).toBeCloseTo(0.0127, 6)
  })

  it('a ray never draws behind its origin', () => {
    const r = guideRenderer([0, 0, 0, 1, 0, 0, 0, Infinity])
    r.updateGuideExtents(view([-60, 0, 0]))
    const { pos, dist } = drawn(r)
    expect(dist[0]).toBeGreaterThanOrEqual(0)
    expect(dist[1]).toBeGreaterThanOrEqual(0)
    expect(pos[0]).toBeGreaterThanOrEqual(0)
    expect(pos[3]).toBeGreaterThanOrEqual(0)
    expect(pos[0]).toBe(pos[3]) // window misses the ray: nothing visible
  })
})

describe('SceneRenderer — whole-model render mode (X-ray / Wireframe)', () => {
  const edgeOf = (root: THREE.Object3D, name: string): THREE.LineSegments =>
    (root.getObjectByName(name) as THREE.Group).children.find((c) => c instanceof THREE.LineSegments) as THREE.LineSegments

  it('starts Shaded: opaque, depth-writing, color-writing faces', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    expect([m.opacity, m.transparent, m.depthWrite, m.colorWrite]).toEqual([1, false, true, true])
    expect(renderer.getRenderMode()).toBe('shaded')
  })

  it('X-ray: faces at 0.4 opacity, transparent, no depth write; edges untouched', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    renderer.setRenderMode('xray')
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    expect(m.opacity).toBeCloseTo(0.4)
    expect(m.transparent).toBe(true)
    expect(m.depthWrite).toBe(false)
    expect(m.colorWrite).toBe(true)
    const e = edgeOf(renderer.objectsGroup, 'Object_1').material as THREE.LineBasicMaterial
    expect(e.opacity).toBe(1)
    renderer.setRenderMode('shaded')
    expect([m.opacity, m.transparent, m.depthWrite]).toEqual([1, false, true])
  })

  it('flipping transparency asks three to recompile the material (OPAQUE variant forces alpha 1)', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    const version = m.version
    renderer.setRenderMode('xray')
    expect(m.version).toBeGreaterThan(version)
    const v2 = m.version
    renderer.setRenderMode('xray')
    expect(m.version).toBe(v2)
  })

  it('X-ray multiplies in the per-material opacity and the isolation dim', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    m.userData.baseOpacity = 0.5
    renderer.setRenderMode('xray')
    expect(m.opacity).toBeCloseTo(0.2)
    renderer.setActiveContext(new Set([99n]), null)
    expect(m.opacity).toBeCloseTo(0.4 * 0.5 * 0.55)
    renderer.setActiveContext(null, null)
    expect(m.opacity).toBeCloseTo(0.2)
  })

  it('Wireframe: faces write neither color nor depth, and edges still draw', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    renderer.setRenderMode('wireframe')
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    expect(m.colorWrite).toBe(false)
    expect(m.depthWrite).toBe(false)
    // The face mesh stays in the scene graph (picking is kernel-side).
    expect((renderer.objectsGroup.getObjectByName('Object_1') as THREE.Group).children.some((c) => c instanceof THREE.Mesh && c.visible)).toBe(true)
    expect(edgeOf(renderer.objectsGroup, 'Object_1').visible).toBe(true)
  })

  it('X-ray straight to Wireframe: the faces stop drawing (no "both on" look)', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    renderer.setRenderMode('xray')
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    expect(m.colorWrite).toBe(true)
    renderer.setRenderMode('wireframe')
    expect(m.colorWrite).toBe(false)
    expect(m.depthWrite).toBe(false)
    expect(m.opacity).toBe(1)
  })

  it('X-ray and Wireframe draw light edges on the dark theme; selection orange stays', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true, '2': true } }))
    renderer.refresh()
    renderer.setEdgeTheme('dark')
    renderer.setSelected([2n])
    const plain = edgeOf(renderer.objectsGroup, 'Object_1').material as THREE.LineBasicMaterial
    const picked = edgeOf(renderer.objectsGroup, 'Object_2').material as THREE.LineBasicMaterial
    expect(plain.color.getHex()).toBe(edgeColorFor('shaded', 'dark'))
    for (const mode of ['wireframe', 'xray'] as const) {
      renderer.setRenderMode(mode)
      expect(plain.color.getHex()).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
      expect(picked.color.getHex()).toBe(EDGE_COLOR_SELECTED)
    }
    // The light theme keeps the dark edges in every mode.
    renderer.setEdgeTheme('light')
    expect(plain.color.getHex()).toBe(edgeColorFor('xray', 'light'))
    expect(plain.color.getHex()).not.toBe(EDGE_COLOR_SEE_THROUGH_DARK)
    renderer.setEdgeTheme('dark')
    renderer.setRenderMode('shaded')
    expect(plain.color.getHex()).toBe(edgeColorFor('shaded', 'dark'))
    // Deselecting in Wireframe on dark restores the light edge, not the dark one.
    renderer.setRenderMode('wireframe')
    renderer.setSelected([])
    expect(picked.color.getHex()).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
    // Rebuilt edges are born in the mode's color.
    renderer.refresh()
    expect((edgeOf(renderer.objectsGroup, 'Object_1').material as THREE.LineBasicMaterial).color.getHex()).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
  })

  it('instanced batch edges recolor on the dark theme in X-ray and Wireframe, and new batches are born in the mode\'s color', () => {
    const scene = makeScene({
      instances: {
        '10': { def: 100n, pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
        '11': { def: 100n, pose: [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setEdgeTheme('dark')
    const edgeHex = () => (instancedEdges(renderer.instancesGroup)[0].material as THREE.LineBasicMaterial).color.getHex()
    expect(edgeHex()).toBe(edgeColorFor('shaded', 'dark'))
    for (const mode of ['xray', 'wireframe'] as const) {
      renderer.setRenderMode(mode)
      expect(edgeHex(), mode).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
    }
    // A rebuilt batch starts in Wireframe's color.
    renderer.refresh()
    expect(edgeHex()).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
    renderer.setRenderMode('shaded')
    expect(edgeHex()).toBe(edgeColorFor('shaded', 'dark'))
  })

  it('instance member highlights keep orange while the other members recolor on the dark theme', () => {
    const scene = makeScene({
      instances: {
        '10': {
          def: 100n,
          pose: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0],
          memberIds: [1n, 2n],
          memberWatertight: { '1': true, '2': true },
        },
      },
    })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setEdgeTheme('dark')
    renderer.setRenderMode('wireframe')
    renderer.setSelectedInstanceMembers(10n, [2n])
    const group = renderer.instancesGroup.getObjectByName('Instance_10') as THREE.Group
    const hex = (name: string) => ((group.getObjectByName(name) as THREE.LineSegments).material as THREE.LineBasicMaterial).color.getHex()
    // Materialized in Wireframe: born light, the picked member orange.
    expect(hex('InstanceEdge_10_1_0')).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
    expect(hex('InstanceEdge_10_2_1')).toBe(EDGE_COLOR_SELECTED)
    renderer.setRenderMode('shaded')
    expect(hex('InstanceEdge_10_1_0')).toBe(edgeColorFor('shaded', 'dark'))
    expect(hex('InstanceEdge_10_2_1')).toBe(EDGE_COLOR_SELECTED)
    renderer.setRenderMode('xray')
    expect(hex('InstanceEdge_10_1_0')).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
    renderer.setSelectedInstanceMembers(10n, [])
    expect(hex('InstanceEdge_10_2_1')).toBe(EDGE_COLOR_SEE_THROUGH_DARK)
  })

  it('toggledRenderMode: choosing a mode turns the other off; choosing it again returns to Shaded', () => {
    expect(toggledRenderMode('shaded', 'xray')).toBe('xray')
    expect(toggledRenderMode('wireframe', 'xray')).toBe('xray')
    expect(toggledRenderMode('xray', 'xray')).toBe('shaded')
    expect(toggledRenderMode('xray', 'wireframe')).toBe('wireframe')
    expect(toggledRenderMode('wireframe', 'wireframe')).toBe('shaded')
  })

  describe('films over faces (sketch-region fills and imprint overlays)', () => {
    const square: [number, number, number][] = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]]
    const edge = (i: number) => ({
      key: `e${i}`,
      a: square[i],
      b: square[(i + 1) % 4],
      store: { kind: 'topology', object: 1 },
      curve: null,
    })
    const unitsJson = JSON.stringify({
      units: [{ key: 'u', edges: [0, 1, 2, 3].map(edge), curves: [] }],
      regions: [{ key: 'r', outer: square, holes: [], over: { object: 1, face: 0 }, extrude: null }],
    })
    function makeFilmScene(): WasmScene {
      const scene = makeScene({ objects: { '1': true } }) as unknown as Record<string, unknown>
      scene.sketch_ids = () => BigUint64Array.from([500n])
      scene.sketch_lines = () => new Float32Array()
      scene.sketch_regions = () => BigUint64Array.from([1n])
      scene.region_boundary = () => new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
      scene.object_drawing_planes = () => new Float32Array([0, 0, 0, 0, 0, 1])
      scene.plane_units_json = () => unitsJson
      return scene as unknown as WasmScene
    }
    const films = (renderer: SceneRenderer): THREE.Material[] => {
      const out: THREE.Material[] = []
      for (const c of renderer.sketchGroup.children) if (c instanceof THREE.Mesh) out.push(c.material as THREE.Material)
      const imprints = renderer.objectsGroup.getObjectByName('Imprints_1')
      for (const c of imprints?.children ?? []) {
        if (c instanceof THREE.Mesh && !(c instanceof LineSegments2)) out.push(c.material as THREE.Material)
      }
      return out
    }

    it('Wireframe stops drawing them; X-ray and Shaded keep them; rebuilds honor the mode', () => {
      const renderer = new SceneRenderer(new THREE.Scene(), makeFilmScene())
      renderer.refresh()
      renderer.refreshAllSketches()
      // One sketch-region fill plus one imprint fill.
      expect(films(renderer)).toHaveLength(2)
      expect(films(renderer).map((m) => m.colorWrite)).toEqual([true, true])
      renderer.setRenderMode('wireframe')
      expect(films(renderer).map((m) => m.colorWrite)).toEqual([false, false])
      renderer.setRenderMode('xray')
      expect(films(renderer).map((m) => m.colorWrite)).toEqual([true, true])
      renderer.setRenderMode('wireframe')
      // A rebuild in Wireframe starts with the films off too.
      renderer.refreshAllSketches()
      renderer.refresh()
      expect(films(renderer).map((m) => m.colorWrite)).toEqual([false, false])
      // The imprint's ink lines are never hidden.
      const ink = renderer.objectsGroup.getObjectByName('Imprints_1')?.children.find((c) => c instanceof LineSegments2) as LineSegments2
      expect((ink.material as THREE.Material).colorWrite).toBe(true)
      renderer.setRenderMode('shaded')
      expect(films(renderer).map((m) => m.colorWrite)).toEqual([true, true])
    })
  })

  it('a Line art print pass honors the mode on its white face materials and restores afterwards', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.refresh()
    const mesh = (renderer.objectsGroup.getObjectByName('Object_1') as THREE.Group).children.find((c) => c instanceof THREE.Mesh) as THREE.Mesh
    const orig = mesh.material
    renderer.setRenderMode('xray')
    renderer.beginPrintPass({ style: 'lineart', restrictTo: null, includeGuides: false })
    const printed = mesh.material as THREE.MeshBasicMaterial
    expect(printed).not.toBe(orig)
    expect(printed.opacity).toBeCloseTo(0.4)
    expect(printed.depthWrite).toBe(false)
    renderer.endPrintPass()
    expect(mesh.material).toBe(orig)
    renderer.setRenderMode('wireframe')
    renderer.beginPrintPass({ style: 'lineart', restrictTo: null, includeGuides: false })
    expect((mesh.material as THREE.MeshBasicMaterial).colorWrite).toBe(false)
    renderer.endPrintPass()
  })

  it('materials built after the mode is set pick it up (refresh)', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), makeScene({ objects: { '1': true } }))
    renderer.setRenderMode('xray')
    renderer.refresh()
    const m = facesMaterial(renderer.objectsGroup, 'Object_1')
    expect(m.opacity).toBeCloseTo(0.4)
    expect(m.depthWrite).toBe(false)
  })
})

describe('SceneRenderer — instance materials (inherited by members)', () => {
  function sceneWith(inherited: Record<string, bigint[]>) {
    const instances: Parameters<typeof makeScene>[0]['instances'] = {
      '10': { def: 100n, pose: IDENTITY_POSE, memberIds: [1n], memberWatertight: { '1': true }, inherited: inherited['10'] },
      '11': { def: 100n, pose: [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true }, inherited: inherited['11'] },
      '12': { def: 101n, pose: IDENTITY_POSE, memberIds: [2n], memberWatertight: { '2': true }, inherited: inherited['12'] },
    }
    return { scene: makeScene({ instances }), instances }
  }
  const memberMeshSpy = (scene: WasmScene) =>
    (scene as unknown as { member_mesh: ReturnType<typeof vi.fn> }).member_mesh

  it('two placements of one member with different inherited materials build two batches', () => {
    const { scene } = sceneWith({ '10': [30n] })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const forMember1 = instancedBatches(renderer.instancesGroup).filter((b) => b.name.startsWith('InstanceBatch_1_'))
    expect(forMember1).toHaveLength(2)
    expect(forMember1.map((b) => b.count).sort()).toEqual([1, 1])
    expect(forMember1.some((b) => b.name.endsWith('_30'))).toBe(true)
    // Only the painted placement's variant crossed through member_mesh.
    expect(memberMeshSpy(scene)).toHaveBeenCalledWith(1n, 30n)
    expect(memberMeshSpy(scene)).toHaveBeenCalledTimes(1)
    expect(renderer.debugInstanceInherited(10n)).toEqual([30n])
    expect(renderer.debugInstanceInherited(11n)).toEqual([NO_MATERIAL])
  })

  it("changing one instance's material rebuilds only that member's batches", () => {
    const { scene, instances } = sceneWith({})
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    const before = instancedBatches(renderer.instancesGroup)
    const member2Before = before.find((b) => b.name.startsWith('InstanceBatch_2_'))
    const member1Before = before.find((b) => b.name.startsWith('InstanceBatch_1_'))
    expect(member1Before?.count).toBe(2)

    instances!['11'].inherited = [40n]
    renderer.refreshTouched({ instanceIds: [11n] })

    const after = instancedBatches(renderer.instancesGroup)
    const member1After = after.filter((b) => b.name.startsWith('InstanceBatch_1_'))
    expect(member1After).toHaveLength(2)
    expect(member1After.find((b) => b.name.endsWith('_40'))?.count).toBe(1)
    expect(member1After).not.toContain(member1Before)
    // The other member's batch is the very same object.
    expect(after.find((b) => b.name.startsWith('InstanceBatch_2_'))).toBe(member2Before)
  })

  it('a materialized placement draws the geometry of its own inherited material', () => {
    const { scene } = sceneWith({ '10': [30n] })
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    memberMeshSpy(scene).mockClear()
    meshSpy(scene).mockClear()
    renderer.setSelectedInstances([10n])
    // Served from the per-(member, inherited) cache: no fresh pull, and the
    // plain variant was never asked for this placement.
    expect(meshSpy(scene)).not.toHaveBeenCalled()
    const group = materializedGroups(renderer.instancesGroup).find((g) => g.name === 'Instance_10')
    expect(group).toBeDefined()
    expect(renderer.debugInstanceInherited(10n)).toEqual([30n])
    // The group's face geometry is the inherited variant (black), not the
    // plain one instance 11 draws (white) — the plain variant is cached too,
    // so a wrong id would be served silently without this check.
    const faces = group!.children.find((c) => c instanceof THREE.Mesh) as THREE.Mesh
    const colors = faces.geometry.getAttribute('color').array as Float32Array
    expect(Array.from(colors).every((c) => c === 0)).toBe(true)
    renderer.setSelectedInstances([11n])
    const plain = materializedGroups(renderer.instancesGroup).find((g) => g.name === 'Instance_11')
    const plainFaces = plain!.children.find((c) => c instanceof THREE.Mesh) as THREE.Mesh
    expect(Array.from(plainFaces.geometry.getAttribute('color').array as Float32Array).every((c) => c > 0)).toBe(true)
  })

  it('the Paint hover outlines the whole placement and clears', () => {
    const { scene } = sceneWith({})
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    renderer.setHoveredInstance(11n)
    expect(renderer.getHoveredInstance()).toBe(11n)
    const group = materializedGroups(renderer.instancesGroup).find((g) => g.name === 'Instance_11')
    expect(group).toBeDefined()
    const edges = group!.children.filter((c) => c instanceof THREE.LineSegments) as THREE.LineSegments[]
    expect((edges[0].material as THREE.LineBasicMaterial).color.getHex()).toBe(EDGE_COLOR_HOVER)
    renderer.setHoveredInstance(null)
    expect(materializedGroups(renderer.instancesGroup).find((g) => g.name === 'Instance_11')).toBeUndefined()
  })
})

describe('SceneRenderer — draw color language (free blue / attached orange)', () => {
  // The Draw color language: a sketch whose edges an Object owns is part of a
  // solid's face (orange); every other sketch (world, detached, group-held,
  // member) is free (blue). Reads the colour the renderer actually paints.
  const FREE = 0x2266cc
  const ATTACHED = 0xe0761c
  const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0])

  function drawingLines(renderer: SceneRenderer): { kind: string; color: number }[] {
    const out: { kind: string; color: number }[] = []
    renderer.sketchGroup.traverse((o) => {
      if (!('isLineSegments2' in o)) return
      const mat = (o as unknown as { material: LineMaterial }).material
      out.push({ kind: mat.userData.drawKind as string, color: mat.color.getHex() })
    })
    return out
  }

  function sketchRenderer(owners: Record<string, bigint | undefined>): SceneRenderer {
    const scene = makeScene({}) as unknown as Record<string, unknown>
    scene.sketch_ids = () => BigUint64Array.from(Object.keys(owners).map(BigInt))
    scene.sketch_owner_object = (s: bigint) => owners[s.toString()]
    scene.sketch_lines = () => SQUARE
    scene.sketch_regions = () => new BigUint64Array()
    scene.region_boundary = () => new Float32Array()
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()
    renderer.refreshAllSketches()
    return renderer
  }

  it('a sketch owned by an Object draws in the attached orange ink', () => {
    expect(drawingLines(sketchRenderer({ '5': 7n }))).toEqual([{ kind: 'attached', color: ATTACHED }])
  })

  it('a sketch with no owning Object draws in the free blue ink', () => {
    expect(drawingLines(sketchRenderer({ '5': undefined }))).toEqual([{ kind: 'free', color: FREE }])
  })

  it('mixed sketches split into one orange and one blue batch', () => {
    const lines = drawingLines(sketchRenderer({ '5': 7n, '6': undefined }))
    expect(lines).toHaveLength(2)
    expect(lines).toContainEqual({ kind: 'attached', color: ATTACHED })
    expect(lines).toContainEqual({ kind: 'free', color: FREE })
  })

  it('an imported sketch draws in the neutral edge colour at native width, with no fill', () => {
    const scene = makeScene({}) as unknown as Record<string, unknown>
    scene.sketch_ids = () => BigUint64Array.from([5n, 6n])
    scene.sketch_owner_object = () => undefined
    scene.sketch_is_imported = (s: bigint) => s === 5n
    scene.sketch_lines = () => SQUARE
    scene.sketch_regions = () => BigUint64Array.from([1n])
    scene.region_boundary = () => new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0])
    const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as WasmScene)
    renderer.refresh()
    renderer.refreshAllSketches()
    const lines = drawingLines(renderer)
    expect(lines).toContainEqual({ kind: 'plain', color: 0x1a1a1a })
    expect(lines).toContainEqual({ kind: 'free', color: FREE })
    // only the free sketch's region is filled
    expect((renderer as unknown as { sketchRegionMeshes: Map<unknown, unknown> }).sketchRegionMeshes.size).toBe(1)
    // the mark is re-read on every rebuild: clearing it brings the ink back
    scene.sketch_is_imported = () => false
    renderer.refreshAllSketches()
    expect(drawingLines(renderer).every((l) => l.kind === 'free')).toBe(true)
  })
})

describe('SceneRenderer — face mask (Fillet preview)', () => {
  /** Two one-triangle faces: vertices 0-2 are face 1, vertices 3-5 face 2. */
  function maskScene() {
    const scene = makeScene({ objects: { '1': true } })
    ;(scene as unknown as { object_mesh: unknown }).object_mesh = vi.fn(() => ({
      ...makeMesh(true),
      positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 2, 0, 0, 3, 0, 0, 2, 1, 0]),
      normals: () => new Float32Array(18),
      colors: () => new Float32Array(18),
      uvs: () => new Float32Array(12),
      indices: () => new Uint32Array([0, 1, 2, 3, 4, 5]),
      group_counts: () => new Uint32Array([6]),
    }))
    ;(scene as unknown as { face_mesh_range: unknown }).face_mesh_range = vi.fn((_o: bigint, f: bigint) =>
      f === 1n ? Uint32Array.from([0, 3]) : f === 2n ? Uint32Array.from([3, 3]) : undefined,
    )
    return scene
  }
  const indexOf = (root: THREE.Group): { count: number; start: number; groupCount: number } => {
    const mesh = root.getObjectByName('Object_1')!.children[0] as THREE.Mesh
    const g = mesh.geometry
    return { count: g.getIndex()!.count, start: g.groups[0].start, groupCount: g.groups[0].count }
  }

  it('drops the masked faces triangles and restores them on clear', () => {
    const root = new THREE.Scene()
    const renderer = new SceneRenderer(root, maskScene())
    renderer.refresh()
    expect(indexOf(renderer.objectsGroup).count).toBe(6)
    expect(renderer.setFaceMask(1n, [2n], 1000)).toBe(true)
    expect(indexOf(renderer.objectsGroup)).toEqual({ count: 3, start: 0, groupCount: 3 })
    // Same set again: no rebuild, still masked.
    expect(renderer.setFaceMask(1n, [2n], 1000)).toBe(true)
    // A different set rebuilds from the original buffer, not the filtered one.
    expect(renderer.setFaceMask(1n, [1n], 1000)).toBe(true)
    expect(indexOf(renderer.objectsGroup).count).toBe(3)
    renderer.clearFaceMask(1n)
    expect(indexOf(renderer.objectsGroup)).toEqual({ count: 6, start: 0, groupCount: 6 })
  })

  it('skips the mask on an object over the triangle budget', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), maskScene())
    renderer.refresh()
    expect(renderer.setFaceMask(1n, [2n], 1)).toBe(false)
    expect(indexOf(renderer.objectsGroup).count).toBe(6)
  })

  it('forgets the mask when the object is rebuilt', () => {
    const renderer = new SceneRenderer(new THREE.Scene(), maskScene())
    renderer.refresh()
    renderer.setFaceMask(1n, [2n], 1000)
    renderer.refresh()
    expect(indexOf(renderer.objectsGroup).count).toBe(6)
    // Clearing a mask that was dropped is a no-op.
    expect(() => renderer.clearFaceMask(1n)).not.toThrow()
  })
})

describe('SceneRenderer — hover highlight (setHoverHighlight)', () => {
  const NONE = {
    objects: [] as bigint[],
    instances: [] as bigint[],
    member: null,
    sketches: [] as bigint[],
    sketchInstance: null,
    draftSegments: new Float32Array(0),
    guide: null,
  }

  function hoverGroup(threeScene: THREE.Scene): THREE.Group {
    const g = threeScene.getObjectByName('Hover')
    if (g === undefined) throw new Error('no Hover group')
    return g as THREE.Group
  }

  it('redraws a hovered object\'s edges in the selection color, leaving its selection state alone', () => {
    const threeScene = new THREE.Scene()
    const renderer = new SceneRenderer(threeScene, makeScene({ objects: { '1': true } }))
    renderer.refresh()
    renderer.setHoverHighlight({ ...NONE, objects: [1n] })

    const [edges] = hoverGroup(threeScene).children as THREE.LineSegments[]
    expect((edges.material as THREE.LineBasicMaterial).color.getHex()).toBe(EDGE_COLOR_SELECTED)
    expect(Array.from(edges.geometry.getAttribute('position').array)).toEqual([0, 0, 0, 1, 0, 0])
    expect(renderer.getSelectedIds().objects).toEqual([])

    renderer.setHoverHighlight(null)
    expect(hoverGroup(threeScene).children).toHaveLength(0)
  })

  it('a print pass leaves it out, and it is back after', () => {
    const threeScene = new THREE.Scene()
    const renderer = new SceneRenderer(threeScene, makeScene({ objects: { '1': true } }))
    renderer.refresh()
    renderer.setHoverHighlight({ ...NONE, objects: [1n] })
    renderer.beginPrintPass({ style: 'shaded', restrictTo: null, includeGuides: true })
    expect(hoverGroup(threeScene).visible).toBe(false)
    renderer.endPrintPass()
    expect(hoverGroup(threeScene).visible).toBe(true)
    expect(hoverGroup(threeScene).children).toHaveLength(1)
  })

  it('a batched instance is outlined at its pose without materializing it', () => {
    const threeScene = new THREE.Scene()
    const renderer = new SceneRenderer(threeScene, makeScene({
      instances: {
        '10': { def: 100n, pose: [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0], memberIds: [1n], memberWatertight: { '1': true } },
      },
    }))
    renderer.refresh()
    renderer.setHoverHighlight({ ...NONE, instances: [10n] })

    const [edges] = hoverGroup(threeScene).children as THREE.LineSegments[]
    expect(edges.matrix.elements[12]).toBe(2) // the instance's translation
    expect(materializedGroups(renderer.instancesGroup)).toHaveLength(0)
  })

  it('drawn shapes get the on-top fat-line overlay; ids that no longer render are skipped', () => {
    const threeScene = new THREE.Scene()
    const renderer = new SceneRenderer(threeScene, makeScene({}))
    renderer.refresh()
    renderer.setHoverHighlight({ ...NONE, objects: [42n], draftSegments: new Float32Array([0, 0, 0, 1, 1, 0]) })

    const children = hoverGroup(threeScene).children
    expect(children).toHaveLength(1)
    expect(children[0]).toBeInstanceOf(LineSegments2)
  })
})

describe('SceneRenderer — the face cue of a component member (OW-14)', () => {
  const OUTER = [1, 0, 0, 10, 0, 1, 0, 0, 0, 0, 1, 0] // outer instance: +10 in x
  const NESTED = [1, 0, 0, 0, 0, 1, 0, 5, 0, 0, 1, 0] // def-local placement: +5 in y

  function cueRenderer(placements: { memberId: bigint; localPose: number[] }[]): SceneRenderer {
    const scene = makeScene({
      instances: { '10': { def: 100n, pose: OUTER, memberIds: [1n], memberWatertight: { '1': true }, placements } },
    })
    ;(scene as unknown as Record<string, unknown>).face_mesh_range = () => [0, 3]
    const renderer = new SceneRenderer(new THREE.Scene(), scene)
    renderer.refresh()
    return renderer
  }

  it('draws a flat definition\'s member at the instance pose', () => {
    const r = cueRenderer([{ memberId: 1n, localPose: IDENTITY_LOCAL_POSE }])
    const tris = r.faceTrianglePositions(1n, 7n, 10n)
    expect(Array.from(tris ?? [])).toEqual([10, 0, 0, 11, 0, 0, 10, 1, 0])
  })

  it('draws a nested member at the instance pose times its definition-local pose', () => {
    const r = cueRenderer([{ memberId: 1n, localPose: NESTED }])
    const tris = r.faceTrianglePositions(1n, 7n, 10n)
    expect(Array.from(tris ?? [])).toEqual([10, 5, 0, 11, 5, 0, 10, 6, 0])
    expect(r.memberPlacementPose(1n, 10n)?.[7]).toBe(5)
  })

  it('draws nothing when the member is placed twice at different poses (the pick cannot say which)', () => {
    const r = cueRenderer([
      { memberId: 1n, localPose: IDENTITY_LOCAL_POSE },
      { memberId: 1n, localPose: NESTED },
    ])
    expect(r.memberPlacementPose(1n, 10n)).toBeNull()
    expect(r.faceTrianglePositions(1n, 7n, 10n)).toBeNull()
  })
})

// ── Reflective materials ────────────────────────────────────────────────────
//
// With realistic mode on, a material with physically based properties
// (`has_pbr`) draws with `MeshStandardMaterial` and the environment the host
// supplies; every other material, and everything with the mode off, draws with
// `MeshPhongMaterial` as before. `userData.kind` ('phong' | 'standard')
// records which was built.

/** One palette entry of the mock kernel. `pbr` absent = a plain material. */
interface PaletteSpec {
  rgb: [number, number, number]
  a?: number
  pbr?: { metallic: number; roughness: number }
  textured?: boolean
  normalMap?: boolean
}

const PLAIN_ID = 7n
const SHINY_ID = 8n
const PBR_TEXTURE_BYTES = new Uint8Array([0x89, 0x50, 0x4e, 0x47])

function basePalette(): Map<bigint, PaletteSpec> {
  return new Map<bigint, PaletteSpec>([
    [PLAIN_ID, { rgb: [200, 100, 50] }],
    [SHINY_ID, { rgb: [180, 180, 190], pbr: { metallic: 1, roughness: 0.25 } }],
  ])
}

/** A mesh with one triangle group per listed material. */
function paintedMeshOf(
  materials: readonly bigint[],
  watertight: boolean,
  backs: readonly number[] = materials.map(() => 0),
) {
  return {
    ...makeMesh(watertight),
    indices: () => new Uint32Array(materials.flatMap(() => [0, 1, 2])),
    group_material_ids: () => BigUint64Array.from(materials),
    group_starts: () => Uint32Array.from(materials, (_, i) => i * 3),
    group_counts: () => Uint32Array.from(materials, () => 3),
    group_backs: () => Uint8Array.from(backs),
  }
}

/** A `makeScene` whose objects (or definition members) are painted from a
 *  palette. `palette` and `paint` are live: a test edits them the way a
 *  slider, an undo or a paint does, then syncs or refreshes. */
function makePaintedScene(opts: {
  /** Object or member id → the material of each of its face groups. */
  paint: Record<string, bigint[]>
  objects?: Record<string, boolean>
  instances?: NonNullable<Parameters<typeof makeScene>[0]['instances']>
  backs?: Record<string, number[]>
  palette?: Map<bigint, PaletteSpec>
}) {
  const palette = opts.palette ?? basePalette()
  const paint = opts.paint
  const scene = makeScene({ objects: opts.objects, instances: opts.instances })
  const patched = scene as unknown as Record<string, unknown>
  const watertightOf = (id: bigint): boolean => {
    const direct = opts.objects?.[id.toString()]
    if (direct !== undefined) return direct
    for (const inst of Object.values(opts.instances ?? {})) {
      if (inst.memberIds.includes(id)) return inst.memberWatertight[id.toString()]
    }
    return true
  }
  patched.object_mesh = vi.fn((id: bigint) =>
    paintedMeshOf(paint[id.toString()] ?? [SENTINEL], watertightOf(id), opts.backs?.[id.toString()]),
  )
  patched.material_info = (id: bigint) => {
    const spec = palette.get(id)
    if (spec === undefined) return undefined
    const snapshot = structuredClone(spec)
    return {
      has_texture: () => snapshot.textured === true,
      r: () => snapshot.rgb[0],
      g: () => snapshot.rgb[1],
      b: () => snapshot.rgb[2],
      a: () => snapshot.a ?? 255,
      has_pbr: () => snapshot.pbr !== undefined,
      metallic: () => snapshot.pbr?.metallic ?? 0,
      roughness: () => snapshot.pbr?.roughness ?? 1,
      has_normal_map: () => snapshot.normalMap === true,
      free: () => {},
    }
  }
  patched.material_texture_bytes = () => PBR_TEXTURE_BYTES
  patched.material_normal_map_bytes = () => PBR_TEXTURE_BYTES
  return { scene, palette, paint }
}

/** A renderer as a host with a reflection environment builds it. `env` is
 *  what the getter answers; reassign `host.env` to change it. */
function makeHost(scene: WasmScene, env: THREE.Texture | null = new THREE.Texture()) {
  const host = { env, getter: vi.fn((): THREE.Texture | null => host.env) }
  const threeScene = new THREE.Scene()
  const renderer = new HostedRenderer(threeScene, scene, {
    ...appSceneEnv(),
    reflectionEnvironment: host.getter,
  })
  return { renderer, threeScene, host }
}

/** One painted object per entry: object `i+1` carries `materials[i]`. */
function paintedObjects(materials: bigint[], palette?: Map<bigint, PaletteSpec>) {
  return makePaintedScene({
    objects: Object.fromEntries(materials.map((_, i) => [String(i + 1), true])),
    paint: Object.fromEntries(materials.map((m, i) => [String(i + 1), [m]])),
    palette,
  })
}

/** Three placements of one single-member definition painted `material`. */
function paintedInstances(material: bigint, poses: Record<string, number[]> = {
  '10': IDENTITY_POSE,
  '11': [1, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0],
  '12': [1, 0, 0, 4, 0, 1, 0, 0, 0, 0, 1, 0],
}) {
  return makePaintedScene({
    instances: Object.fromEntries(
      Object.entries(poses).map(([id, pose]) => [id, { def: 100n, pose, memberIds: [1n], memberWatertight: { '1': true } }]),
    ),
    paint: { '1': [material] },
  })
}

type FaceMaterial = THREE.MeshPhongMaterial | THREE.MeshStandardMaterial

function materialsOf(mesh: THREE.Mesh): FaceMaterial[] {
  return (Array.isArray(mesh.material) ? mesh.material : [mesh.material]) as FaceMaterial[]
}

function objectMesh(renderer: HostedRenderer, id: number): THREE.Mesh {
  return (renderer.objectsGroup.getObjectByName(`Object_${id}`) as THREE.Group).children[0] as THREE.Mesh
}

function objectMat(renderer: HostedRenderer, id: number): FaceMaterial {
  return materialsOf(objectMesh(renderer, id))[0]
}

function standardMat(m: THREE.Material): THREE.MeshStandardMaterial {
  expect((m as THREE.MeshStandardMaterial).isMeshStandardMaterial).toBe(true)
  return m as THREE.MeshStandardMaterial
}

function expectStandard(m: THREE.Material, env: THREE.Texture | null): void {
  const s = standardMat(m)
  expect(s.userData.kind).toBe('standard')
  expect(s.envMap).toBe(env)
}

function expectPhong(m: THREE.Material): void {
  expect((m as THREE.MeshPhongMaterial).isMeshPhongMaterial).toBe(true)
  expect(m.userData.kind).toBe('phong')
  expect((m as THREE.MeshPhongMaterial).envMap ?? null).toBeNull()
}

/** Everything about a Phong face material that decides how it draws. */
function phongState(m: THREE.Material) {
  const p = m as THREE.MeshPhongMaterial
  return {
    type: p.type,
    color: p.color.toArray(),
    specular: p.specular.toArray(),
    shininess: p.shininess,
    vertexColors: p.vertexColors,
    flatShading: p.flatShading,
    side: p.side,
    opacity: p.opacity,
    transparent: p.transparent,
    depthWrite: p.depthWrite,
    colorWrite: p.colorWrite,
    polygonOffset: [p.polygonOffset, p.polygonOffsetFactor, p.polygonOffsetUnits],
    envMap: p.envMap,
    map: p.map !== null,
    normalMap: p.normalMap !== null,
  }
}

/** The flags a face keeps on either shader. */
function faceFlags(m: THREE.Material) {
  const f = m as FaceMaterial
  return {
    vertexColors: f.vertexColors,
    flatShading: f.flatShading,
    side: f.side,
    naturalSide: f.userData.naturalSide,
    opacity: f.opacity,
    baseOpacity: f.userData.baseOpacity,
    transparent: f.transparent,
    depthWrite: f.depthWrite,
    colorWrite: f.colorWrite,
    polygonOffset: [f.polygonOffset, f.polygonOffsetFactor, f.polygonOffsetUnits],
  }
}

function disposeSpy(m: THREE.Material): ReturnType<typeof vi.fn> {
  const spy = vi.fn()
  m.addEventListener('dispose', spy)
  return spy
}

describe('SceneRenderer — reflective materials: two face shaders (D1, D2)', () => {
  it('mode on: a reflective material is standard with the environment and its own factors', () => {
    const { renderer, host } = makeHost(paintedObjects([SHINY_ID]).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    const m = objectMat(renderer, 1)
    expectStandard(m, host.env)
    const s = standardMat(m)
    expect(s.metalness).toBeCloseTo(1)
    expect(s.roughness).toBeCloseTo(0.25)
    // No Phong-style diffuse darkening: the factors drive the shader.
    expect(s.color.equals(s.userData.baseColor as THREE.Color)).toBe(true)
    expect(s.userData.materialId).toBe(SHINY_ID.toString())
  })

  it('mode on: a plain material and the default material are Phong, exactly as with the mode off', () => {
    const scene = paintedObjects([PLAIN_ID, SENTINEL]).scene
    const off = makeHost(scene).renderer
    off.setRealisticMaterials(false)
    off.refresh()
    const on = makeHost(scene).renderer
    on.setRealisticMaterials(true)
    on.refresh()
    for (const id of [1, 2]) {
      expectPhong(objectMat(on, id))
      expectPhong(objectMat(off, id))
      expect(phongState(objectMat(on, id))).toEqual(phongState(objectMat(off, id)))
    }
  })

  it('mode off: a reflective material draws the Phong approximation and no environment is asked for', () => {
    const { renderer, host } = makeHost(paintedObjects([SHINY_ID]).scene)
    renderer.setRealisticMaterials(false)
    renderer.refresh()
    renderer.syncPaletteOpacity()
    const m = objectMat(renderer, 1) as THREE.MeshPhongMaterial
    expectPhong(m)
    const linear = new THREE.Color().setRGB(180 / 255, 180 / 255, 190 / 255, THREE.SRGBColorSpace)
    const look = phongLook([linear.r, linear.g, linear.b], 1, 0.25)
    expect(m.shininess).toBeCloseTo(look.shininess)
    look.specular.forEach((v, i) => expect(m.specular.toArray()[i]).toBeCloseTo(v))
    const base = m.userData.baseColor as THREE.Color
    expect(m.color.r).toBeCloseTo(base.r * look.diffuseScale)
    expect(host.getter).not.toHaveBeenCalled()
  })

  it('a renderer whose mode was never set draws Phong', () => {
    const { renderer, host } = makeHost(paintedObjects([SHINY_ID]).scene)
    renderer.refresh()
    expectPhong(objectMat(renderer, 1))
    expect(host.getter).not.toHaveBeenCalled()
  })

  it('never sets scene.environment or scene.background', () => {
    const { renderer, threeScene } = makeHost(paintedObjects([SHINY_ID, PLAIN_ID]).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    renderer.syncPaletteOpacity()
    renderer.setRealisticMaterials(false)
    renderer.setRealisticMaterials(true)
    expect(threeScene.environment).toBeNull()
    expect(threeScene.background).toBeNull()
  })

  it('takes the environment the getter answers at each rebuild, and never disposes one (context restore)', () => {
    const { renderer, host } = makeHost(paintedObjects([SHINY_ID]).scene)
    const first = host.env as THREE.Texture
    const disposed = vi.fn()
    first.addEventListener('dispose', disposed)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    expectStandard(objectMat(renderer, 1), first)
    const second = new THREE.Texture()
    host.env = second
    renderer.refresh()
    expectStandard(objectMat(renderer, 1), second)
    expect(disposed).not.toHaveBeenCalled()
  })
})

describe('SceneRenderer — reflective materials: no environment (D4)', () => {
  const spyConsole = () =>
    (['log', 'info', 'warn', 'error', 'debug'] as const).map((k) => vi.spyOn(console, k).mockImplementation(() => {}))
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('draws as if the mode were off and logs once', () => {
    const painted = paintedObjects([SHINY_ID, SHINY_ID])
    const off = makeHost(painted.scene).renderer
    off.setRealisticMaterials(false)
    off.refresh()
    const spies = spyConsole()
    const { renderer } = makeHost(painted.scene, null)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    for (const id of [1, 2]) {
      expectPhong(objectMat(renderer, id))
      expect(phongState(objectMat(renderer, id))).toEqual(phongState(objectMat(off, id)))
    }
    renderer.refresh()
    renderer.setRealisticMaterials(false)
    renderer.setRealisticMaterials(true)
    renderer.syncPaletteOpacity()
    expect(spies.reduce((n, s) => n + s.mock.calls.length, 0)).toBe(1)
  })

  it('a slider commit updates in place: no endless rebuild over a kind that cannot be built', () => {
    spyConsole()
    const painted = paintedObjects([SHINY_ID])
    const { renderer } = makeHost(painted.scene, null)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    const before = objectMat(renderer, 1)
    const refresh = vi.spyOn(renderer, 'refresh')
    painted.palette.get(SHINY_ID)!.pbr = { metallic: 1, roughness: 0.9 }
    renderer.syncPaletteOpacity()
    expect(refresh).not.toHaveBeenCalled()
    expect(objectMat(renderer, 1)).toBe(before)
    expect((before as THREE.MeshPhongMaterial).shininess).toBeCloseTo(phongLook([0.5, 0.5, 0.5], 1, 0.9).shininess)
  })
})

describe('SceneRenderer — reflective materials: view factors (D7)', () => {
  /** A translucent reflective material, so the view factor and the material's
   *  own opacity can be told apart. */
  function glassHost() {
    const palette = basePalette()
    palette.set(SHINY_ID, { rgb: [255, 255, 255], a: 64, pbr: { metallic: 0, roughness: 0 } })
    const { renderer } = makeHost(paintedObjects([SHINY_ID, PLAIN_ID], palette).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    return renderer
  }
  const BASE = 64 / 255
  /** `opacity` is view factor × own opacity; `viewFade` is the view factor. */
  function expectFade(m: THREE.Material, viewFade: number, base = BASE) {
    expect(m.userData.viewFade).toBeCloseTo(viewFade)
    expect(m.opacity).toBeCloseTo(viewFade * base)
  }

  it('is 1 on a freshly built material, whatever its own opacity', () => {
    expectFade(objectMat(glassHost(), 1), 1)
  })

  it('X-ray fades it, and leaving X-ray restores it', () => {
    const renderer = glassHost()
    renderer.setRenderMode('xray')
    expectFade(objectMat(renderer, 1), 0.4)
    renderer.setRenderMode('shaded')
    expectFade(objectMat(renderer, 1), 1)
  })

  it('edit-scope dim, alone and with X-ray', () => {
    const renderer = glassHost()
    renderer.setActiveContext(new Set([99n]), null)
    const m = objectMat(renderer, 1)
    const dim = m.userData.viewFade as number
    expect(dim).toBeGreaterThan(0)
    expect(dim).toBeLessThan(1)
    expectFade(m, dim)
    renderer.setRenderMode('xray')
    expectFade(m, dim * 0.4)
    renderer.setRenderMode('shaded')
    renderer.setActiveContext(null, null)
    expectFade(m, 1)
  })

  it('isolation fade', () => {
    const renderer = glassHost()
    renderer.setIsolationFade({ objects: new Set([1n]), instances: new Map() })
    renderer.setHidden([1n], [])
    expectFade(objectMat(renderer, 1), 0.25)
    renderer.setIsolationFade(null)
    renderer.setHidden([], [])
    expectFade(objectMat(renderer, 1), 1)
  })

  it('a hide fade (Shop Mode) runs on the view factor too', () => {
    const renderer = glassHost()
    const nowSpy = vi.spyOn(performance, 'now').mockReturnValue(1_000)
    renderer.setHiddenFaded([1n], [], 240)
    nowSpy.mockRestore()
    renderer.tickFades(1_120)
    const m = objectMat(renderer, 1)
    expect(m.userData.viewFade).toBeGreaterThan(0)
    expect(m.userData.viewFade).toBeLessThan(1)
    expectFade(m, m.userData.viewFade as number)
    renderer.tickFades(1_240)
    expectFade(m, 1)
  })

  it('batched and materialized instances carry it', () => {
    const { renderer } = makeHost(paintedInstances(SHINY_ID).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    renderer.setSelectedInstances([11n])
    const batched = () => materialsOf(instancedBatches(renderer.instancesGroup)[0])[0]
    const loose = () => materialsOf(materializedGroups(renderer.instancesGroup)[0].children[0] as THREE.Mesh)[0]
    renderer.setRenderMode('xray')
    expectFade(batched(), 0.4, 1)
    expectFade(loose(), 0.4, 1)
    renderer.setRenderMode('shaded')
    renderer.setActiveContext(new Set([99n]), new Set())
    expect(batched().userData.viewFade).toBeLessThan(1)
    expectFade(batched(), batched().userData.viewFade as number, 1)
    expect(loose().userData.viewFade).toBeCloseTo(batched().userData.viewFade as number)
  })

  it('wireframe hides reflective faces as it does any other', () => {
    const renderer = glassHost()
    renderer.setRenderMode('wireframe')
    const m = objectMat(renderer, 1)
    expect([m.colorWrite, m.depthWrite]).toEqual([false, false])
  })
})

describe('SceneRenderer — reflective materials: reflection strength (D8)', () => {
  it('scales the environment on built and rebuilt reflective materials, without a rebuild', () => {
    const { renderer } = makeHost(paintedObjects([SHINY_ID]).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    const m = standardMat(objectMat(renderer, 1))
    const full = m.envMapIntensity
    expect(full).toBeGreaterThan(0)
    const refresh = vi.spyOn(renderer, 'refresh')
    renderer.setReflectionStrength(0.5)
    expect(refresh).not.toHaveBeenCalled()
    expect(objectMat(renderer, 1)).toBe(m)
    expect(m.envMapIntensity).toBeCloseTo(full * 0.5)
    renderer.refresh()
    expect(standardMat(objectMat(renderer, 1)).envMapIntensity).toBeCloseTo(full * 0.5)
    renderer.setReflectionStrength(1)
    expect(standardMat(objectMat(renderer, 1)).envMapIntensity).toBeCloseTo(full)
  })
})

describe('SceneRenderer — reflective materials: palette sync (D9)', () => {
  function shinyHost() {
    const painted = paintedObjects([SHINY_ID, PLAIN_ID])
    const { renderer, host } = makeHost(painted.scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    const refresh = vi.spyOn(renderer, 'refresh')
    return { renderer, host, refresh, ...painted }
  }

  it('a reflective material that stays reflective is updated in place', () => {
    const { renderer, palette, refresh } = shinyHost()
    const before = objectMat(renderer, 1)
    palette.set(SHINY_ID, { rgb: [180, 180, 190], a: 128, pbr: { metallic: 0.5, roughness: 0.7 } })
    renderer.syncPaletteOpacity()
    expect(refresh).not.toHaveBeenCalled()
    expect(objectMat(renderer, 1)).toBe(before)
    const m = standardMat(before)
    expect(m.metalness).toBeCloseTo(0.5)
    expect(m.roughness).toBeCloseTo(0.7)
    expect(m.color.equals(m.userData.baseColor as THREE.Color)).toBe(true)
    expect(m.opacity).toBeCloseTo(128 / 255)
    expect(m.userData.viewFade).toBeCloseTo(1)
  })

  it('plain to reflective rebuilds through refresh(), and back again (undo, redo)', () => {
    const { renderer, host, palette, refresh } = shinyHost()
    expectPhong(objectMat(renderer, 2))
    const plain = palette.get(PLAIN_ID)!
    palette.set(PLAIN_ID, { ...plain, pbr: { metallic: 0.5, roughness: 0.05 } })
    renderer.syncPaletteOpacity()
    expect(refresh).toHaveBeenCalledTimes(1)
    expectStandard(objectMat(renderer, 2), host.env)
    expect(standardMat(objectMat(renderer, 2)).metalness).toBeCloseTo(0.5)
    palette.set(PLAIN_ID, plain)
    renderer.syncPaletteOpacity()
    expect(refresh).toHaveBeenCalledTimes(2)
    expectPhong(objectMat(renderer, 2))
    expect((objectMat(renderer, 2) as THREE.MeshPhongMaterial).shininess).toBe(30)
    palette.set(PLAIN_ID, { ...plain, pbr: { metallic: 0.5, roughness: 0.05 } })
    renderer.syncPaletteOpacity()
    expectStandard(objectMat(renderer, 2), host.env)
  })

  it('with the mode off, a kind change in the palette stays in place', () => {
    const painted = paintedObjects([SHINY_ID, PLAIN_ID])
    const { renderer } = makeHost(painted.scene)
    renderer.setRealisticMaterials(false)
    renderer.refresh()
    const [a, b] = [objectMat(renderer, 1), objectMat(renderer, 2)]
    const refresh = vi.spyOn(renderer, 'refresh')
    renderer.syncPaletteOpacity()
    painted.palette.set(PLAIN_ID, { rgb: [200, 100, 50], pbr: { metallic: 1, roughness: 0 } })
    painted.palette.set(SHINY_ID, { rgb: [180, 180, 190] })
    renderer.syncPaletteOpacity()
    expect(refresh).not.toHaveBeenCalled()
    expect(objectMat(renderer, 1)).toBe(a)
    expect(objectMat(renderer, 2)).toBe(b)
    expect((a as THREE.MeshPhongMaterial).shininess).toBe(30)
    expect((b as THREE.MeshPhongMaterial).shininess).toBeCloseTo(160)
  })

  it('a kind change swaps batches and materialized instances in the same call', () => {
    const painted = paintedInstances(PLAIN_ID)
    const { renderer, host } = makeHost(painted.scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    renderer.setSelectedInstances([11n])
    const all = () => [
      ...instancedBatches(renderer.instancesGroup).flatMap(materialsOf),
      ...materializedGroups(renderer.instancesGroup).flatMap((g) => materialsOf(g.children[0] as THREE.Mesh)),
    ]
    expect(all()).toHaveLength(2)
    all().forEach(expectPhong)
    painted.palette.set(PLAIN_ID, { rgb: [200, 100, 50], pbr: { metallic: 1, roughness: 0 } })
    renderer.syncPaletteOpacity()
    expect(all()).toHaveLength(2)
    all().forEach((m) => expectStandard(m, host.env))
    painted.palette.set(PLAIN_ID, { rgb: [200, 100, 50] })
    renderer.syncPaletteOpacity()
    expect(all()).toHaveLength(2)
    all().forEach(expectPhong)
  })

  it('a kind swap keeps X-ray, the section cut, dim and selection', () => {
    const { renderer, palette } = shinyHost()
    renderer.setSelected([2n])
    renderer.setRenderMode('xray')
    renderer.setActiveContext(new Set([99n]), null)
    renderer.setSectionPlane({ origin: [0.5, 0, 0], normal: [1, 0, 0], active: true })
    const fade = objectMat(renderer, 1).userData.viewFade as number
    palette.set(PLAIN_ID, { rgb: [200, 100, 50], pbr: { metallic: 1, roughness: 0 } })
    renderer.syncPaletteOpacity()
    const m = standardMat(objectMat(renderer, 2))
    expect(m.clippingPlanes).toHaveLength(1)
    expect(m.side).toBe(THREE.DoubleSide)
    expect(m.userData.viewFade).toBeCloseTo(fade)
    expect(m.opacity).toBeCloseTo(fade)
    expect(renderer.getSelectedIds().objects).toEqual([2n])
  })

  it('painting, replacing or deleting a material gives rebuilt faces the new shader', () => {
    const { renderer, host, paint } = shinyHost()
    const repaint = (material: bigint) => {
      paint['2'] = [material]
      renderer.refreshTouched({ objectIds: [2n] })
      return objectMat(renderer, 2)
    }
    expectStandard(repaint(SHINY_ID), host.env)
    expectPhong(repaint(PLAIN_ID))
    expectStandard(repaint(SHINY_ID), host.env)
    expectPhong(repaint(SENTINEL))
  })
})

describe('SceneRenderer — reflective materials: toggling the mode (D10)', () => {
  function toggleHost() {
    const painted = paintedObjects([SHINY_ID, PLAIN_ID, SHINY_ID])
    const { renderer, host } = makeHost(painted.scene)
    renderer.setRealisticMaterials(false)
    renderer.refresh()
    return { renderer, host }
  }

  it('rebuilds through refresh(): on draws standard, off draws what a never-toggled renderer draws', () => {
    const { renderer, host } = toggleHost()
    const today = phongState(objectMat(renderer, 1))
    const refresh = vi.spyOn(renderer, 'refresh')
    renderer.setRealisticMaterials(true)
    expect(refresh).toHaveBeenCalled()
    expectStandard(objectMat(renderer, 1), host.env)
    expectPhong(objectMat(renderer, 2))
    renderer.setRealisticMaterials(false)
    expectPhong(objectMat(renderer, 1))
    expect(phongState(objectMat(renderer, 1))).toEqual(today)
  })

  it('selection, hidden set, X-ray and edit-scope dim survive both ways', () => {
    const { renderer } = toggleHost()
    renderer.setSelected([2n])
    renderer.setHidden([3n], [])
    renderer.setRenderMode('xray')
    renderer.setActiveContext(new Set([99n]), null)
    const opacity = objectMat(renderer, 1).opacity
    const edge = () =>
      ((renderer.objectsGroup.getObjectByName('Object_2') as THREE.Group).children[1] as THREE.LineSegments)
        .material as THREE.LineBasicMaterial
    for (const on of [true, false]) {
      renderer.setRealisticMaterials(on)
      expect(renderer.getRenderMode()).toBe('xray')
      const m = objectMat(renderer, 1)
      expect([m.opacity, m.transparent, m.depthWrite]).toEqual([expect.closeTo(opacity), true, false])
      if (on) expect(m.userData.viewFade).toBeCloseTo(opacity)
      expect(edge().color.getHex()).toBe(EDGE_COLOR_SELECTED)
      expect(renderer.getSelectedIds().objects).toEqual([2n])
      expect(renderer.objectsGroup.getObjectByName('Object_3')?.visible).toBe(false)
    }
  })

  it('wireframe survives the toggle', () => {
    const { renderer } = toggleHost()
    renderer.setRenderMode('wireframe')
    renderer.setRealisticMaterials(true)
    expect(objectMat(renderer, 1).colorWrite).toBe(false)
    expect(objectMat(renderer, 1).depthWrite).toBe(false)
  })

  it('an isolation fade survives the toggle', () => {
    const { renderer } = toggleHost()
    renderer.setIsolationFade({ objects: new Set([1n]), instances: new Map() })
    renderer.setHidden([1n], [])
    renderer.setRealisticMaterials(true)
    expect(renderer.objectsGroup.getObjectByName('Object_1')?.visible).toBe(true)
    expect(objectMat(renderer, 1).opacity).toBeCloseTo(0.25)
    expect(objectMat(renderer, 1).userData.viewFade).toBeCloseTo(0.25)
  })

  it('a section cut still clips and draws both sides, and releasing it restores the natural side', () => {
    const { renderer } = toggleHost()
    renderer.setSectionPlane({ origin: [0.5, 0, 0], normal: [1, 0, 0], active: true })
    for (const on of [true, false, true]) {
      renderer.setRealisticMaterials(on)
      expect(objectMat(renderer, 1).clippingPlanes).toHaveLength(1)
      expect(objectMat(renderer, 1).side).toBe(THREE.DoubleSide)
    }
    renderer.setSectionPlane(null)
    expect(objectMat(renderer, 1).clippingPlanes).toBeFalsy()
    expect(objectMat(renderer, 1).side).toBe(THREE.FrontSide)
  })

  it('a selected instance stays materialized and takes the new shader, as its batch does', () => {
    const { renderer, host } = makeHost(paintedInstances(SHINY_ID).scene)
    renderer.refresh()
    renderer.setSelectedInstances([11n])
    renderer.setRealisticMaterials(true)
    const groups = materializedGroups(renderer.instancesGroup)
    expect(groups.map((g) => g.name)).toEqual(['Instance_11'])
    expectStandard(materialsOf(groups[0].children[0] as THREE.Mesh)[0], host.env)
    expectStandard(materialsOf(instancedBatches(renderer.instancesGroup)[0])[0], host.env)
  })
})

describe('SceneRenderer — reflective materials: print pass (D11)', () => {
  function printHost() {
    const painted = paintedObjects([SHINY_ID, PLAIN_ID])
    const { renderer, host } = makeHost(painted.scene)
    renderer.setRealisticMaterials(false)
    renderer.refresh()
    return { renderer, host, ...painted }
  }
  const opts = (style: 'shaded' | 'lineart') => ({ style, restrictTo: null, includeGuides: true })

  for (const style of ['shaded', 'lineart'] as const) {
    it(`a toggle during a ${style} pass waits for endPrintPass`, () => {
      const { renderer, host } = printHost()
      const saved = objectMat(renderer, 1)
      const disposed = disposeSpy(saved)
      renderer.beginPrintPass(opts(style))
      const during = objectMesh(renderer, 1).material
      const refresh = vi.spyOn(renderer, 'refresh')
      renderer.setRealisticMaterials(true)
      expect(refresh).not.toHaveBeenCalled()
      expect(objectMesh(renderer, 1).material).toBe(during)
      expect(disposed).not.toHaveBeenCalled()
      renderer.endPrintPass()
      expectStandard(objectMat(renderer, 1), host.env)
      expect(objectMat(renderer, 1)).not.toBe(saved)
      expect(disposed).toHaveBeenCalled()
    })

    it(`a kind swap during a ${style} pass waits for endPrintPass`, () => {
      const { renderer, host, palette } = printHost()
      renderer.setRealisticMaterials(true)
      const saved = objectMat(renderer, 2)
      const disposed = disposeSpy(saved)
      renderer.beginPrintPass(opts(style))
      const during = objectMesh(renderer, 2).material
      const refresh = vi.spyOn(renderer, 'refresh')
      palette.set(PLAIN_ID, { rgb: [200, 100, 50], pbr: { metallic: 1, roughness: 0 } })
      renderer.syncPaletteOpacity()
      expect(refresh).not.toHaveBeenCalled()
      expect(objectMesh(renderer, 2).material).toBe(during)
      expect(disposed).not.toHaveBeenCalled()
      renderer.endPrintPass()
      expectStandard(objectMat(renderer, 2), host.env)
      expect(disposed).toHaveBeenCalled()
    })
  }

  it('toggled twice during a pass, the last request wins', () => {
    const { renderer } = printHost()
    renderer.beginPrintPass(opts('lineart'))
    renderer.setRealisticMaterials(true)
    renderer.setRealisticMaterials(false)
    renderer.endPrintPass()
    expectPhong(objectMat(renderer, 1))
  })

  it('the deferred change is applied once, not again at the next pass', () => {
    const { renderer } = printHost()
    renderer.beginPrintPass(opts('shaded'))
    renderer.setRealisticMaterials(true)
    renderer.endPrintPass()
    const m = objectMat(renderer, 1)
    renderer.beginPrintPass(opts('shaded'))
    renderer.endPrintPass()
    expect(objectMat(renderer, 1)).toBe(m)
  })

  it('a shaded pass keeps the current shaders; a line-art pass prints flat white and restores them', () => {
    const { renderer, host } = printHost()
    renderer.setRealisticMaterials(true)
    const m = objectMat(renderer, 1)
    renderer.beginPrintPass(opts('shaded'))
    expect(objectMat(renderer, 1)).toBe(m)
    renderer.endPrintPass()
    renderer.beginPrintPass(opts('lineart'))
    expect((objectMesh(renderer, 1).material as unknown as THREE.MeshBasicMaterial).isMeshBasicMaterial).toBe(true)
    renderer.endPrintPass()
    expect(objectMat(renderer, 1)).toBe(m)
    expectStandard(m, host.env)
  })
})

describe('SceneRenderer — reflective materials: instances (D12)', () => {
  const placements: [string, number[]][] = [
    ['an ordinary', IDENTITY_POSE],
    ['a mirrored', REFLECTED_POSE],
  ]
  for (const [name, pose] of placements) {
    it(`hovering or selecting ${name} placement keeps its shader and factors`, () => {
      const { renderer, host } = makeHost(paintedInstances(SHINY_ID, { '10': pose, '11': pose }).scene)
      renderer.setRealisticMaterials(true)
      renderer.refresh()
      const batched = standardMat(materialsOf(instancedBatches(renderer.instancesGroup)[0])[0])
      expectStandard(batched, host.env)
      const look = (m: THREE.Material) => {
        const s = standardMat(m)
        return [s.userData.kind, s.envMap, s.envMapIntensity, s.metalness, s.roughness, s.color.getHex(), s.opacity, s.userData.viewFade]
      }
      const loose = () => materialsOf(materializedGroups(renderer.instancesGroup)[0].children[0] as THREE.Mesh)[0]
      renderer.setHoveredInstance(11n)
      expect(look(loose())).toEqual(look(batched))
      renderer.setHoveredInstance(null)
      renderer.setSelectedInstances([11n])
      expect(look(loose())).toEqual(look(batched))
    })
  }

  it('a plain material stays Phong in batches and materialized instances', () => {
    const { renderer } = makeHost(paintedInstances(PLAIN_ID).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    renderer.setSelectedInstances([11n])
    expectPhong(materialsOf(instancedBatches(renderer.instancesGroup)[0])[0])
    expectPhong(materialsOf(materializedGroups(renderer.instancesGroup)[0].children[0] as THREE.Mesh)[0])
  })
})

describe('SceneRenderer — reflective materials: maps, flags and groups (D13)', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('a textured reflective material keeps its image and normal map and draws no other map', () => {
    vi.spyOn(THREE.TextureLoader.prototype, 'load').mockImplementation(() => new THREE.Texture())
    const palette = basePalette()
    palette.set(SHINY_ID, { rgb: [255, 0, 0], textured: true, normalMap: true, pbr: { metallic: 0.5, roughness: 0.5 } })
    const { renderer, host } = makeHost(paintedObjects([SHINY_ID], palette).scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    const check = () => {
      const m = standardMat(objectMat(renderer, 1))
      expectStandard(m, host.env)
      expect(m.vertexColors).toBe(false)
      expect(m.map).not.toBeNull()
      expect(m.color.getHex()).toBe(0xff0000)
      expect(m.normalMap).not.toBeNull()
      expect([m.metalnessMap, m.roughnessMap, m.aoMap]).toEqual([null, null, null])
    }
    check()
    renderer.syncPaletteOpacity()
    check()
  })

  it('back paint, open shells and translucency keep their flags on either shader', () => {
    const palette = basePalette()
    palette.set(SHINY_ID, { rgb: [180, 180, 190], a: 100, pbr: { metallic: 1, roughness: 0.25 } })
    const painted = makePaintedScene({
      objects: { '1': true, '2': false },
      paint: { '1': [SHINY_ID, SHINY_ID], '2': [SHINY_ID, SHINY_ID] },
      backs: { '1': [0, 1], '2': [0, 1] },
      palette,
    })
    const { renderer } = makeHost(painted.scene)
    renderer.refresh()
    const flags = () => [1, 2].flatMap((id) => materialsOf(objectMesh(renderer, id)).map(faceFlags))
    const off = flags()
    renderer.setRealisticMaterials(true)
    for (const id of [1, 2]) materialsOf(objectMesh(renderer, id)).forEach(standardMat)
    expect(flags()).toEqual(off)
  })

  it('flat-shaded batch buckets stay flat on either shader', () => {
    const { renderer } = makeHost(paintedInstances(SHINY_ID, { '10': REFLECTED_POSE }).scene)
    renderer.refresh()
    const flags = () => instancedBatches(renderer.instancesGroup).flatMap((b) => materialsOf(b).map(faceFlags))
    const off = flags()
    expect(off[0].flatShading).toBe(true)
    renderer.setRealisticMaterials(true)
    materialsOf(instancedBatches(renderer.instancesGroup)[0]).forEach(standardMat)
    expect(flags()).toEqual(off)
  })

  it('a mesh with mixed groups picks the shader per group', () => {
    const painted = makePaintedScene({ objects: { '1': true }, paint: { '1': [PLAIN_ID, SHINY_ID, SENTINEL] } })
    const { renderer, host } = makeHost(painted.scene)
    renderer.setRealisticMaterials(true)
    renderer.refresh()
    const [plain, shiny, unpainted] = materialsOf(objectMesh(renderer, 1))
    expectPhong(plain)
    expectStandard(shiny, host.env)
    expectPhong(unpainted)
    expect(objectMesh(renderer, 1).geometry.groups.map((g) => g.materialIndex)).toEqual([0, 1, 2])
  })
})
