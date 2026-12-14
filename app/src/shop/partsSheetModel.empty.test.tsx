/**
 * The Parts sheet's `hidden` flag around EMPTY groups, characterized from the
 * recursive row builder the iterative walk replaced (a group reads hidden
 * only when it has at least one leaf and every leaf is hidden, so an empty
 * group never does). The cases: an empty subgroup inside a group whose only
 * leaf is hidden, a group holding nothing but an empty subgroup, and an empty
 * subgroup below a hidden chain.
 */
import { describe, expect, it } from 'vitest'
import { buildPartsSheetSections } from './partsSheetModel'
import type { Scene as WasmScene } from '../wasm/loader'

type Ref = { kind: 'object' | 'group'; id: bigint }
const grp = (id: bigint): Ref => ({ kind: 'group', id })
const obj = (id: bigint): Ref => ({ kind: 'object', id })

function sceneOf(members: Map<bigint, Ref[]>, objectIds: bigint[], top: Ref[]): WasmScene {
  return {
    object_ids: () => objectIds,
    group_ids: () => [...members.keys()],
    instance_ids: () => [],
    top_level_nodes: () => top,
    group_members: (id: bigint) => members.get(id) ?? [],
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

const NOSET = new Set<string>()
const rows = (members: Map<bigint, Ref[]>, objectIds: bigint[], top: Ref[], hidden: Set<string>) => {
  const sections = buildPartsSheetSections(sceneOf(members, objectIds, top), hidden, NOSET)
  expect(sections).toHaveLength(1)
  return sections[0].rows.map((r) => ({ node: r.node, depth: r.depth, hidden: r.hidden }))
}

describe('partsSheetModel: empty groups and hidden', () => {
  it('an empty subgroup inside an all-hidden group: the parent reads hidden, the empty one does not', () => {
    // g0 = [o0 (hidden), g1 = []]
    const members = new Map<bigint, Ref[]>([
      [0n, [obj(0n), grp(1n)]],
      [1n, []],
    ])
    expect(rows(members, [0n], [grp(0n)], new Set(['object:0']))).toEqual([
      { node: grp(0n), depth: 0, hidden: true },
      { node: obj(0n), depth: 1, hidden: true },
      { node: grp(1n), depth: 1, hidden: false },
    ])
  })

  it('a group holding only an empty subgroup reads not hidden at either level', () => {
    const members = new Map<bigint, Ref[]>([
      [0n, [grp(1n)]],
      [1n, []],
    ])
    expect(rows(members, [], [grp(0n)], NOSET)).toEqual([
      { node: grp(0n), depth: 0, hidden: false },
      { node: grp(1n), depth: 1, hidden: false },
    ])
  })

  it('an empty subgroup at the bottom of a hidden chain', () => {
    // g0 = [g1], g1 = [o0 (hidden), g2 = []]
    const members = new Map<bigint, Ref[]>([
      [0n, [grp(1n)]],
      [1n, [obj(0n), grp(2n)]],
      [2n, []],
    ])
    expect(rows(members, [0n], [grp(0n)], new Set(['object:0']))).toEqual([
      { node: grp(0n), depth: 0, hidden: true },
      { node: grp(1n), depth: 1, hidden: true },
      { node: obj(0n), depth: 2, hidden: true },
      { node: grp(2n), depth: 2, hidden: false },
    ])
  })
})
