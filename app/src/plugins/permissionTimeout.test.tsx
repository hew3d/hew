// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The permission question closes at its timeout. The host cancels it through
 * the `AbortSignal` it hands the grant decider (`hostCore.test.ts` holds the
 * host's side); here is what each decider does with the cancel. Web: the
 * sheet leaves the page and nothing is written. Desktop: the request carries
 * a token and the cancel names it to the shell, which closes the dialog or,
 * where it cannot, ignores the late answer (`plugins.rs` holds that side).
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, configure, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { webGrantDecider } from './grantSheet'
import { desktopStoreAccess, storeGrantDecider } from './storeAccess'
import type { Installed, Listed } from './types'

const web = vi.hoisted(() => ({ installer: null as unknown }))
vi.mock('./installer', async (original) => ({
  ...(await original<typeof import('./installer')>()),
  pluginInstaller: () => web.installer,
}))

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
// A loaded machine can be slow to render the first sheet.
configure({ asyncUtilTimeout: 5000 })
afterEach(async () => {
  // A sheet a failed test left open would refuse every later question.
  for (const sheet of screen.queryAllByRole('dialog')) {
    fireEvent.click(within(sheet).getByRole('button', { name: 'Cancel' }))
  }
  await turn()
  cleanup()
})

const ID = 'com.example.one'
const TOKEN = /^[0-9a-f]{32}$/

function record(over: Partial<Installed> = {}): Installed {
  return {
    schema: 1,
    id: ID,
    version: '1.0.0',
    source: { kind: 'file', name: 'x.hewplugin' },
    installed_at_ms: 1,
    grant: ['model.read'],
    optional_granted: [],
    enabled: true,
    startup_allowed: true,
    data_version: 1,
    ...over,
  }
}

function listed(r: Installed): Listed {
  return { kind: 'installed', installed: r, manifest: { id: r.id, name: 'One', version: r.version, permissions: ['model.read'], optionalPermissions: ['files', 'view'] }, previous_version: null }
}

function gate<T = void>(): { promise: Promise<T>; open(value: T): void } {
  let open!: (value: T) => void
  const promise = new Promise<T>((r) => (open = r))
  return { promise, open }
}

const turn = (ms = 30): Promise<void> => new Promise((r) => setTimeout(r, ms))

/** What a decision came to: it must settle once cancelled, and never as a
 *  yes. Whether it resolves `declined` or rejects is the decider's choice. */
function outcomeOf(p: Promise<'granted' | 'declined'>): Promise<'granted' | 'declined' | 'rejected' | 'still open'> {
  return Promise.race([
    p.then(
      (o) => o,
      () => 'rejected' as const,
    ),
    turn(1_000).then(() => 'still open' as const),
  ])
}

describe('a cancelled question on the web', () => {
  function webInstaller() {
    let current = record()
    const inst = {
      tier: 'web' as const,
      list: vi.fn(async () => [listed(current)]),
      setGrant: vi.fn(async (_id: string, grant: string[], optional: string[]) => {
        current = { ...current, grant, optional_granted: optional }
        return current
      }),
      grantLines: vi.fn(async () => ({ added: [{ name: 'files', text: 'Ask you to pick files, and save files you choose' }], warnings: [] })),
    }
    web.installer = inst
    return inst
  }

  it('unmounts the sheet, writes nothing, and settles without a yes', async () => {
    const inst = webInstaller()
    const cancel = new AbortController()
    const answer = webGrantDecider.decide(ID, ['files'], cancel.signal)
    answer.catch(() => undefined)
    await screen.findByRole('dialog')
    const before = document.body.childElementCount
    cancel.abort()
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    // The sheet's own box goes too.
    expect(document.body.childElementCount).toBeLessThan(before)
    expect(await outcomeOf(answer)).not.toBe('granted')
    expect(await outcomeOf(answer)).not.toBe('still open')
    expect(inst.setGrant).not.toHaveBeenCalled()
  })

  it('takes no late Allow from the button the person was looking at', async () => {
    const inst = webInstaller()
    const cancel = new AbortController()
    const answer = webGrantDecider.decide(ID, ['files'], cancel.signal)
    answer.catch(() => undefined)
    const allow = within(await screen.findByRole('dialog')).getByRole('button', { name: 'Allow' })
    cancel.abort()
    fireEvent.click(allow)
    await turn()
    expect(inst.setGrant).not.toHaveBeenCalled()
    expect(await outcomeOf(answer)).not.toBe('granted')
  })

  it('writes nothing when the cancel lands between Allow and the write', async () => {
    const inst = webInstaller()
    const cancel = new AbortController()
    const answer = webGrantDecider.decide(ID, ['files'], cancel.signal)
    answer.catch(() => undefined)
    const allow = within(await screen.findByRole('dialog')).getByRole('button', { name: 'Allow' })
    // The record is read again after Allow; hold that read and cancel in it.
    const reread = gate()
    const read = inst.list.getMockImplementation()!
    inst.list.mockImplementationOnce(async () => {
      await reread.promise
      return read()
    })
    const reads = inst.list.mock.calls.length
    fireEvent.click(allow)
    await waitFor(() => expect(inst.list.mock.calls.length).toBeGreaterThan(reads))
    cancel.abort()
    reread.open()
    expect(await outcomeOf(answer)).not.toBe('granted')
    await turn()
    expect(inst.setGrant).not.toHaveBeenCalled()
  })

  it('shows no sheet for a question cancelled while its lines were being read', async () => {
    const inst = webInstaller()
    const lines = gate()
    const read = inst.grantLines.getMockImplementation()!
    inst.grantLines.mockImplementationOnce(async () => {
      await lines.promise
      return read()
    })
    const cancel = new AbortController()
    const answer = webGrantDecider.decide(ID, ['files'], cancel.signal)
    answer.catch(() => undefined)
    await waitFor(() => expect(inst.grantLines).toHaveBeenCalled())
    cancel.abort()
    lines.open()
    expect(['declined', 'rejected']).toContain(await outcomeOf(answer))
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(inst.setGrant).not.toHaveBeenCalled()
  })

  it('shows no sheet for a question already cancelled', async () => {
    const inst = webInstaller()
    const cancel = new AbortController()
    cancel.abort()
    expect(['declined', 'rejected']).toContain(await outcomeOf(webGrantDecider.decide(ID, ['files'], cancel.signal)))
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(inst.setGrant).not.toHaveBeenCalled()
  })

  it('leaves the next question free to open, and a later cancel of the old one does not close it', async () => {
    const inst = webInstaller()
    const first = new AbortController()
    const old = webGrantDecider.decide(ID, ['files'], first.signal)
    old.catch(() => undefined)
    await screen.findByRole('dialog')
    first.abort()
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    await outcomeOf(old)
    const next = webGrantDecider.decide(ID, ['view'], new AbortController().signal)
    next.catch(() => undefined)
    await screen.findByRole('dialog')
    first.abort()
    await turn()
    fireEvent.click(screen.getByRole('button', { name: 'Allow' }))
    expect(await next).toBe('granted')
    expect(inst.setGrant).toHaveBeenCalledTimes(1)
    expect(inst.setGrant).toHaveBeenCalledWith(ID, ['model.read'], ['view'])
  })
})

describe('a cancelled question on the desktop', () => {
  /** The shell: `plugin_set_grant` waits on `answer`, as the dialog does. */
  function shell() {
    const calls: [string, Record<string, unknown> | undefined][] = []
    const answers: ReturnType<typeof gate<Installed>>[] = []
    const list = gate()
    let holdList = false
    let cancelFails = false
    const invoke = (async (command: string, args?: Record<string, unknown>) => {
      calls.push([command, args])
      if (command === 'plugin_list') {
        if (holdList) await list.promise
        return [listed(record())]
      }
      if (command === 'plugin_set_grant') {
        const answer = gate<Installed>()
        answers.push(answer)
        return answer.promise
      }
      if (command === 'plugin_cancel_confirm') {
        if (cancelFails) throw new Error('window_not_allowed: no')
        return undefined
      }
      throw new Error(`unexpected command ${command}`)
    }) as Parameters<typeof desktopStoreAccess>[0] & object
    const decider = storeGrantDecider(desktopStoreAccess(invoke))!
    const of = (command: string) => calls.filter(([c]) => c === command).map(([, a]) => a)
    return {
      decider,
      of,
      answers,
      list,
      holdList: () => (holdList = true),
      failCancel: () => (cancelFails = true),
    }
  }

  it('sends the request with a token, and names that token to the shell when cancelled', async () => {
    const s = shell()
    const cancel = new AbortController()
    const answer = s.decider.decide(ID, ['files'], cancel.signal)
    await vi.waitFor(() => expect(s.answers).toHaveLength(1))
    const [sent] = s.of('plugin_set_grant')
    expect(sent).toEqual({ id: ID, grant: ['model.read'], optional: ['files'], requestToken: expect.stringMatching(TOKEN) })
    expect(s.of('plugin_cancel_confirm')).toEqual([])
    cancel.abort()
    await vi.waitFor(() => expect(s.of('plugin_cancel_confirm')).toEqual([{ requestToken: sent!.requestToken }]))
    // The shell answers a cancelled request with the record unchanged.
    s.answers[0].open(record())
    expect(['declined', 'rejected']).toContain(await outcomeOf(answer))
    expect(s.of('plugin_set_grant')).toHaveLength(1)
    expect(s.of('plugin_cancel_confirm')).toHaveLength(1)
  })

  it('uses a new token for each request', async () => {
    const s = shell()
    for (const n of [0, 1]) {
      const answer = s.decider.decide(ID, ['files'], new AbortController().signal)
      await vi.waitFor(() => expect(s.answers).toHaveLength(n + 1))
      s.answers[n].open(record())
      await answer
    }
    const [a, b] = s.of('plugin_set_grant')
    expect(a!.requestToken).toMatch(TOKEN)
    expect(b!.requestToken).toMatch(TOKEN)
    expect(a!.requestToken).not.toBe(b!.requestToken)
  })

  it('cancels nothing once the request was answered', async () => {
    const s = shell()
    const cancel = new AbortController()
    const answer = s.decider.decide(ID, ['files'], cancel.signal)
    await vi.waitFor(() => expect(s.answers).toHaveLength(1))
    s.answers[0].open(record({ optional_granted: ['files'] }))
    expect(await answer).toBe('granted')
    cancel.abort()
    await turn()
    expect(s.of('plugin_cancel_confirm')).toEqual([])
  })

  it('asks the shell nothing for a question cancelled before it was sent', async () => {
    const s = shell()
    s.holdList()
    const cancel = new AbortController()
    const answer = s.decider.decide(ID, ['files'], cancel.signal)
    await vi.waitFor(() => expect(s.of('plugin_list')).toHaveLength(1))
    cancel.abort()
    s.list.open()
    expect(['declined', 'rejected']).toContain(await outcomeOf(answer))
    expect(s.of('plugin_set_grant')).toEqual([])
  })

  it('survives a cancel the shell refuses', async () => {
    const s = shell()
    s.failCancel()
    const cancel = new AbortController()
    const answer = s.decider.decide(ID, ['files'], cancel.signal)
    await vi.waitFor(() => expect(s.answers).toHaveLength(1))
    cancel.abort()
    await vi.waitFor(() => expect(s.of('plugin_cancel_confirm')).toHaveLength(1))
    s.answers[0].open(record())
    expect(['declined', 'rejected']).toContain(await outcomeOf(answer))
    // An unhandled rejection from the cancel would fail the run.
    await turn()
  })
})

describe('the cancel command is a preview-only shell command', () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')

  it('is listed with the plugin loader’s shell commands', () => {
    const registry = JSON.parse(readFileSync(join(root, 'preview-features.json'), 'utf8')) as { features: { id: string; loader?: { shellCommands: string[] } }[] }
    expect(registry.features.find((f) => f.id === 'plugins')?.loader?.shellCommands).toContain('plugin_cancel_confirm')
  })

  it('is registered only in a preview shell', () => {
    const lines = readFileSync(join(root, 'shells/tauri/src-tauri/src/main.rs'), 'utf8')
      .split('\n')
      .map((l) => l.trim())
    const at = lines.indexOf('preview_only::plugins::plugin_cancel_confirm,')
    expect(at).toBeGreaterThan(0)
    expect(lines[at - 1]).toBe('#[cfg(hew_preview)]')
  })
})
