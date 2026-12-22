// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the pane's English copy. */
// D22: a developer folder whose change cannot be accepted says why and offers
// no Review, and a request card goes when its request expires.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, configure, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { DevRequestNotice } from './DevRequestNotice'
import { installedRow } from './indexViewKit'
import { makeDesktopInstaller } from './installer'
import { PluginError } from './pluginError'
import { mountSide, releaseKeys, rowOf, selectPlugin } from './pluginsSideKit'
import type { DevRequest, Listed, PendingView, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
configure({ asyncUtilTimeout: 5000 })
afterEach(() => {
  vi.useRealTimers()
  releaseKeys()
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const DEV = 'com.example.dev'

function folder(reason: string, review_block: unknown): Listed {
  const row = installedRow(DEV, 'Dev', { source: { kind: 'dir', path: '/home/me/dev' }, needs_consent: true, needs_consent_reason: reason })
  return { ...row, review_block } as unknown as Listed
}

function fake(initial: Listed[]) {
  let rows = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier: 'desktop' as const,
    list: vi.fn(async () => rows),
    devMode: vi.fn(async () => true),
    review: vi.fn(async (): Promise<PendingView> => Promise.reject(new Error('not scripted'))),
    uninstall: vi.fn(async (_id: string) => undefined),
    setEnabled: vi.fn(async (): Promise<string[]> => []),
    iconUrl: vi.fn(async (): Promise<string | null> => null),
    onChanged: vi.fn((fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    }),
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst,
    becomes: (next: Listed[]) => {
      rows = next
    },
    changed: () => act(async () => listeners.forEach((l) => l())),
  }
}

const blocks = [
  { reason: 'id_changed', block: { reason: 'id_changed' }, says: /names a different plugin/i },
  { reason: 'requirements_unmet', block: { reason: 'needs_hew' }, says: /newer Hew/i },
  { reason: 'requirements_unmet', block: { reason: 'needs_plugin', names: ['com.example.dep'] }, says: /needs .*com\.example\.dep/i },
  // A change marked for something else that also cannot be accepted.
  { reason: 'permissions_changed', block: { reason: 'needs_plugin', names: ['com.example.dep'] }, says: /needs .*com\.example\.dep/i },
  { reason: 'command_name_taken', block: { reason: 'command_name_taken', name: 'com.example.dev.run' }, says: /com\.example\.dev\.run/ },
]

describe('a developer folder whose change cannot be accepted', () => {
  it.each(blocks)('$reason ($block.reason): the reason and Uninstall, no Review', async ({ reason, block, says }) => {
    const { inst } = fake([folder(reason, block)])
    mountSide({ installer: inst })
    const li = await rowOf('Dev')
    await waitFor(() => expect(li).toHaveTextContent(says))
    expect(within(li).queryByRole('button', { name: 'Review' })).toBeNull()
    const p = await selectPlugin('Dev')
    expect(p).toHaveTextContent(says)
    expect(within(p).queryByRole('button', { name: 'Review' })).toBeNull()
    expect(within(p).getByRole('button', { name: 'Uninstall' })).toBeEnabled()
  })

  it('offers Review again once the cause is gone, whatever the record still says', async () => {
    const f = fake([folder('requirements_unmet', { reason: 'needs_plugin', names: ['com.example.dep'] })])
    mountSide({ installer: f.inst })
    const p = await selectPlugin('Dev')
    expect(within(p).queryByRole('button', { name: 'Review' })).toBeNull()
    f.becomes([folder('requirements_unmet', null)])
    await f.changed()
    await waitFor(() => expect(within(p).getByRole('button', { name: 'Review' })).toBeEnabled())
  })

  it.each([
    ['no_review_pending', null],
    ['folder_id_changed', { reason: 'id_changed' }],
    ['dependency_missing', { reason: 'needs_plugin', names: ['com.example.dep'] }],
    ['command_name_taken', { reason: 'command_name_taken', name: 'com.example.dev.run' }],
    ['not_installed', null],
  ])('a Review that lost a race (%s) redraws the row and says nothing', async (refusal, block) => {
    const f = fake([folder('permissions_changed', null)])
    mountSide({ installer: f.inst })
    const p = await selectPlugin('Dev')
    const after = refusal === 'not_installed' ? [] : refusal === 'no_review_pending' ? [installedRow(DEV, 'Dev', { source: { kind: 'dir', path: '/home/me/dev' } })] : [folder('permissions_changed', block)]
    f.inst.review.mockImplementationOnce(async () => {
      f.becomes(after)
      throw new PluginError(refusal, 'raw text')
    })
    fireEvent.click(within(p).getByRole('button', { name: 'Review' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Review' })).toBeNull())
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('a review sheet that loses its hold disables Allow', async () => {
    const f = fake([folder('permissions_changed', null)])
    Object.assign(f.inst, { holdPending: vi.fn(async () => false), commit: vi.fn(async () => null) })
    f.inst.review.mockResolvedValueOnce({
      token: 'rev',
      consent: {
        id: DEV,
        name: 'Dev',
        version: '1.0.0',
        permissions: [],
        optional: [],
        warnings: [],
        on_startup: false,
        activation_reason: null,
        signer: null,
        unsigned: true,
        source: { kind: 'dir', path: '/home/me/dev' },
        replaces: null,
        update: null,
        review: true,
      },
    })
    mountSide({ installer: f.inst })
    fireEvent.click(within(await selectPlugin('Dev')).getByRole('button', { name: 'Review' }))
    const sheet = await screen.findByRole('dialog')
    await waitFor(() => expect(sheet).toHaveTextContent('This plugin changed while this was open. Choose it again.'))
    expect(within(sheet).getByRole('button', { name: 'Allow' })).toBeDisabled()
  })
})

describe('the request card expires', () => {
  const A = 'a'.repeat(32)
  const B = 'b'.repeat(32)
  const START = 1_700_000_000_000
  const request = (id: string, expires_at_ms: number): DevRequest => ({ id, path: `/home/me/${id[0]}`, expires_at_ms }) as unknown as DevRequest

  function card(waiting: DevRequest | null) {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: START })
    const changed = new Set<() => void>()
    const requests = new Set<(r: DevRequest | null) => void>()
    const inst = {
      tier: 'desktop' as const,
      devRequest: vi.fn(async () => waiting),
      dismissDevRequest: vi.fn(async (_id: string) => undefined),
      pickAndStage: vi.fn(async (): Promise<PendingView | null> => null),
      onChanged: vi.fn((fn: () => void) => {
        changed.add(fn)
        return () => void changed.delete(fn)
      }),
      onDevRequest: vi.fn((fn: (r: DevRequest | null) => void) => {
        requests.add(fn)
        return () => void requests.delete(fn)
      }),
    }
    render(<DevRequestNotice installer={inst as unknown as PluginInstaller} placement="window" />)
    return {
      inst,
      request: (r: DevRequest | null) => act(async () => requests.forEach((fn) => fn(r))),
      changed: () => act(async () => changed.forEach((c) => c())),
    }
  }
  const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))

  it('is gone at its expiry, without a press or a message', async () => {
    const f = card(request(A, START + 60_000))
    await screen.findByRole('region')
    await pass(55_000)
    expect(screen.getByRole('region')).toBeInTheDocument()
    await pass(10_000)
    expect(screen.queryByRole('region')).toBeNull()
    expect(f.inst.pickAndStage).not.toHaveBeenCalled()
    expect(f.inst.dismissDevRequest).not.toHaveBeenCalled()
    // A later look that still answers it does not bring it back.
    await f.changed()
    expect(screen.queryByRole('region')).toBeNull()
  })

  it('takes the expiry of the request on screen, one that came by event too', async () => {
    const f = card(null)
    await waitFor(() => expect(f.inst.onDevRequest).toHaveBeenCalled())
    await f.request(request(A, START + 60_000))
    await pass(30_000)
    await f.request(request(B, START + 300_000))
    await pass(60_000)
    expect(screen.getByRole('region')).toHaveTextContent('/home/me/b')
    await pass(220_000)
    expect(screen.queryByRole('region')).toBeNull()
  })

  it('a press that finds the request gone removes the card and says nothing', async () => {
    const f = card(request(A, START + 60_000))
    await screen.findByRole('region')
    f.inst.pickAndStage.mockRejectedValueOnce(new PluginError('request_gone', 'raw text'))
    f.inst.devRequest.mockResolvedValue(null)
    fireEvent.click(screen.getByRole('button', { name: 'Choose Folder…' }))
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull())
    expect(screen.queryByRole('status')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('the desktop installer passes the expiry on', async () => {
    const inst = makeDesktopInstaller({
      invoke: (async () => ({ id: A, path: '/home/me/a', expires_at_ms: START + 60_000 })) as never,
      listen: async () => () => undefined,
    })
    expect(await inst.devRequest!()).toEqual({ id: A, path: '/home/me/a', expires_at_ms: START + 60_000 })
  })
})
