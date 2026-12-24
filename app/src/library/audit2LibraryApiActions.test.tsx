/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { SRC, makeEnv, parts, uuid, type Env } from './sourcesTestKit'
import { reviewKey, useSourceActions, type ActionDeps } from './useSourceActions'

let env: Env
beforeEach(() => {
  env = makeEnv()
})
afterEach(() => {
  env.assertClean()
})

function setup() {
  const entry = env.store.entryFor(SRC)!
  const deps = {
    binding: { sources: env.sources, available: () => true, subscribe: () => () => {} },
    snapshot: { statuses: [{ entry, removed: null, followed: true }], locals: [] },
    refresh: vi.fn(async () => {}),
    bumpLibrary: vi.fn(),
    insertFile: vi.fn(async () => {}),
  } as unknown as ActionDeps
  return renderHook(() => useSourceActions(deps))
}

describe('source actions report what really happened', () => {
  // Finding A-07: "Update all" marks a row "added" when the source dropped the item.
  it('Update all does not mark an item added when nothing was added', async () => {
    await env.addSource(SRC, { name: 'Shop Hardware', items: parts(2) })
    const { result } = setup()
    // The source drops Part 2 after the check the review list is built from.
    env.server.publish(SRC, { name: 'Shop Hardware', commit: 'c2', items: parts(1) })
    await act(async () => {
      await result.current.updateAllFromBar()
    })
    const rows = result.current.review!
    expect(rows.items.map((i) => i.id)).toContain(uuid(2))
    expect([...env.store.items.keys()].some((f) => f.includes('part-2'))).toBe(false)
    expect(rows.results[reviewKey(SRC, uuid(2))]?.kind).not.toBe('added')
  })

  // Finding A-22: a failed sources-file write during Follow leaves the run "running" with no message.
  it('Follow ends and says why when the sources file cannot be written', async () => {
    await env.addSource(SRC, { name: 'Shop Hardware', items: parts(1) })
    const { result } = setup()
    env.store.writeSources = async () => {
      throw new Error('read-only folder')
    }
    await act(async () => {
      await result.current.follow(SRC, 'Shop Hardware').catch(() => {})
    })
    expect(result.current.run?.running ?? false).toBe(false)
    expect(result.current.run?.message ?? result.current.message).toBeTruthy()
  })
})
