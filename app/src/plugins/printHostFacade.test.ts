// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * The facade copies the manifest's page sets field by field, so a field it
 * does not copy is silently lost on the way to the store
 * (docs/design/plugins/impl/M5-FOLLOWUP-PLAN.md P17): `orientation` on a set
 * and `limits` on a select choice.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createContributionStore, type ContributedPlugin } from './contributionStore'
import { createPrintHostFacade } from './printHostFacade'
import { createPluginPrintStore } from './printStore'
import { flush, LINE_PAGE, ok } from './printStoreFake'
import { setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import type { PrintPageContribution } from './types'

const LIMITS = { start: { min: 2, max: 16 } }

const LABELS = {
  id: 'labels',
  label: 'Labels',
  count: 'labels.count',
  page: 'labels.page',
  area: 'paper',
  orientation: 'portrait',
  options: [
    { id: 'columns', kind: 'select', label: 'Columns', default: '2', choices: [{ value: '2', label: 'Two', limits: LIMITS }, { value: '3', label: 'Three' }] },
    { id: 'start', kind: 'number', label: 'Start', default: 20, min: 1, max: 24 },
  ],
} as unknown as PrintPageContribution

const plugin = (id: string, name: string, pages: PrintPageContribution[]): ContributedPlugin => ({
  id,
  manifest: { id, name, version: '1.0.0', contributes: { printPages: pages } } as unknown as ContributedPlugin['manifest'],
  state: 'running' as ContributedPlugin['state'],
  blocked: null,
  icons: new Map(),
})

function facadeOf(...plugins: ContributedPlugin[]) {
  const contributions = createContributionStore()
  contributions.publish({ plugins, names: new Map() })
  const callCommand = vi.fn(async (_plugin: string, command: string, _params: unknown) => (command.endsWith('.count') ? ok({ pages: 1 }) : ok(LINE_PAGE)))
  const facade = createPrintHostFacade({
    contributions,
    callCommand,
    hostConsole: vi.fn(),
    onUnitsChange: () => () => undefined,
    onLocaleChange: () => () => undefined,
    hewLocale: () => 'en',
  })
  return { facade, callCommand }
}

beforeEach(() => {
  vi.useFakeTimers()
  localStorage.clear()
  setPrintPrefs(structuredClone(DEFAULT_PRINT_PREFS))
})
afterEach(() => {
  vi.useRealTimers()
})

describe('P17 the facade carries the new fields', () => {
  it('a set\'s orientation is copied', () => {
    const { facade } = facadeOf(plugin('a.b', 'A', [LABELS]))
    expect(facade.sets()[0]).toMatchObject({ orientation: 'portrait' })
  })

  it('a choice\'s limits are copied, and a choice without them gets none', () => {
    const { facade } = facadeOf(plugin('a.b', 'A', [LABELS]))
    const choices = facade.sets()[0].options[0].choices as { value: string; label: string; limits?: unknown }[]
    expect(choices[0]).toEqual({ value: '2', label: 'Two', limits: LIMITS })
    expect(choices[1].limits ?? null).toBeNull()
  })

  // Guard: a manifest without the new keys makes a set that governs nothing.
  it('a set with no orientation has none', () => {
    const { orientation: _drop, ...plain } = LABELS as PrintPageContribution & { orientation?: unknown }
    const { facade } = facadeOf(plugin('a.b', 'A', [plain]))
    expect((facade.sets()[0] as { orientation?: unknown }).orientation ?? null).toBeNull()
  })

  it('through the store: the orientation governs and the limit reaches count and page', async () => {
    const { facade, callCommand } = facadeOf(plugin('a.b', 'A', [LABELS]))
    const store = createPluginPrintStore(facade)
    store.configure({ open: true, paper: { w: 210, h: 297 }, drawing: { x: 12, y: 12, w: 186, h: 250 }, titleBlock: true })
    store.setChecked('a.b/labels', true)
    await flush()
    expect(store.snapshot().orientation).toEqual({ value: 'portrait', by: 'Labels (A)' })
    expect(store.snapshot().rows[0].fields[1]).toMatchObject({ value: 16, min: 2, max: 16 })
    expect(callCommand.mock.calls.map((c) => (c[2] as { options: unknown }).options)).toEqual([
      { columns: '2', start: 16 },
      { columns: '2', start: 16 },
    ])
    facade.dispose()
  })

  it('across plugins the lower plugin id governs, whatever order they were published in (P7)', () => {
    const landscape = { ...LABELS, orientation: 'landscape' } as unknown as PrintPageContribution
    const { facade } = facadeOf(plugin('z.z', 'Z', [landscape]), plugin('a.a', 'A', [LABELS]))
    const store = createPluginPrintStore(facade)
    store.setChecked('z.z/labels', true)
    store.setChecked('a.a/labels', true)
    expect(store.snapshot().orientation).toEqual({ value: 'portrait', by: 'Labels (A)' })
    facade.dispose()
  })
})
