import { describe, it, expect, vi, beforeEach } from 'vitest'

const invoke = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invoke(...args) }))

import { TauriRecoveryStore } from './tauriRecoveryStore'

describe('TauriRecoveryStore.claim', () => {
  beforeEach(() => invoke.mockReset())

  it.each([true, false])('passes on that the original path was withheld (%s)', async (withheld) => {
    invoke.mockImplementation(async (command: string) => {
      if (command === 'recovery_source_read') throw new Error('none stored')
      return { contents: [1, 2, 3], meta: null, modified_ms: 5, path_withheld: withheld }
    })
    const snapshot = await new TauriRecoveryStore().claim('main')
    expect(snapshot?.pathWithheld).toBe(withheld)
  })
})

describe('TauriRecoveryStore re-homing', () => {
  beforeEach(() => invoke.mockReset())

  it('claim only reads; adopt is what moves the slot', async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === 'recovery_source_read') throw new Error('none stored')
      return { contents: [1], meta: null, modified_ms: 5, path_withheld: false }
    })
    const store = new TauriRecoveryStore()
    await store.claim('main-2')
    expect(invoke.mock.calls.map((c) => c[0])).toEqual(['recovery_source_read', 'recovery_claim'])
    await store.adopt('main-2')
    expect(invoke).toHaveBeenLastCalledWith('recovery_adopt', { slot: 'main-2' })
  })
})

describe('TauriRecoveryStore.write', () => {
  beforeEach(() => invoke.mockReset())
  const meta = { version: 1 as const, savedAt: 1, name: 'house', path: null, format: 'hew' as const }

  it('asks the shell to drop the old source only when told to', async () => {
    const store = new TauriRecoveryStore()
    await store.write(new Uint8Array([1]), meta)
    await store.write(new Uint8Array([1]), meta, { dropSource: true })
    const headers = invoke.mock.calls.map((c) => Object.keys((c[2] as { headers: object }).headers))
    expect(headers).toEqual([['meta'], ['meta', 'drop-source']])
  })
})
