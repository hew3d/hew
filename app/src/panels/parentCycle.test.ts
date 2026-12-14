/**
 * Oracle (review F2): every node-tree walk must return promptly with a
 * finite answer when the group member lists form a cycle. A kernel file can
 * load such a cycle (see crates/kernel/tests/parent_cycle_specs.rs), so the
 * app sees it. A walk without a visited set loops (or grows its result)
 * forever; here every callback the walks make goes through a counter that
 * throws CYCLE_GUARD past MAX_CALLS, so a runaway walk fails fast and small.
 * Each test also has a 5 s vitest timeout. The answers are not pinned
 * beyond "finite": which leaves a cyclic group reports is the fix's choice.
 */
import { describe, expect, it } from 'vitest'
import {
  buildTreeIndexMap, collectDescendants, collectLeafIds, dropTargetFor, filterTreeKeys, treeIndexOf, type NodeRef,
} from './treeModel'
import { highlightSetsFor } from '../viewport/highlightSets'
import { isolateHiddenFor } from '../shop/isolate'
import { unionHiddenLeafIds, type HiddenScene } from '../io/hiddenNodes'
import { resolveIsolation, type IsolationScene } from '../viewport/isolation'
import { operandsHaveSmooth } from './smoothActions'
import { selectionMaterials } from './selectionMaterials'
import { measureSelection } from './measureInfo'
import { tagPathKey } from './tagModel'
import { firstBlocked, deleteBlocked, hasFrozenDescendant, leftBehindMessage, splitLocked, type LockScene } from '../lock/lockModel'
import type { Scene as WasmScene } from '../wasm/loader'

const MAX_CALLS = 20_000
const MAX_RESULT = 5_000
const T = 5_000

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const grp = (id: bigint): NodeRef => ({ kind: 'group', id })
const inst = (id: bigint): NodeRef => ({ kind: 'instance', id })

type Model = Map<bigint, NodeRef[]>

/** Group 1 holds object 1 and an instance; the cycle comes through group members. */
const MODELS: [string, Model][] = [
  ['self-listing group', new Map([[1n, [obj(1n), inst(1n), grp(1n)]]])],
  ['two-group cycle', new Map([[1n, [obj(1n), grp(2n)]], [2n, [obj(2n), inst(2n), grp(1n)]]])],
  ['three-group cycle', new Map([[1n, [obj(1n), grp(2n)]], [2n, [obj(2n), grp(3n)]], [3n, [inst(3n), grp(1n)]]])],
]

/** A group_members lookup that throws once a walk has called it too often. */
function guarded(m: Model) {
  let calls = 0
  const f = (id: bigint): NodeRef[] => {
    if (++calls > MAX_CALLS) throw new Error('CYCLE_GUARD: walk did not terminate')
    return m.get(id) ?? []
  }
  return { f, calls: () => calls }
}
const finite = (xs: readonly unknown[]) => expect(xs.length).toBeLessThan(MAX_RESULT)

describe.each(MODELS)('cyclic group input: %s', (_name, model) => {
  it('collectLeafIds', { timeout: T }, () => {
    const g = guarded(model)
    const r = collectLeafIds(grp(1n), g.f)
    finite(r.objectIds)
    finite(r.instanceIds)
  })

  it('collectDescendants', { timeout: T }, () => {
    const g = guarded(model)
    finite(collectDescendants([grp(1n)], g.f))
  })

  it('buildTreeIndexMap and treeIndexOf', { timeout: T }, () => {
    const g = guarded(model)
    expect(buildTreeIndexMap([grp(1n)], g.f).size).toBeLessThan(MAX_RESULT)
    const h = guarded(model)
    expect(treeIndexOf(obj(999n), [grp(1n)], h.f)).toBeNull()
    const k = guarded(model)
    treeIndexOf(obj(2n), [grp(1n)], k.f)
  })

  it('filterTreeKeys (no match walks everything; a deep match marks ancestors)', { timeout: T }, () => {
    const kids = (n: NodeRef): NodeRef[] => (n.kind === 'group' ? guardedKids(n.id) : [])
    let calls = 0
    const guardedKids = (id: bigint): NodeRef[] => {
      if (++calls > MAX_CALLS) throw new Error('CYCLE_GUARD: walk did not terminate')
      return model.get(id) ?? []
    }
    const none = filterTreeKeys([grp(1n)], kids, () => 'x', 'zzz')!
    expect(none.matches.size).toBe(0)
    calls = 0
    const hit = filterTreeKeys([grp(1n)], kids, (n) => (n.kind === 'object' && n.id === 2n ? 'zzz' : 'x'), 'zzz')
    expect(hit === null || hit.ancestors.size < MAX_RESULT).toBe(true)
  })

  it('dropTargetFor (subtreeContains)', { timeout: T }, () => {
    const g = guarded(model)
    const view = { getGroupMembers: g.f, sessionOpen: false }
    // Drop a group in the cycle onto an unrelated group: the contains-walk must stop.
    dropTargetFor([grp(1n)], grp(99n), view)
    dropTargetFor([obj(1n)], grp(1n), view)
    dropTargetFor([grp(1n)], 'root', view)
  })

  it('highlightSetsFor', { timeout: T }, () => {
    const g = guarded(model)
    const s = highlightSetsFor([grp(1n)], { groupMembers: g.f, draftGeometry: () => new Float32Array(0) })
    finite(s.objects)
    finite(s.instances)
  })

  it('isolateHiddenFor', { timeout: T }, () => {
    const g = guarded(model)
    const r = isolateHiddenFor(grp(1n), [1n, 2n, 9n], [1n, 2n, 3n], g.f)
    finite(r.hiddenObjectIds)
  })

  it('resolveIsolation', { timeout: T }, () => {
    const g = guarded(model)
    const scene: IsolationScene = {
      object_ids: () => BigUint64Array.from([1n, 2n, 9n]),
      instance_ids: () => BigUint64Array.from([1n, 2n, 3n]),
      group_ids: () => BigUint64Array.from([1n, 2n, 3n]),
      group_members: g.f,
      node_parent: () => undefined,
      instance_expanded_members: () => new BigUint64Array(0),
    }
    resolveIsolation(scene, [grp(1n)])
  })

  it('operandsHaveSmooth', { timeout: T }, () => {
    const g = guarded(model)
    const scene = { group_members: g.f, smooth_level: () => 0 } as unknown as WasmScene
    expect(operandsHaveSmooth(scene, [grp(1n)])).toBe(false)
  })

  it('selectionMaterials', { timeout: T }, () => {
    const g = guarded(model)
    const scene = {
      object_materials: (id: bigint) => [10n + id],
      group_members: g.f,
      instance_expanded_inherited: () => [7n],
      instance_expanded_members: () => [],
    } as unknown as WasmScene
    finite(selectionMaterials(scene, [grp(1n)]))
  })

  it('measureSelection (nestedKeys)', { timeout: T }, () => {
    const g = guarded(model)
    const scene = {
      history_generation: () => 1,
      document_epoch: () => 0,
      group_members: g.f,
      measure_json: () => JSON.stringify({ volume: 1, area: 2, bbox: { min: [0, 0, 0], max: [1, 1, 1] }, open_leaves: 0 }),
      part_frame_json: () => { throw new Error('NoPartFrame') },
    } as unknown as WasmScene
    // A root listed inside the cycle: nestedKeys must walk the group and stop.
    measureSelection(scene, [grp(1n), obj(2n)])
  })

  const lockScene = (g: ReturnType<typeof guarded>, frozen: bigint[]): LockScene =>
    ({
      node_locked: (kind: number, id: bigint) => kind === 0 && frozen.includes(id),
      node_frozen: (kind: number, id: bigint) => (kind === 0 && frozen.includes(id) ? { kind: 'object', id } : undefined),
      node_parent: () => undefined,
      owner_definition: () => undefined,
      instances_of: () => [],
      group_members: g.f,
      instance_def: () => undefined,
      definition_usage: () => 1,
      group_ids: () => [],
      instance_ids: () => [],
      object_ids: () => [],
    }) as unknown as LockScene

  it('lock walks, nothing frozen (hasFrozenDescendant, firstBlocked, deleteBlocked, splitLocked, leftBehindMessage)', { timeout: T }, () => {
    const s = lockScene(guarded(model), [])
    expect(hasFrozenDescendant(s, grp(1n))).toBe(false)
    expect(firstBlocked(s, [grp(1n)], { descendants: true })).toBeNull()
    expect(deleteBlocked(s, grp(1n), { descendants: true })).toBe(false)
    splitLocked(s, [grp(1n)], { descendants: true })
    leftBehindMessage(s, [grp(1n)])
  })

  it('lock walks, a frozen object inside the cycle is found', { timeout: T }, () => {
    const s = lockScene(guarded(model), [1n])
    expect(hasFrozenDescendant(s, grp(1n))).toBe(true)
    expect(firstBlocked(s, [grp(1n)], { descendants: true })).not.toBeNull()
    expect(deleteBlocked(s, grp(1n), { descendants: true, deleting: true })).toBe(true)
    expect(splitLocked(s, [grp(1n)], { descendants: true }).left).toEqual([grp(1n)])
    leftBehindMessage(s, [grp(1n)])
  })

  const hiddenScene = (g: ReturnType<typeof guarded>, tags: boolean): HiddenScene =>
    ({
      group_members: g.f,
      object_ids: () => BigUint64Array.from([1n, 2n]),
      group_ids: () => BigUint64Array.from([1n, 2n, 3n]),
      instance_ids: () => BigUint64Array.from([1n, 2n, 3n]),
      // A non-stubbed tag case: every group in the cycle carries the tag.
      node_tags: (kind: number) => (tags && kind === 1 ? ['a'] : []),
    }) as unknown as HiddenScene

  it('hiddenNodes: a hidden group key', { timeout: T }, () => {
    const g = guarded(model)
    const r = unionHiddenLeafIds(hiddenScene(g, false), new Set(['group:1']), new Set())
    finite(r.objectIds)
  })

  it('hiddenNodes: the tag path (F1) walks a tagged cyclic group', { timeout: T }, () => {
    const g = guarded(model)
    const r = unionHiddenLeafIds(hiddenScene(g, true), new Set(), new Set([tagPathKey(['a'])]))
    finite(r.objectIds)
    finite(r.instanceIds)
    // The tag covers the cycle's groups, so its leaves are hidden.
    expect(r.objectIds.length).toBeGreaterThan(0)
  })
})
