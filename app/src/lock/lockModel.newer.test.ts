/**
 * The lock model with a second freeze reason: data from a newer Hew
 * (future-proof-files D19, D20, D24 and the section 5 controls table).
 * The scene is mocked: object 1 is read-only (newer 9.9.0), object 2 is
 * read-only and user-locked, object 3 is user-locked, object 4 is free,
 * group 10 holds objects 1 and 4 (so it holds something read-only), group 11
 * holds 1 and 3 (a read-only and a locked member), object 5 sits in the
 * read-only group 12 (frozen from above).
 */

import { describe, expect, it } from 'vitest'
import {
  anyLocked,
  copyAllowed,
  frozenReason,
  gateSelection,
  isLockToastCode,
  leftBehindMessage,
  lockBlockFor,
  lockHintFor,
  lockHintForPick,
  lockToastSteps,
  newerNeedsMessage,
  sinceLabel,
  splitLocked,
  type LockScene,
} from './lockModel'
import { lockedAmong, unlockedAmong } from './lockActions'
import { gateCopyOperands, leaveBehind } from './lockGate'

const o = (id: number) => ({ kind: 'object' as const, id: BigInt(id) })
const grp = (id: number) => ({ kind: 'group' as const, id: BigInt(id) })

const NEWER = new Set(['0:1', '0:2', '1:12', '0:5'])
const LOCKED = new Set(['0:2', '0:3'])

function scene(): LockScene {
  const key = (k: number, id: bigint) => `${k}:${id}`
  return {
    node_locked: (k: number, id: bigint) => LOCKED.has(key(k, id)),
    node_frozen: (k: number, id: bigint) => {
      if (k === 0 && id === 5n) return { kind: 'group', id: 12n }
      return NEWER.has(key(k, id)) || LOCKED.has(key(k, id)) ? { kind: k === 1 ? 'group' : 'object', id } : undefined
    },
    node_frozen_reason: (k: number, id: bigint) =>
      NEWER.has(key(k, id)) ? 'newer' : LOCKED.has(key(k, id)) ? 'lock' : undefined,
    node_newer_json: (k: number, id: bigint) =>
      NEWER.has(key(k, id)) ? JSON.stringify({ since: '9.9.0', readonly: true, approx: false }) : undefined,
    node_parent: (k: number, id: bigint) => (k === 0 && id === 5n ? 12n : undefined),
    owner_definition: () => undefined,
    instances_of: () => [],
    group_members: (id: bigint) => (id === 10n ? [o(1), o(4)] : id === 11n ? [o(1), o(3)] : id === 12n ? [o(5)] : []),
    instance_def: () => undefined,
    definition_usage: () => 1,
    group_ids: () => [10n, 11n, 12n],
    instance_ids: () => [],
    object_ids: () => [1n, 2n, 3n, 4n, 5n],
  } as unknown as LockScene
}

describe('freeze reason', () => {
  it('reads newer, lock and free', () => {
    const s = scene()
    expect(frozenReason(s, o(1))).toBe('newer')
    expect(frozenReason(s, o(2))).toBe('newer') // newer wins when both apply
    expect(frozenReason(s, o(3))).toBe('lock')
    expect(frozenReason(s, o(4))).toBeNull()
  })

  it('falls back to a lock on a kernel without the call', () => {
    const s = { ...scene(), node_frozen_reason: undefined } as unknown as LockScene
    expect(frozenReason(s, o(1))).toBe('lock')
  })

  it('shows the release as major.minor', () => {
    expect(sinceLabel('9.9.0')).toBe('9.9')
    expect(sinceLabel('1.10.3')).toBe('1.10')
    expect(sinceLabel(null)).toBeNull()
  })
})

describe('the controls table', () => {
  it('Lock and Unlock: Lock skips read-only nodes; Unlock needs a user lock', () => {
    const s = scene()
    expect(unlockedAmong(s, [o(1)])).toEqual([]) // R only: Lock disabled
    expect(lockedAmong(s, [o(1)])).toEqual([]) // R only: Unlock disabled
    expect(unlockedAmong(s, [o(2)])).toEqual([]) // R and locked: Lock disabled
    expect(lockedAmong(s, [o(2)])).toEqual([o(2)]) // Unlock enabled
    // A mixed selection enables Unlock when any node is user-locked.
    expect(lockedAmong(s, [o(1), o(3)])).toEqual([o(3)])
    expect(unlockedAmong(s, [o(1), o(4)])).toEqual([o(4)])
  })

  it('Unlock All counts user locks only', () => {
    expect(anyLocked(scene())).toBe(true)
    const noUserLocks = { ...scene(), node_locked: () => false } as unknown as LockScene
    expect(anyLocked(noUserLocks)).toBe(false)
  })
})

describe('refusals', () => {
  it('a hint on a read-only node says what it needs, with no buttons', () => {
    const s = scene()
    const hint = lockHintFor(s, o(1))
    expect(hint?.message).toBe('This needs Hew 9.9 or later to change. Update Hew to edit it.')
    expect(isLockToastCode(hint?.code)).toBe(true)
    expect(lockToastSteps(s, hint?.code, [])).toBeUndefined()
    // The kernel's own refusal, too.
    expect(isLockToastCode('NewerNode')).toBe(true)
    expect(lockToastSteps(s, 'NewerNode', [o(1)])).toBeUndefined()
    expect(lockToastSteps(s, 'NewerNodeViaSharedShape', [o(1)])).toBeUndefined()
  })

  it('a locked node keeps its Unlock button', () => {
    const s = scene()
    expect(lockToastSteps(s, lockHintFor(s, o(3))?.code, [])).toEqual([{ action: 'unlock', node: o(3) }])
  })

  it('the block names its reason and release', () => {
    expect(lockBlockFor(scene(), o(1))).toMatchObject({ reason: 'newer', since: '9.9.0', uniqueTarget: null })
    expect(lockBlockFor(scene(), o(3))).toMatchObject({ reason: 'lock', since: null })
  })

  it('says so without a release when the file names none', () => {
    expect(newerNeedsMessage(null)).toBe('This needs a newer Hew to change. Update Hew to edit it.')
  })
})

describe('left behind and delete', () => {
  it('Move leaves a read-only item behind with the newer wording', () => {
    const s = scene()
    const said: string[] = []
    const go = leaveBehind(s, [o(1), o(4)], (m) => said.push(m), { descendants: true })
    expect(go).toEqual([o(4)])
    expect(said).toEqual(['1 item needs Hew 9.9 and was left where it is.'])
  })

  it('a group holding a read-only member is left behind, as the newer wording', () => {
    const s = scene()
    expect(leftBehindMessage(s, [grp(10)])).toBe('1 item needs Hew 9.9 and was left where it is.')
  })

  it('locked and read-only items are each said once', () => {
    expect(leftBehindMessage(scene(), [o(1), o(1), o(3)])).toBe('1 locked item was left alone. 2 items need Hew 9.9 and were left where they are.')
  })

  it('Delete takes a read-only object and a group whose frozen members are all read-only', () => {
    const s = scene()
    expect(splitLocked(s, [o(1), o(4), grp(10)], { descendants: true, deleting: true }).left).toEqual([])
    // A user-locked node, a read-only one that is also locked, and a group holding a locked member stay.
    expect(splitLocked(s, [o(3), o(2), grp(11)], { descendants: true, deleting: true }).left).toEqual([o(3), o(2), grp(11)])
    // A member of a read-only group is frozen from above: not deletable alone.
    expect(splitLocked(s, [o(5)], { descendants: true, deleting: true }).left).toEqual([o(5)])
    // Without the delete rule the read-only object is left behind.
    expect(splitLocked(s, [o(1)], { descendants: true }).left).toEqual([o(1)])
  })

  it('a mixed delete selection runs on the read-only node and leaves the locked one', () => {
    const outcome = gateSelection(scene(), [o(1), o(3)], { descendants: true, deleting: true })
    expect(outcome).toMatchObject({ kind: 'left-behind', go: [o(1)], left: [o(3)] })
  })

  it('a copy of a read-only node is allowed; of a member of one is not', () => {
    const s = scene()
    expect(copyAllowed(s, o(1))).toBe(true)
    expect(copyAllowed(s, o(5))).toBe(false)
  })
})

describe('a pick through a placement of a newer definition', () => {
  it('names the newer data, with no unlock, when the shape is edited', () => {
    const s = scene()
    // Instance 7 is free; object 1, the shape it shows, is read-only.
    const hint = lockHintForPick(s, 1n, 7n, { shape: true })
    expect(hint?.message).toBe(newerNeedsMessage('9.9.0'))
    expect(lockToastSteps(s, hint?.code, [])).toBeUndefined()
  })

  it('stays silent for a move-like act and for a free shape', () => {
    const s = scene()
    expect(lockHintForPick(s, 1n, 7n)).toBeNull()
    expect(lockHintForPick(s, 4n, 7n, { shape: true })).toBeNull()
  })
})

describe('copying inside a read-only container', () => {
  it('refuses with the newer wording and no Unlock', () => {
    const toasts: Array<[string, string | undefined]> = []
    expect(gateCopyOperands(scene(), [o(5)], (m, c) => toasts.push([m, c]))).toBeNull()
    expect(toasts).toHaveLength(1)
    expect(toasts[0][0]).toBe(newerNeedsMessage('9.9.0'))
    expect(lockToastSteps(scene(), toasts[0][1], [])).toBeUndefined()
  })
})
