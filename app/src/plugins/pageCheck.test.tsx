/**
 * The developer-mode check of a plugin window's page. A window loads nothing
 * from outside its package, so in developer mode the Plugins side reads each
 * window's HTML, finds what points outside with `DOMParser`, and keeps it
 * with the plugin's other developer problems (`devProblems.ts`).
 *
 * On the desktop, developer mode is the shell's switch. The web has no such
 * switch (chosen here): there a folder copied in with "From folder…" is
 * checked, and a package file is not.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { devProblems, pageProblems, pruneDevProblems, seedDevProblems, setPageProblems, watchDevProblems } from './devProblems'
import { checkPluginPage } from './pageCheck'
import type { Installed, Listed, PluginInstaller } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const page = (inner: string): string => `<!doctype html><html><head></head><body>${inner}</body></html>`

describe('checkPluginPage', () => {
  it.each([
    ['a script', '<script src="https://cdn.example.com/a.js"></script>', 'https://cdn.example.com/a.js'],
    ['a stylesheet', '<link rel="stylesheet" href="http://cdn.example.com/a.css">', 'http://cdn.example.com/a.css'],
    ['a protocol-relative image', '<img src="//cdn.example.com/a.png">', '//cdn.example.com/a.png'],
    ['a frame', '<iframe src="https://example.com/frame"></iframe>', 'https://example.com/frame'],
    ['a preconnect hint', '<link rel="preconnect" href="https://api.example.com">', 'https://api.example.com'],
    ['a url() in a style element', '<style>b { background: url("https://example.com/bg.png") }</style>', 'https://example.com/bg.png'],
    ['an @import', "<style>@import 'https://example.com/all.css';</style>", 'https://example.com/all.css'],
  ])('reports %s', (_, html, reference) => {
    expect(checkPluginPage(page(html))).toEqual([reference])
  })

  it('reports each reference once', () => {
    const found = checkPluginPage(page('<img src="https://a.example/x.png"><img src="https://a.example/x.png"><script src="https://b.example/y.js"></script>'))
    expect([...found].sort()).toEqual(['https://a.example/x.png', 'https://b.example/y.js'])
  })

  it('says nothing of package files, data: URIs, links to follow, text or comments', () => {
    const html = page(
      '<script src="app.js"></script><link rel="stylesheet" href="./css/a.css"><img src="data:image/png;base64,AA==">' +
        '<style>b { background: url(img/bg.png) }</style><a href="https://example.com/help">Help</a>' +
        '<p>See https://example.com</p><!-- <script src="https://example.com/old.js"></script> -->',
    )
    expect(checkPluginPage(html)).toEqual([])
  })

  it('runs and loads nothing while it looks', () => {
    const marker = globalThis as { __pageRan?: boolean }
    const append = vi.spyOn(document.body, 'appendChild')
    checkPluginPage(page('<script>globalThis.__pageRan = true</script><img src="x" onerror="globalThis.__pageRan = true">'))
    expect(marker.__pageRan).toBeUndefined()
    expect(append).not.toHaveBeenCalled()
    append.mockRestore()
  })
})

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

describe('developer problems from the page check', () => {
  it('are kept beside the folder watcher’s, which a list cannot clear, and go with the plugin', () => {
    const { inst } = fake('desktop', true, [], {})
    const heard = vi.fn()
    const stop = watchDevProblems(inst, heard)
    setPageProblems(inst, ID, [REMOTE])
    expect(pageProblems(inst)).toEqual({ [ID]: [REMOTE] })
    expect(heard).toHaveBeenCalledTimes(1)
    setPageProblems(inst, ID, [REMOTE])
    expect(heard).toHaveBeenCalledTimes(1)
    // The list's `dev_problem: null` is about the watcher only.
    seedDevProblems(inst, [{ ...row(), dev_problem: null } as Listed])
    expect(pageProblems(inst)).toEqual({ [ID]: [REMOTE] })
    expect(devProblems(inst)).toEqual({})
    pruneDevProblems(inst, [])
    expect(pageProblems(inst)).toEqual({})
    stop()
  })

  it('an empty report clears the plugin’s entry', () => {
    const { inst } = fake('desktop', true, [], {})
    setPageProblems(inst, ID, [REMOTE])
    setPageProblems(inst, ID, [])
    expect(pageProblems(inst)).toEqual({})
  })
})
