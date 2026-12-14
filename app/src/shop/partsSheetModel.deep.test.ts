/**
 * Oracle for the Parts sheet on pathological documents: a 100,000-level chain
 * of nested groups with one leaf object at the bottom, one group with 100,000
 * member objects, and a wide-and-deep mix (1,000 chains of 100 levels). The
 * row builder must not recurse once per level, and a group's `hidden` flag
 * must not cost a leaf walk per group (quadratic on a chain).
 *
 * Small-depth characterization: the rows at depth 50 equal an independent
 * recursive reference (parent row, then its members' rows, depth + 1).
 */
import { describe, expect, it } from 'vitest'
import { buildPartsSheetSections, type PartsSheetRow } from './partsSheetModel'
import type { Scene as WasmScene } from '../wasm/loader'

type Ref = { kind: 'object' | 'group'; id: bigint }
const grp = (id: bigint): Ref => ({ kind: 'group', id })
const obj = (id: bigint): Ref => ({ kind: 'object', id })

interface Model {
  members: Map<bigint, Ref[]>
  objectIds: bigint[]
  groupIds: bigint[]
  top: Ref[]
}

function sceneOf(m: Model): WasmScene {
  return {
    object_ids: () => m.objectIds,
    group_ids: () => m.groupIds,
    instance_ids: () => [],
    top_level_nodes: () => m.top,
    group_members: (id: bigint) => m.members.get(id) ?? [],
    object_name: () => undefined,
    group_name: () => undefined,
    instance_name: () => undefined,
    instance_def: () => undefined,
    component_name: () => undefined,
    node_tags: () => [],
    tag_meta_paths: () => [],
    part_frame_json: () => JSON.stringify({ extents: [3, 2, 1] }),
  } as unknown as WasmScene
}

/** Group 0 > group 1 > ... > group depth-1 > object 0 (the only leaf). */
function chain(depth: number): Model {
  const members = new Map<bigint, Ref[]>()
  const groupIds: bigint[] = []
  for (let i = 0; i < depth; i++) {
    groupIds.push(BigInt(i))
    members.set(BigInt(i), [i + 1 < depth ? grp(BigInt(i + 1)) : obj(0n)])
  }
  return { members, objectIds: [0n], groupIds, top: [grp(0n)] }
}

/** One top-level group with `n` member objects. */
function wide(n: number): Model {
  const kids: Ref[] = []
  const objectIds: bigint[] = []
  for (let i = 0; i < n; i++) {
    kids.push(obj(BigInt(i)))
    objectIds.push(BigInt(i))
  }
  return { members: new Map([[0n, kids]]), objectIds, groupIds: [0n], top: [grp(0n)] }
}

/** Top group 0 holds `chains` chains, each `levels` groups deep, one leaf at the bottom. */
function mix(chains: number, levels: number): Model {
  const members = new Map<bigint, Ref[]>()
  const groupIds: bigint[] = [0n]
  const objectIds: bigint[] = []
  const heads: Ref[] = []
  let nextGroup = 1n
  for (let c = 0; c < chains; c++) {
    heads.push(grp(nextGroup))
    for (let l = 0; l < levels; l++) {
      const id = nextGroup++
      groupIds.push(id)
      members.set(id, [l + 1 < levels ? grp(id + 1n) : obj(BigInt(c))])
    }
    objectIds.push(BigInt(c))
  }
  members.set(0n, heads)
  return { members, objectIds, groupIds, top: [grp(0n)] }
}

/** Independent recursive reference (small inputs only). hiddenObjects: ids of hidden leaves. */
function reference(m: Model, hiddenObjects: ReadonlySet<bigint>): { node: Ref; depth: number; hidden: boolean }[] {
  const out: { node: Ref; depth: number; hidden: boolean }[] = []
  const leaves = (r: Ref): bigint[] =>
    r.kind === 'object' ? [r.id] : (m.members.get(r.id) ?? []).flatMap(leaves)
  const walk = (r: Ref, depth: number) => {
    const ls = leaves(r)
    const hidden = r.kind === 'object' ? hiddenObjects.has(r.id) : ls.length > 0 && ls.every((id) => hiddenObjects.has(id))
    out.push({ node: r, depth, hidden })
    if (r.kind === 'group') for (const c of m.members.get(r.id) ?? []) walk(c, depth + 1)
  }
  for (const t of m.top) walk(t, 0)
  return out
}

const NOSET = new Set<string>()
const rowsOf = (m: Model, hidden: ReadonlySet<string> = NOSET): PartsSheetRow[] => {
  const sections = buildPartsSheetSections(sceneOf(m), hidden, NOSET)
  expect(sections).toHaveLength(1)
  return sections[0].rows
}
const shape = (rows: PartsSheetRow[]) => rows.map((r) => ({ node: r.node, depth: r.depth, hidden: r.hidden }))

describe('partsSheetModel on deep and wide trees', () => {
  it('characterization: depth-50 chain, 7x6 mix and wide-20 equal the recursive reference', () => {
    for (const m of [chain(50), mix(7, 6), wide(20)]) {
      expect(shape(rowsOf(m))).toEqual(reference(m, new Set()))
      const hide = new Set([`object:${m.objectIds[m.objectIds.length - 1]}`])
      expect(shape(rowsOf(m, hide))).toEqual(reference(m, new Set([m.objectIds[m.objectIds.length - 1]])))
    }
    const rows = rowsOf(chain(50))
    // Labels as the current recursive build produces them (the per-kind index comes from buildTreeIndexMap).
    expect(rows.map((r) => r.label)).toEqual([...Array.from({ length: 50 }, () => 'Group 1'), 'Object 1'])
    expect(rows[50].extentsM).toEqual([3, 2, 1])
    expect(rowsOf(mix(3, 2)).map((r) => r.label)).toEqual([
      'Group 1', 'Group 1', 'Group 1', 'Object 1', 'Group 2', 'Group 1', 'Object 1', 'Group 3', 'Group 1', 'Object 1',
    ])
    expect(rowsOf(wide(4)).map((r) => r.label)).toEqual(['Group 1', 'Object 1', 'Object 2', 'Object 3', 'Object 4'])
    expect(rows[50].extentsM).toEqual([3, 2, 1])
  })

  it('a 100,000-level chain builds; the leaf appears once at depth 100,000 and every level reads hidden with it', () => {
    const depth = 100_000
    const rows = rowsOf(chain(depth), new Set(['object:0']))
    expect(rows).toHaveLength(depth + 1)
    const leaves = rows.filter((r) => r.node.kind === 'object')
    expect(leaves).toHaveLength(1)
    expect(leaves[0].node.id).toBe(0n)
    expect(leaves[0].depth).toBe(depth)
    for (let i = 0; i < depth; i++) {
      if (rows[i].depth !== i || rows[i].node.id !== BigInt(i) || !rows[i].hidden) throw new Error(`row ${i} wrong`)
    }
    expect(rows[depth].hidden).toBe(true)
  }, 120_000)

  it('one group with 100,000 member objects builds in member order', () => {
    const n = 100_000
    const rows = rowsOf(wide(n))
    expect(rows).toHaveLength(n + 1)
    expect(rows[0].depth).toBe(0)
    for (let i = 0; i < n; i++) {
      if (rows[i + 1].depth !== 1 || rows[i + 1].node.id !== BigInt(i)) throw new Error(`row ${i + 1} wrong`)
    }
  }, 120_000)

  it('1,000 chains of 100 levels build; each chain has one leaf at depth 101', () => {
    const rows = rowsOf(mix(1_000, 100))
    expect(rows).toHaveLength(1 + 1_000 * 101)
    const leaves = rows.filter((r) => r.node.kind === 'object')
    expect(leaves).toHaveLength(1_000)
    for (const l of leaves) if (l.depth !== 101) throw new Error('leaf depth')
    expect(leaves.map((l) => l.node.id)).toEqual(Array.from({ length: 1_000 }, (_, i) => BigInt(i)))
  }, 120_000)
})
