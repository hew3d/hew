/**
 * Oracle for the node-tree walks on pathological documents: 100,000 nested
 * group levels (the walks must not recurse once per level) and one group with
 * 200,000 leaves (the walks must not spread a huge array into push()).
 * Models and expectations are built with loops only.
 */
import { describe, expect, it, vi } from 'vitest'
import {
  buildTreeIndexMap, collectDescendants, collectLeafIds, dropTargetFor, filterTreeKeys, nodeKey, treeIndexOf, type NodeRef,
} from './treeModel'
import { highlightSetsFor } from '../viewport/highlightSets'
import { isolateHiddenFor } from '../shop/isolate'
import { unionHiddenLeafIds, type HiddenScene } from '../io/hiddenNodes'
import { resolveIsolation, type IsolationScene } from '../viewport/isolation'
import { operandsHaveSmooth } from './smoothActions'
import { selectionMaterials } from './selectionMaterials'
import { measureSelection } from './measureInfo'
import { firstBlocked, deleteBlocked, hasFrozenDescendant, leftBehindMessage, splitLocked, type LockScene } from '../lock/lockModel'
import type { Scene as WasmScene } from '../wasm/loader'

// Every case here is synchronous work on 100,000 or 200,000 nodes: under a CPU
// share a few times smaller than a whole core it passes the 5 s default.
vi.setConfig({ testTimeout: 30_000 })

const DEPTH = 100_000
const WIDE = 200_000
const INST_BASE = 2_000_000n
const SKETCH_BASE = 3_000_000n

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const grp = (id: bigint): NodeRef => ({ kind: 'group', id })
const inst = (id: bigint): NodeRef => ({ kind: 'instance', id })
const sk = (id: bigint): NodeRef => ({ kind: 'sketch', id })

/**
 * Chain: group i (id i) has members [group i+1, object i, instance (every 7th
 * level), sketch (every 5th level)]. The last group has no group member.
 */
function deepModel(depth: number): Map<bigint, NodeRef[]> {
  const m = new Map<bigint, NodeRef[]>()
  for (let i = 0; i < depth; i++) {
    const members: NodeRef[] = []
    if (i + 1 < depth) members.push(grp(BigInt(i + 1)))
    members.push(obj(BigInt(i)))
    if (i % 7 === 0) members.push(inst(INST_BASE + BigInt(i)))
    if (i % 5 === 0) members.push(sk(SKETCH_BASE + BigInt(i)))
    m.set(BigInt(i), members)
  }
  return m
}

/** Expected leaves: the deepest group's members come first, then each level up. */
function deepLeaves(depth: number): { objectIds: bigint[]; instanceIds: bigint[] } {
  const objectIds: bigint[] = []
  const instanceIds: bigint[] = []
  for (let i = depth - 1; i >= 0; i--) {
    objectIds.push(BigInt(i))
    if (i % 7 === 0) instanceIds.push(INST_BASE + BigInt(i))
  }
  return { objectIds, instanceIds }
}

const lookup = (m: Map<bigint, NodeRef[]>) => (id: bigint): NodeRef[] => m.get(id) ?? []

function wideModel(n: number): Map<bigint, NodeRef[]> {
  const members: NodeRef[] = []
  for (let i = 0; i < n; i++) members.push(obj(BigInt(i)))
  return new Map([[1n, members]])
}
function wideIds(n: number): bigint[] {
  const ids: bigint[] = []
  for (let i = 0; i < n; i++) ids.push(BigInt(i))
  return ids
}

describe('order is pinned on a small tree (passes today)', () => {
  // g0: [o1, g1, i1, sketch, o2];  g1: [g2, o3];  g2: [i2, o4, g3];  g3: [o5]
  const small = new Map<bigint, NodeRef[]>([
    [0n, [obj(1n), grp(1n), inst(1n), sk(9n), obj(2n)]],
    [1n, [grp(2n), obj(3n)]],
    [2n, [inst(2n), obj(4n), grp(3n)]],
    [3n, [obj(5n)]],
  ])

  it('collectLeafIds is depth-first in member order', () => {
    expect(collectLeafIds(grp(0n), lookup(small))).toEqual({
      objectIds: [1n, 4n, 5n, 3n, 2n],
      instanceIds: [2n, 1n],
    })
  })

  it('collectDescendants is preorder', () => {
    expect(collectDescendants([grp(0n)], lookup(small))).toEqual([
      grp(0n), obj(1n), grp(1n), grp(2n), inst(2n), obj(4n), grp(3n), obj(5n), obj(3n), inst(1n), sk(9n), obj(2n),
    ])
  })
})

describe('100,000 nested group levels', () => {
  const model = deepModel(DEPTH)
  const expected = deepLeaves(DEPTH)

  it('collectLeafIds returns every leaf in order', () => {
    expect(collectLeafIds(grp(0n), lookup(model))).toEqual(expected)
  })

  it('collectDescendants returns the preorder', () => {
    const want: NodeRef[] = []
    for (let i = 0; i < DEPTH; i++) want.push(grp(BigInt(i)))
    for (let i = DEPTH - 1; i >= 0; i--) {
      for (const n of model.get(BigInt(i))!) if (n.kind !== 'group') want.push(n)
    }
    expect(collectDescendants([grp(0n)], lookup(model))).toEqual(want)
  })

  it('highlightSetsFor lights every leaf', () => {
    const sets = highlightSetsFor([grp(0n)], {
      groupMembers: lookup(model),
      draftGeometry: () => new Float32Array(0),
    })
    expect(sets.objects).toEqual(expected.objectIds)
    expect(sets.instances).toEqual(expected.instanceIds)
    expect(sets.sketches).toEqual([])
  })

  it('isolateHiddenFor keeps every leaf and hides the stray one', () => {
    const stray = 9_000_000n
    const r = isolateHiddenFor(grp(0n), [...expected.objectIds, stray], expected.instanceIds, lookup(model))
    expect(r.hiddenObjectIds).toEqual([stray])
    expect(r.hiddenInstanceIds).toEqual([])
  })

  it('unionHiddenLeafIds hides every leaf of a hidden group', () => {
    const scene = {
      group_members: (g: bigint) => lookup(model)(g),
      object_ids: () => new BigUint64Array(0),
      group_ids: () => new BigUint64Array(0),
      instance_ids: () => new BigUint64Array(0),
      node_tags: () => [],
    } as unknown as HiddenScene
    const r = unionHiddenLeafIds(scene, new Set(['group:0']), new Set())
    expect(r.objectIds).toEqual(expected.objectIds)
    expect(r.instanceIds).toEqual(expected.instanceIds)
  })

  it('resolveIsolation of the top group hides only the stray object', () => {
    const stray = 9_000_000n
    const scene: IsolationScene = {
      object_ids: () => BigUint64Array.from([...expected.objectIds, stray]),
      instance_ids: () => BigUint64Array.from(expected.instanceIds),
      group_ids: () => BigUint64Array.from(wideIds(DEPTH)),
      group_members: (g) => lookup(model)(g),
      node_parent: () => undefined,
      instance_expanded_members: () => new BigUint64Array(0),
    }
    const view = resolveIsolation(scene, [{ kind: 'group', id: 0n }])!
    expect(view).not.toBeNull()
    expect(view.hiddenObjects).toEqual([stray])
    expect(view.hiddenInstances).toEqual([])
  })

  it('operandsHaveSmooth finds the deepest smooth object', () => {
    const scene = {
      group_members: (g: bigint) => lookup(model)(g),
      smooth_level: (id: bigint) => (id === BigInt(DEPTH - 1) ? 2 : 0),
    } as unknown as WasmScene
    expect(operandsHaveSmooth(scene, [grp(0n)])).toBe(true)
  })
})

describe('one group with 200,000 leaves (no spread of a huge array)', () => {
  const model = wideModel(WIDE)
  const ids = wideIds(WIDE)

  it('collectLeafIds through a nested wide group', () => {
    const m = new Map<bigint, NodeRef[]>([[0n, [grp(1n)]], [1n, model.get(1n)!]])
    expect(collectLeafIds(grp(0n), lookup(m))).toEqual({ objectIds: ids, instanceIds: [] })
  })

  it('highlightSetsFor lights every object', () => {
    const sets = highlightSetsFor([grp(1n)], { groupMembers: lookup(model), draftGeometry: () => new Float32Array(0) })
    expect(sets.objects).toEqual(ids)
  })

  it('highlightSetsFor lights every instance', () => {
    const insts = new Map<bigint, NodeRef[]>([[1n, ids.map(inst)]])
    const sets = highlightSetsFor([grp(1n)], { groupMembers: lookup(insts), draftGeometry: () => new Float32Array(0) })
    expect(sets.instances).toEqual(ids)
  })

  it('unionHiddenLeafIds hides every object of a hidden wide group', () => {
    const scene = {
      group_members: (g: bigint) => lookup(model)(g),
      object_ids: () => new BigUint64Array(0),
      group_ids: () => new BigUint64Array(0),
      instance_ids: () => new BigUint64Array(0),
      node_tags: () => [],
    } as unknown as HiddenScene
    expect(unionHiddenLeafIds(scene, new Set(['group:1']), new Set()).objectIds).toEqual(ids)
  })
})

// ---------------------------------------------------------------------------
// Walks beyond collectLeafIds: index map, filter, drop target, lock, materials,
// measure. Expected values come from the original recursive semantics.
// ---------------------------------------------------------------------------

/** Members of group i that are not the next group, in member order. */
const nonGroupMembers = (m: Map<bigint, NodeRef[]>, i: number): NodeRef[] =>
  m.get(BigInt(i))!.filter((n) => n.kind !== 'group')

describe('buildTreeIndexMap / treeIndexOf', () => {
  it('small tree: exact entries in preorder', () => {
    const small = new Map<bigint, NodeRef[]>([
      [1n, [obj(1n), grp(2n), inst(1n)]],
      [2n, [grp(3n), obj(2n)]],
      [3n, [obj(3n), sk(4n)]],
    ])
    const top = [grp(1n), obj(9n), grp(5n)]
    small.set(5n, [])
    expect(Array.from(buildTreeIndexMap(top, lookup(small)).entries())).toEqual([
      ['group:1', 0], ['object:1', 0], ['group:2', 1], ['group:3', 0], ['object:3', 0], ['sketch:4', 1],
      ['object:2', 1], ['instance:1', 2], ['object:9', 1], ['group:5', 2],
    ])
    expect(treeIndexOf(obj(2n), top, lookup(small))).toBe(1)
    expect(treeIndexOf(obj(77n), top, lookup(small))).toBeNull()
  })

  const model = deepModel(DEPTH)

  it('100,000 levels: exact entries and insertion order', () => {
    const want: [string, number][] = []
    for (let i = 0; i < DEPTH; i++) want.push([`group:${i}`, 0])
    for (let i = DEPTH - 1; i >= 0; i--) {
      const members = model.get(BigInt(i))!
      for (let k = 0; k < members.length; k++) if (members[k].kind !== 'group') want.push([nodeKey(members[k]), k])
    }
    expect(Array.from(buildTreeIndexMap([grp(0n)], lookup(model)).entries())).toEqual(want)
  })

  it('100,000 levels: treeIndexOf finds the shallow and the deepest node', () => {
    expect(treeIndexOf(obj(0n), [grp(0n)], lookup(model))).toBe(1)
    expect(treeIndexOf(obj(BigInt(DEPTH - 1)), [grp(0n)], lookup(model))).toBe(0)
    expect(treeIndexOf(obj(BigInt(DEPTH + 5)), [grp(0n)], lookup(model))).toBeNull()
  })
})

describe('filterTreeKeys', () => {
  const kids = (m: Map<bigint, NodeRef[]>) => (n: NodeRef): NodeRef[] => (n.kind === 'group' ? m.get(n.id) ?? [] : [])

  it('blank query is null', () => {
    expect(filterTreeKeys([], () => [], () => '', '   ')).toBeNull()
  })

  it('small tree: matches and ancestors in insertion order', () => {
    const m = new Map<bigint, NodeRef[]>([
      [0n, [grp(1n), obj(1n), grp(2n)]],
      [1n, [obj(2n), obj(3n)]],
      [2n, [obj(4n)]],
    ])
    const labels = new Map<string, string>([['object:2', 'a foo'], ['group:2', 'Foo bar'], ['object:10', 'FOO']])
    const r = filterTreeKeys([grp(0n), obj(10n)], kids(m), (n) => labels.get(nodeKey(n)) ?? 'x', ' Foo ')!
    expect(Array.from(r.matches)).toEqual(['object:2', 'group:2', 'object:10'])
    expect(Array.from(r.ancestors)).toEqual(['group:0', 'group:1'])
  })

  it('100,000 levels: matches every 3rd group, some objects, and the bottom', () => {
    const model = deepModel(DEPTH)
    const isHit = (n: NodeRef): boolean =>
      n.kind === 'group' ? n.id % 3n === 0n : n.kind === 'object' && (n.id % 1000n === 0n || n.id === BigInt(DEPTH - 1))
    const wantMatches: string[] = []
    const wantAncestors: string[] = []
    for (let i = 0; i < DEPTH; i++) wantAncestors.push(`group:${i}`)
    for (let i = DEPTH - 1; i >= 0; i--) {
      if (isHit(obj(BigInt(i)))) wantMatches.push(`object:${i}`)
      if (isHit(grp(BigInt(i)))) wantMatches.push(`group:${i}`)
    }
    const r = filterTreeKeys([grp(0n)], kids(model), (n) => (isHit(n) ? 'hit' : 'x'), 'HIT')!
    expect(Array.from(r.matches)).toEqual(wantMatches)
    expect(Array.from(r.ancestors)).toEqual(wantAncestors)
  })
})

describe('dropTargetFor', () => {
  const view = (m: Map<bigint, NodeRef[]>) => ({ getGroupMembers: lookup(m), sessionOpen: false })

  it('small chain: cycle refused, other drops allowed', () => {
    const m = new Map<bigint, NodeRef[]>([[1n, [grp(2n)]], [2n, [grp(3n)]], [3n, []], [4n, []]])
    expect(dropTargetFor([grp(1n)], grp(3n), view(m))).toBeNull()
    expect(dropTargetFor([grp(3n)], grp(1n), view(m))).toEqual({ group: 1n })
    expect(dropTargetFor([grp(1n)], grp(4n), view(m))).toEqual({ group: 4n })
    expect(dropTargetFor([grp(1n)], 'root', view(m))).toEqual({ group: undefined })
  })

  it('100,000 levels: top onto deepest is a cycle, deepest onto top is allowed', () => {
    const model = deepModel(DEPTH)
    const bottom = grp(BigInt(DEPTH - 1))
    expect(dropTargetFor([grp(0n)], bottom, view(model))).toBeNull()
    expect(dropTargetFor([bottom], grp(0n), view(model))).toEqual({ group: 0n })
  })
})

describe('lock walks (hasFrozenDescendant, firstBlocked, deleteBlocked, leftBehindMessage)', () => {
  const lockScene = (m: Map<bigint, NodeRef[]>, frozenObjects: bigint[]): LockScene =>
    ({
      node_locked: (kind: number, id: bigint) => kind === 0 && frozenObjects.includes(id),
      node_frozen: (kind: number, id: bigint) => (kind === 0 && frozenObjects.includes(id) ? { kind: 'object', id } : undefined),
      node_parent: () => undefined,
      owner_definition: () => undefined,
      instances_of: () => [],
      group_members: (g: bigint) => m.get(g) ?? [],
      instance_def: () => undefined,
      definition_usage: () => 1,
      group_ids: () => [],
      instance_ids: () => [],
      object_ids: () => [],
    }) as unknown as LockScene

  it('small tree: the first frozen member in depth-first order is named', () => {
    // g0: [g1, o1 (frozen)], g1: [o2 (frozen)] -> o2 comes first.
    const m = new Map<bigint, NodeRef[]>([[0n, [grp(1n), obj(1n)]], [1n, [obj(2n)]]])
    const s = lockScene(m, [1n, 2n])
    expect(hasFrozenDescendant(s, grp(0n))).toBe(true)
    expect(firstBlocked(s, [grp(0n)], { descendants: true })!.node).toEqual(obj(2n))
    expect(splitLocked(s, [grp(0n), obj(7n)], { descendants: true })).toEqual({ go: [obj(7n)], left: [grp(0n)] })
    expect(leftBehindMessage(s, [grp(0n)])).toBe('1 group that holds something locked was left alone.')
  })

  describe('100,000 levels', () => {
    const model = deepModel(DEPTH)
    const bottom = obj(BigInt(DEPTH - 1))

    it('a frozen member only at the bottom is found', () => {
      const s = lockScene(model, [BigInt(DEPTH - 1)])
      expect(hasFrozenDescendant(s, grp(0n))).toBe(true)
      expect(firstBlocked(s, [grp(0n)], { descendants: true })!.node).toEqual(bottom)
      expect(deleteBlocked(s, grp(0n), { descendants: true, deleting: true })).toBe(true)
      expect(splitLocked(s, [grp(0n)], { descendants: true })).toEqual({ go: [], left: [grp(0n)] })
      expect(leftBehindMessage(s, [grp(0n)])).toBe('1 group that holds something locked was left alone.')
    })

    it('nothing frozen: the full walk says no', () => {
      const s = lockScene(model, [])
      expect(hasFrozenDescendant(s, grp(0n))).toBe(false)
      expect(firstBlocked(s, [grp(0n)], { descendants: true })).toBeNull()
      expect(deleteBlocked(s, grp(0n), { descendants: true })).toBe(false)
    })
  })
  // frozenDescendants' own order is not observable through any export: its callers only count it or take the highest "since".
})

describe('selectionMaterials', () => {
  const NONE = 0xffff_ffff_ffff_ffffn
  const matScene = (
    m: Map<bigint, NodeRef[]>,
    mats: (id: bigint) => bigint[],
    inherited: (id: bigint) => bigint[],
    expanded: (id: bigint) => bigint[],
  ): WasmScene =>
    ({
      object_materials: (id: bigint) => mats(id),
      group_members: (g: bigint) => m.get(g) ?? [],
      instance_expanded_inherited: (id: bigint) => inherited(id),
      instance_expanded_members: (id: bigint) => expanded(id),
    }) as unknown as WasmScene

  it('small tree: first-seen order, each once', () => {
    const m = new Map<bigint, NodeRef[]>([[0n, [obj(1n), grp(1n), inst(1n)]], [1n, [obj(2n)]]])
    const s = matScene(
      m,
      (id) => (id === 1n ? [1n, 2n] : [3n, 1n]),
      () => [NONE, 9n],
      () => [2n],
    )
    expect(selectionMaterials(s, [grp(0n)])).toEqual([1n, 2n, 3n, 9n])
  })

  it('100,000 levels: output order matches depth-first first-seen', () => {
    const model = deepModel(DEPTH)
    const mats = (id: bigint): bigint[] => [10n + (id % 1000n), 5n]
    const inherited = (id: bigint): bigint[] => [NONE, 20000n + (id % 13n)]
    const expanded = (): bigint[] => [3n]
    const seen = new Set<bigint>()
    const want: bigint[] = []
    const add = (v: bigint) => { if (!seen.has(v)) { seen.add(v); want.push(v) } }
    for (let i = DEPTH - 1; i >= 0; i--) {
      for (const v of mats(BigInt(i))) add(v)
      if (i % 7 === 0) {
        for (const v of inherited(INST_BASE + BigInt(i))) if (v !== NONE) add(v)
        for (const o of expanded()) for (const v of mats(o)) add(v)
      }
    }
    expect(selectionMaterials(matScene(model, mats, inherited, expanded), [grp(0n)])).toEqual(want)
  })
})

describe('measureSelection (nestedKeys)', () => {
  const measureScene = (m: Map<bigint, NodeRef[]>, calls: string[]): WasmScene =>
    ({
      history_generation: () => 1,
      document_epoch: () => 0,
      group_members: (g: bigint) => m.get(g) ?? [],
      measure_json: (kind: number, id: bigint) => {
        calls.push(`${kind}:${id}`)
        return JSON.stringify({ volume: 1, area: 2, bbox: { min: [0, 0, 0], max: [1, 1, 1] }, open_leaves: 0 })
      },
      part_frame_json: () => { throw new Error('NoPartFrame') },
    }) as unknown as WasmScene

  it('small tree: a root inside another selected root counts once', () => {
    const m = new Map<bigint, NodeRef[]>([[1n, [grp(2n), obj(5n)]], [2n, [obj(6n)]]])
    const calls: string[] = []
    const r = measureSelection(measureScene(m, calls), [obj(6n), grp(1n), obj(9n)])!
    expect(calls).toEqual(['1:1', '0:9'])
    expect(r.volume).toBe(2)
    expect(r.area).toBe(4)
  })

  it('100,000 levels: the deepest object is nested in the selected top group', () => {
    const model = deepModel(DEPTH)
    const calls: string[] = []
    const r = measureSelection(measureScene(model, calls), [grp(0n), obj(BigInt(DEPTH - 1))])
    expect(r).not.toBeNull()
    expect(calls).toEqual(['1:0'])
    expect(r!.volume).toBe(1)
    expect(r!.area).toBe(2)
  })
})
