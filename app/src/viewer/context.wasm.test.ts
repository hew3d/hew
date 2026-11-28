/**
 * Viewer context and picking against the REAL viewer wasm, on
 * `app/e2e/fixtures/viewer-parts.hew`: click and double-click selection
 * (D23, D24), leaving a level, the context scope sets, the hidden sets
 * (D21), and the rules inside an entered component instance.
 *
 * Every handle is read from the loaded scene, never hard-coded. Rays are
 * aimed at coordinates computed from the fixture's known geometry (metres).
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg-viewer/wasm_viewer.js'
import type { FacePickJs } from '../wasm/pkg-viewer/wasm_viewer.js'
import type { NodeRef } from '../panels/nodeModel'
import {
  clickPick,
  computeHidden,
  contextScope,
  doubleClickPick,
  initialContextState,
  leaveLevel,
} from './context'
import type { ViewerContextState, ViewerPick } from './context'

const dir = fileURLToPath(new URL('.', import.meta.url))
let fixture: Uint8Array

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(dir, '../wasm/pkg-viewer/wasm_viewer_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  fixture = new Uint8Array(await readFile(resolve(dir, '../../e2e/fixtures/viewer-parts.hew')))
})

// ------------------------------------------------------------------ setup

/** The fixture's handles, read from the loaded scene. */
interface Parts {
  scene: Scene
  board: bigint
  cube: bigint
  tagged: bigint
  eyed: bigint
  drawer: bigint
  front: bigint
  side: bigint
  cabinet: bigint
  cabinetDef: bigint
  back: bigint
  shelf: bigint
  peg: bigint
}

/** Straight-down rays start this high, above every part. */
const DOWN_FROM_Z = 5

/** Ground-plane (x, y) points that a straight-down ray hits. */
const AT = {
  board: [0, 0],
  cubeTop: [0.9, 0.1],
  taggedPlate: [1.04, -0.02],
  eyedPlate: [0.135, -0.115],
  front: [0.2, 0.709],
  side: [0.006, 0.9],
  back: [-1.069732, 0.249541],
  shelf: [-0.974641, -0.044378],
  peg: [-1.288681, -0.108987],
  pegSecond: [-0.654265, 0.186745],
  // Empty: nothing in the fixture is under this point.
  empty: [-3, 3],
} as const

/** The home view direction: the ray that reaches the plates first. */
const TOWARD_EYE = [3.5, -3.0, 2.5]
const DEG = Math.PI / 180
/** A point on the board's top, under the user-hidden plate from the home view. */
const BOARD_UNDER_EYED_PLATE = [
  0.01 * Math.sin(20 * DEG) * Math.sin(30 * DEG),
  -0.01 * Math.sin(20 * DEG) * Math.cos(30 * DEG),
  0.2 + 0.01 * Math.cos(20 * DEG),
]
/** A point on the cube's top, under the tag-hidden plate from the home view. */
const CUBE_TOP_UNDER_TAGGED_PLATE = [0.9, 0.1, 0.2]

function loadScene(): Scene {
  const scene = new Scene()
  scene.load(fixture)
  return scene
}

/** The face a straight-down ray through (x, y) hits first, as a viewer pick. */
function pickDown(scene: Scene, [x, y]: readonly number[]): FacePickJs | undefined {
  return scene.pick_face(x, y, DOWN_FROM_Z, 0, 0, -1)
}

/** The face a ray from the home view direction through `at` hits first. */
function pickFromHome(scene: Scene, at: readonly number[]): FacePickJs | undefined {
  return scene.pick_face(
    at[0] + TOWARD_EYE[0],
    at[1] + TOWARD_EYE[1],
    at[2] + TOWARD_EYE[2],
    -TOWARD_EYE[0],
    -TOWARD_EYE[1],
    -TOWARD_EYE[2],
  )
}

/** A hit as the context module takes it: an instance is set only when it hit placed geometry. */
function viewerPick(hit: FacePickJs | undefined): ViewerPick | null {
  if (hit === undefined) return null
  const instance = hit.instance()
  return instance === undefined ? { object: hit.object() } : { object: hit.object(), instance }
}

function loadParts(): Parts {
  const scene = loadScene()
  const top = scene.top_level_nodes()
  expect(top.map((n) => n.kind)).toEqual(['object', 'object', 'object', 'object', 'group', 'instance'])
  const [board, cube, tagged, eyed] = top.slice(0, 4).map((n) => n.id)
  const drawer = top[4].id
  const cabinet = top[5].id

  const cabinetDef = scene.instance_def(cabinet)
  if (cabinetDef === undefined) throw new Error('the cabinet instance has no definition')
  const direct = Array.from(scene.component_member_objects(cabinetDef))
  const back = direct.find((o) => scene.object_name(o) === 'Cabinet Back')
  const shelf = direct.find((o) => o !== back)
  if (back === undefined || shelf === undefined) throw new Error('the cabinet definition lacks its two parts')

  const members = scene.group_members(drawer).map((n) => n.id)
  const front = members.find((o) => scene.object_name(o) === 'Drawer Front')
  const side = members.find((o) => scene.object_name(o) === 'Drawer Side')
  if (front === undefined || side === undefined) throw new Error('the drawer lacks its two parts')

  // The peg is a sub-component's member: it is reached through the cabinet's pick, not its direct members.
  const pegHit = pickDown(scene, AT.peg)
  if (pegHit === undefined) throw new Error('no pick on the peg')
  const peg = pegHit.object()

  return { scene, board, cube, tagged, eyed, drawer, front, side, cabinet, cabinetDef, back, shelf, peg }
}

/** A `NodeRef` for a top-level or group node. */
const node = (kind: NodeRef['kind'], id: bigint): NodeRef => ({ kind, id })

/** Sorted copy, for comparing id sets. */
function sortedIds(ids: Iterable<bigint>): bigint[] {
  return Array.from(ids).sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
}

/** The state after double-clicking a pick, from the given state. */
function enter(parts: Parts, state: ViewerContextState, at: readonly number[]): ViewerContextState {
  return doubleClickPick(parts.scene, state, viewerPick(pickDown(parts.scene, at)))
}

/** The state after a single click at a point, from the given state. */
function click(parts: Parts, state: ViewerContextState, at: readonly number[]): ViewerContextState {
  return clickPick(parts.scene, state, viewerPick(pickDown(parts.scene, at)))
}

// ------------------------------------------------------------ the fixture

describe('the fixture the context specs read', () => {
  it('loads and reports the top-level order the specs rely on', () => {
    const parts = loadParts()
    expect(parts.scene.object_name(parts.board)).toBe('Shelf Board')
    expect(parts.scene.object_name(parts.cube)).toBeUndefined()
    expect(parts.scene.group_name(parts.drawer)).toBe('Drawer')
    expect(parts.scene.instance_name(parts.cabinet)).toBe('Left Cabinet')
    expect(parts.scene.component_name(parts.cabinetDef)).toBe('Cabinet')
  })

  it('picks the parts the rays are aimed at, with the cabinet members reached through the instance', () => {
    const { scene, board, cube, tagged, eyed, front, side, cabinet, back, shelf, peg } = loadParts()
    const at = (p: readonly number[]) => pickDown(scene, p)
    expect(at(AT.board)?.object()).toBe(board)
    expect(at(AT.cubeTop)?.object()).toBe(cube)
    expect(at(AT.taggedPlate)?.object()).toBe(tagged)
    expect(at(AT.eyedPlate)?.object()).toBe(eyed)
    expect(at(AT.front)?.object()).toBe(front)
    expect(at(AT.side)?.object()).toBe(side)
    for (const [hit, member] of [
      [at(AT.back), back],
      [at(AT.shelf), shelf],
      [at(AT.peg), peg],
      [at(AT.pegSecond), peg],
    ] as const) {
      expect(hit?.object()).toBe(member)
      expect(hit?.instance()).toBe(cabinet)
    }
    expect(at(AT.empty)).toBeUndefined()
  })
})

// --------------------------------------------------------- initial state

describe('initialContextState', () => {
  it('starts at the top level with nothing selected', () => {
    expect(initialContextState()).toEqual({ context: [], selection: null })
  })
})

// ------------------------------------------------------ click, top level

describe('clickPick at the top level (D23)', () => {
  it('selects the top-level object that was hit', () => {
    const parts = loadParts()
    const state = click(parts, initialContextState(), AT.board)
    expect(state).toEqual({ context: [], selection: { kind: 'node', node: node('object', parts.board) } })
  })

  it('selects the whole group for a hit on one of its parts', () => {
    const parts = loadParts()
    const state = click(parts, initialContextState(), AT.front)
    expect(state).toEqual({ context: [], selection: { kind: 'node', node: node('group', parts.drawer) } })
  })

  it('selects the whole instance for a hit on one of its parts', () => {
    const parts = loadParts()
    const state = click(parts, initialContextState(), AT.back)
    expect(state).toEqual({ context: [], selection: { kind: 'node', node: node('instance', parts.cabinet) } })
  })

  it('clears the selection on a click on nothing and keeps the context', () => {
    const parts = loadParts()
    const selected = click(parts, initialContextState(), AT.board)
    expect(click(parts, selected, AT.empty)).toEqual({ context: [], selection: null })
  })

  it('lets a click on the cube select the cube, not the plate in front of it, once the plate is hidden', () => {
    const parts = loadParts()
    // Before hiding, the tag-hidden plate covers the cube from the home view.
    expect(viewerPick(pickFromHome(parts.scene, CUBE_TOP_UNDER_TAGGED_PLATE))?.object).toBe(parts.tagged)
    const hidden = computeHidden(parts.scene)
    parts.scene.set_hidden(hidden.objectIds, hidden.instanceIds)
    const hit = viewerPick(pickFromHome(parts.scene, CUBE_TOP_UNDER_TAGGED_PLATE))
    const state = clickPick(parts.scene, initialContextState(), hit)
    expect(state.selection).toEqual({ kind: 'node', node: node('object', parts.cube) })
  })
})

// ------------------------------------------------------ click, in a group

describe('clickPick inside an entered group (D23)', () => {
  it('selects the group child that was hit, not the group', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.front)
    expect(inside.context).toEqual([node('group', parts.drawer)])
    const state = click(parts, inside, AT.side)
    expect(state.selection).toEqual({ kind: 'node', node: node('object', parts.side) })
    expect(state.context).toEqual([node('group', parts.drawer)])
  })

  it('clears the selection on a click outside the group, and keeps the group', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.front)
    const state = click(parts, inside, AT.board)
    expect(state).toEqual({ context: [node('group', parts.drawer)], selection: null })
  })

  it('clears the selection on a click on nothing inside the group', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.front)
    expect(click(parts, inside, AT.empty)).toEqual({ context: [node('group', parts.drawer)], selection: null })
  })
})

// --------------------------------------------------- click, in an instance

describe('clickPick inside an entered component instance (D23)', () => {
  it('selects the leaf member that was hit, with the entered instance', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    expect(inside.context).toEqual([node('instance', parts.cabinet)])
    const state = click(parts, inside, AT.back)
    expect(state.selection).toEqual({ kind: 'member', instance: parts.cabinet, object: parts.back })
  })

  it('selects a different member when a different one is hit', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    const state = click(parts, inside, AT.shelf)
    expect(state.selection).toEqual({ kind: 'member', instance: parts.cabinet, object: parts.shelf })
  })

  it('selects the deeply nested peg leaf, a member of the sub-component', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    const state = click(parts, inside, AT.peg)
    expect(state.selection).toEqual({ kind: 'member', instance: parts.cabinet, object: parts.peg })
    // The peg is not a direct member of the definition.
    expect(Array.from(parts.scene.component_member_objects(parts.cabinetDef))).not.toContain(parts.peg)
  })

  it('selects one peg leaf for both placements of the twice-used sub-component', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    const first = click(parts, inside, AT.peg).selection
    const second = click(parts, inside, AT.pegSecond).selection
    expect(second).toEqual(first)
    expect(second).toEqual({ kind: 'member', instance: parts.cabinet, object: parts.peg })
  })

  it('clears the selection on a click outside the instance, and keeps the instance entered', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    const selected = click(parts, inside, AT.shelf)
    expect(click(parts, selected, AT.cubeTop)).toEqual({ context: [node('instance', parts.cabinet)], selection: null })
  })

  it('clears the selection on a click on nothing inside the instance', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    expect(click(parts, inside, AT.empty)).toEqual({ context: [node('instance', parts.cabinet)], selection: null })
  })
})

// --------------------------------------------------------- double-click (D24)

describe('doubleClickPick enters and leaves (D24)', () => {
  it('enters a group when a child is double-clicked, and clears the selection', () => {
    const parts = loadParts()
    const selected = click(parts, initialContextState(), AT.front)
    expect(selected.selection).not.toBeNull()
    const state = enter(parts, selected, AT.front)
    expect(state).toEqual({ context: [node('group', parts.drawer)], selection: null })
  })

  it('enters a world component instance when one of its parts is double-clicked', () => {
    const parts = loadParts()
    const state = enter(parts, initialContextState(), AT.back)
    expect(state).toEqual({ context: [node('instance', parts.cabinet)], selection: null })
  })

  it('does nothing on a plain top-level object, so the state is unchanged', () => {
    const parts = loadParts()
    const selected = click(parts, initialContextState(), AT.board)
    expect(enter(parts, selected, AT.board)).toEqual(selected)
  })

  it('does nothing on empty space at the top level', () => {
    const parts = loadParts()
    const state = initialContextState()
    expect(doubleClickPick(parts.scene, state, null)).toEqual(state)
  })

  it('does nothing on a plain part inside a group: a group child cannot be entered', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.front)
    expect(enter(parts, inside, AT.side)).toEqual(inside)
  })

  it('leaves one level on a double-click on empty space inside a group', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.front)
    expect(doubleClickPick(parts.scene, inside, null)).toEqual({ context: [], selection: null })
  })

  it('leaves one level on a double-click on empty space inside an instance', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    expect(doubleClickPick(parts.scene, inside, null)).toEqual({ context: [], selection: null })
  })
})

// ------------------------------------------- nothing inside an instance enters

describe('inside an entered instance (D24, standing decision)', () => {
  it('a double-click on a member does nothing', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    expect(enter(parts, inside, AT.back)).toEqual(inside)
  })

  it('a double-click on the nested peg does nothing, so the sub-component cannot be entered', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    expect(enter(parts, inside, AT.peg)).toEqual(inside)
  })

  it('a double-click on a member keeps the selection it had', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    const selected = click(parts, inside, AT.shelf)
    expect(enter(parts, selected, AT.shelf)).toEqual(selected)
  })
})

// ------------------------------------------------------ leaveLevel (Escape)

describe('leaveLevel (D24, Escape)', () => {
  it('is a no-op at the top level', () => {
    const parts = loadParts()
    const selected = click(parts, initialContextState(), AT.board)
    expect(leaveLevel(parts.scene, selected)).toEqual(selected)
    expect(leaveLevel(parts.scene, initialContextState())).toEqual(initialContextState())
  })

  it('leaves a group and clears the selection', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.front)
    const selected = click(parts, inside, AT.side)
    expect(leaveLevel(parts.scene, selected)).toEqual({ context: [], selection: null })
  })

  it('leaves an instance and clears the member selection', () => {
    const parts = loadParts()
    const inside = enter(parts, initialContextState(), AT.back)
    const selected = click(parts, inside, AT.shelf)
    expect(selected.selection).toEqual({ kind: 'member', instance: parts.cabinet, object: parts.shelf })
    expect(leaveLevel(parts.scene, selected)).toEqual({ context: [], selection: null })
  })
})

// ---------------------------------------------------------- scope sets (D24)

describe('contextScope (D24 lit and scope sets)', () => {
  it('is null at the top level', () => {
    const parts = loadParts()
    expect(contextScope(parts.scene, [])).toBeNull()
  })

  it('for a group: the leaf objects of the group, and no instances', () => {
    const parts = loadParts()
    const scope = contextScope(parts.scene, [node('group', parts.drawer)])
    expect(scope).not.toBeNull()
    expect(sortedIds(scope!.objects)).toEqual(sortedIds([parts.front, parts.side]))
    expect(scope!.instances).toEqual([])
  })

  it('for an instance: its definition\'s direct members, and the instance itself', () => {
    const parts = loadParts()
    const scope = contextScope(parts.scene, [node('instance', parts.cabinet)])
    expect(scope).not.toBeNull()
    expect(sortedIds(scope!.objects)).toEqual(sortedIds([parts.back, parts.shelf]))
    expect(scope!.instances).toEqual([parts.cabinet])
  })
})

// ------------------------------------------------- hidden sets (D21, step 1)

describe('computeHidden (D21, step 1)', () => {
  it('returns the tag-hidden plate and the user-hidden plate as leaf objects, and no instances', () => {
    const parts = loadParts()
    const hidden = computeHidden(parts.scene)
    expect(sortedIds(hidden.objectIds)).toEqual(sortedIds([parts.tagged, parts.eyed]))
    expect(hidden.instanceIds).toEqual([])
  })

  it('does not hide the board, the cube, or the drawer parts', () => {
    const parts = loadParts()
    const ids = computeHidden(parts.scene).objectIds
    for (const visible of [parts.board, parts.cube, parts.front, parts.side, parts.back, parts.shelf]) {
      expect(ids).not.toContain(visible)
    }
  })
})

describe('after set_hidden the hidden parts are not picked (D21)', () => {
  it('a straight-down ray through the tag-hidden plate passes it, and misses', () => {
    const parts = loadParts()
    expect(pickDown(parts.scene, AT.taggedPlate)?.object()).toBe(parts.tagged)
    const hidden = computeHidden(parts.scene)
    parts.scene.set_hidden(hidden.objectIds, hidden.instanceIds)
    expect(pickDown(parts.scene, AT.taggedPlate)).toBeUndefined()
  })

  it('a straight-down ray through the user-hidden plate passes it, and misses', () => {
    const parts = loadParts()
    expect(pickDown(parts.scene, AT.eyedPlate)?.object()).toBe(parts.eyed)
    const hidden = computeHidden(parts.scene)
    parts.scene.set_hidden(hidden.objectIds, hidden.instanceIds)
    expect(pickDown(parts.scene, AT.eyedPlate)).toBeUndefined()
  })

  it('a ray from the home direction reaches the board under the user-hidden plate once it is hidden', () => {
    const parts = loadParts()
    expect(pickFromHome(parts.scene, BOARD_UNDER_EYED_PLATE)?.object()).toBe(parts.eyed)
    const hidden = computeHidden(parts.scene)
    parts.scene.set_hidden(hidden.objectIds, hidden.instanceIds)
    expect(pickFromHome(parts.scene, BOARD_UNDER_EYED_PLATE)?.object()).toBe(parts.board)
  })

  it('a click on a part the hidden plate covered selects that part, not the hidden plate', () => {
    const parts = loadParts()
    const hidden = computeHidden(parts.scene)
    parts.scene.set_hidden(hidden.objectIds, hidden.instanceIds)
    const state = clickPick(parts.scene, initialContextState(), viewerPick(pickFromHome(parts.scene, BOARD_UNDER_EYED_PLATE)))
    expect(state.selection).toEqual({ kind: 'node', node: node('object', parts.board) })
  })
})
