/**
 * A linked paste finds how its source moved since Copy by pairing the
 * source's parts then and now. Erasing a line drawn on a face renumbers the
 * faces; on a symmetric solid a pairing by number then reads as a mirror or a
 * turn that never happened. Every case here is a cube, so nothing but the
 * parts' identity can tell the right move from a wrong one.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { canLinkNow, pasteLinkedCopies, recordLinkNodes } from './linkedPaste'
import type { LinkSource } from './modelClipboard'

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

type V3 = [number, number, number]
type Nodes = LinkSource['nodes']
const KIND = { object: 0, group: 1, instance: 2 } as const
const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]

/** A 1 m cube from (x, y, 0). */
function cube(scene: Scene, x = 0, y = 0): bigint {
  const s = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(s, a[0], a[1], 0, b[0], b[1], 0).free()
  }
  return scene.extrude_region(s, Array.from(scene.sketch_regions(s))[0], 1)
}

const SIDES: V3[] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]
const CENTER: V3 = [0.5, 0.5, 0.5]

/** The named sides of the unit cube as an open sheet, read from an STL. */
function sheet(scene: Scene, sides: V3[]): bigint {
  const facets = sides.flatMap((n) => {
    const k = n.findIndex((v) => v !== 0)
    const at = (u: number, v: number) => {
      const p = [0, 0, 0]
      p[k] = n[k] > 0 ? 1 : 0
      p[(k + 1) % 3] = u
      p[(k + 2) % 3] = v
      return p
    }
    const ring = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)]
    if (n[k] < 0) ring.reverse()
    return [[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]]
  })
  const text = facets.map((f) => `facet normal 0 0 0\nouter loop\n${f.map((p) => `vertex ${p.join(' ')}`).join('\n')}\nendloop\nendfacet`)
  scene.import_stl(new TextEncoder().encode(`solid s\n${text.join('\n')}\nendsolid s\n`), 1)
  return Array.from(scene.object_ids())[0]
}

/** The face of the solid around `center` that looks along `n`. */
function faceToward(scene: Scene, n: V3, center: V3): { object: bigint; face: bigint } {
  const o = center.map((c, i) => c + 0.6 * n[i] + (n[i] === 0 ? 0.21 : 0))
  const hit = scene.pick_face_geometry(o[0], o[1], o[2], -n[0], -n[1], -n[2])!
  const out = { object: hit.object(), face: hit.face() }
  hit.free()
  return out
}

/** Draw a line across the middle of a face, running along axis `along`. */
function drawLine(scene: Scene, n: V3, along: number, center = CENTER) {
  const { object, face } = faceToward(scene, n, center)
  const end = (sign: number) => center.map((c, i) => c + 0.5 * n[i] + (i === along ? 0.5 * sign : 0))
  const [a, b] = [end(-1), end(1)]
  const draft = scene.draft_begin_face(object, face, 'Line')
  scene.draft_add_segment(draft, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  scene.draft_end(draft)
}

/** Erase every line drawn on that face. */
function eraseLines(scene: Scene, n: V3, center = CENTER) {
  const { object, face } = faceToward(scene, n, center)
  const p = center.map((c, i) => c + 0.5 * n[i])
  const { units } = JSON.parse(scene.plane_units_json(JSON.stringify({ plane: [...p, ...n] }))) as {
    units: { edges: { key: string }[] }[]
  }
  const keys = units.flatMap((u) => u.edges.map((e) => BigInt(`0x${e.key}`)))
  expect(keys.length).toBeGreaterThan(0)
  const draft = scene.draft_begin_face(object, face, 'Erase')
  scene.draft_remove_edges(draft, BigUint64Array.from(keys))
  scene.draft_end(draft)
}

/** Draw a line across a face, then erase it: the shape is the same again. */
function splitAndHeal(scene: Scene, n: V3, along = n.findIndex((v) => v === 0), center = CENTER) {
  drawLine(scene, n, along, center)
  eraseLines(scene, n, center)
}

/** Copy, change, and paste in place: the pasted placement's pose (rounded),
 *  or null when the paste would not be linked. */
function pasteAfter(scene: Scene, nodes: Nodes, change: () => void): number[] | null {
  const wasm = scene as unknown as WasmScene
  const kinds = Uint8Array.from(nodes.map((n) => KIND[n.kind]))
  const at = Array.from(scene.extract_item_placement(kinds, BigUint64Array.from(nodes.map((n) => n.id)))!)
  const recorded = recordLinkNodes(wasm, nodes)
  change()
  if (!canLinkNow(wasm, recorded)) return null
  const [copy] = pasteLinkedCopies(wasm, recorded, at, at).result.rootIds
  return Array.from(scene.instance_pose(copy)!, (v) => Math.round(v * 1e4) / 1e4 + 0)
}

/** Moves with the move that undoes each. */
const MOVES: [string, number[], number[]][] = [
  ['left in place', IDENTITY, IDENTITY],
  ['turned a quarter turn', [0, -1, 0, 1, 1, 0, 0, 0, 0, 0, 1, 0], [0, 1, 0, 0, -1, 0, 0, 1, 0, 0, 1, 0]],
  ['mirrored', [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0], [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0]],
  ['tipped and moved', [0, 0, 1, 3, 0, 1, 0, 0, -1, 0, 0, 1], [0, 0, -1, 1, 0, 1, 0, 0, 1, 0, 0, -3]],
]

describe('a face of a cube split and healed after Copy', () => {
  const cases = SIDES.flatMap((n) => MOVES.map(([name, move, back]) => ({ side: n.join(), n, name, move, back })))

  it.each(cases)('face $side, then $name: pastes as copied', ({ n, move, back }) => {
    for (const along of [0, 1, 2].filter((k) => n[k] === 0)) {
      const scene = new Scene()
      const object = cube(scene)
      const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
        splitAndHeal(scene, n, along)
        scene.transform_object(object, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  it('every face in turn, both ways across: at least never a move that did not happen', () => {
    const scene = new Scene()
    const object = cube(scene)
    const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
      for (const n of SIDES) for (const along of [0, 1, 2].filter((k) => n[k] === 0)) splitAndHeal(scene, n, along)
    })
    // Every edge has been cut and joined again, so little of the copied
    // identity is left: linked in place, or not at all.
    expect([null, IDENTITY]).toContainEqual(pose)
  })

  it.each([1, 2, 3, 4])('undone and redone %d steps: pastes as copied', (steps) => {
    const scene = new Scene()
    const object = cube(scene)
    const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
      splitAndHeal(scene, [1, 0, 0])
      splitAndHeal(scene, [0, 0, -1])
      for (let i = 0; i < steps; i++) scene.scene_undo()
      for (let i = 0; i < steps; i++) scene.scene_redo()
    })
    expect(pose).toEqual(IDENTITY)
  })

  it('a line that was there at Copy, erased and undone: pastes as copied', () => {
    for (const n of SIDES) {
      const scene = new Scene()
      const object = cube(scene)
      drawLine(scene, n, n.findIndex((v) => v === 0))
      const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
        eraseLines(scene, n)
        scene.scene_undo()
        scene.transform_object(object, Float64Array.from(MOVES[1][1]))
      })
      expect(pose).toEqual(MOVES[1][2])
    }
  })

  it('a line left drawn, or a line erased, does not paste linked', () => {
    const scene = new Scene()
    const object = cube(scene)
    expect(pasteAfter(scene, [{ kind: 'object', id: object }], () => drawLine(scene, [1, 0, 0], 1))).toBeNull()
    expect(pasteAfter(scene, [{ kind: 'object', id: object }], () => eraseLines(scene, [1, 0, 0]))).toBeNull()
  })

  it('painted, creased and pushed out and back as well: pastes as copied', () => {
    const scene = new Scene()
    const object = cube(scene)
    const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
      splitAndHeal(scene, [1, 0, 0])
      const { face } = faceToward(scene, [0, 0, 1], CENTER)
      scene.paint_face(object, face, scene.add_material('red', 255, 0, 0, 255))
      scene.set_crease(object, scene.object_sharp_edges(object).slice(0, 2), true).free()
      scene.push_pull(object, face, 1).free()
      scene.push_pull(object, face, -1).free()
      scene.transform_object(object, Float64Array.from(MOVES[2][1]))
    })
    expect(pose).toEqual(MOVES[2][2])
  })

  it('stretched along its side after the heal: keeps the stretch at the copied turn', () => {
    const scene = new Scene()
    const object = cube(scene)
    const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
      splitAndHeal(scene, [1, 0, 0])
      scene.push_pull(object, faceToward(scene, [0, 0, 1], CENTER).face, 1).free()
      scene.transform_object(object, Float64Array.from(MOVES[1][1]))
    })
    expect(pose).toEqual(MOVES[1][2])
  })
})

describe('the same hazard on other kinds of cube', () => {
  const OBJECT_MOVES = MOVES.slice(0, 3)

  it.each(OBJECT_MOVES)('a Smooth cube, %s', (_name, move, back) => {
    for (const n of SIDES) {
      const scene = new Scene()
      const object = cube(scene)
      scene.set_smooth_level(object, 1).free()
      const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
        scene.set_smooth_level(object, 0).free()
        splitAndHeal(scene, n)
        scene.set_smooth_level(object, 1).free()
        scene.transform_object(object, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  it.each(OBJECT_MOVES)('a cube with every edge softened, %s', (_name, move, back) => {
    for (const n of SIDES) {
      const scene = new Scene()
      const object = cube(scene)
      expect(scene.soften_by_angle(object, 1.6)).toBe(12)
      const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
        splitAndHeal(scene, n)
        scene.transform_object(object, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  it.each(OBJECT_MOVES)('one cube of a group, %s', (_name, move, back) => {
    for (const n of SIDES) {
      const scene = new Scene()
      const group = scene.group_nodes(Uint8Array.of(0, 0), BigUint64Array.of(cube(scene), cube(scene, 3)))
      const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () => {
        scene.open_group_session(group)
        splitAndHeal(scene, n)
        scene.close_group_session()
        scene.transform_group(group, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  it.each(OBJECT_MOVES)('a component alone in a group, %s', (_name, move, back) => {
    const scene = new Scene()
    const instance = scene.make_component(Uint8Array.of(0), BigUint64Array.of(cube(scene)))
    const group = scene.group_nodes(Uint8Array.of(2), BigUint64Array.of(instance))
    const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () =>
      scene.transform_group(group, Float64Array.from(move)))
    expect(pose).toEqual(back)
  })

  it.each(OBJECT_MOVES)('a cube with its top removed, %s', (_name, move, back) => {
    for (const n of SIDES.slice(0, 4)) {
      const scene = new Scene()
      const object = sheet(scene, SIDES.filter((side) => side[2] !== 1))
      const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
        splitAndHeal(scene, n)
        scene.transform_object(object, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  const FLAT_MOVES: typeof MOVES = [
    ...MOVES,
    ['flipped upside down in place', [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, 2], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, 2]],
    ['turned over', [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, -1, 2], [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, -1, 2]],
  ]

  it.each(FLAT_MOVES)('a single square face, %s', (_name, move, back) => {
    const scene = new Scene()
    const object = sheet(scene, [[0, 0, 1]])
    const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () =>
      scene.transform_object(object, Float64Array.from(move)))
    expect(pose).toEqual(back)
  })

  it.each(MOVES)('a single square face split and healed, %s: as copied, or not linked', (_name, move, back) => {
    // Two edges of four are left to tell by, on one line: not always enough.
    for (const along of [0, 1]) {
      const scene = new Scene()
      const object = sheet(scene, [[0, 0, 1]])
      const pose = pasteAfter(scene, [{ kind: 'object', id: object }], () => {
        splitAndHeal(scene, [0, 0, 1], along)
        scene.transform_object(object, Float64Array.from(move))
      })
      expect([null, back]).toContainEqual(pose)
    }
  })
})

describe('a component inside a copied group, its content edited after Copy', () => {
  /** A cube component placed at the origin and, outside the group, 5 m along x. */
  function component(scene: Scene): { inside: bigint; outside: bigint } {
    const inside = scene.make_component(Uint8Array.of(0), BigUint64Array.of(cube(scene)))
    const outside = scene.place_instance(scene.instance_def(inside)!, Float64Array.of(1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0))
    return { inside, outside }
  }
  /** Open `instance` and change what is in it, seen around x = 5. */
  function edit(scene: Scene, instance: bigint, change: (center: V3) => void) {
    scene.open_explode_session(instance)
    change([5.5, 0.5, 0.5])
    scene.close_explode_session()
  }
  const pushTop = (scene: Scene) => (center: V3) => {
    const { object, face } = faceToward(scene, [0, 0, 1], center)
    scene.push_pull(object, face, 1).free()
  }

  it.each(MOVES)('pushed taller, %s: linked at the copied pose, and the copy is taller too', (_name, move, back) => {
    const scene = new Scene()
    const { inside, outside } = component(scene)
    const group = scene.group_nodes(Uint8Array.of(2), BigUint64Array.of(inside))
    const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () => {
      edit(scene, outside, pushTop(scene))
      scene.transform_group(group, Float64Array.from(move))
    })
    expect(pose).toEqual(back)
    const member = scene.instance_expanded_members(outside)[0]
    expect(scene.object_bounds(member)[5]).toBeCloseTo(2)
  })

  it.each(MOVES)('a face split and healed inside it, %s', (_name, move, back) => {
    for (const n of SIDES) {
      const scene = new Scene()
      const { inside, outside } = component(scene)
      const group = scene.group_nodes(Uint8Array.of(2), BigUint64Array.of(inside))
      const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () => {
        edit(scene, outside, (center) => splitAndHeal(scene, n, undefined, center))
        scene.transform_group(group, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  it.each(MOVES)('two components, or a component and a solid, %s', (_name, move, back) => {
    for (const plain of [false, true]) {
      const scene = new Scene()
      const { inside, outside } = component(scene)
      const other = cube(scene, 0, 3)
      const second = plain ? other : scene.make_component(Uint8Array.of(0), BigUint64Array.of(other))
      const group = scene.group_nodes(Uint8Array.of(2, plain ? 0 : 2), BigUint64Array.of(inside, second))
      const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () => {
        edit(scene, outside, pushTop(scene))
        scene.transform_group(group, Float64Array.from(move))
      })
      expect(pose).toEqual(back)
    }
  })

  it('two placements of one component changing places, or one moved: not linked', () => {
    for (const both of [false, true]) {
      const scene = new Scene()
      const { inside, outside } = component(scene)
      const group = scene.group_nodes(Uint8Array.of(2, 2), BigUint64Array.of(inside, outside))
      const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () => {
        scene.open_group_session(group)
        scene.transform_instance(inside, Float64Array.of(1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0))
        if (both) scene.transform_instance(outside, Float64Array.of(1, 0, 0, -5, 0, 1, 0, 0, 0, 0, 1, 0))
        scene.close_group_session()
      })
      expect(pose).toBeNull()
    }
  })

  it.each([...MOVES, ['turned over', [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, -1, 2], [-1, 0, 0, 1, 0, 1, 0, 0, 0, 0, -1, 2]]] as typeof MOVES)(
    'a flat component, %s: right side out',
    (_name, move, back) => {
      const scene = new Scene()
      const instance = scene.make_component(Uint8Array.of(0), BigUint64Array.of(sheet(scene, [[0, 0, 1]])))
      const group = scene.group_nodes(Uint8Array.of(2), BigUint64Array.of(instance))
      const pose = pasteAfter(scene, [{ kind: 'group', id: group }], () =>
        scene.transform_group(group, Float64Array.from(move)))
      expect(pose).toEqual(back)
    },
  )
})
