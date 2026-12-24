// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// "Update to <version>" from the kept copy, when the kept version is above the
// installed one and the plugin list gives the card no button, on the web
// Plugins side (the Details page) and in Shop Mode.

import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRecord, installedRow, listedPlugin, offer } from './indexViewKit'
import { permissionText } from './permissionCopy'
import { PluginError } from './pluginError'
import { center, mountSide, openDetails, press, releaseKeys } from './pluginsSideKit'
import { ShopPluginManager } from './ShopPluginManager'
import type { IndexOffer, IndexView, Installed, Listed, PendingView, PluginInstaller, PluginManifest } from './types'
import type { WindowWarning } from './windowWarning'
import { ANY_WARNING, SOFT } from './windowWarningTestKit'

const build = vi.hoisted(() => ({ warning: 'soft' as string }))
vi.mock('./windowWarning', async (original) => ({
  ...(await original<typeof import('./windowWarning')>()),
  currentWindowWarning: () => build.warning as WindowWarning,
}))

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => {
  localStorage.clear()
  build.warning = 'soft'
})
afterEach(() => {
  releaseKeys()
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const ONE = 'com.example.one'
const TWO = 'com.example.two'
const KEPT = '2.0.0'
const UPDATE = `Update to ${KEPT}`
const ASK = `Update to ${KEPT}?`
const BLOCKED = `The Hew plugin list blocked version ${KEPT}.`

type Source = 'file' | 'index' | 'dir'
const SOURCES = {
  file: { kind: 'file', name: 'x.hewplugin' },
  index: { kind: 'index', id: ONE, url: 'github:acme/tools' },
  dir: { kind: 'dir', path: '/home/me/alpha' },
} as const

function one(over: { block?: unknown; source?: Source; kept?: string | null; record?: Partial<Installed> } = {}): Listed {
  const row = installedRow(
    ONE,
    'Alpha',
    { version: '1.0.0', source: SOURCES[over.source ?? 'file'], ...over.record },
    { kept_newer_version: over.kept === undefined ? KEPT : over.kept },
  )
  return { ...row, rollback_block: over.block ?? null } as unknown as Listed
}

/** A view whose list says `theOffer` of the installed plugin. */
const viewWith = (theOffer: IndexOffer | null, over: Partial<IndexView> = {}, previousBlocked = false): IndexView =>
  indexView({
    plugins: theOffer === null ? [] : [listedPlugin(ONE, 'Alpha', { offer: theOffer, shop: true })],
    installed: theOffer === null ? [] : [{ id: ONE, offer: theOffer, previousBlocked }],
    ...over,
  })

const keptRecord = (over: Partial<Installed> = {}) =>
  installedRecord(ONE, { version: KEPT, grant: ['model.read', 'clipboard'], ...over })
const keptManifest = (over: Partial<PluginManifest> = {}): PluginManifest => ({
  id: ONE,
  name: 'Alpha',
  version: KEPT,
  permissions: ['model.read', 'clipboard'],
  ...over,
})

function fake(
  initial: Listed[],
  { view, tier = 'web', manifest = keptManifest(), record = keptRecord() }: { view?: IndexView; tier?: 'web' | 'desktop'; manifest?: PluginManifest; record?: Installed } = {},
) {
  let rows = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier,
    list: vi.fn(async () => rows),
    setEnabled: vi.fn(async (): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (id: string, _shown?: string): Promise<Installed> => installedRecord(id)),
    iconUrl: vi.fn(async (): Promise<string | null> => null),
    onChanged: vi.fn((fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    }),
  }
  if (tier === 'web') Object.assign(inst, { previous: vi.fn(async () => ({ installed: record, manifest })) })
  if (view !== undefined) {
    Object.assign(inst, {
      indexView: async () => view,
      indexRefresh: async () => view,
      indexIcon: async () => null,
      stageIndex: vi.fn((): Promise<PendingView> => new Promise(() => {})),
    })
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst,
    set: (next: Listed[]) => {
      rows = next
      act(() => listeners.forEach((l) => l()))
    },
  }
}

/** Each surface: mounted, answering the element that holds the card. */
const surfaces = [
  {
    surface: 'the web Plugins side',
    open: async (inst: PluginInstaller): Promise<() => HTMLElement> => {
      mountSide({ installer: inst })
      await openDetails('Alpha')
      return center
    },
  },
  {
    surface: 'Shop Mode',
    open: async (inst: PluginInstaller): Promise<() => HTMLElement> => {
      render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={inst} />)
      const find = () => document.querySelector<HTMLElement>(`[data-plugin-row="${ONE}"]`)
      await waitFor(() => expect(find()).not.toBeNull())
      return () => find()!
    },
  },
]

const kept = (at: HTMLElement) => at.querySelector<HTMLButtonElement>(`[data-kept-update="${ONE}"]`)
const waitForKept = async (at: () => HTMLElement): Promise<HTMLButtonElement> => {
  await waitFor(() => expect(kept(at())).not.toBeNull())
  return kept(at())!
}
/** How often `line` is said on the card. */
const said = (at: HTMLElement, line: string): number => (at.textContent ?? '').split(line).length - 1

/** Lets the list view arrive. */
const settle = () => act(() => new Promise<void>((r) => setTimeout(r, 20)))

interface NoOfferCase {
  when: string
  view?: IndexView
  source?: Source
  line?: string
}

/** The plugin list gives the card no button. */
const noButton: NoOfferCase[] = [
  { when: 'the offer is Blocked', view: viewWith(offer('blocked', { reason: 'It deletes models.' })), line: 'It deletes models.' },
  {
    when: 'the offer is NeedsPlugin',
    view: viewWith(offer('needsPlugin', { version: '3.0.0', needsPlugins: [{ id: 'com.example.base', name: 'Base', range: '^1' }] })),
    line: 'Version 3.0.0 needs Base.',
  },
  { when: 'the offer is Current with a newer one', view: viewWith(offer('current', { newer: '3.0.0' })), line: 'Version 3.0.0 needs a newer Hew.' },
  { when: 'the offer is Unlisted', view: viewWith(offer('unlisted')), source: 'index', line: 'No longer on the Hew plugin list.' },
  { when: 'the offer is Current', view: viewWith(offer('current')) },
  { when: 'the list has no entry', view: viewWith(null) },
  { when: 'the list is off', view: viewWith(null, { state: 'off', fetchedAt: undefined }), source: 'index' },
  { when: 'nothing is cached', view: viewWith(null, { state: 'none', fetchedAt: undefined }), source: 'index' },
  { when: 'there is no plugin list at all' },
  { when: 'the row is a developer folder', view: viewWith(null), source: 'dir' },
]

const reasons = [
  { block: { reason: 'needs_hew' }, says: `Version ${KEPT} needs a newer Hew.` },
  { block: { reason: 'needs_plugin', names: ['com.example.dep'] }, says: `Version ${KEPT} needs com.example.dep.` },
  { block: { reason: 'command_name_taken', name: 'com.example.one.run' }, says: /Cannot update: command name .{0,2}com\.example\.one\.run.{0,2} is taken\./ },
  { block: { reason: 'dependency_cycle' }, says: 'Cannot update: its newer version and another plugin need each other.' },
  { block: { reason: 'blocked' }, says: BLOCKED },
]

describe.each(surfaces)('on $surface', ({ open }) => {
  describe.each(noButton)('when $when', ({ view, source, line }) => {
    it(`offers "${UPDATE}" from the kept copy, beside the list's line`, async () => {
      const { inst } = fake([one({ source })], { view })
      const at = await open(inst)
      const button = await waitForKept(at)
      expect(button).toHaveTextContent(UPDATE)
      expect(button).toBeEnabled()
      expect(within(at()).getAllByRole('button', { name: /^Update to/ })).toHaveLength(1)
      // RB-fix's "nothing to roll back to" stays true.
      expect(at().querySelector('[data-rollback]')).toBeNull()
      expect(within(at()).queryByRole('button', { name: /^Roll back/ })).toBeNull()
      if (line !== undefined) await waitFor(() => expect(at()).toHaveTextContent(line))
    })
  })

  it.each([
    ['Update, to a version above the kept one', offer('update', { version: '3.0.0' }), 'Update to 3.0.0'],
    ['Update, to a version below the kept one', offer('update', { version: '1.5.0' }), 'Update to 1.5.0'],
    ['Replace', offer('replace', { version: '1.5.0', reason: 'It deletes models.' }), 'Install 1.5.0'],
  ])("shows only the list's button when the offer is %s", async (_what, theOffer, name) => {
    const { inst } = fake([one()], { view: viewWith(theOffer) })
    const at = await open(inst)
    await waitFor(() => expect(within(at()).getByRole('button', { name })).toBeEnabled())
    expect(kept(at())).toBeNull()
    expect(within(at()).queryByRole('button', { name: UPDATE })).toBeNull()
  })

  it('has no button without a kept newer version', async () => {
    const { inst } = fake([one({ kept: null })], { view: viewWith(offer('current')) })
    const at = await open(inst)
    await settle()
    expect(kept(at())).toBeNull()
    expect(within(at()).queryByRole('button', { name: /^(Update to|Roll back)/ })).toBeNull()
  })

  it.each(reasons)('$block.reason disables it with the update wording', async ({ block, says }) => {
    const { inst } = fake([one({ block })], { view: viewWith(offer('current')) })
    const at = await open(inst)
    const button = await waitForKept(at)
    expect(button).toBeDisabled()
    expect(at()).toHaveTextContent(says)
    expect(at()).not.toHaveTextContent('Cannot roll back')
    fireEvent.click(button)
    expect(inst.rollback).not.toHaveBeenCalled()
  })

  it("the list's block of the kept version disables it and names the version", async () => {
    const { inst } = fake([one()], { view: viewWith(offer('current'), {}, true) })
    const at = await open(inst)
    await waitFor(() => expect(at()).toHaveTextContent(BLOCKED))
    expect(kept(at())).toBeDisabled()
  })

  it.each([
    ['needs a newer Hew', offer('current', { newer: KEPT }), { reason: 'needs_hew' }, `Version ${KEPT} needs a newer Hew.`],
    [
      'needs a plugin',
      offer('needsPlugin', { version: KEPT, needsPlugins: [{ id: 'com.example.dep', name: 'com.example.dep', range: '^1' }] }),
      { reason: 'needs_plugin', names: ['com.example.dep'] },
      `Version ${KEPT} needs com.example.dep.`,
    ],
  ])('says once that the version %s when the list line says it too', async (_what, theOffer, block, line) => {
    const { inst } = fake([one({ block })], { view: viewWith(theOffer) })
    const at = await open(inst)
    await waitForKept(at)
    await waitFor(() => expect(said(at(), line)).toBeGreaterThan(0))
    expect(said(at(), line)).toBe(1)
  })

  describe('the confirmation', () => {
    const ask = async (manifest = keptManifest()) => {
      const f = fake([one()], { view: viewWith(offer('current')), manifest })
      const at = await open(f.inst)
      fireEvent.click(await waitForKept(at))
      const group = await screen.findByRole('group', { name: ASK })
      // The question's keys are bound by an effect, which can still be
      // pending when the group is first found. A press before it is lost.
      await waitFor(() => expect(group).toHaveAttribute('data-settings-escape-child'))
      return { ...f, at, group }
    }

    it('is worded as an update and lists all the kept version will be able to do', async () => {
      const { inst, group } = await ask(keptManifest({ contributes: { windows: [{ id: 'w' }] } } as unknown as Partial<PluginManifest>))
      expect(group).toHaveTextContent(`Update to ${KEPT}? It will be able to:`)
      expect(group).not.toHaveTextContent('Go back')
      expect(group).toHaveTextContent(`ID: ${ONE}`)
      expect(group.querySelector('[data-consent="windows"]')).not.toBeNull()
      expect(within(group).getByText(SOFT)).toBeInTheDocument()
      expect(group).toHaveTextContent('Read the model')
      expect(group).toHaveTextContent('Read and write the clipboard')
      expect(within(group).getByRole('button', { name: 'Keep this version' })).toHaveFocus()
      expect(within(group).getByRole('button', { name: 'Update' })).toBeInTheDocument()
      expect(within(group).queryByRole('button', { name: 'Roll back' })).toBeNull()
      expect(inst.rollback).not.toHaveBeenCalled()
    })

    it('says nothing of windows for a plugin with none', async () => {
      const { group } = await ask()
      expect(group.querySelector('[data-consent="windows"]')).toBeNull()
      expect(group.textContent).not.toMatch(ANY_WARNING)
    })

    it('Enter does nothing; Escape keeps this version and returns the focus', async () => {
      const { inst, at } = await ask()
      press('Enter')
      expect(screen.getByRole('group', { name: ASK })).toBeInTheDocument()
      press('Escape')
      expect(screen.queryByRole('group', { name: ASK })).toBeNull()
      expect(kept(at())).toHaveFocus()
      expect(inst.rollback).not.toHaveBeenCalled()
    })

    it('Update swaps in the kept copy, by the roll back call', async () => {
      const { inst, group } = await ask()
      fireEvent.click(within(group).getByRole('button', { name: 'Update' }))
      await waitFor(() => expect(inst.rollback).toHaveBeenCalledWith(ONE, expect.any(String)))
      expect(screen.queryByRole('group', { name: ASK })).toBeNull()
    })

    it('is asked again when the plugin changed while it was open', async () => {
      const { inst, group, set } = await ask()
      inst.rollback.mockImplementationOnce(async () => {
        set([one({ record: { installed_at_ms: 3 } })])
        throw new PluginError('plugin_changed', 'raw text')
      })
      fireEvent.click(within(group).getByRole('button', { name: 'Update' }))
      await waitFor(() => expect(inst.rollback).toHaveBeenCalledTimes(1))
      await settle()
      expect(screen.getByRole('group', { name: ASK })).toBeInTheDocument()
    })
  })

  it('on the desktop the press goes to the shell, which asks', async () => {
    const { inst } = fake([one()], { tier: 'desktop', view: viewWith(offer('current')) })
    const at = await open(inst)
    fireEvent.click(await waitForKept(at))
    await waitFor(() => expect(inst.rollback).toHaveBeenCalledWith(ONE))
    expect(screen.queryByRole('group', { name: ASK })).toBeNull()
  })

  it('is disabled while the swap runs', async () => {
    const f = fake([one()], { tier: 'desktop', view: viewWith(offer('current')) })
    let finish: (record: Installed) => void = () => {}
    f.inst.rollback.mockImplementation(() => new Promise<Installed>((resolve) => (finish = resolve)))
    const at = await open(f.inst)
    fireEvent.click(await waitForKept(at))
    await waitFor(() => expect(f.inst.rollback).toHaveBeenCalledTimes(1))
    expect(kept(at())).toBeDisabled()
    await act(async () => finish(installedRecord(ONE)))
    await waitFor(() => expect(kept(at())).toBeEnabled())
  })
})

describe.each(surfaces)('what the swap question lists on $surface', ({ open }) => {
  // The swap gives back the kept record's grant and optional grants, so the
  // question lists those and nothing else, as the desktop's dialog does.
  const manifest = (version: string) =>
    keptManifest({ version, permissions: ['model.read', 'clipboard'], optionalPermissions: ['files', 'documents.save'] } as Partial<PluginManifest>)
  const granted = { grant: ['model.read'], optional_granted: ['files'] }
  const listed = [permissionText('model.read'), permissionText('files')]
  const lines = (group: HTMLElement) => [...group.querySelectorAll('li')].map((li) => li.textContent)

  it('for "Update to": the kept grant, with an optional permission revoked since', async () => {
    const { inst } = fake([one({ record: { grant: ['model.read'], optional_granted: [] } })], {
      view: viewWith(offer('current')),
      manifest: manifest(KEPT),
      record: keptRecord(granted),
    })
    const at = await open(inst)
    fireEvent.click(await waitForKept(at))
    expect(lines(await screen.findByRole('group', { name: ASK }))).toEqual(listed)
  })

  it('with an empty kept grant, says it has no permissions, not that it asks for none', async () => {
    const { inst } = fake([one({ record: { grant: [], optional_granted: [] } })], {
      view: viewWith(offer('current')),
      manifest: manifest(KEPT),
      record: keptRecord({ grant: [], optional_granted: [] }),
    })
    const at = await open(inst)
    fireEvent.click(await waitForKept(at))
    const group = await screen.findByRole('group', { name: ASK })
    expect(lines(group)).toEqual(['Nothing. It has no permissions.'])
    expect(group).not.toHaveTextContent('It asks for no permissions')
    expect(group).not.toHaveTextContent(permissionText('model.read'))
  })

  it('for Roll back: the kept grant, with an optional permission revoked since', async () => {
    const row = installedRow(
      ONE,
      'Alpha',
      { version: '2.0.0', source: SOURCES.file, grant: ['model.read'], optional_granted: [] },
      { previous_version: '1.0.0' },
    )
    const { inst } = fake([row], {
      view: viewWith(offer('current')),
      manifest: manifest('1.0.0'),
      record: keptRecord({ version: '1.0.0', ...granted }),
    })
    const at = await open(inst)
    await waitFor(() => expect(within(at()).getByRole('button', { name: 'Roll back to 1.0.0' })).toBeEnabled())
    fireEvent.click(within(at()).getByRole('button', { name: 'Roll back to 1.0.0' }))
    expect(lines(await screen.findByRole('group', { name: 'Go back to 1.0.0?' }))).toEqual(listed)
  })
})

describe('while another install is being prepared', () => {
  it('the kept copy button is held like any offer button', async () => {
    const two = installedRow(TWO, 'Beta', { source: { kind: 'file', name: 'b.hewplugin' } })
    const view = viewWith(offer('current'))
    const beta = offer('update', { version: '3.0.0' })
    view.plugins.push(listedPlugin(TWO, 'Beta', { offer: beta, shop: true }))
    view.installed.push({ id: TWO, offer: beta, previousBlocked: false })
    const { inst } = fake([one(), two], { view })
    render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={inst} />)
    const at = () => document.querySelector<HTMLElement>(`[data-plugin-row="${ONE}"]`)!
    await waitFor(() => expect(at()).not.toBeNull())
    const button = await waitForKept(at)
    fireEvent.click(await screen.findByRole('button', { name: 'Update to 3.0.0' }))
    await waitFor(() => expect(button).toBeDisabled())
  })
})
