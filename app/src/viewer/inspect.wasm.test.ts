/**
 * The viewer's part card (D25) and load-error kinds (D27) against the REAL
 * viewer wasm, on `app/e2e/fixtures/viewer-parts.hew`.
 *
 * Sizes are the true, scaled sizes in metres, largest first, to 1e-6. The
 * cabinet's expected sizes are worked from the fixture's definition and pose
 * (scale 2, 1.5, 1.25), not read back from the kernel.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg-viewer/wasm_viewer.js'
import type { NodeRef } from '../panels/nodeModel'
import type { EntityKind } from '../panels/treeModel'
import { formatVersionOf, raiseFormatVersion } from '../../e2e/helpers/raiseFormatVersion'
import { loadErrorKind, partCard } from './inspect'
import type { ViewerSelection } from './context'

const dir = fileURLToPath(new URL('.', import.meta.url))
let fixture: Uint8Array

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(dir, '../wasm/pkg-viewer/wasm_viewer_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  fixture = new Uint8Array(await readFile(resolve(dir, '../../e2e/fixtures/viewer-parts.hew')))
})

const TOL = 1e-6

/** Asserts two sizes match, component by component, to 1e-6. */
function expectSize(actual: readonly number[] | null | undefined, want: readonly number[]): void {
  expect(actual).not.toBeNull()
  expect(actual).toHaveLength(3)
  for (let k = 0; k < 3; k++) {
    expect(Math.abs(actual![k] - want[k])).toBeLessThan(TOL)
  }
}

/** The fixture's handles, read from the loaded scene. */
function load() {
  const scene = new Scene()
  scene.load(fixture)
  const top = scene.top_level_nodes()
  expect(top.map((n) => n.kind)).toEqual(['object', 'object', 'object', 'object', 'group', 'instance'])
  const [board, cube, tagged, eyed] = top.slice(0, 4).map((n) => n.id)
  const drawer = top[4].id
  const cabinet = top[5].id
  const members = scene.group_members(drawer).map((n) => n.id)
  const front = members.find((o) => scene.object_name(o) === 'Drawer Front')!
  const side = members.find((o) => scene.object_name(o) === 'Drawer Side')!
  const def = scene.instance_def(cabinet)!
  const direct = Array.from(scene.component_member_objects(def))
  const back = direct.find((o) => scene.object_name(o) === 'Cabinet Back')!
  const shelf = direct.find((o) => o !== back)!
  // The peg is found through the cabinet's pick: it is a sub-component's member.
  const peg = scene.pick_face(-1.288681, -0.108987, 5, 0, 0, -1)!.object()
  return { scene, board, cube, tagged, eyed, drawer, front, side, cabinet, back, shelf, peg }
}

/** The fallback a real tree would give: "Object N" by 0-based position, "Object" when unknown. */
function fallbackSpy() {
  return vi.fn((_kind: EntityKind, index: number | null) => (index === null ? 'Object' : `Object ${index + 1}`))
}

const node = (kind: NodeRef['kind'], id: bigint): ViewerSelection => ({ kind: 'node', node: { kind, id } })
const member = (instance: bigint, object: bigint): ViewerSelection => ({ kind: 'member', instance, object })

// ----------------------------------------------------------- the card (D25)

describe('partCard, names and sizes (D25)', () => {
  it('is absent with no selection, and asks for no fallback name', () => {
    const { scene } = load()
    const fallback = fallbackSpy()
    expect(partCard(scene, null, fallback)).toBeNull()
    expect(fallback).not.toHaveBeenCalled()
  })

  it('names a named top-level object by its own name, with its three sizes largest first', () => {
    const { scene, board } = load()
    const fallback = fallbackSpy()
    const card = partCard(scene, node('object', board), fallback)
    expect(card).not.toBeNull()
    expect(card!.name).toBe('Shelf Board')
    expectSize(card!.size, [0.6, 0.15, 0.02])
    expect(fallback).not.toHaveBeenCalled()
  })

  it('names an unnamed top-level object "Object 2" from its sibling position, not from the kernel', () => {
    const { scene, cube } = load()
    const fallback = fallbackSpy()
    const card = partCard(scene, node('object', cube), fallback)
    expect(card!.name).toBe('Object 2')
    expect(fallback).toHaveBeenCalledWith('object', 1)
    expectSize(card!.size, [0.2, 0.2, 0.2])
  })

  it('names a tag-hidden plate and a user-hidden plate by their own names and sizes', () => {
    const { scene, tagged, eyed } = load()
    const fallback = fallbackSpy()
    const plate = partCard(scene, node('object', tagged), fallback)
    expect(plate!.name).toBe('Tag Hidden Plate')
    expectSize(plate!.size, [0.18, 0.18, 0.01])
    const other = partCard(scene, node('object', eyed), fallback)
    expect(other!.name).toBe('Eye Hidden Plate')
    expectSize(other!.size, [0.1, 0.1, 0.01])
    expect(fallback).not.toHaveBeenCalled()
  })

  it('names a top-level group by its name, with the group\'s overall size largest first', () => {
    const { scene, drawer } = load()
    const card = partCard(scene, node('group', drawer), fallbackSpy())
    expect(card!.name).toBe('Drawer')
    // The group spans 0.40 x 0.36 x 0.12 (x, y, z); sorted largest first.
    expectSize(card!.size, [0.4, 0.36, 0.12])
  })

  it('names a group child by its own name and size, as selected inside the entered group', () => {
    const { scene, front, side } = load()
    const fallback = fallbackSpy()
    const frontCard = partCard(scene, node('object', front), fallback)
    expect(frontCard!.name).toBe('Drawer Front')
    expectSize(frontCard!.size, [0.4, 0.12, 0.018])
    const sideCard = partCard(scene, node('object', side), fallback)
    expect(sideCard!.name).toBe('Drawer Side')
    expectSize(sideCard!.size, [0.3, 0.1, 0.012])
    expect(fallback).not.toHaveBeenCalled()
  })

  it('names a component instance "own (definition)" with its overall size largest first', () => {
    const { scene, cabinet } = load()
    const card = partCard(scene, node('instance', cabinet), fallbackSpy())
    expect(card!.name).toBe('Left Cabinet (Cabinet)')
    // Worked from the definition: 0.40 wide x 2 gives 0.8; 0.24 deep x 1.5
    // gives 0.36; 0.30 tall x 1.25 gives 0.375. Largest first: 0.8, 0.375, 0.36.
    expectSize(card!.size, [0.8, 0.375, 0.36])
  })

  it('names a named part inside an entered instance by its own name, with its true scaled size', () => {
    const { scene, cabinet, back } = load()
    const card = partCard(scene, member(cabinet, back), fallbackSpy())
    expect(card!.name).toBe('Cabinet Back')
    // 0.40 x 2 gives 0.8; 0.02 x 1.5 gives 0.03; 0.30 x 1.25 gives 0.375.
    expectSize(card!.size, [0.8, 0.375, 0.03])
  })

  it('reads an unnamed part inside an entered instance as "Object", with no number', () => {
    const { scene, cabinet, shelf } = load()
    const fallback = fallbackSpy()
    const card = partCard(scene, member(cabinet, shelf), fallback)
    expect(card!.name).toBe('Object')
    expect(fallback).toHaveBeenCalledWith('object', null)
    expect(fallback).not.toHaveBeenCalledWith('object', expect.any(Number))
    // 0.30 x 2, 0.16 x 1.5, 0.04 x 1.25.
    expectSize(card!.size, [0.6, 0.24, 0.05])
  })

  it('reads a part of the twice-used sub-component as "Object" with its true size', () => {
    const { scene, cabinet, peg } = load()
    const fallback = fallbackSpy()
    const card = partCard(scene, member(cabinet, peg), fallback)
    expect(card!.name).toBe('Object')
    expect(fallback).toHaveBeenCalledWith('object', null)
    // 0.03 x 2, 0.03 x 1.5, 0.08 x 1.25 gives 0.06, 0.045 and 0.1.
    expectSize(card!.size, [0.1, 0.06, 0.045])
  })
})

describe('partCard when the kernel has no placement (D25)', () => {
  it('shows the name alone when a top-level node has no world placement', () => {
    const { scene } = load()
    const fallback = fallbackSpy()
    // An id the document does not hold: part_frame_json answers NotPlaced.
    const card = partCard(scene, node('object', 999999n), fallback)
    expect(card).not.toBeNull()
    expect(card!.size).toBeNull()
    expect(card!.name).toBe('Object')
  })
})

// -------------------------------------------------------- load errors (D27)

/** What `Scene.load` throws for these bytes. Fails the test if it does not throw. */
function thrownBy(bytes: Uint8Array): unknown {
  const scene = new Scene()
  try {
    scene.load(bytes)
  } catch (thrown) {
    return thrown
  }
  throw new Error('Scene.load accepted bytes that were expected to fail')
}

/** The message text of a thrown value, whether it is a string or an Error. */
function messageOf(thrown: unknown): string {
  return thrown instanceof Error ? thrown.message : String(thrown)
}

describe('loadErrorKind (D27)', () => {
  it('leaves the fixture loadable', () => {
    const scene = new Scene()
    expect(() => scene.load(fixture)).not.toThrow()
  })

  it('classes garbage bytes as not-hew', () => {
    const thrown = thrownBy(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]))
    expect(loadErrorKind(thrown)).toBe('not-hew')
  })

  it('classes plain text as not-hew', () => {
    const thrown = thrownBy(new TextEncoder().encode('hello, this is not a hew file at all'))
    expect(loadErrorKind(thrown)).toBe('not-hew')
  })

  it('classes a copy whose format_version is raised by one as newer', () => {
    const raised = raiseFormatVersion(fixture)
    // The precondition: the copy claims exactly one version more than the fixture.
    expect(formatVersionOf(raised)).toBe(formatVersionOf(fixture) + 1)
    const thrown = thrownBy(raised)
    expect(loadErrorKind(thrown)).toBe('newer')
  })

  it('classes a container cut short, half of the fixture, as damaged', () => {
    const thrown = thrownBy(fixture.slice(0, Math.floor(fixture.length / 2)))
    expect(loadErrorKind(thrown)).toBe('damaged')
  })

  it('gives the same kind whether the thrown value is a string or an Error with that message', () => {
    for (const bytes of [
      new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]),
      raiseFormatVersion(fixture),
      fixture.slice(0, Math.floor(fixture.length / 2)),
    ]) {
      const thrown = thrownBy(bytes)
      const text = messageOf(thrown)
      expect(loadErrorKind(text)).toBe(loadErrorKind(thrown))
      expect(loadErrorKind(new Error(text))).toBe(loadErrorKind(thrown))
    }
  })

  it('reads the code before the first colon of the message', () => {
    expect(loadErrorKind('NotAContainer: not a readable .hew container')).toBe('not-hew')
    expect(loadErrorKind(new Error('UnsupportedVersion: manifest format version 34 is not supported'))).toBe('newer')
    expect(loadErrorKind('Incomplete: the .hew container is cut short or damaged')).toBe('damaged')
  })
})
