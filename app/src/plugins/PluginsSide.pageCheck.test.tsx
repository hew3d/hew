// The window-page check of `pageCheck.test.tsx` as the Plugins side shows it.
// `checkPluginPage` and the problem store keep their own tests there.

import { screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { pageProblems } from './devProblems'
import { mountSide, releaseKeys, selectPlugin } from './pluginsSideKit'
import type { Installed, Listed, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => releaseKeys())

const page = (inner: string): string => `<!doctype html><html><head></head><body>${inner}</body></html>`

const ID = 'com.example.dev'

function installed(over: Partial<Installed> = {}): Installed {
  return {
    schema: 1,
    id: ID,
    version: '1.0.0',
    source: { kind: 'dir', path: '/home/me/dev' },
    installed_at_ms: 1,
    grant: [],
    optional_granted: [],
    enabled: true,
    startup_allowed: false,
    data_version: 1,
    signer: null,
    ...over,
  }
}

const row = (over: Partial<Installed> = {}): Listed => ({
  kind: 'installed',
  installed: installed(over),
  manifest: {
    id: ID,
    name: 'Dev',
    version: over.version ?? '1.0.0',
    permissions: [],
    contributes: { windows: [{ id: 'main', title: 'Main', html: 'ui/index.html' }, { id: 'options', title: 'Options', html: 'ui/options.html' }] },
  },
  previous_version: null,
})

function fake(tier: 'desktop' | 'web', devMode: boolean | null, rows: Listed[], pages: Record<string, string>) {
  let current = rows
  const listeners = new Set<() => void>()
  const readFile = vi.fn(async (_id: string, rel: string): Promise<ArrayBuffer> => {
    const text = pages[rel]
    if (text === undefined) throw new Error('missing')
    return new TextEncoder().encode(text).buffer as ArrayBuffer
  })
  const inst = {
    tier,
    list: vi.fn(async () => current),
    iconUrl: vi.fn(async () => null),
    readFile,
    ...(devMode === null ? {} : { devMode: vi.fn(async () => devMode) }),
    onChanged: (fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    },
  } as unknown as PluginInstaller
  return {
    inst,
    readFile,
    set: (next: Listed[]) => {
      current = next
      listeners.forEach((l) => l())
    },
  }
}

const REMOTE = 'https://cdn.example.com/lib.js'
const bad = { 'ui/index.html': page(`<script src="${REMOTE}"></script>`), 'ui/options.html': page('<img src="icon.png">') }
const good = { 'ui/index.html': page('<script src="lib.js"></script>'), 'ui/options.html': page('') }

describe('the Plugins side checks window pages', () => {
  it('in developer mode on the desktop: reads each window page and shows what points outside', async () => {
    const { inst, readFile } = fake('desktop', true, [row()], bad)
    mountSide({ installer: inst })
    const p = await selectPlugin('Dev')
    expect(await within(p).findByText(REMOTE, { exact: false })).toBeInTheDocument()
    expect(p.querySelector('[data-plugin-page-problems]')).not.toBeNull()
    expect(readFile.mock.calls.map((c) => c[1]).sort()).toEqual(['ui/index.html', 'ui/options.html'])
    expect(pageProblems(inst)).toEqual({ [ID]: [REMOTE] })
  })

  it('with developer mode off, reads nothing and reports nothing', async () => {
    const { inst, readFile } = fake('desktop', false, [row({ source: { kind: 'file', name: 'dev.hewplugin' } })], bad)
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    await new Promise((r) => setTimeout(r, 20))
    expect(readFile).not.toHaveBeenCalled()
    expect(screen.queryByText(REMOTE, { exact: false })).toBeNull()
  })

  it('on the web, checks a folder copied in', async () => {
    const { inst } = fake('web', null, [row({ source: { kind: 'file', name: 'my-plugin', origin: 'folder' } })], bad)
    mountSide({ installer: inst })
    const p = await selectPlugin('Dev')
    expect(await within(p).findByText(REMOTE, { exact: false })).toBeInTheDocument()
    expect(p.querySelector('[data-plugin-page-problems]')).not.toBeNull()
  })

  it('on the web, leaves a package file alone', async () => {
    const { inst, readFile } = fake('web', null, [row({ source: { kind: 'file', name: 'dev.hewplugin' } })], bad)
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    await new Promise((r) => setTimeout(r, 20))
    expect(readFile).not.toHaveBeenCalled()
  })

  it('checks again when the plugin changes, and a fixed page clears the report', async () => {
    const pages: Record<string, string> = { ...bad }
    const { inst, set } = fake('desktop', true, [row()], pages)
    mountSide({ installer: inst })
    const p = await selectPlugin('Dev')
    await within(p).findByText(REMOTE, { exact: false })
    Object.assign(pages, good)
    set([row({ version: '1.0.1' })])
    await waitFor(() => expect(screen.queryByText(REMOTE, { exact: false })).toBeNull())
    expect(pageProblems(inst)).toEqual({})
  })

  it('a page that cannot be read is not a crash', async () => {
    const { inst } = fake('desktop', true, [row()], { 'ui/index.html': bad['ui/index.html'] })
    mountSide({ installer: inst })
    const p = await selectPlugin('Dev')
    expect(await within(p).findByText(REMOTE, { exact: false })).toBeInTheDocument()
    expect(p.querySelector('[data-plugin-page-problems]')).not.toBeNull()
  })
})
