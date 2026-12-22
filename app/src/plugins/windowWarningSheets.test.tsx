// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// The plugin-window warning on every sheet and card that lists what a plugin
// will be able to do, for each answer of the build table.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { RollbackConfirm, TurnOnSheet } from './confirmSheets'
import { ConsentSheet } from './ConsentSheet'
import { indexView, installedRecord, installedRow, listedPlugin } from './indexViewKit'
import { center, mountSide, openDetails, pane, releaseKeys, selectPlugin, sideRow } from './pluginsSideKit'
import type { ConsentPayload, Listed, PluginInstaller, UpdateDiff } from './types'
import type { WindowWarning } from './windowWarning'
import { ANY_WARNING, FIRM, FIRM_SHORT, SOFT, SOFT_SHORT } from './windowWarningTestKit'

const build = vi.hoisted(() => ({ warning: 'soft' as string }))
vi.mock('./windowWarning', async (original) => ({
  ...(await original<typeof import('./windowWarning')>()),
  currentWindowWarning: () => build.warning,
}))

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  releaseKeys()
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const OUTCOMES: { warning: WindowWarning; long: string | null; short: string | null }[] = [
  { warning: 'firm', long: FIRM, short: FIRM_SHORT },
  { warning: 'soft', long: SOFT, short: SOFT_SHORT },
  { warning: 'none', long: null, short: null },
]

const base: ConsentPayload = {
  id: 'com.example.x',
  name: 'Parts Lister',
  version: '1.2.0',
  permissions: [],
  optional: [],
  warnings: ['window_can_send'],
  on_startup: false,
  shows_windows: true,
  activation_reason: null,
  signer: null,
  unsigned: true,
  source: { kind: 'file', name: 'parts.hewplugin' },
  replaces: null,
  update: null,
}

const diff = (windows_newly: boolean): UpdateDiff => ({
  from_version: '1.0.0',
  added: [],
  new_optional: [],
  removed: [],
  removed_optional: [],
  startup_newly: false,
  windows_newly,
})

const sheet = (over: Partial<ConsentPayload> = {}, props: Partial<Parameters<typeof ConsentSheet>[0]> = {}) => {
  render(<ConsentSheet consent={{ ...base, ...over }} onInstall={() => {}} onCancel={() => {}} {...props} />)
  return screen.getByRole('dialog')
}

const box = (root: HTMLElement) => within(root).queryByRole('group', { name: 'Warnings from Hew' })

/** The long form sits in "Warnings from Hew", once; or nothing does. */
function expectInBox(root: HTMLElement, long: string | null): void {
  if (long === null) {
    expect(root.textContent).not.toMatch(ANY_WARNING)
    expect(box(root)).toBeNull()
    return
  }
  expect(box(root)).not.toBeNull()
  expect(within(box(root)!).getByText(long)).toBeInTheDocument()
  expect(root.textContent).not.toContain('window_can_send')
}

const installs: [string, Partial<ConsentPayload>][] = [
  ['the install sheet, from a file', {}],
  ['the install sheet, from a folder copied in', { source: { kind: 'file', name: 'parts', origin: 'folder' } }],
  ['the install sheet, from the list', { source: { kind: 'index', id: 'com.example.x', url: 'github:acme/tools' }, listed: 'github:acme/tools', unsigned: false }],
  ['the first install sheet of a developer folder', { source: { kind: 'dir', path: '/home/me/plugin' } }],
  ['the update sheet', { replaces: { name: 'Parts Lister', version: '1.0.0' }, update: diff(false) }],
  ['"Install again"', { replaces: { name: 'Parts Lister', version: '1.2.0' }, update: { ...diff(false), from_version: '1.2.0' } }],
]

describe.each(OUTCOMES)('the sheets when the build answers $warning', ({ warning, long }) => {
  beforeEach(() => void (build.warning = warning))

  it.each(installs)('%s', (_name, over) => {
    expectInBox(sheet(over), long)
  })

  it('an update that brings the first window lists it under "New since"', () => {
    const dialog = sheet({ replaces: { name: 'Parts Lister', version: '1.0.0' }, update: diff(true) })
    if (long === null) {
      expect(dialog.textContent).not.toMatch(ANY_WARNING)
      return
    }
    const heading = within(dialog).getByRole('heading', { name: 'New since 1.0.0' })
    const headings = within(dialog).getAllByRole('heading')
    const next = headings[headings.indexOf(heading) + 1]
    const after = (a: Node, b: Node) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
    const listed = within(dialog)
      .getAllByText(long)
      .some((line) => after(heading, line) && (next === undefined || after(line, next)))
    expect(listed).toBe(true)
    expect(within(dialog).queryByText('It asks for nothing new.')).toBeNull()
  })

  it('"Allow more for this plugin?"', () => {
    const dialog = sheet({ warnings: [] }, { grant: { added: [{ name: 'files', text: '' }], warnings: ['window_can_send'] } })
    expectInBox(dialog, long)
  })

  it('"Allow this plugin\'s changes?" when the change adds the first window', () => {
    const dialog = sheet({ review: true, source: { kind: 'dir', path: '/home/me/plugin' }, replaces: { name: 'Parts Lister', version: '1.2.0' }, update: diff(true) })
    if (long === null) expect(dialog.textContent).not.toMatch(ANY_WARNING)
    else {
      expect(within(dialog).getAllByText(long).length).toBeGreaterThan(0)
      expect(dialog.textContent).not.toContain('window_can_send')
    }
  })

  it('"Turn on this plugin?"', () => {
    render(<TurnOnSheet id="com.example.x" name="Parts Lister" lines={[]} showsWindows onAccept={() => {}} onCancel={() => {}} />)
    expectInBox(screen.getByRole('dialog'), long)
  })

  it('the roll back confirmation', () => {
    render(<RollbackConfirm id="com.example.x" version="1.0.0" lines={[]} showsWindows onKeep={() => {}} onRollBack={() => {}} />)
    expectInBox(screen.getByRole('group', { name: 'Go back to 1.0.0?' }), long)
  })
})

describe('where the sheets say nothing', () => {
  beforeEach(() => void (build.warning = 'firm'))

  it('a plugin with no window', () => {
    expect(sheet({ warnings: [], shows_windows: false }).textContent).not.toMatch(ANY_WARNING)
  })

  it('a saved edit to a developer folder that already had a window', () => {
    const dialog = sheet({ review: true, source: { kind: 'dir', path: '/home/me/plugin' }, replaces: { name: 'Parts Lister', version: '1.2.0' }, update: diff(false) })
    expect(dialog.textContent).not.toMatch(ANY_WARNING)
  })

  it('turning on and rolling back to a version with no window', () => {
    render(<TurnOnSheet id="com.example.x" name="Parts Lister" lines={[]} showsWindows={false} onAccept={() => {}} onCancel={() => {}} />)
    render(<RollbackConfirm id="com.example.x" version="1.0.0" lines={[]} showsWindows={false} onKeep={() => {}} onRollBack={() => {}} />)
    expect(document.body.textContent).not.toMatch(ANY_WARNING)
  })
})

const WINDOWED = 'com.example.windowed'

/** An installer with one installed plugin and one listed one. */
function installer(rows: Listed[], listed = [listedPlugin(WINDOWED, 'Alpha', { warnings: ['window_can_send'] })]): PluginInstaller {
  const view = indexView({ plugins: listed })
  return {
    tier: 'web',
    list: async () => rows,
    setEnabled: async () => [],
    uninstall: async () => undefined,
    rollback: async (id: string) => installedRecord(id),
    iconUrl: async () => null,
    onChanged: () => () => undefined,
    indexView: async () => view,
    indexRefresh: async () => view,
    indexIcon: async () => null,
  } as unknown as PluginInstaller
}

function row(windows: boolean): Listed {
  const r = installedRow(WINDOWED, 'Alpha') as Extract<Listed, { kind: 'installed' }>
  return { ...r, manifest: { ...r.manifest, contributes: windows ? { windows: [{ id: 'main', title: 'Main', html: 'window.html' }] } : {} } }
}

describe.each(OUTCOMES)('the standing lines when the build answers $warning', ({ warning, short }) => {
  beforeEach(() => void (build.warning = warning))

  const expectShort = (root: HTMLElement) => {
    expect(root.textContent).not.toContain('window_can_send')
    if (short === null) expect(root.textContent).not.toMatch(ANY_WARNING)
    else expect(within(root).getByText(short)).toBeInTheDocument()
  }

  it("the Overview of an installed plugin's Details", async () => {
    mountSide({ installer: installer([row(true)], []) })
    const details = await openDetails('Alpha')
    await within(details).findByRole('heading', { name: 'What it can do' })
    expectShort(details)
  })

  it("the Library's installed pane, under What it can do", async () => {
    mountSide({ installer: installer([row(true)], []) })
    const p = await selectPlugin('Alpha')
    await within(p).findByRole('heading', { name: 'What it can do' })
    expectShort(p)
  })

  it("a listed plugin's card and detail, before Install is pressed", async () => {
    mountSide({ installer: installer([]) })
    fireEvent.click(sideRow('Hew plugin list'))
    const card = await vi.waitFor(() => {
      const found = center().querySelector<HTMLElement>(`[data-plugin-listed="${WINDOWED}"]`)
      expect(found).not.toBeNull()
      return found!
    })
    expectShort(card)
    fireEvent.click(card)
    expectShort(pane())
  })
})

describe('the Overview of a plugin with no window', () => {
  it('has no standing line', async () => {
    build.warning = 'firm'
    mountSide({ installer: installer([row(false)], []) })
    const details = await openDetails('Alpha')
    await within(details).findByRole('heading', { name: 'What it can do' })
    expect(details.textContent).not.toMatch(ANY_WARNING)
  })
})

describe('the installed pane of a plugin with no window', () => {
  it('has no standing line', async () => {
    build.warning = 'firm'
    mountSide({ installer: installer([row(false)], []) })
    const p = await selectPlugin('Alpha')
    await within(p).findByRole('heading', { name: 'What it can do' })
    expect(p.textContent).not.toMatch(ANY_WARNING)
  })
})
